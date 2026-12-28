//! 标注工具（N）：在屏幕上画矩形、椭圆、箭头、直线、画笔、荧光笔、序号、文字。
//! 标注和参考线一样常驻显示，只在本次运行有效；只有标注工具下能画、选中、拖动、删除。几何在 `crate::model::annotation`。
//! 截图模式里选好区域后也能画：那些标注带 `scratch`，只属于这张截图，撤销走截图模式自己的栈。

use std::time::{Duration, Instant};

use super::{DRAG_THRESHOLD, Ruler, Tool};
use crate::model::annotation::{
    self, Annotation, COLORS, Kind, OPACITY_MIN, OPACITY_STEP, RADIUS_MAX, RADIUS_STEP, WIDTHS,
};
use crate::model::guides::quantize;
use crate::platform::mac::Mods;
use crate::platform::text_input::{Outcome, Style, TextInput};

/// 滚轮改选中标注的样式：停下这么久再滚算另一次，另记一个撤销点。
const WHEEL_GESTURE: Duration = Duration::from_millis(500);

/// 标注面板上的按钮。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelItem {
    Kind(Kind),
    Color(usize),
    Weight(usize),
    Clear,
    /// 面板的空处：点了什么都不做。
    Background,
}

/// 拖动已有标注：按下时的位置和标注原来的点。
struct Grab {
    id: u64,
    /// 按下时所在的屏：光标拖到别的屏上时不跟（两块屏的局部坐标不能相减）。
    screen: usize,
    press: (f32, f32),
    from: Vec<(f32, f32)>,
    moved: bool,
    /// 开始移动时记的撤销点：Esc 撤回拖动时去掉它。
    checkpoint: Option<Checkpoint>,
}

/// 标注的撤销点记在哪个栈上：截图模式里是截图自己的，否则是主历史。退出截图后不能再去动主历史。
#[derive(Clone, Copy)]
enum Checkpoint {
    Main(u64),
    Scratch(u64),
}

pub struct AnnotateState {
    pub kind: Kind,
    pub opacity: f32,
    /// 矩形圆角（逻辑点）。
    pub radius: f32,
    pub selected: Option<u64>,
    /// 正在画的标注（按下还没松开）：和已有的一起画出来。
    pub drawing: Option<Annotation>,
    grab: Option<Grab>,
    /// 上一次用滚轮改样式的时间：连着滚只记一个撤销点。
    wheel_at: Option<Instant>,
    /// 下一个序号。清空后从 1 重新数；删掉中间的不重排。
    next_number: u32,
}

/// 正在单击处输入的文字。
pub struct TextEntry {
    input: TextInput,
    /// 记显示器而不是屏幕序号：输入条开着时显示器可能重新排列。
    display: String,
    /// 文字框左上角（屏内坐标）。
    at: (f32, f32),
    /// 在改的那条文字；None 是新加。
    target: Option<u64>,
}

impl Default for AnnotateState {
    fn default() -> Self {
        Self {
            kind: Kind::Arrow,
            opacity: 1.0,
            radius: 0.0,
            selected: None,
            drawing: None,
            grab: None,
            wheel_at: None,
            next_number: 1,
        }
    }
}

impl Ruler {
    /// 正在画或拖标注：要高频轮询。
    pub(super) fn annotate_busy(&self) -> bool {
        self.annotate.drawing.is_some() || self.annotate.grab.is_some()
    }

    /// 标注工具下的光标：悬停在标注上是手，拖动中是握拳，其余十字。
    pub fn annotate_cursor(&self, screen: usize) -> Option<crate::model::geom::Cursor> {
        if !self.annotating() {
            return None;
        }
        if self.annotate.grab.as_ref().is_some_and(|g| g.moved) {
            return Some(crate::model::geom::Cursor::ClosedHand);
        }
        let p = self.pointer.filter(|p| p.screen == screen)?;
        let over = self.annotate.drawing.is_none() && self.annotation_at(screen, p.local).is_some();
        Some(if over { crate::model::geom::Cursor::OpenHand } else { crate::model::geom::Cursor::Crosshair })
    }

