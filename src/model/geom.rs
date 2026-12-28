//! 和界面框架无关的值类型：模型（`ruler`）只用这些，具体怎么显示由界面层换算。

/// 覆盖层上的光标样式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cursor {
    #[default]
    Arrow,
    Crosshair,
    OpenHand,
    ClosedHand,
    ResizeLeftRight,
    ResizeUpDown,
    /// 左上—右下斜向改大小。
    ResizeNwse,
    /// 右上—左下斜向改大小。
    ResizeNesw,
}

/// 屏内矩形（逻辑点，左上为原点）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// 含边界。
    pub fn contains(&self, p: (f32, f32)) -> bool {
        p.0 >= self.x && p.0 <= self.x + self.w && p.1 >= self.y && p.1 <= self.y + self.h
    }
}
