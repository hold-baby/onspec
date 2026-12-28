//! 截图模式的选区几何：悬停高亮的层级（元素 / 窗口 / 整屏）与候选矩形、拖出选区、裁到屏内、整体平移。
//! 纯函数，单测。

use super::RectPt;
use crate::i18n::T;

/// 比这小（逻辑点）的元素框不认：多半是光标停在文字笔画之间。
const MIN_ELEMENT: f32 = 8.0;
/// 元素框占窗口（没有窗口时占整屏）面积超过这个比例就不算元素，和下一级重复。
const ELEMENT_MAX_SHARE: f32 = 0.9;

/// 悬停高亮的层级，Tab 和滚轮在它们之间切换。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// 按像素边缘认出来的界面元素（和 ⇧ 单击量元素框同一套检测）。
    Element,
    Window,
    Screen,
}

impl Level {
    pub fn label(self) -> &'static str {
        self.name().get()
    }

    /// 中英两版（截图类型进日志时用 `.zh`）。
    pub fn name(self) -> T {
        match self {
            Level::Element => T::new("元素", "Element"),
            Level::Window => T::new("窗口", "Window"),
            Level::Screen => T::new("整屏", "Full screen"),
        }
    }

    fn next(self) -> Self {
        match self {
            Level::Element => Level::Window,
            Level::Window => Level::Screen,
            Level::Screen => Level::Element,
        }
    }
}

/// 悬停时能选的目标：每一级的矩形（屏内逻辑点），没有就是 None。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidates {
    pub element: Option<RectPt>,
    pub window: Option<RectPt>,
    pub screen: RectPt,
}

impl Candidates {
    /// 元素框太小、或和窗口 / 整屏差不多大时不算。
    fn element_ok(&self) -> bool {
        let Some((_, _, w, h)) = self.element else { return false };
        let outer = self.window.unwrap_or(self.screen);
        w >= MIN_ELEMENT && h >= MIN_ELEMENT && w * h < outer.2 * outer.3 * ELEMENT_MAX_SHARE
    }

    fn get(&self, level: Level) -> Option<RectPt> {
        match level {
            Level::Element => self.element.filter(|_| self.element_ok()),
            Level::Window => self.window,
            Level::Screen => Some(self.screen),
        }
    }

    /// 从 `level` 起往粗的一级找第一个有的（整屏总有）。
    pub fn pick(&self, level: Level) -> (Level, RectPt) {
        let order = match level {
            Level::Element => [Level::Element, Level::Window, Level::Screen],
            Level::Window => [Level::Window, Level::Screen, Level::Screen],
            Level::Screen => [Level::Screen; 3],
        };
        order.into_iter().find_map(|l| self.get(l).map(|r| (l, r))).unwrap_or((Level::Screen, self.screen))
    }

    /// 滚轮：`shown` 的大一级（`larger`）或小一级；没有这一级时跳过，到头了停住。
    pub fn step(&self, shown: Level, larger: bool) -> Level {
        let order: &[Level] = match (shown, larger) {
            (Level::Element, true) => &[Level::Window, Level::Screen],
            (Level::Window, true) => &[Level::Screen],
            (Level::Window, false) => &[Level::Element],
            (Level::Screen, false) => &[Level::Window, Level::Element],
            (Level::Element, false) | (Level::Screen, true) => &[],
        };
        order.iter().copied().find(|l| self.get(*l).is_some()).unwrap_or(shown)
    }

    /// Tab：`shown` 的下一个有的层级，到整屏后回到最细的一级。
    pub fn next_after(&self, shown: Level) -> Level {
        let mut level = shown.next();
        while self.get(level).is_none() {
            level = level.next();
        }
        level
    }
}

