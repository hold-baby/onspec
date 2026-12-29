//! 屏幕标注的场景：线条类是矢量层的折线和填充（斜线、箭头、手绘），文字和序号是标签；
//! 标注工具下另画选中框和工具栏旁的面板（种类、颜色、粗细、清空），面板按钮的位置交回覆盖层判断点击。

use crate::model::annotation::{self, Annotation, COLORS, HIGHLIGHT_ALPHA, Kind, WIDTHS};
use crate::model::geom::Rect;
use crate::model::labels::estimate_width;
use crate::ruler::{PanelItem, Ruler, Screen, Tool};
use crate::scene::{Border, Button, Color, FloatId, Glyph, Label, Prim, Scene, Weight};

const SELECTED: Color = Color::rgb(0x0A84FF);
const PANEL_BG: Color = Color::rgba(0x1C1C1EEB);
const PANEL_H: f32 = 30.0;
const ITEM_H: f32 = 22.0;
/// 椭圆按这么多段折线画。
const ELLIPSE_SEGMENTS: usize = 72;
/// 选中框的虚线：实 4pt、空 3pt。
const DASH: [f32; 2] = [4.0, 3.0];

pub type PanelHits = Vec<(Rect, PanelItem)>;

fn color(hex: u32, alpha: f32) -> Color {
    Color::rgb(hex).alpha(alpha)
}

/// 这块屏上的所有标注（含正在画的那个），以及标注工具下选中的那个的虚线框。
/// 线条、填充、马赛克在前（一层矢量），序号和文字在后。
pub fn push(r: &Ruler, screen: &Screen, quiet: bool, out: &mut Vec<Prim>) {
    let drawing = r.annotate.drawing.as_ref();
    let only_scratch = r.export_scratch_only() || r.capture_hides_markings();
    // 正在改的那条文字由输入条盖着显示，原来的先不画，免得两层字叠在一起
    let editing = r.text_entry_target();
    let here: Vec<&Annotation> = r
        .annotations
        .iter()
        .chain(drawing)
        .filter(|a| a.display == screen.key && (a.scratch || !only_scratch) && Some(a.id) != editing)
        .collect();
    if here.is_empty() {
        return;
    }
    let mut extras = Vec::new();
    for a in &here {
        shapes_of(a, out, &mut extras);
    }
    let selected = r.annotate.selected.filter(|_| !quiet && r.annotating());
    if let Some(a) = selected.and_then(|id| here.iter().find(|a| a.id == id)) {
        let (x, y, w, h) = a.bounds();
        let (x, y, w, h) = (x - 3.0, y - 3.0, w + 6.0, h + 6.0);
        out.push(Prim::Stroke {
            points: vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)],
            closed: true,
            width: 1.0,
            color: SELECTED,
            dash: Some(DASH),
        });
    }
    out.extend(extras);
}

/// 一个标注拆成笔画放进 `shapes`；序号和文字放进 `extras`。
fn shapes_of(a: &Annotation, shapes: &mut Vec<Prim>, extras: &mut Vec<Prim>) {
    let width = a.stroke();
    let c = color(a.color, a.opacity);
    let stroke =
        |points: Vec<(f32, f32)>, closed: bool, color: Color| Prim::Stroke { points, closed, width, color, dash: None };
    match a.kind {
        Kind::Rect if a.points.len() >= 2 => {
            shapes.push(stroke(a.outline(), true, c));
        }
        Kind::Ellipse if a.points.len() >= 2 => {
            let (x, y, w, h) = a.rect();
            let (cx, cy, rx, ry) = (x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0);
            let points = (0..ELLIPSE_SEGMENTS)
                .map(|i| {
                    let t = i as f32 / ELLIPSE_SEGMENTS as f32 * std::f32::consts::TAU;
                    (cx + rx * t.cos(), cy + ry * t.sin())
                })
                .collect();
            shapes.push(stroke(points, true, c));
        }
        Kind::Arrow if a.points.len() >= 2 => {
            let (from, to) = (a.points[0], a.points[1]);
            shapes.push(stroke(vec![from, annotation::arrow_shaft_end(from, to, width)], false, c));
            shapes.push(Prim::Fill { points: annotation::arrow_head(from, to, width).to_vec(), color: c });
        }
        Kind::Line | Kind::Pen if a.points.len() >= 2 => shapes.push(stroke(a.points.clone(), false, c)),
        Kind::Highlighter if a.points.len() >= 2 => {
            shapes.push(stroke(a.points.clone(), false, color(a.color, HIGHLIGHT_ALPHA * a.opacity)));
        }
        Kind::Number => extras.push(number(a)),
        Kind::Text => extras.push(text(a)),
        Kind::Mosaic if a.points.len() >= 2 => mosaic(a, shapes),
        // 还没拖出第二个点
        _ => {}
    }
}

