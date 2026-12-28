//! 用数值放线：精确位置放线 / 改选中线的位置（⌃⌥P）、按偏移复制选中的线（⌃⌥R）、在两条平行线之间等分（⌃⌥M）。
//! 覆盖层拿不到键盘焦点，输入走原生输入框（`Ruler::ask`）。解析和位置计算是纯函数，有单测。

use super::guide_ops::Ask;
use super::{Ruler, Tool};
use crate::model::guides::{Anchor, Axis, quantize};
use crate::model::measure::{Metrics, Unit};

const MAX_COPIES: u32 = 100;
const MAX_PARTS: u32 = 64;

/// 一个长度换成逻辑点（可为负）。没写单位按 `unit`；后缀可写 pt / px / mm / cm。
/// pt / px 按长度缩放系数理解（和屏上标签读数同一口径），mm / cm 是现实长度，不缩放。
pub fn parse_length(text: &str, unit: Unit, m: Metrics) -> Result<f32, String> {
    let t = text.trim().to_ascii_lowercase();
    let written = ["pt", "px", "mm", "cm"].into_iter().find_map(|s| t.strip_suffix(s).map(|n| (n, s)));
    let (num, suffix) = match written {
        Some(found) => found,
        // mm 不可用时标签按 pt 显示，没写单位的输入也按 pt 理解，两边才对得上
        None if m.mm_unavailable(unit) => (t.as_str(), "pt"),
        None => (t.as_str(), unit.label()),
    };
    let unreadable = || crate::trf!("看不懂「{}」", "Can't read “{}”", text.trim());
    let v: f32 = num.trim().parse().map_err(|_| unreadable())?;
    if !v.is_finite() {
        return Err(unreadable());
    }
    match suffix {
        "px" => Ok(v / (m.scale * m.factor)),
        "mm" | "cm" => {
            let k = m.mm_per_pt.ok_or(crate::tr!(
                "这块显示器没有上报物理尺寸，不能用 mm",
                "This display doesn't report its physical size, so mm can't be used"
            ))?;
            Ok(if suffix == "cm" { v * 10.0 } else { v } / k)
        }
        _ => Ok(v / m.factor),
    }
}

/// 「x 120」「y 80, 160」「120」：方向（没写取 `axis`）和若干位置（逻辑点，负数表示从右 / 下边量）。
pub fn parse_place(text: &str, axis: Axis, unit: Unit, m: Metrics) -> Result<(Axis, Vec<f32>), String> {
    let t = text.trim();
    let (axis, rest) = match t.chars().next() {
        Some('x' | 'X') => (Axis::Vertical, &t[1..]),
        Some('y' | 'Y') => (Axis::Horizontal, &t[1..]),
        _ => (axis, t),
    };
    let mut tokens: Vec<String> = Vec::new();
    // i18n: 不翻（解析输入）：全角冒号、逗号也认
    let (lead, separators) = ([' ', '=', ':', '：'], [',', '，', ';', ' ']);
    for token in rest.trim_start_matches(lead).split(separators).filter(|s| !s.trim().is_empty()) {
        // 「10 mm」：单独的单位跟着前一个数
        let lone_unit = ["pt", "px", "mm", "cm"].contains(&token.trim().to_ascii_lowercase().as_str());
        match tokens.last_mut() {
            Some(last) if lone_unit => last.push_str(token.trim()),
            _ => tokens.push(token.to_owned()),
        }
    }
    let values = tokens.iter().map(|s| parse_length(s, unit, m)).collect::<Result<Vec<_>, _>>()?;
    if values.is_empty() {
        return Err(crate::tr!("没有填位置", "No position entered").into());
    }
    Ok((axis, values))
}

/// 负数从屏幕右 / 下边量；超出屏幕返回 None。
pub fn resolve(v: f32, size: f32) -> Option<f32> {
    let at = if v.is_sign_negative() { size + v } else { v };
    (0.0..=size).contains(&at).then_some(at)
}

