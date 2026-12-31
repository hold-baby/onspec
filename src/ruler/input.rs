//! 光标与鼠标：轮询全局光标、算悬停/预览线/吸附、拖线、点击穿透，以及覆盖窗口的按下/松开/右键/滚轮。

use std::time::Instant;

use super::box_edit::{BoxPress, box_press};
use super::{DRAG_THRESHOLD, EDGE_THRESHOLD, HOVER_TOLERANCE, Placement, Pointer, Ruler, SNAP_RADIUS, Tool};
use crate::model::guides::{Axis, GuideId, quantize};
use crate::model::snap::{self, Region};
use crate::platform::mac;

/// 光标、按下、滚轮这些输入的过程记账。
#[derive(Default)]
pub(super) struct InputTrack {
    /// 按下时的光标位置，以及开始移动时是否要记撤销点（新放的线在放下时已经记过）。
    /// 还没移动超过阈值时为 Some。
    pub(super) press: Option<((f32, f32), bool)>,
    /// 正在拖的线按下时的位置，以及开始移动时记的撤销点（Esc 撤回拖动用）。
    pub(super) drag_from: Option<(f32, Option<u64>)>,
    /// 刚放下、还没松手的线：放它之前每段距离标在哪。拖着它时两侧的距离跟着光标标，路过的还原。
    pub(super) labels_before: Option<Vec<(GuideId, Option<f32>)>>,
    /// 光标最近一次移动的时间：只在移动后的一小段时间内高频轮询。
    pub(super) last_motion: Option<Instant>,
    /// 上一轮系统光标的位置。`pointer` 在工具栏上恒为 None，判断「人还在不在」要用这个。
    pub(super) last_cursor: (f64, f64),
    /// 方向键移动的光标：(精确位置, 系统光标实际停在的位置)。系统光标只能停在整数点上，
    /// Retina 上 1 个物理像素是 0.5pt，所以精确位置自己记；鼠标一动就作废。
    pub(super) virtual_cursor: Option<((f64, f64), (f64, f64))>,
    /// 截图模式用双击或工具条按钮确认后，双击的第二下不能落到退出后的工具上（竖线工具会在那里放一条线）。
    pub(super) swallow_double: bool,
    /// 光标在设置窗口、欢迎窗上，鼠标归它们（见 `Ruler::pointer_on_own_window`）。
    pub(super) on_own_window: bool,
    /// 上一轮系统累计的鼠标按下次数（`mac::mouse_down_count`），用来发现穿透出去的点击。
    pub(super) mouse_downs: Option<u32>,
    /// 本轮 tick 里菜单栏菜单开着或刚关：这时的点击是在操作菜单。
    pub(super) menu_busy: bool,
    /// 覆盖层上滚轮累计的距离（逻辑点），够一档才算滚了一格。
    pub(super) wheel: f32,
}

impl Ruler {
    fn locate(&self, global: (f64, f64)) -> Option<Pointer> {
        let screen = self.screens.iter().position(|s| s.frame.contains(global))?;
        let frame = self.screens[screen].frame;
        Some(Pointer { screen, local: ((global.0 - frame.x) as f32, (global.1 - frame.y) as f32) })
    }

    pub(super) fn poll_pointer(&mut self) {
        self.mods = mac::modifiers();
        let real = mac::cursor();
        let global = match self.input.virtual_cursor {
            Some((precise, at)) if at == real => precise,
            _ => {
                self.input.virtual_cursor = None;
                real
            }
        };
        // 光标动了就算有人在操作，哪怕它在工具栏上、不在任何覆盖层里
        if real != self.input.last_cursor {
            self.input.last_cursor = real;
            self.note_activity();
        }
        // 光标在工具栏、设置窗口上时，对覆盖层来说相当于不在任何屏幕上
        let at = self.locate(global);
        self.input.on_own_window = self.pointer_on_own_window(global, at);
        let pointer = at.filter(|_| !self.toolbar.over && !self.input.on_own_window);
        if pointer != self.pointer {
            self.input.last_motion = Some(std::time::Instant::now());
        }
        self.pointer = pointer;
        // 先用本轮输入同步采集，再读取像素或处理松开。
        self.poll_capture();

        if !mac::left_button_down() {
            // 松开发生在穿透状态或别的窗口里时，窗口收不到 mouse_up，这里兜底结束拖动和框选。
            self.release_gap_label();
            self.end_drag();
            self.end_box_edit();
            self.region_release();
            self.annotate_release();
            if !self.box_tool.by_keyboard {
                self.finish_box();
            }
        }

        if !mac::left_button_down() {
            self.design_load.drag = None;
            self.line_release();
        }
        self.drag_design();
        self.track_design_hover();
        let downs = mac::mouse_down_count();
        if self.input.mouse_downs.replace(downs).is_some_and(|last| last != downs) {
            self.leave_design_on_outside_press();
        }

        let region = self.sample_around_pointer();
        if let Some(id) = self.drag {
            self.drag_to(id, region.as_ref());
        }
        self.drag_gap_label();
        self.drag_box(region.as_ref());
        self.drag_box_edit(region.as_ref());
        self.update_region(region.as_ref());
        self.annotate_drag();
        self.refresh_targets(region.as_ref());
        self.update_probe();
        self.update_loupe(region.as_ref());
    }

