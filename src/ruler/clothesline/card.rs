//! 一张截图做成什么样的照片：拍立得相纸（下沿的白边宽一些）、缩略图、夹子的颜色。

use image::{ImageBuffer, RgbaImage};

use crate::model::design;
use crate::model::geom::Rect;
use crate::model::images::{Image, Rgba};
use crate::scene::line::Paint;

/// 相纸上图片的最大尺寸，上左右的白边、下沿的白边，相纸的最小尺寸（都是逻辑点）。
const PICTURE: (f32, f32) = (128.0, 84.0);
const MARGIN: f32 = 5.0;
const CHIN: f32 = 15.0;
const MIN_PAPER: (f32, f32) = (56.0, 48.0);
/// 缩略图每点几个像素：Retina 屏上放大到两倍仍然清楚。
const THUMB_DENSITY: f32 = 4.0;
/// 飞的时候画原图，但长边不超过这么多像素：再大看不出来，只是交给系统时更慢。
const FLIGHT_SIDE: u32 = 2560;

/// 相纸的大小，和图片在上面的位置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Card {
    pub paper: (f32, f32),
    pub window: Rect,
}

impl Card {
    /// `size` 是截图的逻辑尺寸：等比缩进相纸里，小图不放大；太扁、太窄的居中贴在最小的相纸上。
    pub fn new((w, h): (f32, f32)) -> Self {
        let k = (PICTURE.0 / w.max(1.0)).min(PICTURE.1 / h.max(1.0)).min(1.0);
        let (pw, ph) = ((w * k).round().max(1.0), (h * k).round().max(1.0));
        let paper = ((pw + 2.0 * MARGIN).max(MIN_PAPER.0), (ph + MARGIN + CHIN).max(MIN_PAPER.1));
        let window = Rect::new((paper.0 - pw) / 2.0, MARGIN + (paper.1 - MARGIN - CHIN - ph) / 2.0, pw, ph);
        Self { paper, window }
    }
}

/// 照片的像素和夹子的颜色。
pub struct Developed {
    pub thumb: Rgba,
    pub paint: Paint,
}

/// 缩成缩略图，顺便看看它是什么颜色。
pub fn develop(w: u32, h: u32, rgba: &[u8], scale: f32) -> Option<Developed> {
    if w == 0 || h == 0 {
        return None;
    }
    let source: ImageBuffer<image::Rgba<u8>, &[u8]> = ImageBuffer::from_raw(w, h, rgba)?;
    let window = Card::new((w as f32 / scale, h as f32 / scale)).window;
    // 不放大：小图原样用
    let side = |points: f32, full: u32| ((points * THUMB_DENSITY).round() as u32).clamp(1, full);
    let mut thumb = image::imageops::thumbnail(&source, side(window.w, w), side(window.h, h));
    // 贴在白纸上：截窗口时圆角外面是透明的
    for p in thumb.pixels_mut() {
        let a = p.0[3] as u32;
        if a < 255 {
            for c in &mut p.0[..3] {
                *c = ((*c as u32 * a + 255 * (255 - a)) / 255) as u8;
            }
            p.0[3] = 255;
        }
    }
    let paint = paint(&thumb);
    Some(Developed { thumb: design::to_rgba(thumb), paint })
}

/// 飞的时候画的那份：原图，太大时缩到 `FLIGHT_SIDE`。
pub fn flight_picture(w: u32, h: u32, rgba: &std::sync::Arc<[u8]>) -> Option<Rgba> {
    let long = w.max(h);
    if long <= FLIGHT_SIDE {
        return Some(Rgba { w, h, px: rgba.clone() });
    }
    let source: ImageBuffer<image::Rgba<u8>, &[u8]> = ImageBuffer::from_raw(w, h, &rgba[..])?;
    let side = |v: u32| ((v as u64 * FLIGHT_SIDE as u64 / long as u64) as u32).max(1);
    Some(design::to_rgba(image::imageops::thumbnail(&source, side(w), side(h))))
}

