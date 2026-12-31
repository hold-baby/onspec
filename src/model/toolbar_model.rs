//! 浮动工具栏的数据模型：按钮排布、每个按钮的样子和动作、窗口尺寸，以及贴着工具栏画在覆盖层上的
//! 按钮说明 / toast。纯数据，不依赖界面框架：NSH 工具栏（`ui/toolbar.rs`）照着它画。

use crate::model::geom::Rect;
use crate::model::store::{LoupeMode, Settings};
use crate::platform::hotkeys::Command;
use crate::ruler::{CaptureState, Ruler, Screen, ToastPlace, Tool, ToolbarAction};
use crate::scene::{Color, Label, Prim, Weight};

/// 按钮边长（逻辑点）。
pub const BTN: f32 = 28.0;
/// 相邻两格之间的空隙。
pub const GAP: f32 = 2.0;
/// 分隔线一格的长度。
pub const SEP: f32 = 9.0;
/// 拖动把手一格的长度。
pub const GRIP: f32 = 18.0;
/// 四周留白。
pub const PAD: f32 = 6.0;
const THICK: f32 = BTN + PAD * 2.0;
/// 工具栏底色；toast 用同一个颜色。
pub const BG: u32 = 0x1C1C1EF2;

/// 工具栏眼下的样子。
#[derive(Clone, Debug, PartialEq)]
pub struct ToolbarModel {
    pub vertical: bool,
    pub collapsed: bool,
    /// 从左到右（竖放时从上到下）的各格。
    pub slots: Vec<ToolbarSlot>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ToolbarSlot {
    /// 拖动把手：按住拖动整个工具栏窗口（窗口层的事），悬停时显示 `hint`。
    Grip {
        hint: &'static str,
    },
    Separator,
    Button(ToolbarButton),
}

/// 一个按钮的外观与行为。
#[derive(Clone, Debug, PartialEq)]
pub struct ToolbarButton {
    pub face: Face,
    pub tint: Tint,
    /// 蓝底常亮：当前工具、开着的开关。
    pub active: bool,
    /// 读屏念的名字。
    pub name: String,
    /// 开着还是关着，给读屏用；不是开关的（撤销、清空、设置…）为 None。
    pub pressed: Option<bool>,
    /// 悬停时的说明（快捷键文字还没换成当前绑定，画之前过 `shortcuts::fill`）。
    pub hint: String,
    /// 左键的操作。
    pub action: ToolbarAction,
    /// 右键的操作。
    pub secondary: Option<ToolbarAction>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Face {
    /// `assets/icons/` 下的 Lucide 图标名（不带扩展名）。
    Icon(&'static str),
    /// 文字按钮（单位）。
    Text(String),
}

/// 图标颜色。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tint {
    Normal,
    /// 灰：功能关着（放大镜关闭、设计稿隐藏）。
    Dim,
    /// 黄：屏幕录制警告。
    Warn,
}

#[derive(Clone, Copy, PartialEq)]
enum Slot {
    Grip,
    Sep,
    Tool(Tool),
    Unit,
    Snap,
    Loupe,
    Lock,
    Eye,
    Undo,
    Clear,
    Design,
    Grid,
    Export,
    Prefs,
    Orient,
    Collapse,
    Expand,
    Hide,
    Warning,
}

fn layout(settings: &Settings, warning: bool) -> Vec<Slot> {
    if settings.toolbar_collapsed {
        return vec![Slot::Grip, Slot::Expand];
    }
    let mut slots = vec![Slot::Grip];
    slots.extend(Tool::ALL.map(Slot::Tool));
    slots.extend([
        Slot::Sep,
        Slot::Unit,
        Slot::Snap,
        Slot::Loupe,
        Slot::Lock,
        Slot::Eye,
        Slot::Sep,
        Slot::Undo,
        Slot::Clear,
        Slot::Sep,
        Slot::Design,
        Slot::Grid,
        Slot::Export,
    ]);
    slots.extend([Slot::Sep, Slot::Prefs, Slot::Orient, Slot::Collapse, Slot::Hide]);
    if warning {
        slots.push(Slot::Warning);
    }
    slots
}

/// 工具栏窗口尺寸（逻辑点）。`warning` 为是否显示屏幕录制警告按钮。
pub fn size(settings: &Settings, warning: bool) -> (f64, f64) {
    let slots = layout(settings, warning);
    let length: f32 = slots
        .iter()
        .map(|s| match s {
            Slot::Grip => GRIP,
            Slot::Sep => SEP,
            _ => BTN,
        })
        .sum::<f32>()
        + GAP * (slots.len() - 1) as f32
        + PAD * 2.0;
    if settings.toolbar_vertical { (THICK as f64, length as f64) } else { (length as f64, THICK as f64) }
}

/// 按模型当前状态生成工具栏。按钮排布和 `size` 用同一份 `layout`，两边才一致。
pub fn toolbar_model(r: &Ruler) -> ToolbarModel {
    ToolbarModel {
        vertical: r.settings.toolbar_vertical,
        collapsed: r.settings.toolbar_collapsed,
        slots: layout(&r.settings, r.capture_warning()).into_iter().map(|slot| model_slot(slot, r)).collect(),
    }
}

fn model_slot(slot: Slot, r: &Ruler) -> ToolbarSlot {
    let s = &r.settings;
    let mk = |icon: &'static str, hint: &str, action: ToolbarAction, active: bool| ToolbarButton {
        face: Face::Icon(icon),
        tint: Tint::Normal,
        active,
        name: String::new(),
        pressed: None,
        hint: hint.to_owned(),
        action,
        secondary: None,
    };
    let button = match slot {
        Slot::Grip => {
            return ToolbarSlot::Grip { hint: crate::tr!("拖动移动工具栏", "Drag to move the toolbar") };
        }
        Slot::Sep => return ToolbarSlot::Separator,
        Slot::Tool(tool) => {
            let icon = match tool {
                Tool::Pointer => "mouse-pointer-2",
                Tool::Vertical => "separator-vertical",
                Tool::Horizontal => "separator-horizontal",
                Tool::Box => "square-dashed",
                Tool::Measure => "ruler-dimension-line",
                Tool::Overlay => "move",
                Tool::Annotate => "pencil-line",
            };
            // 标注工具另有常驻直达键
            let hint = match tool {
                Tool::Annotate => format!("{}  {} / ⌃⌥A", tool.label(), tool.key()),
                Tool::Vertical | Tool::Horizontal => crate::trf!(
                    "{}  {} · 右键换参考线颜色",
                    "{}  {} · Right-click to change the guide color",
                    tool.label(),
                    tool.key()
                ),
                _ => format!("{}  {}", tool.label(), tool.key()),
            };
            let line = matches!(tool, Tool::Vertical | Tool::Horizontal);
            ToolbarButton {
                secondary: line.then_some(ToolbarAction::CycleGuideColor),
                ..mk(icon, &hint, ToolbarAction::Run(Command::SelectTool(tool)), r.visible && r.tool == tool)
            }
        }
        Slot::Unit => ToolbarButton {
            face: Face::Text(r.unit().label().to_owned()),
            tint: Tint::Normal,
            // 缩放开着时按钮常亮，免得忘了标签是换算过的
            active: !s.length_scale.is_identity(),
            name: String::new(),
            pressed: None,
            hint: crate::trf!(
                "单位 pt / px / mm  ⌃⌥U · 右键切换长度缩放（现在：{}）⌃⌥⇧U",
                "Units pt / px / mm  ⌃⌥U · Right-click for length scale (now: {}) ⌃⌥⇧U",
                s.length_scale.label()
            ),
            action: ToolbarAction::Run(Command::CycleUnit),
            secondary: Some(ToolbarAction::Run(Command::CycleLengthScale)),
        },
        Slot::Snap => mk(
            "magnet",
            crate::tr!("吸附到边缘（按住 ⌘ 临时取反）", "Snap to edges (hold ⌘ to toggle temporarily)"),
            ToolbarAction::ToggleSnap,
            s.snap,
        ),
        Slot::Loupe => {
            let icon = if s.loupe == LoupeMode::Docked { "pin" } else { "zoom-in" };
            let hint = crate::trf!(
                "{}，点击{}  Z / ⌃⌥Z（右键换位置，滚轮倍率，⌘L 锁定）",
                "{}. Click to turn {}  Z / ⌃⌥Z (right-click moves it, scroll to zoom, ⌘L to lock)",
                s.loupe.label(),
                if s.loupe_on() { crate::tr!("关闭", "off") } else { crate::tr!("打开", "on") }
            );
            ToolbarButton {
                tint: if s.loupe_on() { Tint::Normal } else { Tint::Dim },
                secondary: Some(ToolbarAction::MoveLoupe),
                ..mk(icon, &hint, ToolbarAction::Run(Command::ToggleLoupe), s.loupe_on())
            }
        }
        Slot::Lock => {
            let (icon, hint) = if s.guides_locked {
                ("lock", crate::tr!("参考线已锁定，点击解锁", "Guides locked. Click to unlock"))
            } else {
                (
                    "lock-open",
                    crate::tr!("锁定参考线（防误拖、误删）", "Lock guides (prevents accidental moves and deletes)"),
                )
            };
            mk(icon, hint, ToolbarAction::ToggleLock, s.guides_locked)
        }
        Slot::Eye => {
            let icon = if r.visible { "eye" } else { "eye-off" };
            mk(
                icon,
                crate::tr!("显示 / 隐藏全部标注  ⌃⌥L", "Show / hide all markings  ⌃⌥L"),
                ToolbarAction::Run(Command::ToggleVisible),
                false,
            )
        }
        Slot::Undo => mk(
            "undo-2",
            crate::tr!("撤销  ⌘Z（重做 ⇧⌘Z）", "Undo  ⌘Z (redo ⇧⌘Z)"),
            ToolbarAction::Run(Command::Undo),
            false,
        ),
        Slot::Clear => ToolbarButton {
            secondary: Some(ToolbarAction::Run(Command::ClearAnnotations)),
            ..mk(
                "trash",
                crate::tr!(
                    "清空线、框和标注  ⌃⌥⌫（右键只清空标注）",
                    "Clear guides, boxes and annotations  ⌃⌥⌫ (right-click clears annotations only)"
                ),
                ToolbarAction::Run(Command::ClearAll),
                false,
            )
        },
        Slot::Design => match r.current_design() {
            None if r.designs.is_empty() => mk(
                "image",
                crate::tr!(
                    "叠加设计稿：选择图片，或把 PNG 拖到工具栏上",
                    "Design overlay: choose an image, or drag a PNG onto the toolbar"
                ),
                ToolbarAction::Run(Command::ToggleDesign),
                false,
            ),
            shown => ToolbarButton {
                tint: if shown.is_some() { Tint::Normal } else { Tint::Dim },
                secondary: Some(ToolbarAction::RemoveDesigns),
                ..mk(
                    "image",
                    crate::tr!(
                        "显示 / 隐藏钉图和设计稿  ⇧F3（右键全部移除）",
                        "Show / hide pins and the design  ⇧F3 (right-click removes them all)"
                    ),
                    ToolbarAction::Run(Command::ToggleDesign),
                    shown.is_some(),
                )
            },
        },
        Slot::Grid => {
            let hint = crate::trf!("{}，点击切换  ⌃⌥G", "{}. Click to switch  ⌃⌥G", s.grid.label());
            mk("layout-grid", &hint, ToolbarAction::Run(Command::CycleGrid), s.grid.is_on())
        }
        Slot::Export => mk(
            "camera",
            crate::tr!(
                "截图  F1：单击高亮的元素 / 窗口，或拖出区域；1–9 画标注，Return 确认，⌘T 钉到屏幕（⇧F1 整屏直接存文件）",
                "Capture  F1: click a highlighted element or window, or drag a region; 1–9 to draw, Return confirms, ⌘T pins it (⇧F1 saves the full screen to a file)"
            ),
            ToolbarAction::Run(Command::Export),
            r.exporting() || r.capturing(),
        ),
        Slot::Prefs => mk(
            "settings-2",
            crate::tr!(
                "设置（单位、网格参数、截图保存位置、开机启动、快捷键）",
                "Settings (units, grid, capture folder, Open at Login, shortcuts)"
            ),
            ToolbarAction::OpenPreferences,
            false,
        ),
        Slot::Orient => {
            mk("rotate-cw", crate::tr!("横放 / 竖放", "Horizontal / vertical"), ToolbarAction::ToggleOrientation, false)
        }
        Slot::Collapse => {
            mk("minimize-2", crate::tr!("收起工具栏", "Collapse toolbar"), ToolbarAction::ToggleCollapsed, false)
        }
        Slot::Expand => {
            mk("maximize-2", crate::tr!("展开工具栏", "Expand toolbar"), ToolbarAction::ToggleCollapsed, false)
        }
        Slot::Hide => mk(
            "x",
            crate::tr!(
                "隐藏工具栏（从菜单栏图标再打开；退出 Onspec 用 ⌃⌥Q）",
                "Hide toolbar (show it again from the menu bar icon; ⌃⌥Q quits Onspec)"
            ),
            ToolbarAction::HideToolbar,
            false,
        ),
        Slot::Warning => {
            let hint = match &r.capture {
                CaptureState::Unavailable(reason) => reason.to_string(),
                _ => crate::tr!("屏幕录制", "Screen Recording").into(),
            };
            ToolbarButton { tint: Tint::Warn, ..mk("triangle-alert", &hint, ToolbarAction::OpenSettings, false) }
        }
    };
    let (name, pressed) = spoken(slot, r);
    ToolbarSlot::Button(ToolbarButton { name, pressed, ..button })
}

/// 读屏念的名字，和开关的状态（不是开关的为 None）。
fn spoken(slot: Slot, r: &Ruler) -> (String, Option<bool>) {
    let s = &r.settings;
    let (name, pressed) = match slot {
        // 不是按钮
        Slot::Grip | Slot::Sep => ("", None),
        Slot::Tool(tool) => (tool.label(), Some(r.visible && r.tool == tool)),
        Slot::Unit => return (crate::trf!("单位：{}", "Units: {}", r.unit().label()), None),
        Slot::Snap => (crate::tr!("吸附到边缘", "Snap to edges"), Some(s.snap)),
        Slot::Loupe => (crate::tr!("放大镜", "Magnifier"), Some(s.loupe_on())),
        Slot::Lock => (crate::tr!("锁定参考线", "Lock guides"), Some(s.guides_locked)),
        Slot::Eye => (crate::tr!("显示全部标注", "Show all markings"), Some(r.visible)),
        Slot::Undo => (crate::tr!("撤销", "Undo"), None),
        Slot::Clear => (crate::tr!("清空线、框和标注", "Clear guides, boxes and annotations"), None),
        Slot::Design => (crate::tr!("设计稿", "Design overlay"), Some(r.current_design().is_some())),
        Slot::Grid => return (s.grid.label().to_string(), Some(s.grid.is_on())),
        Slot::Export => (crate::tr!("截图", "Capture"), None),
        Slot::Prefs => (crate::tr!("设置", "Settings"), None),
        Slot::Orient => (crate::tr!("横放 / 竖放", "Horizontal / vertical"), None),
        Slot::Collapse => (crate::tr!("收起工具栏", "Collapse toolbar"), None),
        Slot::Expand => (crate::tr!("展开工具栏", "Expand toolbar"), None),
        Slot::Hide => (crate::tr!("隐藏工具栏", "Hide toolbar"), None),
        Slot::Warning => (crate::tr!("屏幕录制不可用", "Screen Recording unavailable"), None),
    };
    (name.to_owned(), pressed)
}

/// 贴着工具栏画在覆盖层上的东西：按钮说明（悬停时）或刚才那下操作的结果。画在工具栏所在的屏上；
/// 工具栏隐藏时画在光标所在屏的顶部居中（用快捷键的人唯一的反馈就是 toast）。
pub fn chrome(r: &Ruler, index: usize, screen: &Screen) -> Option<Prim> {
    if index != r.chrome_screen() {
        return None;
    }
    // toast 优先：点了按钮之后要看到结果，而不是按钮说明
    // 屏幕顶上正说着别的，说明可能正好压在一起：等它说完
    let quiet = r.announcement().is_some_and(|(_, at)| at == index);
    let hint =
        if r.toolbar.over && !quiet { r.toolbar.hint.as_deref().map(crate::model::shortcuts::fill) } else { None };
    let toast = r.shown_toast().filter(|t| t.place == ToastPlace::Toolbar);
    let text = toast.map(|t| t.text.clone()).or(hint)?;
    let w = crate::model::labels::estimate_width(&text) + 8.0;
    let (x, y) =
        toast_origin(toolbar_on(r, screen), r.settings.toolbar_vertical, screen.size(), screen.top_safe, (w, TOAST_H));
    let Rect { x, y, .. } = r.clear_of_line(index, Rect::new(x, y, w, TOAST_H));
    Some(notice_label(x, y, TOAST_H, (12.0, Weight::Normal), text))
}

/// 应用自己的事（有新版本、更新好了）：屏幕顶部居中，字比 `chrome` 的大一号；工具栏正好在那儿就让开。
pub fn announcement(r: &Ruler, index: usize, screen: &Screen) -> Option<Prim> {
    const H: f32 = 32.0;
    const SIZE: f32 = 14.0;
    let (toast, _) = r.announcement().filter(|(_, at)| *at == index)?;
    let text = crate::platform::mac::text_width(&toast.text, SIZE)
        .unwrap_or_else(|| crate::model::labels::estimate_width(&toast.text) * SIZE / 12.0);
    let w = text + 2.0 * NOTICE_PAD;
    let (x, y) = toast_origin(None, false, screen.size(), screen.top_safe, (w, H));
    let toolbar = toolbar_on(r, screen).filter(|_| r.toolbar_screen() == Some(index));
    let rect = clear_of_toolbar(Rect::new(x, y, w, H), toolbar, screen.size());
    let Rect { x, y, .. } = r.clear_of_line(index, rect);
    Some(notice_label(x, y, H, (SIZE, Weight::Medium), toast.text.clone()))
}

/// 屏幕上的工具栏，换成 `screen` 的屏内坐标。
fn toolbar_on(r: &Ruler, screen: &Screen) -> Option<(f32, f32, f32, f32)> {
    let f = r.toolbar_anchor()?;
    Some(((f.x - screen.frame.x) as f32, (f.y - screen.frame.y) as f32, f.w as f32, f.h as f32))
}

/// 顶部居中的提示压住工具栏时：横条挪到下面，竖条挪到右边（放不下就左边）。
fn clear_of_toolbar(at: Rect, toolbar: Option<(f32, f32, f32, f32)>, (sw, _): (f32, f32)) -> Rect {
    let Some((x, y, w, h)) = toolbar else { return at };
    if !at.overlaps(&Rect::new(x, y, w, h)) {
        return at;
    }
    if h <= w {
        return Rect { y: y + h + 8.0, ..at };
    }
    let right = x + w + 8.0;
    Rect { x: if right + at.w <= sw { right } else { (x - 8.0 - at.w).max(0.0) }, ..at }
}

/// 提示的文字离底色左右边多远。
const NOTICE_PAD: f32 = 10.0;

fn notice_label(x: f32, y: f32, h: f32, (size, weight): (f32, Weight), text: String) -> Prim {
    Prim::Label(Label {
        x,
        y,
        h,
        min_w: 0.0,
        pad_x: NOTICE_PAD,
        radius: 6.0,
        bg: Color::rgba(BG),
        fg: Color::rgb(0xFFFFFF),
        size,
        weight,
        text,
    })
}

const TOAST_H: f32 = 26.0;

/// toast 的左上角（屏内坐标）。`toolbar` 是屏幕上的工具栏（屏内 x, y, w, h）：横放时贴在下方（放不下就上方），
/// 竖放时贴在右侧（放不下就左侧）；没有工具栏时放在屏幕顶部居中、刘海和菜单栏下面。
fn toast_origin(
    toolbar: Option<(f32, f32, f32, f32)>,
    vertical: bool,
    (sw, sh): (f32, f32),
    top_safe: f32,
    (w, h): (f32, f32),
) -> (f32, f32) {
    let Some((tx, ty, tw, th)) = toolbar else { return (((sw - w) / 2.0).max(0.0), top_safe + 8.0) };
    if vertical {
        let x = if tx + tw + 8.0 + w <= sw { tx + tw + 8.0 } else { tx - 8.0 - w };
        (x.max(0.0), ty.min(sh - h).max(0.0))
    } else {
        let y = if ty + th + 8.0 + h <= sh { ty + th + 8.0 } else { ty - 8.0 - h };
        (tx.min(sw - w).max(0.0), y.max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::store::Saved;

    fn buttons(model: &ToolbarModel) -> Vec<&ToolbarButton> {
        model
            .slots
            .iter()
            .filter_map(|s| match s {
                ToolbarSlot::Button(b) => Some(b),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn current_tool_button_is_the_only_active_tool() {
        let mut r = Ruler::new(Saved::default(), None);
        r.tool = Tool::Box;
        let model = toolbar_model(&r);
        let active: Vec<ToolbarAction> = buttons(&model)
            .into_iter()
            .filter(|b| b.active && matches!(b.action, ToolbarAction::Run(Command::SelectTool(_))))
            .map(|b| b.action)
            .collect();
        assert_eq!(active, [ToolbarAction::Run(Command::SelectTool(Tool::Box))]);
        // 隐藏全部标注时没有工具常亮
        r.visible = false;
        let tools_lit = buttons(&toolbar_model(&r))
            .into_iter()
            .any(|b| b.active && matches!(b.action, ToolbarAction::Run(Command::SelectTool(_))));
        assert!(!tools_lit);
    }

    #[test]
    fn every_button_has_a_name_and_switches_say_whether_they_are_on() {
        let mut r = Ruler::new(Saved::default(), None);
        r.capture = CaptureState::Unavailable(crate::msg!("没有授权", "Not allowed"));
        r.settings.snap = false;
        for collapsed in [false, true] {
            r.settings.toolbar_collapsed = collapsed;
            let model = toolbar_model(&r);
            for b in buttons(&model) {
                assert!(!b.name.is_empty(), "{:?} 没有名字", b.action);
            }
        }
        r.settings.toolbar_collapsed = false;
        let snap = |r: &Ruler| {
            let model = toolbar_model(r);
            buttons(&model).into_iter().find(|b| b.action == ToolbarAction::ToggleSnap).and_then(|b| b.pressed)
        };
        assert_eq!(snap(&r), Some(false));
        r.settings.snap = true;
        assert_eq!(snap(&r), Some(true));
        let undo = toolbar_model(&r);
        let undo = buttons(&undo).into_iter().find(|b| b.action == ToolbarAction::Run(Command::Undo));
        assert_eq!(undo.map(|b| b.pressed), Some(None), "撤销不是开关");
    }

    #[test]
    fn capture_warning_button_only_when_capture_is_unavailable() {
        let mut r = Ruler::new(Saved::default(), None);
        let warning = |r: &Ruler| buttons(&toolbar_model(r)).into_iter().find(|b| b.tint == Tint::Warn).cloned();
        assert_eq!(warning(&r), None, "采集闲置时不警告");
        let reason = crate::msg!("没有屏幕录制授权", "No Screen Recording permission");
        r.capture = CaptureState::Unavailable(reason.clone());
        let button = warning(&r).expect("采集不可用时有警告按钮");
        assert_eq!((button.face, button.action), (Face::Icon("triangle-alert"), ToolbarAction::OpenSettings));
        assert_eq!(button.hint, reason.to_string(), "说明里写不可用的原因");
        // 尺寸和按钮一致：多出一个按钮的宽度
        let (with, _) = size(&r.settings, true);
        let (without, _) = size(&r.settings, false);
        assert_eq!(with - without, (BTN + GAP) as f64);
    }

    #[test]
    fn toast_sits_by_the_toolbar_or_tops_the_screen_when_it_is_hidden() {
        let screen = (1512.0, 982.0);
        // 工具栏隐藏：顶部居中，不是左边缘在屏幕正中
        assert_eq!(toast_origin(None, false, screen, 38.0, (200.0, 26.0)), (656.0, 46.0));
        // 横放在顶部：贴在下方，左边与工具栏对齐
        assert_eq!(toast_origin(Some((300.0, 46.0, 600.0, 40.0)), false, screen, 38.0, (200.0, 26.0)), (300.0, 94.0));
        // 横放在底部：放不下就放上方
        assert_eq!(toast_origin(Some((300.0, 940.0, 600.0, 40.0)), false, screen, 38.0, (200.0, 26.0)), (300.0, 906.0));
        // 竖放在右边缘：放到左侧
        assert_eq!(
            toast_origin(Some((1470.0, 100.0, 40.0, 500.0)), true, screen, 38.0, (200.0, 26.0)),
            (1262.0, 100.0)
        );
    }

    #[test]
    fn announcements_top_the_screen_and_step_aside_for_the_toolbar() {
        let screen = (1512.0, 982.0);
        let at = Rect::new(656.0, 46.0, 200.0, 32.0);
        let place = |toolbar| {
            let r = clear_of_toolbar(at, toolbar, screen);
            (r.x, r.y)
        };
        assert_eq!(place(None), (656.0, 46.0));
        assert_eq!(place(Some((100.0, 400.0, 600.0, 40.0))), (656.0, 46.0), "工具栏在别处");
        assert_eq!(place(Some((456.0, 46.0, 600.0, 40.0))), (656.0, 94.0), "横条就在顶部居中：放到它下面，仍然居中");
        assert_eq!(place(Some((700.0, 46.0, 40.0, 600.0))), (748.0, 46.0), "竖条：放到右边");
    }

    #[test]
    fn results_of_actions_stay_by_the_toolbar_and_announcements_do_not() {
        use crate::ruler::Toast;
        let mut r = Ruler::new(Saved::default(), None);
        let frame = crate::platform::mac::Rect { x: 0.0, y: 0.0, w: 1512.0, h: 982.0 };
        let screen = Screen::for_test("screen-0", frame, 2.0);
        r.screens.push(Screen::for_test("screen-0", frame, 2.0));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        for (place, by_toolbar) in [(ToastPlace::Toolbar, true), (ToastPlace::Top { screen: 0 }, false)] {
            r.toast = Some(Toast { text: "好了".into(), until, place });
            assert_eq!(chrome(&r, r.chrome_screen(), &screen).is_some(), by_toolbar, "{place:?}");
            assert_eq!(announcement(&r, 0, &screen).is_some(), !by_toolbar, "{place:?}");
        }
        r.toolbar.over = true;
        r.toolbar.hint = Some("撤销".into());
        assert!(chrome(&r, 0, &screen).is_none(), "顶上说着时不出按钮说明，免得压在一起");
        r.toast = Some(Toast { text: "好了".into(), until, place: ToastPlace::Top { screen: 5 } });
        assert!(announcement(&r, 0, &screen).is_some(), "那块屏拔掉了，改到第一块");
        r.toast = None;
        assert!(chrome(&r, 0, &screen).is_some());
    }
}
