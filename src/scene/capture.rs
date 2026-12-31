//! 截图模式的场景：选区外压暗、高亮 / 选区描边、手柄、尺寸标签、操作提示和选区旁的工具条。
//! 状态在 `ruler::region_capture`，这里只决定画什么；工具条按钮的位置交回覆盖层判断点击。

use super::annotate::{self, icon_cell, tooltip};
use crate::model::annotation::{COLORS, Kind as AnnotationKind, WIDTHS};
use crate::model::geom::Rect;
use crate::model::labels::{LABEL_H, estimate_width};
use crate::ruler::{CaptureButton, PanelItem, Phase, Ruler, Screen};
use crate::scene::{Border, Color, DARK, FloatId, Prim, Scene, label, rect};

const DIM: Color = Color::rgba(0x00000059);
const ACCENT: Color = Color::rgb(0x0A84FF);
const HIGHLIGHT_FILL: Color = Color::rgba(0x0A84FF1F);
const HANDLE: f32 = 7.0;
const BAR_GAP: f32 = 8.0;
/// 工具条：一排图标按钮，尺寸同浮动工具栏（`toolbar.rs`）。
const CELL: f32 = 28.0;
const CELL_GAP: f32 = 2.0;
const SEP_W: f32 = 9.0;
const ROW_PAD: f32 = 6.0;
const ROW_H: f32 = CELL + 2.0 * ROW_PAD;
const ROW_BG: Color = Color::rgba(0x1C1C1EF2);
/// 选了标注种类后，工具条下面多出的一小排：颜色、粗细、清空（和标注工具的面板同一套按钮）。
const OPT_H: f32 = 30.0;
const ITEM_H: f32 = 22.0;

pub type Buttons = Vec<(Rect, CaptureButton)>;

/// 截图模式下这块屏要画的东西；不在截图模式时什么都不加。
pub fn push(r: &Ruler, index: usize, screen: &Screen, scene: &mut Scene) {
    if r.region_preparing() {
        if index == r.pointer.map_or_else(|| r.chrome_screen(), |p| p.screen) {
            let text = crate::tr!("正在截取屏幕… · Esc 取消", "Capturing the screen… · Esc to cancel");
            let at = hint_rect(r, index, screen, &[], estimate_width(text));
            scene.float_one(FloatId::CaptureHint, Some(label(at, text.to_owned(), DARK)));
        }
        return;
    }
    let Some(phase) = r.region_phase() else { return };
    let size = screen.size();
    let out = &mut scene.prims;
    let (shown, kind) = match phase {
        Phase::Hover { target } => (target.map(|(s, level, rect)| (s, rect, Some(level.label()))), Kind::Highlight),
        Phase::Drawing { screen, rect, moved, .. } => (moved.then_some((screen, rect, None)), Kind::Region),
        Phase::Selected { screen, rect, .. } => (Some((screen, rect, None)), Kind::Selected),
    };
    let here = shown.filter(|(s, ..)| *s == index);
    match here {
        Some((_, sel, _)) => out.extend(dim_around(sel, size)),
        None => out.push(rect(0.0, 0.0, size.0, size.1, DIM)),
    }
    let pointer_here = r.pointer.is_some_and(|p| p.screen == index);
    // 提示条要避开的：选区和工具条
    let mut avoid = Vec::new();
    if let Some((_, sel, level)) = here {
        avoid.push(sel);
        if kind == Kind::Highlight {
            out.push(rect(sel.0, sel.1, sel.2, sel.3, HIGHLIGHT_FILL));
        }
        out.extend(border(sel, if kind == Kind::Highlight { 2.0 } else { 1.0 }, ACCENT));
        if kind == Kind::Selected {
            out.extend(handles(sel));
        }
        let m = r.metrics(screen);
        let dims = format!("{} × {}", m.length(r.unit(), sel.2), m.length(r.unit(), sel.3));
        let text = level.map_or(dims.clone(), |l| format!("{l} · {dims}"));
        out.push(label(size_label_rect(sel, &text, screen), text, DARK));
        if kind == Kind::Selected {
            let grabbing = matches!(phase, Phase::Selected { grab: Some(_), .. });
            if !grabbing {
                avoid.extend(tools(r, index, sel, screen, scene));
            }
        }
    }
    if pointer_here || here.is_some() {
        let text = if r.gap_hover().is_some() || r.gap_drag().is_some() {
            crate::tr!("拖动数字，沿着线挪位置 · Esc 放回去", "Drag the number along the line · Esc puts it back")
        } else if r.placement.is_some() || r.hover.is_some() || r.drag.is_some() {
            crate::tr!(
                "单击放参考线 · ⇧ 换成横线 · 拖动从中心框选 · 贴着线拖动移线 · 双击或右键删线 · ⌘Z 撤销",
                "Click to place a guide · ⇧ for a horizontal one · drag to select from the center · drag a guide to move it · double-click or right-click deletes it · ⌘Z undo"
            )
        } else {
            hint(phase, r.region_ocr(), r.capture_annotating())
        };
        let at = hint_rect(r, index, screen, &avoid, estimate_width(text));
        scene.float_one(FloatId::CaptureHint, Some(label(at, text.to_owned(), DARK)));
    }
}

