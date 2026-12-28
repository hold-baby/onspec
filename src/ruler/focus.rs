//! 编辑工具下的按键是系统级热键（`crate::platform::hotkeys`），Onspec 自己从不是前台应用，点覆盖层也不会换前台。
//! 所以「前台应用换了」只可能是用户 ⌘Tab 或系统弹窗把别的应用调到了前面（编辑工具下覆盖层盖住 Dock）：这时切回指针，
//! 把按键和点击都还给那个应用；`⌃⌥E` 回到刚才的工具。
//!
//! Spotlight、Raycast、Alfred 这类启动器弹的是不激活的面板，前台应用不变，上面的办法发现不了，在里面打的 V、H 会被吞掉。
//! 编辑工具下另外每 200ms 看一次窗口列表：出现了它们的面板也同样切回指针。

use std::collections::HashMap;
use std::time::{Duration, Instant};

use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication, NSWorkspace};

use super::{Ruler, Tool};

/// 启动后这段时间里前台的变化不算离开：用 `open` 启动时 AppKit 可能先激活 Onspec、随后又交回启动它的应用。
/// 交接在一两百毫秒内完成（推断，未实测），1 秒留足余量；用户这么快就 ⌘Tab 走的情况可以忽略。
const STARTUP_SETTLE: Duration = Duration::from_secs(1);
/// 编辑工具下多久看一次启动器面板：一次读窗口列表约 1ms，200ms 内打不了几个字。
const LAUNCHER_CHECK: Duration = Duration::from_millis(200);
/// 启动器：bundle id 和名字。
const LAUNCHERS: [(&str, &str); 4] = [
    ("com.raycast.macos", "Raycast"),
    ("com.apple.Spotlight", "Spotlight"),
    ("com.runningwithcrayons.Alfred", "Alfred"),
    ("com.runningwithcrayons.Alfred-3", "Alfred"),
];

/// 窗口是不是启动器的输入面板：层级在普通窗口之上、菜单栏图标（25）之下，够大（菜单栏图标只有 32pt 宽）。
/// 实测（2026-10-25）：Raycast 面板层级 8、750×474；Spotlight 面板层级 23、600×131。
fn launcher_panel(layer: i64, w: f64) -> bool {
    (1..25).contains(&layer) && w >= 300.0
}

/// 一个启动器窗口的特征（进程、位置、大小）：用来分辨「新弹出来的」和「本来就开着的」（如 Raycast 浮动笔记）。
type LauncherWindow = (i32, [i64; 4]);

/// 这次看到的启动器窗口里有没有上次没有的。
fn launcher_appeared_in(before: &[LauncherWindow], now: &[LauncherWindow]) -> bool {
    now.iter().any(|w| !before.contains(w))
}

/// 前台应用的变化。Onspec 自己被激活（开选文件框）不算用户离开。
pub(super) struct FocusWatch {
    born: Instant,
    /// 上一次看到的前台应用 pid。
    last: Option<i32>,
    /// 开选文件框前的前台应用：关掉文件框后把前台还给它。
    handback: Option<i32>,
    /// 前台已经交还、但 AppKit 还没切过去：这期间看到 Onspec 自己不算数，否则交还那一下会被当成用户离开。
    ignore_self: bool,
    /// 上次看启动器面板的时间、那时屏上有哪些启动器窗口。`None` 表示刚进编辑工具，下一次只记基线：
    /// 进来时已经开着的（Raycast 扩展调用后正在收起的面板、浮动笔记）不算新弹出的。
    launcher_checked: Option<Instant>,
    launcher_windows: Option<Vec<LauncherWindow>>,
    /// pid → 是哪个启动器（None 表示不是）：查 bundle id 要走 AppKit，按 pid 记下来。
    launcher_pids: HashMap<i32, Option<&'static str>>,
    /// 最近一次看到的、不是 Onspec 自己的前台应用：`onspec://` 链接把 Onspec 激活后，把前台还给它。
    other: Option<i32>,
}

