//! 像素分析：在截屏像素里找边缘（吸附用），以及沿一条参考线检查哪些边缘对齐、差多少。
//! 坐标全部是所在显示器的物理像素；「边界 b」指像素 b-1 与像素 b 之间的那条缝。

use crate::model::guides::Axis;

/// 从截屏里拷出来的一块矩形像素（RGB），带它在整屏中的位置。
#[derive(Clone, Debug)]
pub struct Region {
    pub x0: usize,
    pub y0: usize,
    pub w: usize,
    pub h: usize,
    pub px: Vec<[u8; 3]>,
}

impl Region {
    /// 整屏坐标下的像素；越界返回 None。
    pub fn get(&self, x: usize, y: usize) -> Option<[u8; 3]> {
        if x < self.x0 || y < self.y0 || x >= self.x0 + self.w || y >= self.y0 + self.h {
            return None;
        }
        Some(self.px[(y - self.y0) * self.w + (x - self.x0)])
    }

    /// 横跨边界 `b` 的颜色差：`along` 是沿线方向的坐标（竖线时是 y）。
    fn contrast_at(&self, axis: Axis, b: usize, along: usize) -> Option<u8> {
        if b == 0 {
            return None;
        }
        let (a, c) = match axis {
            Axis::Vertical => (self.get(b - 1, along)?, self.get(b, along)?),
            Axis::Horizontal => (self.get(along, b - 1)?, self.get(along, b)?),
        };
        Some(contrast(a, c))
    }
}

/// 两个像素的差：三个通道里最大的绝对差，同亮度不同色相的边也能检出。
pub fn contrast(a: [u8; 3], b: [u8; 3]) -> u8 {
    (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0)
}

/// 吸附：在光标附近找离 `cursor`（物理像素，可带小数）最近的边界。
/// 竖线找竖直的边（沿 x 扫），取光标所在行及上下各一行的平均差值，抑制单像素噪点。
/// 抗锯齿边会出现连续两三个像素的渐变，只取梯度的局部最大处。
pub fn nearest_edge(region: &Region, axis: Axis, cursor: (f32, f32), radius: usize, threshold: u8) -> Option<usize> {
    let (pos, along) = match axis {
        Axis::Vertical => (cursor.0, cursor.1),
        Axis::Horizontal => (cursor.1, cursor.0),
    };
    let along = along.max(0.0) as usize;
    let center = pos.max(0.0).round() as usize;
    let lo = center.saturating_sub(radius).max(1);
    let hi = center + radius;

    let strength = |b: usize| -> u32 {
        let rows = along.saturating_sub(1)..=along + 1;
        let (sum, n) =
            rows.filter_map(|r| region.contrast_at(axis, b, r)).fold((0u32, 0u32), |(s, n), c| (s + c as u32, n + 1));
        sum.checked_div(n).unwrap_or(0)
    };

    let mut best: Option<(usize, f32, u32)> = None;
    for b in lo..=hi {
        let g = strength(b);
        if g < threshold as u32 || g < strength(b - 1) || g < strength(b + 1) {
            continue;
        }
        let dist = (b as f32 - pos).abs();
        let better = match best {
            None => true,
            Some((_, d, s)) => dist < d || (dist == d && g > s),
        };
        if better {
            best = Some((b, dist, g));
        }
    }
    best.map(|(b, _, _)| b)
}