/// 「16」「-8」「16*3」：偏移（逻辑点）和份数。
pub fn parse_repeat(text: &str, unit: Unit, m: Metrics) -> Result<(f32, u32), String> {
    let (offset, count) = match text.split_once(['*', '×']) {
        Some((o, c)) => (
            o,
            c.trim().parse::<u32>().map_err(|_| {
                crate::trf!("份数「{}」不是正整数", "Count “{}” isn't a positive whole number", c.trim())
            })?,
        ),
        None => (text, 1),
    };
    if !(1..=MAX_COPIES).contains(&count) {
        return Err(crate::trf!("份数要在 1–{MAX_COPIES} 之间", "Count must be between 1 and {MAX_COPIES}"));
    }
    let offset = parse_length(offset, unit, m)?;
    if offset == 0.0 {
        return Err(crate::tr!("偏移不能是 0", "Offset can't be 0").into());
    }
    Ok((offset, count))
}

pub fn parse_parts(text: &str) -> Result<u32, String> {
    match text.trim().parse::<u32>() {
        Ok(n) if (2..=MAX_PARTS).contains(&n) => Ok(n),
        _ => Err(crate::trf!("份数要是 2–{MAX_PARTS} 的整数", "Parts must be a whole number from 2 to {MAX_PARTS}")),
    }
}

/// 「800 × 600」「800x600」「800, 600pt」：宽高（逻辑点），都要大于 0。
pub fn parse_size(text: &str, unit: Unit, m: Metrics) -> Result<(f32, f32), String> {
    let unreadable = || crate::trf!("看不懂「{}」，写成 800 × 600 这样", "Can't read “{}”. Try 800 × 600", text.trim());
    // px 里的 x 不能当分隔符：先把单位换掉再切
    let marked = text.to_ascii_lowercase().replace("px", "\u{1}");
    // i18n: 不翻（解析输入）：全角逗号也认
    let mut parts = marked.split(['x', '×', '*', ',', '，']).map(|s| s.replace('\u{1}', "px"));
    let (Some(w), Some(h), None) = (parts.next(), parts.next(), parts.next()) else { return Err(unreadable()) };
    let (w, h) = (parse_length(&w, unit, m)?, parse_length(&h, unit, m)?);
    if w <= 0.0 || h <= 0.0 {
        return Err(crate::tr!("宽和高都要大于 0", "Width and height must be greater than 0").into());
    }
    Ok((w, h))
}

/// 从 `base` 起每隔 `offset` 一条，共 `count` 条，对齐到物理像素；出了 [0, size] 的丢掉。
pub fn copies(base: f32, offset: f32, count: u32, scale: f32, size: f32) -> Vec<f32> {
    (1..=count).map(|k| quantize(base + offset * k as f32, scale)).filter(|p| (0.0..=size).contains(p)).collect()
}

/// 等分用的一对平行线 (较小, 较大)。`positions` 是同屏同方向的线。
/// 选中了线：取它和光标那一侧最近的线（那一侧没有就取另一侧）；没选中：取夹住光标的两条。
pub fn split_pair(positions: &[f32], selected: Option<f32>, cursor: f32) -> Option<(f32, f32)> {
    let mut ps: Vec<f32> = positions.to_vec();
    ps.sort_by(f32::total_cmp);
    ps.dedup();
    let below = |x: f32| ps.iter().copied().rfind(|p| *p < x);
    let above = |x: f32| ps.iter().copied().find(|p| *p > x);
    match selected {
        Some(s) => {
            let (near, far) = if cursor > s { (above(s), below(s)) } else { (below(s), above(s)) };
            near.or(far).map(|o| if o < s { (o, s) } else { (s, o) })
        }
        None => {
            let lo = ps.iter().copied().rfind(|p| *p <= cursor)?;
            above(lo).map(|hi| (lo, hi))
        }
    }
}

/// 把 (a, b) 分成 `parts` 份的分界点（不含两端），对齐到物理像素。
pub fn split_points(a: f32, b: f32, parts: u32, scale: f32) -> Vec<f32> {
    (1..parts).map(|k| quantize(a + (b - a) * k as f32 / parts as f32, scale)).collect()
}