    /// 按着 ⌥ 是不是要放线。用户关掉这一项后，⌥ 留给下面的应用；截图模式里下面的应用收不到鼠标，照常能放。
    pub(super) fn option_places(&self) -> bool {
        self.mods.alt && (self.settings.option_guides || self.capturing())
    }

    /// 指针、叠加工具下按住 ⌥ 临时放线（钉住图后停在叠加工具里，放线不该因此失效）；
    /// Ctrl 组合键期间、正拖着图时不放。
    pub(super) fn placing_axis(&self) -> Option<Axis> {
        let dragging = self.design_load.drag.is_some() || self.line_grabbed();
        if !self.visible || self.mods.ctrl || self.box_tool.start.is_some() || dragging {
            return None;
        }
        // 截图模式里不看工具，只认按住 ⌥
        if self.capturing() {
            return (self.option_places() && self.capture_can_place()).then_some(Axis::Vertical);
        }
        match self.tool {
            Tool::Pointer | Tool::Overlay if self.option_places() => Some(Axis::Vertical),
            tool => tool.axis(),
        }
    }

    /// 按当前光标位置算出悬停的线和预览线。
    pub(super) fn refresh_targets(&mut self, region: Option<&Region>) {
        // 截图模式里按着 ⌥ 按下了：预览线停在按下处，松开放的就是它
        if let Some(p) = self.pending_guide() {
            (self.hover, self.gap_labels.hover, self.placement) = (None, None, Some(p));
            return;
        }
        // 叠加工具下鼠标拖的是设计稿、截图模式里是选区，按住 ⌥ 才抓参考线
        let grab = self.visible
            && !self.settings.guides_locked
            && if self.capturing() || self.tool == Tool::Overlay {
                self.placing_axis().is_some()
            } else {
                self.tool != Tool::Annotate
            };
        // 按着数字时光标可能已经拖出它了，还算停在上面
        self.gap_labels.hover = self.gap_drag().or_else(|| {
            let p = self.pointer.filter(|_| grab && self.drag.is_none())?;
            self.gap_label_at(p.screen, p.local)
        });
        // 数字画在线的上面，盖着线的地方归它
        let on_number = self.gap_labels.hover.is_some();
        self.hover = match (grab && !on_number, self.drag, self.pointer) {
            (true, None, Some(p)) => self.guides.hit(&self.screens[p.screen].key, p.local, HOVER_TOLERANCE),
            _ => None,
        };
        self.placement = match (self.placing_axis().filter(|_| !on_number), self.hover, self.pointer, self.drag) {
            (Some(axis), None, Some(p), None) => {
                let axis = if self.mods.shift { axis.flip() } else { axis };
                let (pos, snapped) = self.snap(p, axis, region);
                Some(Placement { screen: p.screen, axis, pos, snapped })
            }
            _ => None,
        };
    }

    /// 需要读像素的时候：放线、拖动、框选、测距，或者放大镜要显示。
    pub(super) fn wants_pixels(&self) -> bool {
        self.visible
            && (self.editing() || self.capturing() || (self.option_places() && !self.mods.ctrl) || self.drag.is_some())
    }

    /// 光标周围一块像素，吸附与放大镜共用。
    pub(super) fn sample_around_pointer(&self) -> Option<Region> {
        let p = self.pointer.filter(|_| self.wants_pixels())?;
        let screen = &self.screens[p.screen];
        let loupe_half = super::loupe_pixels(self.settings.loupe_zoom, screen.scale) / 2;
        let reach = ((SNAP_RADIUS * screen.scale).ceil() as usize).max(loupe_half) + 2;
        let (cx, cy) = ((p.local.0 * screen.scale) as i64, (p.local.1 * screen.scale) as i64);
        let side = reach * 2 + 1;
        self.pixel_region(p.screen, cx - reach as i64, cy - reach as i64, side, side)
    }

    /// 吸附是否生效：工具栏开关，按住 ⌘ 临时取反。
    fn snapping(&self) -> bool {
        self.settings.snap != self.mods.cmd
    }

