//! 内嵌的 Lucide 图标（ISC 许可，见 assets/icons/LICENSE），换成画布能直接描的 SVG 路径数据。
//!
//! Lucide 图标都是 24×24、只描边（2pt 宽、圆头圆角、不填充），元素只有 path、circle、rect、line；
//! 这里把后三种也换成路径数据，画的时候按图标颜色描在画布上（`stroke`）。和其他图元画在同一块画布里，
//! 前后顺序和场景一致，不用为图标单独开元素。

use std::collections::HashMap;
use std::sync::LazyLock;

use nsh_core::canvas::{LineCap, LineJoin};
use nsh_core::prelude::*;

/// Lucide 图标的坐标边长。
const VIEW_BOX: f32 = 24.0;
const STROKE: f32 = 2.0;

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        const SOURCES: &[(&str, &str)] = &[
            $(($name, include_str!(concat!("../../assets/icons/", $name, ".svg"))),)*
        ];
    };
}

icons!(
    "mouse-pointer-2",
    "separator-vertical",
    "separator-horizontal",
    "square-dashed",
    "ruler-dimension-line",
    "eye",
    "eye-off",
    "magnet",
    "zoom-in",
    "lock",
    "lock-open",
    "trash",
    "x",
    "grip-vertical",
    "grip-horizontal",
    "undo-2",
    "minimize-2",
    "maximize-2",
    "rotate-cw",
    "triangle-alert",
    "pin",
    "move",
    "image",
    "layout-grid",
    "camera",
    "settings-2",
    "pencil-line",
    "redo-2",
    // 截图工具条和标注面板（scene::capture、scene::annotate）
    "check",
    "copy",
    "download",
    "scan-text",
    "square",
    "circle",
    "move-up-right",
    "minus",
    "plus",
    "pencil",
    "highlighter",
    "list-ordered",
    "type",
    "grid-2x2",
    // 设置窗侧栏（ui::settings）
    "command",
    "info",
);

/// 图标名 → 各元素的路径数据（24×24 坐标）。
static PATHS: LazyLock<HashMap<&'static str, Vec<String>>> =
    LazyLock::new(|| SOURCES.iter().map(|(name, svg)| (*name, svg_paths(svg))).collect());

/// 图标的 SVG 原文：原生控件（`platform::text_panel`）直接拿它做图。
pub fn svg(name: &str) -> Option<&'static str> {
    SOURCES.iter().find(|(n, _)| *n == name).map(|(_, svg)| *svg)
}

/// 在 `painter` 上以 (x, y) 为左上角、`size` 为边长描出图标。不认识的图标名什么都不画（记一笔）。
pub fn stroke(mut painter: Painter, name: &str, x: f32, y: f32, size: f32, color: Rgba) -> Painter {
    let Some(paths) = PATHS.get(name) else {
        log::warn!("没有内嵌图标 {name}");
        return painter;
    };
    let k = size / VIEW_BOX;
    painter = painter
        .save()
        .translate(px(x), px(y))
        .scale(k, k)
        .stroke_color(color)
        .line_width(px(STROKE))
        .line_cap(LineCap::Round)
        .line_join(LineJoin::Round)
        .line_dash(&[]);
    for d in paths {
        painter = painter.stroke_svg(d);
    }
    painter.restore()
}

/// 一个 SVG 文档里各图形元素的路径数据。只认 Lucide 用到的四种元素，别的忽略。
fn svg_paths(svg: &str) -> Vec<String> {
    let mut out = Vec::new();
    for tag in svg.split('<').skip(1) {
        let tag = tag.split('>').next().unwrap_or_default();
        let name = tag.split_whitespace().next().unwrap_or_default();
        let num = |attr: &str| number(tag, attr);
        let d = match name {
            "path" => attr(tag, "d").map(str::to_owned),
            "circle" => {
                let (cx, cy, r) = (num("cx"), num("cy"), num("r"));
                Some(format!("M{} {cy}A{r} {r} 0 1 0 {} {cy}A{r} {r} 0 1 0 {} {cy}Z", cx - r, cx + r, cx - r))
            }
            "line" => Some(format!("M{} {}L{} {}", num("x1"), num("y1"), num("x2"), num("y2"))),
            "rect" => {
                Some(rect_path(num("x"), num("y"), num("width"), num("height"), attr(tag, "rx"), attr(tag, "ry")))
            }
            _ => None,
        };
        out.extend(d);
    }
    out
}

