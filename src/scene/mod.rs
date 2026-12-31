//! 一块屏的覆盖层要画的全部内容：纯数据，和界面框架无关，可比较、可单测。
//!
//! `overlay_scene` 从 `Ruler` 算出这块屏的 `Scene`：分三层，线（参考线、对齐标记、尺寸线、测量框）在下，
//! 标签在中，放大镜和工具栏附属界面在上。所有标签都经 `labels::Placer` 摆放：避开光标、屏幕顶部安全区和彼此。
//! 怎么画由界面层决定（`ui::paint`）。

pub mod annotate;
pub mod capture;
pub mod clothesline;
pub mod line;
pub mod loupe;
pub mod measure;

use std::ops::Range;

use crate::model::geom::{Cursor, Rect};
use crate::model::grid;
use crate::model::guides::{Axis, GUIDE_COLORS};
use crate::model::images::Image;
use crate::model::labels::{LABEL_H, Placer, around_cursor, estimate_width};
use crate::model::toolbar_model;
use crate::ruler::{DesignButton, LineHit, Ruler, Screen, Tool};

/// sRGB 颜色，各分量 0–1，直通（非预乘）alpha。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    /// 0xRRGGBB，不透明。
    pub const fn rgb(hex: u32) -> Self {
        Self::rgba((hex << 8) | 0xFF)
    }

    /// 0xRRGGBBAA。
    pub const fn rgba(hex: u32) -> Self {
        let [r, g, b, a] = hex.to_be_bytes();
        Self { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: a as f32 / 255.0 }
    }

    /// 换掉 alpha。
    pub const fn alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    /// 在原来的 alpha 上再乘一层透明度。
    pub const fn fade(self, opacity: f32) -> Self {
        Self { a: self.a * opacity, ..self }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Border {
    pub width: f32,
    pub color: Color,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Normal,
    Medium,
    Bold,
}

/// 单行文字带底色（标签、悬停说明、toast、文字标注）：左上角和高度定好，宽度按文字撑开，不小于 `min_w`；
/// 文字竖直居中，左右留 `pad_x`。
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub x: f32,
    pub y: f32,
    pub h: f32,
    pub min_w: f32,
    pub pad_x: f32,
    pub radius: f32,
    pub bg: Color,
    pub fg: Color,
    pub size: f32,
    pub weight: Weight,
    pub text: String,
}

/// 按钮格中间画什么。
#[derive(Clone, Debug, PartialEq)]
pub enum Glyph {
    None,
    /// 16pt 的图标（`assets/icons/<name>.svg`）；`key` 是左下角的数字键提示。
    Icon {
        name: &'static str,
        color: Color,
        key: Option<u8>,
    },
    /// 粗细示意：居中一条横线，左右各留 5pt，两端圆头。
    Bar {
        thickness: f32,
        color: Color,
    },
}

/// 面板、截图工具条上的一个按钮。
#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    pub rect: Rect,
    pub radius: f32,
    pub bg: Option<Color>,
    pub border: Option<Border>,
    pub glyph: Glyph,
}

/// 放大镜的像素格：`cols × rows` 个物理像素，按行排，每格边长 `cell`（逻辑点）。
#[derive(Clone, Debug, PartialEq)]
pub struct PixelGrid {
    pub cols: usize,
    pub rows: usize,
    pub cell: f32,
    pub rgb: Vec<[u8; 3]>,
}

/// 放大镜：带边框的深色卡片，上面是像素格，下面几行读数（样式见 `loupe`）。
#[derive(Clone, Debug, PartialEq)]
pub struct LoupeBox {
    /// 整体（含边框和读数）。
    pub rect: Rect,
    pub border: Color,
    pub grid: PixelGrid,
    /// 盖在像素格上的：像素网格线、中心格描边、参考线位置。坐标相对像素格左上角。
    pub marks: Vec<(Rect, Color)>,
    pub footer: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Prim {
    /// 贯穿整屏的线：`pos` 是线左（上）沿，`width` 是粗细。
    Line {
        axis: Axis,
        pos: f32,
        width: f32,
        color: Color,
    },
    /// 矩形色块，边缘对齐物理像素；可带圆角和描边（描边画在矩形里面）。
    Rect {
        rect: Rect,
        fill: Color,
        radius: f32,
        border: Option<Border>,
    },
    /// 按原坐标画的实心矩形（网格线、马赛克色块），和 `Stroke`、`Fill` 同属矢量层。
    Quad {
        rect: Rect,
        color: Color,
    },
    /// 折线描边，端点和拐角都是圆的；`dash` 为 [实, 空] 的长度。
    Stroke {
        points: Vec<(f32, f32)>,
        closed: bool,
        width: f32,
        color: Color,
        dash: Option<[f32; 2]>,
    },
    /// 多边形填充。
    Fill {
        points: Vec<(f32, f32)>,
        color: Color,
    },
    Label(Label),
    /// 圆形底上居中一段文字（序号标注）。
    Badge {
        rect: Rect,
        fill: Color,
        border: Border,
        text: String,
        size: f32,
        weight: Weight,
        fg: Color,
    },
    Button(Button),
    /// 运行时生成的图，拉伸铺满 `rect`。
    Image {
        rect: Rect,
        image: Image,
        opacity: f32,
        /// 绕自己的中心顺时针转多少度。
        angle: f32,
    },
    Loupe(LoupeBox),
}

/// 浮在内容上面的界面：出现、消失时淡入淡出，上面按钮的底色渐变（`ui::fade`）。
/// 参考线、测量、标注、选区和压暗不算：它们是读数和取景用的，要马上到位。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloatId {
    DesignBar,
    DesignTip,
    /// 截图工具条，和选了标注种类后的第二排。
    CaptureTools,
    CaptureOptions,
    CaptureTip,
    /// 截图时屏幕底部（或顶部）的操作提示。
    CaptureHint,
    /// 标注工具的面板。
    Panel,
    PanelTip,
    Loupe,
    /// 晾衣绳的说明。
    LineTip,
    /// 工具栏按钮的说明、贴着工具栏的 toast。
    Chrome,
    /// 屏幕顶上的 toast。
    Announcement,
}

