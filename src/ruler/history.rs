//! 撤销 / 重做：每次会改动参考线、测量框、固定标注的操作之前存一份快照。
//! 快照只有几十条线和框，整份复制比记录增量简单可靠。

use super::Ruler;
use super::measuring::{MeasureBox, Pin};
use super::region_capture::Drawn;
use crate::model::annotation::Annotation;
use crate::model::guides::Guides;

/// 最多记多少步。
const LIMIT: usize = 100;

#[derive(Clone)]
pub struct Snapshot {
    guides: Guides,
    boxes: Vec<MeasureBox>,
    pins: Vec<Pin>,
    annotations: Vec<Annotation>,
}

pub struct History<T> {
    undo: Vec<T>,
    redo: Vec<T>,
    /// `push` 的流水号，`discard` 用它认出要撤回的是哪一步。
    serial: u64,
    /// 最近一次 `push` 改掉的东西；之后又 push、undo、redo 过就作废。
    last: Option<Pushed<T>>,
}

/// 一次 `push` 清掉的重做栈和挤掉的最早一步，撤回这一步时原样还回去。
struct Pushed<T> {
    serial: u64,
    redo: Vec<T>,
    evicted: Option<T>,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self { undo: Vec::new(), redo: Vec::new(), serial: 0, last: None }
    }
}

impl<T> History<T> {
    /// 记下改动前的状态；新的改动会让「重做」失效。返回这一步的流水号（给 `discard`）。
    pub fn push(&mut self, before: T) -> u64 {
        self.undo.push(before);
        let evicted = (self.undo.len() > LIMIT).then(|| self.undo.remove(0));
        self.serial += 1;
        self.last = Some(Pushed { serial: self.serial, redo: std::mem::take(&mut self.redo), evicted });
        self.serial
    }

    /// 撤回流水号为 `serial` 的那一步（之后的改动已经原样还原，比如拖动被 Esc 撤回）：弹掉它、
    /// 还回被它清掉的重做栈和挤掉的最早一步，免得留下一个按了没反应的撤销步骤。
    /// 它之后又 push、undo、redo 过时什么也不做：那时栈顶已经不是它了。
    pub fn discard(&mut self, serial: u64) {
        match self.last.take() {
            Some(last) if last.serial == serial => {
                self.undo.pop();
                if let Some(first) = last.evicted {
                    self.undo.insert(0, first);
                }
                self.redo = last.redo;
            }
            other => self.last = other,
        }
    }

    /// 撤销：交出上一步的状态，把当前状态 `now` 存进重做栈。
    pub fn undo(&mut self, now: T) -> Option<T> {
        let prev = self.undo.pop()?;
        self.last = None;
        self.redo.push(now);
        Some(prev)
    }

    pub fn redo(&mut self, now: T) -> Option<T> {
        let next = self.redo.pop()?;
        self.last = None;
        self.undo.push(now);
        Some(next)
    }
}