/// 圆角矩形的路径数据；`rx`、`ry` 只给一个时另一个取同值（同 SVG）。
fn rect_path(x: f32, y: f32, w: f32, h: f32, rx: Option<&str>, ry: Option<&str>) -> String {
    let parse = |v: Option<&str>| v.and_then(|v| v.parse::<f32>().ok());
    let (rx, ry) = match (parse(rx), parse(ry)) {
        (Some(rx), Some(ry)) => (rx, ry),
        (Some(r), None) | (None, Some(r)) => (r, r),
        (None, None) => (0.0, 0.0),
    };
    let (rx, ry) = (rx.min(w / 2.0), ry.min(h / 2.0));
    if rx <= 0.0 || ry <= 0.0 {
        return format!("M{x} {y}H{}V{}H{x}Z", x + w, y + h);
    }
    let (r, b) = (x + w, y + h);
    format!(
        "M{} {y}H{}A{rx} {ry} 0 0 1 {r} {}V{}A{rx} {ry} 0 0 1 {} {b}H{}A{rx} {ry} 0 0 1 {x} {}V{}A{rx} {ry} 0 0 1 {} {y}Z",
        x + rx,
        r - rx,
        y + ry,
        b - ry,
        r - rx,
        x + rx,
        b - ry,
        y + ry,
        x + rx,
    )
}

/// 标签里 `name="…"` 的值（属性名前必须是空白，`x` 不会匹配到 `rx`）。
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let key = format!("{name}=\"");
    let mut from = 0;
    while let Some(at) = tag[from..].find(&key) {
        let start = from + at;
        let preceded = tag[..start].chars().next_back().is_some_and(char::is_whitespace);
        if preceded {
            let value = &tag[start + key.len()..];
            return value.split('"').next();
        }
        from = start + key.len();
    }
    None
}

fn number(tag: &str, name: &str) -> f32 {
    attr(tag, name).and_then(|v| v.parse().ok()).unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_converts_each_shape() {
        for (name, svg) in SOURCES {
            let shapes = svg.split('<').skip(1).filter(|t| !t.starts_with("svg") && !t.starts_with('/')).count();
            let paths = svg_paths(svg);
            assert!(!paths.is_empty(), "{name}");
            assert_eq!(paths.len(), shapes, "{name}：有不认识的元素");
        }
    }

    #[test]
    fn shapes_become_path_data() {
        let svg = r#"<svg><circle cx="12" cy="13" r="3" /><line x1="2" x2="22" y1="12" y2="12" />
            <rect width="18" height="10" x="3" y="4" rx="2" /><rect width="4" height="4" x="1" y="1" /></svg>"#;
        assert_eq!(
            svg_paths(svg),
            vec![
                "M9 13A3 3 0 1 0 15 13A3 3 0 1 0 9 13Z",
                "M2 12L22 12",
                "M5 4H19A2 2 0 0 1 21 6V12A2 2 0 0 1 19 14H5A2 2 0 0 1 3 12V6A2 2 0 0 1 5 4Z",
                "M1 1H5V5H1Z",
            ]
        );
    }

    #[test]
    fn attribute_names_match_whole_words() {
        let tag = r#"rect width="18" x="3" rx="2" ry="1""#;
        assert_eq!(attr(tag, "x"), Some("3"));
        assert_eq!(attr(tag, "rx"), Some("2"));
        assert_eq!(attr(tag, "y"), None);
    }
}
