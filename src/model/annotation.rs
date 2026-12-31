//! 屏幕标注的数据与几何：九种标注、命中测试、拖动时的约束、箭头形状。
//! 坐标是所在显示器内的逻辑点；只在本次运行有效，不存档。纯函数（单测）。

use crate::i18n::T;

/// 标注种类。面板上和数字键 1–9 的顺序见 `ALL`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Rect,
    Ellipse,
    Arrow,
    Line,
    Pen,
    Highlighter,
    Number,
    Text,
    /// 马赛克：拖出矩形，松开时按格取下面像素的平均色，画成不透明色块。
    Mosaic,
}

impl Kind {
    /// 顺序就是数字键 1–9。
    pub const ALL: [Kind; 9] = [
        Kind::Rect,
        Kind::Ellipse,
        Kind::Line,
        Kind::Arrow,
        Kind::Pen,
        Kind::Highlighter,
        Kind::Mosaic,
        Kind::Text,
        Kind::Number,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Rect => crate::tr!("矩形", "Rectangle"),
            Kind::Ellipse => crate::tr!("椭圆", "Ellipse"),
            Kind::Arrow => crate::tr!("箭头", "Arrow"),
            Kind::Line => crate::tr!("直线", "Line"),
            Kind::Pen => crate::tr!("画笔", "Pen"),
            Kind::Highlighter => crate::tr!("荧光笔", "Highlighter"),
            Kind::Number => crate::tr!("序号", "Number"),
            Kind::Text => crate::tr!("文字", "Text"),
            Kind::Mosaic => crate::tr!("马赛克", "Pixelate"),
        }
    }

    /// 面板、截图工具条上的图标（Lucide，见 `ui::icons`）。
    pub fn icon(self) -> &'static str {
        match self {
            Kind::Rect => "square",
            Kind::Ellipse => "circle",
            Kind::Arrow => "move-up-right",
            Kind::Line => "minus",
            Kind::Pen => "pencil",
            Kind::Highlighter => "highlighter",
            Kind::Number => "list-ordered",
            Kind::Text => "type",
            Kind::Mosaic => "grid-2x2",
        }
    }

    /// 拖出来的种类（矩形、椭圆、箭头、直线、画笔、荧光笔）；序号和文字是单击放下。
    pub fn dragged(self) -> bool {
        !matches!(self, Kind::Number | Kind::Text)
    }

    /// 两点定形（起点、终点），画笔类是一串点。
    fn two_point(self) -> bool {
        matches!(self, Kind::Rect | Kind::Ellipse | Kind::Arrow | Kind::Line | Kind::Mosaic)
    }
}

/// 马赛克每格的边长（逻辑点）：和主流截图工具的打码粒度相近（约 8–12 像素一格），小字也认不出来。
pub const MOSAIC_CELL: f32 = 8.0;
/// 一格里一个像素都读不到时用的颜色（中性灰）：宁可整块盖住，也不能露出下面的内容。
pub const MOSAIC_FALLBACK: u32 = 0x8E8E93;

/// 马赛克的色块：按行排的 `cols × rows` 个颜色（0xRRGGBB），铺满标注的矩形。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mosaic {
    pub cols: usize,
    pub rows: usize,
    pub colors: Vec<u32>,
}

