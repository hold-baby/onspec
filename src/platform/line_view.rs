//! 晾衣绳的画法：一棵 CALayer 树，每块屏一棵，放在自己的透明窗口里（`windows`），按 `LineFrame` 摆。
//!
//! 不走 NSH 的画布：那边每一帧都要在 CPU 上把整块画布重画一遍、再跨线程交回来，动起来会顿。
//! 这里贴图只交给系统一次，之后的移动、缩放、旋转、透视和影子都由系统在 GPU 上合成。

use std::collections::HashMap;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSFont, NSFontWeightMedium};
use objc2_core_foundation::{CFRetained, CFType, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapInfo, CGColor, CGColorRenderingIntent, CGDataProvider, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo,
    CGMutablePath, CGPath,
};
use objc2_foundation::{NSArray, NSNumber, NSString};
use objc2_quartz_core::{
    CAGradientLayer, CALayer, CAShapeLayer, CATextLayer, CATransaction, CATransform3D, CATransform3DIdentity,
    kCAAlignmentCenter, kCAAlignmentLeft, kCAAlignmentRight, kCAFilterTrilinear, kCALineCapRound, kCALineJoinRound,
};

use super::line_art::{self, color, rect, rounded};
use crate::model::images::{ImageId, Rgba};
use crate::scene::line::{Badge, ClipPose, Knob, LineFrame, Paint, PhotoKey, PhotoPose, Spark};

/// 绳子的粗细。
const ROPE: f64 = 3.0;
/// 绳子每隔多远一股。
const STRAND: f64 = 2.7;
/// 绳头从木扣下面露出来多长。
const TAIL: f64 = 6.5;
const CORNER: f64 = 2.5;
/// ✕ 在屏幕上的直径（不跟着照片放大）。
pub const REMOVE: f32 = 20.0;
/// 木扣的贴图按这么大画，平时缩小着用。
const KNOB_ART: f64 = 30.0;

/// 一次改动不带系统的隐式动画：位置由模型每帧给。
pub fn quietly<R>(change: impl FnOnce() -> R) -> R {
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    let out = change();
    CATransaction::commit();
    out
}

fn point(x: f64, y: f64) -> CGPoint {
    CGPoint { x, y }
}

/// Core Foundation 对象就是 Objective-C 对象：图片当图层内容、颜色放进数组都要这样转。
fn object<T>(value: &CFRetained<T>) -> Retained<AnyObject>
where
    T: objc2_core_foundation::Type,
{
    let ptr = CFRetained::as_ptr(value).as_ptr().cast::<AnyObject>();
    // SAFETY：指向活着的 CF 对象，这里另加一个引用。
    unsafe { Retained::retain(ptr) }.expect("CF 对象不会是空指针")
}