/// 马赛克：色块铺满矩形；还没取色（正在拖）时是一块半透明灰，看得出范围。
fn mosaic(a: &Annotation, shapes: &mut Vec<Prim>) {
    let (x, y, w, h) = a.rect();
    let Some(m) = a.mosaic.as_ref().filter(|m| m.cols > 0 && m.rows > 0) else {
        shapes.push(Prim::Quad { rect: Rect::new(x, y, w, h), color: color(annotation::MOSAIC_FALLBACK, 0.85) });
        return;
    };
    let (cw, ch) = (w / m.cols as f32, h / m.rows as f32);
    for (i, &c) in m.colors.iter().enumerate() {
        let (col, row) = ((i % m.cols) as f32, (i / m.cols) as f32);
        // 往右下各多铺 0.5pt：相邻色块之间不露缝
        let rect = Rect::new(x + col * cw, y + row * ch, cw + 0.5, ch + 0.5);
        shapes.push(Prim::Quad { rect, color: color(c, 1.0) });
    }
}

/// 浅色（白、黄）上用深色字，否则白字。
fn ink_on(hex: u32) -> u32 {
    let (r, g, b) = ((hex >> 16) & 0xFF, (hex >> 8) & 0xFF, hex & 0xFF);
    if r * 299 + g * 587 + b * 114 > 150_000 { 0x1C1C1E } else { 0xFFFFFF }
}

fn number(a: &Annotation) -> Prim {
    let (x, y, d, _) = a.bounds();
    Prim::Badge {
        rect: Rect::new(x, y, d, d),
        fill: Color::rgb(a.color).fade(a.opacity),
        border: Border { width: 1.0, color: Color::rgba(0xFFFFFFCC).fade(a.opacity) },
        text: a.number.to_string(),
        size: d * 0.55,
        weight: Weight::Bold,
        fg: Color::rgb(ink_on(a.color)).fade(a.opacity),
    }
}

/// 文字衬底（0xRRGGBBAA）：浅色字（白、黄）配深底，其余配浅底，任何背景上都看得清。
pub fn text_backdrop(color: u32) -> u32 {
    if ink_on(color) == 0x1C1C1E { 0x1C1C1ED9 } else { 0xFFFFFFD9 }
}

/// 文字：带一层半透明底。
fn text(a: &Annotation) -> Prim {
    let (x, y, w, h) = a.text_box();
    Prim::Label(Label {
        x,
        y,
        h,
        min_w: w,
        pad_x: 6.0,
        radius: 4.0,
        bg: Color::rgba(text_backdrop(a.color)).fade(a.opacity),
        fg: Color::rgb(a.color).fade(a.opacity),
        size: a.text_size(),
        weight: Weight::Medium,
        text: a.text.clone(),
    })
}

/// 标注工具下贴着工具栏画的面板：只画在工具栏所在的屏上（工具栏隐藏时画在光标所在屏的顶部）。
/// 种类按钮直接显示数字键，悬停显示名字。
pub fn panel(r: &Ruler, index: usize, screen: &Screen, scene: &mut Scene) {
    if !(r.editing() && r.tool == Tool::Annotate && !r.capturing() && !r.exporting()) {
        return;
    }
    if index != r.chrome_screen() {
        return;
    }
    let Rect { x, y, w, .. } = panel_rect(r, screen);
    let pointer = r.pointer.filter(|p| p.screen == index).map(|p| p.local);
    let mut hovered = None;
    scene.float(FloatId::Panel, |s| {
        s.prims.push(Prim::Rect { rect: Rect::new(x, y, w, PANEL_H), fill: PANEL_BG, radius: 7.0, border: None });
        let mut cx = x + 6.0;
        let cy = y + (PANEL_H - ITEM_H) / 2.0;
        for (item, iw) in panel_items() {
            let at = Rect { x: cx, y: cy, w: iw, h: ITEM_H };
            let over = pointer.is_some_and(|p| at.contains(p));
            if over {
                hovered = Some((item, at));
            }
            s.prims.extend(panel_item(r, item, at, Some(r.annotate.kind), over));
            s.panel.push((at, item));
            cx += iw + PANEL_GAP;
        }
    });
    // 整块面板排在最后：点在按钮之间的缝、边上时吞掉，不落到下面去画标注
    scene.panel.push((Rect { x, y, w, h: PANEL_H }, PanelItem::Background));
    let tip = hovered.and_then(|(item, at)| Some(tooltip(&panel_tip(item, false)?, at, screen, false)));
    scene.float_one(FloatId::PanelTip, tip);
}