    /// 现在鼠标是在画标注：标注工具下，或截图模式里选了标注种类。
    pub fn annotating(&self) -> bool {
        (self.editing() && self.tool == Tool::Annotate && !self.capturing()) || self.capture_annotating()
    }

    /// 选中、删除、微调标注的键归标注：标注工具下（截图模式外），或截图模式里在画标注。
    fn annotation_keys(&self) -> bool {
        (self.tool == Tool::Annotate && !self.capturing()) || self.capture_annotating()
    }

    /// 这块屏上 `p` 处最上面（后画的）标注。截图模式里只认这张截图上画的，屏幕标注碰不到。
    fn annotation_at(&self, screen: usize, p: (f32, f32)) -> Option<u64> {
        let key = &self.screens[screen].key;
        let scratch = self.capturing();
        self.annotations.iter().rev().find(|a| a.scratch == scratch && &a.display == key && a.hit(p)).map(|a| a.id)
    }

    fn new_annotation(&mut self, screen: usize, kind: Kind, points: Vec<(f32, f32)>) -> Annotation {
        let (a, s) = (&self.annotate, &self.settings);
        let (color, weight, opacity, radius) = (COLORS[s.annotate_color], s.annotate_weight, a.opacity, a.radius);
        Annotation {
            id: self.next_id(),
            display: self.screens[screen].key.clone(),
            kind,
            points,
            color,
            weight,
            opacity,
            radius,
            text: String::new(),
            text_widths: None,
            number: 0,
            scratch: self.capturing(),
            mosaic: None,
        }
    }

    /// 标注工具下按下：点中已有标注就选中（双击文字改字），否则按当前种类开始画。
    pub(super) fn annotate_press(&mut self, screen: usize, local: (f32, f32), double: bool) {
        if let Some(id) = self.annotation_at(screen, local) {
            let Some(a) = self.annotations.iter().find(|a| a.id == id) else { return };
            if double && a.kind == Kind::Text {
                let at = a.points.first().copied().unwrap_or(local);
                self.begin_text_entry(screen, at, Some(id));
                return;
            }
            let from = a.points.clone();
            self.annotate.selected = Some(id);
            self.annotate.grab = Some(Grab { id, screen, press: local, from, moved: false, checkpoint: None });
            self.touch();
            return;
        }
        self.annotate.selected = None;
        let kind = self.annotate.kind;
        match kind {
            Kind::Number => {
                self.annotation_checkpoint();
                let mut a = self.new_annotation(screen, kind, vec![local]);
                // 每张截图的序号从 ① 数起，和屏幕上的序号互不相干
                a.number = if a.scratch {
                    self.annotations.iter().filter(|a| a.scratch).map(|a| a.number).max().unwrap_or(0) + 1
                } else {
                    let n = self.annotate.next_number;
                    self.annotate.next_number += 1;
                    n
                };
                log::info!("新标注 序号 {}", a.number);
                self.annotate.selected = Some(a.id);
                self.annotations.push(a);
            }
            Kind::Text => self.begin_text_entry(screen, local, None),
            _ => {
                let start = self.pixel_point(screen, local);
                self.annotate.drawing = Some(self.new_annotation(screen, kind, vec![start]));
            }
        }
        self.touch();
    }

    /// 起点 / 终点对齐到物理像素，线条落在整像素上更清楚。
    fn pixel_point(&self, screen: usize, p: (f32, f32)) -> (f32, f32) {
        let scale = self.screens[screen].scale;
        (quantize(p.0, scale), quantize(p.1, scale))
    }

