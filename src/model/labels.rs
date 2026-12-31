//! 标签放置：避开光标、屏幕顶部安全区（刘海 / 菜单栏）、屏幕外和已经放下的标签。纯计算，单位逻辑点。
//!
//! 同类产品都没公开摆放规则，这里的规则是：光标热点周围 `CURSOR_CLEARANCE` 内不放任何标签；
//! 候选位置按优先级逐个试，第一个合法的胜出。要避开光标的标签，候选全落在避让圈里时（量很短的一段），
//! 先把候选沿离开光标的方向推到圈外，再试光标四角外侧；都不行才取第一个候选并夹回屏幕内。

use crate::model::geom::Rect;

/// 光标热点周围不放标签的半径。箭头光标约 12×19pt，向右下延伸，32pt 足够让标签完全露出来。
pub const CURSOR_CLEARANCE: f32 = 32.0;
pub const LABEL_H: f32 = 18.0;

impl Rect {
    pub fn overlaps(&self, o: &Rect) -> bool {
        self.x < o.x + o.w && o.x < self.x + self.w && self.y < o.y + o.h && o.y < self.y + self.h
    }

    fn within(&self, screen: (f32, f32), top: f32) -> bool {
        self.x >= 0.0 && self.y >= top && self.x + self.w <= screen.0 && self.y + self.h <= screen.1
    }

    fn touches_circle(&self, c: (f32, f32), r: f32) -> bool {
        let nx = c.0.clamp(self.x, self.x + self.w);
        let ny = c.1.clamp(self.y, self.y + self.h);
        (nx - c.0).hypot(ny - c.1) < r
    }
}

/// 估算标签宽度：ASCII 每字约 6.6pt，其他字符（中文、符号）约 11.5pt，加左右内边距。
/// 只用于避让判断，偏大一点没关系。
pub fn estimate_width(text: &str) -> f32 {
    let chars: f32 = text.chars().map(|c| if c.is_ascii() { 6.6 } else { 11.5 }).sum();
    chars + 12.0
}

/// 把矩形沿「光标 → 矩形中心」的方向推到避让圈外；中心正好在光标上时往上推。
fn push_out(r: Rect, c: (f32, f32)) -> Rect {
    let (dx, dy) = (r.x + r.w / 2.0 - c.0, r.y + r.h / 2.0 - c.1);
    let len = dx.hypot(dy);
    let (ux, uy) = if len < 0.01 { (0.0, -1.0) } else { (dx / len, dy / len) };
    let mut moved = r;
    // 每步 2pt，最多推 40 步（80pt），足够越过 32pt 的圈加上标签自身
    for _ in 0..40 {
        if !moved.touches_circle(c, CURSOR_CLEARANCE) {
            break;
        }
        moved.x += ux * 2.0;
        moved.y += uy * 2.0;
    }
    moved
}

/// 光标附近 w×h 方块的候选左上角：左上 → 右上 → 左下 → 右下，都落在避让圈外。
/// 箭头光标向右下延伸，所以优先放左上。
pub fn around_cursor(c: (f32, f32), w: f32, h: f32) -> [(f32, f32); 4] {
    // 矩形最近的角离圆心 d·√2 ≈ 1.06r，保证整块在圈外
    let d = CURSOR_CLEARANCE * 0.75;
    [(c.0 - d - w, c.1 - d - h), (c.0 + d, c.1 - d - h), (c.0 - d - w, c.1 + d), (c.0 + d, c.1 + d)]
}

pub struct Placer {
    screen: (f32, f32),
    top: f32,
    cursor: Option<(f32, f32)>,
    taken: Vec<Rect>,
}

impl Placer {
    pub fn new(screen: (f32, f32), top_safe: f32, cursor: Option<(f32, f32)>) -> Self {
        Self { screen, top: top_safe, cursor, taken: Vec::new() }
    }

    /// 这块地方有别的东西盖着：能放别处的标签都绕开。
    pub fn block(&mut self, r: Rect) {
        self.taken.push(r);
    }

