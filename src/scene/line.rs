//! 晾衣绳某一刻的样子：绳、木扣、照片、夹子。纯数据，坐标是全局逻辑点（主屏左上为原点，y 向下）。
//!
//! 怎么动由 `ruler::clothesline::stage` 算，怎么画由 `platform::line_view` 决定：它有自己的窗口，
//! 不经过覆盖层，每一帧只改图层的位置和变换。

use crate::model::geom::Rect;
use crate::model::images::{Image, ImageId};

/// 夹子刷的漆，按截图的主色挑（见 `ruler::clothesline::card`）；没有明显颜色的是原木。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Paint {
    #[default]
    Wood,
    Clay,
    Honey,
    Sage,
    Sky,
    Plum,
}

/// 照片在画面里的身份。同一张图可能同时有两张：绳上挂着的，和正飞去屏幕上的那份。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PhotoKey {
    Hung(ImageId),
    /// 从绳上取下来的副本，或摘掉后正落下的；数字每次不同。
    Loose(u64),
}

/// 纸上右上角的 ✕：出现了多少（0–1），光标在不在它上面。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RemoveButton {
    pub shown: f32,
    pub hot: bool,
}

/// 一张照片此刻的样子。
#[derive(Clone, Debug, PartialEq)]
pub struct PhotoPose {
    pub key: PhotoKey,
    /// 画哪份像素；None 时图片那一块是空的，露出后面真实的屏幕（刚起飞、画面还没截回来）。
    pub picture: Option<Image>,
    /// 没缩放时纸的大小，和图片在纸上的位置（逻辑点，相对纸的左上角）。
    pub paper: (f32, f32),
    pub window: Rect,
    /// 纸上 `anchor` 这一点（宽、高的几分之几）落在屏幕的 `at`；缩放、旋转、翻转都绕着它。
    pub at: (f32, f32),
    pub anchor: (f32, f32),
    pub scale: f32,
    /// 顺时针转多少度。
    pub angle: f32,
    /// 绕横轴翻多少度（正为下沿朝外），绕竖轴翻多少度（正为右沿朝里）；带透视。
    pub pitch: f32,
    pub twist: f32,
    pub alpha: f32,
    /// 白边和影子的不透明度：放到屏幕上时褪掉，只剩图片。
    pub frame: f32,
    /// 离背景多高：0 挂着，1 拿在手里。越高影子越大越软。
    pub lift: f32,
    /// 图片上的一层白（快门的闪光）。
    pub flash: f32,
    /// 斜着扫过照片的高光走到哪（0–1 从左上到右下）；在这之外就是没有。
    pub shine: f32,
    /// 白边下沿的小字（左、右）和它们的不透明度。
    pub caption: (String, String),
    pub caption_alpha: f32,
    pub remove: Option<RemoveButton>,
}

/// 一只夹子：`at` 是夹在绳上的那一点。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipPose {
    pub at: (f32, f32),
    pub angle: f32,
    /// 横、竖的缩放（咬住时压扁一下再弹回来）。
    pub scale: (f32, f32),
    pub alpha: f32,
    pub paint: Paint,
    /// 画在前几张照片上面：夹着第 3 张的是 3，从第 4 张起会盖住它。
    pub above: usize,
}

/// 绳头的木扣。右边那个在光标靠近时长大，变成收起按钮。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knob {
    pub at: (f32, f32),
    /// 直径。
    pub size: f32,
    /// 「收起」的箭头出现了多少（0–1）。
    pub icon: f32,
    pub hot: bool,
    pub alpha: f32,
}

/// 夹子咬住时崩出来的几道短线：中心，走到哪了（0–1）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spark {
    pub at: (f32, f32),
    pub t: f32,
}

/// 收起时角上的张数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Badge {
    pub at: (f32, f32),
    pub count: usize,
    pub scale: f32,
    pub alpha: f32,
    /// 同 `ClipPose::above`。
    pub above: usize,
}

/// 整根绳的一帧；后面的画在上面。空的（`Default`）就是什么都不画。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineFrame {
    /// 绳的不透明度：显示、藏起来的途中淡入淡出。
    pub alpha: f32,
    /// 绳的走向，从左到右的采样点；没有绳时为空。
    pub rope: Vec<(f32, f32)>,
    pub knobs: Vec<Knob>,
    pub photos: Vec<PhotoPose>,
    pub clips: Vec<ClipPose>,
    pub sparks: Vec<Spark>,
    pub badge: Option<Badge>,
}
