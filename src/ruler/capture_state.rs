//! 截屏流的启动、重试，以及靠像素工作的东西：对齐检查、放大镜取样、标签下方的亮度（自动对比用）。

use std::time::{Duration, Instant};

use super::Tool;
use super::{
    ALIGN_MIN_RUN, ALIGN_REACH, ANALYSIS_INTERVAL, Analysis, CAPTURE_IDLE_SLEEP, CAPTURE_RETRY, CAPTURE_RETRY_MAX,
    EDGE_THRESHOLD, Loupe, Ruler, Screen,
};
use crate::model::guides::Axis;
use crate::model::snap::{self, Region};
use crate::platform::capture::{Capture, Pending, Request, StopReason, Stopping, Trouble, replayd_broken};
use crate::platform::mac;

pub enum CaptureState {
    /// 闲置：没有功能需要屏幕像素。
    Idle,
    Unavailable(crate::i18n::Msg),
    Starting(Pending),
    Ready(Capture),
    Stopping(Stopping),
}

/// 放大镜倍率档位：一个物理像素放大成多少个物理像素。
pub const ZOOMS: [u8; 4] = [8, 12, 16, 24];
/// 放大镜边长（逻辑点）。倍率越高，看到的像素越少。
pub const LOUPE_SIDE: f32 = 168.0;

/// 放大镜里一个像素格的边长（逻辑点）。
pub fn loupe_cell(zoom: u8, scale: f32) -> f32 {
    zoom as f32 / scale
}

/// 采集流对准哪块屏：放大镜锁定的屏 > 光标所在屏 > 差异模式下设计稿所在屏；都没有时保持不动。
fn pick_target(lock: Option<usize>, pointer: Option<usize>, design: Option<usize>) -> Option<usize> {
    lock.or(pointer).or(design)
}

/// 放大镜显示多少个像素（奇数，光标像素在正中）。
pub fn loupe_pixels(zoom: u8, scale: f32) -> usize {
    let n = (LOUPE_SIDE / loupe_cell(zoom, scale)).floor() as usize;
    (if n.is_multiple_of(2) { n.saturating_sub(1) } else { n }).max(5)
}

/// 本轮输入与功能状态的快照。静态绘制、工具栏显隐不产生采集需求。
struct Demand {
    visible: bool,
    tool: Tool,
    pointer: bool,
    loupe: bool,
    locked: bool,
    snapping: bool,
    alt: bool,
    ctrl: bool,
    dragging: bool,
    box_active: bool,
    selected: bool,
    capturing: bool,
    mosaic: bool,
    difference: bool,
}

impl Demand {
    fn needed(&self) -> bool {
        if !self.visible || self.capturing {
            return false;
        }
        let editing = self.tool != Tool::Pointer;
        let temporary_line = self.alt && !self.ctrl && matches!(self.tool, Tool::Pointer | Tool::Overlay);
        // 标注、叠加工具下不显示放大镜（见 `Ruler::loupe_in_the_way`），也就不用为它采集
        let shows_loupe = editing && !matches!(self.tool, Tool::Annotate | Tool::Overlay);
        let loupe = self.loupe && (self.locked || (self.pointer && (shows_loupe || temporary_line || self.dragging)));
        let snapping = self.snapping
            && self.pointer
            && (self.dragging
                || self.box_active
                || temporary_line
                || (!self.ctrl && matches!(self.tool, Tool::Vertical | Tool::Horizontal | Tool::Box)));
        let measuring = self.pointer && self.tool == Tool::Measure && !self.box_active;
        let alignment =
            self.dragging || (self.selected && matches!(self.tool, Tool::Vertical | Tool::Horizontal | Tool::Box));
        loupe || snapping || measuring || alignment || (self.tool == Tool::Annotate && self.mosaic) || self.difference
    }

    fn selected_tool_needs_capture(mut self) -> bool {
        self.pointer = true;
        // 恢复只看重新选择的工具，不能借用无关的旧差异模式需求。
        self.difference &= self.tool == Tool::Overlay;
        self.tool != Tool::Pointer && self.needed()
    }

    #[cfg(test)]
    fn idle() -> Self {
        Self {
            visible: true,
            tool: Tool::Pointer,
            pointer: false,
            loupe: false,
            locked: false,
            snapping: false,
            alt: false,
            ctrl: false,
            dragging: false,
            box_active: false,
            selected: false,
            capturing: false,
            mosaic: false,
            difference: false,
        }
    }
}

/// 采集流的重试、闲置、暂停与休眠记账。
pub(super) struct StreamUpkeep {
    /// 采集流停止后下一次重试的时间。
    pub(super) retry_at: Option<Instant>,
    /// 下一次重试等多久：每失败一次翻倍（封顶 `CAPTURE_RETRY_MAX`），真的拿到帧时复位。
    retry_backoff: Duration,
    idle_at: Option<Instant>,
    has_frame: bool,
    pause: UserPause,
    /// 太久没有任何输入，采集已休眠：有输入（`note_activity`）才恢复。
    dormant: bool,
    /// 因为 replayd 漏流而停在 `Unavailable`；`replayd_at` 是上次复查它有没有重启的时刻。
    replayd_blocked: bool,
    replayd_at: Option<Instant>,
    /// 已经为切到静止屏立刻重建过一次、还没拿到帧：再遇到就按退避来，防止万一新流也不出帧时反复重建。
    quick_rebuilt: bool,
    /// 已经为这块系统没列出的显示器重建过一次（见 `Capture::lacks_target`）：同一块不再反复重建。
    rebuilt_for_missing: Option<u32>,
    /// 眼下这一路流里留着的自己的窗口（设置窗口、欢迎窗）：开关了窗口就要重建，否则吸附的是窗口底下的画面。
    own: Vec<u32>,
}