impl FocusWatch {
    pub(super) fn new() -> Self {
        Self {
            born: Instant::now(),
            last: None,
            handback: None,
            ignore_self: false,
            other: None,
            launcher_checked: None,
            launcher_windows: None,
            launcher_pids: HashMap::new(),
        }
    }

    fn handing_back_to(&mut self, pid: i32) {
        self.last = Some(pid);
        self.ignore_self = true;
    }

    /// 记下这次看到的前台应用；返回 true 表示用户换到了另一个应用。`settling` 时只记不算。
    /// 看到 Onspec 自己也要记下：启动时 `open` 会把它激活，之后 ⌘Tab 到任何应用都算离开。
    fn observe(&mut self, front: i32, me: i32, settling: bool) -> bool {
        if front == me {
            if !self.ignore_self {
                self.last = Some(me);
            }
            return false;
        }
        self.ignore_self = false;
        self.other = Some(front);
        let left = !settling && self.last.is_some_and(|last| last != front);
        self.last = Some(front);
        left
    }
}

fn my_pid() -> i32 {
    std::process::id() as i32
}

fn frontmost() -> Option<i32> {
    autoreleasepool(|_| NSWorkspace::sharedWorkspace().frontmostApplication().map(|app| app.processIdentifier()))
}

fn app_name(pid: i32) -> String {
    autoreleasepool(|_| {
        NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
            .and_then(|app| app.localizedName())
            .map_or_else(|| format!("pid {pid}"), |name| name.to_string())
    })
}

/// 请求激活 `pid`。返回 false 表示请求没发出去（应用已退出等）。
fn activate(pid: i32) -> bool {
    autoreleasepool(|_| {
        NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
            .is_some_and(|app| app.activateWithOptions(NSApplicationActivationOptions::empty()))
    })
}

fn launcher_of(pid: i32) -> Option<&'static str> {
    autoreleasepool(|_| {
        let id = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?.bundleIdentifier()?.to_string();
        LAUNCHERS.iter().find(|(bundle, _)| *bundle == id).map(|(_, name)| *name)
    })
}

impl Ruler {
    /// 编辑工具下：有启动器面板新弹出来时返回启动器的名字。限频；进编辑工具时已经开着的不算。
    fn launcher_appeared(&mut self) -> Option<&'static str> {
        if self.focus.launcher_checked.is_some_and(|t| t.elapsed() < LAUNCHER_CHECK) {
            return None;
        }
        self.focus.launcher_checked = Some(Instant::now());
        let me = my_pid();
        let mut now: Vec<(LauncherWindow, &'static str)> = Vec::new();
        for w in crate::platform::mac::on_screen_windows() {
            if w.pid == me || !launcher_panel(w.layer, w.frame.w) {
                continue;
            }
            if let Some(name) = *self.focus.launcher_pids.entry(w.pid).or_insert_with(|| launcher_of(w.pid)) {
                let f = w.frame;
                now.push(((w.pid, [f.x, f.y, f.w, f.h].map(|v| v.round() as i64)), name));
            }
        }
        let windows: Vec<LauncherWindow> = now.iter().map(|(w, _)| *w).collect();
        let before = self.focus.launcher_windows.replace(windows.clone());
        let before = before?;
        if !launcher_appeared_in(&before, &windows) {
            return None;
        }
        now.into_iter().find(|(w, _)| !before.contains(w)).map(|(_, name)| name)
    }