    /// 光标处的线位置：不吸附或没有像素时只对齐到物理像素，否则吸附到最近的边。
    pub(super) fn snap(&self, p: Pointer, axis: Axis, region: Option<&Region>) -> (f32, bool) {
        let screen = &self.screens[p.screen];
        let raw = quantize(axis.coord(p.local), screen.scale);
        if !self.snapping() {
            return (raw, false);
        }
        let cursor_px = (p.local.0 * screen.scale, p.local.1 * screen.scale);
        let radius = (SNAP_RADIUS * screen.scale).round() as usize;
        let edge = region
            .and_then(|region| snap::nearest_edge(region, axis, cursor_px, radius, EDGE_THRESHOLD))
            .map(|boundary| boundary as f32 / screen.scale);
        // 像素边缘和网格线都是吸附目标，取离光标近的
        let at = axis.coord(p.local);
        let grid = self.grid_snap(p, axis, SNAP_RADIUS).map(|s| quantize(s, screen.scale));
        match (edge, grid) {
            (Some(e), Some(g)) => ((if (g - at).abs() < (e - at).abs() { g } else { e }), true),
            (Some(v), None) | (None, Some(v)) => (v, true),
            (None, None) => (raw, false),
        }
    }

    pub(super) fn drag_to(&mut self, id: GuideId, region: Option<&Region>) {
        let Some(guide) = self.guides.get(id).cloned() else {
            self.drag = None;
            return;
        };
        // 拖到别的屏上时线留在原屏，停在最后的位置。
        let Some(p) = self.pointer.filter(|p| self.screens[p.screen].key == guide.display) else { return };
        if let Some((origin, needs_checkpoint)) = self.input.press {
            let moved = (p.local.0 - origin.0).hypot(p.local.1 - origin.1);
            if moved < DRAG_THRESHOLD {
                return;
            }
            // 真正开始移动时才记撤销点，单击选中不产生撤销步骤；新放的线放下时已经记过
            self.input.press = None;
            if needs_checkpoint {
                let serial = self.checkpoint();
                if let Some((_, checkpoint)) = self.input.drag_from.as_mut() {
                    *checkpoint = Some(serial);
                }
            }
        }
        let (pos, _) = self.snap(p, guide.axis, region);
        let mut changed = false;
        if let Some(before) = self.input.labels_before.take() {
            let shown = self.guides.labels();
            self.guides.restore_labels(&before);
            changed = self.guides.set_pos(id, pos);
            self.label_at_click(p.screen, id, p.local);
            changed |= self.guides.labels() != shown;
            self.input.labels_before = Some(before);
        } else {
            changed |= self.guides.set_pos(id, pos);
        }
        if changed {
            self.touch();
        }
    }

    /// 结束拖动。只单击选中、没真正移动时不算修改。
    pub(super) fn end_drag(&mut self) {
        self.end_gap_drag();
        self.input.drag_from = None;
        self.input.labels_before = None;
        let moved = self.input.press.take().is_none();
        if self.drag.take().is_some() {
            if moved {
                self.mark_dirty();
            }
            self.touch();
        }
    }

    /// Esc：拖动中的线回到按下时的位置，拖动开始时记的撤销点作废。返回是否在拖。
    pub(super) fn revert_guide_drag(&mut self) -> bool {
        if self.revert_gap_drag() {
            return true;
        }
        let Some(id) = self.drag.take() else { return false };
        self.input.press = None;
        let fresh = self.input.labels_before.take();
        if let Some((from, checkpoint)) = self.input.drag_from.take() {
            if let Some(before) = &fresh {
                self.guides.restore_labels(before);
            }
            self.guides.set_pos(id, from);
            if let Some(at) = self.guides.get(id).and_then(|g| g.gap_at).filter(|_| fresh.is_some()) {
                self.guides.label_beside(id, at);
            }
            if let Some(serial) = checkpoint {
                self.discard_checkpoint(serial);
            }
        }
        self.touch();
        true
    }

    /// 鼠标正按着拖东西：线、框、图片、照片、标注或选区。
    pub(super) fn dragging(&self) -> bool {
        self.guide_grabbed()
            || self.box_tool.start.is_some()
            || self.box_tool.edit.is_some()
            || self.design_load.drag.is_some()
            || self.line_grabbed()
            || self.annotate_busy()
            || matches!(
                self.region_phase(),
                Some(super::Phase::Drawing { .. } | super::Phase::Selected { grab: Some(_), .. })
            )
    }