impl Default for StreamUpkeep {
    fn default() -> Self {
        Self {
            retry_at: None,
            retry_backoff: CAPTURE_RETRY,
            idle_at: None,
            has_frame: false,
            pause: UserPause::default(),
            dormant: false,
            replayd_blocked: false,
            replayd_at: None,
            quick_rebuilt: false,
            rebuilt_for_missing: None,
            own: Vec::new(),
        }
    }
}

/// 用户暂停跨闲置和显示器重建保留；一个会话的停止只处理一次。
#[derive(Default)]
pub(super) struct UserPause {
    paused: bool,
    handled: bool,
}

impl UserPause {
    fn observe(&mut self, reason: Option<StopReason>) -> bool {
        if reason == Some(StopReason::User) && !self.handled {
            self.handled = true;
            self.paused = true;
            return true;
        }
        false
    }

    fn resume(&mut self) {
        self.paused = false;
    }

    fn new_session(&mut self) {
        self.handled = false;
    }
}

/// 像素需求消失后还留流这么久才停。每次启停都要和系统录屏服务（replayd）完整握手一轮，
/// 而光标在覆盖层和工具栏之间来回一次就是一轮需求消失又出现：留得太短会变成反复启停，
/// 既让菜单栏的录屏指示闪个不停，也是 replayd 卡住的诱因（见 `Capture::silent`）。
const IDLE_GRACE: Duration = Duration::from_secs(3);

/// replayd 漏流期间多久复查一次它重启了没有（要遍历一遍进程表）。
const REPLAYD_RECHECK: Duration = Duration::from_secs(2);

/// 该不该让采集休眠。`interacting`：正在拖动或框选（光标不动但手还在上面）；
/// `streaming`：流已经起来或正在起来，否则没什么可停的。
fn should_sleep(dormant: bool, interacting: bool, streaming: bool, idle: Duration) -> bool {
    !dormant && !interacting && streaming && idle >= CAPTURE_IDLE_SLEEP
}

impl Ruler {
    fn capture_demand(&self) -> bool {
        self.capture_inputs().needed()
    }

    fn capture_inputs(&self) -> Demand {
        Demand {
            visible: self.visible,
            tool: self.tool,
            pointer: self.pointer.is_some(),
            loupe: self.settings.loupe_on(),
            locked: self.loupe_lock.is_some(),
            snapping: self.settings.snap != self.mods.cmd,
            alt: self.option_places(),
            ctrl: self.mods.ctrl,
            dragging: self.drag.is_some(),
            box_active: self.box_tool.start.is_some() || self.box_tool.edit.is_some(),
            selected: self.selected.is_some(),
            capturing: self.capturing() || self.frozen_exporting(),
            mosaic: self.annotate.kind == crate::model::annotation::Kind::Mosaic,
            difference: self.designs.iter().any(|d| d.visible && d.difference),
        }
    }

    /// 在释放旧会话前读取原因，不能因重建或停止确认而漏掉主动停止。
    fn observe_user_stop(&mut self) {
        let reason = match &self.capture {
            CaptureState::Ready(capture) => capture.stop_reason(),
            CaptureState::Stopping(stopping) => stopping.stop_reason(),
            _ => None,
        };
        if self.stream.pause.observe(reason) {
            self.stream.retry_at = None;
            self.watch_permission(false);
            log::info!("用户主动停止屏幕采集，暂停自动恢复");
            self.toast(crate::tr!(
                "屏幕采集已由你停止；重新选择测距等工具，或开启截图可恢复",
                "You stopped screen capture. Reselect a tool such as Measure, or start a capture to resume"
            ));
        }
    }

    pub(super) fn capture_paused_by_user(&self) -> bool {
        self.stream.pause.paused
    }

    /// 有输入：记下时刻，并唤醒因为长时间无人操作而休眠的采集。
    /// 光标移动、快捷键、界面事件都算，三条输入路径各自调用一次。
    pub(super) fn note_activity(&mut self) {
        self.last_activity = Instant::now();
        if self.stream.dormant {
            self.stream.dormant = false;
            log::info!("重新有输入，恢复屏幕采集");
        }
    }