/// 提示条：默认底部居中；压住选区或工具条、而顶部空着时放顶部（工具栏在顶部时放到它下面）。
/// 选区铺满全屏时哪儿都会压，留在底部。
fn hint_rect(r: &Ruler, index: usize, screen: &Screen, avoid: &[(f32, f32, f32, f32)], w: f32) -> Rect {
    let size = screen.size();
    let x = ((size.0 - w) / 2.0).max(4.0);
    let bottom = Rect { x, y: size.1 - 44.0, w, h: LABEL_H };
    // 工具栏隐藏时 toast 画在顶部第一排（见 `toolbar_model::chrome`），提示条放第二排
    let first_row = if r.toolbar_anchor().is_none() { 34.0 } else { 0.0 };
    let mut top = Rect { y: screen.top_safe + 8.0 + first_row, ..bottom };
    if let Some(f) = r.toolbar_anchor().filter(|_| r.toolbar_screen() == Some(index)) {
        let (ty, th) = ((f.y - screen.frame.y) as f32, f.h as f32);
        let tx = (f.x - screen.frame.x) as f32;
        if overlaps(top, (tx, ty, f.w as f32, th)) {
            top.y = ty + th + 8.0;
        }
    }
    let hits = |at: Rect| avoid.iter().any(|a| overlaps(at, *a));
    if hits(bottom) && !hits(top) { top } else { bottom }
}

fn overlaps(a: Rect, b: (f32, f32, f32, f32)) -> bool {
    a.x < b.0 + b.2 && b.0 < a.x + a.w && a.y < b.1 + b.3 && b.1 < a.y + a.h
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Highlight,
    Region,
    Selected,
}

fn hint(phase: Phase, ocr: bool, annotating: bool) -> &'static str {
    match phase {
        Phase::Selected { .. } if annotating => crate::tr!(
            "画标注：拖动或单击 · 1–9 换种类 · 滚轮改粗细 · ⌘Z 撤销 · ⌘⌫ 清空 · 右键 / Esc 退一步 · Return 确认",
            "Annotating: drag or click · 1–9 switch kind · scroll for weight · ⌘Z undo · ⌘⌫ clear · right-click / Esc steps back · Return confirms"
        ),
        Phase::Hover { .. } if ocr => crate::tr!(
            "识别文字：单击高亮部分或拖出区域，马上识别 · 滚轮换大小 · ⌘A 整屏 · Esc 退出",
            "Recognize text: click a highlight or drag a region to read it at once · scroll to resize the target · ⌘A full screen · Esc exits"
        ),
        Phase::Hover { .. } => crate::tr!(
            "单击选中高亮部分 · 拖动框选 · 滚轮换大小 · ⌥ 单击放参考线 · Return 直接截高亮部分 · ⌘A 整屏 · Esc 退出",
            "Click a highlight to select · drag a region · scroll to resize the target · ⌥-click places a guide · Return captures it · ⌘A full screen · Esc exits"
        ),
        Phase::Selected { .. } if ocr => crate::tr!(
            "拖手柄调整 · 方向键移动 · Return / 双击识别文字 · 右键重选 · Esc 退出",
            "Handles adjust · arrows move · Return / double-click recognizes text · right-click reselects · Esc exits"
        ),
        Phase::Drawing { .. } => crate::tr!(
            "⇧ 正方形 · ⌥ 从中心 · 按住空格移动 · ⌘ 关吸附",
            "⇧ square · ⌥ from center · hold Space to move · ⌘ turns off Snap"
        ),
        Phase::Selected { .. } => crate::tr!(
            "1–9 画标注 · 拖手柄调整 · 方向键移动 · ⌥ 单击放参考线 · Return / 双击确认 · ⌘T 钉住 · 右键重选 · Esc 退出",
            "1–9 annotate · handles adjust · arrows move · ⌥-click places a guide · Return / double-click confirms · ⌘T pins · right-click reselects · Esc exits"
        ),
    }
}

