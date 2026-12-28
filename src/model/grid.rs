//! 网格 / 栅格叠加：预设、线与列 / 行的位置计算（纯函数，单测），以及要画的色块。

use serde::{Deserialize, Serialize};

use crate::model::geom::Rect;
use crate::scene::{Color, Prim};

/// 网格类型。参数存在存档的 `settings.grid` 里，可以手改。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Grid {
    #[default]
    Off,
    /// 方格：间距 `spacing`（逻辑点），每 `major_every` 格一条粗线（0 表示不画粗线）。
    Square { spacing: f32, major_every: u32 },
    /// 列栅格：`count` 列，列间距 `gutter`，两侧边距 `margin`，铺满区域。
    Columns { count: u32, gutter: f32, margin: f32 },
    /// 行栅格（参照 Figma 的 Rows）：`height` > 0 时每行固定这么高，从上边距往下排 `count` 行（0 表示排满）；
    /// `height` 为 0 时 `count` 行铺满区域。行间距 `gutter`，上下边距 `margin`。手写时缺的字段按 0。
    Rows {
        #[serde(default)]
        count: u32,
        #[serde(default)]
        height: f32,
        #[serde(default)]
        gutter: f32,
        #[serde(default)]
        margin: f32,
    },
}

/// `⌃⌥G` / 工具栏按钮循环的预设。44pt 是 iOS 列表行的标准高度。
fn presets() -> [Grid; 5] {
    [
        Grid::Off,
        Grid::Square { spacing: 8.0, major_every: 8 },
        Grid::Square { spacing: 4.0, major_every: 4 },
        Grid::Columns { count: 12, gutter: 24.0, margin: 24.0 },
        Grid::Rows { count: 0, height: 44.0, gutter: 0.0, margin: 0.0 },
    ]
}

/// 最多画这么多行或列：正常屏幕到不了，只防手改出极端值（行高 1pt 排满、行列数写成上亿）卡住绘制。
const MAX_ROWS: u32 = 4096;

impl Grid {
    /// 下一个预设；手改过、不在预设里的参数从「关」之后的第一个开始。
    pub fn next(&self) -> Grid {
        let all = presets();
        let i = all.iter().position(|g| g == self).unwrap_or(0);
        all[(i + 1) % all.len()].clone()
    }

    pub fn label(&self) -> String {
        match self {
            Grid::Off => crate::tr!("网格：关", "Grid: off").into(),
            Grid::Square { spacing, .. } => crate::trf!("网格：{spacing}pt 方格", "Grid: {spacing}pt squares"),
            Grid::Columns { count, gutter, margin } => crate::trf!(
                "网格：{count} 列栅格（列间距 {gutter}pt，边距 {margin}pt）",
                "Grid: {count} columns (gutter {gutter}pt, margin {margin}pt)"
            ),
            Grid::Rows { count, height, gutter, margin } => {
                let rows = match (*count, *height > 0.0) {
                    (0, true) => crate::trf!("{height}pt 行（排满）", "{height}pt rows (fill)"),
                    (n, true) => crate::trf!("{n} 行 × {height}pt", "{n} rows × {height}pt"),
                    (n, false) => crate::trf!("{n} 行栅格", "{n} rows"),
                };
                crate::trf!(
                    "网格：{rows}（行间距 {gutter}pt，边距 {margin}pt）",
                    "Grid: {rows} (gutter {gutter}pt, margin {margin}pt)"
                )
            }
        }
    }

    /// 长度都乘 `k`（个数不变）。网格参数按被测内容的尺寸填，开了长度缩放时画到屏上要换算回屏幕点。
    pub fn scaled(&self, k: f32) -> Grid {
        match *self {
            Grid::Off => Grid::Off,
            Grid::Square { spacing, major_every } => Grid::Square { spacing: spacing * k, major_every },
            Grid::Columns { count, gutter, margin } => Grid::Columns { count, gutter: gutter * k, margin: margin * k },
            Grid::Rows { count, height, gutter, margin } => {
                Grid::Rows { count, height: height * k, gutter: gutter * k, margin: margin * k }
            }
        }
    }

    pub fn is_on(&self) -> bool {
        !matches!(self, Grid::Off)
    }

