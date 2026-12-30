//! 首次启动与屏幕录制授权：首启从指针工具开始并弹欢迎窗，之后启动时没授权也弹；没授权时定时复查，授权了直接启用采集；
//! 复查不生效时由欢迎窗「重新启动」兜底；导出诊断信息。

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::host::Effect;
use objc2::rc::Retained;
use objc2_app_kit::{NSRunningApplication, NSWindow};

use super::{CaptureState, Ruler, Tool};
use crate::model::settings_model::Key;
use crate::model::settings_model::status::RowStatus;
use crate::platform::diagnostics;
use crate::platform::mac;

/// 没授权时多久复查一次。`CGPreflightScreenCaptureAccess` 不弹框，但实测一次要 6–8ms，不能每个 tick 都查。
const PERMISSION_POLL: Duration = Duration::from_secs(2);
/// 用户刚去授权时查得勤一些：打开开关后马上就有反应。
const PERMISSION_POLL_ASKED: Duration = Duration::from_millis(400);
/// 去授权之后勤查这么久；还没授权就不再单独等，回到「有像素需求时才查」。
const ASKED_WINDOW: Duration = Duration::from_secs(180);

#[derive(Default)]
pub struct Onboarding {
    /// 启动采集时没有屏幕录制授权：到点复查。None 表示不用查。
    permission_check_at: Option<Instant>,
    /// 用户去授权了：到这个时刻为止一直勤查，不管眼下用不用得到像素（指针工具下授权也要马上知道）。
    asked_until: Option<Instant>,
    /// 复查到授权的次数：开着的设置窗、欢迎窗看它变没变，决定要不要重查授权。
    grants: u64,
    /// 复查到授权、重启了采集：等采集真正就绪时再告诉用户（启动也可能失败）。
    announce_ready: bool,
    /// 首启，或启动时没有屏幕录制授权：下一个 tick 打开欢迎窗（Ruler 刚建好时还没有 App 上下文）。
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
        // 用户正在授权：由 `poll_onboarding` 自己勤查，别的路径不能取消或推迟
        if self.onboarding.asked_until.is_some() {
            return;
        }
        self.onboarding.permission_check_at = denied.then(|| Instant::now() + PERMISSION_POLL);
    }

    /// 用户要去授权：打开系统设置的屏幕录制页，并勤查到授权为止。
    pub fn ask_permission(&mut self) {
        mac::open_screen_recording_settings();
        self.request_permission();
    }

    /// 启动时：没有屏幕录制授权就打开欢迎窗带用户去授权，不等用到时才说。每次启动都查，不只是首启。
    pub fn welcome_unless_granted(&mut self, granted: bool) {
        self.onboarding.show_welcome |= !granted;
    }

    /// 没授权就截图：打开欢迎窗，那里有「去授权」。toast 画在穿透的覆盖层上点不了，系统授权框又只弹第一次，
    /// 单靠它们用户找不到入口。这里不向系统申请，免得授权框和欢迎窗叠在一起；点「去授权」时才申请。
    pub(super) fn capture_needs_permission(&mut self) {
        log::info!("截图：没有屏幕录制授权，打开欢迎窗");
        self.toast_for(
            crate::tr!(
                "截图需要屏幕录制授权：请在打开的窗口里点「去授权」",
                "Capture needs Screen Recording permission: click Allow… in the window that opened"
            ),
            Duration::from_secs(5),
        );
        self.open_welcome();
        self.touch();
    }

    /// 向系统申请一次：Onspec 这样才会出现在系统设置的列表里（没申请过的要自己用 + 添加），第一次还会弹系统授权框。
    fn request_permission(&mut self) {
        // 已经授权（只是打开系统设置看看）：没什么可等的，也不提示
        if mac::screen_capture_access(false) {
            return;
        }
        let now = Instant::now();
        self.onboarding.asked_until = Some(now + ASKED_WINDOW);
        self.onboarding.permission_check_at = Some(now);
        mac::screen_capture_access(true);
    }

    /// 复查到授权的次数，见 `Onboarding::grants`。
    pub fn permission_grants(&self) -> u64 {
        self.onboarding.grants
    }

    /// 复查到授权了：有像素需求就直接启动采集，等它就绪再告诉用户；没有需求时授权已经能用，马上告诉。
    fn permission_granted(&mut self) {
        self.onboarding.permission_check_at = None;
        self.onboarding.asked_until = None;
        self.onboarding.grants += 1;
        self.onboarding.announce_ready = true;
        self.start_capture();
        if matches!(self.capture, CaptureState::Idle | CaptureState::Ready(_)) {
            self.capture_became_ready();
        }
        self.touch();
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
        let now = Instant::now();
        if self.onboarding.permission_check_at.is_some_and(|t| now >= t) {
            if mac::screen_capture_access(false) {
                log::info!("检测到屏幕录制已授权（不用重启）");
                self.permission_granted();
            } else {
                let asked = self.onboarding.asked_until.is_some_and(|until| now < until);
                if !asked {
                    self.onboarding.asked_until = None;
                }
                self.onboarding.permission_check_at =
                    Some(now + if asked { PERMISSION_POLL_ASKED } else { PERMISSION_POLL });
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
        self.show_own_over_capture();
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
        if self.exporting_diagnostics() {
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
        self.set_row_status(Key::Diagnostics, RowStatus::plain(crate::tr!("正在导出", "Exporting")));
    }

    pub fn exporting_diagnostics(&self) -> bool {
        self.onboarding.exporting.is_some()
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
                let text = crate::tr!(
                    "诊断信息已存到桌面（含日志和参考线存档），发给开发者即可",
                    "Diagnostics saved to your Desktop (with logs and saved guides). Send the file to the developer"
                );
                self.set_row_status(Key::Diagnostics, RowStatus::plain(text));
                // 访达一到前面，设置窗口就跟着应用藏起来了：屏幕顶上也说一遍
                self.announce(text, Duration::from_secs(6));
                diagnostics::reveal(&path);
            }
            Err(err) => {
                log::error!("导出诊断信息失败：{err:#}", err = crate::i18n::Zh(&err));
                let text = crate::trf!("导出诊断信息失败：{err}", "Couldn't export diagnostics: {err}");
                self.set_row_status(Key::Diagnostics, RowStatus::warn(text));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::store::Saved;

    #[test]
    fn asking_keeps_watching_without_pixel_demand() {
        let mut r = Ruler::new(Saved::default(), None);
        r.watch_permission(true);
        r.watch_permission(false);
        assert!(r.onboarding.permission_check_at.is_none(), "没去授权时，没有像素需求就不查");
        let now = Instant::now();
        r.onboarding.asked_until = Some(now + ASKED_WINDOW);
        r.onboarding.permission_check_at = Some(now);
        r.watch_permission(false);
        r.watch_permission(true);
        assert_eq!(r.onboarding.permission_check_at, Some(now), "去授权之后不取消也不推迟");
    }

    #[test]
    fn every_launch_without_permission_opens_the_welcome_window() {
        for (first_run, granted, opens) in
            [(false, false, true), (false, true, false), (true, true, true), (true, false, true)]
        {
            let mut r = Ruler::new(Saved { first_run, ..Saved::default() }, None);
            r.take_effects();
            r.welcome_unless_granted(granted);
            r.poll_onboarding();
            let opened = r.take_effects().iter().filter(|e| matches!(e, Effect::OpenWelcome)).count();
            assert_eq!(opened, usize::from(opens), "首启 {first_run}，已授权 {granted}");
        }
    }

    #[test]
    fn capturing_without_permission_opens_the_window_with_the_allow_button() {
        let mut r = Ruler::new(Saved::default(), None);
        r.take_effects();
        r.capture_needs_permission();
        assert!(r.toast_text().is_some());
        assert!(matches!(r.take_effects().as_slice(), [Effect::OpenWelcome]));
    }

    #[test]
    fn grant_without_pixel_demand_is_announced_at_once() {
        let mut r = Ruler::new(Saved::default(), None);
        r.onboarding.asked_until = Some(Instant::now() + ASKED_WINDOW);
        r.permission_granted();
        assert!(matches!(r.capture, CaptureState::Idle));
        assert!(!r.onboarding.announce_ready && r.onboarding.asked_until.is_none());
        assert_eq!(r.permission_grants(), 1);
    }
}
