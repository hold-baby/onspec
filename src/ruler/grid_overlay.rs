//! 网格叠加：切换预设、网格画在哪、网格线作为吸附目标。纯计算在 `crate::model::grid`。

use super::{Pointer, RectPt, Ruler};
use crate::model::grid;
use crate::model::guides::Axis;

impl Ruler {
    pub(super) fn cycle_grid(&mut self) {
        self.settings.grid = self.settings.grid.next();
        let label = self.settings.grid.label();
        self.mark_dirty();
        self.toast(label);
    }

    /// 画到屏上的网格：参数按被测内容的尺寸填，开了长度缩放时换算成屏幕点（和测距标签同一口径）。
    /// 方格间距和固定行高换算后至少 1pt，行高 0 仍表示自动铺满。
    pub fn screen_grid(&self) -> grid::Grid {
        match self.settings.grid.scaled(1.0 / self.settings.length_scale.factor()) {
            grid::Grid::Square { spacing, major_every } => {
                grid::Grid::Square { spacing: spacing.max(1.0), major_every }
            }
            grid::Grid::Rows { count, height, gutter, margin } if height > 0.0 => {
                grid::Grid::Rows { count, height: height.max(1.0), gutter, margin }
            }
            other => other,
        }
    }

    /// 网格画在哪：选中的测量框（在这块屏上时），否则整屏。
    pub fn grid_region(&self, screen: usize) -> RectPt {
        let s = &self.screens[screen];
        self.box_tool
            .selected
            .and_then(|id| self.boxes.iter().find(|b| b.id == id && b.display == s.key))
            .map_or((0.0, 0.0, s.size().0, s.size().1), |b| self.box_edit_origin(b.id).unwrap_or((b.x, b.y, b.w, b.h)))
    }

    /// 网格线作为吸附目标：离光标最近、且在吸附半径内的那条。
    pub(super) fn grid_snap(&self, p: Pointer, axis: Axis, radius: f32) -> Option<f32> {
        if !self.settings.grid.is_on() {
            return None;
        }
        let at = axis.coord(p.local);
        grid::stops(&self.screen_grid(), self.grid_region(p.screen), axis == Axis::Vertical)
            .into_iter()
            .map(|s| (s, (s - at).abs()))
            .filter(|(_, d)| *d <= radius)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(s, _)| s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::measure::LengthScale;
    use crate::scene::Prim;

    #[test]
    fn scaled_rows_keep_drawing_and_snapping_to_the_same_edges() {
        let mut r = Ruler::new(Default::default(), None);
        r.settings.length_scale = LengthScale::Times(2.0);
        let region = (0.0, 0.0, 20.0, 12.0);
        for (height, expected) in [(1.0, 1.0), (2.0, 1.0), (4.0, 2.0), (0.0, 4.5)] {
            let saved = grid::Grid::Rows { count: 2, height, gutter: 2.0, margin: 2.0 };
            r.settings.grid = saved.clone();
            let grid = r.screen_grid();
            let mut prims = Vec::new();
            grid::push(&grid, region, 2.0, &mut prims);
            assert_eq!(prims.len(), 2);
            let mut edges = Vec::new();
            for prim in prims {
                let Prim::Quad { rect, .. } = prim else { panic!("expected row") };
                assert_eq!(rect.h, expected);
                edges.extend([rect.y, rect.y + rect.h]);
            }
            assert_eq!(grid::stops(&grid, region, false), edges);
            assert_eq!(r.settings.grid, saved);
        }
    }
}
