//! 钉图、设计稿旁边的按钮条：放在哪、什么时候显示、点了做什么，以及光标、键盘这时对着哪张图。
//!
//! 按钮条画在图外，不挡图上的内容。图把屏幕占满、四周没有地方时才放到图内右上角，那时光标移到角上才显示。

use super::{DesignState, Pointer, Ruler, Tool};
use crate::model::geom::Rect;
use crate::model::images::ImageId;

/// 按钮条上能点的。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesignButton {
    /// 切到叠加工具；按住可直接拖。
    Move,
    /// 透明度减 / 加 10%。
    Fainter,
    Stronger,
    /// 移除这张图。
    Close,
}

const BUTTON: f32 = 24.0;
const PAD: f32 = 4.0;
/// 「100%」的宽度。
const PERCENT_W: f32 = 36.0;
const BAR_W: f32 = 4.0 * BUTTON + PERCENT_W + 4.0 * PAD;
const BAR_H: f32 = BUTTON + 2.0 * PAD;
/// 按钮条离图、离屏幕边缘的距离。
const GAP: f32 = 6.0;
/// 从图上斜着移向按钮条会先离开图：离按钮条这么近时还不收起。放在图内时，也是离它这么近才显示。
const REACH: f32 = 48.0;

/// 按钮条画在哪。
pub struct DesignBar {
    pub rect: Rect,
    pub buttons: [(Rect, DesignButton); 4],
    /// 写透明度百分比的地方。
    pub percent: Rect,
    /// 图外没有地方，压在图上。
    inside: bool,
    /// 说明往上放（按钮条在图下方时往下放，不挡图）。
    pub tip_above: bool,
}

