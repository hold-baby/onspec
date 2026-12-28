//! 采集流的纯状态：切换中收到的帧怎么处理（`judge`）、start / stop 的提交顺序（`Lifecycle`）、流终止的原因。
//! 不碰窗口和像素，单测在 `super::tests`。

use std::time::{Duration, Instant};

use objc2_foundation::NSString;
use objc2_screen_capture_kit::{SCStreamErrorCode, SCStreamErrorDomain};

/// 切换中收到的一帧怎么处理。
#[derive(Debug, PartialEq)]
pub(super) enum Verdict {
    /// 可能是旧屏画面，丢掉。
    Drop,
    /// 尺寸对了但更新还没确认完：先存着，回调到齐时用它（画面静止时 SCK 不会再发新帧）。
    Keep,
    Adopt,
    /// 两个更新都完成了，尺寸还是不对。
    WrongSize,
}

/// 过滤器回调之前的帧可能是旧屏画面（SCK 不保证两个更新按提交顺序生效，实测反序时会出「旧屏画面按新尺寸」的帧），丢掉；
/// 过滤器换好、尺寸也对的帧先存着，两个回调到齐时用它。回调到齐后画面静止、等不到帧时由 `nudge_idle_switch` 催一帧。
pub(super) fn judge(filter_done: bool, config_done: bool, target: (usize, usize), size: (usize, usize)) -> Verdict {
    match (size == target, filter_done, config_done) {
        (false, true, true) => Verdict::WrongSize,
        (false, _, _) | (true, false, _) => Verdict::Drop,
        (true, true, false) => Verdict::Keep,
        (true, true, true) => Verdict::Adopt,
    }
}

/// 生命周期只控制系统 start/stop 的提交顺序，不依赖窗口或像素状态。
#[derive(Default, Debug, PartialEq)]
pub(super) enum Phase {
    #[default]
    Prepared,
    Starting,
    Running,
    Stopping,
    Stopped,
}

#[derive(Default)]
pub(super) struct Lifecycle {
    phase: Phase,
    pub(super) cancelled: bool,
    /// 系统流启动成功过（之后被取消也算）。
    pub(super) ran: bool,
    /// 第一次要求停止的时间：停止迟迟没有确认时用来提示用户。
    stop_requested: Option<Instant>,
}

impl Lifecycle {
    pub(super) fn begin(&mut self) -> bool {
        if self.phase != Phase::Prepared {
            return false;
        }
        self.phase = Phase::Starting;
        true
    }

    /// 返回 true 才能向 SCK 提交 stop；启动尚未完成时交给启动回调。
    pub(super) fn request_stop(&mut self) -> bool {
        self.cancelled = true;
        self.stop_requested.get_or_insert_with(Instant::now);
        match self.phase {
            Phase::Prepared => self.phase = Phase::Stopped,
            Phase::Running => {
                self.phase = Phase::Stopping;
                return true;
            }
            _ => {}
        }
        false
    }

    pub(super) fn started(&mut self, success: bool) -> bool {
        if self.phase != Phase::Starting {
            return false;
        }
        self.ran = success;
        self.phase = if !success {
            Phase::Stopped
        } else if self.cancelled {
            // 启动慢不算停不下来：从真正能提交 stop 的这一刻重新计时
            self.stop_requested = Some(Instant::now());
            Phase::Stopping
        } else {
            Phase::Running
        };
        success && self.cancelled
    }

    pub(super) fn stopped(&mut self, success: bool) {
        if success {
            self.phase = Phase::Stopped;
        }
    }

    pub(super) fn complete(&self) -> bool {
        self.phase == Phase::Stopped
    }

    /// 停止迟迟没有确认：已提交 stop 后 `STOP_STUCK_AFTER` 没确认（系统没回调，或带回了认不出的错误），
    /// 或者取消时还在启动、启动回调 `START_TIMEOUT` 都没来。启动本身慢不算。
    /// 只用来提示；仍然不能放行下一路流（两路流同时开着的后果更糟）。
    pub(super) fn stuck(&self, now: Instant) -> bool {
        let limit = match self.phase {
            Phase::Stopping => super::STOP_STUCK_AFTER,
            Phase::Starting => super::START_TIMEOUT,
            _ => return false,
        };
        self.stop_requested.is_some_and(|at| now.saturating_duration_since(at) >= limit)
    }
}

/// 切屏一直没拿到画面的原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stall {
    /// 两个更新都完成了、也催过一帧：多半是画面静止，SCK 不发新帧。重建后新流一定先出一帧。
    NoFrame,
    /// 更新回调没到，或帧尺寸一直不对：流坏了。
    Broken,
}

/// 切换超过 `SWITCH_TIMEOUT` 还没画面时，算哪一种；没超时、或还没催过帧时为 None（先催）。
pub(super) fn switch_stall(
    filter_done: bool,
    config_done: bool,
    wrong_size: bool,
    nudged: bool,
    elapsed: Duration,
) -> Option<Stall> {
    if elapsed <= super::SWITCH_TIMEOUT {
        return None;
    }
    if !filter_done || !config_done || wrong_size {
        return Some(Stall::Broken);
    }
    nudged.then_some(Stall::NoFrame)
}

/// 系统流终止的原因；主动停止不能由普通清理或迟到的故障覆盖。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    User,
    System,
    Failure,
}

pub(super) fn classify_stop(domain: &NSString, code: isize) -> StopReason {
    if domain == unsafe { SCStreamErrorDomain } {
        if code == SCStreamErrorCode::UserStopped.0 {
            return StopReason::User;
        }
        if code == SCStreamErrorCode::SystemStoppedStream.0 {
            return StopReason::System;
        }
    }
    StopReason::Failure
}
