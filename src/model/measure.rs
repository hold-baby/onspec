//! 测距的纯逻辑：单位换算与格式化、长度缩放系数、智能测距的跨度合并、框选矩形归一化、两个框的间距。
//! 不碰界面框架与 AppKit。

use serde::{Deserialize, Serialize};

/// 标签显示的长度单位。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    /// 逻辑点，界面开发里的「像素」。
    #[default]
    Pt,
    /// 物理像素（Retina 上是 pt 的 2 倍）。
    Px,
    /// 现实世界长度，按显示器上报的物理尺寸换算；≥100mm 时显示为 cm。
    Mm,
}

impl Unit {
    pub fn next(self) -> Self {
        match self {
            Unit::Pt => Unit::Px,
            Unit::Px => Unit::Mm,
            Unit::Mm => Unit::Pt,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Unit::Pt => "pt",
            Unit::Px => "px",
            Unit::Mm => "mm",
        }
    }
}

/// 长度缩放系数：被测内容是缩放后显示的（浏览器 75%、缩小的模拟器、@2x 设计稿），
/// pt / px 标签按它换回内容自己的尺寸。mm 是屏幕上的物理长度，不换算。
/// 存档里写成字符串：`"75%"`、`"@2x"`、`"2x"`、`"1.5×"`；纯数字有歧义（0.75 是 75% 还是乘 0.75？），不认。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum LengthScale {
    /// 内容按百分比显示：标签 = 屏幕长度 ÷ 百分比。
    Percent(f32),
    /// 设计稿倍率：标签 = 屏幕长度 × 倍率。
    Times(f32),
}

impl Default for LengthScale {
    fn default() -> Self {
        LengthScale::Times(1.0)
    }
}

/// 换算后的系数超出这个范围多半是手误（比如把 75% 写成 0.75%），不认。
const SCALE_RANGE: std::ops::RangeInclusive<f32> = 0.05..=20.0;

impl LengthScale {
    /// 右键单位按钮 / `⌃⌥⇧U` 循环的预设。
    pub(crate) const PRESETS: [LengthScale; 5] = [
        LengthScale::Times(1.0),
        LengthScale::Times(2.0),
        LengthScale::Times(3.0),
        LengthScale::Percent(75.0),
        LengthScale::Percent(50.0),
    ];

    /// 屏幕上 1pt 对应内容的多少 pt。
    pub fn factor(self) -> f32 {
        match self {
            LengthScale::Percent(p) => 100.0 / p,
            LengthScale::Times(t) => t,
        }
    }

    pub fn is_identity(self) -> bool {
        self.factor() == 1.0
    }

    /// 下一个预设；手改的自定义值之后回到不缩放。
    pub fn next(self) -> Self {
        let all = Self::PRESETS;
        let i = all.iter().position(|s| *s == self || (s.is_identity() && self.is_identity())).unwrap_or(all.len() - 1);
        all[(i + 1) % all.len()]
    }

    pub fn label(self) -> String {
        if self.is_identity() { crate::tr!("不缩放", "None").into() } else { String::from(self) }
    }

    /// 宽松解析：忽略空格和大小写，`x` / `×` 都认，`@` 可有可无。
    pub fn parse(text: &str) -> Option<Self> {
        let t = text.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase();
        let number = |s: &str| s.parse::<f32>().ok().filter(|v| v.is_finite() && *v > 0.0);
        let scale = if let Some(p) = t.strip_suffix('%') {
            LengthScale::Percent(number(p)?)
        } else {
            let t = t.strip_prefix('@').unwrap_or(&t);
            let t = t.strip_suffix('x').or_else(|| t.strip_suffix('×'))?;
            LengthScale::Times(number(t)?)
        };
        SCALE_RANGE.contains(&scale.factor()).then_some(scale)
    }
}

impl TryFrom<String> for LengthScale {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        LengthScale::parse(&text)
            .ok_or_else(|| crate::trf!("看不懂的缩放系数：{text}", "Unrecognized length scale: {text}"))
    }
}

impl From<LengthScale> for String {
    fn from(s: LengthScale) -> String {
        match s {
            LengthScale::Percent(p) => format!("{}%", decimals(p, 2)),
            LengthScale::Times(t) => format!("@{}x", decimals(t, 2)),
        }
    }
}

/// 一块显示器的换算参数。`mm_per_pt` 来自显示器上报的物理尺寸，报 0 的显示器为 None；
/// `factor` 是长度缩放系数（见 `LengthScale`），只作用于 pt / px。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub scale: f32,
    pub mm_per_pt: Option<f32>,
    pub factor: f32,
}