impl Ruler {
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            guides: self.guides.clone(),
            boxes: self.boxes.clone(),
            pins: self.pins.clone(),
            // 截图模式里画的标注只属于那张截图（有自己的撤销栈），不进主历史
            annotations: self.annotations.iter().filter(|a| !a.scratch).cloned().collect(),
        }
    }

    fn restore(&mut self, s: Snapshot) {
        self.guides = s.guides;
        self.boxes = s.boxes;
        self.pins = s.pins;
        let scratch: Vec<_> = self.annotations.drain(..).filter(|a| a.scratch).collect();
        self.annotations = s.annotations;
        self.annotations.extend(scratch);
        self.forget_annotation_edit();
        self.selected = None;
        self.drag = None;
        self.gap_labels = Default::default();
        // 拖框途中撤销：不放弃拖动的话，下一个 tick 又把框摆回拖动位置，撤销等于没做
        self.box_tool.edit = None;
        self.hover = None;
        self.analysis = None;
        self.mark_dirty();
        self.touch();
    }

    /// 改动之前调用。返回撤销点的流水号：改动被原样撤回时交给 `discard_checkpoint`。
    /// 截图模式里只会改参考线：记进截图自己的栈（和截图上的标注按先后一起撤销），退出时合成主历史里的一步。
    pub(super) fn checkpoint(&mut self) -> u64 {
        let drawn = self.drawn();
        if let Some(region) = self.region.as_mut() {
            region.touch_guides(&drawn.guides);
            return region.remember_scratch(drawn);
        }
        let s = self.snapshot();
        self.history.push(s)
    }

    /// 截图结束：参考线和进来时（`before`）不一样了就记一步，退出后 ⌘Z 一次回到截图前。
    pub(super) fn checkpoint_guides(&mut self, before: Guides) {
        if !before.all().eq(self.guides.all()) {
            let s = Snapshot { guides: before, ..self.snapshot() };
            self.history.push(s);
        }
    }

    /// 截图模式里一步撤销要存的样子。
    pub(super) fn drawn(&self) -> Drawn {
        let marks = self.annotations.iter().filter(|a| a.scratch).cloned().collect();
        Drawn { marks, guides: self.guides.clone() }
    }

    /// 撤销点之后的改动被原样撤回了（拖动时按 Esc）：去掉这个撤销点，重做栈照旧。见 `History::discard`。
    pub(super) fn discard_checkpoint(&mut self, serial: u64) {
        match self.region.as_mut() {
            Some(region) => region.discard_scratch(serial),
            None => self.history.discard(serial),
        }
    }

    pub(super) fn undo(&mut self) -> bool {
        let now = self.snapshot();
        match self.history.undo(now) {
            Some(prev) => {
                self.restore(prev);
                true
            }
            None => false,
        }
    }

    pub(super) fn redo(&mut self) -> bool {
        let now = self.snapshot();
        match self.history.redo(now) {
            Some(next) => {
                self.restore(next);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::History;

    #[test]
    fn discarding_the_last_step_brings_back_the_redo_it_cleared() {
        let mut h = History::default();
        h.push(1);
        assert_eq!(h.undo(2), Some(1));
        let drag = h.push(5); // 开始拖动时记的
        h.discard(drag); // 拖动被 Esc 撤回
        assert_eq!(h.redo(1), Some(2), "重做回来了");
        assert_eq!(h.undo(2), Some(1));
        assert_eq!(h.undo(1), None, "没有多出的空步骤");
    }

    #[test]
    fn discard_ignores_a_step_that_is_no_longer_on_top() {
        let mut h = History::default();
        let drag = h.push(1);
        h.push(2); // 拖动途中又记了一步（方向键、⌫）
        h.discard(drag);
        assert_eq!(h.undo(3), Some(2), "后来那一步不能被当成拖动的撤销点弹掉");
        assert_eq!(h.undo(2), Some(1));

        let mut h = History::default();
        let drag = h.push(1);
        assert_eq!(h.undo(9), Some(1)); // 拖动途中 ⌘Z
        h.discard(drag);
        assert_eq!(h.redo(1), Some(9), "撤销过就不再撤回");
    }

    #[test]
    fn discard_brings_back_the_oldest_step_a_full_stack_pushed_out() {
        let mut h = History::default();
        for i in 0..super::LIMIT {
            h.push(i);
        }
        let drag = h.push(999);
        h.discard(drag);
        let mut left = 0;
        while h.undo(0).is_some() {
            left += 1;
        }
        assert_eq!(left, super::LIMIT, "最早那一步回来了");
    }

    #[test]
    fn undo_redo_round_trip() {
        let mut h = History::default();
        h.push(1);
        h.push(2);
        assert_eq!(h.undo(3), Some(2));
        assert_eq!(h.undo(2), Some(1));
        assert_eq!(h.undo(1), None, "没有更早的");
        assert_eq!(h.redo(1), Some(2));
        assert_eq!(h.redo(2), Some(3));
        assert_eq!(h.redo(3), None);
    }

    #[test]
    fn new_change_clears_redo() {
        let mut h = History::default();
        h.push(1);
        assert_eq!(h.undo(2), Some(1));
        h.push(1);
        assert_eq!(h.redo(9), None);
    }

    #[test]
    fn keeps_at_most_limit_steps() {
        let mut h = History::default();
        for i in 0..150 {
            h.push(i);
        }
        let mut n = 0;
        let mut now = 150;
        while let Some(prev) = h.undo(now) {
            now = prev;
            n += 1;
        }
        assert_eq!(n, super::LIMIT);
        assert_eq!(now, 50, "最早的 50 步被丢掉");
    }
}
