//! 把 `Scene` 的图元录成一块 NSH 画布（`Painter`）。运行时生成的图（`Prim::Image`）不在这里：
//! 画布画不了像素缓冲，它们是画布下面单独的图片元素（见 `overlay`）。
//!
//! 矩形、标签、按钮、放大镜卡片的边缘对齐物理像素，
//! `Quad` / `Stroke` / `Fill` 按原坐标画；描边在矩形里面；标签宽度按文字实测撑开。

use std::borrow::Cow;

use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline, FillRule, LineCap, LineJoin};
use nsh_core::prelude::*;

use crate::model::geom::Rect;
use crate::model::guides::Axis;
use crate::scene::loupe;
use crate::scene::{Border, Button, Color, Glyph, Label, LoupeBox, Prim, Weight};
use crate::ui::icons;

pub fn rgba(c: Color) -> Rgba {
    Rgba { r: c.r, g: c.g, b: c.b, a: c.a }
}

/// 画布字体（CSS `font` 简写）：系统界面字体。
pub fn font(size: f32, weight: Weight) -> String {
    let weight = match weight {
        Weight::Normal => 400,
        Weight::Medium => 500,
        Weight::Bold => 700,
    };
    format!("{weight} {size}px system-ui")
}

/// 一块屏的画布：从后往前一段段画，每段有自己的浓淡（见 `fade::Fades::layers`）。
/// `size` 是屏的逻辑尺寸，`scale` 是缩放比例（对齐物理像素用）。
pub fn layers<'a>(layers: impl IntoIterator<Item = (Cow<'a, [Prim]>, f32)>, size: (f32, f32), scale: f32) -> Painter {
    layers.into_iter().fold(Painter::new(), |p, (some, alpha)| match alpha {
        a if a >= 1.0 => prims(p, &some, size, scale),
        a => prims(p.save().global_alpha(a), &some, size, scale).restore(),
    })
}

fn prims(p: Painter, prims: &[Prim], size: (f32, f32), scale: f32) -> Painter {
    let mut p = p;
    let snap = Snap(scale.max(1.0));
    for prim in prims {
        p = match prim {
            Prim::Line { axis, pos, width, color } => {
                let r = match axis {
                    Axis::Vertical => Rect::new(*pos, 0.0, *width, size.1),
                    Axis::Horizontal => Rect::new(0.0, *pos, size.0, *width),
                };
                fill_rect(p, snap.rect(r), *color)
            }
            Prim::Rect { rect, fill, radius, border } => boxed(p, snap.rect(*rect), Some(*fill), *radius, *border),
            Prim::Quad { rect, color } => fill_rect(p, *rect, *color),
            Prim::Stroke { points, closed, width, color, dash } => {
                let p = p
                    .save()
                    .stroke_color(rgba(*color))
                    .line_width(*width)
                    .line_cap(LineCap::Round)
                    .line_join(LineJoin::Round);
                let p = match dash {
                    Some([on, off]) => p.line_dash(&[px(*on), px(*off)]),
                    None => p,
                };
                polyline(p, points, *closed).stroke().restore()
            }
            Prim::Fill { points, color } => {
                polyline(p.fill_color(rgba(*color)), points, true).fill_with(FillRule::EvenOdd)
            }
            Prim::Label(label) => self::label(p, label, snap),
            Prim::Badge { rect, fill, border, text, size, weight, fg } => {
                let r = snap.rect(*rect);
                let p = boxed(p, r, Some(*fill), r.w.min(r.h) / 2.0, Some(*border));
                centered_text(p, text, r.x + r.w / 2.0, r.y + r.h / 2.0, &font(*size, *weight), *fg)
            }
            Prim::Button(button) => self::button(p, button, snap),
            Prim::Loupe(l) => self::loupe(p, l, snap),
            Prim::Image { .. } => p,
        };
    }
    p
}

/// 边缘对齐物理像素。
#[derive(Clone, Copy)]
struct Snap(f32);

impl Snap {
    fn v(self, v: f32) -> f32 {
        (v * self.0).round() / self.0
    }

    fn rect(self, r: Rect) -> Rect {
        let (x0, y0) = (self.v(r.x), self.v(r.y));
        Rect::new(x0, y0, self.v(r.x + r.w) - x0, self.v(r.y + r.h) - y0)
    }
}

fn bounds_of(r: Rect) -> Bounds<Points> {
    bounds(point(px(r.x), px(r.y)), size(px(r.w), px(r.h)))
}

fn fill_rect(p: Painter, r: Rect, color: Color) -> Painter {
    p.fill_color(rgba(color)).fill_rect(r.x, r.y, r.w, r.h)
}

fn polyline(p: Painter, points: &[(f32, f32)], closed: bool) -> Painter {
    let mut p = p.begin_path();
    for (i, (x, y)) in points.iter().enumerate() {
        p = if i == 0 { p.move_to(*x, *y) } else { p.line_to(*x, *y) };
    }
    if closed { p.close_path() } else { p }
}

/// 圆角矩形：先填底色，描边画在矩形里面（同 CSS 的 border）。
fn boxed(p: Painter, r: Rect, fill: Option<Color>, radius: f32, border: Option<Border>) -> Painter {
    let radius = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    let mut p = p;
    if let Some(fill) = fill.filter(|c| c.a > 0.0) {
        p = if radius > 0.0 {
            p.fill_color(rgba(fill)).begin_path().round_rect(bounds_of(r), px(radius)).fill()
        } else {
            fill_rect(p, r, fill)
        };
    }
    if let Some(b) = border.filter(|b| b.width > 0.0 && b.color.a > 0.0) {
        let half = b.width / 2.0;
        let inner = Rect::new(r.x + half, r.y + half, (r.w - b.width).max(0.0), (r.h - b.width).max(0.0));
        p = p
            .stroke_color(rgba(b.color))
            .line_width(b.width)
            .line_dash(&[])
            .begin_path()
            .round_rect(bounds_of(inner), px((radius - half).max(0.0)))
            .stroke();
    }
    p
}