/// 面板上一个种类 / 清空按钮的宽度（图标）。
const KIND_W: f32 = 26.0;
const PANEL_GAP: f32 = 4.0;

fn panel_items() -> Vec<(PanelItem, f32)> {
    let mut items: Vec<(PanelItem, f32)> = Kind::ALL.iter().map(|k| (PanelItem::Kind(*k), KIND_W)).collect();
    items.extend((0..COLORS.len()).map(|i| (PanelItem::Color(i), ITEM_H)));
    items.extend((0..WIDTHS.len()).map(|i| (PanelItem::Weight(i), ITEM_H + 6.0)));
    items.push((PanelItem::Clear, KIND_W));
    items
}

/// 标注面板在 `screen` 上占的矩形（屏内坐标）。
pub fn panel_rect(r: &Ruler, screen: &Screen) -> Rect {
    let items = panel_items();
    let w = items.iter().map(|(_, w)| w).sum::<f32>() + PANEL_GAP * (items.len() - 1) as f32 + 12.0;
    let (x, y) = panel_origin(r, screen, w);
    Rect { x, y, w, h: PANEL_H }
}
/// 图标按钮的激活底色（和工具栏一致）、悬停底色、平时的底色（粗细按钮）。
const ICON_ACTIVE: Color = Color::rgba(0x0A84FFF2);
const ICON_HOVER: Color = Color::rgba(0xFFFFFF26);
const ICON_IDLE: Color = Color::rgba(0xFFFFFF14);
const ICON_TINT: u32 = 0xF2F2F7;

fn item_bg(active: bool, hovered: bool) -> Color {
    if active {
        ICON_ACTIVE
    } else if hovered {
        ICON_HOVER
    } else {
        ICON_IDLE
    }
}

/// 面板上的一个按钮（截图工具条也用）。`kind_on`：高亮哪个种类，None 时都不高亮（截图里还没开始画）。
/// 整块面板的背景项不画。
pub fn panel_item(r: &Ruler, item: PanelItem, at: Rect, kind_on: Option<Kind>, hovered: bool) -> Option<Prim> {
    Some(match item {
        PanelItem::Kind(kind) => {
            let key = Kind::ALL.iter().position(|&item| item == kind).map(|index| index as u8 + 1);
            Prim::Button(Button {
                glyph: Glyph::Icon { name: kind.icon(), color: Color::rgb(ICON_TINT), key },
                ..icon_cell(kind.icon(), at, ICON_TINT, kind_on == Some(kind), hovered)
            })
        }
        PanelItem::Color(i) => {
            let ring = if r.settings.annotate_color == i || hovered { 0xFFFFFFFF } else { 0xFFFFFF40 };
            Prim::Button(Button {
                rect: at,
                radius: 5.0,
                bg: Some(Color::rgb(COLORS[i])),
                border: Some(Border { width: 2.0, color: Color::rgba(ring) }),
                glyph: Glyph::None,
            })
        }
        // 一条横线示意粗细
        PanelItem::Weight(i) => Prim::Button(Button {
            rect: at,
            radius: 5.0,
            bg: Some(item_bg(r.settings.annotate_weight == i, hovered)),
            border: None,
            glyph: Glyph::Bar { thickness: WIDTHS[i], color: Color::rgb(0xFFFFFF) },
        }),
        PanelItem::Clear => Prim::Button(icon_cell("trash", at, ICON_TINT, false, hovered)),
        PanelItem::Background => return None,
    })
}

/// 一个图标按钮（Lucide 图标 16pt，见 `ui::icons`）：`active` 蓝底，悬停浅底，平时没有底（同工具栏）。
pub fn icon_cell(icon: &'static str, at: Rect, tint: u32, active: bool, hovered: bool) -> Button {
    Button {
        rect: at,
        radius: 6.0,
        bg: (active || hovered).then(|| item_bg(active, hovered)),
        border: None,
        glyph: Glyph::Icon { name: icon, color: Color::rgb(tint), key: None },
    }
}