    /// 每个 tick：画的时候跟着光标长，拖已有标注时平移。
    pub(super) fn annotate_drag(&mut self) {
        // 切走了工具、进了截图模式：`set_tool` / 截图模式已经收尾，这里只是不再跟着光标动
        if !self.annotating() {
            return;
        }
        let Some(p) = self.pointer else { return };
        let shift = self.mods.shift;
        if let Some(mut a) = self.annotate.drawing.take() {
            let here = self.screens[p.screen].key == a.display;
            if here {
                let to = self.pixel_point(p.screen, p.local);
                let start = a.points[0];
                match a.kind {
                    Kind::Pen | Kind::Highlighter => {
                        // ⇧ 荧光笔锁水平（划一行字）
                        let to = if shift && a.kind == Kind::Highlighter { (to.0, start.1) } else { to };
                        let last = *a.points.last().unwrap_or(&start);
                        if (to.0 - last.0).hypot(to.1 - last.1) >= 1.0 {
                            a.points.push(to);
                            self.touch();
                        }
                    }
                    kind => {
                        let end = annotation::constrain(kind, start, to, shift);
                        if a.points.get(1) != Some(&end) {
                            a.points.truncate(1);
                            a.points.push(end);
                            self.touch();
                        }
                    }
                }
            }
            self.annotate.drawing = Some(a);
            return;
        }
        let Some(grab) = self.annotate.grab.as_ref().filter(|g| g.screen == p.screen) else { return };
        let (dx, dy) = (p.local.0 - grab.press.0, p.local.1 - grab.press.1);
        if !grab.moved && dx.hypot(dy) < DRAG_THRESHOLD {
            return;
        }
        let (id, first) = (grab.id, !grab.moved);
        let from = grab.from.clone();
        let checkpoint = first.then(|| self.annotation_checkpoint());
        let scale = self.screens[p.screen].scale;
        let d = (quantize(dx, scale), quantize(dy, scale));
        if let Some(a) = self.annotations.iter_mut().find(|a| a.id == id) {
            a.points = from.iter().map(|q| (q.0 + d.0, q.1 + d.1)).collect();
        }
        if let Some(grab) = self.annotate.grab.as_mut() {
            grab.moved = true;
            grab.checkpoint = grab.checkpoint.or(checkpoint);
        }
        self.touch();
    }

    /// 松开：画完的标注留下（太小的当误触扔掉）；拖动结束。
    pub(super) fn annotate_release(&mut self) {
        if let Some(mut a) = self.annotate.drawing.take() {
            // 截图上画到一半就确认了，松开时截图模式已经结束：这一笔跟着截图走，不留下、不记撤销点
            if a.scratch && !self.capturing() {
                self.touch();
                return;
            }
            if a.worth_keeping() {
                if a.kind == Kind::Mosaic {
                    a.mosaic = Some(self.sample_mosaic(&a));
                }
                self.annotation_checkpoint();
                log::info!(
                    "新标注 {}（{} 个点）",
                    crate::i18n::with_lang(crate::i18n::Lang::Zh, || a.kind.label()),
                    a.points.len()
                );
                self.annotate.selected = Some(a.id);
                self.annotations.push(a);
            }
            self.touch();
        }
        if self.annotate.grab.take().is_some() {
            self.touch();
        }
    }

    /// 在单击处打开输入条：新加文字，或者在原处改 `target` 那条。字号、颜色跟当前面板（改字时跟那条文字）。
    fn begin_text_entry(&mut self, screen: usize, at: (f32, f32), target: Option<u64>) {
        self.finish_text_entry(true);
        let (text, color, weight) = match target.and_then(|id| self.annotations.iter().find(|a| a.id == id)) {
            Some(a) => (a.text.clone(), a.color, a.weight),
            None => (String::new(), COLORS[self.settings.annotate_color], self.settings.annotate_weight),
        };
        let s = &self.screens[screen];
        let global = (s.frame.x + f64::from(at.0), s.frame.y + f64::from(at.1));
        let style = Style {
            size: annotation::text_size_at(weight),
            color,
            backdrop: crate::scene::annotate::text_backdrop(color),
        };
        let placeholder = crate::tr!("输入文字", "Type here");
        let Some(input) = TextInput::open(global, &text, placeholder, style) else { return };
        log::info!("文字输入条打开（{}）", if target.is_some() { "修改" } else { "新加" });
        self.text_entry = Some(TextEntry { input, display: s.key.clone(), at, target });
        self.annotate.selected = target;
        self.sync_keys();
        self.touch();
    }

    /// 每个 tick：输入条按了 Return / Esc、丢了焦点，或者已经不在能写字的状态（切了工具、隐藏了标注）时收尾。
    pub(super) fn poll_text_entry(&mut self) {
        let Some(entry) = self.text_entry.as_mut() else { return };
        if let Some(outcome) = entry.input.poll() {
            self.end_text_entry(outcome);
        } else if !self.annotating() {
            self.finish_text_entry(true);
        }
    }