impl Metrics {
    /// 把逻辑点长度按单位格式化，带单位后缀。mm 不可用时回退为 pt。
    pub fn length(&self, unit: Unit, pt: f32) -> String {
        match (unit, self.mm_per_pt) {
            (Unit::Px, _) => format!("{}px", (pt * self.factor * self.scale).round() as i64),
            (Unit::Mm, Some(k)) => {
                let mm = pt * k;
                if mm.abs() >= 100.0 {
                    format!("{}cm", decimals(mm / 10.0, 1))
                } else {
                    format!("{}mm", decimals(mm, 1))
                }
            }
            (Unit::Pt, _) | (Unit::Mm, None) => format!("{}pt", decimals(pt * self.factor, 1)),
        }
    }

    /// 选了 mm 但这块屏不知道物理尺寸。
    pub fn mm_unavailable(&self, unit: Unit) -> bool {
        unit == Unit::Mm && self.mm_per_pt.is_none()
    }
}

/// 最多保留 `places` 位小数，去掉末尾的 0：24.0 → "24"，4.80 → "4.8"。
fn decimals(v: f32, places: usize) -> String {
    let s = format!("{v:.places$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_owned() } else { s }
}

/// 一个方向上的测量范围（逻辑点）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub start: f32,
    pub end: f32,
}

impl Span {
    pub fn len(&self) -> f32 {
        self.end - self.start
    }
}

/// 智能测距：从光标 `at` 出发，向两侧各取最近的终点。终点候选是像素边缘（`pixel_lo` / `pixel_hi`，
/// 没扫到为 None）和参考线位置 `stops`，最远到屏幕边 `0..limit`。
pub fn span(at: f32, limit: f32, pixel_lo: Option<f32>, pixel_hi: Option<f32>, stops: &[f32]) -> Span {
    let lo = stops.iter().copied().filter(|&s| s <= at).chain(pixel_lo).fold(0.0, f32::max);
    let hi = stops.iter().copied().filter(|&s| s > at).chain(pixel_hi).fold(limit, f32::min);
    Span { start: lo, end: hi }
}

/// 拖动的起点终点 → (x, y, 宽, 高)，反向拖也得到正的宽高。
pub fn normalize(a: (f32, f32), b: (f32, f32)) -> (f32, f32, f32, f32) {
    let (x0, x1) = if a.0 <= b.0 { (a.0, b.0) } else { (b.0, a.0) };
    let (y0, y1) = if a.1 <= b.1 { (a.1, b.1) } else { (b.1, a.1) };
    (x0, y0, x1 - x0, y1 - y0)
}

/// 屏内矩形 (x, y, w, h)，逻辑点。
pub type Rect = (f32, f32, f32, f32);

/// 两个框之间的一段间距：`along_x` 为真时是横向尺寸线（`span` 是 x 范围，画在高度 `at`），否则是纵向。
/// `extension` 是框 a 那一端的引线（垂直于尺寸线：所在位置、覆盖范围）：两个框斜着错开时尺寸线画在
/// 目标框的中线上，够不着 a，要补一段引线连到 a 的边。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gap {
    pub along_x: bool,
    pub span: Span,
    pub at: f32,
    pub extension: Option<(f32, Span)>,
}