/// 从按下点 `anchor` 拖到 `to` 的矩形。`square`（⇧）：取较长的一边；`centered`（⌥）：按下点是中心。
pub fn drag_rect(anchor: (f32, f32), to: (f32, f32), square: bool, centered: bool) -> RectPt {
    let (mut dx, mut dy) = (to.0 - anchor.0, to.1 - anchor.1);
    if square {
        let side = dx.abs().max(dy.abs());
        dx = side.copysign(dx);
        dy = side.copysign(dy);
    }
    if centered {
        (anchor.0 - dx.abs(), anchor.1 - dy.abs(), 2.0 * dx.abs(), 2.0 * dy.abs())
    } else {
        (anchor.0.min(anchor.0 + dx), anchor.1.min(anchor.1 + dy), dx.abs(), dy.abs())
    }
}

/// 按输入的大小定选区：左上角在 `from`，放不下时整体往回挪，比屏幕还大时裁到屏幕大小；对齐到物理像素。
pub fn resize_within(from: (f32, f32), (w, h): (f32, f32), screen: (f32, f32), scale: f32) -> RectPt {
    let q = |v: f32| (v * scale).round() / scale;
    let (w, h) = (q(w).min(screen.0), q(h).min(screen.1));
    (q(from.0).clamp(0.0, screen.0 - w), q(from.1).clamp(0.0, screen.1 - h), w, h)
}

/// 裁到屏内 (0, 0, w, h)；完全在屏外时宽高为 0。
pub fn clamp_rect(r: RectPt, size: (f32, f32)) -> RectPt {
    let (x0, y0) = (r.0.clamp(0.0, size.0), r.1.clamp(0.0, size.1));
    let (x1, y1) = ((r.0 + r.2).clamp(0.0, size.0), (r.1 + r.3).clamp(0.0, size.1));
    (x0, y0, x1 - x0, y1 - y0)
}

