//! 相邻平行线之间的距离：带尺寸线的数字，标在点击放线的地方（`Guide::gap_at`），没点过的标在屏幕边上。
//! 摆放不看光标，画面和「光标在不在数字上」用同一份结果，才按得住、拖得动。

use crate::model::geom::Rect;
use crate::model::guides::{Axis, GuideGap, GuideId, quantize};
use crate::model::labels::{CURSOR_CLEARANCE, LABEL_H, Placer, estimate_width};
use crate::model::measure::Span;
use crate::ruler::{Ruler, Screen};
use crate::scene::measure::{contains, span_x, span_y};
use crate::scene::{Color, Prim, label, neutral};

/// 上下错开时一排占的高度：尺寸线到数字 4、数字、再留 6。左右错开时按数字宽度另算。
const ROW: f32 = LABEL_H + 10.0;
/// 每个方向最多错开这么多排，足够铺满一块大屏。
const MAX_ROWS: usize = 80;

/// 摆好的一段距离。
#[derive(Clone, Debug, PartialEq)]
pub struct GapLabel {
    /// 位置较小的那条线（见 `GuideGap`）。
    pub id: GuideId,
    pub axis: Axis,
    pub span: Span,
    /// 尺寸线画在哪：竖线之间是 y，横线之间是 x。
    pub at: f32,
    pub rect: Rect,
    pub text: String,
}

/// 这块屏上每段距离标在哪。挤在一起时错开，互不相压；实在没地方的那段不标。
pub fn layout(r: &Ruler, index: usize) -> Vec<GapLabel> {
    let Some(screen) = r.screens.get(index) else { return Vec::new() };
    let mut placer = Placer::new(screen.size(), screen.top_safe, None);
    if let Some(line) = r.clothesline(index) {
        placer.block(line.bounds());
    }
    let frame = r.capture_frame(index);
    let metrics = r.metrics(screen);
    // 点过的先占位，没点过的让着它们
    let mut gaps: Vec<(Axis, GuideGap)> = [Axis::Vertical, Axis::Horizontal]
        .into_iter()
        .flat_map(|axis| r.guides.gaps(&screen.key, axis).into_iter().map(move |gap| (axis, gap)))
        .collect();
    gaps.sort_by_key(|(_, gap)| gap.at.is_none());
    gaps.into_iter()
        .filter_map(|(axis, gap)| {
            let text = metrics.length(r.unit(), gap.to - gap.from);
            let w = estimate_width(&text);
            let tries: Vec<(f32, Rect)> = candidates(screen, axis, &gap, w).collect();
            let inside = |(at, rect): &(f32, Rect)| {
                in_frame(frame, axis, &gap, *at) && frame.is_some_and(|f| contains(f, *rect))
            };
            // 本来就标在选区里的，错开、换边都不出选区，免得数字被裁掉一半
            let home = tries.first().is_some_and(|(at, _)| in_frame(frame, axis, &gap, *at));
            let (at, rect) = tries
                .iter()
                .filter(|t| home && inside(t))
                .chain(&tries)
                .find(|(_, rect)| placer.fits(rect))
                .copied()?;
            placer.block(rect);
            Some(GapLabel { id: gap.id, axis, span: Span { start: gap.from, end: gap.to }, at, rect, text })
        })
        .collect()
}

/// 尺寸线整条在截图选区里。
fn in_frame(frame: Option<(f32, f32, f32, f32)>, axis: Axis, gap: &GuideGap, at: f32) -> bool {
    let line = match axis {
        Axis::Vertical => Rect::new(gap.from, at, gap.to - gap.from, 0.0),
        Axis::Horizontal => Rect::new(at, gap.from, 0.0, gap.to - gap.from),
    };
    frame.is_some_and(|f| contains(f, line))
}

/// 依次试的（尺寸线位置，数字位置）：先在原处换边，再一排一排往两边错开。
fn candidates(screen: &Screen, axis: Axis, gap: &GuideGap, w: f32) -> impl Iterator<Item = (f32, Rect)> {
    let top_safe = screen.top_safe;
    let mid = (gap.from + gap.to) / 2.0;
    let (sw, sh) = screen.size();
    // 没点过的标在屏幕边上，坐标标签的下面 / 右边，只往屏幕里面错开
    let clicked = gap.at.is_some();
    let (base, limits) = match axis {
        Axis::Vertical => (gap.at.unwrap_or(screen.top_safe + 24.0), (screen.top_safe, sh)),
        Axis::Horizontal => (gap.at.unwrap_or(58.0), (0.0, sw)),
    };
    let base = quantize(base.clamp(limits.0, limits.1), screen.scale);
    let step = if axis == Axis::Vertical { ROW } else { w + 12.0 };
    let place = move |at: f32, after: bool| {
        let rect = match (axis, after) {
            (Axis::Vertical, true) => Rect::new(mid - w / 2.0, at + 4.0, w, LABEL_H),
            (Axis::Vertical, false) => Rect::new(mid - w / 2.0, at - 4.0 - LABEL_H, w, LABEL_H),
            (Axis::Horizontal, true) => Rect::new(at + 6.0, mid - LABEL_H / 2.0, w, LABEL_H),
            (Axis::Horizontal, false) => Rect::new(at - 6.0 - w, mid - LABEL_H / 2.0, w, LABEL_H),
        };
        // 贴着屏幕边的窄间距：数字往屏幕里收
        let rect = match axis {
            Axis::Vertical => Rect { x: rect.x.min(sw - w).max(0.0), ..rect },
            Axis::Horizontal => Rect { y: rect.y.min(sh - LABEL_H).max(top_safe), ..rect },
        };
        (at, rect)
    };
    // 竖线之间够宽时放在尺寸线上方，和正量着的蓝色数字同一处，点下去不跳；窄的放下方，不挡着点击的地方
    let before_first = axis == Axis::Vertical && (gap.to - gap.from - w) / 2.0 >= CURSOR_CLEARANCE;
    (0..MAX_ROWS)
        .flat_map(move |row| {
            let d = row as f32 * step;
            let (after, before) = (Some(place(base + d, true)), clicked.then(|| place(base - d, false)));
            if before_first { [before, after] } else { [after, before] }
        })
        .flatten()
}

pub fn push(
    r: &Ruler,
    index: usize,
    gaps: Vec<GapLabel>,
    (hair, color): (f32, Color),
    lines: &mut Vec<Prim>,
    labels: &mut Vec<Prim>,
) {
    for gap in gaps {
        match gap.axis {
            Axis::Vertical => span_x(gap.span, gap.at, hair, color, lines),
            Axis::Horizontal => span_y(gap.span, gap.at, hair, color, lines),
        }
        labels.push(label(gap.rect, gap.text, neutral(r, index, gap.rect)));
    }
}