/// 选中的框 `a` 到目标 `b` 的间距（参照 Figma / PixelSnap 的「选中一个、悬停另一个」）：
/// - 某个方向上两框分开：这个方向量两框之间的空隙；
/// - 两框相交、且某个方向上一个包住另一个：这个方向量里面那个到外面那个两侧的内边距；
/// - 只是部分重叠的方向不量，紧贴（长度 0）的不量。
///
/// 尺寸线画在两框在另一方向上重叠部分的中线；那个方向也分开时画在 b 的中线，并给 a 那端补引线。
pub fn gaps(a: Rect, b: Rect) -> Vec<Gap> {
    let ax = (a.0, a.0 + a.2);
    let ay = (a.1, a.1 + a.3);
    let bx = (b.0, b.0 + b.2);
    let by = (b.1, b.1 + b.3);
    let apart = |p: (f32, f32), q: (f32, f32)| p.1 <= q.0 || q.1 <= p.0;
    let contains = |o: (f32, f32), i: (f32, f32)| o.0 <= i.0 && i.1 <= o.1;
    let intersect = !apart(ax, bx) && !apart(ay, by);
    let mut out = Vec::new();
    for along_x in [true, false] {
        let (pa, pb, ca, cb) = if along_x { (ax, bx, ay, by) } else { (ay, by, ax, bx) };
        let (at, lead) = if apart(ca, cb) {
            let at = (cb.0 + cb.1) / 2.0;
            // a 在另一方向上离 b 中线较近的那条边
            let near = if at < ca.0 { ca.0 } else { ca.1 };
            (at, Some(Span { start: near.min(at), end: near.max(at) }))
        } else {
            ((ca.0.max(cb.0) + ca.1.min(cb.1)) / 2.0, None)
        };
        let mut push = |start: f32, end: f32, a_end: Option<f32>| {
            if end - start > 0.0 {
                let extension = a_end.zip(lead);
                out.push(Gap { along_x, span: Span { start, end }, at, extension });
            }
        };
        if pa.1 <= pb.0 {
            push(pa.1, pb.0, Some(pa.1));
        } else if pb.1 <= pa.0 {
            push(pb.1, pa.0, Some(pa.0));
        } else if intersect && (contains(pa, pb) || contains(pb, pa)) {
            push(pa.0.min(pb.0), pa.0.max(pb.0), None);
            push(pa.1.min(pb.1), pa.1.max(pb.1), None);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const RETINA_MBP: Metrics = Metrics { scale: 2.0, mm_per_pt: Some(0.1992), factor: 1.0 };

    #[test]
    fn formats_each_unit() {
        assert_eq!(RETINA_MBP.length(Unit::Pt, 24.0), "24pt");
        assert_eq!(RETINA_MBP.length(Unit::Pt, 24.5), "24.5pt");
        assert_eq!(RETINA_MBP.length(Unit::Px, 24.5), "49px");
        assert_eq!(RETINA_MBP.length(Unit::Mm, 100.0), "19.9mm");
        assert_eq!(RETINA_MBP.length(Unit::Mm, 1000.0), "19.9cm", "≥100mm 换成 cm");
    }

    #[test]
    fn mm_falls_back_to_pt_without_physical_size() {
        let unknown = Metrics { scale: 1.0, mm_per_pt: None, factor: 1.0 };
        assert_eq!(unknown.length(Unit::Mm, 24.0), "24pt");
        assert!(unknown.mm_unavailable(Unit::Mm));
        assert!(!RETINA_MBP.mm_unavailable(Unit::Mm));
        assert!(!unknown.mm_unavailable(Unit::Pt));
    }

    #[test]
    fn unit_cycles_through_all() {
        assert_eq!(Unit::Pt.next().next().next(), Unit::Pt);
        assert_eq!(serde_json::to_string(&Unit::Mm).unwrap(), "\"mm\"");
    }

    #[test]
    fn span_takes_nearest_stop_on_each_side() {
        // 像素边缘在 100 与 300，参考线在 150 与 260：两侧都取更近的参考线
        let s = span(200.0, 1000.0, Some(100.0), Some(300.0), &[150.0, 260.0, 500.0]);
        assert_eq!(s, Span { start: 150.0, end: 260.0 });
        assert_eq!(s.len(), 110.0);
        // 什么都没扫到时到屏幕边
        assert_eq!(span(200.0, 1000.0, None, None, &[]), Span { start: 0.0, end: 1000.0 });
        // 只有像素边缘
        assert_eq!(span(200.0, 1000.0, Some(120.0), None, &[]), Span { start: 120.0, end: 1000.0 });
        assert_eq!(span(200.0, 1000.0, None, Some(300.0), &[]), Span { start: 0.0, end: 300.0 });
    }

    #[test]
    fn normalize_handles_reverse_drag() {
        assert_eq!(normalize((10.0, 20.0), (40.0, 80.0)), (10.0, 20.0, 30.0, 60.0));
        assert_eq!(normalize((40.0, 80.0), (10.0, 20.0)), (10.0, 20.0, 30.0, 60.0));
        assert_eq!(normalize((40.0, 20.0), (10.0, 80.0)), (10.0, 20.0, 30.0, 60.0));
    }

    #[test]
    fn length_scale_converts_pt_and_px_but_not_mm() {
        let browser = Metrics { factor: LengthScale::Percent(75.0).factor(), ..RETINA_MBP };
        assert_eq!(browser.length(Unit::Pt, 75.0), "100pt", "75% 缩放下屏幕上 75pt 是内容的 100pt");
        assert_eq!(browser.length(Unit::Px, 75.0), "200px");
        assert_eq!(browser.length(Unit::Mm, 100.0), "19.9mm", "mm 是屏幕上的物理长度，不换算");
        let design = Metrics { factor: LengthScale::Times(2.0).factor(), ..RETINA_MBP };
        assert_eq!(design.length(Unit::Pt, 24.5), "49pt");
    }

    #[test]
    fn length_scale_parses_leniently() {
        assert_eq!(LengthScale::parse("75%"), Some(LengthScale::Percent(75.0)));
        assert_eq!(LengthScale::parse(" 87.5 % "), Some(LengthScale::Percent(87.5)));
        assert_eq!(LengthScale::parse("@2x"), Some(LengthScale::Times(2.0)));
        assert_eq!(LengthScale::parse("3X"), Some(LengthScale::Times(3.0)));
        assert_eq!(LengthScale::parse("1.5×"), Some(LengthScale::Times(1.5)));
        for bad in ["0.75", "2", "", "x", "abc%", "-50%", "0x", "0.1%", "@100x"] {
            assert_eq!(LengthScale::parse(bad), None, "{bad:?} 应当不认");
        }
    }

    #[test]
    fn length_scale_round_trips_and_cycles() {
        for s in [LengthScale::Percent(75.0), LengthScale::Times(2.0), LengthScale::Percent(87.5)] {
            let json = serde_json::to_string(&s).unwrap();
            assert_eq!(serde_json::from_str::<LengthScale>(&json).unwrap(), s, "{json}");
        }
        assert_eq!(serde_json::to_string(&LengthScale::Percent(75.0)).unwrap(), "\"75%\"");
        assert!(serde_json::from_str::<LengthScale>("0.75").is_err());
        let mut s = LengthScale::default();
        let mut seen = Vec::new();
        for _ in 0..5 {
            seen.push(s);
            s = s.next();
        }
        assert_eq!(s, LengthScale::default(), "预设转一圈回到不缩放");
        assert!(seen.contains(&LengthScale::Percent(75.0)) && seen.contains(&LengthScale::Times(2.0)));
        assert_eq!(LengthScale::Percent(80.0).next(), LengthScale::default(), "自定义值之后回到不缩放");
        assert_eq!(LengthScale::Percent(100.0).next(), LengthScale::Times(2.0), "手写的 100% 也算不缩放，下一档是 @2x");
        assert_eq!(LengthScale::Percent(100.0).label(), "不缩放");
        assert_eq!(LengthScale::Times(2.0).label(), "@2x");
    }

    fn gap(along_x: bool, start: f32, end: f32, at: f32) -> Gap {
        Gap { along_x, span: Span { start, end }, at, extension: None }
    }

    #[test]
    fn gaps_side_by_side_measure_the_space_between() {
        // a 在左，b 在右，竖直方向部分重叠：只量横向空隙，尺寸线在重叠部分的中线
        let a = (0.0, 0.0, 100.0, 40.0);
        let b = (130.0, 20.0, 50.0, 40.0);
        assert_eq!(gaps(a, b), vec![gap(true, 100.0, 130.0, 30.0)]);
        assert_eq!(gaps(b, a), vec![gap(true, 100.0, 130.0, 30.0)], "反过来选中 b：同一段空隙");
        let below = (10.0, 70.0, 50.0, 10.0);
        assert_eq!(gaps(a, below), vec![gap(false, 40.0, 70.0, 35.0)], "上下排列");
    }

    #[test]
    fn gaps_nested_measure_padding_on_four_sides() {
        let outer = (0.0, 0.0, 100.0, 60.0);
        let inner = (16.0, 12.0, 60.0, 30.0);
        let expected = vec![
            gap(true, 0.0, 16.0, 27.0),
            gap(true, 76.0, 100.0, 27.0),
            gap(false, 0.0, 12.0, 46.0),
            gap(false, 42.0, 60.0, 46.0),
        ];
        assert_eq!(gaps(outer, inner), expected);
        assert_eq!(gaps(inner, outer), expected, "选中里面的框、悬停外面的也一样");
        assert_eq!(gaps(outer, (0.0, 12.0, 60.0, 30.0)).len(), 3, "贴边的一侧（内边距 0）不画");
    }

    #[test]
    fn gaps_skip_partial_overlap_and_touching() {
        assert!(gaps((0.0, 0.0, 50.0, 50.0), (30.0, 30.0, 50.0, 50.0)).is_empty(), "交叉、哪个方向都不是包含");
        assert!(gaps((0.0, 0.0, 50.0, 50.0), (50.0, 0.0, 50.0, 50.0)).is_empty(), "紧贴，空隙 0");
    }

    #[test]
    fn gaps_diagonal_get_extension_lines_to_a() {
        // a 左上、b 右下，两个方向都分开：尺寸线在 b 的中线上，a 那端补引线
        let a = (0.0, 0.0, 40.0, 20.0);
        let b = (100.0, 50.0, 20.0, 10.0);
        let x = Gap {
            along_x: true,
            span: Span { start: 40.0, end: 100.0 },
            at: 55.0,
            extension: Some((40.0, Span { start: 20.0, end: 55.0 })),
        };
        let y = Gap {
            along_x: false,
            span: Span { start: 20.0, end: 50.0 },
            at: 110.0,
            extension: Some((20.0, Span { start: 40.0, end: 110.0 })),
        };
        assert_eq!(gaps(a, b), vec![x, y]);
        // b 在 a 的左上：引线从 a 的上边 / 左边往外接
        let g = gaps(b, a);
        assert_eq!(g[0].extension, Some((100.0, Span { start: 10.0, end: 50.0 })));
        assert_eq!(g[1].extension, Some((50.0, Span { start: 20.0, end: 100.0 })));
    }
}