/// 整体平移 `r`，保持大小，不出屏。
pub fn shift_within(r: RectPt, d: (f32, f32), size: (f32, f32)) -> RectPt {
    let x = (r.0 + d.0).clamp(0.0, (size.0 - r.2).max(0.0));
    let y = (r.1 + d.1).clamp(0.0, (size.1 - r.3).max(0.0));
    (x, y, r.2, r.3)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: RectPt = (0.0, 0.0, 1000.0, 800.0);

    #[test]
    fn drag_rect_plain_square_and_centered() {
        assert_eq!(drag_rect((100.0, 100.0), (150.0, 130.0), false, false), (100.0, 100.0, 50.0, 30.0));
        assert_eq!(drag_rect((100.0, 100.0), (60.0, 80.0), false, false), (60.0, 80.0, 40.0, 20.0), "往左上拖");
        assert_eq!(drag_rect((100.0, 100.0), (150.0, 130.0), true, false), (100.0, 100.0, 50.0, 50.0), "⇧ 取长边");
        assert_eq!(drag_rect((100.0, 100.0), (80.0, 130.0), true, false), (70.0, 100.0, 30.0, 30.0), "⇧ 往左下");
        assert_eq!(drag_rect((100.0, 100.0), (150.0, 130.0), false, true), (50.0, 70.0, 100.0, 60.0), "⌥ 按下点为中心");
        assert_eq!(drag_rect((100.0, 100.0), (110.0, 130.0), true, true), (70.0, 70.0, 60.0, 60.0), "⇧⌥");
    }

    #[test]
    fn clamp_and_shift_stay_on_screen() {
        assert_eq!(clamp_rect((-10.0, 790.0, 50.0, 50.0), (1000.0, 800.0)), (0.0, 790.0, 40.0, 10.0));
        assert_eq!(clamp_rect((2000.0, 0.0, 50.0, 50.0), (1000.0, 800.0)).2, 0.0, "完全在屏外");
        assert_eq!(shift_within((900.0, 10.0, 80.0, 20.0), (50.0, -30.0), (1000.0, 800.0)), (920.0, 0.0, 80.0, 20.0));
    }

    fn cands(element: Option<RectPt>, window: Option<RectPt>) -> Candidates {
        Candidates { element, window, screen: SCREEN }
    }

    #[test]
    fn pick_falls_back_to_coarser_levels() {
        let el = (10.0, 10.0, 40.0, 20.0);
        let win = (0.0, 0.0, 400.0, 300.0);
        assert_eq!(cands(Some(el), Some(win)).pick(Level::Element), (Level::Element, el));
        assert_eq!(cands(Some(el), Some(win)).pick(Level::Window), (Level::Window, win));
        assert_eq!(cands(None, Some(win)).pick(Level::Element), (Level::Window, win), "没有元素时退到窗口");
        assert_eq!(cands(None, None).pick(Level::Element), (Level::Screen, SCREEN));
        assert_eq!(cands(Some(el), Some(win)).pick(Level::Screen), (Level::Screen, SCREEN));
    }

    #[test]
    fn element_must_be_smaller_than_window_and_not_tiny() {
        let win = (0.0, 0.0, 400.0, 300.0);
        assert_eq!(
            cands(Some((0.0, 0.0, 400.0, 290.0)), Some(win)).pick(Level::Element).0,
            Level::Window,
            "和窗口差不多大"
        );
        assert_eq!(cands(Some((0.0, 0.0, 5.0, 40.0)), Some(win)).pick(Level::Element).0, Level::Window, "太窄");
        assert_eq!(
            cands(Some((0.0, 0.0, 990.0, 790.0)), None).pick(Level::Element).0,
            Level::Screen,
            "没有窗口时和整屏比"
        );
    }

    #[test]
    fn tab_cycles_through_available_levels() {
        let el = (10.0, 10.0, 40.0, 20.0);
        let win = (0.0, 0.0, 400.0, 300.0);
        let all = cands(Some(el), Some(win));
        assert_eq!(all.next_after(Level::Element), Level::Window);
        assert_eq!(all.next_after(Level::Window), Level::Screen);
        assert_eq!(all.next_after(Level::Screen), Level::Element);
        let no_window = cands(Some(el), None);
        assert_eq!(no_window.next_after(Level::Element), Level::Screen, "跳过没有的窗口");
        assert_eq!(cands(None, None).next_after(Level::Screen), Level::Screen, "只有整屏");
    }

    #[test]
    fn wheel_steps_through_levels_and_stops_at_the_ends() {
        let c = Candidates {
            element: Some((10.0, 10.0, 50.0, 20.0)),
            window: Some((0.0, 0.0, 400.0, 300.0)),
            screen: (0.0, 0.0, 1512.0, 982.0),
        };
        assert_eq!(c.step(Level::Element, true), Level::Window);
        assert_eq!(c.step(Level::Window, true), Level::Screen);
        assert_eq!(c.step(Level::Screen, true), Level::Screen, "到头停住，不绕回去");
        assert_eq!(c.step(Level::Screen, false), Level::Window);
        assert_eq!(c.step(Level::Element, false), Level::Element);
        let desktop = Candidates { window: None, ..c };
        assert_eq!(desktop.step(Level::Element, true), Level::Screen, "没有窗口时跳过这一级");
        assert_eq!(desktop.step(Level::Screen, false), Level::Element);
    }

    #[test]
    fn typed_size_stays_on_screen() {
        let screen = (1512.0, 982.0);
        assert_eq!(resize_within((100.0, 100.0), (800.0, 600.0), screen, 2.0), (100.0, 100.0, 800.0, 600.0));
        assert_eq!(resize_within((1000.0, 700.0), (800.0, 600.0), screen, 2.0), (712.0, 382.0, 800.0, 600.0));
        assert_eq!(resize_within((50.0, 50.0), (9000.0, 100.2), screen, 2.0), (0.0, 50.0, 1512.0, 100.0));
        assert_eq!(resize_within((-300.0, -5.0), (800.0, 600.0), screen, 2.0), (0.0, 0.0, 800.0, 600.0));
    }
}
