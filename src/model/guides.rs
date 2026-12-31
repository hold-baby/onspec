//! 参考线模型：增删、移动、命中测试、相邻间距。纯数据，不碰界面框架与 AppKit。

use serde::{Deserialize, Serialize};

use crate::i18n::T;

/// 参考线可选的颜色（sRGB，0xRRGGBB），第一个是默认。蓝、绿、橙、青不能放进来：
/// 它们在屏幕上已经表示选中、吸附和对齐、没对齐、测量。
pub const GUIDE_COLORS: [u32; 5] = [0xFF2D55, 0xFFCC00, 0xBF5AF2, 0xFFFFFF, 0x1C1C1E];
/// 与 `GUIDE_COLORS` 一一对应。
pub const GUIDE_COLOR_NAMES: [T; 5] =
    [T::new("红", "Red"), T::new("黄", "Yellow"), T::new("紫", "Purple"), T::new("白", "White"), T::new("黑", "Black")];

/// 参考线方向。竖线的位置是 x，横线的位置是 y。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Axis {
    #[serde(rename = "x")]
    Vertical,
    #[serde(rename = "y")]
    Horizontal,
}

impl Axis {
    pub fn flip(self) -> Self {
        match self {
            Axis::Vertical => Axis::Horizontal,
            Axis::Horizontal => Axis::Vertical,
        }
    }

    /// 取点在本方向上的坐标：竖线取 x，横线取 y。
    pub fn coord(self, point: (f32, f32)) -> f32 {
        match self {
            Axis::Vertical => point.0,
            Axis::Horizontal => point.1,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Axis::Vertical => "x",
            Axis::Horizontal => "y",
        }
    }
}

pub type GuideId = u64;

/// 距离标在光标下方（横线是右边）这么远：不被光标挡住，也不压在正量的边上。
pub const LABEL_OFFSET: f32 = 18.0;

/// 一条参考线。`pos` 是所在显示器内的逻辑点坐标（左上为原点），表示一条像素边界。
#[derive(Clone, Debug, PartialEq)]
pub struct Guide {
    pub id: GuideId,
    pub display: String,
    pub axis: Axis,
    pub pos: f32,
    /// 贴在某个窗口上：窗口移动时跟着平移（见 `ruler::window_track`）。
    pub anchor: Option<Anchor>,
    /// 绑定的窗口最小化、切到别的桌面、或移出所有显示器时暂时不画、不参与命中和吸附。
    pub hidden: bool,
    /// 这条线到下一条（右边 / 下边那条）的距离标在线上哪个位置：竖线是 y，横线是 x。
    /// 点击放的线标在点击处；None 是没点过的（旧存档、按数值放的），标在屏幕边上。
    pub gap_at: Option<f32>,
}

/// 相邻两条平行线之间的一段距离。`id` 是位置较小的那条，标在哪记在它的 `gap_at` 里。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuideGap {
    pub id: GuideId,
    pub next: GuideId,
    pub from: f32,
    pub to: f32,
    pub at: Option<f32>,
}

/// 参考线和窗口的绑定。
#[derive(Clone, Debug, PartialEq)]
pub struct Anchor {
    /// WindowServer 窗口号；0 表示刚从存档或方案读出、还没找回窗口（窗口号重启后会变）。
    pub window: u32,
    /// 所属应用名和窗口标题，只用来在重启后找回窗口。
    pub app: String,
    pub title: String,
    /// 线到窗口左边（竖线）或上边（横线）的距离，逻辑点。
    pub offset: f32,
    /// 跟随逻辑最后一次写入的 (显示器, 位置)。线的当前值和它不同，说明被拖动、微调、撤销过，
    /// 要按新位置重算 `offset`，而不是把线拽回去。
    pub synced: Option<(String, f32)>,
}

/// 绑定的持久化格式：窗口号重启后会变，只存找回窗口用的应用名、标题和偏移。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedAnchor {
    pub app: String,
    #[serde(default)]
    pub title: String,
    pub offset: f32,
}

