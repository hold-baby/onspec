//! 读屏幕像素（放大镜、边缘吸附、对齐检查用）。
//!
//! 只开**一路** ScreenCaptureKit 连续流，对准需要像素的那块屏（通常是光标所在屏），换屏时用
//! `updateContentFilter` 切过去。实测（内建屏 + LG 4K）每块屏各开一路时，后启动的那一路永远不出画面，
//! 换启动顺序、换过滤方式、减小尺寸都一样；而一路流切换显示器能持续出帧。
//! 只保留最新一帧；需要时在主线程锁住这一帧拷出一小块。
//! 单次截图（SCScreenshotManager）实测一次约 50ms，跟不上拖动，所以用连续流（本进程 CPU 接近 0）。
//! 流里排除了本应用的窗口，否则会吸附到自己画的参考线上。

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::CGColorSpace;
use objc2_core_media::CMSampleBuffer;
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight,
    CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    kCVImageBufferCGColorSpaceKey,
};
use objc2_foundation::NSError;
use objc2_screen_capture_kit::{
    SCContentFilter, SCShareableContent, SCStream, SCStreamDelegate, SCStreamErrorCode, SCStreamErrorDomain,
    SCStreamOutput, SCStreamOutputType,
};

use crate::model::snap::Region;

mod replayd;
mod setup;
mod stream_state;

pub use replayd::replayd_broken;
use setup::{build, configuration};
pub use stream_state::StopReason;
use stream_state::*;

/// kCVPixelFormatType_32BGRA
const PIXEL_FORMAT_BGRA: u32 = u32::from_be_bytes(*b"BGRA");
/// 拖动时对帧率要求不高，30fps 足够，还能少一半开销。
const FRAMES_PER_SECOND: i32 = 30;
/// SCK 的帧队列深度（可取 3–8）。只保留最新一帧，多存的帧用不上，但每一帧都是一整屏物理像素的
/// IOSurface：4K 屏一帧 3840×2160×4 ≈ 31.6MiB，队列每深一格就多占这么多。取允许的最小值 3。
const QUEUE_DEPTH: isize = 3;

/// 一帧的像素缓冲。CVPixelBuffer 是引用计数的 CF 对象，跨线程只做转交，不并发读写。
struct Frame(CFRetained<CVPixelBuffer>);
// SAFETY: 帧由采集队列写入、主线程读取，两边都只经过 `Shared::state` 的 Mutex。
unsafe impl Send for Frame {}

static NO_COLOR_SPACE_LOGGED: AtomicBool = AtomicBool::new(false);

/// 切换的两个更新都完成后，等这么久还没有画面就催一次（见 `nudge_idle_switch`）。
const NUDGE_AFTER: Duration = Duration::from_millis(500);
/// 流启动后多久还没有任何回调就报「系统录屏服务卡住」。正常第一帧在 150ms 内。
const SILENT_AFTER: Duration = Duration::from_secs(3);
/// 切换超过这么久，完成回调还没来齐、或者帧尺寸一直对不上，就当采集坏了，交给上层重建。
const SWITCH_TIMEOUT: Duration = Duration::from_secs(2);
/// 要求停流后多久还没确认就提示用户（不放行新流，见 `Lifecycle::stuck`）。
const STOP_STUCK_AFTER: Duration = Duration::from_secs(3);
/// 读可采集内容（`getShareableContent`）多久不回调算失败，交给重试。正常几十毫秒。
const START_TIMEOUT: Duration = Duration::from_secs(10);

/// 采集流出了问题，调用方要停掉它。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// 流停了（锁屏、休眠、授权被撤销、显示器被拔掉等）或坏了：按退避重试。
    Broken,
    /// 切到画面静止的屏上没等到帧：重建就有帧，不用等退避。
    StillScreen,
}

/// 正在切换到的显示器。过滤器换好之前的帧是旧屏画面（实测还会被缩放进新尺寸，左右黑边），一律丢掉；
/// 过滤器换好、尺寸还没换好时，先存下尺寸已经对的帧，免得画面静止时 SCK 不再重发、一直拿不到首帧。
struct Switch {
    /// 每次切换加一，迟到的完成回调对不上就不算数。
    generation: u64,
    display_id: u32,
    size: (usize, usize),
    filter_done: bool,
    config_done: bool,
    pending: Option<Frame>,
    warned: bool,
    /// 两个更新都完成了还没等到帧时，已经重发过一次配置催帧。
    nudged: bool,
    since: Instant,
}

#[derive(Default)]
struct State {
    /// 最新一帧，以及它属于哪块屏。
    frame: Option<(u32, Frame)>,
    switching: Option<Switch>,
    generation: u64,
    /// 收到过多少帧新画面，换屏也不清零：差异图拿它判断画面变没变，切回来时不会和切走前的计数撞上。
    frames: u64,
    /// 流眼下实际出的帧尺寸（最近一次切换完成时的）。不在切换中时尺寸对不上的帧是迟到的旧帧，丢掉。
    live_size: Option<(usize, usize)>,
}

