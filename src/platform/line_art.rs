//! 晾衣绳上的小物件：木夹子、绳头的木扣。用 Core Graphics 画成位图交给图层（`line_view`），不带图片资源。

use objc2_core_foundation::{CFRetained, CGFloat, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColor, CGColorSpace, CGContext, CGGradient,
    CGGradientDrawingOptions, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo, CGLineCap, CGPath, kCGColorSpaceSRGB,
};

use crate::scene::line::Paint;

/// 夹子的大小，和位图四周留给弹簧、抗锯齿的边（逻辑点）。
pub const CLIP: (f64, f64) = (9.0, 27.0);
pub const CLIP_PAD: f64 = 2.0;

/// 0xRRGGBB 加不透明度。
pub fn color(rgb: u32, alpha: f64) -> CFRetained<CGColor> {
    let [_, r, g, b] = rgb.to_be_bytes().map(|v| v as f64 / 255.0);
    CGColor::new_srgb(r, g, b, alpha)
}

pub fn rect(x: f64, y: f64, w: f64, h: f64) -> CGRect {
    CGRect { origin: CGPoint { x, y }, size: CGSize { width: w, height: h } }
}

/// 圆角矩形；圆角不超过短边的一半（系统函数超过会断言失败）。
pub fn rounded(r: CGRect, radius: f64) -> CFRetained<CGPath> {
    let radius = radius.min(r.size.width / 2.0).min(r.size.height / 2.0).max(0.0);
    // SAFETY：变换传空指针是「不变换」；圆角已经夹在允许的范围里。
    unsafe { CGPath::with_rounded_rect(r, radius, radius, std::ptr::null()) }
}

/// 一支笔：在 y 向下、单位为逻辑点的坐标里画。
struct Pen<'a>(&'a CGContext);

impl Pen<'_> {
    fn save(&self, draw: impl FnOnce()) {
        CGContext::save_g_state(Some(self.0));
        draw();
        CGContext::restore_g_state(Some(self.0));
    }

    fn fill(&self, path: &CGPath, rgb: u32, alpha: f64) {
        CGContext::set_fill_color_with_color(Some(self.0), Some(&color(rgb, alpha)));
        CGContext::add_path(Some(self.0), Some(path));
        CGContext::fill_path(Some(self.0));
    }

    fn stroke(&self, path: &CGPath, width: f64, rgb: u32, alpha: f64) {
        CGContext::set_stroke_color_with_color(Some(self.0), Some(&color(rgb, alpha)));
        CGContext::set_line_width(Some(self.0), width);
        CGContext::set_line_cap(Some(self.0), CGLineCap::Round);
        CGContext::add_path(Some(self.0), Some(path));
        CGContext::stroke_path(Some(self.0));
    }

    fn line(&self, from: (f64, f64), to: (f64, f64), width: f64, rgb: u32, alpha: f64) {
        CGContext::set_stroke_color_with_color(Some(self.0), Some(&color(rgb, alpha)));
        CGContext::set_line_width(Some(self.0), width);
        CGContext::set_line_cap(Some(self.0), CGLineCap::Round);
        CGContext::begin_path(Some(self.0));
        CGContext::move_to_point(Some(self.0), from.0, from.1);
        CGContext::add_line_to_point(Some(self.0), to.0, to.1);
        CGContext::stroke_path(Some(self.0));
    }

    fn clip(&self, path: &CGPath) {
        CGContext::add_path(Some(self.0), Some(path));
        CGContext::clip(Some(self.0));
    }

    /// 从 `from` 到 `to` 的渐变，铺满当前裁剪区。`stops`：(位置 0–1, 颜色, 不透明度)。
    fn gradient(&self, stops: &[(f64, u32, f64)], from: (f64, f64), to: (f64, f64)) {
        let Some(gradient) = gradient(stops) else { return };
        let point = |(x, y)| CGPoint { x, y };
        let both = CGGradientDrawingOptions::DrawsBeforeStartLocation | CGGradientDrawingOptions::DrawsAfterEndLocation;
        CGContext::draw_linear_gradient(Some(self.0), Some(&gradient), point(from), point(to), both);
    }

    /// 从 `center` 向外 `radius` 的径向渐变，铺满当前裁剪区。
    fn glow(&self, stops: &[(f64, u32, f64)], center: (f64, f64), radius: f64) {
        let Some(gradient) = gradient(stops) else { return };
        let at = CGPoint { x: center.0, y: center.1 };
        let outside = CGGradientDrawingOptions::DrawsAfterEndLocation;
        CGContext::draw_radial_gradient(Some(self.0), Some(&gradient), at, 0.0, at, radius, outside);
    }
}

fn gradient(stops: &[(f64, u32, f64)]) -> Option<CFRetained<CGGradient>> {
    let space = srgb()?;
    let components: Vec<CGFloat> = stops
        .iter()
        .flat_map(|&(_, rgb, alpha)| {
            let [_, r, g, b] = rgb.to_be_bytes().map(|v| v as f64 / 255.0);
            [r, g, b, alpha]
        })
        .collect();
    let locations: Vec<CGFloat> = stops.iter().map(|s| s.0).collect();
    // SAFETY：每个位置正好四个分量，系统在返回前复制走。
    unsafe { CGGradient::with_color_components(Some(&space), components.as_ptr(), locations.as_ptr(), locations.len()) }
}

pub fn srgb() -> Option<CFRetained<CGColorSpace>> {
    // SAFETY：系统常量。
    CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))
}

