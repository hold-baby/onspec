//! 截图模式（F1 / 工具栏相机）：
//! 悬停时高亮光标下的元素 / 窗口 / 整屏（滚轮换大一级 / 小一级），单击选中它；拖动框选（⇧ 正方形、⌥ 从按下点向四周扩、按住空格整体移动）；⌥ 单击放参考线；
//! 选中后拖手柄改大小、拖内部移动、方向键微调，Return / 双击 / 工具条确认，Esc 退出。几何在 `region_geometry`（单测），按键与工具条在 `keys`，确认与输出在 `region_confirm`。
//! 选中后按 1–9 或点工具条上的标注种类，就在选区里画标注：拖手柄仍改选区，别处是画；
//! Esc 先结束画标注、再退出截图模式。

mod keys;

use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::model::geom::Cursor;
use anyhow::{Result, anyhow};
use objc2::rc::Retained;
use objc2_app_kit::NSWindow;

use super::RectPt;
use super::annotate::PanelItem;
use super::box_edit::{self, BoxHit};
use super::history::History;
use super::region_geometry::{Candidates, Level, clamp_rect, drag_rect, shift_within};
use super::{DRAG_THRESHOLD, Placement, Pointer, Ruler, Tool};
use crate::i18n::T;
use crate::model::annotation::Annotation;
use crate::model::guides::{Axis, Guides, quantize};
use crate::model::images::{Image, Rgba};
use crate::model::snap::{self, Region};
use crate::platform::export::{self};
use crate::platform::mac;

/// 认元素时以光标为中心取多大一块像素（逻辑点，半边长）：圈到这块的边上就当作不是元素。
/// Claude 桌面端的输入框约 770pt 宽，半边长要盖住它。
const ELEMENT_REACH: f32 = 400.0;
/// 认元素时多大的颜色差算到了边（0–255）。比吸附用的 `EDGE_THRESHOLD` 低：实测 Claude 桌面端卡片的浅灰边框
/// 和底色只差 22–25，按 28 会漏出去圈成一大片；输入框边框约 40。
const ELEMENT_THRESHOLD: u8 = 16;
/// 光标移动时最多隔这么久认一次元素：取样一块 800pt 见方的像素再圈，一次要十几毫秒（推断），每个 tick 都做会卡。
const ELEMENT_INTERVAL: Duration = Duration::from_millis(80);
/// 拖出来的区域宽高都至少这么大才算框选，否则按单击处理。
const MIN_REGION: f32 = 2.0;
/// 按着 ⌥ 按下后移动这么远才算拖动，之内松开是放参考线。比 `DRAG_THRESHOLD` 宽：从中心扩的选区是手抖距离的两倍，
/// 太灵敏时单击会选出一小块来。
const GUIDE_CLICK_SLOP: f32 = 4.0;
const FREEZE_TIMEOUT: Duration = Duration::from_secs(5);
const DISPLAY_CHECK: Duration = Duration::from_millis(500);

/// 正在拖的选区手柄 / 内部。
#[derive(Clone, Copy, Debug)]
pub struct Grab {
    hit: BoxHit,
    from: RectPt,
    press: (f32, f32),
    moved: bool,
    /// 拖之前的名字（元素 / 窗口…）：Esc 撤回时一起还原。
    what: T,
}

