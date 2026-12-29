//! 设置窗、欢迎窗共用的颜色和小部件（分段按钮、开关、步进器都是自己画的，
//! 不用 nsh-base 的同名组件：那套是系统风格，和 Onspec 的深色面板、尺寸对不上）。

use nsh_core::keyboard::KeyCapture;
use nsh_core::keymap::Keystroke;
use nsh_core::prelude::*;
use nsh_core::{Checked, LineHeight};

use crate::ui::motion::Eased;

// 应用自己的窗口（设置窗、欢迎窗、识别文字的结果框）共用这一套深色，颜色只在这里定。
/// 窗口底色；窗口层也用它铺 NSWindow 的底，免得打开时先闪一下别的颜色。
pub const BG: u32 = 0x0B0F13;
/// 设置窗侧栏：底色、选中的行、悬停的行。
pub const SIDEBAR: u32 = 0x0F1217;
pub const SIDEBAR_SELECTED: u32 = 0x191D22;
pub const SIDEBAR_HOVER: u32 = 0x15191E;
/// 卡片：一组设置、一块说明。
pub const CARD: u32 = 0x12161A;
pub const SEPARATOR: u32 = 0x26292D;
pub const TEXT: u32 = 0xE1EAF1;
/// 次要的字：说明、版本号。在 `BG`、`CARD` 上的对比度都过 4.5。
pub const SECONDARY: u32 = 0x8A9096;
pub const WARN: u32 = 0xFFD60A;
pub const OK: u32 = 0x30D158;
/// 开着的开关、选中的圈、链接。
pub const ACCENT: u32 = 0x0676FD;
/// 普通按钮、键帽。
pub const BUTTON: u32 = 0x22262A;
pub const BUTTON_HOVER: u32 = 0x2D3237;
pub const BUTTON_PRESSED: u32 = 0x3A4046;
pub const TOGGLE_OFF: u32 = 0x292D30;
/// 分段按钮：底槽、选中的那段、悬停的那段、没选中的字。
pub const SEGMENT_TRACK: u32 = 0x24282C;
pub const SEGMENT_ON: u32 = 0x41464B;
pub const SEGMENT_HOVER: u32 = 0x2E3338;
pub const SEGMENT_TEXT: u32 = 0xC2C8CE;
/// 数值框。
pub const FIELD: u32 = 0x1C1D20;
pub const FIELD_BORDER: u32 = 0x2B2D30;

/// 上面有字的蓝底（主按钮、选中的分类、正在录的键帽）：比 `ACCENT` 深，三种状态下白字的对比度都过 4.5。
pub const PRIMARY: u32 = 0x0862CE;
pub const PRIMARY_HOVER: u32 = 0x0A6BE0;
pub const PRIMARY_PRESSED: u32 = 0x0654B0;
pub const ON_PRIMARY: u32 = 0xFFFFFF;
/// 悬停时的链接。
pub const LINK_HOVER: u32 = 0x5AA9FF;
/// 键盘焦点环。
pub const FOCUS: u32 = 0x5AA9FF;

/// 行高：字号的 φ 倍，两个窗口的行距照它。
pub const LINE: LineHeight = LineHeight::Multiple(1.618);

/// 一段文字：字号、颜色。
pub fn label(content: impl Into<String>, size: f32, color: u32) -> Text {
    text(content.into()).text_size(px(size)).text_color(rgb(color))
}

/// 一段字号 12、颜色继承的文字。
pub fn small(content: impl Into<String>) -> Text {
    text(content.into()).text_size(px(12.0))
}

/// 横排的容器（NSH 的 `view` 默认竖排）。
pub fn row() -> View {
    view().flex_row()
}

/// 竖排的容器。
pub fn column() -> View {
    view().flex_col()
}

/// 选中时换颜色、变粗的一行文字，粗细两份叠着互换浓淡。占位一直按粗的那份算：选中前后宽度不变，旁边的不会跟着挪。
pub fn emphasized(content: &str, size: f32, on: bool, (lit, plain): (u32, u32), weight: FontWeight) -> View {
    let shown = |shown: bool| if shown { 1.0 } else { 0.0 };
    let bold = label(content, size, lit).font_weight(weight).opacity(shown(on)).eased_all();
    let thin = label(content, size, plain).whitespace_nowrap().opacity(shown(!on)).eased_all();
    let thin = row().absolute().top(px(0.0)).left(px(0.0)).size_full().child(thin);
    // 读屏只念一份
    view().child(bold).child(thin.accessibility_elements_hidden(true))
}