/// 像素直接给系统用，不另拷一份；图片放掉时一起放。按不透明处理（截图没有透明的地方）。
fn cg_image(px: &Rgba) -> Option<CFRetained<CGImage>> {
    use std::ffi::c_void;
    use std::ptr::NonNull;

    unsafe extern "C-unwind" fn release(info: *mut c_void, _: NonNull<c_void>, _: usize) {
        // SAFETY：`info` 是下面交出去的那个 Box，系统只在最后放掉数据源时调一次。
        drop(unsafe { Box::from_raw(info.cast::<Rgba>()) });
    }

    let (w, h) = (px.w as usize, px.h as usize);
    if w == 0 || h == 0 || px.px.len() != w * h * 4 {
        log::error!("晾衣绳的图像素数和尺寸对不上：{px:?}");
        return None;
    }
    let owner = Box::into_raw(Box::new(px.clone()));
    // SAFETY：`owner` 握着这份像素（共享、不可变），活得和数据源一样久。
    let provider =
        unsafe { CGDataProvider::with_data(owner.cast(), px.px.as_ptr().cast(), px.px.len(), Some(release)) };
    let Some(provider) = provider else {
        // SAFETY：没建成数据源，Box 还是自己的。
        drop(unsafe { Box::from_raw(owner) });
        return None;
    };
    // SAFETY：上面核对过长度；解码表传空指针是默认映射。
    unsafe {
        CGImage::new(
            w,
            h,
            8,
            32,
            w * 4,
            line_art::srgb().as_deref(),
            CGBitmapInfo(CGImageAlphaInfo::NoneSkipLast.0 | CGImageByteOrderInfo::Order32Big.0),
            Some(&provider),
            std::ptr::null(),
            true,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }
}

/// 一段折线拼成的路径。
#[derive(Clone)]
struct Trace(CFRetained<CGMutablePath>);

impl Trace {
    fn new() -> Self {
        Self(CGMutablePath::new())
    }

    fn to(&self, (x, y): (f64, f64), start: bool) {
        // SAFETY：变换传空指针是「不变换」；`to` 之前总有一个 `start`。
        unsafe {
            if start {
                CGMutablePath::move_to_point(Some(&self.0), std::ptr::null(), x, y);
            } else {
                CGMutablePath::add_line_to_point(Some(&self.0), std::ptr::null(), x, y);
            }
        }
    }

    fn line(&self, points: impl IntoIterator<Item = (f64, f64)>) {
        for (i, p) in points.into_iter().enumerate() {
            self.to(p, i == 0);
        }
    }

    fn path(&self) -> Option<&CGPath> {
        Some(&self.0)
    }
}

fn shape(parent: &CALayer, width: f64, stroke: &CGColor) -> Retained<CAShapeLayer> {
    let layer = CAShapeLayer::new();
    layer.setFillColor(None);
    layer.setStrokeColor(Some(stroke));
    layer.setLineWidth(width);
    // SAFETY：系统常量。
    unsafe {
        layer.setLineCap(kCALineCapRound);
        layer.setLineJoin(kCALineJoinRound);
    }
    parent.addSublayer(&layer);
    layer
}

fn plain(parent: &CALayer) -> Retained<CALayer> {
    let layer = CALayer::new();
    parent.addSublayer(&layer);
    layer
}

/// 绳：影子、绳身、一股股的纹路、上沿的亮线。
struct Rope {
    group: Retained<CALayer>,
    body: Retained<CAShapeLayer>,
    core: Retained<CAShapeLayer>,
    strands: Retained<CAShapeLayer>,
    shine: Retained<CAShapeLayer>,
}

impl Rope {
    fn new(root: &CALayer) -> Self {
        let group = plain(root);
        let body = shape(&group, ROPE + 0.8, &color(0x7C6843, 0.85));
        body.setShadowColor(Some(&color(0x000000, 1.0)));
        body.setShadowOpacity(0.42);
        body.setShadowRadius(2.2);
        body.setShadowOffset(CGSize { width: 0.0, height: 2.4 });
        let core = shape(&group, ROPE, &color(0xF1E7D2, 1.0));
        let strands = shape(&group, 0.75, &color(0xA98F64, 0.72));
        let shine = shape(&group, 0.7, &color(0xFFFFFF, 0.6));
        Self { group, body, core, strands, shine }
    }

    /// `knobs`：两头木扣的半径，绳头要从它们下面露出来。
    fn set(&self, points: &[(f64, f64)], knobs: (f64, f64), alpha: f32) {
        self.group.setOpacity(alpha);
        self.group.setHidden(points.len() < 2 || alpha <= 0.0);
        if points.len() < 2 {
            return;
        }
        let curve = smooth(points);
        let (first, last) = (curve[0], curve[curve.len() - 1]);
        let line = Trace::new();
        line.line(curve.iter().copied());
        // 绕过木扣后垂下来的绳头，略微往外撇
        for ((x, y), r, side) in [(first, knobs.0, -1.0), (last, knobs.1, 1.0)] {
            line.line((0..=6).map(|i| {
                let t = i as f64 / 6.0;
                (x + side * (1.0 + 3.4 * t * t), y + 2.0 + (r + TAIL - 2.0) * t)
            }));
        }
        self.body.setPath(line.path());
        self.core.setPath(line.path());
        let (strands, shine) = (Trace::new(), Trace::new());
        along(&curve, STRAND, |(x, y), (tx, ty)| {
            // 斜着横过绳身：法线方向一半，走向方向一点
            let (nx, ny) = (-ty * ROPE * 0.42, tx * ROPE * 0.42);
            strands.line([(x - nx - tx * 0.9, y - ny - ty * 0.9), (x + nx + tx * 0.9, y + ny + ty * 0.9)]);
        });
        shine.line(curve.iter().map(|&(x, y)| (x, y - ROPE * 0.24)));
        self.strands.setPath(strands.path());
        self.shine.setPath(shine.path());
    }
}

/// 过每个采样点的光滑曲线（Catmull-Rom），每段细分成几小段。
fn smooth(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    const CUTS: usize = 6;
    let n = points.len();
    let at = |i: isize| points[i.clamp(0, n as isize - 1) as usize];
    let mut out = Vec::with_capacity(n * CUTS);
    for i in 0..n as isize - 1 {
        let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        for k in 0..CUTS {
            let t = k as f64 / CUTS as f64;
            let blend = |a: f64, b: f64, c: f64, d: f64| {
                0.5 * (2.0 * b
                    + (c - a) * t
                    + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t
                    + (3.0 * b - a - 3.0 * c + d) * t * t * t)
            };
            out.push((blend(a.0, b.0, c.0, d.0), blend(a.1, b.1, c.1, d.1)));
        }
    }
    out.push(points[n - 1]);
    out
}

/// 沿折线每隔 `step` 走一步，给出那里的位置和走向（单位向量）。
fn along(points: &[(f64, f64)], step: f64, mut each: impl FnMut((f64, f64), (f64, f64))) {
    let mut left = step;
    for w in points.windows(2) {
        let (dx, dy) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
        let length = dx.hypot(dy);
        if length <= f64::EPSILON {
            continue;
        }
        let mut at = left;
        while at <= length {
            each((w[0].0 + dx * at / length, w[0].1 + dy * at / length), (dx / length, dy / length));
            at += step;
        }
        left = at - length;
    }
}

/// 一只木扣，和靠近时出现在上面的箭头。
struct KnobLayers {
    disc: Retained<CALayer>,
    icon: Retained<CAShapeLayer>,
}

impl KnobLayers {
    fn new(root: &CALayer, art: Option<&Retained<AnyObject>>) -> Self {
        let disc = plain(root);
        // SAFETY：内容是 CGImage。
        unsafe { disc.setContents(art.map(|a| &**a)) };
        disc.setBounds(rect(0.0, 0.0, KNOB_ART, KNOB_ART));
        disc.setShadowColor(Some(&color(0x000000, 1.0)));
        disc.setShadowPath(Some(&rounded(rect(1.0, 1.0, KNOB_ART - 2.0, KNOB_ART - 2.0), KNOB_ART)));
        disc.setShadowOpacity(0.45);
        disc.setShadowRadius(4.0);
        disc.setShadowOffset(CGSize { width: 0.0, height: 3.0 });
        // SAFETY：系统常量。
        disc.setMinificationFilter(unsafe { kCAFilterTrilinear });
        let icon = shape(&disc, 2.1, &color(0x4A2E12, 0.92));
        // 两个朝里的箭头：›‹
        let (c, arrows) = (KNOB_ART / 2.0, Trace::new());
        for side in [-1.0, 1.0] {
            arrows.line([(c + side * 6.2, c - 4.4), (c + side * 1.9, c), (c + side * 6.2, c + 4.4)]);
        }
        icon.setPath(arrows.path());
        Self { disc, icon }
    }

    fn set(&self, k: &Knob, origin: (f64, f64)) {
        self.disc.setHidden(k.alpha <= 0.0);
        self.disc.setOpacity(k.alpha);
        self.disc.setPosition(point(k.at.0 as f64 - origin.0, k.at.1 as f64 - origin.1));
        let s = k.size as f64 / KNOB_ART;
        self.disc.setTransform(CATransform3D::new_scale(s, s, 1.0));
        self.icon.setOpacity(k.icon);
        let ink = if k.hot { color(0x1D1006, 1.0) } else { color(0x4A2E12, 0.88) };
        self.icon.setStrokeColor(Some(&ink));
    }
}

/// 一张照片的图层。`holder` 带着位置和变换，其余都是它的子图层，坐标相对纸的左上角。
struct PhotoLayers {
    holder: Retained<CALayer>,
    /// 远的那层影子：越高越大越软。
    ambient: Retained<CALayer>,
    paper: Retained<CAGradientLayer>,
    /// 图片还没到时，纸只有四条边，中间是空的。
    bars: [Retained<CALayer>; 4],
    picture: Retained<CALayer>,
    /// 图片外沿的一圈细线：截图常常是白的，没有它就和白纸糊在一起。
    edge: Retained<CALayer>,
    flash: Retained<CALayer>,
    shine: Retained<CAGradientLayer>,
    captions: [Retained<CATextLayer>; 2],
    /// 两段小字各有多宽。
    written: [f64; 2],
    remove: Retained<CALayer>,
    cross: Retained<CAShapeLayer>,
    shows: Option<ImageId>,
    drawn: Option<PhotoPose>,
}

/// 字号按没放大时算；放大后要清楚，字的贴图多备几倍。
const CAPTION: f64 = 7.6;
/// 小字离纸边多远，两段之间至少空多少。
const CAPTION_SIDE: f64 = 5.0;
const CAPTION_GAP: f64 = 6.0;

fn colors(stops: &[(u32, f64)]) -> Retained<NSArray> {
    let list: Vec<Retained<AnyObject>> = stops.iter().map(|&(rgb, alpha)| object(&color(rgb, alpha))).collect();
    NSArray::from_retained_slice(&list)
}

impl PhotoLayers {
    fn new(root: &CALayer, density: f64) -> Self {
        let holder = plain(root);
        let ambient = plain(&holder);
        ambient.setShadowColor(Some(&color(0x000000, 1.0)));
        let paper = CAGradientLayer::new();
        // SAFETY：数组里都是 CGColor。
        unsafe { paper.setColors(Some(&colors(&[(0xFFFFFF, 1.0), (0xFAF7F1, 1.0)]))) };
        paper.setShadowColor(Some(&color(0x000000, 1.0)));
        paper.setCornerRadius(CORNER);
        holder.addSublayer(&paper);
        let bars = std::array::from_fn(|_| {
            let bar = plain(&holder);
            bar.setBackgroundColor(Some(&color(0xFDFCF9, 1.0)));
            bar
        });
        let picture = plain(&holder);
        // SAFETY：系统常量。
        picture.setMinificationFilter(unsafe { kCAFilterTrilinear });
        let edge = plain(&holder);
        edge.setBorderColor(Some(&color(0x000000, 0.16)));
        let flash = plain(&holder);
        flash.setBackgroundColor(Some(&color(0xFFFFFF, 1.0)));
        let shine = CAGradientLayer::new();
        // SAFETY：数组里都是 CGColor。
        unsafe {
            shine.setColors(Some(&colors(&[(0xFFFFFF, 0.0), (0xFFFFFF, 0.55), (0xFFFFFF, 0.0)])));
        }
        shine.setStartPoint(point(0.0, 0.0));
        shine.setEndPoint(point(1.0, 0.72));
        holder.addSublayer(&shine);
        let captions = std::array::from_fn(|i| {
            let text = CATextLayer::new();
            let font = NSFont::systemFontOfSize_weight(CAPTION, unsafe { NSFontWeightMedium });
            // SAFETY：NSFont 和 CTFont 可以互换使用。
            unsafe { text.setFont(Some(&*Retained::as_ptr(&font).cast::<CFType>())) };
            text.setFontSize(CAPTION);
            text.setForegroundColor(Some(&color(0x6E675B, 1.0)));
            text.setContentsScale(density * 2.0);
            // SAFETY：系统常量。
            text.setAlignmentMode(unsafe { if i == 0 { kCAAlignmentLeft } else { kCAAlignmentRight } });
            holder.addSublayer(&text);
            text
        });
        let remove = plain(&holder);
        let side = REMOVE as f64;
        remove.setBounds(rect(0.0, 0.0, side, side));
        remove.setCornerRadius(side / 2.0);
        remove.setBorderWidth(0.75);
        remove.setBorderColor(Some(&color(0xFFFFFF, 0.32)));
        remove.setShadowColor(Some(&color(0x000000, 1.0)));
        remove.setShadowOpacity(0.35);
        remove.setShadowRadius(2.5);
        remove.setShadowOffset(CGSize { width: 0.0, height: 1.0 });
        let cross = shape(&remove, 1.7, &color(0xFFFFFF, 0.95));
        let (c, arm, strokes) = (side / 2.0, side * 0.17, Trace::new());
        strokes.line([(c - arm, c - arm), (c + arm, c + arm)]);
        strokes.line([(c + arm, c - arm), (c - arm, c + arm)]);
        cross.setPath(strokes.path());
        for layer in [&*paper, &*picture, &*edge, &*flash] {
            layer.setAllowsEdgeAntialiasing(true);
        }
        let new = Self {
            holder,
            ambient,
            paper,
            bars,
            picture,
            edge,
            flash,
            shine,
            captions,
            written: [0.0; 2],
            remove,
            cross,
            shows: None,
            drawn: None,
        };
        new.cross.setContentsScale(density * 2.0);
        new
    }

    fn set(&mut self, p: &PhotoPose, origin: (f64, f64), density: f64, images: &mut Images) {
        if self.drawn.as_ref() == Some(p) {
            return;
        }
        let (w, h, scale) = (p.paper.0 as f64, p.paper.1 as f64, (p.scale as f64).max(0.001));
        let paper = rect(0.0, 0.0, w, h);
        let window = rect(p.window.x as f64, p.window.y as f64, p.window.w as f64, p.window.h as f64);
        self.holder.setBounds(paper);
        self.holder.setAnchorPoint(point(p.anchor.0 as f64, p.anchor.1 as f64));
        self.holder.setPosition(point(p.at.0 as f64 - origin.0, p.at.1 as f64 - origin.1));
        self.holder.setTransform(transform(p));
        self.holder.setOpacity(p.alpha);

        let id = p.picture.as_ref().map(|i| i.id);
        if id != self.shows {
            let image = p.picture.as_ref().and_then(|i| images.get(i));
            // SAFETY：内容是 CGImage。
            unsafe { self.picture.setContents(image.as_deref()) };
            self.shows = id;
        }
        let hollow = id.is_none();
        self.picture.setFrame(window);
        self.picture.setHidden(hollow);
        self.edge.setFrame(window);
        self.edge.setBorderWidth(1.0 / density / scale);
        self.edge.setOpacity(p.frame);

        self.paper.setFrame(paper);
        self.paper.setHidden(hollow);
        self.paper.setOpacity(p.frame);
        self.paper.setCornerRadius(CORNER / scale.max(1.0));
        self.set_bars(paper, window, hollow, p.frame);
        self.set_shadow(p, paper, window, hollow, scale);

        self.flash.setFrame(window);
        self.flash.setHidden(p.flash <= 0.0);
        self.flash.setOpacity(p.flash);

        let glint = (0.0..=1.0).contains(&p.shine);
        self.shine.setHidden(!glint);
        if glint {
            self.shine.setFrame(if p.frame > 0.0 && !hollow { paper } else { window });
            let mid = p.shine as f64 * 1.5 - 0.25;
            let stops = [mid - 0.22, mid, mid + 0.22].map(|v| NSNumber::new_f64(v.clamp(0.0, 1.0)));
            self.shine.setLocations(Some(&NSArray::from_retained_slice(&stops)));
        }
        self.set_caption(p, w, h);
        self.set_remove(p, w, scale);
        self.drawn = Some(p.clone());
    }

    /// 图片还没到：纸的四条边拼成一个空框，露出后面真实的屏幕。
    fn set_bars(&self, paper: CGRect, window: CGRect, hollow: bool, alpha: f32) {
        let (w, h) = (paper.size.width, paper.size.height);
        let (x0, y0) = (window.origin.x, window.origin.y);
        let (x1, y1) = (x0 + window.size.width, y0 + window.size.height);
        let sides = [
            rect(0.0, 0.0, w, y0),
            rect(0.0, y1, w, h - y1),
            rect(0.0, y0, x0, y1 - y0),
            rect(x1, y0, w - x1, y1 - y0),
        ];
        for (bar, side) in self.bars.iter().zip(sides) {
            bar.setHidden(!hollow);
            if hollow {
                bar.setFrame(side);
                bar.setOpacity(alpha);
            }
        }
    }

    /// 近的一层贴着纸边，远的一层随高度变大变软。影子的尺寸按屏幕上的点算，不跟着照片放大。
    fn set_shadow(&self, p: &PhotoPose, paper: CGRect, window: CGRect, hollow: bool, scale: f64) {
        let lift = p.lift as f64;
        let outline: CFRetained<CGPath> = if hollow {
            // 中间不能压暗：外圈顺时针、内圈逆时针，按绕数填充时里面是空的
            let ring = Trace::new();
            let corners = |r: CGRect| {
                let (x, y, w, h) = (r.origin.x, r.origin.y, r.size.width, r.size.height);
                [(x, y), (x + w, y), (x + w, y + h), (x, y + h), (x, y)]
            };
            ring.line(corners(paper));
            ring.line(corners(window).into_iter().rev());
            CFRetained::from(&*ring.0 as &CGPath)
        } else {
            rounded(paper, CORNER / scale.max(1.0))
        };
        self.paper.setShadowPath(Some(&outline));
        self.paper.setShadowOpacity(0.30);
        self.paper.setShadowRadius((1.2 + 1.6 * lift) / scale);
        self.paper.setShadowOffset(CGSize { width: 0.0, height: (0.8 + 1.4 * lift) / scale });
        self.ambient.setShadowPath(Some(&outline));
        self.ambient.setShadowOpacity(p.frame * (0.30 + 0.06 * p.lift));
        self.ambient.setShadowRadius((6.5 + 17.0 * lift) / scale);
        self.ambient.setShadowOffset(CGSize { width: 0.0, height: (4.5 + 19.0 * lift) / scale });
    }

    fn set_caption(&mut self, p: &PhotoPose, w: f64, h: f64) {
        let words = [&p.caption.0, &p.caption.1];
        if self.drawn.as_ref().is_none_or(|d| d.caption != p.caption) {
            for ((text, words), wide) in self.captions.iter().zip(words).zip(&mut self.written) {
                text.setFontSize(CAPTION);
                // SAFETY：内容是 NSString。
                unsafe { text.setString(Some(&NSString::from_str(words))) };
                *wide = text.preferredFrameSize().width;
            }
        }
        let (both, fit) = caption_fit(self.written, w);
        let below = h - (p.window.y + p.window.h) as f64;
        let line = CAPTION * fit * 1.25;
        let y = h - below + (below - line) / 2.0 - 0.3;
        // SAFETY：系统常量。
        self.captions[0].setAlignmentMode(unsafe { if both { kCAAlignmentLeft } else { kCAAlignmentCenter } });
        self.captions[0].setFontSize(CAPTION * fit);
        for (i, text) in self.captions.iter().enumerate() {
            text.setHidden(p.caption_alpha <= 0.0 || words[i].is_empty() || (!both && i == 1));
            text.setOpacity(p.caption_alpha);
            let side = if both { CAPTION_SIDE } else { 0.0 };
            text.setFrame(rect(side, y, (w - 2.0 * side).max(1.0), line));
        }
    }

    fn set_remove(&self, p: &PhotoPose, w: f64, scale: f64) {
        let Some(b) = p.remove.filter(|b| b.shown > 0.0) else { return self.remove.setHidden(true) };
        self.remove.setHidden(false);
        self.remove.setOpacity(b.shown.min(1.0));
        let r = REMOVE as f64 / 2.0 + 3.0;
        self.remove.setPosition(point(w - r / scale, r / scale));
        // 照片放大时它不跟着变大
        let s = (0.55 + 0.45 * b.shown as f64) * if b.hot { 1.1 } else { 1.0 } / scale;
        self.remove.setTransform(CATransform3D::new_scale(s, s, 1.0));
        let fill = if b.hot { color(0xFF453A, 1.0) } else { color(0x1C1C1E, 0.78) };
        self.remove.setBackgroundColor(Some(&fill));
    }
}

/// 两段小字在 `paper` 宽的纸上怎么放：放得下就两头各一段；放不下只写前一段（居中），还放不下就把字缩小。
fn caption_fit([size, time]: [f64; 2], paper: f64) -> (bool, f64) {
    let room = paper - 2.0 * CAPTION_SIDE;
    let both = size + CAPTION_GAP + time <= room;
    (both, if both || size <= room { 1.0 } else { room.max(1.0) / size })
}

/// 缩放 → 绕横轴、竖轴翻 → 平面里转 → 透视。照片越大，眼睛离得越远，免得大图变形得厉害。
fn transform(p: &PhotoPose) -> CATransform3D {
    let side = p.paper.0.max(p.paper.1) * p.scale;
    // SAFETY：系统常量。
    let mut t = unsafe { CATransform3DIdentity };
    if p.pitch != 0.0 || p.twist != 0.0 {
        t.m34 = -1.0 / (side as f64 * 3.0).max(420.0);
    }
    let turn = |t: CATransform3D, deg: f32, x: f64, y: f64, z: f64| {
        if deg == 0.0 { t } else { t.rotate(deg.to_radians() as f64, x, y, z) }
    };
    let t = turn(t, p.angle, 0.0, 0.0, 1.0);
    let t = turn(t, p.twist, 0.0, 1.0, 0.0);
    let t = turn(t, p.pitch, 1.0, 0.0, 0.0);
    t.scale(p.scale as f64, p.scale as f64, 1.0)
}

/// 交给系统的贴图，按 `ImageId` 一图一份。
#[derive(Default)]
struct Images(HashMap<ImageId, Retained<AnyObject>>);

impl Images {
    fn get(&mut self, image: &crate::model::images::Image) -> Option<Retained<AnyObject>> {
        if let Some(found) = self.0.get(&image.id) {
            return Some(found.clone());
        }
        let made = object(&cg_image(&image.rgba)?);
        self.0.insert(image.id, made.clone());
        Some(made)
    }
}

/// 收起时角上的张数。
struct BadgeLayers {
    pill: Retained<CALayer>,
    text: Retained<CATextLayer>,
    count: Option<usize>,
}

const BADGE: f64 = 17.0;

impl BadgeLayers {
    fn new(root: &CALayer, density: f64) -> Self {
        let pill = plain(root);
        pill.setCornerRadius(BADGE / 2.0);
        pill.setBackgroundColor(Some(&color(0x1C1C1E, 0.92)));
        pill.setBorderWidth(1.0);
        pill.setBorderColor(Some(&color(0xFFFFFF, 0.9)));
        pill.setShadowColor(Some(&color(0x000000, 1.0)));
        pill.setShadowOpacity(0.35);
        pill.setShadowRadius(2.0);
        pill.setShadowOffset(CGSize { width: 0.0, height: 1.0 });
        let text = CATextLayer::new();
        // SAFETY：NSFont 和 CTFont 可以互换使用；对齐方式是系统常量。
        unsafe {
            let font = NSFont::monospacedDigitSystemFontOfSize_weight(10.5, objc2_app_kit::NSFontWeightBold);
            text.setFont(Some(&*Retained::as_ptr(&font).cast::<CFType>()));
            text.setAlignmentMode(kCAAlignmentCenter);
        }
        text.setFontSize(10.5);
        text.setForegroundColor(Some(&color(0xFFFFFF, 1.0)));
        text.setContentsScale(density * 2.0);
        pill.addSublayer(&text);
        Self { pill, text, count: None }
    }

    fn set(&mut self, badge: Option<Badge>, origin: (f64, f64)) {
        let Some(b) = badge.filter(|b| b.alpha > 0.0) else { return self.pill.setHidden(true) };
        self.pill.setHidden(false);
        self.pill.setOpacity(b.alpha);
        if self.count != Some(b.count) {
            self.count = Some(b.count);
            let label = b.count.to_string();
            let w = BADGE.max(9.0 + 6.5 * label.len() as f64);
            self.pill.setBounds(rect(0.0, 0.0, w, BADGE));
            self.text.setFrame(rect(0.0, 1.9, w, 13.0));
            // SAFETY：内容是 NSString。
            unsafe { self.text.setString(Some(&NSString::from_str(&label))) };
        }
        self.pill.setZPosition(between(b.above) + 1.0);
        self.pill.setPosition(point(b.at.0 as f64 - origin.0, b.at.1 as f64 - origin.1));
        self.pill.setTransform(CATransform3D::new_scale(b.scale as f64, b.scale as f64, 1.0));
    }
}

/// 一块屏上的晾衣绳。只在主线程用。
pub struct LineView {
    root: Retained<CALayer>,
    /// 这块屏的左上角（全局逻辑点）和大小，每点几个像素。
    origin: (f64, f64),
    size: (f64, f64),
    density: f64,
    rope: Rope,
    knobs: Vec<KnobLayers>,
    knob_art: Option<Retained<AnyObject>>,
    photos: HashMap<PhotoKey, PhotoLayers>,
    clips: Vec<(Retained<CALayer>, Option<Paint>)>,
    clip_art: HashMap<Paint, Option<Retained<AnyObject>>>,
    sparks: Vec<Retained<CAShapeLayer>>,
    badge: BadgeLayers,
    images: Images,
    drawn: LineFrame,
}

/// 照片一张比一张高出这么多：系统按真实的深度画，挨得近的话，翻着的那张会从旁边那张里穿过去。
/// 全屏的截图翻起来有几百点深，所以要隔得很开。
const APART: f64 = 4000.0;
/// 火花、长大的木扣在所有照片上面。
const ABOVE_PHOTOS: f64 = 1_000_000.0;

/// 第 `above` 张照片的上面、下一张的下面。
fn between(above: usize) -> f64 {
    APART * (above as f64 + 0.5)
}

impl LineView {
    /// `root` 是窗口内容视图的图层；`frame` 是这块屏（全局逻辑点，左上为原点）。
    pub fn new(root: Retained<CALayer>, frame: super::mac::Rect, density: f64) -> Self {
        quietly(|| {
            // 子图层都按 y 向下摆，和模型一致
            root.setGeometryFlipped(true);
            root.setMasksToBounds(true);
            let knob_art = line_art::knob(KNOB_ART, density * 2.0).as_ref().map(object);
            Self {
                rope: Rope::new(&root),
                knobs: Vec::new(),
                knob_art,
                photos: HashMap::new(),
                clips: Vec::new(),
                clip_art: HashMap::new(),
                sparks: Vec::new(),
                badge: BadgeLayers::new(&root, density),
                images: Images::default(),
                drawn: LineFrame::default(),
                origin: (frame.x, frame.y),
                size: (frame.w, frame.h),
                density,
                root,
            }
        })
    }

    /// 摆成 `frame` 的样子；和上一帧一样时什么都不做。
    pub fn render(&mut self, frame: &LineFrame) {
        if *frame == self.drawn {
            return;
        }
        quietly(|| {
            self.set_rope(frame);
            self.set_photos(&frame.photos);
            self.set_clips(&frame.clips);
            self.set_sparks(&frame.sparks);
            self.badge.set(frame.badge, self.origin);
        });
        self.drawn = frame.clone();
    }

    fn set_rope(&mut self, frame: &LineFrame) {
        if frame.rope != self.drawn.rope || frame.alpha != self.drawn.alpha || frame.knobs != self.drawn.knobs {
            let (ox, oy) = self.origin;
            let local: Vec<_> = frame.rope.iter().map(|p| (p.0 as f64 - ox, p.1 as f64 - oy)).collect();
            for layer in [&self.rope.body, &self.rope.core, &self.rope.strands, &self.rope.shine] {
                layer.setContentsScale(self.density);
            }
            let radius = |i: usize| frame.knobs.get(i).map_or(0.0, |k| k.size as f64 / 2.0);
            self.rope.set(&local, (radius(0), radius(1)), frame.alpha);
        }
        while self.knobs.len() < frame.knobs.len() {
            let knob = KnobLayers::new(&self.root, self.knob_art.as_ref());
            knob.icon.setContentsScale(self.density * 2.0);
            self.knobs.push(knob);
        }
        for (i, layers) in self.knobs.iter().enumerate() {
            match frame.knobs.get(i) {
                Some(knob) => {
                    layers.set(knob, self.origin);
                    // 长成按钮的那个要在旁边照片的上面
                    layers.disc.setZPosition(if knob.icon > 0.0 { ABOVE_PHOTOS } else { 0.5 });
                }
                None => layers.disc.setHidden(true),
            }
        }
    }

    /// 完全在这块屏外面的不建图层（飞过别的屏的照片，每块屏各画自己那部分）。
    fn on_screen(&self, p: &PhotoPose) -> bool {
        let reach = (p.paper.0.hypot(p.paper.1) * p.scale) as f64 + 60.0;
        let (x, y) = (p.at.0 as f64 - self.origin.0, p.at.1 as f64 - self.origin.1);
        x > -reach && y > -reach && x < self.size.0 + reach && y < self.size.1 + reach
    }

    fn set_photos(&mut self, photos: &[PhotoPose]) {
        let shown: Vec<(usize, &PhotoPose)> =
            photos.iter().enumerate().filter(|(_, p)| p.alpha > 0.0 && self.on_screen(p)).collect();
        self.photos.retain(|key, layers| {
            let keep = shown.iter().any(|(_, p)| p.key == *key);
            if !keep {
                layers.holder.removeFromSuperlayer();
            }
            keep
        });
        for &(i, p) in &shown {
            let layers = self.photos.entry(p.key).or_insert_with(|| PhotoLayers::new(&self.root, self.density));
            layers.holder.setZPosition(APART * (1.0 + i as f64));
            layers.set(p, self.origin, self.density, &mut self.images);
        }
        // 没在用的贴图放掉（飞行用的大图落地后就不要了）
        self.images.0.retain(|id, _| self.photos.values().any(|l| l.shows == Some(*id)));
    }

    fn set_clips(&mut self, clips: &[ClipPose]) {
        while self.clips.len() < clips.len() {
            let layer = plain(&self.root);
            let (w, h) = line_art::CLIP;
            let pad = line_art::CLIP_PAD;
            layer.setBounds(rect(0.0, 0.0, w + 2.0 * pad, h + 2.0 * pad));
            // 夹在绳上的那一点：弹簧下面一点
            layer.setAnchorPoint(point(0.5, 0.53));
            layer.setShadowColor(Some(&color(0x000000, 1.0)));
            layer.setShadowPath(Some(&rounded(rect(pad, pad, w, h), 2.4)));
            layer.setShadowOpacity(0.34);
            layer.setShadowRadius(1.6);
            layer.setShadowOffset(CGSize { width: 0.6, height: 1.6 });
            // SAFETY：系统常量。
            layer.setMinificationFilter(unsafe { kCAFilterTrilinear });
            layer.setAllowsEdgeAntialiasing(true);
            self.clips.push((layer, None));
        }
        let density = self.density * 3.0;
        for (i, (layer, painted)) in self.clips.iter_mut().enumerate() {
            let Some(c) = clips.get(i).filter(|c| c.alpha > 0.0) else {
                layer.setHidden(true);
                continue;
            };
            layer.setHidden(false);
            if *painted != Some(c.paint) {
                let art = self
                    .clip_art
                    .entry(c.paint)
                    .or_insert_with(|| line_art::clip(c.paint, density).as_ref().map(object));
                // SAFETY：内容是 CGImage。
                unsafe { layer.setContents(art.as_deref()) };
                *painted = Some(c.paint);
            }
            layer.setOpacity(c.alpha);
            layer.setZPosition(between(c.above));
            layer.setPosition(point(c.at.0 as f64 - self.origin.0, c.at.1 as f64 - self.origin.1));
            let turned = CATransform3D::new_rotation(c.angle.to_radians() as f64, 0.0, 0.0, 1.0);
            layer.setTransform(turned.scale(c.scale.0 as f64, c.scale.1 as f64, 1.0));
        }
    }

    fn set_sparks(&mut self, sparks: &[Spark]) {
        while self.sparks.len() < sparks.len() {
            let layer = shape(&self.root, 1.9, &color(0xFFDD87, 1.0));
            layer.setZPosition(ABOVE_PHOTOS + 1.0);
            layer.setContentsScale(self.density);
            layer.setShadowColor(Some(&color(0x5A3A10, 1.0)));
            layer.setShadowOpacity(0.7);
            layer.setShadowRadius(1.0);
            layer.setShadowOffset(CGSize { width: 0.0, height: 0.5 });
            self.sparks.push(layer);
        }
        for (i, layer) in self.sparks.iter().enumerate() {
            let Some(s) = sparks.get(i) else {
                layer.setHidden(true);
                continue;
            };
            layer.setHidden(false);
            let t = s.t.clamp(0.0, 1.0) as f64;
            let out = 1.0 - (1.0 - t).powi(3);
            let (near, far) = (9.0 + 12.0 * out, 9.0 + 12.0 * out + 8.0 * (1.0 - t));
            let (cx, cy) = (s.at.0 as f64 - self.origin.0, s.at.1 as f64 - self.origin.1);
            let rays = Trace::new();
            for deg in [-168.0f64, -128.0, -90.0, -52.0, -12.0] {
                let (sin, cos) = deg.to_radians().sin_cos();
                // 上下比左右短一点，不顶到屏幕边
                rays.line([(cx + cos * near, cy + sin * near * 0.85), (cx + cos * far, cy + sin * far * 0.85)]);
            }
            layer.setPath(rays.path());
            layer.setOpacity((1.0 - t * t) as f32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captions_never_run_off_the_paper() {
        assert_eq!(caption_fit([50.0, 19.0], 138.0), (true, 1.0), "尺寸、时间各在一头");
        assert_eq!(caption_fit([50.0, 19.0], 80.0), (false, 1.0), "挤不下就只写尺寸");
        let (both, fit) = caption_fit([62.0, 19.0], 56.0);
        assert!(!both && (62.0 * fit - 46.0).abs() < 0.01, "还挤不下就缩小：{fit}");
        assert_eq!(caption_fit([0.0; 2], 56.0), (true, 1.0));
    }
}