/// 夹子的颜色跟着截图的主色走：按饱和度给每个像素的色相投票，票太少（整张都灰）就用原木。
fn paint(thumb: &RgbaImage) -> Paint {
    const PAINTS: [(f32, Paint); 6] = [
        (0.0, Paint::Clay),
        (42.0, Paint::Honey),
        (125.0, Paint::Sage),
        (210.0, Paint::Sky),
        (285.0, Paint::Plum),
        (360.0, Paint::Clay),
    ];
    let mut votes = [0.0f32; PAINTS.len()];
    for p in thumb.pixels() {
        let [r, g, b] = [p.0[0], p.0[1], p.0[2]].map(|v| v as f32 / 255.0);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let chroma = max - min;
        if chroma < 0.12 {
            continue;
        }
        let hue = 60.0
            * if max == r {
                ((g - b) / chroma).rem_euclid(6.0)
            } else if max == g {
                (b - r) / chroma + 2.0
            } else {
                (r - g) / chroma + 4.0
            };
        let nearest = (0..PAINTS.len())
            .min_by(|&a, &b| (PAINTS[a].0 - hue).abs().total_cmp(&(PAINTS[b].0 - hue).abs()))
            .unwrap_or(0);
        votes[nearest] += chroma;
    }
    votes[0] += votes[PAINTS.len() - 1];
    let best = (0..PAINTS.len() - 1).max_by(|&a, &b| votes[a].total_cmp(&votes[b])).unwrap_or(0);
    let enough = 0.012 * (thumb.width() * thumb.height()) as f32;
    if votes[best] > enough { PAINTS[best].1 } else { Paint::Wood }
}

/// 一张照片画出来要用到的东西。
#[derive(Clone, Debug, PartialEq)]
pub struct Print {
    pub card: Card,
    /// 缩略图；还没洗出来（刚按下截图）时没有。
    pub picture: Option<Image>,
    pub paint: Paint,
    /// 白边下沿写的：尺寸、时间。
    pub caption: (String, String),
}

impl Print {
    /// 洗好的一张；`size` 是截图的逻辑尺寸。小字另写。
    pub fn new(size: (f32, f32), developed: Developed) -> Self {
        let picture = Some(Image::new(developed.thumb));
        Self { card: Card::new(size), picture, paint: developed.paint, caption: Default::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_keep_a_usable_size_for_any_shape() {
        for size in [(1.0, 1.0), (4000.0, 10.0), (10.0, 4000.0), (3024.0, 1964.0), (300.0, 200.0)] {
            let c = Card::new(size);
            assert!(c.paper.0 >= MIN_PAPER.0 && c.paper.1 >= MIN_PAPER.1, "{size:?} {c:?}");
            assert!(c.paper.0 <= PICTURE.0 + 2.0 * MARGIN && c.paper.1 <= PICTURE.1 + MARGIN + CHIN, "{size:?} {c:?}");
            let w = c.window;
            assert!(w.x >= MARGIN && w.y >= MARGIN && w.y + w.h <= c.paper.1 - CHIN + 0.01, "{size:?} {c:?}");
        }
    }

    #[test]
    fn thumbnails_shrink_but_never_grow() {
        let big = develop(600, 400, &vec![9; 600 * 400 * 4], 2.0).unwrap().thumb;
        assert_eq!((big.w, big.h), (504, 336));
        let small = develop(40, 20, &[9; 40 * 20 * 4], 2.0).unwrap().thumb;
        assert_eq!((small.w, small.h), (40, 20));
        assert!(develop(0, 0, &[], 2.0).is_none());
    }

    #[test]
    fn transparent_corners_turn_white() {
        let thumb = develop(8, 8, &[0; 8 * 8 * 4], 1.0).unwrap().thumb;
        assert_eq!(thumb.get(0, 0), Some([255; 4]));
    }

    #[test]
    fn pegs_take_the_main_hue_of_the_capture() {
        let of = |rgb: [u8; 3]| {
            // 大半白底，一角有颜色：和一般的界面截图差不多
            let img = RgbaImage::from_fn(60, 40, |x, y| {
                let [r, g, b] = if x < 20 && y < 20 { rgb } else { [250; 3] };
                image::Rgba([r, g, b, 255])
            });
            paint(&img)
        };
        assert_eq!(of([230, 60, 50]), Paint::Clay);
        assert_eq!(of([235, 40, 90]), Paint::Clay, "偏紫的红仍算红");
        assert_eq!(of([240, 180, 40]), Paint::Honey);
        assert_eq!(of([40, 160, 90]), Paint::Sage);
        assert_eq!(of([40, 120, 240]), Paint::Sky);
        assert_eq!(of([150, 70, 220]), Paint::Plum);
        assert_eq!(of([90, 92, 95]), Paint::Wood);
    }

    #[test]
    fn huge_captures_fly_as_a_smaller_copy() {
        let px: std::sync::Arc<[u8]> = vec![7u8; 5120 * 10 * 4].into();
        let shrunk = flight_picture(5120, 10, &px).unwrap();
        assert_eq!((shrunk.w, shrunk.h), (2560, 5));
        let px: std::sync::Arc<[u8]> = vec![7u8; 100 * 10 * 4].into();
        assert!(std::sync::Arc::ptr_eq(&flight_picture(100, 10, &px).unwrap().px, &px), "够小时不另拷一份");
    }
}