impl Grab {
    pub(super) fn hit(&self) -> BoxHit {
        self.hit
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Phase {
    /// 还没选：高亮光标下的目标。
    Hover { target: Option<(usize, Level, RectPt)> },
    /// 按下了，还没松开。`moved` 之前松开算单击，选中按下时高亮的 `picked`。
    Drawing {
        screen: usize,
        anchor: (f32, f32),
        press: (f32, f32),
        last: (f32, f32),
        moved: bool,
        rect: RectPt,
        picked: Option<(Level, RectPt)>,
        /// 从已选区域外按下开始的重选：原来的选区。Esc 撤回时回到它；真正选出新区域时才清掉截图上的标注。
        previous: Option<(usize, RectPt, T)>,
    },
    /// 选好了，等确认；可以调整。`what` 写进 toast（元素 / 窗口 / 区域…）。
    Selected { screen: usize, rect: RectPt, what: T, grab: Option<Grab> },
}

pub struct RegionCapture {
    pub phase: Phase,
    requested_at: Instant,
    checked_at: Instant,
    windows: Vec<mac::WindowInfo>,
    pending: Vec<PendingFrame>,
    /// 按屏幕序号对齐；没截到画面的屏是 None（那块屏上截不了图，其余照用）。
    frames: Vec<Option<FrozenFrame>>,
    /// Tab 或滚轮选的层级：光标下没有这一级时往粗的一级退。
    level: Level,
    /// 上次算悬停目标时的光标和层级：都没变就不重算（读窗口列表、扫像素都不便宜）。
    hovered: Option<(Pointer, Level)>,
    /// 上次认元素的时间（限频，见 `ELEMENT_INTERVAL`）。
    scanned_at: Option<Instant>,
    /// 进入前是不是显示着：隐藏（⌃⌥L）时也能截图，退出后要回到隐藏，否则编辑键会重新注册、覆盖层开始吞点击。
    was_visible: bool,
    /// 用 F4 / ⇧F4 进来的：选好区域就识别文字，而不是截图。
    pub ocr: bool,
    /// ⇧F4 进来的：识别完直接复制，不弹结果框。
    pub(super) ocr_copy: bool,
    /// 选好区域后选了标注种类：鼠标在选区里是画标注（种类在 `Ruler::annotate.kind`）。回到重选时关掉。
    annotating: bool,
    /// 截图模式里的撤销 / 重做栈：每一项是改动前的样子。不进主撤销历史，截完就扔。
    scratch: History<Drawn>,
    /// 截图模式里（按住 ⌥）动过参考线：进来时的参考线。参考线退出后还在，退出时合成主历史里的一步。
    guides_before: Option<Guides>,
    /// 按着 ⌥ 按下了、还没松开：按下处和那时的预览线。原地松开放线，拖动就改成框选。
    guide_press: Option<((f32, f32), Placement)>,
    /// 能截的自己的窗口（设置窗口、欢迎窗）的窗口号。
    own: Vec<u32>,
    /// 其中被临时压到覆盖层下面的，和它们原来的层级：退出时放回去。
    lowered: Vec<(Retained<NSWindow>, isize)>,
}

/// 截图模式里一步撤销存的东西：这张截图上的全部标注，和参考线。
#[derive(Clone)]
pub(super) struct Drawn {
    pub marks: Vec<Annotation>,
    pub guides: Guides,
}

struct PendingFrame {
    display: u32,
    size: (usize, usize),
    receiver: export::PendingShot,
    shot: Option<export::Shot>,
    /// 这块屏截不到（出错或超时）：不再等它。
    failed: bool,
}

impl PendingFrame {
    fn poll(&mut self) -> Result<bool> {
        if self.shot.is_some() {
            return Ok(true);
        }
        let shot = match self.receiver.try_recv() {
            Ok(result) => result?,
            Err(mpsc::TryRecvError::Empty) => return Ok(false),
            Err(mpsc::TryRecvError::Disconnected) => {
                return Err(anyhow!(crate::msg!("截屏没有返回", "No screenshot came back")));
            }
        };
        if (shot.w, shot.h) != self.size || shot.rgba.len() != shot.w * shot.h * 4 {
            return Err(anyhow!(crate::msg!("截屏像素尺寸不对", "The screenshot pixel size is wrong")));
        }
        log::info!("冻结显示器 {}：{}×{}", self.display, shot.w, shot.h);
        self.shot = Some(shot);
        Ok(true)
    }
}

pub(super) struct FrozenFrame {
    pub shot: export::Shot,
    /// 画在覆盖层上的底图：和 `shot` 共用像素。
    pub image: Image,
}

impl FrozenFrame {
    fn new(shot: export::Shot) -> Self {
        let image = Image::new(Rgba { w: shot.w as u32, h: shot.h as u32, px: shot.rgba.clone() });
        Self { shot, image }
    }
}

impl RegionCapture {
    pub(super) fn frame(&self, index: usize) -> Option<&FrozenFrame> {
        self.frames.get(index)?.as_ref()
    }

    /// 没截到画面的显示器有几块。
    pub(super) fn failed_displays(&self) -> usize {
        self.frames.iter().filter(|f| f.is_none()).count()
    }

    /// 每块屏都有结果（截到、出错或超时）时返回 true。一块屏截不到只让它不能截（Sidecar、DisplayLink、
    /// 正在睡眠的屏常有这种情况），全部截不到才算失败。
    fn poll_frames(&mut self) -> Result<bool> {
        if self.pending.is_empty() {
            return Ok(false);
        }
        let timed_out = self.requested_at.elapsed() >= FREEZE_TIMEOUT;
        let mut ready = true;
        let mut last_err = None;
        for pending in self.pending.iter_mut().filter(|p| !p.failed) {
            match pending.poll() {
                Ok(true) => {}
                Ok(false) if timed_out => {
                    log::warn!("冻结显示器 {} 超时", pending.display);
                    pending.failed = true;
                    last_err = Some(anyhow!(crate::msg!("截屏超时", "The screenshot timed out")));
                }
                Ok(false) => ready = false,
                Err(err) => {
                    log::warn!("冻结显示器 {} 失败：{err:#}", pending.display, err = crate::i18n::Zh(&err));
                    pending.failed = true;
                    last_err = Some(err);
                }
            }
        }
        if !ready {
            return Ok(false);
        }
        if self.pending.iter().all(|p| p.failed) {
            return Err(last_err.unwrap_or_else(|| anyhow!(crate::msg!("截屏超时", "The screenshot timed out"))));
        }
        self.frames = self.pending.drain(..).map(|f| f.shot.map(FrozenFrame::new)).collect();
        Ok(true)
    }

    pub(super) fn remember_scratch(&mut self, before: Drawn) -> u64 {
        self.scratch.push(before)
    }

    /// 撤销点作废（拖标注被 Esc 撤回），见 `History::discard`。
    pub(super) fn discard_scratch(&mut self, serial: u64) {
        self.scratch.discard(serial);
    }

    /// 参考线要改了：记下进来时的样子（只记第一次）。
    pub(super) fn touch_guides(&mut self, now: &Guides) {
        self.guides_before.get_or_insert_with(|| now.clone());
    }

    pub(super) fn guides_touched(&self) -> bool {
        self.guides_before.is_some()
    }

    /// 撤销（`redo` 为 false）或重做一步：交出要换上的样子，把现在的 `now` 存进另一个栈。
    pub(super) fn step_scratch(&mut self, now: Drawn, redo: bool) -> Option<Drawn> {
        if redo { self.scratch.redo(now) } else { self.scratch.undo(now) }
    }
}

/// 确认的方式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confirm {
    /// Return / 双击：按设置复制并存文件。
    Default,
    /// 只复制。
    Copy,
    /// 复制并一定存文件（设置为只复制时存到桌面）。
    Save,
}

/// 截图模式工具条上的按钮。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureButton {
    /// 识别选区里的文字。
    Ocr,
    Copy,
    Save,
    Cancel,
    /// 标注条：种类、颜色、粗细、清空（和标注工具的面板同一套）。
    Annotate(PanelItem),
    /// 撤销截图上最后一笔标注。
    Undo,
    Redo,
    /// 钉到屏幕：作为设计稿原位叠加。
    Pin,
}