    /// 决定每块屏的窗口接管还是穿透鼠标；只在变化时调 AppKit。
    pub(super) fn sync_click_through(&mut self) {
        let pointer_screen = self.pointer.map(|p| p.screen);
        // 光标在 Onspec 自己的菜单栏图标上（且没在拖东西）时让点击穿过去：覆盖层层级比菜单栏高，接管的话点不到它。
        // 只让这一个图标，不让整条菜单栏：外接屏上的全屏应用，顶部那条是应用自己的内容
        let dragging = self.dragging();
        let icon = self.status_icon_frame().filter(|_| !dragging);
        let over_icon = self.pointer.zip(icon).map(|(p, f)| {
            let frame = self.screens[p.screen].frame;
            (p.screen, f.contains((frame.x + p.local.0 as f64, frame.y + p.local.1 as f64)))
        });
        // 叠加工具只接管设计稿本身，图外的点击照常交给下面的应用（按住 ⌥ 放线时除外）
        // 晾衣绳上的照片和按钮也一样
        let on_line = self.pointer.is_some_and(|p| self.line_hit(p.screen, p.local).is_some());
        let on_design = on_line || self.pointer.is_some_and(|p| self.design_wants_mouse(p.screen, p.local));
        let overlay_tool = self.tool == Tool::Overlay && !self.capturing();
        let editing = (self.editing() && !overlay_tool)
            || self.capturing()
            || self.design_load.drag.is_some()
            || self.line_grabbed();
        // 打开文件框开着时全部穿透：覆盖层层级比文件框高，接管鼠标就点不到框里的按钮
        let active = self.visible && !self.picking;
        let line_grabbed = self.line_grabbed() && !self.picking;
        let placing = self.placing_axis().is_some();
        let option_places = self.option_places();
        let grabbed = self.guide_grabbed();
        let on_guide = self.hover.is_some() || self.gap_labels.hover.is_some();
        let on_own_window = self.input.on_own_window;
        for (index, screen) in self.screens.iter_mut().enumerate() {
            let here = pointer_screen == Some(index);
            let on_icon = over_icon.is_some_and(|(s, inside)| s == index && inside);
            let capture = !on_icon
                && !on_own_window
                && match (active, editing) {
                    // 标注藏着时绳子还在：只接绳上的点击和拖动
                    (false, _) => line_grabbed || (here && on_line),
                    (true, true) => true,
                    (true, false) if here && on_design => true,
                    (true, false) if overlay_tool => grabbed || (here && placing),
                    // 指针工具：拖动中、按住 ⌥ 放线、或贴着线、距离的数字（按住 Ctrl 时点击照常交给下面的应用）
                    (true, false) => grabbed || (here && (option_places || (on_guide && !self.mods.ctrl))),
                };
            if screen.click_through == !capture {
                continue;
            }
            screen.click_through = !capture;
            if let Some(window) = &screen.ns_window {
                mac::set_click_through(window, !capture);
            }
        }
    }

    /// 覆盖层上按下左键：先看落在哪个界面元素上（截图工具条按钮、标注面板、可复制的标签），
    /// 都不是才交给当前工具（`mouse_down`）。命中区和画面出自同一份 `overlay_scene`。
    pub(super) fn overlay_down(
        &mut self,
        screen: usize,
        at: (f32, f32),
        clicks: usize,
        mods: crate::platform::mac::Mods,
    ) {
        // 文字输入条开着：点在覆盖层任何地方都是「写完了」，这一下不再画、不点按钮
        if self.text_entry_open() {
            self.finish_text_entry(true);
            return;
        }
        if screen >= self.screens.len() {
            return;
        }
        let scene = crate::scene::overlay_scene(self, screen);
        if let Some(&(_, button)) = scene.buttons.iter().find(|(r, _)| r.contains(at)) {
            self.mods.alt = mods.alt;
            self.region_button(button);
            return;
        }
        if let Some(&(_, item)) = scene.panel.iter().find(|(r, _)| r.contains(at)) {
            self.panel_button(item);
            return;
        }
        if let Some(button) = self.design_button_at(screen, at) {
            self.pointer = Some(Pointer { screen, local: at });
            self.design_button(button);
            return;
        }
        if let Some(hit) = self.line_hit(screen, at) {
            self.pointer = Some(Pointer { screen, local: at });
            self.line_press(screen, at, hit);
            return;
        }
        // 截图模式里单击标签也是在选区域，不复制
        if !self.capturing()
            && let Some((_, text)) = scene.hits.into_iter().find(|(r, _)| r.contains(at))
        {
            self.copy_text(text);
            return;
        }
        self.mouse_down(screen, at, clicks, mods);
    }