/// 长度按单位写成输入框里的数字（不带单位），给「改位置」预填。
pub(super) fn plain(pt: f32, unit: Unit, m: Metrics) -> String {
    let v = match (unit, m.mm_per_pt) {
        (Unit::Px, _) => pt * m.scale * m.factor,
        (Unit::Mm, Some(k)) => pt * k,
        _ => pt * m.factor,
    };
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

impl Ruler {
    fn screen_of(&self, key: &str) -> Option<usize> {
        self.screens.iter().position(|s| s.key == key)
    }

    /// 标注隐藏时放的线看不见：先提示，不弹输入框。
    fn refuse_when_hidden(&mut self) -> bool {
        if !self.visible {
            self.toast(crate::tr!("标注已隐藏，先按 ⌃⌥L 显示", "Markings are hidden. Press ⌃⌥L to show them first"));
        }
        !self.visible
    }

    fn unit_hint(&self, m: Metrics) -> String {
        let unit = if m.mm_unavailable(self.unit()) { Unit::Pt } else { self.unit() };
        crate::trf!(
            "没写单位按 {}，也可以写 pt / px / mm 后缀",
            "Numbers without a unit are in {}; you can also add pt / px / mm",
            unit.label()
        )
    }

    /// ⌃⌥P：选中了线就改它的位置，否则在光标所在屏按数值放线。
    pub(super) fn prompt_position(&mut self) {
        if self.refuse_when_hidden() {
            return;
        }
        let selected = self.selected.and_then(|id| self.guides.get(id)).cloned();
        if let Some(g) = selected {
            if self.settings.guides_locked {
                self.toast(crate::tr!(
                    "参考线已锁定，先在工具栏解锁",
                    "Guides are locked. Unlock them in the toolbar first"
                ));
                return;
            }
            let Some(si) = self.screen_of(&g.display) else { return };
            let m = self.metrics(&self.screens[si]);
            let ask = Ask {
                field: crate::platform::mac::PromptField::Line,
                title: if g.axis == Axis::Vertical {
                    crate::tr!("移动竖线到", "Move Vertical Guide")
                } else {
                    crate::tr!("移动横线到", "Move Horizontal Guide")
                }
                .into(),
                info: crate::trf!(
                    "当前 {} {}{}。{}；负数从{}边量。",
                    "Now at {} {}{}. {}. Negative values count from the {} edge.",
                    g.axis.label(),
                    // 和预填的数同一个单位（标签在 ≥100mm 时会写成 cm，这里不换，免得照抄时差十倍）
                    plain(g.pos, self.unit(), m),
                    if m.mm_unavailable(self.unit()) { "pt" } else { self.unit().label() },
                    self.unit_hint(m),
                    far_side(g.axis)
                ),
                default: plain(g.pos, self.unit(), m),
                choices: Vec::new(),
                buttons: vec![crate::tr!("移动", "Move"), crate::tr!("取消", "Cancel")],
            };
            self.ask(ask, move |r, _, text| r.move_guide_to(g.id, &text));
            return;
        }
        let Some(si) = self.pointer.map(|p| p.screen).or((!self.screens.is_empty()).then_some(0)) else { return };
        let key = self.screens[si].key.clone();
        let m = self.metrics(&self.screens[si]);
        let axis = if self.tool == Tool::Horizontal { Axis::Horizontal } else { Axis::Vertical };
        let ask = Ask {
            field: crate::platform::mac::PromptField::Line,
            title: crate::tr!("按数值放参考线", "Place Guides by Value").into(),
            info: crate::trf!(
                "x 120 放竖线，y 80 放横线；多个位置用逗号隔开（x 16, 200, 384）。{}；负数从右 / 下边量。",
                "x 120 places a vertical guide, y 80 a horizontal one; separate several positions with commas \
                 (x 16, 200, 384). {}. Negative values count from the right / bottom edge.",
                self.unit_hint(m)
            ),
            default: format!("{} ", axis.label()),
            choices: Vec::new(),
            buttons: vec![crate::tr!("放线", "Place"), crate::tr!("取消", "Cancel")],
        };
        self.ask(ask, move |r, _, text| r.place_guides(&key, axis, &text));
    }

    fn move_guide_to(&mut self, id: u64, text: &str) {
        let Some(g) = self.guides.get(id).cloned() else { return };
        let Some(si) = self.screen_of(&g.display) else { return };
        let (m, size) = (self.metrics(&self.screens[si]), self.screens[si].size());
        let size = if g.axis == Axis::Vertical { size.0 } else { size.1 };
        let result = parse_place(text, g.axis, self.unit(), m).and_then(|(axis, values)| match values[..] {
            _ if axis != g.axis => Err(crate::trf!(
                "选中的是{}，只能填 {}",
                "The selection is a {}; use {} only",
                axis_name(g.axis, 1),
                g.axis.label()
            )),
            [v] => resolve(v, size).ok_or_else(|| crate::tr!("超出屏幕范围", "That's outside the screen").to_owned()),
            _ => Err(crate::tr!("改一条线的位置只能填一个数", "Enter a single number to move one guide").into()),
        });
        match result {
            Ok(pos) => {
                let pos = quantize(pos, self.screens[si].scale);
                if g.pos != pos {
                    self.checkpoint();
                    self.guides.set_pos(id, pos);
                    self.mark_dirty();
                }
                self.toast(format!("{} {}", g.axis.label(), m.length(self.unit(), pos)));
            }
            Err(err) => self.toast(err),
        }
    }

    fn place_guides(&mut self, key: &str, axis: Axis, text: &str) {
        let Some(si) = self.screen_of(key) else { return };
        let (m, scale, size) = (self.metrics(&self.screens[si]), self.screens[si].scale, self.screens[si].size());
        let (axis, values) = match parse_place(text, axis, self.unit(), m) {
            Ok(parsed) => parsed,
            Err(err) => return self.toast(err),
        };
        let size = if axis == Axis::Vertical { size.0 } else { size.1 };
        let positions: Vec<f32> = values.iter().filter_map(|v| resolve(*v, size)).map(|p| quantize(p, scale)).collect();
        let skipped = values.len() - positions.len();
        if positions.is_empty() {
            return self.toast(crate::tr!("位置都超出了屏幕范围", "All positions are outside the screen"));
        }
        self.checkpoint();
        for pos in &positions {
            self.selected = Some(self.guides.add(key, axis, *pos));
        }
        self.box_tool.selected = None;
        self.mark_dirty();
        let skipped = if skipped > 0 {
            crate::trf!("（{skipped} 个超出屏幕，没放）", " ({skipped} outside the screen, skipped)")
        } else {
            String::new()
        };
        let n = positions.len();
        self.toast(crate::trf!("放了 {n} 条{}{skipped}", "Placed {n} {}{skipped}", axis_name(axis, n)));
    }

    /// ⌃⌥R：按偏移复制选中的线。
    pub(super) fn prompt_duplicate(&mut self) {
        if self.refuse_when_hidden() {
            return;
        }
        let Some(g) = self.selected.and_then(|id| self.guides.get(id)).cloned() else {
            self.toast(crate::tr!(
                "先选中一条参考线，再按 ⌃⌥R 按偏移复制",
                "Select a guide first, then press ⌃⌥R to duplicate it by an offset"
            ));
            return;
        };
        let Some(si) = self.screen_of(&g.display) else { return };
        let m = self.metrics(&self.screens[si]);
        let vertical = g.axis == Axis::Vertical;
        let ask = Ask {
            field: crate::platform::mac::PromptField::Line,
            title: if vertical {
                crate::tr!("复制这条竖线", "Duplicate Vertical Guide")
            } else {
                crate::tr!("复制这条横线", "Duplicate Horizontal Guide")
            }
            .into(),
            info: crate::trf!(
                "填偏移：正数向{}、负数向{}；16*3 表示每隔 16 复制一条、共 3 条。{}。",
                "Enter an offset: positive moves {}, negative moves {}; 16*3 makes 3 copies, 16 apart. {}.",
                if vertical { crate::tr!("右", "right") } else { crate::tr!("下", "down") },
                if vertical { crate::tr!("左", "left") } else { crate::tr!("上", "up") },
                self.unit_hint(m)
            ),
            default: self.guide_ops.last_offset.clone(),
            choices: Vec::new(),
            buttons: vec![crate::tr!("复制", "Duplicate"), crate::tr!("取消", "Cancel")],
        };
        self.ask(ask, move |r, _, text| r.duplicate_guide(g.id, &text));
    }

    fn duplicate_guide(&mut self, id: u64, text: &str) {
        let Some(g) = self.guides.get(id).cloned() else { return };
        let Some(si) = self.screen_of(&g.display) else { return };
        let screen = &self.screens[si];
        let (m, scale) = (self.metrics(screen), screen.scale);
        let size = if g.axis == Axis::Vertical { screen.size().0 } else { screen.size().1 };
        let (offset, count) = match parse_repeat(text, self.unit(), m) {
            Ok(parsed) => parsed,
            Err(err) => return self.toast(err),
        };
        self.guide_ops.last_offset = text.trim().to_owned();
        let positions = copies(g.pos, offset, count, scale, size);
        if positions.is_empty() {
            return self.toast(crate::tr!("复制出来的线都超出了屏幕范围", "All copies would be outside the screen"));
        }
        self.checkpoint();
        // 原线贴在窗口上时，复制出来的也贴同一个窗口；synced 置空，下一次跟随时按新位置算偏移
        let anchor = g.anchor.clone().map(|a| Anchor { synced: None, ..a });
        for pos in &positions {
            let new = self.guides.add(&g.display, g.axis, *pos);
            if let Some(n) = self.guides.get_mut(new) {
                n.anchor = anchor.clone();
            }
            self.selected = Some(new);
        }
        self.mark_dirty();
        let lost = count as usize - positions.len();
        let lost = if lost > 0 {
            crate::trf!("（{lost} 条超出屏幕，没放）", " ({lost} outside the screen, skipped)")
        } else {
            String::new()
        };
        let n = positions.len();
        self.toast(crate::trf!("复制了 {n} 条{}{lost}", "Added {n} {}{lost}", axis_name(g.axis, n)));
    }

    /// ⌃⌥M：在两条平行线之间等分放线（默认放中线）。
    pub(super) fn prompt_split(&mut self) {
        if self.refuse_when_hidden() {
            return;
        }
        let Some(p) = self.pointer else {
            self.toast(crate::tr!(
                "把光标移到两条参考线之间，再按 ⌃⌥M",
                "Move the cursor between two guides, then press ⌃⌥M"
            ));
            return;
        };
        let key = self.screens[p.screen].key.clone();
        let selected = self.selected.and_then(|id| self.guides.get(id)).filter(|g| g.display == key).cloned();
        let preferred = match (&selected, self.tool) {
            (Some(g), _) => g.axis,
            (None, Tool::Horizontal) => Axis::Horizontal,
            _ => Axis::Vertical,
        };
        let pair = [preferred, preferred.flip()].into_iter().find_map(|axis| {
            let positions: Vec<f32> = self.guides.on_display(&key).filter(|g| g.axis == axis).map(|g| g.pos).collect();
            let sel = selected.as_ref().filter(|g| g.axis == axis).map(|g| g.pos);
            if selected.is_some() && sel.is_none() {
                return None;
            }
            split_pair(&positions, sel, axis.coord(p.local)).map(|(a, b)| (axis, a, b))
        });
        let Some((axis, a, b)) = pair else {
            self.toast(crate::tr!(
                "找不到两条平行线：把光标放在两条线之间，或选中其中一条",
                "No pair of parallel guides found. Put the cursor between two guides, or select one of them"
            ));
            return;
        };
        let m = self.metrics(&self.screens[p.screen]);
        let ask = Ask {
            field: crate::platform::mac::PromptField::Line,
            title: crate::tr!("等分", "Split Evenly").into(),
            info: crate::trf!(
                "在 {0} {1} 和 {0} {2} 之间（相距 {3}）等分成几份？2 是放中线。",
                "Split the space between {0} {1} and {0} {2} ({3} apart) into how many parts? 2 adds a center guide.",
                axis.label(),
                m.length(self.unit(), a),
                m.length(self.unit(), b),
                m.length(self.unit(), b - a)
            ),
            default: "2".into(),
            choices: Vec::new(),
            buttons: vec![crate::tr!("放线", "Place"), crate::tr!("取消", "Cancel")],
        };
        self.ask(ask, move |r, _, text| r.split_guides(&key, axis, (a, b), &text));
    }

    fn split_guides(&mut self, key: &str, axis: Axis, (a, b): (f32, f32), text: &str) {
        let parts = match parse_parts(text) {
            Ok(n) => n,
            Err(err) => return self.toast(err),
        };
        let Some(si) = self.screen_of(key) else { return };
        let scale = self.screens[si].scale;
        let existing: Vec<f32> = self.guides.on_display(key).filter(|g| g.axis == axis).map(|g| g.pos).collect();
        let points: Vec<f32> = split_points(a, b, parts, scale).into_iter().filter(|p| !existing.contains(p)).collect();
        if points.is_empty() {
            return self.toast(crate::tr!("这些位置已经有线了", "Those positions already have guides"));
        }
        // 两端的线贴在同一个窗口上时，中间的线也贴上去
        let ends: Vec<&Anchor> = self
            .guides
            .on_display(key)
            .filter(|g| g.axis == axis && (g.pos == a || g.pos == b))
            .filter_map(|g| g.anchor.as_ref())
            .collect();
        let anchor = match ends[..] {
            // window 为 0 是还没找回的绑定，两个 0 不代表同一个窗口
            [x, y] if x.window != 0 && x.window == y.window => Some(Anchor { synced: None, ..x.clone() }),
            _ => None,
        };
        self.checkpoint();
        for pos in &points {
            let id = self.guides.add(key, axis, *pos);
            if let Some(g) = self.guides.get_mut(id) {
                g.anchor = anchor.clone();
            }
        }
        self.mark_dirty();
        let n = points.len();
        self.toast(crate::trf!(
            "等分成 {parts} 份，放了 {n} 条{}",
            "Split into {parts} parts, added {n} {}",
            axis_name(axis, n)
        ));
    }
}

/// 句子里的「竖线 / 横线」。英文按条数分单复数，中文不变。
fn axis_name(axis: Axis, count: usize) -> &'static str {
    match (axis, count == 1) {
        (Axis::Vertical, true) => crate::tr!("竖线", "vertical guide"),
        (Axis::Vertical, false) => crate::tr!("竖线", "vertical guides"),
        (Axis::Horizontal, true) => crate::tr!("横线", "horizontal guide"),
        (Axis::Horizontal, false) => crate::tr!("横线", "horizontal guides"),
    }
}

