//! 测距：实时测距（主动选择测距工具）、固定标注、元素框、测量转参考线、框选测量。
//! 纯计算在 `crate::model::measure`，这里只接状态。

use super::{CaptureState, EDGE_THRESHOLD, Pointer, Ruler, Screen, Tool};
use crate::model::guides::Axis;
use crate::model::measure::{self, Gap, Metrics, Rect, Span};
use crate::model::snap::{self, Region};
use crate::model::store::{SavedPin, SavedRect};

/// 光标处的测量：`h` 是光标所在行左右两侧最近的边，`v` 是所在列上下两侧最近的边（逻辑点）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Probe {
    pub screen: usize,
    pub at: (f32, f32),
    pub h: Span,
    pub v: Span,
    /// 是否读到了屏幕像素；没读到时只测到参考线和屏幕边，标签要说明。
    pub pixels: bool,
}

/// 固定在屏幕上的一次测距。
#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    pub id: u64,
    pub display: String,
    pub at: (f32, f32),
    pub h: Span,
    pub v: Span,
}

/// 一个测量框，坐标是所在显示器内的逻辑点。
#[derive(Clone, Debug, PartialEq)]
pub struct MeasureBox {
    pub id: u64,
    pub display: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl MeasureBox {
    pub fn contains(&self, p: (f32, f32)) -> bool {
        p.0 >= self.x && p.0 <= self.x + self.w && p.1 >= self.y && p.1 <= self.y + self.h
    }

    /// 点在框的边上（内外各 `PIN_HIT` 以内）。测距工具只认边，框里面照样能测距。
    fn on_border(&self, p: (f32, f32)) -> bool {
        let grown = MeasureBox {
            x: self.x - PIN_HIT,
            y: self.y - PIN_HIT,
            w: self.w + 2.0 * PIN_HIT,
            h: self.h + 2.0 * PIN_HIT,
            ..self.clone()
        };
        let inner_w = self.w - 2.0 * PIN_HIT;
        let inner_h = self.h - 2.0 * PIN_HIT;
        let deep_inside = inner_w > 0.0
            && inner_h > 0.0
            && p.0 > self.x + PIN_HIT
            && p.0 < self.x + self.w - PIN_HIT
            && p.1 > self.y + PIN_HIT
            && p.1 < self.y + self.h - PIN_HIT;
        grown.contains(p) && !deep_inside
    }
}

/// 小于这个尺寸（逻辑点）的框当作误触，不保留。
const MIN_BOX: f32 = 1.0;
/// 离固定标注的尺寸线多近（逻辑点）算点中了它。
const PIN_HIT: f32 = 5.0;

/// 测量结果的文字，⌘C 复制的就是它。
fn size_text(r: &Ruler, screen: usize, w: f32, h: f32) -> String {
    let m = r.metrics(&r.screens[screen]);
    format!("{} × {}", m.length(r.unit(), w), m.length(r.unit(), h))
}

impl Ruler {
    /// 这些状态下光标一动画面就要变：放线、拖线、框选、测距，以及「线到光标」「框到框」距离。
    /// 框到框只在框选、测距工具下跟着光标重画。
    pub(super) fn tracks_pointer(&self) -> bool {
        if self.capturing() {
            return true;
        }
        let distance_to_selected = self.selected.is_some() && self.editing();
        self.placement.is_some()
            || self.drag.is_some()
            || self.box_tool.start.is_some()
            || (self.editing() && matches!(self.tool, Tool::Box | Tool::Measure))
            // 光标在标注面板上：按钮说明要跟着光标变（只在面板上跟，免得画标注时整屏跟着光标重画）
            || self.pointer_on_annotate_panel()
            || distance_to_selected
    }

    /// 这块屏的换算参数，带上长度缩放系数。所有长度标签都从这里取，缩放才处处一致。
    pub fn metrics(&self, screen: &Screen) -> Metrics {
        Metrics { factor: self.settings.length_scale.factor(), ..screen.metrics() }
    }

    pub(super) fn cycle_length_scale(&mut self) {
        let scale = self.settings.length_scale.next();
        self.settings.length_scale = scale;
        log::info!("长度缩放：{}", crate::i18n::with_lang(crate::i18n::Lang::Zh, || scale.label()));
        self.mark_dirty();
        self.touch();
        self.toast(if scale.is_identity() {
            crate::tr!("长度缩放：不缩放", "Length scale: none").to_owned()
        } else {
            crate::trf!(
                "长度缩放：{}（pt / px 标签按它换算，mm 不变）",
                "Length scale: {} (pt / px labels are scaled by it; mm is unchanged)",
                scale.label()
            )
        });
    }