/// 持久化格式，不带运行期 id。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedGuide {
    pub display: String,
    pub axis: Axis,
    pub pos: f32,
    /// 新字段：旧存档没有它；写坏了只丢绑定，线本身保留。
    #[serde(default, deserialize_with = "crate::model::store::lenient", skip_serializing_if = "Option::is_none")]
    pub window: Option<SavedAnchor>,
    /// 见 `Guide::gap_at`。旧存档没有它；写坏了只丢这一项。
    #[serde(default, deserialize_with = "crate::model::store::lenient", skip_serializing_if = "Option::is_none")]
    pub gap_at: Option<f32>,
}

#[derive(Clone, Default)]
pub struct Guides {
    items: Vec<Guide>,
    next_id: GuideId,
}

/// 把逻辑点坐标对齐到物理像素边界（Retina 下是 0.5pt 的整数倍）。
pub fn quantize(value: f32, scale: f32) -> f32 {
    (value * scale).round() / scale
}

impl Guides {
    pub fn from_saved(saved: Vec<SavedGuide>) -> Self {
        let mut guides = Self::default();
        for g in saved {
            let id = guides.push(&g.display, g.axis, g.pos);
            let Some(guide) = guides.get_mut(id) else { continue };
            guide.gap_at = g.gap_at;
            guide.anchor = g.window.map(|a| Anchor {
                window: 0,
                app: a.app,
                title: a.title,
                offset: a.offset,
                synced: Some((g.display, g.pos)),
            });
        }
        guides
    }

    pub fn to_saved(&self) -> Vec<SavedGuide> {
        self.items
            .iter()
            .map(|g| SavedGuide {
                display: g.display.clone(),
                axis: g.axis,
                pos: g.pos,
                window: g.anchor.as_ref().map(|a| SavedAnchor {
                    app: a.app.clone(),
                    title: a.title.clone(),
                    offset: a.offset,
                }),
                gap_at: g.gap_at,
            })
            .collect()
    }

    /// 放一条线。切开的那段距离原来标在哪，新分出来的也标在哪；点击放的线再用 `label_beside` 挪到点击处。
    pub fn add(&mut self, display: &str, axis: Axis, pos: f32) -> GuideId {
        let id = self.push(display, axis, pos);
        self.fill_labels(id);
        id
    }

    fn push(&mut self, display: &str, axis: Axis, pos: f32) -> GuideId {
        self.next_id += 1;
        let id = self.next_id;
        let display = display.to_owned();
        self.items.push(Guide { id, display, axis, pos, anchor: None, hidden: false, gap_at: None });
        id
    }

    /// 这条线两侧的距离（最多两段）。
    fn gaps_beside(&self, id: GuideId) -> Vec<GuideGap> {
        let Some(g) = self.get(id) else { return Vec::new() };
        self.gaps(&g.display, g.axis).into_iter().filter(|gap| gap.id == id || gap.next == id).collect()
    }

    /// 这条线两侧的距离都标在 `at`；还没有邻居时先记在自己身上，以后在它旁边放线时沿用。
    pub fn label_beside(&mut self, id: GuideId, at: f32) {
        let owners: Vec<GuideId> = self.gaps_beside(id).iter().map(|gap| gap.id).chain([id]).collect();
        self.items.iter_mut().filter(|g| owners.contains(&g.id)).for_each(|g| g.gap_at = Some(at));
    }

    /// 两侧的距离还没有位置时，沿用自己或最近一条同向线的，免得数字跳到屏幕边上。
    fn fill_labels(&mut self, id: GuideId) {
        let Some(g) = self.get(id) else { return };
        let nearest = || {
            self.on_display(&g.display)
                .filter(|o| o.axis == g.axis && o.gap_at.is_some())
                .min_by(|a, b| (a.pos - g.pos).abs().total_cmp(&(b.pos - g.pos).abs()))
                .and_then(|o| o.gap_at)
        };
        let Some(at) = g.gap_at.or_else(nearest) else { return };
        let owners: Vec<GuideId> = self.gaps_beside(id).iter().map(|gap| gap.id).collect();
        self.items.iter_mut().filter(|g| owners.contains(&g.id)).for_each(|g| g.gap_at = g.gap_at.or(Some(at)));
    }

