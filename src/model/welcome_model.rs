//! 欢迎窗的数据模型：屏幕录制授权和采集的状态、授权一块里的按钮、几个核心快捷键。纯数据，单测；
//! NSH 视图（`ui/welcome.rs`）照着它画、发同一套 `WelcomeAction`。

use crate::i18n::T;
use crate::ruler::Ruler;
use crate::tr;

/// 核心快捷键：键、作用。完整列表在设置窗口的快捷键页。
const KEYS: [(T, T); 6] = [
    (
        T::new("⌃⌥E", "⌃⌥E"),
        T::new(
            "指针 ↔ 编辑工具。指针时不接管鼠标，照常用别的应用",
            "Pointer ↔ editing tools. The pointer leaves your mouse to other apps",
        ),
    ),
    (
        T::new("V  H", "V  H"),
        T::new("竖线 / 横线工具：单击屏幕放线，拖线移动", "Vertical / horizontal guides: click to place, drag to move"),
    ),
    (
        T::new("M 测距工具", "M Measure tool"),
        T::new(
            "进入编辑工具后按 M，测量光标下元素的尺寸和间距",
            "In an editing tool, press M to measure the element under the cursor and its spacing",
        ),
    ),
    (
        T::new("F1", "F1"),
        T::new(
            "截图：单击高亮的元素 / 窗口或拖出区域，1–9 画标注，Return 复制并保存",
            "Capture: click a highlighted element or drag an area, 1–9 to draw, Return copies and saves",
        ),
    ),
    (
        T::new("⌃⌥A", "⌃⌥A"),
        T::new(
            "标注工具：在屏幕上画矩形、箭头、序号、文字、马赛克…，⌘⌫ 一键清空",
            "Annotate the screen: rectangles, arrows, numbers, text, pixelate…; ⌘⌫ clears them all",
        ),
    ),
    (T::new("⌃⌥Q", "⌃⌥Q"), T::new("退出 Onspec", "Quit Onspec")),
];

/// 欢迎窗自己的状态：不进模型，窗口关了就没了。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WelcomeUi {
    /// 屏幕录制授权：系统状态，窗口每次画之前现查（`mac::screen_capture_access`）。
    pub granted: bool,
    /// 点过「去授权」：显示「自动启用」的说明，「重新启动」变成主按钮。
    pub asked: bool,
}

/// 屏幕采集眼下的状态。授权在复查到之后才会启动采集，所以视图看它变没变就知道该不该重画。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CaptureStatus {
    /// 采集就绪，或者眼下没有功能要读像素：授权已经能用，要用时才启动采集。
    Ready,
    Starting,
    Failed,
}

impl CaptureStatus {
    pub fn of(r: &Ruler) -> Self {
        if r.capture_ready() || r.capture_idle() {
            Self::Ready
        } else if r.capture_warning() {
            Self::Failed
        } else {
            Self::Starting
        }
    }
}

/// 授权一块显示什么。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Permission {
    /// 已授权，能用了。
    Ready,
    /// 已授权，正在启动屏幕采集。
    Starting,
    /// 已授权，但采集没能启动：部分系统要重启进程授权才生效。
    Failed,
    /// 还没授权。
    Denied,
}

/// 欢迎窗里的操作。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WelcomeAction {
    /// 「去授权」：打开「系统设置 › 屏幕录制」。
    AskPermission,
    /// 「重新启动 Onspec」。
    Relaunch,
    /// 「全部快捷键 ›」：打开设置窗口的快捷键页。
    ShowAllShortcuts,
    /// 「开始使用」：关掉欢迎窗，切到竖线工具。
    Start,
    /// ⌘W 关窗口。
    Close,
}

/// 授权一块里的按钮。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WelcomeButton {
    pub action: WelcomeAction,
    pub label: &'static str,
    /// 蓝底主按钮。
    pub primary: bool,
}