/// 键盘焦点环：画在外面，和控件隔 2pt；只有用键盘移过来时才显示。
pub fn focus_ring(el: View) -> View {
    el.focus_visible(|s| s.outline(px(2.0)).outline_offset(px(2.0)).outline_color(rgb(FOCUS)))
}

/// 按钮：松开时才触发（移开再松就是取消），Tab 能停，Return、空格、读屏都能按。
/// 所有能点的东西都从这里过，不要直接用 `on_press_down`：那个一按下就触发，键盘和读屏也够不着。
pub fn pressable(el: View, name: impl Into<String>, action: impl Fn(&PressEvent) + 'static) -> View {
    focus_ring(el).role(AccessibilityRole::Button).label(name.into()).on_press(move |e: &PressEvent| action(e))
}

/// 方向键在一组里挪了一下。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Arrow {
    Up,
    Down,
    Left,
    Right,
}

impl Arrow {
    fn from_code(code: &str) -> Option<Self> {
        Some(match code {
            "ArrowUp" => Self::Up,
            "ArrowDown" => Self::Down,
            "ArrowLeft" => Self::Left,
            "ArrowRight" => Self::Right,
            _ => return None,
        })
    }

    /// 在一排或一列选项里：往前一个还是往后一个。
    pub fn offset(self) -> i32 {
        match self {
            Self::Up | Self::Left => -1,
            Self::Down | Self::Right => 1,
        }
    }
}

/// 整组只占一个 Tab 停靠点，里面用方向键挪：分段按钮、色点、侧栏、步进器。`moved` 的第二个参数是有没有按着 ⇧。
/// 方向键由这一组吃掉，不会再去滚动页面。
pub fn arrow_group(el: View, moved: impl Fn(Arrow, bool) + 'static) -> View {
    let keys = ["up", "down", "left", "right", "shift+up", "shift+down", "shift+left", "shift+right"];
    let keys = keys.iter().filter_map(|k| Keystroke::parse_with(k, true).ok());
    focus_ring(el).focusable(true).capture_keys(KeyCapture::keys(keys)).on_key_down(move |e: &KeyEvent| {
        let m = e.modifiers;
        if let Some(arrow) = Arrow::from_code(&e.code).filter(|_| !(m.cmd || m.ctrl || m.alt)) {
            moved(arrow, m.shift);
        }
    })
}

/// 从 `selected` 挪 `offset` 个之后是第几个；到头就停住（None），一个都没选中时从第一个开始。
pub fn step_index(selected: Option<usize>, offset: i32, count: usize) -> Option<usize> {
    let next = match selected {
        Some(i) => i.checked_add_signed(offset as isize)?,
        None => 0,
    };
    (next < count).then_some(next)
}

/// 开关的状态，给读屏用。
pub fn checked(on: bool) -> Checked {
    if on { Checked::True } else { Checked::False }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::color::contrast_ratio;

    #[test]
    fn arrows_stop_at_both_ends_and_start_from_the_first() {
        assert_eq!(step_index(Some(1), Arrow::Right.offset(), 3), Some(2));
        assert_eq!(step_index(Some(2), Arrow::Down.offset(), 3), None);
        assert_eq!(step_index(Some(0), Arrow::Left.offset(), 3), None);
        assert_eq!(step_index(None, Arrow::Up.offset(), 3), Some(0));
        assert_eq!(step_index(None, 1, 0), None);
    }

    fn contrast(a: u32, b: u32) -> f64 {
        let rgb = |c: u32| [(c >> 16) as u8, (c >> 8) as u8, c as u8];
        contrast_ratio(rgb(a), rgb(b))
    }

    #[test]
    fn text_is_readable_on_every_background_it_sits_on() {
        for (what, ink, ground) in [
            ("主按钮", ON_PRIMARY, PRIMARY),
            ("主按钮悬停", ON_PRIMARY, PRIMARY_HOVER),
            ("主按钮按下", ON_PRIMARY, PRIMARY_PRESSED),
            ("次要的字", SECONDARY, BG),
            ("侧栏里次要的字", SECONDARY, SIDEBAR),
            ("卡片里次要的字", SECONDARY, CARD),
            ("按钮上的字", TEXT, BUTTON_PRESSED),
            ("提醒", WARN, CARD),
            ("链接", ACCENT, BG),
            ("链接悬停", LINK_HOVER, BG),
            ("工具栏上常亮的文字按钮", TEXT, PRIMARY),
        ] {
            let ratio = contrast(ink, ground);
            assert!(ratio >= 4.5, "{what} 只有 {ratio:.2}");
        }
        for ground in [BG, SIDEBAR, CARD] {
            assert!(contrast(FOCUS, ground) >= 3.0, "焦点环看不清");
        }
    }
}
