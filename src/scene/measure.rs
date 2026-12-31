//! 测距相关的场景：实时测距（测距工具）、固定标注、测量框、选中线到光标（或到另一条线）的距离。
//! 标签都经 `Placer` 摆放，并记进可复制列表（单击标签复制数值）。

use crate::model::geom::Rect;
use crate::model::guides::{Axis, LABEL_OFFSET, quantize};
use crate::model::labels::{LABEL_H, Placer};
use crate::model::measure::Span;
use crate::ruler::{Pointer, RectPt, Ruler, Screen};
use crate::scene::{BLUE, Color, Prim, TEAL, place_label, rect};

const MEASURE: Color = Color::rgb(0x00C7BE);
/// 实时测量用半透明，固定下来的用实色，一眼分得清。
const LIVE: Color = Color::rgba(0x00C7BEB3);
const BOX_FILL: Color = Color::rgba(0x00C7BE1F);
const DISTANCE: Color = Color::rgb(0x0A84FF);
/// 尺寸线两端短线的长度（逻辑点）。
const TICK: f32 = 7.0;

type Hits = Vec<(Rect, String)>;

#[allow(clippy::too_many_arguments)]
pub fn push(
    r: &Ruler,
    index: usize,
    screen: &Screen,
    pointer: Option<Pointer>,
    placer: &mut Placer,
    lines: &mut Vec<Prim>,
    labels: &mut Vec<Prim>,
    hits: &mut Hits,
) {
    let metrics = r.metrics(screen);
    let len = |v: f32| metrics.length(r.unit(), v);
    let hair = 1.0 / screen.scale;

    // 实时测距最重要，先占位
    if let Some(probe) = r.probe.filter(|p| p.screen == index && !r.exporting()) {
        let note = if probe.pixels { "" } else { crate::tr!(" · 仅参考线", " · guides only") };
        let (x, y) = probe.at;
        let color = LIVE;
        span_x(probe.h, y, hair, color, lines);
        span_y(probe.v, x, hair, color, lines);
        let (wt, ht) = (len(probe.h.len()), len(probe.v.len()));
        let a = place_label(placer, labels, format!("{wt}{note}"), TEAL, false, &|w| x_candidates(probe.h, y, w));
        let b = place_label(placer, labels, format!("{ht}{note}"), TEAL, false, &|w| y_candidates(probe.v, x, w));
        hits.push((a, wt));
        hits.push((b, ht));
    }

    // 选中一条线后：光标到它的距离；悬停在另一条平行线上时改为两线间距。仅编辑工具下显示。
    let show_distance = r.editing() && !r.capturing();
    let selected = r.selected.and_then(|id| r.guides.get(id)).filter(|g| g.display == screen.key);
    if let (true, Some(p), Some(g), None) = (show_distance, pointer, selected, r.drag.or(r.gap_drag())) {
        let other = r.hover.and_then(|id| r.guides.get(id)).filter(|o| o.id != g.id && o.axis == g.axis);
        // 有同方向的放线预览时量到预览线（即点下去线会落的位置，含吸附），否则量到对齐物理像素后的光标
        let cursor = r
            .placement
            .filter(|pl| pl.screen == index && pl.axis == g.axis)
            .map_or_else(|| quantize(g.axis.coord(p.local), screen.scale), |pl| pl.pos);
        let target = other.map_or(cursor, |o| o.pos);
        let span =
            if g.pos <= target { Span { start: g.pos, end: target } } else { Span { start: target, end: g.pos } };
        if span.len() >= 1.0 {
            let prefix = if other.is_some() { crate::tr!("两线 ", "Gap ") } else { "" };
            let value = len(span.len());
            let blue = DISTANCE;
            let rect = match g.axis {
                Axis::Vertical => {
                    let at = p.local.1 + LABEL_OFFSET;
                    span_x(span, at, hair, blue, lines);
                    place_label(placer, labels, format!("{prefix}{value}"), BLUE, false, &|w| x_candidates(span, at, w))
                }
                Axis::Horizontal => {
                    let at = p.local.0 + LABEL_OFFSET;
                    span_y(span, at, hair, blue, lines);
                    place_label(placer, labels, format!("{prefix}{value}"), BLUE, false, &|w| y_candidates(span, at, w))
                }
            };
            hits.push((rect, value));
        }
    }

    // 选中一个测量框后：它到光标所在的另一个框（或 ⌃ 量出的元素框）的间距
    if let Some((target, gaps)) = r.box_gaps(index).filter(|_| pointer.is_some()) {
        let (live, blue) = (LIVE, DISTANCE);
        outline(target.0, target.1, target.2, target.3, hair, live, lines);
        for g in gaps {
            let value = len(g.span.len());
            let hit = if g.along_x {
                if let Some((x, s)) = g.extension {
                    lines.push(rect(x, s.start, hair, s.len(), live));
                }
                span_x(g.span, g.at, hair, blue, lines);
                place_label(placer, labels, value.clone(), BLUE, false, &|w| x_candidates(g.span, g.at, w))
            } else {
                if let Some((y, s)) = g.extension {
                    lines.push(rect(s.start, y, s.len(), hair, live));
                }
                span_y(g.span, g.at, hair, blue, lines);
                place_label(placer, labels, value.clone(), BLUE, false, &|w| y_candidates(g.span, g.at, w))
            };
            hits.push((hit, value));
        }
    }

    // 截图时整个在选区里的固定标注、测量框，标签也尽量放在选区里，免得被裁掉
    let frame = r.capture_frame(index);

    for pin in r.pins.iter().filter(|p| p.display == screen.key) {
        let color = MEASURE;
        span_x(pin.h, pin.at.1, hair, color, lines);
        span_y(pin.v, pin.at.0, hair, color, lines);
        let (wt, ht) = (len(pin.h.len()), len(pin.v.len()));
        let a = place_label(placer, labels, wt.clone(), TEAL, true, &|w| {
            keep_inside(frame, Rect::new(pin.h.start, pin.at.1, pin.h.len(), 0.0), w, x_candidates(pin.h, pin.at.1, w))
        });
        let b = place_label(placer, labels, ht.clone(), TEAL, true, &|w| {
            keep_inside(frame, Rect::new(pin.at.0, pin.v.start, 0.0, pin.v.len()), w, y_candidates(pin.v, pin.at.0, w))
        });
        hits.push((a, wt));
        hits.push((b, ht));
    }

    let preview = r.box_tool.preview.iter().map(|b| (b, false));
    for (b, fixed) in preview.chain(r.boxes.iter().map(|b| (b, true))).filter(|(b, _)| b.display == screen.key) {
        lines.push(rect(b.x, b.y, b.w, b.h, BOX_FILL));
        outline(b.x, b.y, b.w, b.h, hair, MEASURE, lines);
        let text = format!("{} × {}", len(b.w), len(b.h));
        let (bx, by, bw, bh) = (b.x, b.y, b.w, b.h);
        let candidates = move |w: f32| -> Vec<(f32, f32)> {
            let all = vec![
                (bx, by - 4.0 - LABEL_H),
                (bx, by + bh + 4.0),
                (bx + 4.0, by + 4.0),
                (bx + bw - w, by - 4.0 - LABEL_H),
            ];
            keep_inside(frame, Rect::new(bx, by, bw, bh), w, all)
        };
        let r = place_label(placer, labels, text.clone(), TEAL, fixed, &candidates);
        hits.push((r, text));
    }
}

