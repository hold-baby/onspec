//! 测量框编辑（框选工具下）：拖框内部移动、拖边 / 角改大小、单击选中、⌘ 单击截图、方向键微调、⌫ 删除。
//! 按下时先记下命中的部位，移动超过拖动阈值才算拖动；没拖动就松开是「单击」。几何是纯函数（单测）。

use crate::model::geom::Cursor;

use super::RectPt;
use super::{DRAG_THRESHOLD, MeasureBox, Ruler, Tool};
use crate::model::guides::{Axis, quantize};
use crate::model::snap::Region;

/// 框选工具的交互状态。
#[derive(Default)]
pub struct BoxTool {
    /// 正在框的测量框（还没松开）。
    pub preview: Option<MeasureBox>,
    /// 框选起点（屏幕序号、吸附后的起点）。
    pub(super) start: Option<(usize, (f32, f32))>,
    /// 这个框是用 Return 开始的：没有按住鼠标，不能按「鼠标已松开」自动结束。
    pub(super) by_keyboard: bool,
    /// 框选工具下单击边框选中的测量框：网格画在框内。
    pub selected: Option<u64>,
    /// 正在拖动 / 按住的测量框（框选工具下编辑已有的框）。
    pub(super) edit: Option<BoxEdit>,
}

/// 离边多近（逻辑点，边内外都算）算抓住这条边。
const EDGE_HIT: f32 = 4.0;
/// 角的抓取范围大一点，斜着拖更好抓。
const CORNER_HIT: f32 = 6.0;
/// 改大小时框至少留这么宽高，拖过头也不会翻转成负宽。
const MIN_SIZE: f32 = 1.0;

/// 按下的位置落在框的哪个部位。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BoxHit {
    Move,
    /// 要动的边。
    Resize {
        left: bool,
        top: bool,
        right: bool,
        bottom: bool,
    },
}

impl BoxHit {
    pub fn cursor(self, dragging: bool) -> Cursor {
        match self {
            BoxHit::Move if dragging => Cursor::ClosedHand,
            BoxHit::Move => Cursor::OpenHand,
            BoxHit::Resize { left, top, right, bottom } => match (left || right, top || bottom) {
                (true, true) if (left && top) || (right && bottom) => Cursor::ResizeNwse,
                (true, true) => Cursor::ResizeNesw,
                (true, false) => Cursor::ResizeLeftRight,
                _ => Cursor::ResizeUpDown,
            },
        }
    }
}

/// `p` 落在框 `r` 的哪里：角 > 边 > 框内；都不是返回 None。框很小时边和角优先，内部可能抓不到（用方向键挪）。
pub fn hit(r: RectPt, p: (f32, f32)) -> Option<BoxHit> {
    let (x, y, w, h) = r;
    let within = |v: f32, a: f32, b: f32, tol: f32| v >= a - tol && v <= b + tol;
    // 离两条平行边中较近的那条多远；够近时返回「是不是第一条（左 / 上）」
    let side = |v: f32, a: f32, b: f32, tol: f32| {
        let (da, db) = ((v - a).abs(), (v - b).abs());
        (da.min(db) <= tol).then_some(da <= db)
    };
    if !(within(p.0, x, x + w, CORNER_HIT) && within(p.1, y, y + h, CORNER_HIT)) {
        return None;
    }
    if let (Some(l), Some(t)) = (side(p.0, x, x + w, CORNER_HIT), side(p.1, y, y + h, CORNER_HIT)) {
        return Some(BoxHit::Resize { left: l, top: t, right: !l, bottom: !t });
    }
    if let Some(l) = side(p.0, x, x + w, EDGE_HIT).filter(|_| within(p.1, y, y + h, 0.0)) {
        return Some(BoxHit::Resize { left: l, top: false, right: !l, bottom: false });
    }
    if let Some(t) = side(p.1, y, y + h, EDGE_HIT).filter(|_| within(p.0, x, x + w, 0.0)) {
        return Some(BoxHit::Resize { left: false, top: t, right: false, bottom: !t });
    }
    (within(p.0, x, x + w, 0.0) && within(p.1, y, y + h, 0.0)).then_some(BoxHit::Move)
}

/// 一个点同时落在几个框上时挑哪个：`hits` 按后画的在前，(id, 部位, 面积)。
/// 边和角优先于框内；都只是框内时取面积最小的。
fn pick(hits: &[(u64, BoxHit, f32)]) -> Option<(u64, BoxHit)> {
    hits.iter()
        .find(|(_, h, _)| *h != BoxHit::Move)
        .or_else(|| hits.iter().min_by(|a, b| a.2.total_cmp(&b.2)))
        .map(|&(id, h, _)| (id, h))
}