    /// 每条线的距离标在哪；`restore_labels` 原样还回去（拖着新放的线越过别的线时，路过的不能被改掉）。
    pub fn labels(&self) -> Vec<(GuideId, Option<f32>)> {
        self.items.iter().map(|g| (g.id, g.gap_at)).collect()
    }

    pub fn restore_labels(&mut self, labels: &[(GuideId, Option<f32>)]) {
        for (id, at) in labels {
            self.set_gap_at(*id, *at);
        }
    }

    /// 只挪 `id` 到下一条线的那个距离标签。
    pub fn set_gap_at(&mut self, id: GuideId, at: Option<f32>) -> bool {
        match self.get_mut(id) {
            Some(g) if g.gap_at != at => {
                g.gap_at = at;
                true
            }
            _ => false,
        }
    }

    pub fn get_mut(&mut self, id: GuideId) -> Option<&mut Guide> {
        self.items.iter_mut().find(|g| g.id == id)
    }

    /// 全部线，包括隐藏的。
    pub fn all(&self) -> impl Iterator<Item = &Guide> {
        self.items.iter()
    }

    pub fn all_mut(&mut self) -> impl Iterator<Item = &mut Guide> {
        self.items.iter_mut()
    }

    pub fn remove(&mut self, id: GuideId) -> bool {
        let before = self.items.len();
        self.items.retain(|g| g.id != id);
        self.items.len() != before
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn get(&self, id: GuideId) -> Option<&Guide> {
        self.items.iter().find(|g| g.id == id)
    }

    pub fn set_pos(&mut self, id: GuideId, pos: f32) -> bool {
        match self.items.iter_mut().find(|g| g.id == id) {
            Some(g) if g.pos != pos => {
                g.pos = pos;
                // 越过了别的线：新挨着的两段也要有位置
                self.fill_labels(id);
                true
            }
            _ => false,
        }
    }

    /// 这块屏上看得见的线（隐藏的不算）：绘制、命中、吸附、间距都只认这些。
    pub fn on_display<'a>(&'a self, display: &'a str) -> impl Iterator<Item = &'a Guide> + 'a {
        self.items.iter().filter(move |g| g.display == display && !g.hidden)
    }

    /// 这块屏上同方向、正好在 `pos` 的看得见的线（放线、生成线时不叠第二条）。
    pub fn at(&self, display: &str, axis: Axis, pos: f32) -> Option<GuideId> {
        self.on_display(display).find(|g| g.axis == axis && (g.pos - pos).abs() < 0.01).map(|g| g.id)
    }

    /// 离 `point` 最近、且距离不超过 `tolerance` 的线；距离相同时取后加的那条（画在最上面）。
    pub fn hit(&self, display: &str, point: (f32, f32), tolerance: f32) -> Option<GuideId> {
        self.on_display(display)
            .map(|g| (g.id, (g.axis.coord(point) - g.pos).abs()))
            .filter(|(_, d)| *d <= tolerance)
            .fold(None, |best: Option<(GuideId, f32)>, cur| match best {
                Some(b) if b.1 < cur.1 => Some(b),
                _ => Some(cur),
            })
            .map(|(id, _)| id)
    }