    /// 覆盖窗口里按下左键。`event` 是窗口（即屏幕）内坐标，`mods` 是按下那一刻的修饰键。
    fn mouse_down(&mut self, screen: usize, event: (f32, f32), click_count: usize, mods: crate::platform::mac::Mods) {
        // 方向键把光标移到半点上时，事件坐标只有整数点；用精确位置，落点才和预览线一致
        let local = match self.pointer {
            Some(p) if p.screen == screen && (p.local.0 - event.0).abs() < 1.0 && (p.local.1 - event.1).abs() < 1.0 => {
                p.local
            }
            _ => event,
        };
        self.pointer = Some(Pointer { screen, local });
        // 按下那一刻的修饰键以事件为准（轮询的可能晚几毫秒）：框选工具里 ⌘ 单击截框、⌥ 画新框
        self.mods.cmd = mods.cmd;
        self.mods.alt = mods.alt;
        self.mods.shift = mods.shift;
        if std::mem::take(&mut self.input.swallow_double) && click_count >= 2 {
            self.touch();
            return;
        }
        if self.capturing() {
            if self.capture_guide_press(screen, local, click_count >= 2) {
                self.touch();
                return;
            }
            self.capture_press(screen, local, click_count >= 2);
            return;
        }
        self.press_at(screen, local, click_count, mods.shift, mods.alt);
        self.touch();
    }

    /// 截图模式里不归参考线管的按下：画标注，或选区域、改选区。
    pub(super) fn capture_press(&mut self, screen: usize, local: (f32, f32), double: bool) {
        // 画标注时：手柄仍是改选区，选区所在屏的其余地方是画标注，别的屏不理
        if self.capture_annotating() && !self.on_region_handle(screen, local) {
            if self.capture_annotation_screen(screen) {
                self.annotate_press(screen, local, double);
            }
        } else {
            self.region_press(screen, local, double);
        }
        self.touch();
    }

    /// 在 `local` 处执行当前工具的「单击」。鼠标按下和 Return 都走这里。
    pub(super) fn press_at(&mut self, screen: usize, local: (f32, f32), click_count: usize, shift: bool, alt: bool) {
        // 光标跳动后立刻点击时，上一次轮询的悬停/预览已过期，按事件位置重算。
        let region = self.sample_around_pointer();
        self.refresh_targets(region.as_ref());
        log::debug!("按下 {local:?} 次数 {click_count} 工具 {:?} 悬停 {:?}", self.tool, self.hover);
        let double = click_count >= 2;
        if self.press_gap_label(screen, local) {
            // 拖数字，或松开时复制它
        } else if let Some(id) = self.hover {
            self.press_guide(id, local, double);
        } else if self.editing() && self.tool == Tool::Overlay && self.placement.is_none() {
            // 双击关闭钉图；自己打开的设计稿文件不关，免得对齐到一半误触丢掉位置
            // 只认正好第二下：连点关掉一张后，不能接着关掉它下面的
            let id = self.design_at(screen, local).filter(|_| click_count == 2);
            match id.filter(|id| self.designs.iter().any(|d| d.id() == *id && d.is_pin())) {
                Some(id) => self.close_design(id),
                None => self.start_design_drag(screen, local),
            }
        } else if self.editing() && self.tool == Tool::Annotate {
            self.annotate_press(screen, local, double);
        } else if self.editing() && self.tool == Tool::Box {
            let on_box = self.box_hit_at(screen, local).is_some();
            match box_press(double, alt, on_box) {
                BoxPress::Delete => {
                    self.remove_box_at(screen, local);
                }
                BoxPress::Edit => {
                    self.start_box_edit(screen, local, self.mods.cmd);
                }
                BoxPress::Draw => self.start_box(screen, region.as_ref()),
            }
        } else if self.editing() && self.tool == Tool::Measure {
            // 点在已有的固定标注或测量框上：单击不新建，双击删除
            if self.measurement_hit(screen, local) {
                if double {
                    self.remove_measurement_or_box_border(screen, local);
                }
            } else {
                self.measure_click(shift, alt);
            }
        } else if let Some(p) = self.placement.filter(|p| p.screen == screen) {
            self.place_guide(screen, local, p);
        } else {
            self.selected = None;
        }
        self.placement = None;
        self.touch();
    }

    /// 按在一条线上：选中、准备拖它；双击删除。
    pub(super) fn press_guide(&mut self, id: GuideId, local: (f32, f32), double: bool) {
        if double {
            self.checkpoint();
            self.guides.remove(id);
            self.selected = None;
            self.drag = None;
            self.mark_dirty();
        } else {
            // 线和框同时只选中一个：方向键、⌫ 作用在哪个才明确
            self.select_and_grab(id, local);
        }
    }