impl Ruler {
    pub fn capturing(&self) -> bool {
        self.region.is_some()
    }

    /// 截图模式是 F4 / ⇧F4 进来的识别文字。
    pub fn region_ocr(&self) -> bool {
        self.region.as_ref().is_some_and(|r| r.ocr)
    }

    pub fn region_phase(&self) -> Option<Phase> {
        self.region.as_ref().filter(|r| r.pending.is_empty()).map(|r| r.phase)
    }

    pub fn region_preparing(&self) -> bool {
        self.region.as_ref().is_some_and(|r| !r.pending.is_empty())
    }

    pub(super) fn frozen_frame(&self, index: usize) -> Option<&FrozenFrame> {
        self.region.as_ref().and_then(|r| r.frame(index)).or_else(|| self.frozen_export_frame(index))
    }

    pub fn region_preview(&self, index: usize) -> Option<&Image> {
        self.frozen_frame(index).map(|f| &f.image)
    }

    /// 截图模式里选好了区域、正在画标注。
    pub fn capture_annotating(&self) -> bool {
        self.region.as_ref().is_some_and(|r| r.annotating && matches!(r.phase, Phase::Selected { .. }))
    }

    /// 选好区域后开始画标注（按了 1–9 或点了标注条）；还没选好时什么都不做。
    pub(super) fn start_capture_annotating(&mut self) {
        let Some(region) = self.region.as_mut() else { return };
        // 识别文字截的是不带覆盖层的屏，画了也识别不到
        if !region.pending.is_empty() || region.ocr || !matches!(region.phase, Phase::Selected { .. }) {
            return;
        }
        region.annotating = true;
        self.touch();
    }

    /// 按在选区的手柄（边、角）上：画标注时这些地方仍然是改选区大小。
    pub(super) fn on_region_handle(&self, screen: usize, local: (f32, f32)) -> bool {
        matches!(
            self.region_phase(),
            Some(Phase::Selected { screen: at, rect, .. })
                if at == screen && matches!(box_edit::hit(rect, local), Some(BoxHit::Resize { .. }))
        )
    }

    /// 截图上画着标注时退一级：先放弃画到一半的 / 取消选中，再结束画标注。返回是否退了。
    pub(super) fn stop_capture_annotating(&mut self) -> bool {
        if !self.capture_annotating() {
            return false;
        }
        if !self.annotate_escape()
            && let Some(region) = self.region.as_mut()
        {
            region.annotating = false;
            self.touch();
        }
        true
    }

    /// 画标注时按下：选区所在屏之外的按下不算（那里画了也截不进去）。
    pub(super) fn capture_annotation_screen(&self, screen: usize) -> bool {
        matches!(self.region_phase(), Some(Phase::Selected { screen: at, .. }) if at == screen)
    }