/// 框选工具下按下鼠标做什么。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum BoxPress {
    /// 双击框：删掉它。
    Delete,
    /// 按在框上：拖动是移动 / 改大小，不拖是单击（选中，⌘ 时截图）。
    Edit,
    Draw,
}

/// `on_box`：按在某个框的命中区上（`box_hit_at`，含框外 4pt 的边）。双击删除和拖动编辑认同一块区域。
/// 按住 ⌥ 总是画新框（框套框），双击也不删。
pub(super) fn box_press(double: bool, alt: bool, on_box: bool) -> BoxPress {
    match (alt, on_box, double) {
        (false, true, true) => BoxPress::Delete,
        (false, true, false) => BoxPress::Edit,
        _ => BoxPress::Draw,
    }
}

/// 把要动的边放到 `to`（左右边取 x，上下边取 y），至少留 `MIN_SIZE`，不翻转。
pub fn resize(r: RectPt, hit: BoxHit, to: (f32, f32)) -> RectPt {
    let BoxHit::Resize { left, top, right, bottom } = hit else { return r };
    let (mut l, mut t, mut rt, mut b) = (r.0, r.1, r.0 + r.2, r.1 + r.3);
    if left {
        l = to.0.min(rt - MIN_SIZE);
    }
    if right {
        rt = to.0.max(l + MIN_SIZE);
    }
    if top {
        t = to.1.min(b - MIN_SIZE);
    }
    if bottom {
        b = to.1.max(t + MIN_SIZE);
    }
    (l, t, rt - l, b - t)
}

/// 正在编辑的框：按下时的状态。
pub(super) struct BoxEdit {
    id: u64,
    screen: usize,
    hit: BoxHit,
    from: RectPt,
    press: (f32, f32),
    /// 移动超过拖动阈值了（已记撤销点）；否则松开时算单击。
    moved: bool,
    /// 按下时按着 ⌘：单击就是截这个框。
    cmd: bool,
    /// 开始移动时记的撤销点：Esc 撤回拖动时去掉它。
    checkpoint: Option<u64>,
}

impl Ruler {
    /// 这块屏上 `p` 处最上面（后画的）那个框，以及命中的部位。
    /// 框套框时：任何框的边和角都优先于框内（否则后画的大框会把里面的框整个盖住）；
    /// 都只是框内时取面积最小的那个。同类里后画的优先。
    pub(super) fn box_hit_at(&self, screen: usize, p: (f32, f32)) -> Option<(u64, BoxHit)> {
        let key = &self.screens[screen].key;
        let hits: Vec<_> = self
            .boxes
            .iter()
            .rev()
            .filter(|b| &b.display == key)
            .filter_map(|b| hit((b.x, b.y, b.w, b.h), p).map(|h| (b.id, h, b.w * b.h)))
            .collect();
        pick(&hits)
    }

    /// 正在拖动这个框时，它按下时的位置（网格区域用它，否则拖边会被网格吸回自己原来的边）。
    pub(super) fn box_edit_origin(&self, id: u64) -> Option<RectPt> {
        self.box_tool.edit.as_ref().filter(|e| e.id == id && e.moved).map(|e| e.from)
    }

    /// Esc：拖动中的框回到按下时的位置。
    pub(super) fn revert_box_edit(&mut self) {
        let Some(edit) = self.box_tool.edit.take() else { return };
        if let Some(b) = self.boxes.iter_mut().find(|b| b.id == edit.id) {
            (b.x, b.y, b.w, b.h) = edit.from;
        }
        if let Some(serial) = edit.checkpoint {
            self.discard_checkpoint(serial);
        }
        self.touch();
    }

    /// 框选工具下按下：点在框上就开始编辑它，返回 true；否则由调用方开始画新框。
    pub(super) fn start_box_edit(&mut self, screen: usize, p: (f32, f32), cmd: bool) -> bool {
        let Some((id, hit)) = self.box_hit_at(screen, p) else { return false };
        let Some(b) = self.boxes.iter().find(|b| b.id == id) else { return false };
        log::debug!("框 {id} 按下 {p:?}：{hit:?}，原位置 {:?}", (b.x, b.y, b.w, b.h));
        self.box_tool.edit = Some(BoxEdit {
            id,
            screen,
            hit,
            from: (b.x, b.y, b.w, b.h),
            press: p,
            moved: false,
            cmd,
            checkpoint: None,
        });
        true
    }

