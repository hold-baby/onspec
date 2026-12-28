//! 首次启动与屏幕录制授权：首启从指针工具开始并弹欢迎窗；没授权时定时复查，授权了直接启用采集；
//! 复查不生效时由欢迎窗「重新启动」兜底；导出诊断信息。

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::host::Effect;
use objc2::rc::Retained;
use objc2_app_kit::{NSRunningApplication, NSWindow};

use super::{CaptureState, Ruler, Tool};
use crate::platform::diagnostics;
use crate::platform::mac;

/// 没授权时多久复查一次。`CGPreflightScreenCaptureAccess` 只读系统状态，不弹框，很便宜。
const PERMISSION_POLL: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct Onboarding {
    /// 启动采集时没有屏幕录制授权：到点复查。None 表示不用查。
    permission_check_at: Option<Instant>,
    /// 复查到授权、重启了采集：等采集真正就绪时再告诉用户（启动也可能失败）。
    announce_ready: bool,
    /// 首启：下一个 tick 打开欢迎窗（Ruler 刚建好时还没有 App 上下文）。
    show_welcome: bool,
    /// 欢迎窗里点了「重新启动」，下一个 tick 执行。
    relaunch: bool,
    /// 欢迎窗的 NSWindow：截图时临时压到覆盖层下面。
    welcome_ns: Option<Retained<NSWindow>>,
    /// 打开欢迎窗前的前台应用：关掉后把焦点还给它。
    previous_app: Option<Retained<NSRunningApplication>>,
    /// 正在后台导出诊断信息：写桌面可能卡在系统的授权框上，不能占着主线程。
    exporting: Option<mpsc::Receiver<anyhow::Result<PathBuf>>>,
}

impl Onboarding {
    pub fn new(first_run: bool) -> Self {
        Self { show_welcome: first_run, ..Self::default() }
    }
}

impl Ruler {
    /// `start_capture` 每次都调：没授权时开始定时复查，有授权时停掉（别的路径已经在启动采集，复查不能再起一路）。
    pub(super) fn watch_permission(&mut self, denied: bool) {
        self.onboarding.permission_check_at = denied.then(|| Instant::now() + PERMISSION_POLL);
    }

    /// 采集从启动中变成就绪：复查授权触发的这次要告诉用户。
    pub(super) fn capture_became_ready(&mut self) {
        if std::mem::take(&mut self.onboarding.announce_ready) {
            self.toast(crate::tr!(
                "已获得屏幕录制授权：放大镜、吸附、截图已启用",
                "Screen Recording allowed: Magnifier, Snap and Capture mode are on"
            ));
        }
    }

    /// 每个 tick：到点复查授权、打开首启欢迎窗、执行重新启动。返回 false 表示要退出（重新启动）。
    pub(super) fn poll_onboarding(&mut self) -> bool {
        if std::mem::take(&mut self.onboarding.show_welcome) {
            self.open_welcome();
        }
        self.poll_diagnostics();
        if self.onboarding.permission_check_at.is_some_and(|t| Instant::now() >= t) {
            if mac::screen_capture_access(false) {
                log::info!("检测到屏幕录制已授权，直接启动采集（不用重启）");
                self.onboarding.permission_check_at = None;
                self.onboarding.announce_ready = true;
                self.start_capture();
            } else {
                self.onboarding.permission_check_at = Some(Instant::now() + PERMISSION_POLL);
            }
        }
        if std::mem::take(&mut self.onboarding.relaunch) {
            if mac::relaunch_after_exit() {
                log::info!("重新启动：本进程退出后重新打开");
                return self.apply(crate::platform::hotkeys::Command::Quit);
            }
            self.toast(crate::tr!(
                "只有安装的 .app 能自动重新启动：请按 ⌃⌥Q 退出后手动打开",
                "Only the installed app can relaunch itself: press ⌃⌥Q to quit, then open it again"
            ));
        }
        true
    }

    pub fn request_relaunch(&mut self) {
        self.onboarding.relaunch = true;
    }

    /// 欢迎窗「开始使用」：切到竖线工具，用户点一下就能看到线。
    pub fn start_using(&mut self) {
        if self.tool == Tool::Pointer {
            self.set_tool(Tool::Vertical);
        }
        self.toast_for(
            crate::tr!(
                "竖线工具：单击屏幕放一条线，Esc 回到指针",
                "Vertical guide: click the screen to place a guide, Esc returns to Pointer"
            ),
            Duration::from_secs(5),
        );
        self.touch();
    }