    /// 人离开电脑后，像素需求可能一直成立（选中参考线、锁定放大镜、差异模式都与光标无关），
    /// 流会一直开着。没有任何输入超过 `CAPTURE_IDLE_SLEEP` 就休眠，由 `note_activity` 唤醒。
    fn update_capture_dormancy(&mut self, now: Instant) {
        // 拖动或框选中光标可能长时间不动，但手还在上面，不算无人操作
        let interacting = self.guide_grabbed() || self.box_tool.start.is_some() || self.box_tool.edit.is_some();
        let streaming = matches!(self.capture, CaptureState::Starting(_) | CaptureState::Ready(_));
        let idle = now.duration_since(self.last_activity);
        if !should_sleep(self.stream.dormant, interacting, streaming, idle) {
            return;
        }
        log::info!("{CAPTURE_IDLE_SLEEP:?} 没有任何输入，休眠屏幕采集（有输入自动恢复）");
        self.stream.dormant = true;
    }

    /// 安排下一次重试，并把间隔翻倍（封顶 `CAPTURE_RETRY_MAX`）；真的拿到帧时复位。
    fn schedule_capture_retry(&mut self) {
        let wait = self.stream.retry_backoff;
        self.stream.retry_at = Some(Instant::now() + wait);
        self.stream.retry_backoff = (wait * 2).min(CAPTURE_RETRY_MAX);
        log::info!("{wait:?} 后重试屏幕采集");
    }

    /// 仅由明确的功能启用动作调用，不能放进 set_tool、权限轮询或需求计算。
    pub(super) fn resume_capture_from_user(&mut self) {
        self.observe_user_stop();
        if self.stream.pause.paused {
            self.stream.pause.resume();
            self.stream.retry_at = None;
            log::info!("用户重新启用像素功能，允许恢复屏幕采集");
            self.touch();
        }
    }

    /// 工具栏上选工具时光标可能不在覆盖层内，按进入屏幕后所需的像素判定。
    pub(super) fn resume_capture_for_selected_tool(&mut self) {
        if self.capture_inputs().selected_tool_needs_capture() {
            self.resume_capture_from_user();
        }
    }

    /// 清除旧会话像素派生内容；没有消费者时标签使用固定深色。
    fn clear_capture_samples(&mut self) {
        self.loupe = None;
        self.analysis = None;
        self.probe = None;
        self.stream.has_frame = false;
        if !self.frozen_exporting() {
            self.designs.iter_mut().for_each(super::DesignState::invalidate_capture);
        }
        self.touch();
    }

    /// 显示器重建了：之前为「系统没列出的屏」重建过的记录作废（同一块屏拔了再插可能又要重建一次）。
    pub(super) fn forget_missing_display(&mut self) {
        self.stream.rebuilt_for_missing = None;
    }

    /// 常规停流不阻塞 UI，收到停止确认后才允许创建下一路流。
    pub(super) fn stop_capture(&mut self) {
        self.observe_user_stop();
        self.stream.retry_at = None;
        self.stream.idle_at = None;
        self.capture = match std::mem::replace(&mut self.capture, CaptureState::Idle) {
            CaptureState::Ready(capture) => CaptureState::Stopping(capture.stop()),
            CaptureState::Stopping(stopping) => CaptureState::Stopping(stopping),
            _ => CaptureState::Idle,
        };
        self.clear_capture_samples();
    }

    /// 启动屏幕采集；没有屏幕录制授权时弹一次系统授权框，本次运行降级为无放大镜、无吸附。
    pub fn start_capture(&mut self) {
        self.observe_user_stop();
        if self.stream.pause.paused
            || self.stream.dormant
            || self.quitting
            || !self.capture_demand()
            || self.screens.is_empty()
            || matches!(self.capture, CaptureState::Starting(_) | CaptureState::Ready(_) | CaptureState::Stopping(_))
        {
            return;
        }
        if replayd_broken() {
            self.block_on_replayd();
            return;
        }
        self.stream.replayd_blocked = false;
        let granted = mac::screen_capture_access(true);
        self.watch_permission(!granted);
        if !granted {
            log::warn!("没有屏幕录制授权：放大镜、吸附、测距到像素边缘都不可用");
            self.capture = CaptureState::Unavailable(crate::msg!(
                "未授权屏幕录制：放大镜、吸附不可用。点这里去授权，授权后自动启用",
                "No Screen Recording permission: Magnifier and Snap are off. Click here to allow; they turn on automatically"
            ));
            self.relayout_toolbar();
            self.touch();
            return;
        }
        log::info!("屏幕录制已授权，启动采集");
        let requests = self
            .screens
            .iter()
            .map(|s| Request {
                display_id: s.display_id,
                width_px: (s.frame.w * s.scale as f64).round() as usize,
                height_px: (s.frame.h * s.scale as f64).round() as usize,
            })
            .collect();
        // 覆盖窗口和工具栏都要排除：否则会吸附到自己画的线和按钮上
        let toolbar = self.toolbar.window.as_ref().and_then(|t| t.ns.as_deref());
        let overlays = self.screens.iter().filter_map(|s| s.ns_window.as_deref());
        let lines = self.screens.iter().filter_map(Screen::line_window_number);
        let windows = overlays.chain(toolbar).map(mac::window_number).chain(lines);
        // 刚启动时还没轮询过光标，直接按系统光标位置找屏
        let cursor = mac::cursor();
        let initial = self
            .capture_target()
            .or_else(|| self.screens.iter().position(|s| s.frame.contains(cursor)))
            .and_then(|i| self.screens.get(i))
            .or(self.screens.first())
            .map_or(0, |s| s.display_id);
        self.stream.has_frame = false;
        self.stream.pause.new_session();
        let windows = windows.collect();
        self.stream.own = self.own_window_numbers();
        self.capture = CaptureState::Starting(Capture::start(requests, windows, self.stream.own.clone(), initial));
    }