/// 把 `rect`（逻辑点）按 `MOSAIC_CELL` 切格，每格取像素平均色。`sample(x, y)` 读整屏物理像素，读不到返回 None。
/// 每格最多取约 16 个点，整屏大小的马赛克也只要几毫秒。
pub fn mosaic(rect: (f32, f32, f32, f32), scale: f32, sample: impl Fn(usize, usize) -> Option<[u8; 3]>) -> Mosaic {
    let (x, y, w, h) = rect;
    let cols = (w / MOSAIC_CELL).ceil().max(1.0) as usize;
    let rows = (h / MOSAIC_CELL).ceil().max(1.0) as usize;
    let (cw, ch) = (w / cols as f32, h / rows as f32);
    let mut colors = Vec::with_capacity(cols * rows);
    for row in 0..rows {
        for col in 0..cols {
            let x0 = ((x + col as f32 * cw) * scale).max(0.0) as usize;
            let y0 = ((y + row as f32 * ch) * scale).max(0.0) as usize;
            let x1 = (((x + (col + 1) as f32 * cw) * scale).ceil() as usize).max(x0 + 1);
            let y1 = (((y + (row + 1) as f32 * ch) * scale).ceil() as usize).max(y0 + 1);
            let step = ((x1 - x0).max(y1 - y0) / 4).max(1);
            let (mut sum, mut n) = ([0u32; 3], 0u32);
            for py in (y0..y1).step_by(step) {
                for px in (x0..x1).step_by(step) {
                    if let Some(c) = sample(px, py) {
                        (0..3).for_each(|i| sum[i] += u32::from(c[i]));
                        n += 1;
                    }
                }
            }
            let avg = |c: usize| sum[c].checked_div(n);
            colors.push(match (avg(0), avg(1), avg(2)) {
                (Some(r), Some(g), Some(b)) => (r << 16) | (g << 8) | b,
                _ => MOSAIC_FALLBACK,
            });
        }
    }
    Mosaic { cols, rows, colors }
}

/// 面板上的颜色（sRGB，0xRRGGBB）：红、黄、绿、蓝、白、黑。
pub const COLORS: [u32; 6] = [0xFF3B30, 0xFFCC00, 0x34C759, 0x0A84FF, 0xFFFFFF, 0x1C1C1E];
/// 与 `COLORS` 一一对应。
pub const COLOR_NAMES: [T; 6] = [
    T::new("红", "Red"),
    T::new("黄", "Yellow"),
    T::new("绿", "Green"),
    T::new("蓝", "Blue"),
    T::new("白", "White"),
    T::new("黑", "Black"),
];
/// 三档粗细（逻辑点）。文字字号、序号大小也按档位变。
pub const WIDTHS: [f32; 3] = [2.0, 4.0, 6.0];
const TEXT_SIZES: [f32; 3] = [14.0, 18.0, 24.0];

/// 粗细档位对应的文字字号。
pub fn text_size_at(weight: usize) -> f32 {
    TEXT_SIZES[weight.min(2)]
}
const NUMBER_SIZES: [f32; 3] = [20.0, 26.0, 32.0];
/// 荧光笔比同档画笔粗这么多倍，半透明。
pub const HIGHLIGHT_SCALE: f32 = 4.0;
pub const HIGHLIGHT_ALPHA: f32 = 0.4;
/// 拖出来的标注小于这个（逻辑点）当作误触。
const MIN_DRAG: f32 = 2.0;
/// 透明度的下限和滚轮一格的变化量。
pub const OPACITY_MIN: f32 = 0.1;
pub const OPACITY_STEP: f32 = 0.05;
/// 矩形圆角的上限和滚轮一格的变化量（逻辑点）。
pub const RADIUS_MAX: f32 = 24.0;
pub const RADIUS_STEP: f32 = 2.0;
/// 离线条多近（逻辑点，再加半个线宽）算点中。
const HIT: f32 = 5.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Annotation {
    pub id: u64,
    pub display: String,
    pub kind: Kind,
    /// 两点定形的是起点、终点；画笔类是整条轨迹；序号、文字是左上角（序号是中心）。
    pub points: Vec<(f32, f32)>,
    pub color: u32,
    /// 粗细档位（0–2）。
    pub weight: usize,
    /// 不透明度（`OPACITY_MIN`–1）。马赛克不认：盖不严就露出下面的内容了。
    pub opacity: f32,
    /// 圆角半径（逻辑点），只有矩形用。
    pub radius: f32,
    pub text: String,
    /// 文字在三档字号下实际排出来的宽度（系统字体量的，见 `set_text`）；None 时按字数估。
    pub text_widths: Option<[f32; 3]>,
    pub number: u32,
    /// 截图模式里画的：只属于这一张截图，截完或放弃就清掉，不进主撤销历史。
    pub scratch: bool,
    /// 马赛克的色块：松开时取的；还没取（正在拖）时为 None，画成半透明灰底。
    pub mosaic: Option<Mosaic>,
}