impl State {
    fn adopt(&mut self, frame: Frame, size: (usize, usize)) {
        let Some(switch) = self.switching.take() else { return };
        log::info!(
            "采集已切到显示器 {}：第一帧 {}×{}，切换用时 {:?}",
            switch.display_id,
            size.0,
            size.1,
            switch.since.elapsed()
        );
        self.frame = Some((switch.display_id, frame));
        self.frames += 1;
        self.live_size = Some(size);
    }
}

/// 采集线程与主线程共享：最新一帧、切换进度，以及流是否已经停了（锁屏、休眠、授权被撤销、显示器被拔掉）。
#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    /// 启动完成之前不能切换：实测启动中途调 updateContentFilter，完成回调永远不来，流一直没画面。
    started: AtomicBool,
    /// 流回调过几次（含不带图像的空闲帧）：启动后一直是 0 说明系统录屏服务卡住了。
    callbacks: AtomicU64,
    /// 启动完成的时刻（静默诊断从这里算，启动本身慢不算）。
    started_at: Mutex<Option<Instant>>,
    stopped: AtomicBool,
    lifecycle: Mutex<Lifecycle>,
    stop_completed: Condvar,
    stop_reason: Mutex<Option<StopReason>>,
    /// 停流时 replayd 说这一路不存在，而它确实跑起来过：会话漏在 replayd 里（见 `replayd`）。
    leaked: AtomicBool,
}

impl Shared {
    fn record_stop_reason(&self, reason: StopReason) {
        if let Ok(mut current) = self.stop_reason.lock()
            && *current != Some(StopReason::User)
        {
            *current = Some(reason);
        }
    }

    fn stop_reason(&self) -> Option<StopReason> {
        self.stop_reason.lock().ok().and_then(|reason| *reason)
    }

    /// 流停了就丢掉最后一帧：宁可没有吸附，也不要拿过期画面吸附。
    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        if let Ok(mut state) = self.state.lock() {
            state.frame = None;
        }
    }

    /// 采集线程收到一帧画面。
    fn receive(&self, buffer: CFRetained<CVPixelBuffer>) {
        if self.stopped.load(Ordering::SeqCst) {
            return;
        }
        let size = (CVPixelBufferGetWidth(&buffer), CVPixelBufferGetHeight(&buffer));
        let Ok(mut state) = self.state.lock() else { return };
        // 与 stop 清空帧使用同一把锁，阻止取消前已经排队的回调重新填入旧帧。
        if self.stopped.load(Ordering::SeqCst) {
            return;
        }
        if let Some(switch) = state.switching.as_mut() {
            match judge(switch.filter_done, switch.config_done, switch.size, size) {
                Verdict::Drop => {}
                Verdict::WrongSize => {
                    if !switch.warned {
                        switch.warned = true;
                        log::warn!(
                            "采集切到显示器 {} 后帧尺寸 {size:?}，要的是 {:?}，等下一帧",
                            switch.display_id,
                            switch.size
                        );
                    }
                }
                Verdict::Keep => switch.pending = Some(Frame(buffer)),
                Verdict::Adopt => state.adopt(Frame(buffer), size),
            }
            return;
        }
        if state.live_size != Some(size) {
            return;
        }
        if let Some((display_id, _)) = state.frame.take() {
            state.frame = Some((display_id, Frame(buffer)));
            state.frames += 1;
        }
    }

    /// 切换的一个更新完成了。`filter` 为 true 是过滤器，否则是尺寸。
    fn update_done(&self, generation: u64, filter: bool, error: *mut NSError) {
        let Ok(mut state) = self.state.lock() else { return };
        let Some(switch) = state.switching.as_mut().filter(|s| s.generation == generation) else { return };
        if !error.is_null() {
            // 不能只清掉切换状态：wanted 已经改了，上层不会再切，这块屏就永远没画面。交给上层重建采集。
            log::error!("采集切到显示器 {} 失败：{}，重建采集", switch.display_id, describe(error));
            state.switching = None;
            state.frame = None;
            self.stopped.store(true, Ordering::SeqCst);
            return;
        }
        if filter {
            switch.filter_done = true;
        } else {
            switch.config_done = true;
        }
        if switch.filter_done
            && switch.config_done
            && let Some(frame) = switch.pending.take()
        {
            let size = switch.size;
            state.adopt(frame, size);
        }
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "OnspecFrameOutput"]
    #[ivars = Arc<Shared>]
    struct FrameOutput;

    unsafe impl NSObjectProtocol for FrameOutput {}

    unsafe impl SCStreamOutput for FrameOutput {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn stream_did_output(&self, _stream: &SCStream, sample: &CMSampleBuffer, kind: SCStreamOutputType) {
            self.ivars().callbacks.fetch_add(1, Ordering::Relaxed);
            if kind != SCStreamOutputType::Screen {
                return;
            }
            // 画面没变化时 SCK 发的是不带图像的空闲帧，保留上一帧即可。
            if let Some(buffer) = unsafe { sample.image_buffer() } {
                self.ivars().receive(buffer);
            }
        }
    }

    unsafe impl SCStreamDelegate for FrameOutput {
        #[unsafe(method(stream:didStopWithError:))]
        fn stream_did_stop(&self, _stream: &SCStream, error: &NSError) {
            let domain = error.domain();
            let code = error.code();
            let reason = classify_stop(&domain, code);
            // 原因必须先发布，上层看到 stopped 或停止确认后即可正确决定是否重试。
            self.ivars().record_stop_reason(reason);
            log::warn!("屏幕采集流停止：domain={domain} code={code} reason={reason:?}：{}", error.localizedDescription());
            self.ivars().stop();
            if let Ok(mut lifecycle) = self.ivars().lifecycle.lock() {
                lifecycle.stopped(true);
                self.ivars().stop_completed.notify_all();
            }
        }
    }
);

