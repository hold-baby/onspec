//! 建流：按显示器配置 ScreenCaptureKit 的流参数、过滤器和输出，交回一个还没启动的 `Capture`。

use std::sync::Arc;
use std::time::Instant;

use anyhow::{Result, anyhow};
use dispatch2::DispatchQueue;
use objc2::AllocAnyThread;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_core_media::CMTime;
use objc2_foundation::NSArray;
use objc2_screen_capture_kit::{
    SCContentFilter, SCShareableContent, SCStream, SCStreamConfiguration, SCStreamOutputType,
};

use super::*;

/// 不设 `colorSpaceName`，帧保持显示器色彩空间：放大镜不做色彩管理地画出来，用原值才和屏幕上看到的一样；
/// 吸附阈值也是按这个值实测的。只有取色读数要换成 sRGB，见 `color::to_srgb`。
pub(super) fn configuration(size: (usize, usize)) -> Retained<SCStreamConfiguration> {
    let config = unsafe { SCStreamConfiguration::new() };
    unsafe {
        config.setWidth(size.0);
        config.setHeight(size.1);
        config.setPixelFormat(PIXEL_FORMAT_BGRA);
        config.setMinimumFrameInterval(CMTime::new(1, FRAMES_PER_SECOND));
        config.setShowsCursor(false);
        config.setQueueDepth(QUEUE_DEPTH);
    }
    config
}

pub(super) fn build(
    content: &SCShareableContent,
    requests: &[Request],
    exclude_windows: &[u32],
    keep_windows: &[u32],
    initial: u32,
) -> Result<Capture> {
    let displays = unsafe { content.displays() };
    let own_windows: Vec<_> =
        unsafe { content.windows() }.iter().filter(|w| exclude_windows.contains(&unsafe { w.windowID() })).collect();
    let pid = std::process::id() as i32;
    let own_app = unsafe { content.applications() }.iter().find(|a| unsafe { a.processID() } == pid);
    if own_windows.len() < exclude_windows.len() && own_app.is_none() {
        log::warn!("采集流里找不到本应用的全部窗口，放大镜里可能出现参考线本身");
    }

    let kept: Vec<_> =
        unsafe { content.windows() }.iter().filter(|w| keep_windows.contains(&unsafe { w.windowID() })).collect();
    let mut targets = Vec::new();
    for request in requests {
        let Some(display) = displays.iter().find(|d| unsafe { d.displayID() } == request.display_id) else {
            log::warn!("ScreenCaptureKit 里没有显示器 {}", request.display_id);
            continue;
        };
        let filter = unsafe {
            // 优先按应用排除：之后新建的窗口（工具栏等）也自动排除，只留下 `kept`；找不到本应用时按窗口号排除
            match &own_app {
                Some(app) => SCContentFilter::initWithDisplay_excludingApplications_exceptingWindows(
                    SCContentFilter::alloc(),
                    &display,
                    &NSArray::from_retained_slice(std::slice::from_ref(app)),
                    &NSArray::from_retained_slice(&kept),
                ),
                _ => SCContentFilter::initWithDisplay_excludingWindows(
                    SCContentFilter::alloc(),
                    &display,
                    &NSArray::from_retained_slice(&own_windows),
                ),
            }
        };
        targets.push(Target { display_id: request.display_id, filter, size: (request.width_px, request.height_px) });
    }
    let first = targets
        .iter()
        .find(|t| t.display_id == initial)
        .or(targets.first())
        .ok_or_else(|| anyhow!(crate::msg!("没有可采集的显示器", "No display available to capture")))?;

    let shared = Arc::new(Shared::default());
    {
        let mut state = shared
            .state
            .lock()
            .map_err(|_| anyhow!(crate::msg!("采集状态锁损坏", "Capture state lock is poisoned")))?;
        state.switching = Some(Switch {
            generation: 0,
            display_id: first.display_id,
            size: first.size,
            filter_done: true,
            config_done: true,
            pending: None,
            warned: false,
            nudged: false,
            since: Instant::now(),
        });
    }
    let output = FrameOutput::new(shared.clone());
    let stream = unsafe {
        SCStream::initWithFilter_configuration_delegate(
            SCStream::alloc(),
            &first.filter,
            &configuration(first.size),
            Some(ProtocolObject::from_ref(&*output)),
        )
    };
    let queue = DispatchQueue::new("io.github.hold-baby.onspec.capture", None);
    unsafe {
        stream.addStreamOutput_type_sampleHandlerQueue_error(
            ProtocolObject::from_ref(&*output),
            SCStreamOutputType::Screen,
            Some(&queue),
        )
    }
    .map_err(|e| {
        anyhow!(crate::msg!("添加采集输出失败：{}", "Couldn't add the capture output: {}", e.localizedDescription()))
    })?;
    let display_id = first.display_id;
    Ok(Capture {
        shared,
        stream,
        targets,
        wanted: display_id,
        silence_reported: false,
        stopped_by_hand: false,
        _output: output,
        _queue: queue,
    })
}