    /// 选中的测量框到「目标」的间距：目标是光标所在的另一个框（框套框时取最小的），
    /// 测距工具下也可量到实时识别的元素框；没有屏幕录制授权时只测到参考线和屏幕边，不算元素。仅框选、测距工具下显示。
    pub fn box_gaps(&self, screen: usize) -> Option<(Rect, Vec<Gap>)> {
        let show = self.editing() && matches!(self.tool, Tool::Box | Tool::Measure);
        if !show || self.capturing() || self.drag.is_some() || self.box_tool.start.is_some() {
            return None;
        }
        let key = &self.screens.get(screen)?.key;
        let p = self.pointer.filter(|p| p.screen == screen)?;
        let a = self.boxes.iter().find(|b| Some(b.id) == self.box_tool.selected && &b.display == key)?;
        let hovered = self
            .boxes
            .iter()
            .filter(|b| b.id != a.id && &b.display == key && b.contains(p.local))
            .min_by(|x, y| (x.w * x.h).total_cmp(&(y.w * y.h)))
            .map(|b| (b.x, b.y, b.w, b.h));
        let element = || {
            self.probe
                .filter(|pr| pr.screen == screen && pr.pixels)
                .map(|pr| (pr.h.start, pr.v.start, pr.h.len(), pr.v.len()))
        };
        let target = hovered.or_else(element)?;
        let gaps = measure::gaps((a.x, a.y, a.w, a.h), target);
        (!gaps.is_empty()).then_some((target, gaps))
    }

    pub(super) fn restore_measurements(&mut self, boxes: Vec<SavedRect>, pins: Vec<SavedPin>) {
        for b in boxes {
            let id = self.next_id();
            self.boxes.push(MeasureBox { id, display: b.display, x: b.x, y: b.y, w: b.w, h: b.h });
        }
        for p in pins {
            let id = self.next_id();
            let span = |(start, end): (f32, f32)| Span { start, end };
            self.pins.push(Pin { id, display: p.display, at: p.at, h: span(p.h), v: span(p.v) });
        }
    }

    pub(super) fn saved_measurements(&self) -> (Vec<SavedRect>, Vec<SavedPin>) {
        let boxes = self
            .boxes
            .iter()
            .map(|b| SavedRect { display: b.display.clone(), x: b.x, y: b.y, w: b.w, h: b.h })
            .collect();
        let pins = self
            .pins
            .iter()
            .map(|p| SavedPin {
                display: p.display.clone(),
                at: p.at,
                h: (p.h.start, p.h.end),
                v: (p.v.start, p.v.end),
            })
            .collect();
        (boxes, pins)
    }

    /// 框选起点：两个方向分别吸附到最近的像素边缘。
    pub(super) fn start_box(&mut self, screen: usize, region: Option<&Region>) {
        let Some(p) = self.pointer.filter(|p| p.screen == screen) else { return };
        let start = self.snap_point(p, region);
        self.box_tool.start = Some((screen, start));
        self.box_tool.preview = Some(self.make_box(screen, start, start));
        self.selected = None;
    }

    pub(super) fn drag_box(&mut self, region: Option<&Region>) {
        let Some((screen, start)) = self.box_tool.start else { return };
        // 拖到别的屏上时框停在最后的位置
        let Some(p) = self.pointer.filter(|p| p.screen == screen) else { return };
        let end = self.snap_point(p, region);
        let preview = self.make_box(screen, start, end);
        if self.box_tool.preview.as_ref() != Some(&preview) {
            self.box_tool.preview = Some(preview);
            self.touch();
        }
    }

    pub(super) fn finish_box(&mut self) {
        self.box_tool.by_keyboard = false;
        let Some((screen, _)) = self.box_tool.start.take() else { return };
        if let Some(b) = self.box_tool.preview.take().filter(|b| b.w >= MIN_BOX && b.h >= MIN_BOX) {
            log::info!("测量框 {} ({}, {}) {}×{}", b.display, b.x, b.y, b.w, b.h);
            self.last_measure = Some(size_text(self, screen, b.w, b.h));
            self.checkpoint();
            let id = self.next_id();
            self.boxes.push(MeasureBox { id, ..b });
            self.mark_dirty();
        } else {
            // 在空白处单击（没拖出框）：取消选中的框
            self.box_tool.selected = None;
        }
        self.touch();
    }

