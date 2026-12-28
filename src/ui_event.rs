//! 界面层交给模型的输入：覆盖层上的鼠标、工具栏上的按钮和拖放。界面层只把事件原样转过来，
//! 落到哪个按钮、哪个标签、算不算一档滚轮，都由模型判断（`Ruler::handle`）。

use std::path::PathBuf;

use crate::platform::mac::Mods;
use crate::ruler::ToolbarAction;

/// 滚轮的一次滚动。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WheelDelta {
    /// 触控板等精确滚动：逻辑点。
    Points(f32),
    /// 普通鼠标滚轮：行数。
    Lines(f32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiEvent {
    /// 覆盖层上按下左键：`at` 是这块屏里的坐标（逻辑点），`clicks` 是连击次数，`mods` 是按下那一刻的修饰键。
    Down { screen: usize, at: (f32, f32), clicks: usize, mods: Mods },
    /// 覆盖层上松开左键。
    Up,
    /// 覆盖层上按下右键。
    Right { screen: usize, at: (f32, f32) },
    /// 覆盖层上按下中键（滚轮）。
    Middle { screen: usize, at: (f32, f32) },
    /// 覆盖层上滚轮（竖直方向，向上为正）。`mods` 是滚动那一刻的修饰键。
    Wheel { delta: WheelDelta, mods: Mods },
    /// 点了工具栏按钮（右键给的是按钮的第二个动作）。
    Toolbar(ToolbarAction),
    /// 光标进出工具栏按钮：按钮说明，离开时为 None。
    ToolbarHint(Option<String>),
    /// 把文件拖到工具栏上（只用第一个）。
    DropFiles(Vec<PathBuf>),
}