impl FrameOutput {
    fn new(shared: Arc<Shared>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(shared);
        unsafe { msg_send![super(this), init] }
    }
}

/// 要采集的显示器：CGDirectDisplayID 与物理像素尺寸。
#[derive(Clone, Debug)]
pub struct Request {
    pub display_id: u32,
    pub width_px: usize,
    pub height_px: usize,
}

/// 一块屏的过滤器和尺寸，换屏时直接用。
struct Target {
    display_id: u32,
    filter: Retained<SCContentFilter>,
    size: (usize, usize),
}

pub struct Capture {
    shared: Arc<Shared>,
    stream: Retained<SCStream>,
    targets: Vec<Target>,
    /// 最近一次要求对准的屏（切换可能还没完成）。
    wanted: u32,
    silence_reported: bool,
    stopped_by_hand: bool,
    _output: Retained<FrameOutput>,
    _queue: DispatchRetained<DispatchQueue>,
}

/// 把在 SCK 回调线程里建好的流交回主线程。
struct Handoff(Capture);
// SAFETY: 这些对象建好后只在主线程持有和调用，回调线程不再碰它们。
unsafe impl Send for Handoff {}

/// 正在准备的采集；后台只构建对象，主线程接收后才决定是否 `begin`。
pub struct Pending {
    receiver: mpsc::Receiver<Result<Handoff>>,
    since: Instant,
}

impl Pending {
    /// 准备好了、失败了或等太久了时返回结果；还在等时为 None。
    pub fn try_take(&self) -> Option<Result<Capture>> {
        match self.receiver.try_recv() {
            Ok(result) => Some(result.map(|h| h.0)),
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err(anyhow!(crate::msg!("读取可采集内容没有返回", "Getting the screen content returned nothing"))))
            }
            Err(mpsc::TryRecvError::Empty) if self.since.elapsed() >= START_TIMEOUT => {
                log::warn!("读取可采集内容 {START_TIMEOUT:?} 没有回调");
                Some(Err(anyhow!(crate::msg!("读取可采集内容超时", "Timed out getting the screen content"))))
            }
            Err(mpsc::TryRecvError::Empty) => None,
        }
    }
}

impl Capture {
    pub fn stop_reason(&self) -> Option<StopReason> {
        self.shared.stop_reason()
    }