impl Annotation {
    pub fn stroke(&self) -> f32 {
        let w = WIDTHS[self.weight.min(2)];
        if self.kind == Kind::Highlighter { w * HIGHLIGHT_SCALE } else { w }
    }

    pub fn text_size(&self) -> f32 {
        text_size_at(self.weight)
    }

    pub fn number_size(&self) -> f32 {
        NUMBER_SIZES[self.weight.min(2)]
    }

    /// 文字标注的外框（按字符估宽：中文一个字 1 个字号宽，ASCII 0.6 个）。
    /// 设文字，同时量好三档字号下的宽度（`measure(文字, 字号)`），改粗细时不用重量。
    pub fn set_text(&mut self, text: String, measure: impl Fn(&str, f32) -> Option<f32>) {
        let widths = TEXT_SIZES.map(|size| measure(&text, size));
        self.text_widths = widths.iter().all(Option::is_some).then(|| widths.map(Option::unwrap_or_default));
        self.text = text;
    }

    /// 文字框：宽是文字宽加左右各 6pt 内边距（和 scene::annotate 里的 px(6) 一致），高是 1.5 倍字号。
    pub fn text_box(&self) -> (f32, f32, f32, f32) {
        let size = self.text_size();
        let text_w = match self.text_widths {
            Some(widths) => widths[self.weight.min(2)],
            None => self.text.chars().map(|c| if c.is_ascii() { size * 0.6 } else { size }).sum::<f32>(),
        };
        let w = text_w.ceil() + 12.0;
        let (x, y) = self.points.first().copied().unwrap_or_default();
        (x, y, w, size * 1.5)
    }

    /// 两点定形的外接矩形。
    pub fn rect(&self) -> (f32, f32, f32, f32) {
        let (a, b) = (self.points[0], *self.points.last().unwrap_or(&self.points[0]));
        (a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs())
    }

    /// 整个标注的外框（选中时描虚线框用）。
    pub fn bounds(&self) -> (f32, f32, f32, f32) {
        match self.kind {
            Kind::Text => self.text_box(),
            Kind::Number => {
                let (c, r) = (self.points[0], self.number_size() / 2.0);
                (c.0 - r, c.1 - r, 2.0 * r, 2.0 * r)
            }
            Kind::Mosaic => self.rect(),
            _ => {
                let pad = self.stroke() / 2.0;
                let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                for &(x, y) in &self.points {
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                }
                (x0 - pad, y0 - pad, x1 - x0 + 2.0 * pad, y1 - y0 + 2.0 * pad)
            }
        }
    }

    /// `p` 有没有点中它：线条类看离线多近，矩形、椭圆只认边，序号、文字认整个外框。
    pub fn hit(&self, p: (f32, f32)) -> bool {
        let tol = HIT + self.stroke() / 2.0;
        match self.kind {
            Kind::Text | Kind::Number | Kind::Mosaic => inside(self.bounds(), p),
            Kind::Rect => {
                let (x, y, w, h) = self.rect();
                let outer = inside((x - tol, y - tol, w + 2.0 * tol, h + 2.0 * tol), p);
                let inner =
                    w > 2.0 * tol && h > 2.0 * tol && inside((x + tol, y + tol, w - 2.0 * tol, h - 2.0 * tol), p);
                outer && !inner
            }
            Kind::Ellipse => {
                let (x, y, w, h) = self.rect();
                let (cx, cy, rx, ry) = (x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0);
                if rx < 0.5 || ry < 0.5 {
                    return segment_distance(p, (x, y), (x + w, y + h)) <= tol;
                }
                // 按到中心的方向算椭圆上的点，比较半径方向的距离（近似，够用来点选）
                let (dx, dy) = (p.0 - cx, p.1 - cy);
                let angle = (dy / ry).atan2(dx / rx);
                let on = (cx + rx * angle.cos(), cy + ry * angle.sin());
                (p.0 - on.0).hypot(p.1 - on.1) <= tol
            }
            _ => {
                self.points.windows(2).any(|w| segment_distance(p, w[0], w[1]) <= tol)
                    || (self.points.len() == 1 && (p.0 - self.points[0].0).hypot(p.1 - self.points[0].1) <= tol)
            }
        }
    }