    /// 结束输入：`commit` 为 true 时按输入条里现在的字放下（空的不放），否则丢掉。没在输入时什么都不做。
    pub fn finish_text_entry(&mut self, commit: bool) {
        let Some(entry) = self.text_entry.as_ref() else { return };
        let outcome = if commit { Outcome::Commit(entry.input.text()) } else { Outcome::Cancel };
        self.end_text_entry(outcome);
    }

    fn end_text_entry(&mut self, outcome: Outcome) {
        let Some(TextEntry { input, display, at, target }) = self.text_entry.take() else { return };
        input.close();
        // 前台已经交还原应用：交还不算用户离开（同输入框）
        self.dialog_handed_back();
        self.sync_keys();
        self.touch();
        let Outcome::Commit(text) = outcome else {
            log::info!("文字输入取消");
            return;
        };
        let text = text.trim().to_owned();
        match target {
            Some(id) => {
                // 改到一半那条被清空 / 删掉了，或者字没变：什么都不做，也不记撤销点
                let Some(old) = self.annotations.iter().find(|a| a.id == id) else { return };
                if old.text == text {
                    return;
                }
                self.annotation_checkpoint();
                if text.is_empty() {
                    log::info!("文字清空，删掉这条标注");
                    self.annotations.retain(|a| a.id != id);
                    self.annotate.selected = None;
                } else if let Some(a) = self.annotations.iter_mut().find(|a| a.id == id) {
                    a.set_text(text, crate::platform::mac::text_width);
                }
            }
            None => {
                let Some(screen) = self.screens.iter().position(|s| s.key == display) else { return };
                if text.is_empty() {
                    return;
                }
                self.annotation_checkpoint();
                log::info!("新标注 文字（{} 个字）", text.chars().count());
                let mut a = self.new_annotation(screen, Kind::Text, vec![at]);
                a.set_text(text, crate::platform::mac::text_width);
                self.annotate.selected = Some(a.id);
                self.annotations.push(a);
            }
        }
    }

    /// 光标在标注工具的面板上（见 `scene::annotate::panel`）。
    pub(super) fn pointer_on_annotate_panel(&self) -> bool {
        if !(self.editing() && self.tool == Tool::Annotate && !self.capturing()) {
            return false;
        }
        let Some(p) = self.pointer.filter(|p| p.screen == self.chrome_screen()) else { return false };
        crate::scene::annotate::panel_rect(self, &self.screens[p.screen]).contains(p.local)
    }

    /// 输入条开着。
    pub fn text_entry_open(&self) -> bool {
        self.text_entry.is_some()
    }

    /// 正在改的那条文字：输入条盖在它上面，原来的先不画。
    pub fn text_entry_target(&self) -> Option<u64> {
        self.text_entry.as_ref().and_then(|e| e.target)
    }

    /// 标注工具下右键：删掉光标处的标注。返回是否删了。
    pub(super) fn remove_annotation_at(&mut self, screen: usize, p: (f32, f32)) -> bool {
        if !self.annotating() {
            return false;
        }
        let Some(id) = self.annotation_at(screen, p) else { return false };
        self.annotation_checkpoint();
        self.annotations.retain(|a| a.id != id);
        if self.annotate.selected == Some(id) {
            self.annotate.selected = None;
        }
        self.touch();
        true
    }

    /// ⌫：标注工具下删除选中的标注。
    pub(super) fn delete_selected_annotation(&mut self) -> bool {
        if !self.annotation_keys() {
            return false;
        }
        let Some(id) = self.annotate.selected.take() else { return false };
        self.annotation_checkpoint();
        self.annotations.retain(|a| a.id != id);
        self.touch();
        true
    }

    /// 方向键挪选中的标注：1 个物理像素，⇧ 10pt。
    pub(super) fn nudge_annotation(&mut self, dx: i8, dy: i8, big: bool, first: bool) -> bool {
        if !self.annotation_keys() {
            return false;
        }
        let Some(id) = self.annotate.selected else { return false };
        let Some(scale) = self
            .annotations
            .iter()
            .find(|a| a.id == id)
            .and_then(|a| self.screens.iter().find(|s| s.key == a.display).map(|s| s.scale))
        else {
            return false;
        };
        if first {
            self.annotation_checkpoint();
        }
        let step = if big { 10.0 } else { 1.0 / scale };
        if let Some(a) = self.annotations.iter_mut().find(|a| a.id == id) {
            a.translate((dx as f32 * step, dy as f32 * step));
        }
        self.touch();
        true
    }