    /// F1 / 工具栏相机（`ocr` 为 false）或 F4（为 true）：进入截图模式，再按一次退出。
    /// 框选工具下选中了测量框时，一进来就选好这个框。
    pub(super) fn toggle_region_capture(&mut self, ocr: bool) {
        // 正写着的字先放下：放下时按「此刻在不在截图里」决定它属于屏幕还是这张截图
        self.finish_text_entry(true);
        if self.capturing() {
            self.exit_region_capture();
            return;
        }
        // 文件框开着时截图键组不注册、覆盖层穿透，进来了也操作不了
        if self.screens.is_empty() || self.picking {
            return;
        }
        if !matches!(self.export, super::ExportStage::Idle) {
            self.toast(crate::tr!(
                "上一张截图仍在处理中，请稍后重试",
                "Still processing the previous capture. Try again shortly"
            ));
            return;
        }
        if !self.export_allowed() {
            return;
        }
        self.end_drag();
        self.cancel_box();
        self.cancel_box_edit();
        self.forget_annotation_edit();
        self.loupe_lock = None;
        self.placement = None;
        self.hover = None;
        // 之前选中的线不带进来：截图里的 ⌫、方向键只管在截图里选中的
        self.selected = None;
        let was_visible = std::mem::replace(&mut self.visible, true);
        let preselected = (self.editing() && self.tool == Tool::Box)
            .then(|| {
                let b = self.box_tool.selected.and_then(|id| self.boxes.iter().find(|b| b.id == id))?;
                let screen = self.screens.iter().position(|s| s.key == b.display)?;
                Some(Phase::Selected {
                    screen,
                    rect: (b.x, b.y, b.w, b.h),
                    what: T::new("测量框", "Measurement box"),
                    grab: None,
                })
            })
            .flatten();
        let phase = preselected.unwrap_or(Phase::Hover { target: None });
        let requested_at = Instant::now();
        let windows = mac::on_screen_windows();
        let own: Vec<u32> = self.own_windows().map(|w| mac::window_number(w)).collect();
        let lowered =
            self.own_windows().filter_map(|w| mac::lower_below_overlay(w).map(|level| (w.clone(), level))).collect();
        let pending = self
            .screens
            .iter()
            .map(|screen| {
                let (w, h) = screen.size();
                let size = ((w * screen.scale).round() as usize, (h * screen.scale).round() as usize);
                PendingFrame {
                    display: screen.display_id,
                    size,
                    receiver: export::freeze_display(screen.display_id, size, own.clone()),
                    shot: None,
                    failed: false,
                }
            })
            .collect();
        self.loupe = None;
        self.region = Some(RegionCapture {
            phase,
            requested_at,
            checked_at: requested_at,
            windows,
            pending,
            frames: Vec::new(),
            level: Level::Element,
            hovered: None,
            scanned_at: None,
            was_visible,
            ocr,
            ocr_copy: false,
            annotating: false,
            scratch: History::default(),
            guides_before: None,
            guide_press: None,
            own,
            lowered,
        });
        log::info!(
            "进入截图模式{}{}",
            if ocr { "（识别文字）" } else { "" },
            if was_visible { "" } else { "（Onspec 原本是隐藏的，退出后恢复隐藏）" }
        );
        self.sync_keys();
        self.touch();
    }

    /// ⇧F4：同识别文字，识别完直接复制。
    pub(super) fn toggle_ocr_copy(&mut self) {
        self.toggle_region_capture(true);
        if let Some(region) = self.region.as_mut() {
            region.ocr_copy = true;
        }
    }

    pub(super) fn capturing_ocr_copy(&self) -> bool {
        self.region.as_ref().is_some_and(|r| r.ocr_copy)
    }

    pub(super) fn poll_region_freeze(&mut self) {
        let Some(region) = &mut self.region else { return };
        if region.checked_at.elapsed() >= DISPLAY_CHECK {
            region.checked_at = Instant::now();
            let current = mac::display_layout();
            let changed = current.len() != self.screens.len()
                || self.screens.iter().any(|s| !current.contains(&(s.display_id, s.frame, s.scale)));
            if changed {
                self.exit_region_capture();
                self.toast(crate::tr!(
                    "显示器配置已变更，请重新截图",
                    "Display setup changed. Start the capture again."
                ));
                return;
            }
        }
        match region.poll_frames() {
            Ok(true) => {
                let failed = region.failed_displays();
                log::info!(
                    "截图画面已冻结：{} 块显示器（{failed} 块没截到），用时 {:?}",
                    region.frames.len(),
                    region.requested_at.elapsed()
                );
                if failed > 0 {
                    self.toast(crate::trf!(
                        "有 {} 块显示器没截到画面，那块屏上截不了图",
                        "{} display(s) couldn't be captured; you can't capture on them",
                        failed
                    ));
                }
                self.touch();
            }
            Ok(false) => {}
            Err(err) => {
                log::error!("冻结截图失败：{err:#}", err = crate::i18n::Zh(&err));
                self.exit_region_capture();
                self.toast(crate::trf!("截图失败：{err}", "Capture failed: {err}"));
            }
        }
    }