/// 一行文字，左端在 `x`，竖直居中在 `mid_y`。
fn text_at(p: Painter, text: &str, x: f32, mid_y: f32, font: &str, fg: Color) -> Painter {
    p.font(font)
        .fill_color(rgba(fg))
        .text_align(CanvasTextAlign::Left)
        .text_baseline(CanvasTextBaseline::Middle)
        .fill_text(text, x, mid_y)
}

fn centered_text(p: Painter, text: &str, mid_x: f32, mid_y: f32, font: &str, fg: Color) -> Painter {
    p.font(font)
        .fill_color(rgba(fg))
        .text_align(CanvasTextAlign::Center)
        .text_baseline(CanvasTextBaseline::Middle)
        .fill_text(text, mid_x, mid_y)
}

/// 标签：底色按文字实测宽度加左右留白撑开，不小于 `min_w`。
fn label(p: Painter, l: &Label, snap: Snap) -> Painter {
    let font = font(l.size, l.weight);
    let w = (measure_text(&font, &l.text).0 + 2.0 * l.pad_x).max(l.min_w);
    let r = snap.rect(Rect::new(l.x, l.y, w, l.h));
    let p = boxed(p, r, Some(l.bg), l.radius, None);
    text_at(p, &l.text, r.x + l.pad_x, r.y + r.h / 2.0, &font, l.fg)
}

/// 图标边长。
const ICON: f32 = 16.0;

fn button(p: Painter, b: &Button, snap: Snap) -> Painter {
    let r = snap.rect(b.rect);
    let p = boxed(p, r, b.bg, b.radius, b.border);
    match &b.glyph {
        Glyph::None => p,
        Glyph::Icon { name, color, key } => {
            // 左下角有数字键提示时，图标往右上让一点（左留 2、下留 4）
            let (x, y, w, h) = match key {
                Some(_) => (r.x + 2.0, r.y, r.w - 2.0, r.h - 4.0),
                None => (r.x, r.y, r.w, r.h),
            };
            let p = icons::stroke(p, name, x + (w - ICON) / 2.0, y + (h - ICON) / 2.0, ICON, rgba(*color));
            match key {
                // 8pt 半粗、行高 9，贴左 2、贴底 1
                Some(key) => {
                    text_at(p, &key.to_string(), r.x + 2.0, r.y + r.h - 1.0 - 4.5, "600 8px system-ui", *color)
                }
                None => p,
            }
        }
        Glyph::Bar { thickness, color } => {
            let w = r.w - 10.0;
            let bar = Rect::new(r.x + 5.0, r.y + (r.h - thickness) / 2.0, w, *thickness);
            boxed(p, bar, Some(*color), thickness / 2.0, None)
        }
    }
}

/// 放大镜卡片：1pt 边框、深色底，里面左上是像素格（逐格填色），下面几行读数。
fn loupe(p: Painter, l: &LoupeBox, snap: Snap) -> Painter {
    let r = snap.rect(l.rect);
    let mut p = boxed(p, r, Some(loupe::BG), loupe::RADIUS, Some(Border { width: 1.0, color: l.border }));
    let (ox, oy) = (r.x + 1.0, r.y + 1.0);
    let grid = &l.grid;
    for (i, c) in grid.rgb.iter().enumerate() {
        let (cx, cy) = ((i % grid.cols.max(1)) as f32 * grid.cell, (i / grid.cols.max(1)) as f32 * grid.cell);
        let color = Rgba { r: c[0] as f32 / 255.0, g: c[1] as f32 / 255.0, b: c[2] as f32 / 255.0, a: 1.0 };
        p = p.fill_color(color).fill_rect(ox + cx, oy + cy, grid.cell, grid.cell);
    }
    for (m, color) in &l.marks {
        p = fill_rect(p, Rect::new(ox + m.x, oy + m.y, m.w, m.h), *color);
    }
    // 读数区：像素格下面、高 footer_h - 2，各行行高 FOOTER_LINE_H，整体竖直居中，左右留 6
    let side = grid.cols as f32 * grid.cell;
    let area = loupe::footer_h(l.footer.len()) - 2.0;
    let top = oy + side + (area - loupe::FOOTER_LINE_H * l.footer.len() as f32) / 2.0;
    let font = font(loupe::FOOTER_TEXT, Weight::Normal);
    for (i, line) in l.footer.iter().enumerate() {
        let mid = top + (i as f32 + 0.5) * loupe::FOOTER_LINE_H;
        p = text_at(p, line, ox + 6.0, mid, &font, loupe::INK);
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapping_aligns_edges_to_device_pixels() {
        let snap = Snap(2.0);
        assert_eq!(snap.rect(Rect::new(10.3, 0.2, 5.0, 1.0)), Rect::new(10.5, 0.0, 5.0, 1.0));
        let snap = Snap(1.0);
        assert_eq!(snap.rect(Rect::new(10.3, 0.6, 0.5, 1.0)), Rect::new(10.0, 1.0, 1.0, 1.0));
    }

    #[test]
    fn colors_keep_straight_alpha() {
        let c = rgba(Color::rgba(0x1C1C1EE6));
        assert_eq!(
            (c.r, c.g, c.b, c.a),
            (0x1C as f32 / 255.0, 0x1C as f32 / 255.0, 0x1E as f32 / 255.0, 0xE6 as f32 / 255.0)
        );
    }
}