    pub(super) fn cancel_box(&mut self) {
        self.cancel_box_edit();
        self.box_tool.start = None;
        self.box_tool.preview = None;
        self.box_tool.by_keyboard = false;
    }

    /// 删除光标处的测量框。认的区域和挑哪个框都与拖动编辑一致（`box_hit_at`，含框外 4pt 的边）。
    pub(super) fn remove_box_at(&mut self, screen: usize, point: (f32, f32)) -> bool {
        let Some((id, _)) = self.box_hit_at(screen, point) else { return false };
        let Some(index) = self.boxes.iter().position(|b| b.id == id) else { return false };
        self.checkpoint();
        let removed = self.boxes.remove(index);
        if self.box_tool.selected == Some(removed.id) {
            self.box_tool.selected = None;
        }
        self.mark_dirty();
        self.touch();
        true
    }

    /// 点中的固定标注：点在它的横、竖尺寸线附近（后画的在上面，先算它）。
    fn pin_at(&self, screen: usize, point: (f32, f32)) -> Option<usize> {
        let key = &self.screens[screen].key;
        self.pins.iter().rposition(|p| {
            let on_h = (point.1 - p.at.1).abs() <= PIN_HIT && point.0 >= p.h.start && point.0 <= p.h.end;
            let on_v = (point.0 - p.at.0).abs() <= PIN_HIT && point.1 >= p.v.start && point.1 <= p.v.end;
            &p.display == key && (on_h || on_v)
        })
    }

    fn box_border_at(&self, screen: usize, point: (f32, f32)) -> Option<usize> {
        let key = &self.screens[screen].key;
        self.boxes.iter().rposition(|b| &b.display == key && b.on_border(point))
    }

    /// 测距工具里点在已有的固定标注尺寸线或测量框边上。
    pub(super) fn measurement_hit(&self, screen: usize, point: (f32, f32)) -> bool {
        self.pin_at(screen, point).is_some() || self.box_border_at(screen, point).is_some()
    }

    /// 测距工具里双击：删除点中的固定标注，否则删除点中边的测量框。
    pub(super) fn remove_measurement_or_box_border(&mut self, screen: usize, point: (f32, f32)) {
        if self.remove_measurement_at(screen, point) {
            return;
        }
        if let Some(index) = self.box_border_at(screen, point) {
            self.checkpoint();
            self.boxes.remove(index);
            self.mark_dirty();
            self.touch();
        }
    }

    /// 删除点中的固定标注。
    pub(super) fn remove_measurement_at(&mut self, screen: usize, point: (f32, f32)) -> bool {
        let Some(index) = self.pin_at(screen, point) else { return false };
        self.checkpoint();
        self.pins.remove(index);
        self.mark_dirty();
        self.touch();
        true
    }

    fn make_box(&self, screen: usize, a: (f32, f32), b: (f32, f32)) -> MeasureBox {
        let (x, y, w, h) = measure::normalize(a, b);
        MeasureBox { id: 0, display: self.screens[screen].key.clone(), x, y, w, h }
    }

    /// ⌥ 单击测距：沿元素四边生成参考线。落在屏幕边上的（多半是没认出元素边）和已有的线不重复放。
    fn add_edge_guides(&mut self, probe: &Probe, key: &str) {
        if !probe.pixels {
            return self.toast(crate::tr!(
                "读不到屏幕像素，认不出元素的边（需要屏幕录制授权）",
                "Can't read the screen to find the element's edges (Screen Recording permission is needed)"
            ));
        }
        let (w, h) = self.screens[probe.screen].size();
        let edges = [
            (Axis::Vertical, probe.h.start, w),
            (Axis::Vertical, probe.h.end, w),
            (Axis::Horizontal, probe.v.start, h),
            (Axis::Horizontal, probe.v.end, h),
        ];
        let fresh: Vec<(Axis, f32)> = edges
            .into_iter()
            .filter(|&(axis, pos, limit)| pos > 0.0 && pos < limit && self.guides.at(key, axis, pos).is_none())
            .map(|(axis, pos, _)| (axis, pos))
            .collect();
        if fresh.is_empty() {
            return self.toast(crate::tr!("元素四边已经有参考线了", "The element's edges already have guides"));
        }
        self.checkpoint();
        let count = fresh.len();
        for (axis, pos) in fresh {
            let id = self.guides.add(key, axis, pos);
            self.label_at_click(probe.screen, id, probe.at);
        }
        self.mark_dirty();
        self.touch();
        self.toast(crate::trf!(
            "已沿元素四边生成 {count} 条参考线（⌘Z 撤销）",
            "Added {count} guides along the element's edges (⌘Z to undo)"
        ));
    }