/// 选区以外的四块压暗。
fn dim_around(sel: (f32, f32, f32, f32), size: (f32, f32)) -> Vec<Prim> {
    let (x, y, w, h) = sel;
    let c = DIM;
    vec![
        rect(0.0, 0.0, size.0, y, c),
        rect(0.0, y + h, size.0, (size.1 - y - h).max(0.0), c),
        rect(0.0, y, x, h, c),
        rect(x + w, y, (size.0 - x - w).max(0.0), h, c),
    ]
}

/// 描在选区外侧的边，不盖住选区边缘的像素。
fn border(sel: (f32, f32, f32, f32), t: f32, c: Color) -> Vec<Prim> {
    let (x, y, w, h) = sel;
    vec![
        rect(x - t, y - t, w + 2.0 * t, t, c),
        rect(x - t, y + h, w + 2.0 * t, t, c),
        rect(x - t, y, t, h, c),
        rect(x + w, y, t, h, c),
    ]
}

/// 四角和四边中点的手柄：白底蓝边小方块。
fn handles(sel: (f32, f32, f32, f32)) -> Vec<Prim> {
    let (x, y, w, h) = sel;
    let half = HANDLE / 2.0;
    [(0.0, 0.0), (0.5, 0.0), (1.0, 0.0), (0.0, 0.5), (1.0, 0.5), (0.0, 1.0), (0.5, 1.0), (1.0, 1.0)]
        .into_iter()
        .map(|(fx, fy)| Prim::Rect {
            rect: Rect::new(x + w * fx - half, y + h * fy - half, HANDLE, HANDLE),
            fill: Color::rgb(0xFFFFFF),
            radius: 0.0,
            border: Some(Border { width: 1.0, color: ACCENT }),
        })
        .collect()
}

/// 尺寸标签：选区左上角外侧，上面放不下（顶部安全区）时放进选区里；贴着屏幕右边时往左挪，不出屏。
fn size_label_rect(sel: (f32, f32, f32, f32), text: &str, screen: &Screen) -> Rect {
    let w = estimate_width(text);
    let above = sel.1 - LABEL_H - 6.0;
    let y = if above >= screen.top_safe { above } else { sel.1 + 6.0 };
    let x = sel.0.min(screen.size().0 - w - 4.0).max(4.0);
    Rect { x, y, w, h: LABEL_H }
}

/// 工具条上的一格。
#[derive(Clone, Copy, PartialEq)]
enum Slot {
    Button(CaptureButton),
    Sep,
}

/// 工具条的按钮顺序：标注种类 | 撤销重做 | 识别文字、钉住、保存 | 取消、复制（主按钮放最后）。
/// F4 进来的识别文字模式不能画标注，识别文字是主按钮。
fn slots(ocr: bool) -> Vec<Slot> {
    use CaptureButton as B;
    let b = Slot::Button;
    if ocr {
        return vec![b(B::Pin), b(B::Save), b(B::Copy), Slot::Sep, b(B::Cancel), b(B::Ocr)];
    }
    let mut out: Vec<Slot> = AnnotationKind::ALL.iter().map(|k| b(B::Annotate(PanelItem::Kind(*k)))).collect();
    out.extend([Slot::Sep, b(B::Undo), b(B::Redo), Slot::Sep]);
    out.extend([b(B::Ocr), b(B::Pin), b(B::Save), Slot::Sep, b(B::Cancel), b(B::Copy)]);
    out
}

fn slot_w(slot: Slot) -> f32 {
    if slot == Slot::Sep { SEP_W } else { CELL }
}

fn row_width(slots: &[Slot]) -> f32 {
    slots.iter().map(|s| slot_w(*s)).sum::<f32>() + CELL_GAP * slots.len().saturating_sub(1) as f32 + 2.0 * ROW_PAD
}

/// 工具条（`h` 含选了种类后的第二排）放哪：选区下方；放不下放上方，让开尺寸标签、不压进刘海和菜单栏；
/// 再放不下放进选区底部。水平右对齐选区，夹在屏内。
fn bar_origin(sel: (f32, f32, f32, f32), (w, h): (f32, f32), (sw, sh): (f32, f32), top_safe: f32) -> (f32, f32) {
    let below = sel.1 + sel.3 + BAR_GAP;
    let above = sel.1 - LABEL_H - 6.0 - BAR_GAP - h;
    let y = if below + h <= sh - 4.0 {
        below
    } else if above >= top_safe + 4.0 {
        above
    } else {
        (sel.1 + sel.3 - h - BAR_GAP).max(4.0)
    };
    (((sel.0 + sel.2 - w).clamp(4.0, (sw - w - 4.0).max(4.0))), y)
}