    /// 同一显示器、同一方向上相邻两条线的间距，按位置排序。
    pub fn gaps(&self, display: &str, axis: Axis) -> Vec<GuideGap> {
        let mut lines: Vec<&Guide> = self.on_display(display).filter(|g| g.axis == axis).collect();
        lines.sort_by(|a, b| a.pos.total_cmp(&b.pos));
        lines.dedup_by(|a, b| a.pos == b.pos);
        lines
            .windows(2)
            .map(|w| GuideGap { id: w[0].id, next: w[1].id, from: w[0].pos, to: w[1].pos, at: w[0].gap_at })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// d1 上相邻竖线的间距。
    fn ends(g: &Guides) -> Vec<(f32, f32)> {
        g.gaps("d1", Axis::Vertical).iter().map(|gap| (gap.from, gap.to)).collect()
    }

    /// d1 上每段间距标在哪，从左到右。
    fn labels(g: &Guides) -> Vec<Option<f32>> {
        g.gaps("d1", Axis::Vertical).iter().map(|gap| gap.at).collect()
    }

    /// 在 `pos` 处点一下放线，点击的高度是 `y`。
    fn click(g: &mut Guides, pos: f32, y: f32) -> GuideId {
        let id = g.add("d1", Axis::Vertical, pos);
        g.label_beside(id, y);
        id
    }

    #[test]
    fn a_gap_is_labelled_where_its_later_line_was_clicked() {
        let mut g = Guides::default();
        click(&mut g, 100.0, 700.0);
        click(&mut g, 300.0, 400.0);
        assert_eq!(labels(&g), [Some(400.0)], "以后点的那条为准");
        let middle = click(&mut g, 200.0, 550.0);
        assert_eq!(labels(&g), [Some(550.0), Some(550.0)], "中间插一条，新分出的两段都用它的");
        g.remove(middle);
        assert_eq!(labels(&g), [Some(550.0)]);
        click(&mut g, 50.0, 80.0);
        assert_eq!(labels(&g), [Some(80.0), Some(550.0)], "只动自己两侧的");
    }

    #[test]
    fn moving_one_label_leaves_the_others() {
        let mut g = Guides::default();
        let a = click(&mut g, 100.0, 400.0);
        click(&mut g, 200.0, 400.0);
        click(&mut g, 300.0, 400.0);
        assert!(g.set_gap_at(a, Some(90.0)));
        assert!(!g.set_gap_at(a, Some(90.0)), "没动不算修改");
        assert_eq!(labels(&g), [Some(90.0), Some(400.0)]);
    }

    #[test]
    fn lines_placed_without_a_click_borrow_the_neighbours_label_place() {
        let mut g = Guides::default();
        g.add("d1", Axis::Vertical, 500.0);
        g.add("d1", Axis::Vertical, 600.0);
        assert_eq!(labels(&g), [None], "都没点过：还在屏幕边上");
        let mut g = Guides::default();
        click(&mut g, 100.0, 400.0);
        g.add("d1", Axis::Vertical, 200.0);
        g.add("d1", Axis::Vertical, 40.0);
        assert_eq!(labels(&g), [Some(400.0), Some(400.0)], "左右两侧都沿用");
    }

    #[test]
    fn a_line_moved_past_another_keeps_its_label_place() {
        let mut g = Guides::default();
        let a = click(&mut g, 100.0, 400.0);
        g.add("d1", Axis::Vertical, 200.0);
        g.set_gap_at(a, Some(300.0));
        g.set_pos(a, 260.0);
        assert_eq!(labels(&g), [Some(300.0)]);
        g.set_pos(a, 100.0);
        assert_eq!(labels(&g), [Some(300.0)], "挪回来也不变");
    }

    #[test]
    fn label_place_survives_saving_and_a_bad_one_keeps_the_line() {
        let mut g = Guides::default();
        click(&mut g, 100.0, 412.5);
        g.add("d1", Axis::Vertical, 200.0);
        let json = serde_json::to_string(&g.to_saved()).unwrap();
        let back = Guides::from_saved(serde_json::from_str(&json).unwrap());
        assert_eq!(labels(&back), [Some(412.5)]);
        let bad: SavedGuide = serde_json::from_str(r#"{"display":"d1","axis":"x","pos":5,"gap_at":"top"}"#).unwrap();
        assert_eq!((bad.pos, bad.gap_at), (5.0, None));
    }

    #[test]
    fn quantize_snaps_to_physical_pixels() {
        assert_eq!(quantize(10.3, 2.0), 10.5);
        assert_eq!(quantize(10.2, 2.0), 10.0);
        assert_eq!(quantize(10.6, 1.0), 11.0);
    }

    #[test]
    fn add_remove_and_move() {
        let mut g = Guides::default();
        let a = g.add("d1", Axis::Vertical, 10.0);
        let b = g.add("d1", Axis::Horizontal, 20.0);
        assert_ne!(a, b);
        assert!(g.set_pos(a, 12.5));
        assert!(!g.set_pos(a, 12.5), "位置没变时不算修改");
        assert_eq!(g.get(a).unwrap().pos, 12.5);
        assert!(g.remove(a));
        assert!(!g.remove(a));
        assert_eq!(g.to_saved().len(), 1);
        g.clear();
        assert_eq!(g.to_saved().len(), 0);
    }

    #[test]
    fn hit_picks_nearest_on_same_display_and_axis() {
        let mut g = Guides::default();
        let v = g.add("d1", Axis::Vertical, 100.0);
        let h = g.add("d1", Axis::Horizontal, 50.0);
        g.add("d2", Axis::Vertical, 100.0);
        assert_eq!(g.hit("d1", (103.0, 300.0), 4.0), Some(v));
        assert_eq!(g.hit("d1", (300.0, 48.0), 4.0), Some(h));
        assert_eq!(g.hit("d1", (300.0, 300.0), 4.0), None);
        // 同时靠近竖线和横线时取更近的
        assert_eq!(g.hit("d1", (101.0, 53.0), 4.0), Some(v));
        assert_eq!(g.hit("d3", (100.0, 50.0), 4.0), None);
    }

    #[test]
    fn gaps_are_sorted_adjacent_pairs_per_axis() {
        let mut g = Guides::default();
        g.add("d1", Axis::Vertical, 300.0);
        g.add("d1", Axis::Vertical, 100.0);
        g.add("d1", Axis::Vertical, 160.0);
        g.add("d1", Axis::Horizontal, 40.0);
        g.add("d2", Axis::Vertical, 120.0);
        assert_eq!(ends(&g), [(100.0, 160.0), (160.0, 300.0)]);
        assert!(g.gaps("d1", Axis::Horizontal).is_empty());
    }

    #[test]
    fn hidden_guides_are_skipped_by_hit_and_gaps() {
        let mut g = Guides::default();
        let a = g.add("d1", Axis::Vertical, 100.0);
        g.add("d1", Axis::Vertical, 200.0);
        g.add("d1", Axis::Vertical, 300.0);
        g.get_mut(a).unwrap().hidden = true;
        assert_eq!(g.hit("d1", (100.0, 0.0), 4.0), None);
        assert_eq!(ends(&g), [(200.0, 300.0)]);
        assert_eq!(g.to_saved().len(), 3, "隐藏的线照样存盘");
    }

    #[test]
    fn anchor_survives_save_as_pending_rebind() {
        let mut g = Guides::default();
        let id = g.add("d1", Axis::Vertical, 120.0);
        g.get_mut(id).unwrap().anchor = Some(Anchor {
            window: 42,
            app: "Safari".into(),
            title: "Docs".into(),
            offset: 20.0,
            synced: Some(("d1".into(), 120.0)),
        });
        let json = serde_json::to_string(&g.to_saved()).unwrap();
        assert!(!json.contains("42"), "窗口号重启后会变，不存");
        let back = Guides::from_saved(serde_json::from_str(&json).unwrap());
        let a = back.all().next().unwrap().anchor.clone().unwrap();
        assert_eq!((a.window, a.app.as_str(), a.title.as_str(), a.offset), (0, "Safari", "Docs", 20.0));
        assert_eq!(a.synced, Some(("d1".into(), 120.0)));
    }

    #[test]
    fn unbound_guides_keep_old_format_and_bad_anchor_keeps_line() {
        let json = serde_json::to_string(
            &Guides::from_saved(vec![SavedGuide {
                display: "d1".into(),
                axis: Axis::Horizontal,
                pos: 3.0,
                window: None,
                gap_at: None,
            }])
            .to_saved(),
        )
        .unwrap();
        assert!(!json.contains("window") && !json.contains("gap_at"), "没绑定的线写出来和旧格式一样");
        let bad: SavedGuide =
            serde_json::from_str(r#"{"display":"d1","axis":"x","pos":5,"window":{"app":7}}"#).unwrap();
        assert_eq!((bad.pos, bad.window), (5.0, None));
    }

    #[test]
    fn saved_round_trip_keeps_guides() {
        let mut g = Guides::default();
        g.add("d1", Axis::Vertical, 10.5);
        g.add("d2", Axis::Horizontal, 7.0);
        let json = serde_json::to_string(&g.to_saved()).unwrap();
        assert!(json.contains("\"axis\":\"x\""));
        let back = Guides::from_saved(serde_json::from_str(&json).unwrap());
        assert_eq!(back.to_saved(), g.to_saved());
    }
}