fn far_side(axis: Axis) -> &'static str {
    match axis {
        Axis::Vertical => crate::tr!("右", "right"),
        Axis::Horizontal => crate::tr!("下", "bottom"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RETINA: Metrics = Metrics { scale: 2.0, mm_per_pt: Some(0.2), factor: 1.0 };
    const NO_MM: Metrics = Metrics { scale: 1.0, mm_per_pt: None, factor: 1.0 };

    #[test]
    fn length_units() {
        assert_eq!(parse_length("120", Unit::Pt, RETINA), Ok(120.0));
        assert_eq!(parse_length("120", Unit::Px, RETINA), Ok(60.0), "没写单位按当前单位");
        assert_eq!(parse_length(" 33px ", Unit::Pt, RETINA), Ok(16.5));
        assert_eq!(parse_length("10mm", Unit::Pt, RETINA), Ok(50.0));
        assert_eq!(parse_length("1cm", Unit::Pt, RETINA), Ok(50.0));
        assert_eq!(parse_length("-8PT", Unit::Mm, RETINA), Ok(-8.0));
        assert_eq!(parse_length("8", Unit::Mm, NO_MM), Ok(8.0), "mm 不可用时按 pt，和标签一致");
        assert!(parse_length("8mm", Unit::Pt, NO_MM).is_err());
        assert!(parse_length("abc", Unit::Pt, RETINA).is_err());
        assert!(parse_length("inf", Unit::Pt, RETINA).is_err());
    }

    #[test]
    fn place_with_axis_and_lists() {
        let p = |t: &str| parse_place(t, Axis::Vertical, Unit::Pt, RETINA);
        assert_eq!(p("120"), Ok((Axis::Vertical, vec![120.0])));
        assert_eq!(p("y 80"), Ok((Axis::Horizontal, vec![80.0])));
        assert_eq!(p("X=16, 200，384"), Ok((Axis::Vertical, vec![16.0, 200.0, 384.0])));
        assert_eq!(p("y: -24"), Ok((Axis::Horizontal, vec![-24.0])));
        assert!(p("x ").is_err());
        assert!(p("x 1, two").is_err());
    }

    #[test]
    fn negative_positions_count_from_far_edge() {
        assert_eq!(resolve(-16.0, 1512.0), Some(1496.0));
        assert_eq!(resolve(-0.0, 1512.0), Some(1512.0));
        assert_eq!(resolve(1512.0, 1512.0), Some(1512.0));
        assert_eq!(resolve(1600.0, 1512.0), None);
        assert_eq!(resolve(-2000.0, 1512.0), None);
    }

    #[test]
    fn repeat_offsets() {
        assert_eq!(parse_repeat("16", Unit::Pt, RETINA), Ok((16.0, 1)));
        assert_eq!(parse_repeat("-8 * 3", Unit::Pt, RETINA), Ok((-8.0, 3)));
        assert_eq!(parse_repeat("32px×2", Unit::Pt, RETINA), Ok((16.0, 2)));
        assert!(parse_repeat("0", Unit::Pt, RETINA).is_err());
        assert!(parse_repeat("8*0", Unit::Pt, RETINA).is_err());
        assert!(parse_repeat("8*1000", Unit::Pt, RETINA).is_err());
        assert_eq!(copies(100.0, 16.0, 3, 2.0, 1512.0), vec![116.0, 132.0, 148.0]);
        assert_eq!(copies(10.0, -8.0, 3, 2.0, 1512.0), vec![2.0], "超出屏幕的丢掉");
        assert_eq!(copies(0.0, 0.3, 1, 2.0, 100.0), vec![0.5], "对齐到物理像素");
    }

    #[test]
    fn split_pair_picks_neighbours() {
        let ps = [100.0, 300.0, 200.0, 500.0];
        assert_eq!(split_pair(&ps, None, 250.0), Some((200.0, 300.0)), "夹住光标的两条");
        assert_eq!(split_pair(&ps, None, 50.0), None, "光标外侧没有线");
        assert_eq!(split_pair(&ps, None, 600.0), None);
        assert_eq!(split_pair(&ps, Some(300.0), 400.0), Some((300.0, 500.0)), "选中线 + 光标那一侧最近的");
        assert_eq!(split_pair(&ps, Some(300.0), 10.0), Some((200.0, 300.0)));
        assert_eq!(split_pair(&ps, Some(500.0), 900.0), Some((300.0, 500.0)), "那一侧没有就取另一侧");
        assert_eq!(split_pair(&[100.0], Some(100.0), 0.0), None);
    }

    #[test]
    fn split_points_between() {
        assert_eq!(split_points(100.0, 301.0, 2, 2.0), vec![200.5]);
        assert_eq!(split_points(0.0, 90.0, 3, 1.0), vec![30.0, 60.0]);
        assert_eq!(parse_parts("2"), Ok(2));
        assert!(parse_parts("1").is_err());
        assert!(parse_parts("x").is_err());
        assert!(parse_parts("65").is_err());
    }

    #[test]
    fn plain_number_for_prefill() {
        assert_eq!(plain(120.5, Unit::Pt, RETINA), "120.5");
        assert_eq!(plain(120.5, Unit::Px, RETINA), "241");
        assert_eq!(plain(100.0, Unit::Mm, RETINA), "20");
    }

    #[test]
    fn typed_lengths_follow_length_scale_like_labels() {
        // @2x 下标签把 50pt 显示成 100pt：输入 100 也要落在 50pt，px 同理，mm 不缩放
        let at2x = Metrics { factor: 2.0, ..RETINA };
        assert_eq!(parse_length("100", Unit::Pt, at2x), Ok(50.0));
        assert_eq!(parse_length("200px", Unit::Pt, at2x), Ok(50.0));
        assert_eq!(parse_length("10mm", Unit::Pt, at2x), Ok(50.0));
        assert_eq!(plain(50.0, Unit::Pt, at2x), "100");
        assert_eq!(plain(50.0, Unit::Px, at2x), "200");
    }

    #[test]
    fn unit_may_be_separated_by_space() {
        assert_eq!(
            parse_place("x 10 mm, 20 px", Axis::Vertical, Unit::Pt, RETINA),
            Ok((Axis::Vertical, vec![50.0, 10.0]))
        );
        assert!(parse_place("x mm", Axis::Vertical, Unit::Pt, RETINA).is_err(), "只有单位没有数");
    }

    #[test]
    fn sizes_take_the_usual_separators() {
        let m = RETINA;
        let size = |text: &str| parse_size(text, Unit::Pt, m);
        for text in
            ["800 × 600", "800x600", "800X600", "800*600", "800, 600", "800，600", "1600px x 1200px", "1600px×600"]
        {
            assert_eq!(size(text), Ok((800.0, 600.0)), "{text}");
        }
        for text in ["", "800", "800x", "axb", "0x600", "800 × 600 × 3"] {
            assert!(size(text).is_err(), "{text:?}");
        }
    }
}