    /// 参数是否能画：间距、列数为正，列宽不为负。手改出错时宁可不画。
    fn valid(&self, width: f32) -> bool {
        match *self {
            Grid::Off => false,
            Grid::Square { spacing, .. } => spacing >= 1.0,
            Grid::Columns { count, gutter, margin } => {
                count > 0
                    && count <= MAX_ROWS
                    && gutter >= 0.0
                    && margin >= 0.0
                    && column_width(width, count, gutter, margin) > 0.0
            }
            Grid::Rows { count, height, gutter, margin } => {
                gutter >= 0.0 && margin >= 0.0 && (height >= 1.0 || (height == 0.0 && count > 0))
            }
        }
    }
}

fn column_width(width: f32, count: u32, gutter: f32, margin: f32) -> f32 {
    (width - 2.0 * margin - gutter * (count.saturating_sub(1)) as f32) / count as f32
}

/// 方格线在 `start..start+len` 内的位置（从区域起点开始，每 `spacing` 一条，含两端）。
/// 返回 (位置, 是否粗线)。
pub fn square_lines(start: f32, len: f32, spacing: f32, major_every: u32) -> Vec<(f32, bool)> {
    if spacing < 1.0 || len <= 0.0 {
        return Vec::new();
    }
    let count = (len / spacing).floor() as u32;
    (0..=count).map(|k| (start + k as f32 * spacing, major_every > 0 && k % major_every == 0)).collect()
}

/// 列栅格每一列的 (起点, 宽度)。
pub fn columns(start: f32, width: f32, count: u32, gutter: f32, margin: f32) -> Vec<(f32, f32)> {
    let w = column_width(width, count, gutter, margin);
    if count == 0 || w <= 0.0 {
        return Vec::new();
    }
    (0..count).map(|i| (start + margin + i as f32 * (w + gutter), w)).collect()
}

/// 行栅格每一行的 (起点, 高度)，区域是纵向的 `start..start+len`。行高为 0 时和列栅格同一套铺满算法；
/// 固定行高时只画完整落在上下边距之间的行。
pub fn rows(start: f32, len: f32, count: u32, height: f32, gutter: f32, margin: f32) -> Vec<(f32, f32)> {
    if height <= 0.0 {
        return columns(start, len, count.min(MAX_ROWS), gutter, margin);
    }
    if height < 1.0 || gutter < 0.0 || margin < 0.0 {
        return Vec::new();
    }
    let room = len - 2.0 * margin;
    let fit = ((room + gutter) / (height + gutter)).floor().max(0.0) as u32;
    let n = if count == 0 { fit } else { count.min(fit) }.min(MAX_ROWS);
    (0..n).map(|i| (start + margin + i as f32 * (height + gutter), height)).collect()
}

/// 网格在某个方向上可以吸附的位置：方格线，或列 / 行的两边。区域为 `(x, y, w, h)`。
pub fn stops(grid: &Grid, region: (f32, f32, f32, f32), vertical: bool) -> Vec<f32> {
    let (x, y, w, h) = region;
    if !grid.valid(w) {
        return Vec::new();
    }
    let edges = |bands: Vec<(f32, f32)>| bands.into_iter().flat_map(|(s, l)| [s, s + l]).collect();
    match *grid {
        Grid::Off => Vec::new(),
        Grid::Square { spacing, major_every } => {
            let (start, len) = if vertical { (x, w) } else { (y, h) };
            square_lines(start, len, spacing, major_every).into_iter().map(|(p, _)| p).collect()
        }
        Grid::Columns { count, gutter, margin } if vertical => edges(columns(x, w, count, gutter, margin)),
        Grid::Rows { count, height, gutter, margin } if !vertical => edges(rows(y, h, count, height, gutter, margin)),
        Grid::Columns { .. } | Grid::Rows { .. } => Vec::new(),
    }
}

const LINE: Color = Color::rgba(0xFF2D551F);
const MAJOR: Color = Color::rgba(0xFF2D5547);
const COLUMN: Color = Color::rgba(0xFF2D551A);