    /// replayd 在漏流：再起一路就多漏一路、录屏指示一直亮，所以不起流，提示用户重启 replayd。
    fn block_on_replayd(&mut self) {
        if !self.stream.replayd_blocked {
            log::warn!("系统录屏服务 replayd 停不掉采集流，暂停启动屏幕采集；它重启后自动恢复");
            self.toast_for(
                crate::tr!(
                    "系统录屏服务出错，停不掉录屏，已暂停取像素。终端执行 killall -9 replayd（或重启电脑）后自动恢复",
                    "The system screen recording service can't stop captures, so pixel features are paused. Run killall -9 replayd in Terminal (or restart your Mac); they resume automatically"
                ),
                std::time::Duration::from_secs(8),
            );
        }
        self.stream.replayd_blocked = true;
        self.stream.replayd_at = Some(Instant::now());
        self.capture = CaptureState::Unavailable(crate::msg!(
            "系统录屏服务出错，已暂停取像素：终端执行 killall -9 replayd（或重启电脑）后自动恢复",
            "Screen recording service error, pixel features paused: run killall -9 replayd in Terminal (or restart your Mac); they resume automatically"
        ));
        self.relayout_toolbar();
        self.touch();
    }

    /// 因 replayd 停在 `Unavailable` 时，定期看它重启了没有；重启了就回到闲置，由下一轮正常启动。
    fn recheck_replayd(&mut self, now: Instant) {
        if !self.stream.replayd_blocked || !matches!(self.capture, CaptureState::Unavailable(_)) {
            return;
        }
        if self.stream.replayd_at.is_some_and(|at| now.duration_since(at) < REPLAYD_RECHECK) {
            return;
        }
        self.stream.replayd_at = Some(now);
        if replayd_broken() {
            return;
        }
        self.stream.replayd_blocked = false;
        self.capture = CaptureState::Idle;
        self.relayout_toolbar();
        self.touch();
    }

    /// 采集流该对准哪块屏（屏幕序号）；None 表示保持不动（光标在工具栏上或屏幕外时不来回切）。
    fn capture_target(&self) -> Option<usize> {
        let design = self
            .designs
            .iter()
            .rfind(|d| d.visible && d.difference)
            .and_then(|d| self.screens.iter().position(|s| s.key == d.display));
        pick_target(self.loupe_lock.map(|(screen, _)| screen), self.pointer.map(|p| p.screen), design)
    }

    /// 只有一路采集流：需要像素的屏变了就把它切过去。
    pub(super) fn follow_capture_target(&mut self) {
        let Some(display_id) = self.capture_target().and_then(|i| self.screens.get(i)).map(|s| s.display_id) else {
            return;
        };
        let missing =
            matches!(&self.capture, CaptureState::Ready(c) if c.wanted() != display_id && c.lacks_target(display_id));
        if missing {
            // 只重建一次：系统还是没列出它时，别每次光标过去都重建
            if self.stream.rebuilt_for_missing != Some(display_id) {
                log::warn!("采集流里没有显示器 {display_id}（建流时系统还没列出它），重建采集");
                self.stream.rebuilt_for_missing = Some(display_id);
                self.stop_capture();
                self.schedule_capture_retry();
            }
            return;
        }
        if let CaptureState::Ready(capture) = &mut self.capture
            && capture.wanted() != display_id
        {
            capture.retarget(display_id);
            if capture.wanted() != display_id {
                return;
            }
            // 切换期间读不到像素：旧屏的放大镜、对齐分析要清掉，不能停在旧画面上
            self.clear_capture_samples();
        }
    }