    pub(super) fn exit_region_capture(&mut self) {
        // 截图上正写着字：先放下，跟这张截图的其他标注一起截进去或清掉
        self.finish_text_entry(true);
        if self.capturing() {
            self.end_drag();
            self.raise_own_windows();
        }
        if let Some(state) = self.region.take() {
            self.placement = None;
            self.hover = None;
            // 截图里选中的线放下：截进图里的是平常的红线，不是选中的蓝线
            self.selected = None;
            if let Some(before) = state.guides_before {
                self.checkpoint_guides(before);
            }
            self.visible = state.was_visible;
            self.loupe = None;
            self.loupe_lock = None;
            log::info!("退出截图模式（{}）", if state.was_visible { "显示" } else { "回到隐藏" });
            self.sync_keys();
            self.touch();
        }
    }

    /// 把截图时压下去的设置窗口、欢迎窗放回原来的层级。
    pub(super) fn raise_own_windows(&mut self) {
        let Some(region) = self.region.as_mut() else { return };
        for (window, level) in region.lowered.drain(..) {
            window.setLevel(level);
        }
    }

    /// 在截图、而 Onspec 进来前是隐藏的（⌃⌥L）：截出来的图里没有参考线等标注，截图时也就不显示它们。
    pub fn capture_hides_markings(&self) -> bool {
        self.region.as_ref().is_some_and(|r| !r.was_visible)
    }

    /// 截图模式里现在能不能按 ⌥ 放、拖参考线：正框选、拖手柄、画标注时不行（框选时 ⌥ 是从中心向四周扩）；
    /// 识别文字截的是不带参考线的屏，隐藏着时参考线也截不进去，都不放。
    pub(super) fn capture_can_place(&self) -> bool {
        !self.region_ocr()
            && !self.capture_hides_markings()
            && !self.annotate_busy()
            && matches!(self.region_phase(), Some(Phase::Hover { .. } | Phase::Selected { grab: None, .. }))
    }

    /// 截图模式里按着 ⌥ 按下：贴着线就选中、准备拖它（双击删除）；别处先记着，原地松开才放线，拖动是从中心框选。
    /// 返回是否归参考线管。
    pub(super) fn capture_guide_press(&mut self, screen: usize, local: (f32, f32), double: bool) -> bool {
        self.cancel_guide_press();
        if self.placing_axis().is_none() {
            // 按在别处：放下选中的线，方向键、⌫ 回到选区和标注
            self.selected = None;
            return false;
        }
        let region = self.sample_around_pointer();
        self.refresh_targets(region.as_ref());
        if let Some(id) = self.hover {
            self.annotate.selected = None;
            self.press_guide(id, local, double);
            self.placement = None;
        } else if let Some(p) = self.placement.filter(|p| p.screen == screen)
            && let Some(state) = self.region.as_mut()
        {
            state.guide_press = Some((local, p));
        }
        true
    }

    /// 按着 ⌥ 按下、还没松开时的预览线：停在按下处，松开就放在这。
    pub(super) fn pending_guide(&self) -> Option<Placement> {
        self.region.as_ref()?.guide_press.map(|(_, p)| p)
    }

    /// 按着 ⌥ 按下后拖开了：不放线，改成从按下处开始的普通拖动（框选时 ⌥ 让它从中心向四周扩）。
    fn guide_press_to_drag(&mut self) {
        let Some((press, placement)) = self.region.as_ref().and_then(|r| r.guide_press) else { return };
        let Some(p) = self.pointer else { return };
        let away = (p.local.0 - press.0).hypot(p.local.1 - press.1);
        if p.screen == placement.screen && away < GUIDE_CLICK_SLOP {
            return;
        }
        self.cancel_guide_press();
        self.selected = None;
        // 起点的吸附按按下处的像素算，不是现在光标所在处
        self.pointer = Some(Pointer { screen: placement.screen, local: press });
        self.capture_press(placement.screen, press, false);
        self.pointer = Some(p);
    }

    /// 松开时还没拖开：放线。
    fn release_guide_press(&mut self) {
        let Some((press, placement)) = self.region.as_mut().and_then(|r| r.guide_press.take()) else { return };
        self.annotate.selected = None;
        self.place_guide(placement.screen, press, placement);
        // 已经松开了，不接着拖它
        self.end_drag();
        self.placement = None;
        self.touch();
    }

    /// 还没松开就不放了（Esc、右键）。返回是否正按着。
    fn cancel_guide_press(&mut self) -> bool {
        let pressed = self.region.as_mut().is_some_and(|r| r.guide_press.take().is_some());
        if pressed {
            self.placement = None;
            self.touch();
        }
        pressed
    }