    /// 在预览线 `p` 处放一条参考线，接着可以拖它。
    pub(super) fn place_guide(&mut self, screen: usize, local: (f32, f32), p: Placement) {
        let key = self.screens[screen].key.clone();
        // 预览线吸到了一条已有的线上（吸附半径比悬停容差大）：选中它，不叠第二条
        if let Some(id) = self.guides.at(&key, p.axis, p.pos) {
            if self.settings.guides_locked {
                self.selected = Some(id);
            } else {
                self.select_and_grab(id, local);
            }
            return;
        }
        self.checkpoint();
        let labels = self.guides.labels();
        let id = self.guides.add(&key, p.axis, p.pos);
        self.label_at_click(screen, id, local);
        log::info!("新参考线 {} {}={}", key, p.axis.label(), p.pos);
        self.mark_dirty();
        self.selected = Some(id);
        self.drag = Some(id);
        self.input.press = Some((local, false));
        self.input.drag_from = Some((p.pos, None));
        self.input.labels_before = Some(labels);
    }

    /// 选中一条已有的线并准备拖它（真正移动时才记撤销点）。线和框同时只选中一个：方向键、⌫ 作用在哪个才明确。
    fn select_and_grab(&mut self, id: GuideId, local: (f32, f32)) {
        self.selected = Some(id);
        self.box_tool.selected = None;
        self.drag = Some(id);
        self.input.press = Some((local, true));
        self.input.drag_from = self.guides.get(id).map(|g| (g.pos, None));
    }

    pub(super) fn mouse_up(&mut self) {
        self.line_release();
        self.release_gap_label();
        self.end_drag();
        self.end_box_edit();
        self.finish_box();
        self.region_release();
        self.annotate_release();
        self.touch();
    }

    /// 右键删除悬停的线；不在线上时删除光标处的固定标注或测量框。
    /// 固定标注只认尺寸线附近，比框的命中区（含框外 4–6pt）窄，所以先判断它。
    pub(super) fn right_click(&mut self, screen: usize, local: (f32, f32)) {
        // 系统把「⌃+左键」当成右键；Ctrl+点击不能因此变成删除。
        if self.mods.ctrl {
            return;
        }
        // 事件排队期间显示器可能已经重建（拔屏），和左键的 overlay_down 一样丢掉越界的旧事件
        if screen >= self.screens.len() {
            return;
        }
        // 设计稿的按钮条只认左键，挂着的照片右键是复制；都不能删掉它们下面的线、框
        if self.on_design_bar(screen, local) {
            return;
        }
        if let Some(hit) = self.line_hit(screen, local) {
            self.line_right_click(hit);
            return;
        }
        // 数字盖着的线、标注不能被误删
        if self.gap_labels.hover.is_some() {
            return;
        }
        // 截图模式里按着 ⌥ 贴着线时才有 `hover`：和平时一样右键删线
        if self.capturing() && self.hover.is_none() {
            self.region_right_click();
            self.touch();
            return;
        }
        if let Some(id) = self.hover.take() {
            self.checkpoint();
            self.guides.remove(id);
            if self.selected == Some(id) {
                self.selected = None;
            }
            self.mark_dirty();
        } else if !(self.remove_annotation_at(screen, local)
            || self.remove_measurement_at(screen, local)
            || self.remove_box_at(screen, local))
        {
            return;
        }
        self.touch();
    }

    /// 中键：截图模式里钉到屏幕。别的时候不用它。
    pub(super) fn middle_click(&mut self, screen: usize, local: (f32, f32)) {
        if screen >= self.screens.len() || !self.capturing() || self.text_entry_open() {
            return;
        }
        self.pointer = Some(Pointer { screen, local });
        self.region_middle_click();
        self.touch();
    }

    /// 滚轮，向上为 `up`。截图时还没选区域：高亮换大一级 / 小一级；画标注时：粗细（⌥ 透明度、⇧ 圆角）；
    /// 叠加工具下光标在图上：缩放图片（⌥ 透明度）；光标在图的按钮条上：透明度；其余：放大镜倍率。
    pub(super) fn scroll(&mut self, up: bool, mods: mac::Mods) {
        let locked = self.loupe_lock.is_some();
        if self.capturing() && !locked && matches!(self.region_phase(), Some(super::Phase::Hover { .. })) {
            self.step_region_level(up);
        } else if self.annotating() {
            self.scroll_annotation(up, mods);
        } else if let Some((id, on_bar)) = self.design_under_wheel() {
            let changed = if on_bar || mods.alt { self.step_design_opacity(id, up) } else { self.zoom_design(id, up) };
            if changed {
                self.touch();
            }
        } else if (self.editing() || self.capturing()) && self.loupe.is_some() && self.step_zoom(up) {
            self.touch();
        }
    }
}

/// 触控板滚动累计多少逻辑点算一格；鼠标滚轮一行算一格。
const WHEEL_STEP: f32 = 40.0;