/// 智能测距：从像素 `from` 出发沿一个方向逐个走，遇到与起点颜色差 ≥ `threshold` 的像素就停，返回那条边界。
/// `axis` 与 `nearest_edge` 一致：竖线方向（Vertical）表示找竖直的边、沿 x 走。
/// 和起点比而不是和相邻像素比：渐变背景不会被误当成边，抗锯齿边缘停在第一个明显变色的像素。
/// 走出这块像素都没变色时返回 None。
pub fn scan_until_change(
    region: &Region,
    axis: Axis,
    from: (usize, usize),
    forward: bool,
    threshold: u8,
) -> Option<usize> {
    let start = region.get(from.0, from.1)?;
    let (pos, along) = match axis {
        Axis::Vertical => (from.0, from.1),
        Axis::Horizontal => (from.1, from.0),
    };
    let pixel = |p: usize| match axis {
        Axis::Vertical => region.get(p, along),
        Axis::Horizontal => region.get(along, p),
    };
    if forward {
        // 像素 p 变色 → 边界在 p（p-1 与 p 之间）
        (pos + 1..)
            .map_while(|p| pixel(p).map(|c| (p, c)))
            .find(|(_, c)| contrast(start, *c) >= threshold)
            .map(|(p, _)| p)
    } else {
        // 像素 p 变色 → 边界在 p+1
        (0..pos)
            .rev()
            .map_while(|p| pixel(p).map(|c| (p, c)))
            .find(|(_, c)| contrast(start, *c) >= threshold)
            .map(|(p, _)| p + 1)
    }
}

/// 从 `seed`（整屏物理像素）出发，把和它颜色差 < `threshold` 的相连像素都圈进来，返回外接矩形 (x0, y0, x1, y1)，右下不含。
/// 截图模式认元素用：光标停在按钮底色上就圈出整个按钮，文字是按钮里的洞，不影响外接矩形。
/// 圈到了这块像素的边上就返回 None：要么是比取样范围还大的区域，要么扫到了屏幕边，都不算一个元素。
pub fn flood_bounds(region: &Region, seed: (usize, usize), threshold: u8) -> Option<(usize, usize, usize, usize)> {
    let start = region.get(seed.0, seed.1)?;
    let (w, h) = (region.w, region.h);
    let local = (seed.0 - region.x0, seed.1 - region.y0);
    let mut seen = vec![false; w * h];
    let mut stack = vec![local];
    seen[local.1 * w + local.0] = true;
    let (mut x0, mut y0, mut x1, mut y1) = (local.0, local.1, local.0, local.1);
    while let Some((x, y)) = stack.pop() {
        if x == 0 || y == 0 || x + 1 == w || y + 1 == h {
            return None;
        }
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        for (nx, ny) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
            let i = ny * w + nx;
            if !seen[i] && contrast(start, region.px[i]) < threshold {
                seen[i] = true;
                stack.push((nx, ny));
            }
        }
    }
    Some((x0 + region.x0, y0 + region.y0, x1 + 1 + region.x0, y1 + 1 + region.y0))
}

/// 沿线连续的一段：这一段里边缘都落在 `boundary + offset` 上。`start..end` 是沿线方向的物理像素。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub start: usize,
    pub end: usize,
    pub offset: i32,
}