    /// 截图模式里 Esc：拖到一半的线回原位，选中的线取消选中。返回是否处理了。
    pub(super) fn capture_guide_escape(&mut self) -> bool {
        if self.cancel_guide_press() || self.revert_guide_drag() {
            return true;
        }
        let had = self.selected.take().is_some();
        if had {
            self.touch();
        }
        had
    }

    /// 交出这块屏的冻结画面（截完就退出截图模式）。这块屏没截到画面时提示，返回 None。
    pub(super) fn take_frozen_frame(&mut self, screen: usize) -> Option<FrozenFrame> {
        let frame = self.region.as_mut()?.frames.get_mut(screen).and_then(Option::take);
        if frame.is_none() {
            self.toast(crate::tr!(
                "这块显示器没截到画面，截不了图；换一块显示器，或退出后再截一次",
                "This display couldn't be captured. Use another display, or leave and capture again"
            ));
        }
        frame
    }

    pub(super) fn set_phase(&mut self, phase: Phase) {
        if let Some(region) = self.region.as_mut() {
            region.phase = phase;
            region.hovered = None;
            if !matches!(phase, Phase::Selected { .. }) {
                region.annotating = false;
            }
        }
        self.touch();
    }

    /// 光标所在屏从 `from` 这一级往粗的候选目标（元素按当前光标处的像素扫）。比 `from` 细的级不算：认元素要十几毫秒。
    fn candidates(&self, from: Level) -> Option<(usize, Candidates)> {
        let p = self.pointer?;
        let s = &self.screens[p.screen];
        let (w, h) = s.size();
        let element = (from == Level::Element).then(|| self.element_at(p)).flatten().map(|r| clamp_rect(r, (w, h)));
        let global = (s.frame.x + p.local.0 as f64, s.frame.y + p.local.1 as f64);
        let RegionCapture { windows, own, .. } = self.region.as_ref()?;
        let window = (from != Level::Screen)
            .then(|| export::window_under(windows, global, std::process::id() as i32, own))
            .flatten()
            .map(|f| {
                let r = ((f.x - s.frame.x) as f32, (f.y - s.frame.y) as f32, f.w as f32, f.h as f32);
                clamp_rect(r, (w, h))
            });
        Some((p.screen, Candidates { element, window, screen: (0.0, 0.0, w, h) }))
    }

    /// 光标下的界面元素：和光标处像素同色的相连区域的外接矩形（屏内逻辑点）。没有屏幕录制授权时没有。
    fn element_at(&self, p: Pointer) -> Option<RectPt> {
        let s = &self.screens[p.screen];
        let seed = ((p.local.0 * s.scale).floor() as i64, (p.local.1 * s.scale).floor() as i64);
        let reach = (ELEMENT_REACH * s.scale) as i64;
        let side = (reach * 2 + 1) as usize;
        let started = Instant::now();
        let region = self.frozen_frame(p.screen)?.shot.region(seed.0 - reach, seed.1 - reach, side, side)?;
        let seed = (usize::try_from(seed.0).ok()?, usize::try_from(seed.1).ok()?);
        let found = snap::flood_bounds(&region, seed, ELEMENT_THRESHOLD);
        let took = started.elapsed();
        // 主线程上做的：慢了要能在日志里看到，好调 ELEMENT_REACH / ELEMENT_INTERVAL
        let slow = took > Duration::from_millis(15);
        if slow || log::log_enabled!(log::Level::Debug) {
            let (x0, y0, w, h) = (region.x0, region.y0, region.w, region.h);
            let color = region.get(seed.0, seed.1);
            // i18n: 不翻（只进日志）
            let what = format!("种子 {seed:?} 颜色 {color:?}，取样 ({x0}, {y0}) {w}×{h}，结果 {found:?}");
            if slow {
                log::info!("认元素用时 {took:?}（偏慢）：{what}");
            } else {
                log::debug!("认元素用时 {took:?}：{what}");
            }
        }
        let (x0, y0, x1, y1) = found?;
        let pt = |v: usize| v as f32 / s.scale;
        Some((pt(x0), pt(y0), pt(x1 - x0), pt(y1 - y0)))
    }