/// 把一次滚动累计进 `acc`，够一档时清零并返回方向（向上为 true）。
pub(super) fn wheel_step(acc: &mut f32, delta: crate::ui_event::WheelDelta) -> Option<bool> {
    use crate::ui_event::WheelDelta;
    *acc += match delta {
        WheelDelta::Points(dy) => dy,
        WheelDelta::Lines(dy) => dy * WHEEL_STEP,
    };
    if acc.abs() < WHEEL_STEP {
        return None;
    }
    let up = *acc > 0.0;
    *acc = 0.0;
    Some(up)
}

#[cfg(test)]
mod tests {
    use super::wheel_step;
    use crate::model::store::Saved;
    use crate::platform::mac;
    use crate::ruler::{Ruler, Screen};
    use crate::ui_event::{UiEvent, WheelDelta};

    use crate::model::annotation::{Annotation, Kind};
    use crate::model::grid::Grid;
    use crate::model::guides::Axis;
    use crate::platform::hotkeys::Command;
    use crate::ruler::measuring::MeasureBox;
    use crate::ruler::{Pointer, Tool};

    const KEY: &str = "screen-0";

    fn ruler(tool: Tool) -> Ruler {
        let mut r = Ruler::new(Saved::default(), None);
        r.screens.push(Screen::for_test(KEY, mac::Rect { x: 0.0, y: 0.0, w: 1512.0, h: 982.0 }, 2.0));
        r.tool = tool;
        r
    }

    /// 造一步可重做的操作：加一条线再撤销。之后 `redo()` 为 true 说明重做栈还在。
    fn leave_a_redo(r: &mut Ruler) {
        r.checkpoint();
        r.guides.add(KEY, Axis::Horizontal, 700.0);
        assert!(r.undo());
    }

    fn move_to(r: &mut Ruler, local: (f32, f32)) {
        r.pointer = Some(Pointer { screen: 0, local });
    }

    #[test]
    fn esc_while_dragging_a_guide_puts_it_back_and_keeps_the_tool() {
        let mut r = ruler(Tool::Vertical);
        let id = r.guides.add(KEY, Axis::Vertical, 100.0);
        leave_a_redo(&mut r);
        r.mouse_down(0, (100.0, 500.0), 1, mac::Mods::default());
        move_to(&mut r, (150.0, 500.0));
        r.drag_to(id, None);
        assert_eq!(r.guides.get(id).map(|g| g.pos), Some(150.0));
        r.apply(Command::Escape);
        assert_eq!(r.guides.get(id).map(|g| g.pos), Some(100.0), "回到按下前");
        assert_eq!((r.tool, r.drag), (Tool::Vertical, None), "不切工具，拖动结束");
        assert!(r.redo(), "没留下空撤销步骤，重做还在");
    }

    #[test]
    fn esc_while_dragging_a_box_leaves_no_empty_undo_step() {
        let mut r = ruler(Tool::Box);
        r.boxes.push(MeasureBox { id: 9, display: KEY.into(), x: 100.0, y: 100.0, w: 200.0, h: 100.0 });
        leave_a_redo(&mut r);
        assert!(r.start_box_edit(0, (200.0, 150.0), false));
        move_to(&mut r, (260.0, 190.0));
        r.drag_box_edit(None);
        r.apply(Command::Escape);
        assert_eq!((r.boxes[0].x, r.boxes[0].y), (100.0, 100.0));
        assert!(r.redo(), "重做还在");
    }

    #[test]
    fn esc_while_dragging_an_annotation_leaves_no_empty_undo_step() {
        let mut r = ruler(Tool::Annotate);
        r.annotations.push(Annotation {
            id: 1,
            display: KEY.into(),
            kind: Kind::Rect,
            points: vec![(100.0, 100.0), (300.0, 200.0)],
            color: 0,
            weight: 0,
            opacity: 1.0,
            radius: 0.0,
            text: String::new(),
            text_widths: None,
            number: 0,
            scratch: false,
            mosaic: None,
        });
        leave_a_redo(&mut r);
        move_to(&mut r, (100.0, 150.0));
        r.annotate_press(0, (100.0, 150.0), false);
        move_to(&mut r, (160.0, 190.0));
        r.annotate_drag();
        assert_ne!(r.annotations[0].points[0], (100.0, 100.0), "拖动生效了");
        r.apply(Command::Escape);
        assert_eq!(r.annotations[0].points[0], (100.0, 100.0));
        assert!(r.redo(), "重做还在");
    }

    #[test]
    fn display_rebuild_drops_the_selected_guide() {
        let mut r = ruler(Tool::Vertical);
        r.selected = Some(r.guides.add(KEY, Axis::Vertical, 100.0));
        r.reset_screens();
        assert_eq!(r.selected, None);
    }