    pub(super) fn poll_capture(&mut self) {
        let now = Instant::now();
        self.observe_user_stop();
        self.update_capture_dormancy(now);
        let demand = !self.quitting && !self.stream.pause.paused && !self.stream.dormant && self.capture_demand();
        if matches!(&self.capture, CaptureState::Stopping(stopping) if stopping.is_complete()) {
            self.capture = CaptureState::Idle;
            self.touch();
        }
        if !demand {
            self.stream.retry_at = None;
            self.watch_permission(false);
            let since = *self.stream.idle_at.get_or_insert(now);
            // 准备阶段尚未启动系统流，可以直接取消，晚到结果不会开启采集。
            if matches!(self.capture, CaptureState::Starting(_) | CaptureState::Unavailable(_))
                || (matches!(self.capture, CaptureState::Ready(_))
                    && (self.stream.pause.paused || self.stream.dormant || now.duration_since(since) >= IDLE_GRACE))
            {
                log::info!("没有像素需求，暂停屏幕采集");
                self.stop_capture();
            }
            return;
        }
        if matches!(self.capture, CaptureState::Starting(_) | CaptureState::Ready(_))
            && self.stream.own != self.own_window_numbers()
        {
            log::info!("设置窗口或欢迎窗开关了，重建采集");
            self.stop_capture();
        }
        self.stream.idle_at = None;
        if let CaptureState::Stopping(stopping) = &mut self.capture {
            if stopping.take_stuck() {
                self.toast_for(
                    crate::tr!(
                        "屏幕采集停不下来，放大镜和吸附暂时不可用。重启 Onspec 可恢复（或在终端执行 killall -9 replayd）",
                        "Screen capture won't stop; Magnifier and Snap are unavailable. Restart Onspec, or run killall -9 replayd in Terminal"
                    ),
                    std::time::Duration::from_secs(8),
                );
            }
            return;
        }
        if self.stream.retry_at.is_some_and(|at| now < at) {
            return;
        }
        self.recheck_replayd(now);
        if matches!(self.capture, CaptureState::Idle) {
            self.start_capture();
        }
        if let CaptureState::Ready(capture) = &mut self.capture {
            capture.nudge_idle_switch();
            if capture.silent() {
                self.toast_for(
                    crate::tr!(
                        "屏幕采集没有回应：系统录屏服务可能卡住了。重启电脑可恢复（或在终端执行 killall -9 replayd）",
                        "Screen capture isn't responding. Restart your Mac, or run killall -9 replayd in Terminal"
                    ),
                    std::time::Duration::from_secs(8),
                );
            }
        }
        if let CaptureState::Ready(capture) = &self.capture
            && let Some(trouble) = capture.trouble()
        {
            // 换屏超时也会走到这里，旧系统流未必已停：必须先等停流确认。
            let user_stopped = capture.stop_reason() == Some(StopReason::User);
            self.stop_capture();
            if trouble == Trouble::StillScreen && !self.stream.quick_rebuilt {
                // 切到画面静止的屏：停流确认后马上重建（新流先出一帧），锁定的放大镜也留着
                self.stream.quick_rebuilt = true;
            } else {
                if !user_stopped {
                    self.schedule_capture_retry();
                }
                self.loupe_lock = None;
            }
            self.relayout_toolbar();
            self.touch();
        }
        if self.stream.retry_at.is_some_and(|t| now >= t) {
            self.stream.retry_at = None;
            log::info!("重新启动屏幕采集");
            self.start_capture();
        }
        if !self.stream.has_frame
            && let CaptureState::Ready(capture) = &self.capture
            && capture.frame_seq(capture.wanted()).is_some()
        {
            self.stream.has_frame = true;
            self.stream.retry_backoff = CAPTURE_RETRY;
            self.stream.quick_rebuilt = false;
            self.touch();
        }
        let CaptureState::Starting(pending) = &self.capture else { return };
        match pending.try_take() {
            None => {}
            Some(Ok(mut capture)) => {
                capture.begin();
                log::info!("屏幕采集已准备，提交启动");
                self.capture = CaptureState::Ready(capture);
                self.capture_became_ready();
                self.relayout_toolbar();
                self.touch();
            }
            Some(Err(err)) => {
                log::error!("屏幕采集启动失败：{err:#}", err = crate::i18n::Zh(&err));
                self.capture = CaptureState::Unavailable(crate::msg!(
                    "屏幕采集启动失败：{err}",
                    "Screen capture failed to start: {err}"
                ));
                self.schedule_capture_retry();
                self.relayout_toolbar();
                self.touch();
            }
        }
    }

    pub(super) fn update_analysis(&mut self) {
        if !self.visible || (self.drag.is_none() && !matches!(self.tool, Tool::Vertical | Tool::Horizontal | Tool::Box))
        {
            self.analysis = None;
            return;
        }
        let CaptureState::Ready(capture) = &self.capture else {
            self.analysis = None;
            return;
        };
        let Some(guide) = self.drag.or(self.selected).and_then(|id| self.guides.get(id)) else {
            self.analysis = None;
            return;
        };
        let fresh = self
            .analysis
            .as_ref()
            .is_some_and(|a| a.guide == guide.id && a.pos == guide.pos && a.at.elapsed() < ANALYSIS_INTERVAL);
        let Some(screen) = self.screens.iter().find(|s| s.key == guide.display) else { return };
        if fresh || !self.visible {
            return;
        }
        let scale = screen.scale;
        let boundary = (guide.pos * scale).round() as usize;
        let reach = (ALIGN_REACH * scale).round() as usize;
        let (w_px, h_px) = ((screen.frame.w * scale as f64) as usize, (screen.frame.h * scale as f64) as usize);
        let start = boundary as i64 - reach as i64 - 1;
        let side = reach * 2 + 2;
        let region = match guide.axis {
            Axis::Vertical => capture.region(screen.display_id, start, 0, side, h_px),
            Axis::Horizontal => capture.region(screen.display_id, 0, start, w_px, side),
        };
        let runs = region
            .map(|r| {
                let min_run = (ALIGN_MIN_RUN * scale).round() as usize;
                snap::alignment_runs(&r, guide.axis, boundary, reach, EDGE_THRESHOLD, min_run)
            })
            .unwrap_or_default();
        self.analysis = Some(Analysis { guide: guide.id, pos: guide.pos, runs, at: Instant::now() });
        self.touch();
    }