/// 欢迎窗眼下要画的内容。
#[derive(Clone, Debug, PartialEq)]
pub struct WelcomeModel {
    pub permission: Permission,
    /// 点过「去授权」：按钮下面加一行「自动启用」的说明。
    pub asked: bool,
    /// 授权一块里的按钮，从左到右；授权好了时没有。
    pub buttons: Vec<WelcomeButton>,
    /// 核心快捷键：键、作用（已换成当前绑定）。
    pub keys: Vec<(String, String)>,
}

/// 按模型和窗口状态生成欢迎窗的内容。
pub fn welcome_model(r: &Ruler, ui: &WelcomeUi) -> WelcomeModel {
    let permission = match (ui.granted, CaptureStatus::of(r)) {
        (false, _) => Permission::Denied,
        (true, CaptureStatus::Ready) => Permission::Ready,
        (true, CaptureStatus::Starting) => Permission::Starting,
        (true, CaptureStatus::Failed) => Permission::Failed,
    };
    let relaunch = |primary: bool| WelcomeButton {
        action: WelcomeAction::Relaunch,
        label: tr!("重新启动 Onspec", "Restart Onspec"),
        primary,
    };
    let buttons = match permission {
        Permission::Ready | Permission::Starting => Vec::new(),
        Permission::Failed => vec![relaunch(true)],
        Permission::Denied => vec![
            WelcomeButton {
                action: WelcomeAction::AskPermission, label: tr!("去授权", "Allow…"), primary: !ui.asked
            },
            relaunch(ui.asked),
        ],
    };
    let bindings = crate::model::shortcuts::current();
    let mut keys: Vec<(String, String)> =
        KEYS.iter().map(|(k, w)| (bindings.fill(k.get()), bindings.fill(w.get()))).collect();
    // Mac 键盘上 F1 默认是调亮度：告诉第一次用的人还有别的键
    if let Some(also) = bindings.also("capture")
        && let Some((_, what)) = keys.iter_mut().find(|(k, _)| k == "F1")
    {
        what.push_str(&crate::trf!(
            "。按 F1 变成调亮度时，用 fn F1 或 {}",
            ". If F1 changes brightness, use fn F1 or {}",
            also.display()
        ));
    }
    WelcomeModel { permission, asked: ui.asked, buttons, keys }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::store::Saved;
    use crate::ruler::CaptureState;

    fn actions(model: &WelcomeModel) -> Vec<(WelcomeAction, bool)> {
        model.buttons.iter().map(|b| (b.action, b.primary)).collect()
    }

    #[test]
    fn permission_panel_follows_grant_and_capture() {
        let mut r = Ruler::new(Saved::default(), None);
        let denied = welcome_model(&r, &WelcomeUi { granted: false, asked: false });
        assert_eq!(denied.permission, Permission::Denied);
        assert_eq!(actions(&denied), [(WelcomeAction::AskPermission, true), (WelcomeAction::Relaunch, false)]);
        // 点过「去授权」：重新启动变成主按钮
        let asked = welcome_model(&r, &WelcomeUi { granted: false, asked: true });
        assert!(asked.asked);
        assert_eq!(actions(&asked), [(WelcomeAction::AskPermission, false), (WelcomeAction::Relaunch, true)]);

        let granted = WelcomeUi { granted: true, asked: false };
        // 指针工具下没有像素需求，采集一直闲置：不能停在「正在启动」
        let idle = welcome_model(&r, &granted);
        assert_eq!((idle.permission, idle.buttons.len()), (Permission::Ready, 0));
        r.capture = CaptureState::Unavailable(crate::msg!("采集启动失败", "Capture failed"));
        let failed = welcome_model(&r, &granted);
        assert_eq!(failed.permission, Permission::Failed);
        assert_eq!(actions(&failed), [(WelcomeAction::Relaunch, true)]);
        assert_eq!(failed.keys.len(), KEYS.len());
    }
}
