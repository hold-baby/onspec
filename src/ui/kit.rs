//! 设置窗、欢迎窗共用的颜色和小部件（分段按钮、开关、步进器都是自己画的，
//! 不用 nsh-base 的同名组件：那套是系统风格，和 Onspec 的深色面板、尺寸对不上）。

use nsh_core::LineHeight;
use nsh_core::prelude::*;

use crate::ui::motion::Eased;

/// 窗口底色。
pub const BG: u32 = 0x1C1C1E;
/// 一行设置、一块说明的底色。
pub const PANEL: u32 = 0x2C2C2E;
pub const ACTIVE: u32 = 0x0A84FF;
pub const TEXT: u32 = 0xF2F2F7;
pub const DIM: u32 = 0x8E8E93;
pub const WARN: u32 = 0xFFD60A;
pub const OK: u32 = 0x30D158;
/// 按钮、分段控件的浅底。
pub const FILL: u32 = 0xFFFFFF14;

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