    /// 放大镜：锁定时取锁定点周围，否则在需要读像素的状态下取光标周围。
    pub(super) fn update_loupe(&mut self, around_pointer: Option<&Region>) {
        self.loupe = if !self.settings.loupe_on() || !self.visible {
            None
        } else if let Some((screen, center)) = self.loupe_lock {
            self.sample_loupe(screen, center, None, true)
        } else if self.loupe_in_the_way() {
            None
        } else {
            match (around_pointer, self.pointer) {
                // 光标在晾衣绳上时收起：放大镜跟着光标，会盖住照片的提示和旁边的照片
                (Some(_), Some(p)) if self.line_grabbed() || self.line_hit(p.screen, p.local).is_some() => None,
                (Some(region), Some(p)) => {
                    let scale = self.screens[p.screen].scale;
                    let center = ((p.local.0 * scale).floor() as i64, (p.local.1 * scale).floor() as i64);
                    self.sample_loupe(p.screen, center, Some(region), false)
                }
                _ => None,
            }
        };
    }

    /// 放大镜只在要对准像素时有用（放线、测量、框选、挑截图区域）；画标注、摆图片、选好了截图区域之后只会挡住画面。
    pub(super) fn loupe_in_the_way(&self) -> bool {
        use super::box_edit::BoxHit;
        use super::region_capture::Phase;
        // 挪距离的数字用不着对准像素
        if self.gap_drag().is_some() {
            return true;
        }
        if self.capturing() {
            // 按住 ⌥ 放线、拖线时要对准像素
            if self.placing_axis().is_some() || self.drag.is_some() {
                return false;
            }
            return match self.region_phase() {
                // 拖边、角时还要对准像素
                Some(Phase::Selected { grab, .. }) => !grab.is_some_and(|g| matches!(g.hit(), BoxHit::Resize { .. })),
                _ => false,
            };
        }
        match self.tool {
            Tool::Annotate => true,
            // 按住 ⌥ 放线时要对准像素；光标在图上时仍收起：读到的是图下面的画面，⌥ 滚轮调透明度时也会挡住图
            Tool::Overlay => {
                let on_image = self.pointer.is_some_and(|p| self.design_wants_mouse(p.screen, p.local));
                on_image || (self.placing_axis().is_none() && self.drag.is_none())
            }
            _ => false,
        }
    }

    /// 打开 / 关闭放大镜（Z、⌃⌥Z、工具栏按钮、菜单）。
    pub(super) fn toggle_loupe(&mut self) {
        let on = !self.settings.loupe_on();
        self.settings.set_loupe_on(on);
        self.loupe_lock = None;
        if on {
            self.resume_capture_from_user();
        }
        self.mark_dirty();
        let live = self.capturing() || self.tool != Tool::Pointer;
        self.toast(match (on, live) {
            (true, true) if self.loupe_in_the_way() => crate::tr!(
                "放大镜：开（画标注、摆图片和选好截图区域后不显示，免得挡住画面）",
                "Magnifier: on (hidden while annotating, placing an image, or after selecting an area)"
            ),
            (true, true) => crate::tr!("放大镜：开（Z 关闭）", "Magnifier: on (Z turns it off)"),
            (true, false) => crate::tr!(
                "放大镜：开（放线、测量和截图时显示）",
                "Magnifier: on (shows while placing guides, measuring and capturing)"
            ),
            (false, true) => crate::tr!("放大镜：关（Z 再打开）", "Magnifier: off (Z turns it back on)"),
            (false, false) => crate::tr!("放大镜：关（⌃⌥Z 再打开）", "Magnifier: off (⌃⌥Z turns it back on)"),
        });
    }

    /// 工具栏放大镜按钮的右键：跟随光标 ↔ 停靠在工具栏旁，关着时顺便打开。
    pub(super) fn move_loupe(&mut self) {
        self.settings.loupe_docked = !self.settings.loupe_docked;
        self.settings.set_loupe_on(true);
        self.loupe_lock = None;
        self.resume_capture_from_user();
        self.mark_dirty();
        self.toast(self.settings.loupe.label());
    }

    /// 光标处的颜色：放大镜显示着就取它的中心，否则直接读光标下的那个像素（放大镜关着也能取色）。
    pub(super) fn color_at_pointer(&self) -> Option<crate::platform::color::Picked> {
        if let Some(loupe) = &self.loupe {
            return Some(loupe.color);
        }
        let p = self.pointer?;
        let s = self.screens.get(p.screen)?;
        let (x, y) = ((p.local.0 * s.scale).floor() as i64, (p.local.1 * s.scale).floor() as i64);
        let region = self.pixel_region(p.screen, x, y, 1, 1)?;
        let rgb = region.get(usize::try_from(x).ok()?, usize::try_from(y).ok()?)?;
        Some(if self.capturing() {
            crate::platform::color::Picked { rgb, clipped: false }
        } else {
            self.pick_color(s.display_id, rgb)
        })
    }