    /// 异步准备采集，先对准 `initial` 这块屏；取到结果后调用 `begin` 才启动。
    /// `exclude_windows` 是本应用覆盖窗口的 windowNumber，`keep_windows` 是本应用里照样要采集的窗口（设置窗口、欢迎窗）。
    pub fn start(requests: Vec<Request>, exclude_windows: Vec<u32>, keep_windows: Vec<u32>, initial: u32) -> Pending {
        let (tx, rx) = mpsc::channel::<Result<Handoff>>();
        let block = RcBlock::new(move |content: *mut SCShareableContent, error: *mut NSError| {
            let result = match unsafe { content.as_ref() } {
                Some(content) => build(content, &requests, &exclude_windows, &keep_windows, initial).map(Handoff),
                None => Err(anyhow!(crate::msg!(
                    "读取可采集内容失败：{}",
                    "Couldn't get the screen content: {}",
                    describe(error)
                ))),
            };
            let _ = tx.send(result);
        });
        unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&block) };
        Pending { receiver: rx, since: Instant::now() }
    }

    /// 最近一次要求对准的屏。
    pub fn wanted(&self) -> u32 {
        self.wanted
    }

    /// 流已经启动、却切不过去这块屏：建流时系统还没列出它（刚接上），只能重建。
    pub fn lacks_target(&self, display_id: u32) -> bool {
        self.shared.started.load(Ordering::SeqCst) && !self.targets.iter().any(|t| t.display_id == display_id)
    }

    /// 把流切到另一块屏；已经对准它、或流还没启动完时什么都不做（下次再来）。没有这块屏时见 `lacks_target`。
    /// 切换完成前 `region` 对两块屏都返回 None。
    pub fn retarget(&mut self, display_id: u32) {
        if display_id == self.wanted || !self.shared.started.load(Ordering::SeqCst) {
            return;
        }
        let Some(target) = self.targets.iter().find(|t| t.display_id == display_id) else { return };
        self.wanted = display_id;
        let generation = {
            let Ok(mut state) = self.shared.state.lock() else { return };
            state.generation += 1;
            state.frame = None;
            state.switching = Some(Switch {
                generation: state.generation,
                display_id,
                size: target.size,
                filter_done: false,
                config_done: false,
                pending: None,
                warned: false,
                nudged: false,
                since: Instant::now(),
            });
            state.generation
        };
        log::info!("采集切换：→ 显示器 {display_id}");
        // 先换过滤器再换尺寸：反过来时中间会有一帧「旧屏画面按新尺寸」的帧
        let shared = self.shared.clone();
        let filter_done = RcBlock::new(move |error: *mut NSError| shared.update_done(generation, true, error));
        unsafe { self.stream.updateContentFilter_completionHandler(&target.filter, Some(&filter_done)) };
        let shared = self.shared.clone();
        let config_done = RcBlock::new(move |error: *mut NSError| shared.update_done(generation, false, error));
        let config = configuration(target.size);
        unsafe { self.stream.updateConfiguration_completionHandler(&config, Some(&config_done)) };
    }

    /// 这块屏到目前为止收到的新画面数；流没对准这块屏时为 None。
    pub fn frame_seq(&self, display_id: u32) -> Option<u64> {
        let state = self.shared.state.lock().ok()?;
        state.frame.as_ref().filter(|(id, _)| *id == display_id).map(|_| state.frames)
    }

    /// 流停了（锁屏、休眠、授权被撤销、显示器被拔掉等），需要重新启动采集。
    /// 切换的两个更新都完成了、却一直没等到帧：画面静止时 SCK 不发新帧，而切换后那一帧可能早于回调到、被当旧帧丢了
    /// （两块屏尺寸相同时没法靠尺寸认出来）。重发一次配置催出一帧；还没有时由 `trouble` 报 `StillScreen`，调用方重建。
    pub fn nudge_idle_switch(&mut self) {
        // 启动中途 update 会让流再也不出画面（见 `Shared::started`）
        if !self.shared.started.load(Ordering::SeqCst) {
            return;
        }
        let size = {
            let Ok(mut state) = self.shared.state.lock() else { return };
            let Some(switch) = state.switching.as_mut() else { return };
            let idle = switch.filter_done && switch.config_done && switch.pending.is_none() && !switch.nudged;
            if !idle || switch.since.elapsed() < NUDGE_AFTER {
                return;
            }
            switch.nudged = true;
            log::info!("采集切到显示器 {} 后 {NUDGE_AFTER:?} 没有画面，重发配置催一帧", switch.display_id);
            switch.size
        };
        unsafe { self.stream.updateConfiguration_completionHandler(&configuration(size), None) };
    }

    /// 流启动完成后一直没有任何回调（连空闲帧都没有）：系统录屏服务卡住了。实测（2026-10-20）一次性截图照常、
    /// 连续流一个回调都没有，`killall -9 replayd` 后恢复。只报一次，返回 true 时调用方提示用户。
    pub fn silent(&mut self) -> bool {
        let since_start = self.shared.started_at.lock().ok().and_then(|at| *at).map(|at| at.elapsed());
        let quiet = self.shared.callbacks.load(Ordering::Relaxed) == 0 && since_start.is_some_and(|d| d > SILENT_AFTER);
        if quiet && !self.silence_reported {
            self.silence_reported = true;
            log::warn!(
                "采集流启动 {SILENT_AFTER:?} 了还没有任何回调：系统录屏服务（replayd）可能卡住了，重启电脑或 `killall -9 replayd` 可恢复"
            );
            return true;
        }
        false
    }

    /// 流停了、或切屏一直没拿到画面，需要重建；None 表示正常。
    pub fn trouble(&self) -> Option<Trouble> {
        if self.shared.stopped.load(Ordering::SeqCst) {
            return Some(Trouble::Broken);
        }
        let Ok(state) = self.shared.state.lock() else { return Some(Trouble::Broken) };
        // 画面静止时 SCK 不发新帧：两个更新都完成、还没等到帧时先催一次（`nudge_idle_switch`）。
        // 回调不来、帧尺寸一直对不上、或者催过了还是没有帧，才重建——重建后新流一定先出一帧
        let s = state.switching.as_ref()?;
        let stall = switch_stall(s.filter_done, s.config_done, s.warned, s.nudged, s.since.elapsed())?;
        log::warn!(
            "采集切到显示器 {} 超过 {SWITCH_TIMEOUT:?} 没拿到画面（过滤器 {} 尺寸 {} {stall:?}），重建采集",
            s.display_id,
            s.filter_done,
            s.config_done
        );
        Some(match stall {
            Stall::NoFrame => Trouble::StillScreen,
            Stall::Broken => Trouble::Broken,
        })
    }

    /// 这块屏当前帧的色彩空间（帧上的 `kCVImageBufferCGColorSpaceKey`，实测是显示器的 ICC 色彩空间）。
    /// 流没对准这块屏、或帧上没有色彩空间时返回 None。
    pub fn color_space(&self, display_id: u32) -> Option<CFRetained<CGColorSpace>> {
        let state = self.shared.state.lock().ok()?;
        let buffer: &CVPixelBuffer = &state.frame.as_ref().filter(|(id, _)| *id == display_id)?.1.0;
        let space = unsafe { buffer.attachment(kCVImageBufferCGColorSpaceKey, std::ptr::null_mut()) }
            .and_then(|v| v.downcast::<CGColorSpace>().ok());
        if space.is_none() && !NO_COLOR_SPACE_LOGGED.swap(true, Ordering::Relaxed) {
            log::warn!("采集帧上没有色彩空间，取色按 sRGB 原样输出（可能与网页 / Figma 的值有偏差）");
        }
        space
    }

    /// 拷出整屏物理像素坐标下的一块（超出画面的部分裁掉）。流没对准这块屏、或还没有帧时返回 None。
    pub fn region(&self, display_id: u32, x0: i64, y0: i64, w: usize, h: usize) -> Option<Region> {
        let state = self.shared.state.lock().ok()?;
        let buffer: &CVPixelBuffer = &state.frame.as_ref().filter(|(id, _)| *id == display_id)?.1.0;
        if unsafe { CVPixelBufferLockBaseAddress(buffer, CVPixelBufferLockFlags::ReadOnly) } != 0 {
            return None;
        }
        let base = CVPixelBufferGetBaseAddress(buffer) as *const u8;
        let stride = CVPixelBufferGetBytesPerRow(buffer);
        let (fw, fh) = (CVPixelBufferGetWidth(buffer) as i64, CVPixelBufferGetHeight(buffer) as i64);
        let (cx0, cy0) = (x0.clamp(0, fw), y0.clamp(0, fh));
        let (cx1, cy1) = ((x0 + w as i64).clamp(0, fw), (y0 + h as i64).clamp(0, fh));
        let region = (!base.is_null() && cx1 > cx0 && cy1 > cy0).then(|| {
            let (rw, rh) = ((cx1 - cx0) as usize, (cy1 - cy0) as usize);
            let mut px = Vec::with_capacity(rw * rh);
            for y in cy0 as usize..cy1 as usize {
                // SAFETY: 行列都已裁剪到缓冲区尺寸内，缓冲区在锁定期间有效。
                let row = unsafe { std::slice::from_raw_parts(base.add(y * stride + cx0 as usize * 4), rw * 4) };
                px.extend(row.as_chunks::<4>().0.iter().map(|p| [p[2], p[1], p[0]]));
            }
            Region { x0: cx0 as usize, y0: cy0 as usize, w: rw, h: rh, px }
        });
        unsafe { CVPixelBufferUnlockBaseAddress(buffer, CVPixelBufferLockFlags::ReadOnly) };
        region
    }
}