    /// 矩形的轮廓：没有圆角时是四个角，有时每个角用一小段弧。半径不超过短边的一半。
    pub fn outline(&self) -> Vec<(f32, f32)> {
        const ARC: usize = 8;
        let (x, y, w, h) = self.rect();
        let r = self.radius.min(w / 2.0).min(h / 2.0);
        if r < 0.5 {
            return vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
        }
        // 左上、右上、右下、左下四个圆心，各转 90°
        let centers = [(x + r, y + r), (x + w - r, y + r), (x + w - r, y + h - r), (x + r, y + h - r)];
        centers
            .into_iter()
            .enumerate()
            .flat_map(|(i, c)| {
                (0..=ARC).map(move |k| {
                    let t = (2.0 + i as f32 + k as f32 / ARC as f32) * std::f32::consts::FRAC_PI_2;
                    (c.0 + r * t.cos(), c.1 + r * t.sin())
                })
            })
            .collect()
    }

    pub fn translate(&mut self, d: (f32, f32)) {
        for p in &mut self.points {
            *p = (p.0 + d.0, p.1 + d.1);
        }
    }

    /// 拖完了要不要留下：太小的当作误触。
    pub fn worth_keeping(&self) -> bool {
        if !self.kind.dragged() {
            return true;
        }
        let (_, _, w, h) = self.bounds();
        let span = w.max(h) - self.stroke();
        self.points.len() >= 2 && span >= MIN_DRAG
    }
}

fn inside(r: (f32, f32, f32, f32), p: (f32, f32)) -> bool {
    p.0 >= r.0 && p.0 <= r.0 + r.2 && p.1 >= r.1 && p.1 <= r.1 + r.3
}

/// 点到线段的距离。
pub fn segment_distance(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0) };
    (p.0 - (a.0 + t * dx)).hypot(p.1 - (a.1 + t * dy))
}

/// 拖动中的终点按 ⇧ 约束：矩形、椭圆取正方形；箭头、直线锁到 45° 的倍数。
pub fn constrain(kind: Kind, start: (f32, f32), to: (f32, f32), shift: bool) -> (f32, f32) {
    if !shift || !kind.two_point() {
        return to;
    }
    let (dx, dy) = (to.0 - start.0, to.1 - start.1);
    match kind {
        Kind::Rect | Kind::Ellipse => {
            let side = dx.abs().max(dy.abs());
            (start.0 + side.copysign(dx), start.1 + side.copysign(dy))
        }
        _ => {
            let len = dx.hypot(dy);
            let step = std::f32::consts::FRAC_PI_4;
            let angle = (dy.atan2(dx) / step).round() * step;
            (start.0 + len * angle.cos(), start.1 + len * angle.sin())
        }
    }
}

/// 箭头头部的三角形：尖在终点，两翼往回 `len`，张角 ±25°。头长随线宽变，线太短时按线长缩小。
pub fn arrow_head(from: (f32, f32), to: (f32, f32), width: f32) -> [(f32, f32); 3] {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let total = dx.hypot(dy).max(0.001);
    let len = (width * 3.0 + 6.0).min(total * 0.6);
    let (ux, uy) = (dx / total, dy / total);
    let spread = 25f32.to_radians();
    let wing = |sign: f32| {
        let (c, s) = (spread.cos(), sign * spread.sin());
        let (rx, ry) = (ux * c - uy * s, ux * s + uy * c);
        (to.0 - rx * len, to.1 - ry * len)
    };
    [to, wing(1.0), wing(-1.0)]
}