/// 选区旁的工具条：一排图标按钮，选了标注种类后下面多一小排颜色、粗细、清空；悬停的按钮旁显示说明。
/// 返回它们占的矩形（提示条要让开）。
fn tools(
    r: &Ruler,
    index: usize,
    sel: (f32, f32, f32, f32),
    screen: &Screen,
    scene: &mut Scene,
) -> Vec<(f32, f32, f32, f32)> {
    let ocr = r.region_ocr();
    let slots = slots(ocr);
    let w = row_width(&slots);
    let options = r.capture_annotating();
    let block_h = ROW_H + if options { 4.0 + OPT_H } else { 0.0 };
    let (x, y) = bar_origin(sel, (w, block_h), screen.size(), screen.top_safe);
    let pointer = r.pointer.filter(|p| p.screen == index).map(|p| p.local);
    let mut hovered: Option<(CaptureButton, Rect)> = None;
    let kind_on = options.then_some(r.annotate.kind);
    scene.float(FloatId::CaptureTools, |s| {
        s.prims.push(Prim::Rect {
            rect: Rect::new(x, y, w, ROW_H),
            fill: ROW_BG,
            radius: 10.0,
            border: Some(Border { width: 1.0, color: Color::rgba(0xFFFFFF26) }),
        });
        let mut cx = x + ROW_PAD;
        for slot in slots {
            let sw = slot_w(slot);
            let at = Rect { x: cx, y: y + ROW_PAD, w: sw, h: CELL };
            match slot {
                Slot::Sep => {
                    let line = rect(at.x + (SEP_W - 1.0) / 2.0, at.y + 4.0, 1.0, CELL - 8.0, Color::rgba(0xFFFFFF33));
                    s.prims.push(line);
                }
                Slot::Button(button) => {
                    let over = pointer.is_some_and(|p| at.contains(p));
                    if over {
                        hovered = Some((button, at));
                    }
                    s.prims.extend(cell(r, button, at, kind_on, ocr, over));
                    s.buttons.push((at, button));
                }
            }
            cx += sw + CELL_GAP;
        }
    });
    // 整排最后加：点在按钮之间的缝里时吞掉，不落到下面去重选区域；有第二排时连两排之间的缝一起吞
    let swallow_h = if options { ROW_H + 4.0 } else { ROW_H };
    scene.buttons.push((Rect { x, y, w, h: swallow_h }, CaptureButton::Annotate(PanelItem::Background)));
    let mut taken = vec![(x, y, w, ROW_H)];
    if options {
        scene.float(FloatId::CaptureOptions, |s| {
            taken.push(options_row(r, (x + w, y + ROW_H + 4.0), pointer, s, &mut hovered));
        });
    }
    // 下面有第二排时说明放上方，免得盖住颜色
    let tip = hovered.and_then(|(b, at)| Some(tooltip(&tip(b)?, at, screen, options)));
    scene.float_one(FloatId::CaptureTip, tip);
    taken
}

/// 工具条上的一个按钮。
fn cell(
    r: &Ruler,
    button: CaptureButton,
    at: Rect,
    kind_on: Option<AnnotationKind>,
    ocr: bool,
    over: bool,
) -> Option<Prim> {
    const ICON: u32 = 0xF2F2F7;
    let (icon, tint, active) = match button {
        CaptureButton::Annotate(item) => return annotate::panel_item(r, item, at, kind_on, over),
        CaptureButton::Undo => ("undo-2", ICON, false),
        CaptureButton::Redo => ("redo-2", ICON, false),
        CaptureButton::Ocr => ("scan-text", ICON, ocr),
        CaptureButton::Pin => ("pin", ICON, false),
        CaptureButton::Save => ("download", ICON, false),
        CaptureButton::Cancel => ("x", ICON, false),
        CaptureButton::Copy if !ocr => ("check", ICON, true),
        CaptureButton::Copy => ("copy", ICON, false),
    };
    let cell = if active {
        // 主按钮：实心蓝底，悬停也不变
        icon_cell(icon, at, 0xFFFFFF, true, false)
    } else {
        icon_cell(icon, at, tint, false, over)
    };
    Some(Prim::Button(cell))
}