fn grow(r: Rect, by: f32) -> Rect {
    Rect::new(r.x - by, r.y - by, r.w + 2.0 * by, r.h + 2.0 * by)
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// 依次试图的上方、下方（右端对齐）、右侧、左侧，取第一个放得下又不压着 `avoid` 的；都压着时取第一个放得下的。
/// 按图露在屏内的部分算，图有一部分在屏外时也点得到。
fn place(image: Rect, (sw, sh): (f32, f32), top_safe: f32, avoid: &[Rect]) -> DesignBar {
    let clamp = |v: f32, lo: f32, hi: f32| v.clamp(lo, hi.max(lo));
    let (x0, x1) = (clamp(image.x, 0.0, sw), clamp(image.x + image.w, 0.0, sw));
    let (y0, y1) = (clamp(image.y, top_safe, sh), clamp(image.y + image.h, top_safe, sh));
    let top = top_safe + GAP;
    let in_x = |x: f32| clamp(x, GAP, sw - GAP - BAR_W);
    let in_y = |y: f32| clamp(y, top, sh - GAP - BAR_H);
    let at = |x: f32, y: f32| Rect::new(x, y, BAR_W, BAR_H);
    let below = at(in_x(x1 - BAR_W), y1 + GAP);
    let spots = [at(below.x, y0 - GAP - BAR_H), below, at(x1 + GAP, in_y(y0)), at(x0 - GAP - BAR_W, in_y(y0))];
    let fits = |r: &&Rect| r.x >= GAP && r.y >= top && r.x + r.w <= sw - GAP && r.y + r.h <= sh - GAP;
    let clear = |r: &&Rect| !avoid.iter().any(|a| overlaps(a, r));
    let outside = spots.iter().filter(fits).find(clear).or_else(|| spots.iter().find(fits));
    let rect = outside.copied().unwrap_or_else(|| at(in_x(x1 - GAP - BAR_W), in_y(y0 + GAP)));

    let cell = |x: f32, w: f32| Rect::new(rect.x + x, rect.y + PAD, w, BUTTON);
    let minus = PAD + BUTTON + PAD;
    let plus = minus + BUTTON + PERCENT_W;
    DesignBar {
        rect,
        buttons: [
            (cell(PAD, BUTTON), DesignButton::Move),
            (cell(minus, BUTTON), DesignButton::Fainter),
            (cell(plus, BUTTON), DesignButton::Stronger),
            (cell(plus + BUTTON + PAD, BUTTON), DesignButton::Close),
        ],
        percent: cell(minus + BUTTON, PERCENT_W),
        inside: outside.is_none(),
        tip_above: rect != below,
    }
}

impl Ruler {
    /// 截图、导出那一帧和别的编辑工具下，图上不显示按钮、也不接管鼠标。
    fn designs_live(&self) -> bool {
        self.visible
            && matches!(self.tool, Tool::Pointer | Tool::Overlay)
            && !self.capturing()
            && !self.exporting()
            && !self.picking
    }

    /// 光标下最靠前的那张图。
    pub(super) fn design_at(&self, screen: usize, at: (f32, f32)) -> Option<ImageId> {
        let key = &self.screens.get(screen).filter(|_| self.designs_live())?.key;
        let shown = |d: &&DesignState| d.visible && d.display == *key && d.rect().contains(at);
        self.designs.iter().rev().find(shown).map(DesignState::id)
    }

    fn place_design_bar(&self, d: &DesignState, screen: usize) -> DesignBar {
        let s = &self.screens[screen];
        let mut avoid: Vec<Rect> = self
            .designs
            .iter()
            .filter(|o| o.visible && o.display == s.key && o.id() != d.id())
            .map(DesignState::rect)
            .collect();
        // 工具栏窗口盖在覆盖层上面，压在它下面就点不到了
        avoid.extend(
            self.toolbar_anchor()
                .map(|f| Rect::new((f.x - s.frame.x) as f32, (f.y - s.frame.y) as f32, f.w as f32, f.h as f32)),
        );
        avoid.extend(self.clothesline(screen).map(|line| line.bounds()));
        place(d.rect(), s.size(), s.top_safe, &avoid)
    }

    /// 当前这张图的按钮条：叠加工具下一直显示（压在图上的除外），指针工具下光标停在图上才显示。
    pub fn design_bar(&self, screen: usize) -> Option<DesignBar> {
        let d = self.current_design().filter(|d| self.designs_live() && !self.design_arriving(d))?;
        self.screens.get(screen).filter(|s| s.key == d.display)?;
        let bar = self.place_design_bar(d, screen);
        (self.design_load.bar_open || (self.tool == Tool::Overlay && !bar.inside)).then_some(bar)
    }

    pub fn on_design_bar(&self, screen: usize, at: (f32, f32)) -> bool {
        self.design_bar(screen).is_some_and(|b| b.rect.contains(at))
    }

    pub(super) fn design_button_at(&self, screen: usize, at: (f32, f32)) -> Option<DesignButton> {
        self.design_bar(screen)?.buttons.into_iter().find(|(r, _)| r.contains(at)).map(|(_, b)| b)
    }

    /// 光标处要不要由覆盖层接管：按钮条总是接管；图本身只在叠加工具下接管，指针工具下仍穿透。
    pub fn design_wants_mouse(&self, screen: usize, at: (f32, f32)) -> bool {
        self.on_design_bar(screen, at) || (self.tool == Tool::Overlay && self.design_at(screen, at).is_some())
    }

    /// 滚轮对着哪张图，以及是不是在它的按钮条上（在那里滚是调透明度，不用按 ⌥）。
    pub(super) fn design_under_wheel(&self) -> Option<(ImageId, bool)> {
        let p = self.pointer?;
        if self.on_design_bar(p.screen, p.local) {
            return self.current_design().map(|d| (d.id(), true));
        }
        self.design_at(p.screen, p.local).filter(|_| self.tool == Tool::Overlay).map(|id| (id, false))
    }

    /// 光标更新后调：光标移到哪张图上，哪张就是当前这张，离开后也不变——键盘操作它，按钮条也在它旁边。
    pub(super) fn track_design_hover(&mut self) {
        // 按着移动按钮拖时光标在图外，松手再算
        if self.design_load.drag.is_some() {
            return;
        }
        let before = (self.design_load.current, self.design_load.bar_open);
        let (over, open) = self.pointer.map_or((None, false), |p| self.design_hover(p));
        self.design_load.bar_open = open;
        if over.is_some() {
            self.design_load.current = over;
        }
        if before != (self.design_load.current, open) {
            self.touch();
        }
    }

    /// 光标这时算在哪张图上，它的按钮条该不该打开。
    fn design_hover(&self, p: Pointer) -> (Option<ImageId>, bool) {
        let bar = self.design_bar(p.screen).map(|b| b.rect);
        let near = |by: f32| bar.is_some_and(|b| grow(b, by).contains(p.local));
        // 按钮条压着别的图时，移到条上不能换成下面那张
        if near(GAP) {
            return (self.current_design().map(DesignState::id), true);
        }
        let Some(d) = self.design_at(p.screen, p.local).and_then(|id| self.designs.iter().find(|d| d.id() == id))
        else {
            return (None, near(REACH));
        };
        let bar = self.place_design_bar(d, p.screen);
        (Some(d.id()), !bar.inside || grow(bar.rect, REACH).contains(p.local))
    }

    pub(super) fn design_button(&mut self, button: DesignButton) {
        let Some(id) = self.current_design().map(DesignState::id) else { return };
        match button {
            DesignButton::Close => self.close_design(id),
            DesignButton::Fainter | DesignButton::Stronger => {
                self.step_design_opacity(id, button == DesignButton::Stronger);
            }
            DesignButton::Move => {
                if self.tool != Tool::Overlay {
                    self.select_tool_from_user(Tool::Overlay);
                }
                self.raise_design(id);
                // 按钮条在图外，直接按当前位置算偏移
                if let (Some(p), Some(d)) = (self.pointer, self.current_design()) {
                    self.design_load.drag = Some((p.local.0 - d.x, p.local.1 - d.y));
                }
            }
        }
        self.touch();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (f32, f32) = (800.0, 600.0);
    const TOP: f32 = 32.0;

    fn on_screen(b: Rect) -> bool {
        b.x >= 0.0 && b.y >= TOP && b.x + b.w <= SCREEN.0 && b.y + b.h <= SCREEN.1
    }

    #[test]
    fn the_bar_stays_on_screen_and_off_the_image() {
        for image in [
            Rect::new(100.0, 100.0, 300.0, 200.0),
            Rect::new(300.0, 300.0, 20.0, 20.0),
            Rect::new(-250.0, -150.0, 300.0, 200.0),
            Rect::new(700.0, 550.0, 300.0, 200.0),
            Rect::new(0.0, TOP, 20.0, 20.0),
            Rect::new(0.0, TOP, 800.0, 300.0),
            Rect::new(0.0, 0.0, 400.0, 600.0),
            Rect::new(400.0, 0.0, 400.0, 600.0),
            Rect::new(2000.0, 100.0, 50.0, 50.0),
        ] {
            let bar = place(image, SCREEN, TOP, &[]);
            assert!(on_screen(bar.rect) && !bar.inside, "{image:?} {:?}", bar.rect);
            assert!(!overlaps(&bar.rect, &image), "{image:?} {:?}", bar.rect);
        }
    }

    #[test]
    fn a_screen_sized_image_keeps_the_bar_in_its_corner() {
        for image in [Rect::new(0.0, 0.0, 800.0, 600.0), Rect::new(-100.0, -100.0, 1200.0, 900.0)] {
            let bar = place(image, SCREEN, TOP, &[]);
            assert!(bar.inside && on_screen(bar.rect), "{:?}", bar.rect);
        }
    }

    #[test]
    fn the_bar_goes_where_nothing_else_is_covered() {
        let image = Rect::new(100.0, 200.0, 300.0, 100.0);
        let above = place(image, SCREEN, TOP, &[]);
        assert!(above.rect.y < image.y && above.tip_above);
        let below = place(image, SCREEN, TOP, &[Rect::new(100.0, 50.0, 300.0, 140.0)]);
        assert!(below.rect.y > image.y + image.h && !below.tip_above, "上面有别的图就放到下面");
        let all = [Rect::new(0.0, 0.0, 800.0, 600.0)];
        assert_eq!(place(image, SCREEN, TOP, &all).rect, above.rect, "到处都压着时还是放上面");
    }

    #[test]
    fn buttons_are_inside_the_bar_and_apart() {
        let bar = place(Rect::new(100.0, 200.0, 300.0, 100.0), SCREEN, TOP, &[]);
        let cells: Vec<Rect> = bar.buttons.iter().map(|(r, _)| *r).chain([bar.percent]).collect();
        for (i, a) in cells.iter().enumerate() {
            assert!(a.x >= bar.rect.x && a.x + a.w <= bar.rect.x + bar.rect.w);
            assert!(cells[i + 1..].iter().all(|b| !overlaps(a, b)), "{cells:?}");
        }
    }
}