/// 一件浮着的界面：`prims` 是它在 `Scene::prims` 里的那一段。同一个 `id` 换了内容或位置时直接换，不淡。
#[derive(Clone, Debug, PartialEq)]
pub struct Float {
    pub id: FloatId,
    pub prims: Range<usize>,
}

/// 一块屏的覆盖层：要画的东西、光标样式，以及点击要用的区域（点击处理按画出来的位置判断）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub prims: Vec<Prim>,
    /// `prims` 里哪几段是浮着的界面，按先后排，互不重叠。
    pub floats: Vec<Float>,
    /// 这一帧要被截进图里：画面立刻到位，不留淡出到一半的东西。
    pub still: bool,
    pub cursor: Cursor,
    /// 可复制的标签：单击复制数值。
    pub hits: Vec<(Rect, String)>,
    /// 截图模式工具条的按钮。
    pub buttons: capture::Buttons,
    /// 标注面板的按钮。
    pub panel: annotate::PanelHits,
}

impl Scene {
    /// `add` 加进来的图元算一件浮着的界面；什么都没加时不算。
    pub(crate) fn float(&mut self, id: FloatId, add: impl FnOnce(&mut Self)) {
        let from = self.prims.len();
        add(self);
        if self.prims.len() > from {
            self.floats.push(Float { id, prims: from..self.prims.len() });
        }
    }

    /// 只有一个图元（或没有）的浮着的界面。
    pub(crate) fn float_one(&mut self, id: FloatId, prim: Option<Prim>) {
        self.float(id, |s| s.prims.extend(prim));
    }
}

/// 悬停、拖动时线两侧的光晕，和还没放下的预览线：颜色随参考线，只是淡一些。
const HALO_ALPHA: u32 = 0x45;
const PREVIEW_ALPHA: u32 = 0xB0;
const SELECTED: Color = Color::rgb(0x0A84FF);
const SNAPPED: Color = Color::rgb(0x30D158);
const ALIGNED: Color = Color::rgba(0x30D158C0);
const MISALIGNED: Color = Color::rgba(0xFF9F0AE0);

/// 参考线眼下的颜色（0xRRGGBB）。
pub(crate) fn guide_color(r: &Ruler) -> u32 {
    GUIDE_COLORS[r.settings.guide_color]
}

/// 标签配色。中性标签按背后亮度在深 / 浅两套之间切换（自动对比）。
#[derive(Clone, Copy)]
pub(crate) struct Tone {
    bg: Color,
    fg: Color,
}

pub(crate) const DARK: Tone = Tone { bg: Color::rgba(0x1C1C1EE6), fg: Color::rgba(0xFFFFFFFF) };
const LIGHT: Tone = Tone { bg: Color::rgba(0xF2F2F7EB), fg: Color::rgba(0x1C1C1EFF) };
pub(crate) const BLUE: Tone = Tone { bg: Color::rgba(0x0A84FFF2), fg: Color::rgba(0xFFFFFFFF) };
const ORANGE: Tone = Tone { bg: MISALIGNED, fg: Color::rgba(0xFFFFFFFF) };
pub(crate) const TEAL: Tone = Tone { bg: Color::rgba(0x00A99FF2), fg: Color::rgba(0xFFFFFFFF) };

/// 自动对比：背后偏暗时用浅色标签，否则深色；读不到像素时用深色。
fn neutral(r: &Ruler, index: usize, rect: Rect) -> Tone {
    match r.luma_at(index, (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0)) {
        Some(luma) if luma < 0.45 => LIGHT,
        _ => DARK,
    }
}