    /// 打开欢迎窗（已经开着就拿到前面）。由驱动层在这次更新结束后开：开窗口时会立即画一帧，那时要读 Ruler。
    pub(super) fn open_welcome(&mut self) {
        self.effects.push(Effect::OpenWelcome);
    }

    /// 欢迎窗打开或重新拿到前面；前台就是自己时保留原来记的应用。
    pub fn welcome_opened(&mut self, ns: Option<Retained<NSWindow>>, previous: Option<Retained<NSRunningApplication>>) {
        if ns.is_some() {
            self.onboarding.welcome_ns = ns;
        }
        if previous.is_some() {
            self.onboarding.previous_app = previous;
        }
    }

    /// 欢迎窗关了：`hand_back` 为 true（前台还在 Onspec）时交出该把焦点还给谁。
    /// 只在真要交还时才记账：用户已经切走时记了，下一个 tick 会把用户切到的应用当成「离开」。
    pub fn welcome_closed(&mut self, hand_back: bool) -> Option<Retained<NSRunningApplication>> {
        self.onboarding.welcome_ns = None;
        let previous = self.onboarding.previous_app.take().filter(|_| hand_back);
        if let Some(app) = &previous {
            self.handing_back_to(app.processIdentifier());
        }
        previous
    }

    pub(super) fn welcome_window(&self) -> Option<&Retained<NSWindow>> {
        self.onboarding.welcome_ns.as_ref()
    }

    /// 打包日志、存档和系统信息到桌面（后台跑，结果在 tick 里收）。
    pub(super) fn export_diagnostics(&mut self) {
        if self.onboarding.exporting.is_some() {
            self.toast(crate::tr!("正在导出诊断信息…", "Exporting diagnostics…"));
            return;
        }
        let snapshot = diagnostics::Snapshot {
            screen_recording: mac::screen_capture_access(false),
            // i18n: 不翻（诊断报告）capture 和 displays 只写进 info.txt
            capture: if self.capture_paused_by_user() {
                // i18n: 不翻（诊断报告）
                "用户主动停止（等待明确重新启用像素功能）".into()
            } else {
                match &self.capture {
                    // i18n: 不翻（诊断报告）
                    CaptureState::Idle => "闲置（无像素需求）".into(),
                    // i18n: 不翻（诊断报告）
                    CaptureState::Unavailable(reason) => format!("不可用：{}", reason.zh),
                    // i18n: 不翻（诊断报告）
                    CaptureState::Starting(_) => "准备中".into(),
                    // i18n: 不翻（诊断报告）
                    CaptureState::Stopping(_) => "正在停止".into(),
                    // i18n: 不翻（诊断报告）
                    CaptureState::Ready(_) => "正常".into(),
                }
            },
            tool: self.tool.name().zh.into(),
            displays: self
                .screens
                .iter()
                .map(|s| {
                    format!(
                        // i18n: 不翻（诊断报告）
                        "{}：{:.0}×{:.0} 位于 ({:.0}, {:.0}) @{}x",
                        s.display_id, s.frame.w, s.frame.h, s.frame.x, s.frame.y, s.scale
                    )
                })
                .collect(),
        };
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(diagnostics::export(&snapshot));
        });
        self.onboarding.exporting = Some(rx);
        self.toast(crate::tr!("正在导出诊断信息…", "Exporting diagnostics…"));
        self.touch();
    }

    fn poll_diagnostics(&mut self) {
        let Some(rx) = &self.onboarding.exporting else { return };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!(crate::msg!("导出线程意外退出", "The export stopped unexpectedly")))
            }
        };
        self.onboarding.exporting = None;
        match result {
            Ok(path) => {
                log::info!("诊断信息已导出到 {}", path.display());
                self.toast_for(
                    crate::tr!(
                        "诊断信息已存到桌面（含日志和参考线存档），发给开发者即可",
                        "Diagnostics saved to your Desktop (with logs and saved guides). Send the file to the developer"
                    ),
                    Duration::from_secs(5),
                );
                diagnostics::reveal(&path);
            }
            Err(err) => {
                log::error!("导出诊断信息失败：{err:#}", err = crate::i18n::Zh(&err));
                self.toast(crate::trf!("导出诊断信息失败：{err}", "Couldn't export diagnostics: {err}"));
            }
        }
        self.touch();
    }
}