    /// 在屏内、不压顶部安全区、不和已经占掉的地方重叠。
    pub fn fits(&self, r: &Rect) -> bool {
        self.ok(r, false)
    }

    fn ok(&self, r: &Rect, avoid_cursor: bool) -> bool {
        r.within(self.screen, self.top)
            && !(avoid_cursor && self.cursor.is_some_and(|c| r.touches_circle(c, CURSOR_CLEARANCE)))
            && !self.taken.iter().any(|t| t.overlaps(r))
    }

    /// 跟着光标变的标签（实时测距、光标坐标、放大镜）：w×h 的方块放在第一个合法的候选位置，避开光标。
    pub fn place(&mut self, w: f32, h: f32, candidates: &[(f32, f32)]) -> Rect {
        self.place_with(w, h, candidates, true, true)
    }

    /// 固定内容的标签（参考线坐标、间距、固定标注、测量框）：位置不随光标变，才点得中、复制得了。
    /// 光标停在上面时可能压住一角，移开即可。
    pub fn place_fixed(&mut self, w: f32, h: f32, candidates: &[(f32, f32)]) -> Rect {
        self.place_with(w, h, candidates, false, false)
    }

    /// 避开光标，但只在给定的候选里挑，不往别处推：停靠 / 锁定的放大镜要待在自己的位置上，不能跳到光标旁。
    pub fn place_anchored(&mut self, w: f32, h: f32, candidates: &[(f32, f32)]) -> Rect {
        self.place_with(w, h, candidates, true, false)
    }