    /// Esc：画到一半先放弃，选中了先取消选中。返回是否处理了。
    pub(super) fn annotate_escape(&mut self) -> bool {
        if !self.annotation_keys() {
            return false;
        }
        // 拖到一半：回到按下时的位置（和拖测量框时 Esc 一样）
        if let Some(grab) = self.annotate.grab.take() {
            if grab.moved
                && let Some(a) = self.annotations.iter_mut().find(|a| a.id == grab.id)
            {
                a.points = grab.from;
            }
            if let Some(checkpoint) = grab.checkpoint {
                self.discard_annotation_checkpoint(checkpoint);
            }
            self.touch();
            return true;
        }
        if self.annotate.drawing.take().is_some() || self.annotate.selected.take().is_some() {
            self.touch();
            return true;
        }
        false
    }

    /// 1–9：切换种类。截图模式里（选好区域后）同时开始画标注。
    pub(super) fn select_annotation_kind(&mut self, n: u8) {
        let Some(kind) = Kind::ALL.get(usize::from(n).wrapping_sub(1)).copied() else { return };
        self.annotate.kind = kind;
        if self.capturing() {
            self.start_capture_annotating();
        }
        if kind == Kind::Mosaic && self.annotating() {
            self.resume_capture_from_user();
        }
        if self.capturing() {
            self.touch();
            return;
        }
        self.toast(crate::trf!("标注：{}", "Annotation: {}", kind.label()));
    }

    /// 马赛克色块：截图时读冻结帧，屏幕标注时读采集流。读不到时照样盖住。
    fn sample_mosaic(&self, a: &Annotation) -> annotation::Mosaic {
        let rect = a.rect();
        let screen = self.screens.iter().enumerate().find(|(_, s)| s.key == a.display);
        let region = screen.and_then(|(index, s)| {
            let (x0, y0) = ((rect.0 * s.scale).floor() as i64, (rect.1 * s.scale).floor() as i64);
            let (w, h) = ((rect.2 * s.scale).ceil() as usize + 1, (rect.3 * s.scale).ceil() as usize + 1);
            self.pixel_region(index, x0, y0, w, h)
        });
        if region.is_none() {
            log::warn!("马赛克读不到下面的像素，整块用灰色盖住");
        }
        let scale = screen.map_or(1.0, |(_, s)| s.scale);
        annotation::mosaic(rect, scale, |x, y| region.as_ref().and_then(|r| r.get(x, y)))
    }

    /// 改动标注之前记撤销点：截图模式里记进截图自己的栈（只存这张截图上的标注），否则进主撤销历史。
    fn annotation_checkpoint(&mut self) -> Checkpoint {
        let drawn = self.drawn();
        match self.region.as_mut() {
            Some(region) => Checkpoint::Scratch(region.remember_scratch(drawn)),
            None => Checkpoint::Main(self.checkpoint()),
        }
    }

    /// 拖标注被 Esc 撤回：拖动开始时记的撤销点作废。截图已经退出时它所在的栈也没了，不用管。
    fn discard_annotation_checkpoint(&mut self, checkpoint: Checkpoint) {
        match (checkpoint, self.region.as_mut()) {
            (Checkpoint::Scratch(serial), Some(region)) => region.discard_scratch(serial),
            (Checkpoint::Main(serial), _) => self.discard_checkpoint(serial),
            (Checkpoint::Scratch(_), None) => {}
        }
    }

    /// 截图模式里的 ⌘Z / ⇧⌘Z：只动这张截图上的标注，和在截图里放、拖、删的参考线。返回是否有可撤销 / 重做的。
    pub(super) fn undo_scratch(&mut self, redo: bool) -> bool {
        let now = self.drawn();
        let Some(region) = self.region.as_mut() else { return false };
        let Some(restored) = region.step_scratch(now, redo) else { return false };
        if region.guides_touched() {
            self.guides = restored.guides;
            self.selected = None;
            self.hover = None;
            self.mark_dirty();
        }
        self.annotations.retain(|a| !a.scratch);
        self.annotations.extend(restored.marks);
        self.annotate.selected = None;
        self.annotate.drawing = None;
        self.annotate.grab = None;
        self.touch();
        true
    }