/// 对齐检查：沿着位于 `boundary` 的参考线逐行（竖线）或逐列（横线）找 ±`max_offset` 内最近的边，
/// 把相同偏移的连续段合并，丢掉短于 `min_run` 的（多半是文字笔画）。offset 为 0 表示正好对齐。
pub fn alignment_runs(
    region: &Region,
    axis: Axis,
    boundary: usize,
    max_offset: usize,
    threshold: u8,
    min_run: usize,
) -> Vec<Run> {
    let (start, len) = match axis {
        Axis::Vertical => (region.y0, region.h),
        Axis::Horizontal => (region.x0, region.w),
    };
    let lo = boundary.saturating_sub(max_offset).max(1);
    let hi = boundary + max_offset;

    let offset_at = |along: usize| -> Option<i32> {
        (lo..=hi)
            .filter(|&b| region.contrast_at(axis, b, along).is_some_and(|c| c >= threshold))
            .map(|b| b as i32 - boundary as i32)
            .min_by_key(|o| (o.abs(), *o))
    };

    let mut runs = Vec::new();
    let mut current: Option<Run> = None;
    for along in start..start + len {
        let offset = offset_at(along);
        match (&mut current, offset) {
            (Some(run), Some(o)) if run.offset == o => run.end = along + 1,
            _ => {
                if let Some(run) = current.take() {
                    runs.push(run);
                }
                current = offset.map(|o| Run { start: along, end: along + 1, offset: o });
            }
        }
    }
    runs.extend(current);
    runs.retain(|r| r.end - r.start >= min_run);
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: [u8; 3] = [255, 255, 255];
    const DARK: [u8; 3] = [30, 30, 30];

    /// 造一块 w×h 的图：x >= edge_x 的列是深色（一条竖直边在边界 edge_x 上）。
    fn vertical_edge(w: usize, h: usize, edge_x: usize) -> Region {
        let px = (0..h).flat_map(|_| (0..w).map(move |x| if x >= edge_x { DARK } else { WHITE })).collect();
        Region { x0: 0, y0: 0, w, h, px }
    }

    #[test]
    fn flood_bounds_encloses_same_colored_area() {
        // 20×20 白底，(5..15, 4..10) 是深色按钮，按钮里 (8..12, 6..8) 是白字
        let (w, h) = (20, 20);
        let mut px = vec![WHITE; w * h];
        for y in 4..10 {
            for x in 5..15 {
                px[y * w + x] = if (8..12).contains(&x) && (6..8).contains(&y) { WHITE } else { DARK };
            }
        }
        let r = Region { x0: 100, y0: 200, w, h, px };
        assert_eq!(flood_bounds(&r, (106, 205), 24), Some((105, 204, 115, 210)), "按钮底色：圈出整个按钮，字是洞");
        assert_eq!(flood_bounds(&r, (109, 206), 24), Some((108, 206, 112, 208)), "字上：只圈到字");
        assert_eq!(flood_bounds(&r, (101, 201), 24), None, "白底连到取样边上：不算元素");
        assert_eq!(flood_bounds(&r, (50, 50), 24), None, "种子不在这块像素里");
    }

    #[test]
    fn finds_nearest_vertical_edge() {
        let r = vertical_edge(40, 10, 20);
        assert_eq!(nearest_edge(&r, Axis::Vertical, (23.0, 5.0), 8, 24), Some(20));
        assert_eq!(nearest_edge(&r, Axis::Vertical, (17.4, 5.0), 8, 24), Some(20));
        assert_eq!(nearest_edge(&r, Axis::Vertical, (5.0, 5.0), 8, 24), None, "超出半径");
        assert_eq!(nearest_edge(&r, Axis::Horizontal, (20.0, 5.0), 8, 24), None, "方向不对");
    }

    #[test]
    fn picks_the_closer_of_two_edges() {
        // 20..30 列是深色：边界 20 和 30 两条边
        let (w, h) = (50, 6);
        let px = (0..h).flat_map(|_| (0..w).map(|x| if (20..30).contains(&x) { DARK } else { WHITE })).collect();
        let r = Region { x0: 0, y0: 0, w, h, px };
        assert_eq!(nearest_edge(&r, Axis::Vertical, (27.0, 3.0), 12, 24), Some(30));
        assert_eq!(nearest_edge(&r, Axis::Vertical, (23.0, 3.0), 12, 24), Some(20));
    }

    #[test]
    fn antialiased_edge_snaps_to_strongest_step() {
        // 白 → 浅灰(1px) → 深色：梯度最大处在浅灰与深色之间
        let mut r = vertical_edge(40, 6, 21);
        for y in 0..6 {
            r.px[y * 40 + 20] = [200, 200, 200];
        }
        assert_eq!(nearest_edge(&r, Axis::Vertical, (19.0, 3.0), 8, 24), Some(21));
    }

    #[test]
    fn faint_edge_below_threshold_is_ignored() {
        let mut r = vertical_edge(40, 6, 20);
        r.px.iter_mut().for_each(|p| {
            if *p == DARK {
                *p = [245, 245, 245]
            }
        });
        assert_eq!(nearest_edge(&r, Axis::Vertical, (20.0, 3.0), 8, 24), None);
    }

    #[test]
    fn scan_stops_at_first_changed_pixel_both_ways() {
        // 20..30 列是深色：从白色的 5 出发向右停在 20；从深色的 25 出发两侧分别停在 20、30
        let (w, h) = (50, 3);
        let px = (0..h).flat_map(|_| (0..w).map(|x| if (20..30).contains(&x) { DARK } else { WHITE })).collect();
        let r = Region { x0: 0, y0: 0, w, h, px };
        assert_eq!(scan_until_change(&r, Axis::Vertical, (5, 1), true, 24), Some(20));
        assert_eq!(scan_until_change(&r, Axis::Vertical, (25, 1), false, 24), Some(20));
        assert_eq!(scan_until_change(&r, Axis::Vertical, (25, 1), true, 24), Some(30));
        assert_eq!(scan_until_change(&r, Axis::Vertical, (45, 1), false, 24), Some(30));
        assert_eq!(scan_until_change(&r, Axis::Vertical, (35, 1), true, 24), None, "走到区域尽头都没变色");
    }

    #[test]
    fn scan_ignores_gentle_gradient() {
        // 每列只比前一列暗 2：相邻差远低于阈值，但累计到第 13 列时与起点差 ≥ 24
        let (w, h) = (40, 1);
        let px = (0..h)
            .flat_map(|_| {
                (0..w).map(|x| {
                    let v = 255 - (x as u8) * 2;
                    [v, v, v]
                })
            })
            .collect();
        let r = Region { x0: 0, y0: 0, w, h, px };
        assert_eq!(scan_until_change(&r, Axis::Vertical, (0, 0), true, 24), Some(12));
    }

    #[test]
    fn scan_horizontal_axis_walks_rows() {
        let (w, h) = (3, 40);
        let px = (0..h).flat_map(|y| (0..w).map(move |_| if y >= 12 { DARK } else { WHITE })).collect();
        let r = Region { x0: 0, y0: 0, w, h, px };
        assert_eq!(scan_until_change(&r, Axis::Horizontal, (1, 3), true, 24), Some(12));
        assert_eq!(scan_until_change(&r, Axis::Horizontal, (1, 30), false, 24), Some(12));
    }

    #[test]
    fn alignment_runs_report_offsets_per_segment() {
        // 上半段边在 x=20（对齐），下半段边在 x=21（差 1px）
        let (w, h) = (40, 40);
        let px = (0..h)
            .flat_map(|y| {
                let edge = if y < 20 { 20 } else { 21 };
                (0..w).map(move |x| if x >= edge { DARK } else { WHITE })
            })
            .collect();
        let r = Region { x0: 0, y0: 0, w, h, px };
        let runs = alignment_runs(&r, Axis::Vertical, 20, 4, 24, 8);
        assert_eq!(runs, vec![Run { start: 0, end: 20, offset: 0 }, Run { start: 20, end: 40, offset: 1 }]);
    }

    #[test]
    fn short_runs_are_dropped() {
        let r = vertical_edge(40, 5, 22);
        assert!(alignment_runs(&r, Axis::Vertical, 20, 4, 24, 8).is_empty());
        assert_eq!(alignment_runs(&r, Axis::Vertical, 20, 4, 24, 5), vec![Run { start: 0, end: 5, offset: 2 }]);
    }

    #[test]
    fn horizontal_axis_scans_columns() {
        // y >= 12 为深色：一条水平边在边界 y=12
        let (w, h) = (30, 30);
        let px = (0..h).flat_map(|y| (0..w).map(move |_| if y >= 12 { DARK } else { WHITE })).collect();
        let r = Region { x0: 0, y0: 0, w, h, px };
        assert_eq!(nearest_edge(&r, Axis::Horizontal, (10.0, 14.0), 6, 24), Some(12));
        assert_eq!(alignment_runs(&r, Axis::Horizontal, 13, 3, 24, 10), vec![Run { start: 0, end: 30, offset: -1 }]);
    }
}
