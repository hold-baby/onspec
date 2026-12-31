//! 线和线的距离标签：点击放线时标在点击处；按住数字沿着线拖着走，线不动。单击复制数值。
//! 摆放在 `crate::scene::gaps`，这里只接按下、拖动、松开。

use super::{DRAG_THRESHOLD, Ruler};
use crate::model::guides::{Axis, GuideId, LABEL_OFFSET, quantize};
use crate::scene::gaps;

#[derive(Default)]
pub(super) struct GapLabels {
    /// 光标停在哪段距离的数字上（按位置较小的那条线认）。
    pub(super) hover: Option<GuideId>,
    pub(super) drag: Option<GapDrag>,
}

/// 按住的数字。
pub(super) struct GapDrag {
    screen: usize,
    id: GuideId,
    axis: Axis,
    /// 按下时记着的位置（Esc 放回），和当时实际画在哪（挤在一起时会错开）。
    from: Option<f32>,
    shown: f32,
    press: (f32, f32),
    text: String,
    /// 真正拖动后才有的撤销点。
    checkpoint: Option<u64>,
}

impl Ruler {
    /// 光标停着的那段距离。
    pub fn gap_hover(&self) -> Option<GuideId> {
        self.gap_labels.hover
    }

    /// 正按住的那段距离。
    pub fn gap_drag(&self) -> Option<GuideId> {
        self.gap_labels.drag.as_ref().map(|d| d.id)
    }

    /// 正拖着线，或按着距离的数字。
    pub(super) fn guide_grabbed(&self) -> bool {
        self.drag.is_some() || self.gap_labels.drag.is_some()
    }

    /// `at` 处的距离数字。
    pub(super) fn gap_label_at(&self, screen: usize, at: (f32, f32)) -> Option<GuideId> {
        gaps::layout(self, screen).into_iter().find(|gap| gap.rect.contains(at)).map(|gap| gap.id)
    }

    /// 在 `local` 处点击放了线 `id`：它两侧的距离标在这里。
    pub(super) fn label_at_click(&mut self, screen: usize, id: GuideId, local: (f32, f32)) {
        let Some(axis) = self.guides.get(id).map(|g| g.axis) else { return };
        let at = quantize(axis.flip().coord(local) + LABEL_OFFSET, self.screens[screen].scale);
        self.guides.label_beside(id, at);
    }

    /// 按在距离的数字上：准备拖它。返回是否按到了（`refresh_targets` 之后调用）。
    pub(super) fn press_gap_label(&mut self, screen: usize, local: (f32, f32)) -> bool {
        let Some(id) = self.gap_labels.hover else { return false };
        let Some(gap) = gaps::layout(self, screen).into_iter().find(|gap| gap.id == id && gap.rect.contains(local))
        else {
            return false;
        };
        let from = self.guides.get(id).and_then(|g| g.gap_at);
        self.gap_labels.drag = Some(GapDrag {
            screen,
            id,
            axis: gap.axis,
            from,
            shown: gap.at,
            press: local,
            text: gap.text,
            checkpoint: None,
        });
        self.touch();
        true
    }

    /// 每个 tick：数字跟着光标沿线走。
    pub(super) fn drag_gap_label(&mut self) {
        let Some(d) = &self.gap_labels.drag else { return };
        // 拖到别的屏上时停在最后的位置
        let Some(p) = self.pointer.filter(|p| p.screen == d.screen) else { return };
        let along = d.axis.flip();
        let delta = along.coord(p.local) - along.coord(d.press);
        if d.checkpoint.is_none() && delta.abs() < DRAG_THRESHOLD {
            return;
        }
        let screen = &self.screens[d.screen];
        let (low, high) = match d.axis {
            Axis::Vertical => (screen.top_safe, screen.size().1),
            Axis::Horizontal => (0.0, screen.size().0),
        };
        let at = quantize((d.shown + delta).clamp(low, high), screen.scale);
        let (id, first) = (d.id, d.checkpoint.is_none());
        if first {
            let serial = self.checkpoint();
            if let Some(d) = self.gap_labels.drag.as_mut() {
                d.checkpoint = Some(serial);
            }
        }
        if self.guides.set_gap_at(id, Some(at)) {
            self.touch();
        }
    }

    /// 松开鼠标：没拖动就是单击，复制数值（截图模式里不复制，和别的标签一样）。
    pub(super) fn release_gap_label(&mut self) {
        let clicked = self.gap_labels.drag.as_ref().filter(|d| d.checkpoint.is_none()).map(|d| d.text.clone());
        self.end_gap_drag();
        if let Some(text) = clicked.filter(|_| !self.capturing()) {
            self.copy_text(text);
        }
    }

    pub(super) fn end_gap_drag(&mut self) {
        if let Some(d) = self.gap_labels.drag.take() {
            if d.checkpoint.is_some() {
                self.mark_dirty();
            }
            self.touch();
        }
    }

    /// Esc：数字放回按下时的位置，不留撤销步骤。返回是否在拖。
    pub(super) fn revert_gap_drag(&mut self) -> bool {
        let Some(d) = self.gap_labels.drag.take() else { return false };
        if let Some(serial) = d.checkpoint {
            self.guides.set_gap_at(d.id, d.from);
            self.discard_checkpoint(serial);
        }
        self.touch();
        true
    }
}

#[cfg(test)]
mod tests;