    #[test]
    fn arrow_keys_keep_a_box_on_its_screen() {
        let mut r = ruler(Tool::Box);
        r.boxes.push(MeasureBox { id: 9, display: KEY.into(), x: 1400.0, y: 900.0, w: 100.0, h: 50.0 });
        r.box_tool.selected = Some(9);
        for _ in 0..5 {
            r.nudge_box(1, 1, true, false);
        }
        assert_eq!((r.boxes[0].x, r.boxes[0].y), (1412.0, 932.0), "停在屏幕边内");

        leave_a_redo(&mut r);
        r.nudge_box(1, 0, true, true);
        assert!(r.redo(), "贴边再按不记撤销点");

        // 拖出去一截的框：往回挪照常一步，不被一下夹回屏内
        r.boxes[0].x = 1450.0;
        r.nudge_box(-1, 0, true, true);
        assert_eq!(r.boxes[0].x, 1440.0);
    }

    /// 关掉「按住 ⌥ 放参考线」：在别的应用里按 ⌥，不出线，点击也不拦。
    #[test]
    fn option_is_left_to_other_apps_when_turned_off() {
        for tool in [Tool::Pointer, Tool::Overlay] {
            let mut r = ruler(tool);
            r.guides.add(KEY, Axis::Vertical, 100.0);
            for (on, option) in [(true, true), (true, false), (false, true), (false, false)] {
                r.settings.option_guides = on;
                r.mods.alt = option;
                move_to(&mut r, (500.0, 500.0));
                r.refresh_targets(None);
                r.sync_click_through();
                let places = on && option;
                assert_eq!(r.placement.is_some(), places, "{tool:?} 开关 {on} ⌥ {option}：预览线");
                assert_eq!(r.screens[0].click_through, !places, "{tool:?} 开关 {on} ⌥ {option}：点击穿透");
                assert_eq!(r.wants_pixels(), places || r.editing(), "{tool:?} 开关 {on} ⌥ {option}：读像素");
            }
        }
        // 竖线工具本来就在放线，不看这个开关
        let mut r = ruler(Tool::Vertical);
        r.settings.option_guides = false;
        move_to(&mut r, (500.0, 500.0));
        r.refresh_targets(None);
        assert!(r.placement.is_some());
    }

    #[test]
    fn placing_onto_an_existing_guide_selects_it_instead_of_stacking() {
        let mut r = ruler(Tool::Vertical);
        // 网格吸附半径（6pt）比悬停容差（4pt）大：离线 5pt 处按下，预览线吸到这条线上
        r.settings.grid = Grid::Square { spacing: 16.0, major_every: 0 };
        let id = r.guides.add(KEY, Axis::Vertical, 112.0);
        move_to(&mut r, (107.0, 500.0));
        r.mouse_down(0, (107.0, 500.0), 1, mac::Mods::default());
        assert_eq!(r.guides.all().count(), 1, "不叠第二条");
        assert_eq!(r.selected, Some(id));
    }

    #[test]
    fn alt_click_measure_without_pixels_adds_no_guides() {
        // 单测里读不到屏幕像素，和没有屏幕录制授权一样：四边只能落到屏幕边上
        let mut r = ruler(Tool::Measure);
        move_to(&mut r, (500.0, 500.0));
        r.measure_click(false, true);
        assert_eq!(r.guides.all().count(), 0, "不在屏幕边上放线");
    }

    #[test]
    fn right_click_on_a_screen_that_is_gone_is_ignored() {
        // 事件排队期间显示器被拔掉：事件里的屏幕序号已经越界
        let mut r = Ruler::new(Saved::default(), None);
        r.screens.push(Screen::for_test("screen-0", mac::Rect { x: 0.0, y: 0.0, w: 1512.0, h: 982.0 }, 2.0));
        r.handle(UiEvent::Right { screen: 1, at: (10.0, 10.0) });
    }

    #[test]
    fn wheel_steps_every_forty_points_or_one_line() {
        let mut acc = 0.0;
        assert_eq!(wheel_step(&mut acc, WheelDelta::Lines(1.0)), Some(true), "鼠标滚轮一行一档");
        assert_eq!(wheel_step(&mut acc, WheelDelta::Lines(-1.0)), Some(false));
        for _ in 0..3 {
            assert_eq!(wheel_step(&mut acc, WheelDelta::Points(10.0)), None, "触控板不够 40pt 不换档");
        }
        assert_eq!(wheel_step(&mut acc, WheelDelta::Points(10.0)), Some(true));
        assert_eq!(acc, 0.0, "换档后从零累计");
        assert_eq!(wheel_step(&mut acc, WheelDelta::Points(-25.0)), None);
        assert_eq!(wheel_step(&mut acc, WheelDelta::Points(30.0)), None, "反向抵消");
    }
}