    fn place_with(&mut self, w: f32, h: f32, candidates: &[(f32, f32)], avoid_cursor: bool, push: bool) -> Rect {
        let rect = |(x, y): (f32, f32)| Rect { x, y, w, h };
        let mut tries: Vec<Rect> = candidates.iter().map(|&p| rect(p)).collect();
        if let Some(c) = self.cursor.filter(|_| avoid_cursor && push) {
            tries.extend(candidates.iter().map(|&p| push_out(rect(p), c)));
            tries.extend(around_cursor(c, w, h).map(rect));
        }
        let chosen = tries.into_iter().find(|r| self.ok(r, avoid_cursor)).unwrap_or_else(|| {
            let first = candidates.first().copied().unwrap_or((0.0, self.top));
            rect((
                first.0.clamp(0.0, (self.screen.0 - w).max(0.0)),
                first.1.clamp(self.top, (self.screen.1 - h).max(self.top)),
            ))
        });
        self.taken.push(chosen);
        chosen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (f32, f32) = (1512.0, 982.0);

    #[test]
    fn cursor_labels_prefer_upper_left_outside_clearance() {
        let c = (700.0, 500.0);
        let mut p = Placer::new(SCREEN, 37.0, Some(c));
        let r = p.place(60.0, LABEL_H, &around_cursor(c, 60.0, LABEL_H));
        assert!(r.x + r.w <= c.0 && r.y + r.h <= c.1, "放在左上");
        assert!(!r.touches_circle(c, CURSOR_CLEARANCE));
    }

    #[test]
    fn flips_when_upper_left_is_off_screen() {
        // 光标贴近左上角：左上、右上都会越过顶部安全区，只能放到下方
        let c = (10.0, 50.0);
        let mut p = Placer::new(SCREEN, 37.0, Some(c));
        let r = p.place(60.0, LABEL_H, &around_cursor(c, 60.0, LABEL_H));
        assert!(r.x >= 0.0 && r.y >= 37.0);
        assert!(r.y > c.1, "翻到光标下方");
        assert!(!r.touches_circle(c, CURSOR_CLEARANCE));
    }

    #[test]
    fn short_span_label_is_pushed_out_of_clearance() {
        // 按住 ⌃ 在 20pt 宽的元素里测距：线段 690..710，光标在正中。
        // 候选（同 scene::measure 的 x_candidates）全落在避让圈里，以前会退回第一个候选、压在光标上。
        let c = (700.0, 500.0);
        let (w, start, end) = (50.0, 690.0, 710.0);
        let mid = (start + end) / 2.0 - w / 2.0;
        let candidates = [
            (mid, c.1 - 4.0 - LABEL_H),
            (mid, c.1 + 4.0),
            (start - 4.0 - w, c.1 - LABEL_H / 2.0),
            (end + 4.0, c.1 - LABEL_H / 2.0),
        ];
        let mut p = Placer::new(SCREEN, 37.0, Some(c));
        let r = p.place(w, LABEL_H, &candidates);
        assert!(!r.touches_circle(c, CURSOR_CLEARANCE), "标签不能压在光标上：{r:?}");
        // 两个标签（宽、高）都要在圈外，且互不重叠
        let r2 = p.place(w, LABEL_H, &candidates);
        assert!(!r2.touches_circle(c, CURSOR_CLEARANCE) && !r2.overlaps(&r));
    }

    #[test]
    fn anchored_placement_never_jumps_to_cursor() {
        // 停靠放大镜只有一个位置；光标压在上面时也不能被推到光标四角
        let c = (700.0, 500.0);
        let mut p = Placer::new(SCREEN, 37.0, Some(c));
        let r = p.place_anchored(160.0, 160.0, &[(650.0, 450.0)]);
        assert_eq!((r.x, r.y), (650.0, 450.0));
    }

    #[test]
    fn fixed_labels_still_ignore_cursor() {
        // 固定标签要能被点中复制，不避开光标
        let c = (700.0, 500.0);
        let mut p = Placer::new(SCREEN, 37.0, Some(c));
        let r = p.place_fixed(50.0, LABEL_H, &[(690.0, 495.0)]);
        assert_eq!((r.x, r.y), (690.0, 495.0));
    }

    #[test]
    fn second_label_avoids_the_first() {
        let c = (700.0, 500.0);
        let mut p = Placer::new(SCREEN, 37.0, Some(c));
        let a = p.place(60.0, LABEL_H, &around_cursor(c, 60.0, LABEL_H));
        let b = p.place(60.0, LABEL_H, &around_cursor(c, 60.0, LABEL_H));
        assert_ne!(a, b);
        assert!(!a.overlaps(&b));
    }

    #[test]
    fn candidate_inside_clearance_is_skipped() {
        let c = (700.0, 500.0);
        let mut p = Placer::new(SCREEN, 37.0, Some(c));
        // 第一个候选正压在光标上，第二个在远处
        let r = p.place(40.0, LABEL_H, &[(690.0, 495.0), (100.0, 100.0)]);
        assert_eq!((r.x, r.y), (100.0, 100.0));
    }

    #[test]
    fn falls_back_to_clamped_first_candidate() {
        let mut p = Placer::new(SCREEN, 37.0, None);
        let r = p.place(80.0, LABEL_H, &[(1500.0, 5.0)]);
        assert_eq!((r.x, r.y), (1512.0 - 80.0, 37.0), "夹回屏幕内、安全区下方");
    }

    #[test]
    fn large_block_like_loupe_also_avoids_cursor() {
        let c = (700.0, 500.0);
        let mut p = Placer::new(SCREEN, 37.0, Some(c));
        let r = p.place(170.0, 190.0, &around_cursor(c, 170.0, 190.0));
        assert!(!r.touches_circle(c, CURSOR_CLEARANCE));
        assert!(r.within(SCREEN, 37.0));
    }

    #[test]
    fn fixed_labels_stay_put_under_the_cursor() {
        let c = (700.0, 500.0);
        let mut p = Placer::new(SCREEN, 37.0, Some(c));
        let r = p.place_fixed(60.0, LABEL_H, &[(690.0, 495.0), (100.0, 100.0)]);
        assert_eq!((r.x, r.y), (690.0, 495.0), "不因光标挪走");
    }

    #[test]
    fn width_estimate_counts_cjk_wider() {
        assert!(estimate_width("两线 52mm") > estimate_width("xx 52mm"));
    }
}