/// 覆盖层上的标签（`rect` 来自 `Placer`，宽度只是估算，画的时候按文字撑开）。
pub(crate) fn label(rect: Rect, text: String, tone: Tone) -> Prim {
    Prim::Label(Label {
        x: rect.x,
        y: rect.y,
        h: LABEL_H,
        min_w: 0.0,
        pad_x: 6.0,
        radius: 4.0,
        bg: tone.bg,
        fg: tone.fg,
        size: 11.5,
        weight: Weight::Normal,
        text,
    })
}

/// 放好一个标签加进 `labels`，返回它的矩形。`fixed` 见 `Placer::place_fixed`。
pub(crate) fn place_label(
    placer: &mut Placer,
    labels: &mut Vec<Prim>,
    text: String,
    tone: Tone,
    fixed: bool,
    candidates: &dyn Fn(f32) -> Vec<(f32, f32)>,
) -> Rect {
    let w = estimate_width(&text);
    let cands = candidates(w);
    let rect = if fixed { placer.place_fixed(w, LABEL_H, &cands) } else { placer.place(w, LABEL_H, &cands) };
    labels.push(label(rect, text, tone));
    rect
}

/// 没有圆角、描边的矩形色块。
pub(crate) fn rect(x: f32, y: f32, w: f32, h: f32, fill: Color) -> Prim {
    Prim::Rect { rect: Rect::new(x, y, w, h), fill, radius: 0.0, border: None }
}

fn line(axis: Axis, pos: f32, width: f32, color: Color) -> Prim {
    Prim::Line { axis, pos, width, color }
}