    /// 截图模式里离开选区去重选：清掉这张截图上画的标注（记进截图的撤销栈，⌘Z 找回）。
    pub(super) fn clear_scratch_for_reselect(&mut self) {
        let count = self.annotations.iter().filter(|a| a.scratch).count();
        if count == 0 {
            return;
        }
        self.annotation_checkpoint();
        self.annotations.retain(|a| !a.scratch);
        self.annotate.selected = None;
        self.annotate.drawing = None;
        self.annotate.grab = None;
        self.toast(crate::trf!("已清掉 {count} 个标注（⌘Z 恢复）", "Cleared {count} annotations (⌘Z to restore)"));
    }

    /// 截图模式结束（放弃，或截完了）之后清掉截图上画的标注。每个 tick 调；导出还在截屏时要留着它们。
    pub(super) fn drop_finished_scratch(&mut self) {
        // 拖到一半就确认了（还按着鼠标）：画到一半的那个也属于这张截图，不能留在屏幕上等松开
        let drawing = self.annotate.drawing.as_ref().is_some_and(|a| a.scratch);
        if self.capturing() || self.exporting() || !(drawing || self.annotations.iter().any(|a| a.scratch)) {
            return;
        }
        self.annotations.retain(|a| !a.scratch);
        if self.annotate.selected.is_some_and(|id| !self.annotations.iter().any(|a| a.id == id)) {
            self.annotate.selected = None;
        }
        self.annotate.drawing = self.annotate.drawing.take().filter(|a| !a.scratch);
        self.annotate.grab = None;
        self.touch();
    }

    /// 清掉所有标注（⌃⌥⌫ 也会调）。不记撤销点，调用方负责。
    pub(super) fn clear_annotations(&mut self) {
        self.annotations.clear();
        self.annotate.selected = None;
        self.annotate.drawing = None;
        self.annotate.grab = None;
        self.annotate.next_number = 1;
    }

    /// 切工具、进截图模式、撤销重做、换屏：画到一半的、拖动、选中都作废。
    /// 下一个序号按现有的最大序号接着数：撤销「清空」后不会再从 ① 开始，撤销刚放的序号后也不会跳号。
    pub(super) fn forget_annotation_edit(&mut self) {
        self.annotate.selected = None;
        self.annotate.drawing = None;
        self.annotate.grab = None;
        // 截图上的序号各自从 ① 数，不算进屏幕序号（截图模式刚结束时它们还没清掉）
        self.annotate.next_number =
            self.annotations.iter().filter(|a| !a.scratch).map(|a| a.number).max().unwrap_or(0) + 1;
    }

    /// 标注面板上的按钮。改颜色 / 粗细时选中的标注跟着变。
    pub fn panel_button(&mut self, item: PanelItem) {
        if !self.annotating() && !self.capturing() {
            return;
        }
        match item {
            PanelItem::Kind(kind) => {
                self.annotate.kind = kind;
                if self.capturing() {
                    self.start_capture_annotating();
                }
                if kind == Kind::Mosaic && self.annotating() {
                    self.resume_capture_from_user();
                }
            }
            PanelItem::Color(i) if i < COLORS.len() => {
                self.settings.annotate_color = i;
                self.mark_dirty();
                self.restyle_selected(|a| a.color != COLORS[i], |a| a.color = COLORS[i]);
            }
            PanelItem::Weight(i) if i < WIDTHS.len() => {
                self.settings.annotate_weight = i;
                self.mark_dirty();
                self.restyle_selected(|a| a.weight != i, |a| a.weight = i);
            }
            PanelItem::Clear if self.capturing() => self.clear_scratch(),
            PanelItem::Clear => self.clear_screen_annotations(),
            _ => {}
        }
        self.touch();
    }