    pub(super) fn drag_box_edit(&mut self, region: Option<&Region>) {
        let Some(edit) = &self.box_tool.edit else { return };
        let Some(p) = self.pointer.filter(|p| p.screen == edit.screen) else { return };
        let (dx, dy) = (p.local.0 - edit.press.0, p.local.1 - edit.press.1);
        if !edit.moved && dx.hypot(dy) < DRAG_THRESHOLD {
            return;
        }
        let (id, hit, from, first) = (edit.id, edit.hit, edit.from, !edit.moved);
        let checkpoint = first.then(|| self.checkpoint());
        let scale = self.screens[p.screen].scale;
        let rect = match hit {
            BoxHit::Move => (quantize(from.0 + dx, scale), quantize(from.1 + dy, scale), from.2, from.3),
            // 拖动的边吸附像素边缘（和画框一样，按住 ⌘ 取反）
            BoxHit::Resize { .. } => {
                let to = (self.snap(p, Axis::Vertical, region).0, self.snap(p, Axis::Horizontal, region).0);
                resize(from, hit, to)
            }
        };
        if let Some(edit) = self.box_tool.edit.as_mut() {
            edit.moved = true;
            edit.checkpoint = edit.checkpoint.or(checkpoint);
        }
        if let Some(b) = self.boxes.iter_mut().find(|b| b.id == id)
            && (b.x, b.y, b.w, b.h) != rect
        {
            (b.x, b.y, b.w, b.h) = rect;
            self.touch();
        }
    }

    /// 松开：拖过就保存；没拖动就是单击——⌘ 时截这个框，否则选中 / 取消选中。
    pub(super) fn end_box_edit(&mut self) {
        let Some(edit) = self.box_tool.edit.take() else { return };
        let now = self.boxes.iter().find(|b| b.id == edit.id).map(|b| (b.x, b.y, b.w, b.h));
        log::debug!("框 {} 松开：{}，现位置 {now:?}", edit.id, if edit.moved { "拖动过" } else { "单击" });
        if edit.moved {
            self.mark_dirty();
        } else if let Some(b) = self.boxes.iter().find(|b| b.id == edit.id) {
            if edit.cmd {
                self.start_export(edit.screen, (b.x, b.y, b.w, b.h));
            } else {
                self.box_tool.selected = if self.box_tool.selected == Some(edit.id) { None } else { Some(edit.id) };
                self.selected = None;
            }
        }
        self.touch();
    }

    /// 切工具、Esc、换屏时放弃编辑；已经拖过的改动保留（撤销点已记）。
    pub(super) fn cancel_box_edit(&mut self) {
        if self.box_tool.edit.take().is_some_and(|e| e.moved) {
            self.mark_dirty();
        }
    }

    /// 框选工具下的光标：拖动中按部位显示，悬停在框上显示能做什么。按住 ⌥（画新框）时不显示。
    pub fn box_cursor(&self, screen: usize) -> Option<Cursor> {
        if !(self.editing() && self.tool == Tool::Box) || self.mods.alt || self.capturing() {
            return None;
        }
        if let Some(edit) = &self.box_tool.edit {
            return Some(edit.hit.cursor(edit.moved));
        }
        let p = self.pointer.filter(|p| p.screen == screen)?;
        self.box_hit_at(screen, p.local).map(|(_, hit)| hit.cursor(false))
    }

    /// 框选工具下方向键挪选中的框：1 个物理像素，按住 ⇧ 时 10pt。`first` 为这次按键的第一下，只记一次撤销点。
    pub(super) fn nudge_box(&mut self, dx: i8, dy: i8, big: bool, first: bool) -> bool {
        // 正在用 Return 画框时方向键是在挪光标找终点，不能挪选中的框
        if self.tool != Tool::Box || self.box_tool.start.is_some() {
            return false;
        }
        let Some(id) = self.box_tool.selected else { return false };
        let Some((scale, size)) = self
            .boxes
            .iter()
            .find(|b| b.id == id)
            .and_then(|b| self.screens.iter().find(|s| s.key == b.display).map(|s| (s.scale, s.size())))
        else {
            return false;
        };
        let step = if big { 10.0 } else { 1.0 / scale };
        let Some(b) = self.boxes.iter().find(|b| b.id == id) else { return false };
        // 挪出屏幕就再也点不到了：不往屏外挪。拖出去一截的框往回挪照常，不会被一下夹回屏内
        let within =
            |at: f32, len: f32, d: f32, limit: f32| quantize((at + d).clamp(at.min(0.0), at.max(limit - len)), scale);
        let to = (within(b.x, b.w, dx as f32 * step, size.0), within(b.y, b.h, dy as f32 * step, size.1));
        if to == (b.x, b.y) {
            // 已经贴边：按了也不记撤销点
            return true;
        }
        if first {
            self.checkpoint();
        }
        if let Some(b) = self.boxes.iter_mut().find(|b| b.id == id) {
            (b.x, b.y) = to;
        }
        self.mark_dirty();
        self.touch();
        true
    }