/// 这块屏的覆盖层要画的全部内容。
pub fn overlay_scene(r: &Ruler, index: usize) -> Scene {
    use FloatId::{Announcement, Chrome, LineTip};
    let mut scene = Scene { still: r.exporting(), ..Scene::default() };
    let Some(screen) = r.screens.get(index) else { return scene };
    let (width, height) = screen.size();
    if let Some(image) = r.region_preview(index) {
        scene.prims.push(Prim::Image {
            rect: Rect::new(0.0, 0.0, width, height),
            image: image.clone(),
            opacity: 1.0,
            angle: 0.0,
        });
    }
    // 截一张只带截图上标注的图：参考线、测量框、屏幕标注都不画（见 `Ruler::export_scratch_only`）
    if r.export_scratch_only() {
        annotate::push(r, screen, true, &mut scene.prims);
        return scene;
    }
    if !r.visible {
        // 隐藏时覆盖层上只剩 toast（用快捷键的人唯一的反馈）。截图那一帧连它也不画：这个窗口会被
        // 截进去（冻结底图要和它合成，见 `poll_export`），上一条 toast 正好压在选区上就会进图。
        if !r.exporting() {
            // 绳子不跟着藏（见 `Ruler::line_screen`），停在上面的说明照常出
            scene.float_one(LineTip, clothesline::tip(r, index, screen).filter(|_| r.toast_text().is_none()));
            scene.float_one(Chrome, toolbar_model::chrome(r, index, screen));
            scene.float_one(Announcement, toolbar_model::announcement(r, index, screen));
            scene.cursor = line_cursor(r, index, r.pointer.is_some_and(|p| p.screen == index)).unwrap_or(Cursor::Arrow);
        }
        return scene;
    }

    // Onspec 隐藏着时截图：截出来的图里没有参考线等标注，这时也不显示，看到的就是截到的
    if r.capture_hides_markings() {
        annotate::push(r, screen, false, &mut scene.prims);
        capture::push(r, index, screen, &mut scene);
        let mut placer =
            Placer::new((width, height), screen.top_safe, r.pointer.filter(|p| p.screen == index).map(|p| p.local));
        scene.float_one(FloatId::Loupe, loupe::loupe_prim(r, index, &mut placer, None));
        scene.float_one(Chrome, toolbar_model::chrome(r, index, screen));
        scene.float_one(Announcement, toolbar_model::announcement(r, index, screen));
        scene.cursor = cursor(r, index, r.pointer.is_some_and(|p| p.screen == index));
        return scene;
    }

    let scale = screen.scale;
    let hair = 1.0 / scale;
    let metrics = r.metrics(screen);
    let len = |v: f32| metrics.length(r.unit(), v);
    // 截图前的那一帧只留持久的标注：光标处的东西（预览线、放大镜、实时测距、提示）都不画
    let quiet = r.exporting();
    let pointer_here = r.pointer.filter(|p| p.screen == index && !quiet);
    let mut placer = Placer::new((width, height), screen.top_safe, pointer_here.map(|p| p.local));
    // 晾衣绳的窗口盖在这一层上面：标签绕开挂着的照片，顶部的标签还可以放到绳子下面
    let line_at = r.clothesline(index).map(|line| line.bounds());
    line_at.into_iter().for_each(|b| placer.block(b));
    let under = line_at.map(|b| b.y + b.h + 6.0);
    let (mut lines, mut labels) = (Vec::new(), Vec::new());

    let ink = guide_color(r);
    // 光标处正在放 / 拖的线
    let mut active: Option<(Axis, f32, bool)> = None;
    if let Some(p) = r.placement.filter(|p| p.screen == index && !quiet) {
        lines.push(line(
            p.axis,
            p.pos,
            hair,
            if p.snapped { SNAPPED } else { Color::rgba((ink << 8) | PREVIEW_ALPHA) },
        ));
        active = Some((p.axis, p.pos, p.snapped));
    } else if let Some(g) = r.drag.and_then(|id| r.guides.get(id)).filter(|g| g.display == screen.key) {
        active = Some((g.axis, g.pos, false));
    }
    if let (Some(p), Some((axis, pos, snapped))) = (pointer_here, active) {
        let text =
            format!("{} {}{}", axis.label(), len(pos), if snapped { crate::tr!(" · 吸附", " · snapped") } else { "" });
        let rect =
            place_label(&mut placer, &mut labels, text, DARK, false, &|w| around_cursor(p.local, w, LABEL_H).to_vec());
        scene.hits.push((rect, format!("{} {}", axis.label(), len(pos))));
    }

    // 放大镜（跟随模式）优先占位，标签绕开它
    let loupe = if quiet { None } else { loupe::loupe_prim(r, index, &mut placer, active) };

    measure::push(r, index, screen, pointer_here, &mut placer, &mut lines, &mut labels, &mut scene.hits);

    // 对齐检查：选中/拖动的线沿途哪些边正好对齐（绿），哪些差了几个像素（橙，标出差值）
    if let Some(a) = r.analysis.as_ref().filter(|_| !quiet)
        && let Some(guide) = r.guides.get(a.guide).filter(|g| g.display == screen.key)
    {
        for run in &a.runs {
            let offset = run.offset as f32 / scale;
            let (start, end) = (run.start as f32 / scale, run.end as f32 / scale);
            let color = if run.offset == 0 { ALIGNED } else { MISALIGNED };
            let at = guide.pos + offset;
            lines.push(match guide.axis {
                Axis::Vertical => rect(at - 1.0, start, 2.0 + hair, end - start, color),
                Axis::Horizontal => rect(start, at - 1.0, end - start, 2.0 + hair, color),
            });
            if run.offset != 0 {
                let mid = (start + end) / 2.0;
                let text = format!("{}{}", if offset > 0.0 { "+" } else { "−" }, len(offset.abs()));
                place_label(&mut placer, &mut labels, text, ORANGE, true, &|w| match guide.axis {
                    Axis::Vertical => vec![(at + 5.0, mid - LABEL_H / 2.0), (at - 5.0 - w, mid - LABEL_H / 2.0)],
                    Axis::Horizontal => vec![(mid - w / 2.0, at + 4.0), (mid - w / 2.0, at - 4.0 - LABEL_H)],
                });
            }
        }
    }

    // 参考线与坐标标签
    let top = screen.top_safe + 4.0;
    for guide in r.guides.on_display(&screen.key) {
        let selected = r.selected == Some(guide.id);
        if !quiet && (r.hover == Some(guide.id) || r.drag == Some(guide.id)) {
            lines.push(line(guide.axis, guide.pos - 2.0, 4.0 + hair, Color::rgba((ink << 8) | HALO_ALPHA)));
        }
        lines.push(line(guide.axis, guide.pos, hair, if selected { SELECTED } else { Color::rgb(ink) }));
        let bound = if guide.anchor.is_some() { crate::tr!(" · 随窗口", " · follows window") } else { "" };
        let text = format!("{} {}{bound}", guide.axis.label(), len(guide.pos));
        let pos = guide.pos;
        let w = estimate_width(&text);
        let mut candidates = match guide.axis {
            Axis::Vertical => vec![(pos + 4.0, top), (pos - 4.0 - w, top), (pos + 4.0, top + 22.0)],
            Axis::Horizontal => vec![(8.0, pos + 3.0), (8.0, pos - 3.0 - LABEL_H), (width - 8.0 - w, pos + 3.0)],
        };
        if let Some(y) = under.filter(|_| guide.axis == Axis::Vertical) {
            candidates.extend([(pos + 4.0, y), (pos - 4.0 - w, y)]);
        }
        let rect = placer.place_fixed(w, LABEL_H, &candidates);
        labels.push(label(rect, text, if selected { BLUE } else { neutral(r, index, rect) }));
    }

    // 相邻平行线间距
    for axis in [Axis::Vertical, Axis::Horizontal] {
        for (from, to) in r.guides.gaps(&screen.key, axis) {
            let mid = (from + to) / 2.0;
            let text = format!("{} {}", if axis == Axis::Vertical { "↔" } else { "↕" }, len(to - from));
            let w = estimate_width(&text);
            let mut candidates = match axis {
                Axis::Vertical => vec![(mid - w / 2.0, top + 24.0), (mid - w / 2.0, top + 46.0)],
                Axis::Horizontal => vec![(64.0, mid - LABEL_H / 2.0), (64.0, mid + 4.0)],
            };
            if let Some(y) = under.filter(|_| axis == Axis::Vertical) {
                candidates.push((mid - w / 2.0, y + 24.0));
            }
            let rect = placer.place_fixed(w, LABEL_H, &candidates);
            labels.push(label(rect, text, neutral(r, index, rect)));
        }
    }

    // 选中的测量框（网格画在框内）描蓝边
    let selected_box = r.box_tool.selected.filter(|_| !quiet);
    if let Some(b) = selected_box.and_then(|id| r.boxes.iter().find(|b| b.id == id && b.display == screen.key)) {
        let t = 2.0;
        lines.push(rect(b.x - t, b.y - t, b.w + 2.0 * t, t, SELECTED));
        lines.push(rect(b.x - t, b.y + b.h, b.w + 2.0 * t, t, SELECTED));
        lines.push(rect(b.x - t, b.y, t, b.h, SELECTED));
        lines.push(rect(b.x + b.w, b.y, t, b.h, SELECTED));
    }

    scene.cursor = cursor(r, index, pointer_here.is_some());
    scene.prims.extend(designs(r, index));
    grid::push(&r.screen_grid(), r.grid_region(index), scale, &mut scene.prims);
    scene.prims.extend(lines);
    annotate::push(r, screen, quiet, &mut scene.prims);
    scene.prims.extend(labels);
    design_bar(r, index, screen, &mut scene);
    capture::push(r, index, screen, &mut scene);
    annotate::panel(r, index, screen, &mut scene);
    scene.float_one(FloatId::Loupe, loupe);
    if !quiet {
        // toast 也可能让到绳子下面，说明等它说完再出
        scene.float_one(LineTip, clothesline::tip(r, index, screen).filter(|_| r.toast_text().is_none()));
        scene.float_one(Chrome, toolbar_model::chrome(r, index, screen));
        scene.float_one(Announcement, toolbar_model::announcement(r, index, screen));
    }
    scene
}