/// `outer` 装得下 `inner`（差半个点以内算装得下：选区常常正好贴着线和框的边）。
pub(super) fn contains(outer: RectPt, inner: Rect) -> bool {
    const SLACK: f32 = 0.5;
    inner.x >= outer.0 - SLACK
        && inner.y >= outer.1 - SLACK
        && inner.x + inner.w <= outer.0 + outer.2 + SLACK
        && inner.y + inner.h <= outer.1 + outer.3 + SLACK
}

/// `what`（被标的线或框）整个在截图选区里时，标签先试选区里放得下的位置。
fn keep_inside(frame: Option<RectPt>, what: Rect, w: f32, all: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    let Some(frame) = frame.filter(|f| contains(*f, what)) else { return all };
    let (mut inside, outside): (Vec<_>, Vec<_>) =
        all.into_iter().partition(|&(x, y)| contains(frame, Rect::new(x, y, w, LABEL_H)));
    inside.extend(outside);
    inside
}

/// 横向尺寸标签的候选：线中点上方、下方，再到两端外侧。
fn x_candidates(s: Span, y: f32, w: f32) -> Vec<(f32, f32)> {
    let mid = (s.start + s.end) / 2.0 - w / 2.0;
    vec![
        (mid, y - 4.0 - LABEL_H),
        (mid, y + 4.0),
        (s.start - 4.0 - w, y - LABEL_H / 2.0),
        (s.end + 4.0, y - LABEL_H / 2.0),
    ]
}

/// 纵向尺寸标签的候选：线中点右侧、左侧，再到两端外侧。
fn y_candidates(s: Span, x: f32, w: f32) -> Vec<(f32, f32)> {
    let mid = (s.start + s.end) / 2.0 - LABEL_H / 2.0;
    vec![(x + 6.0, mid), (x - 6.0 - w, mid), (x - w / 2.0, s.start - 4.0 - LABEL_H), (x - w / 2.0, s.end + 4.0)]
}

/// 1 物理像素粗的矩形边框，边框压在框的边界上（与参考线的画法一致）。
fn outline(x: f32, y: f32, w: f32, h: f32, hair: f32, color: Color, out: &mut Vec<Prim>) {
    out.push(rect(x, y, w, hair, color));
    out.push(rect(x, y + h - hair, w, hair, color));
    out.push(rect(x, y, hair, h, color));
    out.push(rect(x + w - hair, y, hair, h, color));
}

/// 横向尺寸线：`s` 在高度 `y` 处，两端短竖线。
pub(super) fn span_x(s: Span, y: f32, hair: f32, color: Color, out: &mut Vec<Prim>) {
    out.push(rect(s.start, y, s.len(), hair, color));
    out.push(rect(s.start, y - TICK / 2.0, hair, TICK, color));
    out.push(rect(s.end - hair, y - TICK / 2.0, hair, TICK, color));
}

/// 纵向尺寸线：`s` 在 `x` 处，两端短横线。
pub(super) fn span_y(s: Span, x: f32, hair: f32, color: Color, out: &mut Vec<Prim>) {
    out.push(rect(x, s.start, hair, s.len(), color));
    out.push(rect(x - TICK / 2.0, s.start, TICK, hair, color));
    out.push(rect(x - TICK / 2.0, s.end - hair, TICK, hair, color));
}