/// 停止确认前保留整套采集资源。调用方必须等 `is_complete` 后才创建下一路流。
pub struct Stopping {
    capture: Capture,
    stuck_reported: bool,
}

impl Stopping {
    /// 停止迟迟没有确认（见 `Lifecycle::stuck`）：只在第一次返回 true，调用方提示用户。
    pub fn take_stuck(&mut self) -> bool {
        let stuck = self.capture.shared.lifecycle.lock().is_ok_and(|lifecycle| lifecycle.stuck(Instant::now()));
        if stuck && !self.stuck_reported {
            self.stuck_reported = true;
            log::warn!("停止采集流 {STOP_STUCK_AFTER:?} 了还没确认：不启动新流，提示用户");
            return true;
        }
        false
    }

    pub fn stop_reason(&self) -> Option<StopReason> {
        self.capture.stop_reason()
    }

    pub fn is_complete(&self) -> bool {
        self.capture.shared.lifecycle.lock().is_ok_and(|lifecycle| lifecycle.complete())
    }

    /// 仅退出时有界等待；普通 UI 轮询用 `is_complete`。
    pub fn stop_and_wait(self, wait: Duration) {
        let shared = &self.capture.shared;
        let Ok(lifecycle) = shared.lifecycle.lock() else { return };
        match shared.stop_completed.wait_timeout_while(lifecycle, wait, |lifecycle| !lifecycle.complete()) {
            Ok((lifecycle, _)) if lifecycle.complete() => log::info!("采集流已停止"),
            _ => log::warn!("停止采集流 {wait:?} 内没有确认"),
        }
    }
}

impl Capture {
    /// 仅由仍有像素需求的主线程调用。准备结果被取消或丢弃不会启动系统流。
    pub fn begin(&mut self) {
        let Ok(mut lifecycle) = self.shared.lifecycle.lock() else { return };
        if !lifecycle.begin() {
            return;
        }
        drop(lifecycle);
        let shared = self.shared.clone();
        let stream = self.stream.clone();
        let output = self._output.clone();
        let queue = self._queue.clone();
        let display_id = self.wanted;
        let started = RcBlock::new(move |error: *mut NSError| {
            let success = error.is_null();
            let stop_now = {
                let Ok(mut lifecycle) = shared.lifecycle.lock() else { return };
                let stop_now = lifecycle.started(success);
                if success && !lifecycle.cancelled && !lifecycle.complete() {
                    shared.started.store(true, Ordering::SeqCst);
                    if let Ok(mut at) = shared.started_at.lock() {
                        *at = Some(Instant::now());
                    }
                    log::info!("开始采集（先对准显示器 {display_id}）");
                }
                shared.stop_completed.notify_all();
                stop_now
            };
            if !success {
                log::error!("采集启动失败：{}", describe(error));
                shared.stop();
            }
            if stop_now {
                stop_stream(stream.clone(), output.clone(), queue.clone(), shared.clone());
            }
        });
        unsafe { self.stream.startCaptureWithCompletionHandler(Some(&started)) };
    }