/// 叠着的设计稿和钉图，从后往前：差异模式下画差异图（还没算出来时先画原图），否则按透明度画原图。
/// 正从晾衣绳上飞过来的那张先不画，等它到位（见 `Ruler::design_arriving`）。
fn designs(r: &Ruler, index: usize) -> impl Iterator<Item = Prim> {
    let key = &r.screens[index].key;
    r.designs.iter().filter(move |d| d.visible && d.display == *key && !r.design_arriving(d)).map(|d| {
        let (image, rect, opacity) = match d.current_diff() {
            Some((diff, (x, y, w, h))) => (diff, Rect::new(x, y, w, h), 1.0),
            None => (&d.image, d.rect(), d.opacity),
        };
        Prim::Image { rect, image: image.clone(), opacity, angle: 0.0 }
    })
}

/// 图旁边的「移动」、透明度、「关闭」按钮（位置见 `ruler::design_bar`）。
fn design_bar(r: &Ruler, index: usize, screen: &Screen, scene: &mut Scene) {
    let mut tip = None;
    scene.float(FloatId::DesignBar, |s| tip = design_buttons(r, index, screen, &mut s.prims));
    scene.float_one(FloatId::DesignTip, tip);
}

/// 画那一条，交出光标停着的按钮的说明。
fn design_buttons(r: &Ruler, index: usize, screen: &Screen, out: &mut Vec<Prim>) -> Option<Prim> {
    let (bar, d) = (r.design_bar(index)?, r.current_design()?);
    out.push(Prim::Rect {
        rect: bar.rect,
        fill: Color::rgba(0x1C1C1EF2),
        radius: 8.0,
        border: Some(Border { width: 1.0, color: Color::rgba(0xFFFFFF26) }),
    });
    out.push(Prim::Badge {
        rect: bar.percent,
        fill: Color::rgba(0),
        border: Border { width: 0.0, color: Color::rgba(0) },
        text: format!("{}%", (d.opacity * 100.0).round()),
        size: 12.0,
        weight: Weight::Medium,
        fg: Color::rgb(BAR_INK),
    });
    let pointer = r.pointer.filter(|p| p.screen == index).map(|p| p.local);
    let mut tip = None;
    for (at, button) in bar.buttons {
        let over = pointer.is_some_and(|p| at.contains(p));
        let (icon, active, usable, text) = match button {
            DesignButton::Move => (
                "move",
                r.tool == Tool::Overlay,
                true,
                crate::tr!("按住拖动；方向键微调，滚轮缩放", "Drag to move; arrow keys nudge, scroll to zoom"),
            ),
            DesignButton::Fainter => (
                "minus",
                false,
                d.opacity > 0.1,
                crate::tr!(
                    "淡一点（在这里滚动，或在图上 ⌥ 滚轮）",
                    "Fainter (or scroll here, ⌥-scroll over the image)"
                ),
            ),
            DesignButton::Stronger => (
                "plus",
                false,
                d.opacity < 1.0,
                crate::tr!(
                    "实一点（在这里滚动，或在图上 ⌥ 滚轮）",
                    "More solid (or scroll here, ⌥-scroll over the image)"
                ),
            ),
            DesignButton::Close => ("x", false, true, crate::tr!("关闭图片", "Close image")),
        };
        let ink = if usable { BAR_INK } else { 0x7C7C80 };
        out.push(Prim::Button(annotate::icon_cell(icon, at, ink, active, over && usable)));
        if over {
            tip = Some(annotate::tooltip(text, at, screen, bar.tip_above));
        }
    }
    tip
}

