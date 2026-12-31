//! 放大镜的场景：逐个物理像素画成色块（不走图片缩放，避免插值把边缘糊掉），格子够大时画像素网格，
//! 中心格描边，参考线所在的像素边界画红线，底部几行显示坐标、颜色、倍率和对比度。锁定时边框变橙色。
//! 跟随模式画在放大镜所在屏、避开光标；停靠模式画在工具栏旁边（工具栏隐藏时按跟随模式画）。

use crate::model::geom::Rect;
use crate::model::guides::Axis;
use crate::model::labels::{Placer, around_cursor};
use crate::model::store::LoupeMode;
use crate::ruler::{Loupe, Ruler, loupe_cell};
use crate::scene::{Color, LoupeBox, PixelGrid, Prim};

/// 底部读数的行高和上下留白。行高要显式设：默认行高按字号的 1.618 倍算，11px 字一行约 18pt。
pub const FOOTER_LINE_H: f32 = 15.0;
const FOOTER_PAD: f32 = 8.0;
/// 底部读数的字号和颜色、卡片底色和圆角（画法见界面层）。
pub const FOOTER_TEXT: f32 = 11.0;
pub const INK: Color = Color::rgb(0xFFFFFF);
pub const BG: Color = Color::rgb(0x1C1C1E);
pub const RADIUS: f32 = 4.0;
/// 格子边长达到这么多逻辑点时画像素网格。
const GRID_FROM: f32 = 6.0;
const GRID: Color = Color::rgba(0x8080804D);
const BORDER: Color = Color::rgb(0xFFFFFF);
const LOCKED: Color = Color::rgb(0xFF9F0A);

pub fn footer_h(lines: usize) -> f32 {
    FOOTER_PAD + FOOTER_LINE_H * lines as f32
}

/// 放大镜整体（含边框和 `lines` 行底部读数）的尺寸。
pub fn outer_size(n: usize, cell: f32, lines: usize) -> (f32, f32) {
    let side = n as f32 * cell + 2.0;
    (side, side + footer_h(lines))
}

/// 这块屏上的放大镜：放进 `placer` 占位。不在这块屏上画时 None。
/// `active` 是正在放 / 拖的线（方向、位置、是否吸附），放大镜里标出它落在哪条像素边界上。
pub fn loupe_prim(r: &Ruler, index: usize, placer: &mut Placer, active: Option<(Axis, f32, bool)>) -> Option<Prim> {
    let l = r.loupe.as_ref()?;
    let source = &r.screens[l.screen];
    let cell = loupe_cell(r.settings.loupe_zoom, source.scale);
    let m = r.metrics(source);
    let (cx, cy) = l.center_pt(source.scale);
    let mut footer = vec![format!("x {}  y {}", m.length(r.unit(), cx), m.length(r.unit(), cy))];
    footer.extend(r.loupe_color_lines(l));
    let (w, h) = outer_size(l.n, cell, footer.len());
    let screen = &r.screens[index];
    let mode = match r.settings.loupe {
        LoupeMode::Docked if r.toolbar_screen().is_none() => LoupeMode::Follow,
        mode => mode,
    };
    let (x, y) = match mode {
        LoupeMode::Off => return None,
        LoupeMode::Follow => {
            if l.screen != index {
                return None;
            }
            let anchor = if l.locked { l.center_pt(source.scale) } else { r.pointer?.local };
            let rect = if l.locked {
                placer.place_anchored(w, h, &around_cursor(anchor, w, h))
            } else {
                placer.place(w, h, &around_cursor(anchor, w, h))
            };
            (rect.x, rect.y)
        }
        LoupeMode::Docked => {
            if r.toolbar_screen() != Some(index) {
                return None;
            }
            let f = r.toolbar_anchor()?;
            let (tx, ty, tw, th) =
                ((f.x - screen.frame.x) as f32, (f.y - screen.frame.y) as f32, f.w as f32, f.h as f32);
            let (sw, sh) = screen.size();
            let (x, y) = if r.settings.toolbar_vertical {
                let x = if tx + tw + 8.0 + w <= sw { tx + tw + 8.0 } else { tx - 8.0 - w };
                (x, (ty + th - h).max(0.0))
            } else {
                let y = if ty + th + 8.0 + h <= sh { ty + th + 8.0 } else { ty - 8.0 - h };
                ((tx + tw - w).max(0.0), y)
            };
            // 晾衣绳挂在工具栏下面时，再往下让
            let under = r.clear_of_line(index, Rect::new(x, y, w, h));
            let rect = placer.place_anchored(w, h, &[(x, y), (x, under.y)]);
            (rect.x, rect.y)
        }
    };
    let on_loupe_screen = r.pointer.is_some_and(|p| p.screen == l.screen);
    let marker = active.filter(|_| on_loupe_screen && !l.locked).map(|(axis, pos, _)| {
        let start = match axis {
            Axis::Vertical => l.origin.0,
            Axis::Horizontal => l.origin.1,
        } as isize;
        (axis, (pos * source.scale).round() as isize - start)
    });
    Some(Prim::Loupe(card(Rect::new(x, y, w, h), l, cell, marker, Color::rgb(super::guide_color(r)), footer)))
}

/// `marker`：第几格的边界处画参考线（放线、拖线时），颜色是 `ink`。
fn card(
    rect: Rect,
    loupe: &Loupe,
    cell: f32,
    marker: Option<(Axis, isize)>,
    ink: Color,
    footer: Vec<String>,
) -> LoupeBox {
    let n = loupe.n;
    let side = n as f32 * cell;
    let mut marks = Vec::new();
    if cell >= GRID_FROM {
        for k in 1..n {
            let at = k as f32 * cell;
            marks.push((Rect::new(at, 0.0, 0.5, side), GRID));
            marks.push((Rect::new(0.0, at, side, 0.5), GRID));
        }
    }
    let mid = (n / 2) as f32 * cell;
    for (inset, color) in [(0.0, Color::rgb(0x000000)), (1.0, Color::rgb(0xFFFFFF))] {
        let w = cell - inset * 2.0;
        let (x0, y0) = (mid + inset, mid + inset);
        marks.push((Rect::new(x0, y0, w, 1.0), color));
        marks.push((Rect::new(x0, y0 + w - 1.0, w, 1.0), color));
        marks.push((Rect::new(x0, y0, 1.0, w), color));
        marks.push((Rect::new(x0 + w - 1.0, y0, 1.0, w), color));
    }
    if let Some((axis, at)) = marker.filter(|(_, at)| (0..=n as isize).contains(at)) {
        let at = at as f32 * cell - 1.0;
        let bar = match axis {
            Axis::Vertical => Rect::new(at, 0.0, 2.0, side),
            Axis::Horizontal => Rect::new(0.0, at, side, 2.0),
        };
        marks.push((bar, ink));
    }
    LoupeBox {
        rect,
        border: if loupe.locked { LOCKED } else { BORDER },
        grid: PixelGrid { cols: n, rows: n, cell, rgb: loupe.pixels.clone() },
        marks,
        footer,
    }
}