/// 在区域 `(x, y, w, h)` 里画网格；线 1 个物理像素粗。
pub fn push(grid: &Grid, region: (f32, f32, f32, f32), scale: f32, out: &mut Vec<Prim>) {
    let (x, y, w, h) = region;
    if !grid.valid(w) {
        return;
    }
    let hair = 1.0 / scale;
    let mut quad = |x, y, w, h, color| out.push(Prim::Quad { rect: Rect::new(x, y, w, h), color });
    match *grid {
        Grid::Off => {}
        Grid::Square { spacing, major_every } => {
            for (p, major) in square_lines(x, w, spacing, major_every) {
                quad(p, y, hair, h, if major { MAJOR } else { LINE });
            }
            for (p, major) in square_lines(y, h, spacing, major_every) {
                quad(x, p, w, hair, if major { MAJOR } else { LINE });
            }
        }
        Grid::Columns { count, gutter, margin } => {
            for (cx, cw) in columns(x, w, count, gutter, margin) {
                quad(cx, y, cw, h, COLUMN);
            }
        }
        Grid::Rows { count, height, gutter, margin } => {
            // 行间距为 0 时相邻的行连成一片，隔行涂色才看得出分界
            for (i, (ry, rh)) in rows(y, h, count, height, gutter, margin).into_iter().enumerate() {
                if gutter > 0.0 || i % 2 == 0 {
                    quad(x, ry, w, rh, COLUMN);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absurd_column_count_draws_nothing() {
        let grid = Grid::Columns { count: 1_000_000, gutter: 0.0, margin: 0.0 };
        let region = (0.0, 0.0, 1920.0, 1080.0);
        assert!(stops(&grid, region, true).is_empty(), "手改出上百万列不吸附");
        let mut out = Vec::new();
        push(&grid, region, 2.0, &mut out);
        assert!(out.is_empty(), "也不画");
    }

    #[test]
    fn square_lines_every_spacing_with_majors() {
        let lines = square_lines(0.0, 40.0, 8.0, 4);
        assert_eq!(lines.iter().map(|l| l.0).collect::<Vec<_>>(), vec![0.0, 8.0, 16.0, 24.0, 32.0, 40.0]);
        assert_eq!(lines.iter().filter(|l| l.1).map(|l| l.0).collect::<Vec<_>>(), vec![0.0, 32.0]);
        assert!(square_lines(0.0, 40.0, 0.5, 0).is_empty(), "间距太小视为无效");
    }

    #[test]
    fn square_lines_start_at_region_origin() {
        let lines = square_lines(100.0, 20.0, 8.0, 0);
        assert_eq!(lines.iter().map(|l| l.0).collect::<Vec<_>>(), vec![100.0, 108.0, 116.0]);
    }

    #[test]
    fn columns_fill_width_with_gutters_and_margins() {
        // 1000 宽，12 列，gutter 24、margin 24：列宽 (1000 - 48 - 264) / 12 = 57.333…
        let cols = columns(0.0, 1000.0, 12, 24.0, 24.0);
        assert_eq!(cols.len(), 12);
        assert!((cols[0].0 - 24.0).abs() < 1e-3);
        let last = cols[11];
        assert!((last.0 + last.1 - 976.0).abs() < 1e-3, "最后一列右边贴着右边距");
        assert!((cols[1].0 - (cols[0].0 + cols[0].1 + 24.0)).abs() < 1e-3);
    }

    #[test]
    fn invalid_columns_draw_nothing() {
        assert!(columns(0.0, 100.0, 12, 24.0, 24.0).is_empty(), "放不下");
        assert!(
            stops(&Grid::Columns { count: 0, gutter: 0.0, margin: 0.0 }, (0.0, 0.0, 100.0, 100.0), true).is_empty()
        );
    }

    #[test]
    fn stops_follow_axis() {
        let g = Grid::Square { spacing: 10.0, major_every: 0 };
        assert_eq!(stops(&g, (5.0, 0.0, 20.0, 30.0), true), vec![5.0, 15.0, 25.0]);
        assert_eq!(stops(&g, (5.0, 0.0, 20.0, 30.0), false), vec![0.0, 10.0, 20.0, 30.0]);
        let c = Grid::Columns { count: 2, gutter: 10.0, margin: 0.0 };
        assert_eq!(stops(&c, (0.0, 0.0, 110.0, 50.0), true), vec![0.0, 50.0, 60.0, 110.0]);
        assert!(stops(&c, (0.0, 0.0, 110.0, 50.0), false).is_empty(), "列栅格没有横线");
    }

    #[test]
    fn fixed_height_rows_fill_between_margins() {
        // 区域从 y=100 起高 200，上下边距 10、行高 40、行间距 8：(180 + 8) / 48 = 3.9 → 3 行
        let r = rows(100.0, 200.0, 0, 40.0, 8.0, 10.0);
        assert_eq!(r, vec![(110.0, 40.0), (158.0, 40.0), (206.0, 40.0)]);
        assert_eq!(rows(100.0, 200.0, 2, 40.0, 8.0, 10.0).len(), 2, "写了行数就只画这么多");
        assert_eq!(rows(100.0, 200.0, 9, 40.0, 8.0, 10.0).len(), 3, "行数多于放得下的只画放得下的");
        assert_eq!(rows(0.0, 88.0, 0, 44.0, 0.0, 0.0), vec![(0.0, 44.0), (44.0, 44.0)], "正好排满，最后一行贴底");
        assert!(rows(0.0, 30.0, 0, 44.0, 0.0, 0.0).is_empty(), "一行都放不下");
        assert!(rows(0.0, 100.0, 0, 0.5, 0.0, 0.0).is_empty(), "行高太小视为无效");
    }

    #[test]
    fn stretch_rows_match_column_math() {
        assert_eq!(rows(0.0, 110.0, 2, 0.0, 10.0, 0.0), vec![(0.0, 50.0), (60.0, 50.0)]);
        assert!(rows(0.0, 110.0, 0, 0.0, 10.0, 0.0).is_empty(), "铺满模式要写行数");
        assert_eq!(rows(0.0, 1e9, 100_000_000, 0.0, 0.0, 0.0).len(), MAX_ROWS as usize, "行数写成上亿也有上限");
    }

    #[test]
    fn row_stops_are_horizontal_only() {
        let g = Grid::Rows { count: 0, height: 44.0, gutter: 0.0, margin: 0.0 };
        assert_eq!(stops(&g, (0.0, 20.0, 300.0, 100.0), false), vec![20.0, 64.0, 64.0, 108.0]);
        assert!(stops(&g, (0.0, 20.0, 300.0, 100.0), true).is_empty(), "行栅格没有竖线");
        let bad = Grid::Rows { count: 3, height: -4.0, gutter: 0.0, margin: 0.0 };
        assert!(stops(&bad, (0.0, 0.0, 300.0, 100.0), false).is_empty(), "负行高不画");
    }

    #[test]
    fn rows_parse_with_missing_fields_and_old_kinds_still_parse() {
        let hand: Grid = serde_json::from_str(r#"{"kind":"rows","height":48}"#).unwrap();
        assert_eq!(hand, Grid::Rows { count: 0, height: 48.0, gutter: 0.0, margin: 0.0 });
        let old: Grid = serde_json::from_str(r#"{"kind":"columns","count":12,"gutter":24,"margin":24}"#).unwrap();
        assert_eq!(old, Grid::Columns { count: 12, gutter: 24.0, margin: 24.0 });
        assert!(Grid::Rows { count: 0, height: 44.0, gutter: 0.0, margin: 0.0 }.label().contains("44pt 行"));
    }

    #[test]
    fn presets_cycle_and_custom_restarts() {
        assert_eq!(Grid::Off.next(), Grid::Square { spacing: 8.0, major_every: 8 });
        let columns = Grid::Columns { count: 12, gutter: 24.0, margin: 24.0 };
        let rows = Grid::Rows { count: 0, height: 44.0, gutter: 0.0, margin: 0.0 };
        assert_eq!(columns.next(), rows, "列栅格之后是行栅格");
        assert_eq!(rows.next(), Grid::Off);
        assert_eq!(Grid::Square { spacing: 5.0, major_every: 0 }.next(), Grid::Square { spacing: 8.0, major_every: 8 });
        let json = serde_json::to_string(&columns).unwrap();
        assert!(json.contains("\"kind\":\"columns\""));
        assert!(serde_json::to_string(&rows).unwrap().contains("\"kind\":\"rows\""));
    }

    #[test]
    fn scaled_multiplies_lengths_not_counts() {
        let g = Grid::Columns { count: 12, gutter: 24.0, margin: 24.0 };
        assert_eq!(g.scaled(0.5), Grid::Columns { count: 12, gutter: 12.0, margin: 12.0 });
        assert_eq!(
            Grid::Square { spacing: 8.0, major_every: 8 }.scaled(0.5),
            Grid::Square { spacing: 4.0, major_every: 8 }
        );
        let rows = Grid::Rows { count: 3, height: 44.0, gutter: 8.0, margin: 0.0 };
        assert_eq!(rows.scaled(2.0), Grid::Rows { count: 3, height: 88.0, gutter: 16.0, margin: 0.0 });
    }
}