/// 粗细档位的名字。
pub fn weight_name(weight: usize) -> &'static str {
    match weight {
        0 => crate::tr!("细", "Thin"),
        1 => crate::tr!("中", "Medium"),
        _ => crate::tr!("粗", "Thick"),
    }
}

/// 第 `i` 种颜色（`COLORS`）的名字。
pub fn color_name(i: usize) -> &'static str {
    let names = [
        crate::tr!("红", "Red"),
        crate::tr!("黄", "Yellow"),
        crate::tr!("绿", "Green"),
        crate::tr!("蓝", "Blue"),
        crate::tr!("白", "White"),
        crate::tr!("黑", "Black"),
    ];
    names.get(i).copied().unwrap_or_default()
}

/// 面板按钮的说明（截图工具条上同一批按钮也用）。
pub fn panel_tip(item: PanelItem, capturing: bool) -> Option<String> {
    Some(match item {
        PanelItem::Kind(kind) => kind.label().into(),
        PanelItem::Color(i) => crate::trf!("颜色：{}", "Color: {}", color_name(i)),
        PanelItem::Weight(i) => {
            crate::trf!(
                "粗细：{}（文字字号跟着变，滚轮也能调）",
                "Weight: {} (also sets text size; scrolling changes it too)",
                weight_name(i)
            )
        }
        PanelItem::Clear if capturing => {
            crate::tr!("清空截图上的标注  ⌘⌫", "Clear drawings on this capture  ⌘⌫").into()
        }
        PanelItem::Clear => crate::tr!("清空全部屏幕标注  ⌘⌫", "Clear all annotations  ⌘⌫").into(),
        PanelItem::Background => return None,
    })
}

/// 悬停说明：贴着 `anchor` 水平居中，`above` 时优先放上方，放不下换另一边；夹在屏内。
pub fn tooltip(text: &str, anchor: Rect, screen: &Screen, above: bool) -> Prim {
    let (sw, sh) = screen.size();
    let (w, h) = (estimate_width(text) + 8.0, TIP_H);
    let x = (anchor.x + anchor.w / 2.0 - w / 2.0).clamp(4.0, (sw - w - 4.0).max(4.0));
    let up = anchor.y - 6.0 - h;
    let down = anchor.y + anchor.h + 6.0;
    let fits_up = up >= screen.top_safe;
    let fits_down = down + h <= sh - 4.0;
    let y = if (above && fits_up) || !fits_down { up.max(0.0) } else { down };
    Prim::Label(Label {
        x,
        y,
        h,
        min_w: 0.0,
        pad_x: 10.0,
        radius: 6.0,
        bg: Color::rgba(0x1C1C1EF2),
        fg: Color::rgb(0xFFFFFF),
        size: 12.0,
        weight: Weight::Normal,
        text: text.to_owned(),
    })
}

const TIP_H: f32 = 24.0;

/// 面板放哪：工具栏横放时放在它右边同一行（放不下就放到下方提示条再往下），竖放时放在它右侧底部；
/// 工具栏不在屏幕上时放在顶部居中，让开第一排的 toast。
fn panel_origin(r: &Ruler, screen: &Screen, w: f32) -> (f32, f32) {
    let (sw, sh) = screen.size();
    let Some(f) = r.toolbar_anchor() else { return (((sw - w) / 2.0).max(4.0), screen.top_safe + 8.0 + 34.0) };
    let (tx, ty, tw, th) = ((f.x - screen.frame.x) as f32, (f.y - screen.frame.y) as f32, f.w as f32, f.h as f32);
    if r.settings.toolbar_vertical {
        let x = if tx + tw + 8.0 + w <= sw { tx + tw + 8.0 } else { (tx - 8.0 - w).max(4.0) };
        return (x, (ty + th - PANEL_H).clamp(0.0, sh - PANEL_H));
    }
    if tx + tw + 8.0 + w <= sw - 4.0 {
        return (tx + tw + 8.0, ty + (th - PANEL_H) / 2.0);
    }
    // 下方第一排是 toast / 按钮说明（见 `toolbar_model::chrome`），面板放第二排
    let below = ty + th + 8.0 + 34.0;
    let y = if below + PANEL_H <= sh { below } else { (ty - 8.0 - PANEL_H).max(0.0) };
    (tx.clamp(4.0, (sw - w - 4.0).max(4.0)), y)
}