    fn request_stop(&self) {
        self.shared.stop();
        let stop_now = {
            let Ok(mut lifecycle) = self.shared.lifecycle.lock() else { return };
            let stop_now = lifecycle.request_stop();
            self.shared.stop_completed.notify_all();
            stop_now
        };
        if stop_now {
            stop_stream(self.stream.clone(), self._output.clone(), self._queue.clone(), self.shared.clone());
        }
    }

    pub fn stop(mut self) -> Stopping {
        self.stopped_by_hand = true;
        self.request_stop();
        Stopping { capture: self, stuck_reported: false }
    }

    pub fn stop_and_wait(self, wait: Duration) {
        self.stop().stop_and_wait(wait);
    }
}

/// 完成回调持有资源，退出等待超时或调用方丢弃 Stopping 也不会提前释放它们。
fn stop_stream(
    stream: Retained<SCStream>,
    output: Retained<FrameOutput>,
    queue: DispatchRetained<DispatchQueue>,
    shared: Arc<Shared>,
) {
    let keep_stream = stream.clone();
    let done = RcBlock::new(move |error: *mut NSError| {
        let _resources = (&keep_stream, &output, &queue);
        finish_stop(&shared, unsafe { error.as_ref() });
    });
    unsafe { stream.stopCaptureWithCompletionHandler(Some(&done)) };
}

fn finish_stop(shared: &Shared, error: Option<&NSError>) {
    let confirmed = match error {
        None => true,
        Some(error) => {
            let domain = error.domain();
            let code = error.code();
            // 系统明确报告该流已停止或不存在，同样是停止终态；不能按错误文案或仅按数值放行。
            let already_stopped =
                &*domain == unsafe { SCStreamErrorDomain } && code == SCStreamErrorCode::AttemptToStopStreamState.0;
            if already_stopped && leaked(shared) {
                // 本地照样收尾（再停也停不掉），但不能当没事：replayd 里这一路还在出帧
                log::warn!(
                    "停止采集返回已停止，但这一路启动过且没收到系统停止通知：replayd 漏了这一路会话：domain={domain} code={code}：{}",
                    error.localizedDescription()
                );
                shared.leaked.store(true, Ordering::SeqCst);
                replayd::mark_leak();
            } else if already_stopped {
                log::info!(
                    "停止采集返回已停止：domain={domain} code={code} confirmed=true：{}",
                    error.localizedDescription()
                );
            } else {
                log::warn!(
                    "停止采集流报错：domain={domain} code={code} confirmed=false：{}",
                    error.localizedDescription()
                );
            }
            already_stopped
        }
    };
    if confirmed {
        if let Ok(mut lifecycle) = shared.lifecycle.lock() {
            lifecycle.stopped(true);
            shared.stop_completed.notify_all();
        }
        log::info!("采集流已停止");
    }
}

/// 流确实启动过、系统也没通知过它停了（`stream_did_stop` 会记下原因），停流却说「不存在」：这是漏了。
fn leaked(shared: &Shared) -> bool {
    shared.stop_reason().is_none() && shared.lifecycle.lock().is_ok_and(|lifecycle| lifecycle.ran)
}

impl Drop for Capture {
    fn drop(&mut self) {
        if !self.stopped_by_hand {
            self.request_stop();
        }
    }
}

fn describe(error: *mut NSError) -> String {
    match unsafe { error.as_ref() } {
        Some(e) => e.localizedDescription().to_string(),
        None => crate::tr!("未知错误", "Unknown error").into(),
    }
}

#[cfg(test)]
mod tests {
    use super::{NSError, SCStreamErrorCode, SCStreamErrorDomain, Verdict, judge};

    fn stopping_session() -> super::Shared {
        let shared = super::Shared::default();
        {
            let mut lifecycle = shared.lifecycle.lock().unwrap();
            assert!(lifecycle.begin());
            assert!(!lifecycle.started(true));
            assert!(lifecycle.request_stop());
        }
        shared
    }

    #[test]
    fn stop_completion_already_stopped_releases_waiting_session() {
        let shared = stopping_session();
        shared.record_stop_reason(super::StopReason::User);
        let error = unsafe {
            NSError::errorWithDomain_code_userInfo(
                SCStreamErrorDomain,
                SCStreamErrorCode::AttemptToStopStreamState.0,
                None,
            )
        };
        super::finish_stop(&shared, Some(&error));
        assert!(shared.lifecycle.lock().unwrap().complete(), "系统确认已停止，不能永久卡在 Stopping");
        assert_eq!(shared.stop_reason(), Some(super::StopReason::User));
    }

    fn already_stopped() -> objc2::rc::Retained<NSError> {
        unsafe {
            NSError::errorWithDomain_code_userInfo(
                SCStreamErrorDomain,
                SCStreamErrorCode::AttemptToStopStreamState.0,
                None,
            )
        }
    }