const BAR_INK: u32 = 0xF2F2F7;

fn cursor(r: &Ruler, index: usize, here: bool) -> Cursor {
    if let Some(style) = r.region_cursor(index).or_else(|| r.annotate_cursor(index)) {
        return style;
    }
    let screen = &r.screens[index];
    if let Some(g) = r.drag.or(r.hover).and_then(|id| r.guides.get(id)).filter(|g| g.display == screen.key) {
        return match g.axis {
            Axis::Vertical => Cursor::ResizeLeftRight,
            Axis::Horizontal => Cursor::ResizeUpDown,
        };
    }
    if let Some(style) = line_cursor(r, index, here) {
        return style;
    }
    if here && r.editing() && r.tool == Tool::Overlay && r.placement.is_none() {
        let p = r.pointer.map(|p| p.local).unwrap_or_default();
        return if !r.on_design_bar(index, p) && r.design_wants_mouse(index, p) {
            Cursor::OpenHand
        } else {
            Cursor::Arrow
        };
    }
    if let Some(style) = r.box_cursor(index) {
        return style;
    }
    if r.placement.is_some() || (here && r.editing() && r.tool != Tool::Pointer) {
        Cursor::Crosshair
    } else {
        Cursor::Arrow
    }
}

/// 拖着晾衣绳、或光标在绳上时的光标。
fn line_cursor(r: &Ruler, index: usize, here: bool) -> Option<Cursor> {
    if r.line_dragging() {
        return Some(Cursor::ClosedHand);
    }
    let hit = r.pointer.filter(|_| here).and_then(|p| r.line_hit(index, p.local))?;
    Some(if matches!(hit, LineHit::Photo(_) | LineHit::Rope) { Cursor::OpenHand } else { Cursor::Arrow })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::store::{LoupeMode, Saved};
    use crate::platform::color::Picked;
    use crate::platform::mac;
    use crate::ruler::{DesignState, Loupe, Pointer, loupe_pixels};

    const KEY: &str = "screen-0";

    fn toast(text: &str) -> crate::ruler::Toast {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        crate::ruler::Toast { text: text.into(), until, place: crate::ruler::ToastPlace::Toolbar }
    }

    /// 一块 1512×982 的 Retina 屏，光标在屏中间。
    fn ruler() -> Ruler {
        let mut r = Ruler::new(Saved::default(), None);
        r.screens.push(Screen::for_test(KEY, mac::Rect { x: 0.0, y: 0.0, w: 1512.0, h: 982.0 }, 2.0));
        r.pointer = Some(Pointer { screen: 0, local: (756.0, 491.0) });
        r
    }

    #[test]
    fn selected_vertical_guide_is_one_line_and_one_coordinate_label() {
        let mut r = ruler();
        let id = r.guides.add(KEY, Axis::Vertical, 300.0);
        r.selected = Some(id);
        let scene = overlay_scene(&r, 0);
        let lines: Vec<&Prim> = scene.prims.iter().filter(|p| matches!(p, Prim::Line { .. })).collect();
        assert_eq!(lines, [&Prim::Line { axis: Axis::Vertical, pos: 300.0, width: 0.5, color: SELECTED }]);
        let labels: Vec<&Label> = scene
            .prims
            .iter()
            .filter_map(|p| match p {
                Prim::Label(l) => Some(l),
                _ => None,
            })
            .collect();
        assert_eq!(labels.len(), 1, "{labels:?}");
        assert!(labels[0].text.starts_with("x "), "{}", labels[0].text);
        assert_eq!((labels[0].bg, labels[0].x), (BLUE.bg, 304.0), "选中的线用蓝标签，贴在线右侧");
    }

    #[test]
    fn every_guide_and_the_preview_follow_the_chosen_color() {
        let mut r = ruler();
        r.guides.add(KEY, Axis::Vertical, 300.0);
        r.placement = Some(crate::ruler::Placement { screen: 0, axis: Axis::Vertical, pos: 700.0, snapped: false });
        let color_at = |r: &Ruler, at: f32| {
            overlay_scene(r, 0).prims.iter().find_map(|p| match p {
                Prim::Line { pos, color, .. } if *pos == at => Some(*color),
                _ => None,
            })
        };
        assert_eq!(color_at(&r, 300.0), Some(Color::rgb(0xFF2D55)), "默认还是红的");
        r.settings.guide_color = 1;
        assert_eq!(color_at(&r, 300.0), Some(Color::rgb(0xFFCC00)), "放好的线");
        assert_eq!(color_at(&r, 700.0), Some(Color::rgba(0xFFCC00B0)), "预览线同色，淡一些");
        r.placement.as_mut().unwrap().snapped = true;
        assert_eq!(color_at(&r, 700.0), Some(SNAPPED), "吸附仍是绿的");
        // 状态色不能拿来当参考线的颜色
        for state in [SELECTED, SNAPPED, ALIGNED, MISALIGNED] {
            let same = |c: &u32| {
                let c = Color::rgb(*c);
                (c.r, c.g, c.b) == (state.r, state.g, state.b)
            };
            assert!(!GUIDE_COLORS.iter().any(same));
        }
    }

    #[test]
    fn loupe_grid_covers_the_sampled_pixels() {
        let mut r = ruler();
        r.settings.loupe = LoupeMode::Follow;
        r.settings.loupe_zoom = 16;
        let n = loupe_pixels(16, 2.0);
        let color = Picked { rgb: [10, 20, 30], clipped: false };
        r.loupe =
            Some(Loupe { screen: 0, origin: (100, 100), n, pixels: vec![[10, 20, 30]; n * n], locked: false, color });
        let scene = overlay_scene(&r, 0);
        let loupes: Vec<&LoupeBox> = scene
            .prims
            .iter()
            .filter_map(|p| match p {
                Prim::Loupe(l) => Some(l),
                _ => None,
            })
            .collect();
        assert_eq!(loupes.len(), 1);
        let grid = &loupes[0].grid;
        assert_eq!((grid.cols, grid.rows), (n, n));
        assert_eq!(grid.cols * grid.rows, grid.rgb.len());
        assert_eq!(grid.cell, 8.0, "16× 在 2× 屏上一格 8pt");
        assert!(!loupes[0].rect.contains((756.0, 491.0)), "跟随模式避开光标");
    }

    #[test]
    fn selected_capture_region_dims_outside_and_has_eight_handles() {
        let mut r = ruler();
        r.select_region_for_test(0, (300.0, 200.0, 400.0, 300.0));
        let scene = overlay_scene(&r, 0);
        let dim = Color::rgba(0x00000059);
        let dimmed: Vec<Rect> = scene
            .prims
            .iter()
            .filter_map(|p| match p {
                Prim::Rect { rect, fill, .. } if *fill == dim => Some(*rect),
                _ => None,
            })
            .collect();
        assert_eq!(
            dimmed,
            [
                Rect::new(0.0, 0.0, 1512.0, 200.0),
                Rect::new(0.0, 500.0, 1512.0, 482.0),
                Rect::new(0.0, 200.0, 300.0, 300.0),
                Rect::new(700.0, 200.0, 812.0, 300.0),
            ]
        );
        let handles: Vec<Rect> = scene
            .prims
            .iter()
            .filter_map(|p| match p {
                Prim::Rect { rect, radius, border: Some(_), .. } if *radius == 0.0 => Some(*rect),
                _ => None,
            })
            .collect();
        assert_eq!(handles.len(), 8);
        assert!(handles.iter().all(|h| (h.w, h.h) == (7.0, 7.0)));
        assert_eq!(handles[0], Rect::new(296.5, 196.5, 7.0, 7.0), "左上角的手柄压在选区角上");
        assert!(!scene.buttons.is_empty(), "选好后有工具条");
    }

    #[test]
    fn difference_mode_draws_the_difference_image() {
        let mut r = ruler();
        r.designs = vec![DesignState::with_diff_for_test(KEY)];
        let design = &r.designs[0];
        let (diff, original) = (design.current_diff().unwrap().0.id, design.image.id);
        assert_ne!(diff, original);
        let images = |r: &Ruler| -> Vec<_> {
            overlay_scene(r, 0)
                .prims
                .into_iter()
                .filter_map(|p| match p {
                    Prim::Image { rect, image, opacity, .. } => Some((image.id, rect, opacity)),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(images(&r), [(diff, Rect::new(10.0, 20.0, 4.0, 2.0), 1.0)], "差异图不透明");
        r.designs[0].difference = false;
        assert_eq!(images(&r), [(original, Rect::new(10.0, 20.0, 4.0, 2.0), 0.5)], "关掉差异模式画原图，按透明度");
    }

    /// 界面层把图放在画布下面（`ui::overlay`）：图要排在其他图元前面，前后顺序才和场景一致。
    #[test]
    fn images_come_before_every_other_prim() {
        let mut r = ruler();
        r.designs = vec![DesignState::with_diff_for_test(KEY)];
        let id = r.guides.add(KEY, Axis::Vertical, 300.0);
        r.selected = Some(id);
        let prims = overlay_scene(&r, 0).prims;
        let first_other = prims.iter().position(|p| !matches!(p, Prim::Image { .. })).unwrap_or(prims.len());
        assert!(first_other > 0, "有设计稿");
        assert!(first_other < prims.len(), "有参考线");
        assert!(prims[first_other..].iter().all(|p| !matches!(p, Prim::Image { .. })));
    }

    /// 会淡入淡出的只有工具条、提示这些界面；压暗、选区描边、手柄是取景用的，要马上到位。
    #[test]
    fn capture_tools_float_but_the_selection_does_not() {
        let mut r = ruler();
        r.select_region_for_test(0, (300.0, 200.0, 400.0, 300.0));
        let scene = overlay_scene(&r, 0);
        let ids: Vec<FloatId> = scene.floats.iter().map(|f| f.id).collect();
        assert!(ids.starts_with(&[FloatId::CaptureTools]) && ids.contains(&FloatId::CaptureHint), "{ids:?}");
        assert!(scene.floats.windows(2).all(|w| w[0].prims.end <= w[1].prims.start), "各段按先后排，不重叠");
        let floating = |i: usize| scene.floats.iter().any(|f| f.prims.contains(&i));
        for (i, prim) in scene.prims.iter().enumerate() {
            assert!(floating(i) || !matches!(prim, Prim::Button(_)), "按钮都在浮着的界面上");
            let dim = matches!(prim, Prim::Rect { fill, .. } if *fill == Color::rgba(0x00000059));
            let handle = matches!(prim, Prim::Rect { rect, .. } if (rect.w, rect.h) == (7.0, 7.0));
            assert!(!floating(i) || !(dim || handle), "{prim:?}");
        }
    }

    /// 覆盖层的窗口会被截进图里：截图那一帧要立刻到位，淡出到一半的东西不能留（见 `ui::fade`）。
    #[test]
    fn the_scene_is_still_while_the_screenshot_is_taken() {
        let mut r = ruler();
        r.toast = Some(toast("已复制"));
        let before = overlay_scene(&r, 0);
        assert!(!before.still && before.floats.iter().any(|f| f.id == FloatId::Chrome));
        r.start_export_for_test(0);
        let during = overlay_scene(&r, 0);
        assert!(during.still && during.floats.is_empty(), "{:?}", during.floats);
        r.visible = false;
        assert!(overlay_scene(&r, 0).still, "隐藏着截图时也一样");
    }

    /// 界面层只转原始坐标：落在截图工具条按钮上的按下由模型认成按钮，不再当成重选区域。
    #[test]
    fn press_on_a_capture_button_runs_the_button() {
        use crate::ruler::CaptureButton;
        use crate::ui_event::UiEvent;
        let mut r = ruler();
        r.select_region_for_test(0, (300.0, 200.0, 400.0, 300.0));
        let buttons = overlay_scene(&r, 0).buttons;
        let (cancel, _) = buttons.iter().find(|(_, b)| *b == CaptureButton::Cancel).copied().unwrap();
        let down = |at| UiEvent::Down { screen: 0, at, clicks: 1, mods: mac::Mods::default() };
        r.handle(down((350.0, 250.0)));
        assert!(r.capturing(), "选区里按下只是开始拖，不退出");
        r.handle(UiEvent::Up);
        r.handle(down((cancel.x + cancel.w / 2.0, cancel.y + cancel.h / 2.0)));
        assert!(!r.capturing(), "取消按钮退出截图模式");
    }

    /// 隐藏时覆盖层上只剩 toast，而截图那一帧连它也不画：这个窗口会被截进去（冻结底图要和它合成），
    /// 上一条 toast 正好压在要截的地方就会被截进图里。
    #[test]
    fn a_hidden_overlay_drops_its_toast_while_the_screenshot_is_taken() {
        let mut r = ruler();
        r.visible = false;
        r.toast = Some(toast("已截区域并复制"));
        let toast_drawn = |r: &Ruler| {
            overlay_scene(r, 0).prims.iter().any(|p| matches!(p, Prim::Label(l) if l.text == "已截区域并复制"))
        };
        assert!(toast_drawn(&r), "隐藏时照常提示：用快捷键的人只有这一个反馈");
        r.start_export_for_test(0);
        assert!(!toast_drawn(&r), "截图那一帧不画提示，否则会被截进图里");
    }

    /// 单击可复制的标签是复制，不是在那里放一条线。
    #[test]
    fn press_on_a_copyable_label_copies_instead_of_placing() {
        use crate::ruler::Tool;
        use crate::ui_event::UiEvent;
        let mut r = ruler();
        let id = r.guides.add(KEY, Axis::Vertical, 300.0);
        r.selected = Some(id);
        r.tool = Tool::Vertical;
        let (label, text) = overlay_scene(&r, 0).hits.into_iter().next().expect("选中线的坐标标签可复制");
        let before = r.guides.all().count();
        let at = (label.x + label.w / 2.0, label.y + label.h / 2.0);
        r.handle(UiEvent::Down { screen: 0, at, clicks: 1, mods: mac::Mods::default() });
        assert_eq!(r.guides.all().count(), before, "没有放新线");
        let toast = r.toast.as_ref().map(|t| t.text.clone()).unwrap_or_default();
        assert!(toast.contains(&text), "{toast:?} 应提到复制的 {text:?}");
    }
}