    /// ⌫：框选工具下删除选中的框。没有选中的框时返回 false，交给删参考线。
    pub(super) fn delete_selected_box(&mut self) -> bool {
        if self.tool != Tool::Box {
            return false;
        }
        let Some(index) = self.box_tool.selected.and_then(|id| self.boxes.iter().position(|b| b.id == id)) else {
            return false;
        };
        self.checkpoint();
        self.boxes.remove(index);
        self.box_tool.selected = None;
        self.mark_dirty();
        self.touch();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: RectPt = (100.0, 100.0, 200.0, 100.0);

    fn resize_hit(left: bool, top: bool, right: bool, bottom: bool) -> BoxHit {
        BoxHit::Resize { left, top, right, bottom }
    }

    #[test]
    fn hit_zones_corner_edge_inside() {
        assert_eq!(hit(R, (102.0, 103.0)), Some(resize_hit(true, true, false, false)), "左上角");
        assert_eq!(hit(R, (298.0, 199.0)), Some(resize_hit(false, false, true, true)), "右下角");
        assert_eq!(hit(R, (97.0, 150.0)), Some(resize_hit(true, false, false, false)), "左边外侧 3pt");
        assert_eq!(hit(R, (200.0, 197.0)), Some(resize_hit(false, false, false, true)), "下边内侧 3pt");
        assert_eq!(hit(R, (200.0, 150.0)), Some(BoxHit::Move), "框内");
        assert_eq!(hit(R, (95.0, 150.0)), None, "左边外 5pt：超出边的范围，也不在框内");
        assert_eq!(hit(R, (400.0, 150.0)), None);
    }

    #[test]
    fn tiny_box_grabs_the_nearer_edges() {
        let tiny = (100.0, 100.0, 4.0, 4.0);
        assert_eq!(hit(tiny, (100.5, 100.5)), Some(resize_hit(true, true, false, false)));
        assert_eq!(hit(tiny, (103.5, 103.5)), Some(resize_hit(false, false, true, true)));
    }

    #[test]
    fn resize_moves_only_grabbed_edges_and_never_flips() {
        assert_eq!(resize(R, resize_hit(false, false, true, false), (350.0, 0.0)), (100.0, 100.0, 250.0, 100.0));
        assert_eq!(resize(R, resize_hit(true, true, false, false), (90.0, 80.0)), (90.0, 80.0, 210.0, 120.0));
        // 左边拖过右边：停在离右边 MIN_SIZE 处
        assert_eq!(resize(R, resize_hit(true, false, false, false), (500.0, 0.0)), (299.0, 100.0, 1.0, 100.0));
        assert_eq!(resize(R, BoxHit::Move, (0.0, 0.0)), R, "移动不走这里");
    }

    #[test]
    fn nested_boxes_inner_edges_and_smallest_win() {
        let edge = BoxHit::Resize { left: true, top: false, right: false, bottom: false };
        // 外框 1（后画，排在前）只是框内命中，内框 2 命中左边：内框的边优先
        assert_eq!(pick(&[(1, BoxHit::Move, 1000.0), (2, edge, 100.0)]), Some((2, edge)));
        // 两个框交叠：大框的边压在小框里面，边仍然优先于小框的框内
        assert_eq!(pick(&[(1, BoxHit::Move, 100.0), (2, edge, 1000.0)]), Some((2, edge)));
        // 都是框内：取面积小的
        assert_eq!(pick(&[(1, BoxHit::Move, 1000.0), (2, BoxHit::Move, 100.0)]), Some((2, BoxHit::Move)));
        assert_eq!(pick(&[]), None);
    }

    #[test]
    fn press_on_box_alt_draws_double_deletes() {
        assert_eq!(box_press(true, false, true), BoxPress::Delete, "双击框");
        assert_eq!(box_press(false, false, true), BoxPress::Edit, "单击框");
        assert_eq!(box_press(true, true, true), BoxPress::Draw, "⌥ 双击框：画新框，不删");
        assert_eq!(box_press(false, true, true), BoxPress::Draw, "⌥ 按在框上：画新框");
        assert_eq!(box_press(true, false, false), BoxPress::Draw, "双击空白");
        assert_eq!(box_press(false, false, false), BoxPress::Draw);
    }

    #[test]
    fn cursor_matches_part() {
        assert_eq!(hit(R, (102.0, 103.0)).unwrap().cursor(false), Cursor::ResizeNwse);
        assert_eq!(hit(R, (298.0, 199.0)).unwrap().cursor(false), Cursor::ResizeNwse, "右下角同一条斜线");
        assert_eq!(hit(R, (298.0, 101.0)).unwrap().cursor(false), Cursor::ResizeNesw);
        assert_eq!(hit(R, (97.0, 150.0)).unwrap().cursor(false), Cursor::ResizeLeftRight);
        assert_eq!(BoxHit::Move.cursor(true), Cursor::ClosedHand);
    }
}