/// 箭头线身画到头部的底边为止，否则粗线的平头会从尖上戳出来。
pub fn arrow_shaft_end(from: (f32, f32), to: (f32, f32), width: f32) -> (f32, f32) {
    let head = arrow_head(from, to, width);
    ((head[1].0 + head[2].0) / 2.0, (head[1].1 + head[2].1) / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ann(kind: Kind, points: Vec<(f32, f32)>) -> Annotation {
        Annotation {
            text_widths: None,
            id: 1,
            display: "d".into(),
            kind,
            points,
            color: COLORS[0],
            opacity: 1.0,
            radius: 0.0,
            weight: 0,
            text: String::new(),
            number: 1,
            scratch: false,
            mosaic: None,
        }
    }

    #[test]
    fn line_and_pen_hit_near_the_stroke() {
        let line = ann(Kind::Line, vec![(0.0, 0.0), (100.0, 0.0)]);
        assert!(line.hit((50.0, 5.0)), "线旁 5pt");
        assert!(!line.hit((50.0, 10.0)), "太远");
        assert!(!line.hit((120.0, 0.0)), "超出端点");
        let pen = ann(Kind::Pen, vec![(0.0, 0.0), (10.0, 10.0), (20.0, 0.0)]);
        assert!(pen.hit((10.0, 8.0)));
        assert!(!pen.hit((10.0, -8.0)));
    }

    #[test]
    fn rect_hits_only_its_outline() {
        let r = ann(Kind::Rect, vec![(100.0, 100.0), (200.0, 160.0)]);
        assert!(r.hit((100.0, 130.0)), "左边");
        assert!(r.hit((203.0, 160.0)), "右下角外侧");
        assert!(!r.hit((150.0, 130.0)), "框里面能画新标注");
        assert!(!r.hit((90.0, 130.0)));
    }

    #[test]
    fn ellipse_hits_its_outline() {
        let e = ann(Kind::Ellipse, vec![(0.0, 0.0), (200.0, 100.0)]);
        assert!(e.hit((100.0, 1.0)), "上顶点");
        assert!(e.hit((199.0, 50.0)), "右顶点");
        assert!(!e.hit((100.0, 50.0)), "中心");
        assert!(!e.hit((5.0, 5.0)), "外接矩形的角不在椭圆上");
    }

    #[test]
    fn text_and_number_hit_their_box() {
        let mut t = ann(Kind::Text, vec![(10.0, 10.0)]);
        t.text = "对齐".into();
        let (_, _, w, h) = t.text_box();
        assert_eq!((w, h), (14.0 * 2.0 + 12.0, 21.0));
        assert!(t.hit((20.0, 20.0)));
        assert!(!t.hit((60.0, 20.0)));
        // 量过宽度就按量的来，按当前粗细取那一档
        t.set_text("Wide WWW".into(), |text, size| Some(text.len() as f32 * size * 0.9));
        assert_eq!(t.text_box().2, (8.0_f32 * 14.0 * 0.9).ceil() + 12.0);
        t.weight = 2;
        assert_eq!(t.text_box().2, (8.0_f32 * 24.0 * 0.9).ceil() + 12.0);
        // 量不出来（某一档失败）就退回按字数估
        t.set_text("ab".into(), |_, size| (size < 20.0).then_some(1.0));
        assert_eq!(t.text_box().2, (2.0_f32 * 24.0 * 0.6).ceil() + 12.0);
        let n = ann(Kind::Number, vec![(50.0, 50.0)]);
        assert!(n.hit((58.0, 50.0)), "半径 10 以内");
        assert!(!n.hit((62.0, 50.0)));
    }

    #[test]
    fn shift_constrains_square_and_45_degrees() {
        assert_eq!(constrain(Kind::Rect, (0.0, 0.0), (30.0, -10.0), true), (30.0, -30.0));
        assert_eq!(constrain(Kind::Rect, (0.0, 0.0), (30.0, -10.0), false), (30.0, -10.0));
        let (x, y) = constrain(Kind::Arrow, (0.0, 0.0), (100.0, 10.0), true);
        assert!((x - 100.498).abs() < 0.01 && y.abs() < 0.001, "接近水平就锁水平：{x},{y}");
        let (x, y) = constrain(Kind::Line, (0.0, 0.0), (50.0, 45.0), true);
        assert!((x - y).abs() < 0.001, "接近 45° 就锁 45°");
        assert_eq!(constrain(Kind::Pen, (0.0, 0.0), (5.0, 3.0), true), (5.0, 3.0), "画笔不约束");
    }

    #[test]
    fn arrow_head_points_at_the_end() {
        let head = arrow_head((0.0, 0.0), (100.0, 0.0), 2.0);
        assert_eq!(head[0], (100.0, 0.0));
        assert!(head[1].0 < 100.0 && head[2].0 < 100.0, "两翼在尖的后面");
        assert!((head[1].1 + head[2].1).abs() < 0.001, "两翼上下对称");
        let end = arrow_shaft_end((0.0, 0.0), (100.0, 0.0), 2.0);
        assert!(end.0 < 100.0 && end.0 > 80.0);
        // 很短的箭头：头按线长缩小，不翻到起点后面
        let short = arrow_head((0.0, 0.0), (5.0, 0.0), 6.0);
        assert!(short[1].0 >= 0.0);
    }

    #[test]
    fn tiny_drags_are_dropped() {
        assert!(!ann(Kind::Rect, vec![(0.0, 0.0), (1.0, 1.0)]).worth_keeping());
        assert!(ann(Kind::Rect, vec![(0.0, 0.0), (10.0, 1.0)]).worth_keeping());
        assert!(!ann(Kind::Pen, vec![(0.0, 0.0)]).worth_keeping(), "只按了一下");
        assert!(ann(Kind::Number, vec![(0.0, 0.0)]).worth_keeping(), "序号单击就放");
    }

    #[test]
    fn highlighter_is_thicker() {
        let mut h = ann(Kind::Highlighter, vec![(0.0, 0.0), (10.0, 0.0)]);
        h.weight = 1;
        assert_eq!(h.stroke(), 16.0);
        assert!(h.hit((5.0, 12.0)), "粗线的命中范围跟着变宽");
    }

    #[test]
    fn mosaic_averages_each_cell_and_covers_unreadable_ones() {
        // 左半边黑、右半边白的 32×16 物理像素（@2x：16×8pt），切成 2×1 格
        let sample =
            |x: usize, y: usize| (y < 16 && x < 32).then_some(if x < 16 { [0, 0, 0] } else { [255, 255, 255] });
        let m = mosaic((0.0, 0.0, 16.0, 8.0), 2.0, sample);
        assert_eq!((m.cols, m.rows), (2, 1));
        assert_eq!(m.colors, vec![0x000000, 0xFFFFFF]);
        let outside = mosaic((100.0, 100.0, 4.0, 4.0), 2.0, sample);
        assert_eq!(outside.colors, vec![MOSAIC_FALLBACK], "读不到像素也要盖住");
        let tall = mosaic((0.0, 0.0, 10.0, 30.0), 1.0, |_, _| Some([10, 20, 30]));
        assert_eq!((tall.cols, tall.rows), (2, 4));
        assert!(tall.colors.iter().all(|&c| c == 0x0A141E));
    }

    #[test]
    fn mosaic_is_hit_anywhere_inside() {
        let mut m = ann(Kind::Mosaic, vec![(10.0, 10.0), (50.0, 40.0)]);
        m.mosaic = Some(Mosaic::default());
        assert!(m.hit((30.0, 25.0)));
        assert!(!m.hit((60.0, 25.0)));
        assert_eq!(m.bounds(), (10.0, 10.0, 40.0, 30.0));
    }

    #[test]
    fn rounded_outline_stays_inside_the_rect_and_clamps_the_radius() {
        let mut a = ann(Kind::Rect, vec![(10.0, 10.0), (110.0, 50.0)]);
        assert_eq!(a.outline(), [(10.0, 10.0), (110.0, 10.0), (110.0, 50.0), (10.0, 50.0)]);
        for radius in [8.0, 500.0] {
            a.radius = radius;
            let points = a.outline();
            assert!(points.len() > 8);
            assert!(
                points.iter().all(|p| (9.99..=110.01).contains(&p.0) && (9.99..=50.01).contains(&p.1)),
                "圆角 {radius} 画到了矩形外"
            );
            assert!(points.iter().any(|p| (p.1 - 10.0).abs() < 0.01), "碰得到上边");
        }
    }
}