/// 画一张 `size`（逻辑点）的透明位图，每点 `density` 个像素。
fn paint(size: (f64, f64), density: f64, draw: impl FnOnce(&Pen)) -> Option<CFRetained<CGImage>> {
    let (w, h) = ((size.0 * density).ceil(), (size.1 * density).ceil());
    let format = CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0;
    // SAFETY：数据指针为空时由系统自己分配；宽高、每行字节数配套。
    let context = unsafe {
        CGBitmapContextCreate(
            std::ptr::null_mut(),
            w as usize,
            h as usize,
            8,
            w as usize * 4,
            srgb().as_deref(),
            format,
        )
    }?;
    CGContext::translate_ctm(Some(&context), 0.0, h);
    CGContext::scale_ctm(Some(&context), density, -density);
    draw(&Pen(&context));
    CGBitmapContextCreateImage(Some(&context))
}

/// 木头的四个深浅：亮面、本色、暗面、描边。
struct Wood {
    light: u32,
    base: u32,
    dark: u32,
    edge: u32,
}

fn wood(paint: Paint) -> Wood {
    let shades = |light, base, dark, edge| Wood { light, base, dark, edge };
    match paint {
        Paint::Wood => shades(0xF3D9AE, 0xDDB37C, 0xB9864C, 0x6E4A22),
        Paint::Clay => shades(0xF2B29E, 0xDC8168, 0xB2573F, 0x6B2E1E),
        Paint::Honey => shades(0xFBE09A, 0xEDBE52, 0xC59023, 0x76510C),
        Paint::Sage => shades(0xCBDDBE, 0x9DB98A, 0x708F5E, 0x3E5531),
        Paint::Sky => shades(0xBFDCEE, 0x86B4D1, 0x588AAB, 0x2B4E66),
        Paint::Plum => shades(0xDBC6E6, 0xB095C4, 0x83659B, 0x493458),
    }
}

/// 木夹子正面，夹口朝下。
pub fn clip(p: Paint, density: f64) -> Option<CFRetained<CGImage>> {
    let (w, h) = CLIP;
    let tone = wood(p);
    paint((w + 2.0 * CLIP_PAD, h + 2.0 * CLIP_PAD), density, |pen| {
        let (x, y) = (CLIP_PAD, CLIP_PAD);
        let body = rounded(rect(x, y, w, h), 2.4);
        pen.save(|| {
            pen.clip(&body);
            pen.gradient(
                &[(0.0, tone.light, 1.0), (0.3, tone.base, 1.0), (0.72, tone.base, 1.0), (1.0, tone.dark, 1.0)],
                (x, 0.0),
                (x + w, 0.0),
            );
            // 上亮下暗：光从上面来
            pen.gradient(&[(0.0, 0xFFFFFF, 0.38), (0.35, 0xFFFFFF, 0.0)], (0.0, y), (0.0, y + h));
            pen.gradient(&[(0.6, 0x000000, 0.0), (1.0, 0x000000, 0.16)], (0.0, y), (0.0, y + h));
            // 木纹
            for (dx, from, to, alpha) in [(2.4, 1.5, 9.0, 0.22), (5.1, 0.5, 10.0, 0.15), (3.6, 17.0, 26.0, 0.18)] {
                pen.line((x + dx, y + from), (x + dx + 0.3, y + to), 0.45, tone.edge, alpha);
            }
            // 夹口上方的凹槽
            pen.line((x, y + 20.4), (x + w, y + 20.4), 0.9, tone.edge, 0.34);
            pen.line((x, y + 21.3), (x + w, y + 21.3), 0.6, 0xFFFFFF, 0.4);
        });
        pen.stroke(&rounded(rect(x + 0.25, y + 0.25, w - 0.5, h - 0.5), 2.2), 0.5, tone.edge, 0.62);
        // 弹簧横过正面：下面压一道影子，自己是一根亮的钢丝
        let coil = |dy: f64| rounded(rect(x - 0.9, y + 11.4 + dy, w + 1.8, 2.5), 1.25);
        pen.fill(&coil(1.0), 0x000000, 0.28);
        pen.save(|| {
            pen.clip(&coil(0.0));
            pen.gradient(
                &[(0.0, 0xC9CDD3, 1.0), (0.3, 0xFFFFFF, 1.0), (0.62, 0x9AA0A8, 1.0), (1.0, 0x5B6068, 1.0)],
                (0.0, y + 11.4),
                (0.0, y + 13.9),
            );
        });
        pen.stroke(&coil(0.0), 0.35, 0x3A3E44, 0.55);
    })
}

/// 绳头的木扣，直径 `size` 点：车出来的圆木钉，边上一圈亮，中间微微凹下去。
pub fn knob(size: f64, density: f64) -> Option<CFRetained<CGImage>> {
    let tone = wood(Paint::Wood);
    paint((size, size), density, |pen| {
        let r = size / 2.0;
        let disc = |inset: f64| rounded(rect(inset, inset, size - 2.0 * inset, size - 2.0 * inset), r);
        pen.save(|| {
            pen.clip(&disc(0.0));
            pen.glow(
                &[(0.0, tone.light, 1.0), (0.55, tone.base, 1.0), (1.0, tone.dark, 1.0)],
                (r * 0.72, r * 0.62),
                size * 0.86,
            );
        });
        let dish = size * 0.13;
        pen.save(|| {
            pen.clip(&disc(dish));
            pen.gradient(
                &[(0.0, tone.dark, 0.55), (0.45, tone.base, 0.0), (1.0, 0xFFFFFF, 0.4)],
                (r * 0.5, dish),
                (r * 1.5, size - dish),
            );
        });
        pen.stroke(&disc(size * 0.012 + 0.25), 0.5, tone.edge, 0.6);
        pen.stroke(&disc(dish), size * 0.02, tone.edge, 0.22);
    })
}