    /// 每个 tick 在处理按键之前调：先发现用户离开、注销编辑键，排在队列里的编辑键事件就会被丢掉
    /// （见 `Hotkeys::poll`），不会在别的应用里打的字被当成 V / ⌫ 执行。
    pub(super) fn follow_frontmost(&mut self) {
        // 文件框、文字输入条开着时前台是 Onspec 自己，编辑键也已让出（`sync_keys`）
        if self.picking || self.text_entry_open() {
            return;
        }
        let Some(front) = frontmost() else { return };
        let settling = self.focus.born.elapsed() < STARTUP_SETTLE;
        let switched = self.focus.observe(front, my_pid(), settling);
        if self.tool == Tool::Pointer && !self.capturing() {
            // 下次进编辑工具时重新记基线
            self.focus.launcher_windows = None;
            self.focus.launcher_checked = None;
            return;
        }
        // 隐藏时编辑键没注册，启动器里打字不会被吞，不用看
        let keys_live = self.capturing() || self.visible;
        let launcher = if switched || !keys_live { None } else { self.launcher_appeared() };
        if !switched && launcher.is_none() {
            return;
        }
        let name = launcher.map_or_else(|| app_name(front), str::to_owned);
        if self.capturing() {
            self.exit_region_capture();
            self.toast_for(
                crate::trf!("切到了 {}：已退出截图", "Switched to {}: left Capture mode", name),
                Duration::from_secs(3),
            );
            if self.tool == Tool::Pointer {
                return;
            }
        }
        let tool = self.tool;
        log::info!("{name} 到了前面（前台 pid {front}）：{} 切回指针，按键和点击还给它", tool.name().zh);
        if !self.visible {
            // 隐藏时编辑键本来就没注册；只把工具落到指针（不走 set_tool，它会顺手显示出来），
            // 否则在这个应用里按 ⌃⌥L 显示时编辑键会重新注册、又开始吞键
            self.tool = Tool::Pointer;
            // 和 set_tool(Pointer) 一样清掉对比色：指针工具下 C / Esc 没注册，留着就清不掉了
            self.color_ref = None;
            self.touch();
            return;
        }
        self.set_tool(Tool::Pointer);
        self.toast_for(
            crate::trf!(
                "切到了 {name}：已回到指针（⌃⌥E 回到{}）",
                "Switched to {name}: back to Pointer (⌃⌥E returns to {})",
                tool.label()
            ),
            Duration::from_secs(3),
        );
    }

    /// 开选文件框之前调（要在激活 Onspec 之前）：记下当前前台应用，关掉文件框后还给它。
    pub(super) fn picker_opening(&mut self) {
        let me = my_pid();
        self.focus.handback = frontmost().filter(|&pid| pid != me);
    }

    /// 文件框关了：Onspec 还在前台就把前台还给开框前的应用。没还成就照常记下 Onspec 自己，
    /// 之后 ⌘Tab 到任何应用都算离开。用户在文件框开着时已经切走了就不抢回来。
    pub(super) fn picker_closed(&mut self) {
        let me = my_pid();
        let handed = match self.focus.handback.take() {
            Some(pid) if frontmost() == Some(me) => {
                let ok = activate(pid);
                if ok {
                    log::info!("文件框关了，前台还给 {}", app_name(pid));
                } else {
                    log::warn!("文件框关了，前台还给 pid {pid} 失败，Onspec 留在前台");
                }
                ok
            }
            _ => false,
        };
        self.focus.ignore_self = handed;
    }
}

impl Ruler {
    /// 原生输入框（数值放线、方案）关掉了，前台已交还原应用：同 `picker_closed` 交还成功的情形。
    pub(super) fn dialog_handed_back(&mut self) {
        self.focus.ignore_self = true;
    }

    /// 处理 `onspec://` 链接之前调：不带 `-g` 打开链接时系统会把 Onspec 激活到前台，而它没有能接键盘的窗口，
    /// 用户在原应用里打的字就落空了。这时把前台还给最近的那个应用，交还不算离开。
    pub(super) fn hand_back_after_link(&mut self) {
        // 设置窗口、欢迎窗、文件框开着时前台本来就该是 Onspec：交还会让它们失焦（录键中断、文件框被压到后面）
        if self.picking || self.settings_open() || self.welcome_window().is_some() {
            return;
        }
        let me = my_pid();
        let front = frontmost();
        log::info!("链接到达时的前台：{}", front.map_or_else(|| "未知".to_string(), app_name));
        if front != Some(me) {
            return;
        }
        let Some(pid) = self.focus.other else { return };
        if activate(pid) {
            log::info!("链接把 Onspec 激活了，前台还给 {}", app_name(pid));
            self.focus.handing_back_to(pid);
        } else {
            log::warn!("链接把 Onspec 激活了，前台还给 pid {pid} 失败");
        }
    }