    #[test]
    fn already_stopped_on_a_running_stream_is_a_replayd_leak() {
        // 2026-12-11 实测：流启动成功、系统没通知停过，停流却说不存在——replayd 里这一路还在出帧
        let shared = stopping_session();
        super::finish_stop(&shared, Some(&already_stopped()));
        assert!(shared.lifecycle.lock().unwrap().complete(), "本地照样收尾，不能卡在 Stopping");
        assert!(shared.leaked.load(std::sync::atomic::Ordering::SeqCst), "不能当成正常停止");
    }

    #[test]
    fn already_stopped_after_system_stop_or_without_start_is_not_a_leak() {
        let shared = stopping_session();
        shared.record_stop_reason(super::StopReason::System);
        super::finish_stop(&shared, Some(&already_stopped()));
        assert!(!shared.leaked.load(std::sync::atomic::Ordering::SeqCst), "系统先停了流，再停说不存在是正常的");

        let shared = super::Shared::default();
        {
            let mut lifecycle = shared.lifecycle.lock().unwrap();
            assert!(lifecycle.begin());
            lifecycle.request_stop();
            assert!(lifecycle.started(true), "启动中被取消，启动成功后补停");
        }
        super::finish_stop(&shared, Some(&already_stopped()));
        assert!(shared.leaked.load(std::sync::atomic::Ordering::SeqCst), "启动成功过就算跑起来过");

        let shared = super::Shared::default();
        super::finish_stop(&shared, Some(&already_stopped()));
        assert!(!shared.leaked.load(std::sync::atomic::Ordering::SeqCst), "从没启动过");
    }

    #[test]
    fn stop_completion_success_is_idempotent_and_preserves_user_reason() {
        let shared = stopping_session();
        shared.record_stop_reason(super::StopReason::User);
        super::finish_stop(&shared, None);
        assert!(shared.lifecycle.lock().unwrap().complete());
        let error = unsafe {
            NSError::errorWithDomain_code_userInfo(
                SCStreamErrorDomain,
                SCStreamErrorCode::AttemptToStopStreamState.0,
                None,
            )
        };
        super::finish_stop(&shared, Some(&error));
        assert!(shared.lifecycle.lock().unwrap().complete());
        assert_eq!(shared.stop_reason(), Some(super::StopReason::User));
    }

    #[test]
    fn stop_completion_rejects_other_domains_and_unconfirmed_errors() {
        for (domain, code) in [
            (objc2_foundation::ns_string!("AnotherErrorDomain"), SCStreamErrorCode::AttemptToStopStreamState.0),
            (unsafe { SCStreamErrorDomain }, SCStreamErrorCode::InternalError.0),
            (unsafe { SCStreamErrorDomain }, SCStreamErrorCode::AttemptToStartStreamState.0),
        ] {
            let shared = stopping_session();
            let error = unsafe { NSError::errorWithDomain_code_userInfo(domain, code, None) };
            super::finish_stop(&shared, Some(&error));
            let mut lifecycle = shared.lifecycle.lock().unwrap();
            assert!(!lifecycle.complete(), "未知停流状态不得放行替代流");
            assert!(!lifecycle.begin());
        }
    }

    #[test]
    fn cancelled_preparation_never_starts() {
        let mut lifecycle = super::Lifecycle::default();
        assert!(!lifecycle.request_stop());
        assert!(lifecycle.complete());
        assert!(!lifecycle.begin());
    }

    #[test]
    fn cancellation_waits_for_start_then_stop_confirmation() {
        let mut lifecycle = super::Lifecycle::default();
        assert!(lifecycle.begin());
        assert!(!lifecycle.request_stop(), "启动完成前不能提交 stop");
        assert!(!lifecycle.complete());
        assert!(lifecycle.started(true), "晚到启动成功必须提交 stop");
        assert!(!lifecycle.complete(), "尚未收到停止确认");
        lifecycle.stopped(true);
        assert!(lifecycle.complete());
    }

    #[test]
    fn failed_stop_does_not_allow_replacement_stream() {
        let mut lifecycle = super::Lifecycle::default();
        assert!(lifecycle.begin());
        assert!(!lifecycle.started(true));
        assert!(lifecycle.request_stop());
        assert!(!lifecycle.request_stop(), "停止只能提交一次");
        lifecycle.stopped(false);
        assert!(!lifecycle.complete());
        assert!(!lifecycle.begin());
    }

    #[test]
    fn failed_start_completes_cancelled_session_without_stop() {
        let mut lifecycle = super::Lifecycle::default();
        assert!(lifecycle.begin());
        lifecycle.request_stop();
        assert!(!lifecycle.started(false));
        assert!(lifecycle.complete());
    }