    /// 每个 tick：悬停时更新高亮目标，拖动时更新选区。
    pub(super) fn update_region(&mut self, region: Option<&Region>) {
        if self.region_preparing() {
            return;
        }
        self.guide_press_to_drag();
        let Some(state) = &self.region else { return };
        let Some(p) = self.pointer else { return };
        match state.phase {
            Phase::Hover { .. } => {
                let level = state.level;
                // 没算过、或刚算过不久：等下一个 tick（hovered 不更新，到时间会再来）
                if state.hovered == Some((p, level)) || state.scanned_at.is_some_and(|t| t.elapsed() < ELEMENT_INTERVAL)
                {
                    return;
                }
                let Some((_, candidates)) = self.candidates(level) else { return };
                let (shown, rect) = candidates.pick(level);
                if let Some(state) = self.region.as_mut() {
                    state.phase = Phase::Hover { target: Some((p.screen, shown, rect)) };
                    state.hovered = Some((p, level));
                    state.scanned_at = Some(Instant::now());
                }
                self.touch();
            }
            Phase::Drawing { screen, mut anchor, press, last, moved, picked, previous, .. } => {
                if p.screen != screen {
                    return;
                }
                if !moved && (p.local.0 - press.0).hypot(p.local.1 - press.1) < DRAG_THRESHOLD {
                    return;
                }
                let s = &self.screens[screen];
                let scale = s.scale;
                // 按住空格：起点跟着光标一起走，整个选区平移
                let space = mac::space_down();
                if space {
                    anchor = (anchor.0 + p.local.0 - last.0, anchor.1 + p.local.1 - last.1);
                }
                let to = if space {
                    (quantize(p.local.0, scale), quantize(p.local.1, scale))
                } else {
                    (self.snap(p, Axis::Vertical, region).0, self.snap(p, Axis::Horizontal, region).0)
                };
                let raw = drag_rect(anchor, to, self.mods.shift, self.mods.alt);
                let q = |v: f32| quantize(v, scale);
                let rect = clamp_rect((q(raw.0), q(raw.1), q(raw.2), q(raw.3)), s.size());
                self.set_phase(Phase::Drawing {
                    screen,
                    anchor,
                    press,
                    last: p.local,
                    moved: true,
                    rect,
                    picked,
                    previous,
                });
            }
            Phase::Selected { screen, grab: Some(grab), .. } => {
                if p.screen != screen {
                    return;
                }
                let (dx, dy) = (p.local.0 - grab.press.0, p.local.1 - grab.press.1);
                if !grab.moved && dx.hypot(dy) < DRAG_THRESHOLD {
                    return;
                }
                let s = &self.screens[screen];
                let next = match grab.hit {
                    BoxHit::Move => {
                        let (x, y) = (quantize(grab.from.0 + dx, s.scale), quantize(grab.from.1 + dy, s.scale));
                        shift_within(grab.from, (x - grab.from.0, y - grab.from.1), s.size())
                    }
                    BoxHit::Resize { .. } => {
                        let to = (self.snap(p, Axis::Vertical, region).0, self.snap(p, Axis::Horizontal, region).0);
                        clamp_rect(box_edit::resize(grab.from, grab.hit, to), s.size())
                    }
                };
                // 拖过就不再是原来认出的元素 / 窗口，toast 写「区域」
                self.set_phase(Phase::Selected {
                    screen,
                    rect: next,
                    what: T::new("区域", "Area"),
                    grab: Some(Grab { moved: true, ..grab }),
                });
            }
            Phase::Selected { grab: None, .. } => {}
        }
    }

    /// 截图模式下按下左键（`mouse_down` 转来）。
    pub(super) fn region_press(&mut self, screen: usize, local: (f32, f32), double: bool) {
        if self.region_preparing() {
            return;
        }
        let Some(state) = &self.region else { return };
        if let Phase::Selected { screen: at, rect, what, .. } = state.phase
            && at == screen
        {
            let inside =
                local.0 >= rect.0 && local.0 <= rect.0 + rect.2 && local.1 >= rect.1 && local.1 <= rect.1 + rect.3;
            if double && inside && !state.annotating {
                self.confirm_default();
                self.input.swallow_double = true;
                return;
            }
            if let Some(hit) = box_edit::hit(rect, local) {
                let grab = Grab { hit, from: rect, press: local, moved: false, what };
                self.set_phase(Phase::Selected { screen, rect, what, grab: Some(grab) });
                return;
            }
        }
        // 按在选区外重新选：记下原选区（Esc 回到它）
        let previous = match state.phase {
            Phase::Selected { screen, rect, what, .. } => Some((screen, rect, what)),
            _ => None,
        };
        // 悬停中、或按在选区外：开始一次新的框选（不拖就是单击选中高亮的目标）。
        // 单击选中的是此刻描着边的那个（认元素限频，松开时重认可能不一样）；从选区外按下时没有高亮，按下处现认
        let picked = match state.phase {
            Phase::Hover { target: Some((at, level, rect)) } if at == screen => Some((level, rect)),
            _ => {
                let level = state.level;
                self.candidates(level).filter(|(at, _)| *at == screen).map(|(_, c)| c.pick(level))
            }
        };
        let region = self.sample_around_pointer();
        let p = Pointer { screen, local };
        let anchor =
            (self.snap(p, Axis::Vertical, region.as_ref()).0, self.snap(p, Axis::Horizontal, region.as_ref()).0);
        self.set_phase(Phase::Drawing {
            screen,
            anchor,
            press: local,
            last: local,
            moved: false,
            rect: (0.0, 0.0, 0.0, 0.0),
            picked,
            previous,
        });
    }