    fn snap_point(&self, p: Pointer, region: Option<&Region>) -> (f32, f32) {
        (self.snap(p, Axis::Vertical, region).0, self.snap(p, Axis::Horizontal, region).0)
    }

    /// 测距工具的单击：固定这次测量；⇧ 量出光标所在元素的框；⌥ 把元素四边生成参考线。
    pub(super) fn measure_click(&mut self, shift: bool, alt: bool) {
        let Some(probe) = self.compute_probe(true) else { return };
        let key = self.screens[probe.screen].key.clone();
        if alt {
            self.add_edge_guides(&probe, &key);
            return;
        }
        self.checkpoint();
        if shift {
            let (w, h) = (probe.h.len(), probe.v.len());
            let id = self.next_id();
            self.boxes.push(MeasureBox { id, display: key, x: probe.h.start, y: probe.v.start, w, h });
            self.last_measure = Some(size_text(self, probe.screen, w, h));
        } else {
            let id = self.next_id();
            self.pins.push(Pin { id, display: key, at: probe.at, h: probe.h, v: probe.v });
        }
        self.mark_dirty();
        self.touch();
    }

    pub(super) fn update_probe(&mut self) {
        let probe = self.compute_probe(false);
        if let Some(p) = probe
            && self.probe != probe
        {
            self.last_measure = Some(size_text(self, p.screen, p.h.len(), p.v.len()));
        }
        self.probe = probe;
    }

    /// 从光标沿所在行、列向四个方向走到第一个明显变色的像素，参考线和屏幕边也算终点。
    /// 没有屏幕录制授权时只测到参考线和屏幕边。`force` 用于测距工具的单击，不看当前是否在显示。
    fn compute_probe(&self, force: bool) -> Option<Probe> {
        // 截图模式只在认元素时强制测（`force`），不画实时测距
        let active = !self.capturing() && self.editing() && self.tool == Tool::Measure;
        if !self.visible || (!active && !force) || self.box_tool.start.is_some() {
            return None;
        }
        let p = self.pointer?;
        let screen = &self.screens[p.screen];
        let (w, h) = screen.size();
        let stops = |axis: Axis| -> Vec<f32> {
            self.guides.on_display(&screen.key).filter(|g| g.axis == axis).map(|g| g.pos).collect()
        };
        let scale = screen.scale;
        let (cx, cy) = ((p.local.0 * scale).floor() as i64, (p.local.1 * scale).floor() as i64);
        let (w_px, h_px) = ((w * scale).round() as usize, (h * scale).round() as usize);

        let mut edges = [None; 4];
        let mut pixels = false;
        if let CaptureState::Ready(capture) = &self.capture
            && cx >= 0
            && cy >= 0
        {
            let from = (cx as usize, cy as usize);
            let to_pt = |b: Option<usize>| b.map(|b| b as f32 / scale);
            if let Some(row) = capture.region(screen.display_id, 0, cy, w_px, 1) {
                pixels = true;
                edges[0] = to_pt(snap::scan_until_change(&row, Axis::Vertical, from, false, EDGE_THRESHOLD));
                edges[1] = to_pt(snap::scan_until_change(&row, Axis::Vertical, from, true, EDGE_THRESHOLD));
            }
            if let Some(column) = capture.region(screen.display_id, cx, 0, 1, h_px) {
                edges[2] = to_pt(snap::scan_until_change(&column, Axis::Horizontal, from, false, EDGE_THRESHOLD));
                edges[3] = to_pt(snap::scan_until_change(&column, Axis::Horizontal, from, true, EDGE_THRESHOLD));
            }
        }
        Some(Probe {
            screen: p.screen,
            at: p.local,
            h: measure::span(p.local.0, w, edges[0], edges[1], &stops(Axis::Vertical)),
            v: measure::span(p.local.1, h, edges[2], edges[3], &stops(Axis::Horizontal)),
            pixels,
        })
    }
}