/// 第二排：颜色、粗细、清空，右边和工具条对齐（`right_top` 是工具条右下角往下 4pt）。返回它占的矩形。
fn options_row(
    r: &Ruler,
    right_top: (f32, f32),
    pointer: Option<(f32, f32)>,
    scene: &mut Scene,
    hovered: &mut Option<(CaptureButton, Rect)>,
) -> (f32, f32, f32, f32) {
    let mut items: Vec<(PanelItem, f32)> = (0..COLORS.len()).map(|i| (PanelItem::Color(i), ITEM_H)).collect();
    items.extend((0..WIDTHS.len()).map(|i| (PanelItem::Weight(i), ITEM_H + 6.0)));
    items.push((PanelItem::Clear, ITEM_H + 4.0));
    let gap = 4.0;
    let w = items.iter().map(|(_, w)| w).sum::<f32>() + gap * (items.len() - 1) as f32 + 12.0;
    let (x, y) = (right_top.0 - w, right_top.1);
    scene.prims.push(Prim::Rect { rect: Rect::new(x, y, w, OPT_H), fill: ROW_BG, radius: 7.0, border: None });
    let mut cx = x + 6.0;
    let cy = y + (OPT_H - ITEM_H) / 2.0;
    for (item, iw) in items {
        let at = Rect { x: cx, y: cy, w: iw, h: ITEM_H };
        let over = pointer.is_some_and(|p| at.contains(p));
        if over {
            *hovered = Some((CaptureButton::Annotate(item), at));
        }
        scene.prims.extend(annotate::panel_item(r, item, at, None, over));
        scene.buttons.push((at, CaptureButton::Annotate(item)));
        cx += iw + gap;
    }
    scene.buttons.push((Rect { x, y, w, h: OPT_H }, CaptureButton::Annotate(PanelItem::Background)));
    (x, y, w, OPT_H)
}

/// 工具条按钮的说明：名字加键。
fn tip(button: CaptureButton) -> Option<String> {
    Some(match button {
        CaptureButton::Annotate(item) => return annotate::panel_tip(item, true),
        CaptureButton::Undo => crate::tr!("撤销  ⌘Z", "Undo  ⌘Z").into(),
        CaptureButton::Redo => crate::tr!("重做  ⇧⌘Z", "Redo  ⇧⌘Z").into(),
        CaptureButton::Ocr => {
            crate::tr!("识别文字  ⌘O（⇧⌘C 直接复制）", "Recognize text  ⌘O (⇧⌘C copies it right away)").into()
        }
        CaptureButton::Pin => crate::tr!("钉到屏幕  ⌘T / 中键", "Pin on screen  ⌘T / middle-click").into(),
        CaptureButton::Save => crate::tr!("复制并存文件  ⌘S", "Copy and save a file  ⌘S").into(),
        CaptureButton::Cancel => crate::tr!("取消  Esc", "Cancel  Esc").into(),
        CaptureButton::Copy => crate::tr!("复制截图  ⌘C", "Copy screenshot  ⌘C").into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbar_is_one_short_row() {
        // 不随语言变（全是图标），1024 宽的屏也放得下
        let w = row_width(&slots(false));
        assert!(w <= 560.0, "{w}");
        assert!(row_width(&slots(true)) < w);
        assert_eq!(ROW_H, 40.0);
    }

    #[test]
    fn toolbar_goes_below_then_above_the_size_label_then_inside() {
        let screen = (1512.0, 982.0);
        let w = row_width(&slots(false));
        // 下方放得下：贴在选区下方，右边和选区对齐
        let sel = (300.0, 200.0, 600.0, 300.0);
        assert_eq!(bar_origin(sel, (w, ROW_H), screen, 38.0), (900.0 - w, 508.0));
        // 选区到了底部：放上方，整块在尺寸标签上面
        let sel = (300.0, 400.0, 600.0, 560.0);
        let (_, y) = bar_origin(sel, (w, ROW_H), screen, 38.0);
        assert!(y + ROW_H <= sel.1 - LABEL_H - 6.0, "{y}");
        // 上下都放不下：放进选区底部
        let sel = (0.0, 40.0, 1512.0, 942.0);
        let (x, y) = bar_origin(sel, (w, ROW_H), screen, 38.0);
        assert_eq!(y, sel.1 + sel.3 - ROW_H - BAR_GAP);
        assert!(x + w <= screen.0 - 4.0);
        // 选区很窄、贴着左边：不出屏
        assert_eq!(bar_origin((10.0, 100.0, 40.0, 40.0), (w, ROW_H), screen, 38.0).0, 4.0);
    }
}