    #[test]
    fn stop_reason_uses_error_domain_and_code() {
        use super::{StopReason, classify_stop};
        use objc2_foundation::ns_string;
        use objc2_screen_capture_kit::{SCStreamErrorCode, SCStreamErrorDomain};

        let domain = unsafe { SCStreamErrorDomain };
        assert_eq!(classify_stop(domain, SCStreamErrorCode::UserStopped.0), StopReason::User);
        assert_eq!(classify_stop(domain, SCStreamErrorCode::SystemStoppedStream.0), StopReason::System);
        assert_eq!(classify_stop(domain, SCStreamErrorCode::InternalError.0), StopReason::Failure);
        assert_eq!(
            classify_stop(ns_string!("AnotherErrorDomain"), SCStreamErrorCode::UserStopped.0),
            StopReason::Failure
        );
        assert_eq!(
            classify_stop(ns_string!("AnotherErrorDomain"), SCStreamErrorCode::SystemStoppedStream.0),
            StopReason::Failure
        );
    }

    #[test]
    fn user_stop_survives_cleanup_and_late_failure() {
        let shared = super::Shared::default();
        shared.record_stop_reason(super::StopReason::User);
        shared.stop();
        shared.record_stop_reason(super::StopReason::Failure);
        shared.record_stop_reason(super::StopReason::System);
        assert_eq!(shared.stop_reason(), Some(super::StopReason::User));
        assert!(shared.stopped.load(std::sync::atomic::Ordering::SeqCst));
    }

    const LG: (usize, usize) = (3840, 2160);
    const BUILTIN: (usize, usize) = (3024, 1964);

    #[test]
    fn frames_before_filter_callback_are_never_trusted() {
        // 尺寸对也不行：SCK 可能先换尺寸、后换过滤器，这一帧是旧屏画面按新尺寸出的
        assert_eq!(judge(false, false, LG, LG), Verdict::Drop);
        assert_eq!(judge(false, true, LG, LG), Verdict::Drop);
        assert_eq!(judge(true, false, LG, BUILTIN), Verdict::Drop, "过滤器换了、尺寸还没换");
    }

    #[test]
    fn right_size_after_filter_is_kept_then_adopted() {
        assert_eq!(judge(true, false, LG, LG), Verdict::Keep);
        assert_eq!(judge(true, true, LG, LG), Verdict::Adopt);
    }

    #[test]
    fn wrong_size_after_both_updates_is_reported() {
        assert_eq!(judge(true, true, LG, (3839, 2160)), Verdict::WrongSize);
    }

    #[test]
    fn unconfirmed_stop_is_reported_as_stuck_after_a_while() {
        use std::time::{Duration, Instant};
        let shared = stopping_session();
        let lifecycle = shared.lifecycle.lock().unwrap();
        let now = Instant::now();
        assert!(!lifecycle.stuck(now), "刚提交 stop");
        assert!(lifecycle.stuck(now + super::STOP_STUCK_AFTER + Duration::from_millis(1)));
        assert!(!lifecycle.complete(), "只提示，不放行替代流");
        drop(lifecycle);
        super::finish_stop(&shared, None);
        assert!(!shared.lifecycle.lock().unwrap().stuck(now + Duration::from_secs(60)), "确认停止后不算卡住");

        // 取消时还在启动：启动慢不算停不下来，启动回调一直不来才算
        let mut lifecycle = super::Lifecycle::default();
        assert!(lifecycle.begin());
        assert!(!lifecycle.request_stop());
        let now = Instant::now();
        assert!(!lifecycle.stuck(now + super::STOP_STUCK_AFTER + Duration::from_secs(1)), "启动慢");
        assert!(lifecycle.stuck(now + super::START_TIMEOUT + Duration::from_millis(1)), "启动回调一直不来");
        assert!(lifecycle.started(true));
        assert!(!lifecycle.stuck(Instant::now()), "启动回调到了：从提交 stop 起重新计时");
    }

    #[test]
    fn preparation_without_an_answer_times_out() {
        use std::time::{Duration, Instant};
        let (_tx, rx) = std::sync::mpsc::channel();
        let pending =
            super::Pending { receiver: rx, since: Instant::now() - super::START_TIMEOUT - Duration::from_millis(1) };
        assert!(matches!(pending.try_take(), Some(Err(_))), "系统一直不回调：报超时，交给重试");
        let (_tx, rx) = std::sync::mpsc::channel();
        let pending = super::Pending { receiver: rx, since: Instant::now() };
        assert!(pending.try_take().is_none(), "还在等");
    }

    #[test]
    fn switch_to_a_still_screen_is_told_apart_from_a_broken_stream() {
        use super::{SWITCH_TIMEOUT, Stall, switch_stall};
        let late = SWITCH_TIMEOUT + std::time::Duration::from_millis(1);
        // (过滤器, 尺寸, 尺寸不对, 催过帧)
        assert_eq!(switch_stall(true, true, false, true, late), Some(Stall::NoFrame), "回调都到了、催过帧：画面静止");
        assert_eq!(switch_stall(false, true, false, false, late), Some(Stall::Broken), "回调没到");
        assert_eq!(switch_stall(true, true, true, true, late), Some(Stall::Broken), "尺寸一直不对");
        assert_eq!(switch_stall(true, true, false, false, late), None, "还没催过：先催");
        assert_eq!(switch_stall(false, false, false, false, SWITCH_TIMEOUT), None, "没超时");
    }
}