    /// 松开左键（窗口的 mouse_up，或轮询发现左键已松开）。
    pub(super) fn region_release(&mut self) {
        self.release_guide_press();
        let Some(phase) = self.region.as_ref().map(|s| s.phase) else { return };
        // 重选真的落定了（选出新区域，或单击别处回到悬停）：旧选区上画的标注不跟过去
        if let Phase::Drawing { previous: Some(_), .. } = phase {
            self.clear_scratch_for_reselect();
        }
        match phase {
            Phase::Drawing { screen, rect, moved: true, .. } if rect.2 >= MIN_REGION && rect.3 >= MIN_REGION => {
                self.pick_region(screen, rect, T::new("区域", "Area"));
            }
            Phase::Drawing { screen, picked, .. } => match picked {
                // 单击：选中按下时高亮的目标
                Some((level, rect)) => self.pick_region(screen, rect, level.name()),
                None => self.set_phase(Phase::Hover { target: None }),
            },
            Phase::Selected { screen, rect, what, grab: Some(_) } => {
                self.set_phase(Phase::Selected { screen, rect, what, grab: None });
            }
            _ => {}
        }
    }

    /// 选定一块区域。识别文字（F4 / ⇧F4）时不等确认，选好就识别。
    pub(super) fn pick_region(&mut self, screen: usize, rect: RectPt, what: T) {
        self.set_phase(Phase::Selected { screen, rect, what, grab: None });
        if self.region_ocr() {
            // 双击选目标时第二下不能落到退出后的工具上
            self.input.swallow_double = true;
            self.confirm_ocr();
        }
    }

    /// 此刻高亮着的目标（还没选区域时）。
    pub(super) fn hovered_target(&self) -> Option<(usize, RectPt, T)> {
        match self.region_phase()? {
            Phase::Hover { target: Some((screen, level, rect)) } => Some((screen, rect, level.name())),
            _ => None,
        }
    }

    /// 拖选区或手柄到一半时 Esc：撤回这次拖动，留在截图模式。返回是否撤回了。
    pub(super) fn revert_region_drag(&mut self) -> bool {
        match self.region_phase() {
            Some(Phase::Selected { screen, grab: Some(grab), .. }) => {
                self.set_phase(Phase::Selected { screen, rect: grab.from, what: grab.what, grab: None });
                true
            }
            Some(Phase::Drawing { previous: Some((screen, rect, what)), .. }) => {
                self.set_phase(Phase::Selected { screen, rect, what, grab: None });
                true
            }
            Some(Phase::Drawing { .. }) => {
                self.set_phase(Phase::Hover { target: None });
                true
            }
            _ => false,
        }
    }

    /// 右键：和 Esc 一样一级一级退（画到一半 / 选中的标注 → 标注工具），再回到重新选，没有选区时退出截图模式。
    pub(super) fn region_right_click(&mut self) {
        if self.cancel_guide_press() || self.stop_capture_annotating() {
            return;
        }
        match self.region_phase() {
            Some(Phase::Hover { .. }) => self.exit_region_capture(),
            Some(phase) => {
                if matches!(phase, Phase::Selected { .. } | Phase::Drawing { previous: Some(_), .. }) {
                    self.clear_scratch_for_reselect();
                }
                self.set_phase(Phase::Hover { target: None });
            }
            None if self.region_preparing() => self.exit_region_capture(),
            None => {}
        }
    }

    /// 截图模式下的光标：选区上按部位显示，其余十字。
    pub fn region_cursor(&self, index: usize) -> Option<Cursor> {
        let state = self.region.as_ref()?;
        // 正放线、拖线：光标交给参考线（见 `scene::cursor`）
        if self.drag.is_some() || self.hover.is_some() || self.placement.is_some() {
            return None;
        }
        if let Some(Phase::Selected { screen, rect, grab, .. }) = self.region_phase()
            && screen == index
        {
            if let Some(grab) = grab {
                return Some(grab.hit.cursor(grab.moved));
            }
            let hit = self.pointer.filter(|p| p.screen == index).and_then(|p| box_edit::hit(rect, p.local));
            // 画标注时只有手柄是改选区，选区里面交给标注的光标（十字 / 手）
            if state.annotating && !matches!(hit, Some(BoxHit::Resize { .. })) {
                return self.annotate_cursor(index);
            }
            if let Some(hit) = hit {
                return Some(hit.cursor(false));
            }
        }
        Some(Cursor::Crosshair)
    }
}

#[cfg(test)]
mod tests;