    fn sample_loupe(&self, screen: usize, center: (i64, i64), region: Option<&Region>, locked: bool) -> Option<Loupe> {
        let s = &self.screens[screen];
        let n = loupe_pixels(self.settings.loupe_zoom, s.scale);
        let half = (n / 2) as i64;
        let origin = (center.0 - half, center.1 - half);
        let fetched;
        let region = match region {
            Some(r) => r,
            None => {
                fetched = self.pixel_region(screen, origin.0, origin.1, n, n)?;
                &fetched
            }
        };
        let pixels = (0..n as i64)
            .flat_map(|dy| (0..n as i64).map(move |dx| (origin.0 + dx, origin.1 + dy)))
            .map(|(x, y)| match (usize::try_from(x), usize::try_from(y)) {
                (Ok(x), Ok(y)) => region.get(x, y).unwrap_or([0, 0, 0]),
                _ => [0, 0, 0],
            })
            .collect::<Vec<_>>();
        let rgb = pixels[(n / 2) * n + n / 2];
        let color = if self.capturing() {
            crate::platform::color::Picked { rgb, clipped: false }
        } else {
            self.pick_color(s.display_id, rgb)
        };
        Some(Loupe { screen, origin, n, pixels, locked, color })
    }

    /// 切换放大镜倍率；返回是否变了。
    pub(super) fn step_zoom(&mut self, up: bool) -> bool {
        let i = ZOOMS.iter().position(|&z| z == self.settings.loupe_zoom).unwrap_or(2);
        let j = if up { (i + 1).min(ZOOMS.len() - 1) } else { i.saturating_sub(1) };
        if i == j {
            return false;
        }
        self.settings.loupe_zoom = ZOOMS[j];
        self.mark_dirty();
        self.toast(crate::trf!("放大镜 {}×", "Magnifier {}×", ZOOMS[j]));
        true
    }

    /// ⌘L：把放大镜钉在当前中心像素上，再按一次解锁。
    pub(super) fn toggle_loupe_lock(&mut self) {
        if self.loupe_lock.take().is_some() {
            self.toast(crate::tr!("放大镜已解锁", "Magnifier unlocked"));
            return;
        }
        let Some(loupe) = &self.loupe else {
            self.toast(crate::tr!(
                "放大镜没有显示：按 Z 打开，或换到放线、测量工具",
                "The Magnifier isn't showing. Press Z to turn it on, or switch to a guide or measuring tool"
            ));
            return;
        };
        let half = (loupe.n / 2) as i64;
        self.loupe_lock = Some((loupe.screen, (loupe.origin.0 + half, loupe.origin.1 + half)));
        self.toast(crate::tr!(
            "放大镜已锁定：方向键移动采样点，⌘L 解锁",
            "Magnifier locked: arrow keys move the sample point, ⌘L unlocks"
        ));
    }

    /// 锁定时方向键移动采样点：1 个物理像素，按住 ⇧ 时 10pt。返回是否处理了。
    pub(super) fn move_loupe_lock(&mut self, dx: i8, dy: i8, big: bool) -> bool {
        let Some((screen, (x, y))) = self.loupe_lock else { return false };
        let s = &self.screens[screen];
        let step = if big { (10.0 * s.scale) as i64 } else { 1 };
        let (w, h) = ((s.frame.w * s.scale as f64) as i64, (s.frame.h * s.scale as f64) as i64);
        let next = ((x + dx as i64 * step).clamp(0, w - 1), (y + dy as i64 * step).clamp(0, h - 1));
        self.loupe_lock = Some((screen, next));
        self.touch();
        true
    }

    /// 屏幕内一点周围的平均亮度（0–1），自动对比用；没有像素时 None。
    pub fn luma_at(&self, screen: usize, at: (f32, f32)) -> Option<f32> {
        let s = self.screens.get(screen)?;
        let (x, y) = ((at.0 * s.scale) as i64, (at.1 * s.scale) as i64);
        let region = self.pixel_region(screen, x - 2, y - 2, 5, 5)?;
        let sum: f32 = region.px.iter().map(|p| 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32).sum();
        Some(sum / region.px.len().max(1) as f32 / 255.0)
    }