    /// 非模态窗口（设置窗口）关掉、把前台还给 `pid`：窗口开着时 tick 照跑，上一次看到的前台已经是 Onspec 自己，
    /// 光设 `ignore_self` 不够，还要把「上一个前台」改成要还给的应用，交还过去才不算离开。
    pub(super) fn handing_back_to(&mut self, pid: i32) {
        self.focus.handing_back_to(pid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: i32 = 1;
    const A: i32 = 2;
    const B: i32 = 3;

    #[test]
    fn switching_to_another_app_is_leaving() {
        let mut w = FocusWatch::new();
        assert!(!w.observe(A, ME, false), "第一次看到的应用只是记下");
        assert!(!w.observe(A, ME, false), "没变");
        assert!(w.observe(B, ME, false), "⌘Tab 到 B");
        assert!(!w.observe(B, ME, false));
    }

    #[test]
    fn leaving_onspec_itself_counts() {
        // 启动时 Onspec 被激活成前台，之后 ⌘Tab 到别的应用也要切回指针
        let mut w = FocusWatch::new();
        assert!(!w.observe(ME, ME, false));
        assert!(w.observe(A, ME, false));
        assert!(!w.observe(ME, ME, false), "Onspec 自己到前台不算离开");
        assert!(w.observe(A, ME, false), "再从 Onspec 切走");
    }

    #[test]
    fn startup_handoff_is_not_leaving() {
        // open 启动：Onspec 先被激活，随即交回终端
        let mut w = FocusWatch::new();
        assert!(!w.observe(ME, ME, true));
        assert!(!w.observe(A, ME, true), "启动交接期间只记不算");
        assert!(w.observe(B, ME, false), "之后照常");
    }

    #[test]
    fn closing_settings_window_is_not_leaving() {
        // 设置窗口是非模态的：开着时一直看到 Onspec 自己；关掉、交还给 A 不算离开
        let mut w = FocusWatch::new();
        assert!(!w.observe(A, ME, false));
        assert!(!w.observe(ME, ME, false));
        assert!(!w.observe(ME, ME, false));
        w.handing_back_to(A);
        assert!(!w.observe(ME, ME, false), "交还完成前还看到自己");
        assert!(!w.observe(A, ME, false), "交还到 A");
        assert!(w.observe(B, ME, false), "之后照常");
    }

    #[test]
    fn handing_focus_back_after_picker_is_not_leaving() {
        let mut w = FocusWatch::new();
        assert!(!w.observe(A, ME, false));
        // 文件框关掉、前台已交还给 A，AppKit 切过去之前还会看到 Onspec 自己
        w.ignore_self = true;
        assert!(!w.observe(ME, ME, false));
        assert!(!w.observe(A, ME, false), "交还到 A 不算离开");
        // 交还完成后恢复正常：Onspec 再到前台、再切走就算离开
        assert!(!w.observe(ME, ME, false));
        assert!(w.observe(A, ME, false));
    }

    #[test]
    fn launcher_panels_are_large_windows_between_normal_and_status_items() {
        assert!(launcher_panel(8, 750.0), "Raycast");
        assert!(launcher_panel(23, 600.0), "Spotlight");
        assert!(!launcher_panel(25, 32.0), "菜单栏图标");
        assert!(!launcher_panel(0, 1200.0), "普通窗口");
        assert!(!launcher_panel(8, 120.0), "小浮窗");
    }

    #[test]
    fn only_newly_shown_launcher_windows_count() {
        let notes: LauncherWindow = (7, [100, 100, 400, 300]);
        let panel: LauncherWindow = (7, [381, 137, 750, 474]);
        assert!(!launcher_appeared_in(&[notes], &[notes]), "一直开着的浮动笔记不算");
        assert!(launcher_appeared_in(&[notes], &[notes, panel]), "笔记开着时又弹出面板");
        assert!(!launcher_appeared_in(&[panel], &[]), "面板收起不算");
        assert!(launcher_appeared_in(&[], &[panel]));
    }
}