    /// 只清空屏幕标注，参考线和测量框不动。⌘Z 撤销。
    pub(super) fn clear_screen_annotations(&mut self) {
        // 画到一半、正写着字时按的：那一笔也一起丢掉
        self.finish_text_entry(false);
        if self.annotations.is_empty() && self.annotate.drawing.is_none() {
            self.toast(crate::tr!("没有标注", "No annotations"));
            return;
        }
        self.annotation_checkpoint();
        self.clear_annotations();
        self.toast(crate::tr!("已清空标注（⌘Z 撤销）", "Annotations cleared (⌘Z to undo)"));
    }

    /// 清空这张截图上画的标注，留在截图模式里。⌘Z 撤销。
    pub(super) fn clear_scratch(&mut self) {
        self.annotate.drawing = None;
        if !self.annotations.iter().any(|a| a.scratch) {
            self.toast(crate::tr!("截图上还没有标注", "Nothing drawn on this capture yet"));
            return;
        }
        self.annotation_checkpoint();
        self.annotations.retain(|a| !a.scratch);
        self.annotate.selected = None;
        self.annotate.grab = None;
        self.toast(crate::tr!("已清空截图上的标注（⌘Z 撤销）", "Drawings on this capture cleared (⌘Z to undo)"));
    }

    /// 滚轮改样式：粗细，按住 ⌥ 改透明度，按住 ⇧ 改矩形圆角。选中了标注就改它，没选中改接下来画的。
    pub(super) fn scroll_annotation(&mut self, up: bool, mods: Mods) {
        let picked = self.annotate.selected.and_then(|id| self.annotations.iter().find(|a| a.id == id));
        let (kind, weight, opacity, radius) = match picked {
            Some(a) => (a.kind, a.weight, a.opacity, a.radius),
            None => (self.annotate.kind, self.settings.annotate_weight, self.annotate.opacity, self.annotate.radius),
        };
        // 马赛克没有粗细、透明度可调
        if kind == Kind::Mosaic {
            return;
        }
        let sign = if up { 1.0 } else { -1.0 };
        let text = if mods.alt {
            let next = (((opacity + sign * OPACITY_STEP) * 20.0).round() / 20.0).clamp(OPACITY_MIN, 1.0);
            self.annotate.opacity = next;
            self.wheel_restyle(|a| a.opacity != next, |a| a.opacity = next);
            crate::trf!("标注透明度 {}%", "Annotation opacity {}%", (next * 100.0).round())
        } else if mods.shift && kind == Kind::Rect {
            let next = (radius + sign * RADIUS_STEP).clamp(0.0, RADIUS_MAX);
            self.annotate.radius = next;
            self.wheel_restyle(|a| a.radius != next, |a| a.radius = next);
            crate::trf!("矩形圆角 {next}", "Corner radius {next}")
        } else {
            let next = if up { (weight + 1).min(WIDTHS.len() - 1) } else { weight.saturating_sub(1) };
            self.settings.annotate_weight = next;
            self.mark_dirty();
            self.wheel_restyle(|a| a.weight != next, |a| a.weight = next);
            crate::trf!("标注粗细：{}", "Annotation weight: {}", crate::scene::annotate::weight_name(next))
        };
        self.toast(text);
        self.touch();
    }

    /// 同 `restyle_selected`，但连着滚的几格合成一个撤销点。
    fn wheel_restyle(&mut self, differs: impl Fn(&Annotation) -> bool, change: impl FnOnce(&mut Annotation)) {
        let Some(id) = self.annotate.selected else { return };
        let Some(index) = self.annotations.iter().position(|a| a.id == id && differs(a)) else { return };
        if self.annotate.wheel_at.is_none_or(|at| at.elapsed() >= WHEEL_GESTURE) {
            self.annotation_checkpoint();
        }
        self.annotate.wheel_at = Some(Instant::now());
        change(&mut self.annotations[index]);
    }

    /// 改选中标注的样式；`differs` 为 false（点的是它现在的颜色 / 粗细）时不改、不记撤销点。
    fn restyle_selected(&mut self, differs: impl Fn(&Annotation) -> bool, change: impl FnOnce(&mut Annotation)) {
        let Some(id) = self.annotate.selected else { return };
        let Some(index) = self.annotations.iter().position(|a| a.id == id && differs(a)) else { return };
        self.annotation_checkpoint();
        change(&mut self.annotations[index]);
    }
}