    pub(super) fn pixel_region(&self, screen: usize, x: i64, y: i64, w: usize, h: usize) -> Option<Region> {
        if self.capturing() || self.frozen_exporting() {
            return self.frozen_frame(screen)?.shot.region(x, y, w, h);
        }
        let CaptureState::Ready(capture) = &self.capture else { return None };
        capture.region(self.screens.get(screen)?.display_id, x, y, w, h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loupe_pixel_count_is_odd_and_fits_side() {
        for scale in [1.0, 2.0] {
            for zoom in ZOOMS {
                let n = loupe_pixels(zoom, scale);
                assert_eq!(n % 2, 1, "奇数，光标在正中");
                assert!(n as f32 * loupe_cell(zoom, scale) <= LOUPE_SIDE);
            }
        }
        assert_eq!(loupe_pixels(16, 2.0), 21, "Retina 默认 16 倍看 21×21 像素");
    }

    #[test]
    fn ordinary_tool_selection_cannot_resume_old_difference_capture() {
        let mut demand = Demand::idle();
        demand.tool = Tool::Annotate;
        demand.difference = true;
        assert!(demand.needed());
        assert!(!demand.selected_tool_needs_capture(), "普通标注不能凭旧差异需求恢复录屏");
        let mut demand = Demand::idle();
        demand.tool = Tool::Overlay;
        demand.difference = true;
        assert!(demand.selected_tool_needs_capture(), "明确重选差异叠加工具可以恢复");
    }

    #[test]
    fn user_stop_blocks_old_demand_until_explicit_resume() {
        let mut pause = UserPause::default();
        assert!(pause.observe(Some(StopReason::User)));
        assert!(pause.paused);
        assert!(!pause.observe(Some(StopReason::System)));
        assert!(pause.paused, "系统恢复不能解除用户暂停");
        pause.resume();
        assert!(!pause.paused);
        assert!(!pause.observe(Some(StopReason::User)), "同一旧会话的停止不能覆盖明确恢复动作");
        assert!(!pause.paused);
        pause.new_session();
        assert!(pause.observe(Some(StopReason::User)), "新会话的主动停止必须再次生效");
        assert!(pause.paused);
    }

    #[test]
    fn system_failure_does_not_become_user_pause() {
        let mut pause = UserPause::default();
        assert!(!pause.observe(Some(StopReason::System)));
        assert!(!pause.observe(Some(StopReason::Failure)));
        assert!(!pause.observe(None));
        assert!(!pause.paused);
    }

    #[test]
    fn idle_pointer_and_control_chords_do_not_need_capture() {
        let mut demand = Demand::idle();
        demand.pointer = true;
        demand.selected = true;
        demand.loupe = true;
        demand.snapping = true;
        assert!(!demand.needed(), "静态选中参考线不应采集");
        demand.ctrl = true;
        assert!(!demand.needed(), "Ctrl 不再触发临时测距");
        demand.alt = true;
        assert!(!demand.needed(), "Ctrl+Alt 组合键不应临时取像素");
    }

    #[test]
    fn capture_tracks_pixel_tools_instead_of_all_editing() {
        let mut demand = Demand::idle();
        demand.pointer = true;
        for tool in [super::super::Tool::Overlay, super::super::Tool::Annotate] {
            demand.tool = tool;
            assert!(!demand.needed(), "普通叠加和标注不读屏幕");
        }
        demand.tool = super::super::Tool::Measure;
        assert!(demand.needed(), "主动测距与吸附开关无关");
        demand.tool = super::super::Tool::Box;
        assert!(!demand.needed());
        demand.snapping = true;
        assert!(demand.needed());
        demand.ctrl = true;
        demand.tool = super::super::Tool::Pointer;
        assert!(!demand.needed());
    }

    #[test]
    fn frozen_selection_needs_no_live_stream_even_with_pixel_tools() {
        for consumer in 0..3 {
            let mut demand = Demand::idle();
            match consumer {
                0 => {
                    demand.loupe = true;
                    demand.locked = true;
                }
                1 => {
                    demand.tool = super::super::Tool::Annotate;
                    demand.mosaic = true;
                }
                _ => demand.difference = true,
            }
            assert!(demand.needed());
            demand.capturing = true;
            assert!(!demand.needed(), "冻结模式从静态帧取样");
            demand.capturing = false;
            demand.visible = false;
            assert!(!demand.needed(), "隐藏状态不得保持像素需求");
        }
    }

    #[test]
    fn capture_sleeps_only_when_nobody_is_there() {
        let due = CAPTURE_IDLE_SLEEP;
        let early = CAPTURE_IDLE_SLEEP - Duration::from_millis(1);
        assert!(should_sleep(false, false, true, due), "流开着、到了时限又没人操作：休眠");
        assert!(!should_sleep(false, false, true, early), "没到时限不休眠");
        assert!(!should_sleep(true, false, true, due), "已经休眠了不再重复");
        assert!(!should_sleep(false, true, true, due), "拖动中光标不动，手还在上面，不算无人操作");
        assert!(!should_sleep(false, false, false, due), "没有流就没什么可停的");
    }

    /// 间隔序列：5 → 10 → 20 → 40 → 60 → 60（封顶），成功拿到帧后回到 5。
    /// 复位那一步发生在 `poll_capture` 看到第一帧时，那条路径要真实的 SCK 流，这里只锁间隔。
    #[test]
    fn capture_retry_backs_off_and_resets() {
        let mut r = Ruler::new(crate::model::store::Saved::default(), None);
        let wait = |r: &mut Ruler| {
            let before = Instant::now();
            r.schedule_capture_retry();
            r.stream.retry_at.expect("安排了重试").duration_since(before).as_secs()
        };
        assert_eq!([wait(&mut r), wait(&mut r), wait(&mut r)], [5, 10, 20], "每失败一次翻倍");
        assert_eq!([wait(&mut r), wait(&mut r), wait(&mut r)], [40, 60, 60], "封顶 60 秒");
        r.stream.retry_backoff = CAPTURE_RETRY;
        assert_eq!(wait(&mut r), 5, "成功过一次就从头算");
    }

    #[test]
    fn capture_follows_lock_then_pointer_then_design() {
        assert_eq!(pick_target(Some(1), Some(0), Some(2)), Some(1), "锁定的放大镜优先");
        assert_eq!(pick_target(None, Some(0), Some(2)), Some(0), "其次光标所在屏");
        assert_eq!(pick_target(None, None, Some(2)), Some(2), "光标不在屏上时，差异模式的设计稿");
        assert_eq!(pick_target(None, None, None), None, "都没有就保持不动");
    }
}
