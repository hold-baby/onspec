//! 带标注的截图：用 ScreenCaptureKit 一次性截下整块屏——只排除工具栏，保留覆盖窗口，
//! 所以截到的是「屏幕 + 参考线 + 标注」。截之前覆盖层会先把放大镜、光标标签这类临时元素隐藏一帧。
//! 截图让 SCK 直接输出 sRGB，PNG 里嵌 sRGB 配置：浏览器、Figma、IM 预览都按 sRGB 解释，颜色与屏幕上一致。

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};

use anyhow::{Context as _, Result, anyhow};
use block2::RcBlock;
use image::ImageEncoder as _;
use image::codecs::png::PngEncoder;
use objc2::AllocAnyThread;
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceSRGB};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::{
    CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight, CVPixelBufferGetWidth,
    CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
};
use objc2_foundation::{NSArray, NSError};
use objc2_screen_capture_kit::{SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration};
use serde::{Deserialize, Serialize};

use crate::model::snap::Region;
use crate::platform::mac::{Rect, WindowInfo};

/// 截图存到哪。不管存不存文件，都会复制到剪贴板。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ExportTarget {
    #[default]
    Desktop,
    Folder {
        path: PathBuf,
    },
    /// 不存文件，只复制。
    Clipboard,
}

/// 截到的整屏像素（RGBA，物理像素）。像素共享：冻结截屏同时交给界面层当图画，不另拷一份。
pub struct Shot {
    pub rgba: Arc<[u8]>,
    pub w: usize,
    pub h: usize,
}

impl Shot {
    pub fn region(&self, x: i64, y: i64, w: usize, h: usize) -> Option<Region> {
        let x0 = x.clamp(0, self.w as i64) as usize;
        let y0 = y.clamp(0, self.h as i64) as usize;
        let x1 = x.saturating_add_unsigned(w as u64).clamp(0, self.w as i64) as usize;
        let y1 = y.saturating_add_unsigned(h as u64).clamp(0, self.h as i64) as usize;
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let mut px = Vec::with_capacity((x1 - x0) * (y1 - y0));
        for y in y0..y1 {
            let row = &self.rgba[(y * self.w + x0) * 4..(y * self.w + x1) * 4];
            px.extend(row.as_chunks::<4>().0.iter().map(|p| [p[0], p[1], p[2]]));
        }
        Some(Region { x0, y0, w: x1 - x0, h: y1 - y0, px })
    }
}

pub type PendingShot = mpsc::Receiver<Result<Shot>>;

const PIXEL_FORMAT_BGRA: u32 = u32::from_be_bytes(*b"BGRA");

/// 异步截取一块屏（物理像素尺寸 `size`），排除 `exclude_windows` 里的窗口（工具栏）。
pub fn capture(display_id: u32, size: (usize, usize), exclude_windows: Vec<u32>) -> PendingShot {
    capture_with_filter(display_id, size, WindowFilter::Exclude(exclude_windows))
}

/// 冻结一块屏：Onspec 的覆盖层、工具栏都不要，只留 `keep` 里的窗口（设置窗口、欢迎窗，用户可能就是要截它们）。
pub fn freeze_display(display_id: u32, size: (usize, usize), keep: Vec<u32>) -> PendingShot {
    capture_with_filter(display_id, size, WindowFilter::ExcludeOnspec { keep })
}

pub fn capture_overlay(display_id: u32, size: (usize, usize), window_id: u32) -> PendingShot {
    capture_with_filter(display_id, size, WindowFilter::Include(window_id))
}

enum WindowFilter {
    Exclude(Vec<u32>),
    ExcludeOnspec { keep: Vec<u32> },
    Include(u32),
}

fn capture_with_filter(display_id: u32, size: (usize, usize), windows: WindowFilter) -> PendingShot {
    let (tx, rx) = mpsc::channel();
    let block = RcBlock::new(move |content: *mut SCShareableContent, error: *mut NSError| {
        let Some(content) = (unsafe { content.as_ref() }) else {
            let _ = tx.send(Err(anyhow!(crate::msg!(
                "读取可采集内容失败：{}",
                "Couldn't get the screen content: {}",
                describe(error)
            ))));
            return;
        };
        let displays = unsafe { content.displays() };
        let Some(display) = displays.iter().find(|d| unsafe { d.displayID() } == display_id) else {
            let _ = tx.send(Err(anyhow!(crate::msg!(
                "ScreenCaptureKit 里没有显示器 {display_id}",
                "Display {display_id} not found in ScreenCaptureKit"
            ))));
            return;
        };
        let shareable = unsafe { content.windows() };
        let filter = match &windows {
            WindowFilter::Include(id) => {
                let Some(window) = shareable.iter().find(|w| unsafe { w.windowID() } == *id) else {
                    let _ = tx.send(Err(anyhow!(crate::msg!("找不到截图标注层", "Capture overlay window not found"))));
                    return;
                };
                unsafe {
                    SCContentFilter::initWithDisplay_includingWindows(
                        SCContentFilter::alloc(),
                        &display,
                        &NSArray::from_retained_slice(&[window]),
                    )
                }
            }
            _ => {
                let excluded: Vec<_> = shareable
                    .iter()
                    .filter(|w| match &windows {
                        WindowFilter::Exclude(ids) => ids.contains(&unsafe { w.windowID() }),
                        WindowFilter::ExcludeOnspec { keep } => {
                            !keep.contains(&unsafe { w.windowID() })
                                && unsafe { w.owningApplication() }
                                    .is_some_and(|app| unsafe { app.processID() } == std::process::id() as i32)
                        }
                        WindowFilter::Include(_) => false,
                    })
                    .collect();
                unsafe {
                    SCContentFilter::initWithDisplay_excludingWindows(
                        SCContentFilter::alloc(),
                        &display,
                        &NSArray::from_retained_slice(&excluded),
                    )
                }
            }
        };
        let config = unsafe { objc2_screen_capture_kit::SCStreamConfiguration::new() };
        configure(&config, size);
        let tx = tx.clone();
        let done = RcBlock::new(move |sample: *mut CMSampleBuffer, error: *mut NSError| {
            let result = match unsafe { sample.as_ref() } {
                Some(sample) => read_sample(sample),
                None => Err(anyhow!(crate::msg!("截屏失败：{}", "Screen capture failed: {}", describe(error)))),
            };
            let _ = tx.send(result);
        });
        unsafe {
            SCScreenshotManager::captureSampleBufferWithFilter_configuration_completionHandler(
                &filter,
                &config,
                Some(&done),
            )
        };
    });
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&block) };
    rx
}

fn configure(config: &SCStreamConfiguration, size: (usize, usize)) {
    unsafe {
        config.setWidth(size.0);
        config.setHeight(size.1);
        config.setPixelFormat(PIXEL_FORMAT_BGRA);
        config.setMinimumFrameInterval(CMTime::new(1, 30));
        config.setShowsCursor(false);
        // 不设时输出显示器色彩空间（内建屏接近 P3），存成 PNG 后会被当作 sRGB 显示，颜色发灰发偏
        config.setColorSpaceName(kCGColorSpaceSRGB);
    }
}

fn read_sample(sample: &CMSampleBuffer) -> Result<Shot> {
    let buffer =
        unsafe { sample.image_buffer() }.context(crate::msg!("截屏结果里没有图像", "The screenshot has no image"))?;
    if unsafe { CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags::ReadOnly) } != 0 {
        return Err(anyhow!(crate::msg!("锁定截屏像素失败", "Couldn't lock the screenshot pixels")));
    }
    let base = CVPixelBufferGetBaseAddress(&buffer) as *const u8;
    let stride = CVPixelBufferGetBytesPerRow(&buffer);
    let (w, h) = (CVPixelBufferGetWidth(&buffer), CVPixelBufferGetHeight(&buffer));
    let mut rgba = Vec::with_capacity(w * h * 4);
    if !base.is_null() {
        for y in 0..h {
            // SAFETY: 按每行字节数逐行读取，范围在缓冲区内；缓冲区在锁定期间有效。
            let row = unsafe { std::slice::from_raw_parts(base.add(y * stride), w * 4) };
            for p in row.as_chunks::<4>().0 {
                rgba.extend_from_slice(&[p[2], p[1], p[0], 255]);
            }
        }
    }
    unsafe { CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags::ReadOnly) };
    if rgba.is_empty() {
        return Err(anyhow!(crate::msg!("截屏像素为空", "The screenshot has no pixels")));
    }
    Ok(Shot { rgba: rgba.into(), w, h })
}

/// 测量框（逻辑点）加四周边距后的裁剪区域（物理像素），夹在屏幕内。
pub fn crop_rect(
    rect: (f32, f32, f32, f32),
    padding: f32,
    scale: f32,
    screen: (usize, usize),
) -> (usize, usize, usize, usize) {
    let to_px = |v: f32| (v * scale).round().max(0.0) as usize;
    let x0 = to_px(rect.0 - padding).min(screen.0);
    let y0 = to_px(rect.1 - padding).min(screen.1);
    let x1 = to_px(rect.0 + rect.2 + padding).min(screen.0);
    let y1 = to_px(rect.1 + rect.3 + padding).min(screen.1);
    (x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0))
}

pub fn crop(shot: &Shot, (x, y, w, h): (usize, usize, usize, usize)) -> Shot {
    let mut rgba = Vec::with_capacity(w * h * 4);
    for row in y..(y + h).min(shot.h) {
        let start = (row * shot.w + x) * 4;
        let end = start + w.min(shot.w.saturating_sub(x)) * 4;
        rgba.extend_from_slice(&shot.rgba[start..end]);
    }
    Shot { rgba: rgba.into(), w, h }
}

/// 编码成 PNG，嵌入系统的 sRGB ICC 配置（像素已经是 sRGB，见 `configure`）。
pub fn encode_png(shot: &Shot) -> Result<Vec<u8>> {
    if shot.rgba.len() != shot.w * shot.h * 4 {
        return Err(anyhow!(crate::msg!("截屏像素尺寸不对", "The screenshot pixel size is wrong")));
    }
    let mut bytes = Vec::new();
    let mut encoder = PngEncoder::new(Cursor::new(&mut bytes));
    match srgb_icc() {
        Some(icc) => encoder.set_icc_profile(icc).map_err(|e| {
            anyhow!(crate::msg!("PNG 写入色彩配置失败：{e}", "Couldn't add the color profile to the PNG: {e}"))
        })?,
        None => log::warn!("取不到系统 sRGB 配置，截图 PNG 不带色彩配置"),
    }
    encoder.write_image(&shot.rgba, shot.w as u32, shot.h as u32, image::ExtendedColorType::Rgba8)?;
    Ok(bytes)
}

fn srgb_icc() -> Option<Vec<u8>> {
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
    Some(CGColorSpace::icc_data(Some(&space))?.to_vec())
}

/// 存到哪个文件夹，以及是不是因为自选文件夹不在了（被删、外接盘拔了）而退回桌面。`None` 表示只复制不存。
pub fn save_dir(target: &ExportTarget, home: &Path, is_dir: impl Fn(&Path) -> bool) -> Option<(PathBuf, bool)> {
    let desktop = home.join("Desktop");
    match target {
        ExportTarget::Clipboard => None,
        ExportTarget::Desktop => Some((desktop, false)),
        ExportTarget::Folder { path } if is_dir(path) => Some((path.clone(), false)),
        ExportTarget::Folder { .. } => Some((desktop, true)),
    }
}

/// 截图文件存好的位置；`fell_back` 为自选文件夹不在、改存到了桌面。
pub struct Stored {
    pub path: PathBuf,
    pub fell_back: bool,
}

/// 按设置把 PNG 写到文件：Onspec-20261014-153012.png（本地时间，用系统 date 取）。只复制时返回 `Ok(None)`。
pub fn store(bytes: &[u8], target: &ExportTarget) -> Result<Option<Stored>> {
    let home = std::env::var_os("HOME").context(crate::msg!("没有 HOME 环境变量", "HOME is not set"))?;
    let Some((dir, fell_back)) = save_dir(target, Path::new(&home), Path::is_dir) else { return Ok(None) };
    let stamp = local_stamp()?;
    let path = unique_path(&format!("Onspec-{stamp}"), |name| dir.join(name), |p| p.exists());
    std::fs::write(&path, bytes).with_context(|| crate::msg!("写入 {}", "Couldn't write {}", path.display()))?;
    Ok(Some(Stored { path, fell_back }))
}

/// 光标下最靠前的普通应用窗口（全局坐标）。`windows` 按从前到后排；跳过自己的窗口（覆盖层、工具栏）、
/// 非普通层级（菜单栏、Dock、浮动面板）和太小的窗口（状态栏图标之类）。
/// `keep` 是能截的自己的窗口（设置窗口、欢迎窗），它们不在普通层级，按窗口号认。
pub fn window_under(windows: &[WindowInfo], at: (f64, f64), own_pid: i32, keep: &[u32]) -> Option<Rect> {
    windows
        .iter()
        .filter(|w| (w.layer == 0 && w.pid != own_pid) || keep.contains(&w.id))
        .find(|w| w.frame.w >= 40.0 && w.frame.h >= 40.0 && w.frame.contains(at))
        .map(|w| w.frame)
}

/// 钉到屏幕 / 从剪贴板粘贴的设计稿存在这里（设计稿按路径存档，重启后要能再读到）。
pub(crate) fn pins_dir() -> Option<PathBuf> {
    // 单测钉图时会清理旧文件，不能碰用户真正的钉图
    #[cfg(test)]
    return Some(std::env::temp_dir().join("onspec-test-pins"));
    #[cfg(not(test))]
    crate::model::store::path().and_then(|p| p.parent().map(|d| d.join("pins")))
}

/// 这张图是钉图（截图钉的，或从剪贴板来的），不是用户自己的设计稿文件：关掉后还能从「最近钉图」找回。
pub fn is_pin(path: &Path) -> bool {
    pins_dir().is_some_and(|dir| path.parent() == Some(dir.as_path()))
}

/// pins 目录最多留这么多张（还钉在屏幕上的不算在内）：每钉一张就多一个文件，旧的没人再用。
const PINS_KEPT: usize = 20;

pub fn recent_pins() -> std::io::Result<Vec<(String, PathBuf)>> {
    match pins_dir() {
        Some(dir) => recent_pins_in(&dir),
        None => Err(std::io::Error::other(crate::msg!("没有 HOME 环境变量", "HOME is not set"))),
    }
}

fn recent_pins_in(dir: &Path) -> std::io::Result<Vec<(String, PathBuf)>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut pins = Vec::new();
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "png") {
            continue;
        }
        let Some((stamp, scale, number)) =
            path.file_stem().and_then(|stem| stem.to_str()).and_then(crate::model::design::capture_pin_parts)
        else {
            continue;
        };
        let metadata = match entry.metadata() {
            Ok(metadata) if metadata.is_file() => metadata,
            Ok(_) => continue,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        };
        let mut label = format!(
            "{}-{}-{} {}:{}:{} · @{scale}x",
            &stamp[..4],
            &stamp[4..6],
            &stamp[6..8],
            &stamp[9..11],
            &stamp[11..13],
            &stamp[13..]
        );
        if number > 1 {
            label.push_str(&format!(" ({number})"));
        }
        pins.push((std::cmp::Reverse((metadata.modified()?, stamp.to_owned(), number)), path, label));
    }
    pins.sort_unstable_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    Ok(pins.into_iter().take(PINS_KEPT).map(|(_, path, label)| (label, path)).collect())
}

/// 把钉图 / 粘贴的图存进 pins 目录：`Onspec-pin-20261025-210102@2x.png`。`scale` 写进文件名，
/// 重启恢复设计稿时按文件名换算尺寸（见 `design::scale_from_name`）。
pub fn store_pin(bytes: &[u8], kind: &str, scale: Option<f32>) -> Result<PathBuf> {
    let dir = pins_dir().context(crate::msg!("没有 HOME 环境变量", "HOME is not set"))?;
    std::fs::create_dir_all(&dir)
        .with_context(|| crate::msg!("建不了文件夹 {}", "Couldn't create {}", dir.display()))?;
    let stamp = local_stamp()?;
    let suffix = scale.map(|s| format!("@{s}x")).unwrap_or_default();
    let path = unique_path(&format!("Onspec-{kind}-{stamp}{suffix}"), |name| dir.join(name), |p| p.exists());
    std::fs::write(&path, bytes).with_context(|| crate::msg!("写入 {}", "Couldn't write {}", path.display()))?;
    Ok(path)
}

/// 晾衣绳上最多挂几张。
pub const MAX_HUNG: usize = 8;

/// 晾衣绳上挂着的图（见 `ruler::clothesline`）。
fn line_dir() -> Result<PathBuf> {
    crate::model::store::path()
        .and_then(|p| p.parent().map(|d| d.join("line")))
        .context(crate::msg!("没有 HOME 环境变量", "HOME is not set"))
}

/// 上次挂着的图和挂上的时间，从旧到新。
pub fn hung() -> Vec<(PathBuf, std::time::SystemTime)> {
    let Some(entries) = line_dir().ok().and_then(|dir| std::fs::read_dir(dir).ok()) else { return Vec::new() };
    let mut out: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "png"))
        .filter_map(|p| {
            let at = p.metadata().ok()?.modified().ok()?;
            Some((p, at))
        })
        .collect();
    out.sort_by_key(|(_, at)| *at);
    out
}

/// 存一张要挂上去的图。文件名和钉图同一格式（带倍率）；`pin` 给了就用它的名字。
pub fn store_hung(bytes: &[u8], scale: f32, pin: Option<&Path>) -> Result<PathBuf> {
    let dir = line_dir()?;
    std::fs::create_dir_all(&dir)
        .with_context(|| crate::msg!("建不了文件夹 {}", "Couldn't create {}", dir.display()))?;
    let path = match pin.and_then(Path::file_name) {
        Some(name) => dir.join(name),
        None => {
            let stem = format!("Onspec-pin-{}@{scale}x", local_stamp()?);
            // 点开时会按同名存进 pins，和那边已有的别的图也不能重名
            let pins = pins_dir();
            let taken = |p: &PathBuf| {
                p.exists() || pins.as_ref().zip(p.file_name()).is_some_and(|(d, name)| d.join(name).exists())
            };
            unique_path(&stem, |name| dir.join(name), taken)
        }
    };
    std::fs::write(&path, bytes).with_context(|| crate::msg!("写入 {}", "Couldn't write {}", path.display()))?;
    Ok(path)
}

/// 把挂着的图放到屏幕上之前，在 pins 目录里留一份同名的（已经有就直接用）。
pub fn pin_hung(path: &Path) -> Result<PathBuf> {
    let dir = pins_dir().context(crate::msg!("没有 HOME 环境变量", "HOME is not set"))?;
    let to = dir.join(path.file_name().unwrap_or_default());
    if to.is_file() {
        return Ok(to);
    }
    let bytes = std::fs::read(path).with_context(|| crate::msg!("读不了 {}", "Couldn't read {}", path.display()))?;
    std::fs::create_dir_all(&dir)
        .with_context(|| crate::msg!("建不了文件夹 {}", "Couldn't create {}", dir.display()))?;
    std::fs::write(&to, bytes).with_context(|| crate::msg!("写入 {}", "Couldn't write {}", to.display()))?;
    Ok(to)
}

/// 从绳上摘下来：删掉挂的那份（存到桌面、钉住的是另外的文件，不动）。
pub fn remove_hung(path: &Path) {
    if let Err(err) = std::fs::remove_file(path) {
        log::warn!("删挂着的图 {} 失败：{err}", path.display());
    }
}

fn local_stamp() -> Result<String> {
    let out = std::process::Command::new("date")
        .arg("+%Y%m%d-%H%M%S")
        .output()
        .context(crate::msg!("取时间失败", "Couldn't get the current time"))?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// 删掉 pins 目录里最旧的，只留最近 `PINS_KEPT` 张；`keep`（还钉在屏幕上的）再旧也不删。
pub fn prune_pins(keep: &[PathBuf]) {
    if let Some(dir) = pins_dir() {
        prune_pins_in(&dir, keep);
    }
}

fn prune_pins_in(dir: &Path, keep: &[PathBuf]) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "png"))
        .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
        .collect();
    files.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    for (_, old) in files.into_iter().skip(PINS_KEPT).filter(|(_, p)| !keep.contains(p)) {
        if let Err(err) = std::fs::remove_file(&old) {
            log::warn!("删旧钉图 {} 失败：{err}", old.display());
        }
    }
}

/// 文件名只精确到秒：同一秒里截两次时加 -2、-3，不覆盖前一张。
fn unique_path(stem: &str, at: impl Fn(&str) -> PathBuf, exists: impl Fn(&PathBuf) -> bool) -> PathBuf {
    let first = at(&format!("{stem}.png"));
    if !exists(&first) {
        return first;
    }
    (2..).map(|n| at(&format!("{stem}-{n}.png"))).find(|p| !exists(p)).expect("总能找到没用过的名字")
}

fn describe(error: *mut NSError) -> String {
    match unsafe { error.as_ref() } {
        Some(e) => e.localizedDescription().to_string(),
        None => crate::tr!("未知错误", "Unknown error").into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_pins_exclude_pastes_and_order_numbered_captures() -> std::io::Result<()> {
        use std::time::{SystemTime, UNIX_EPOCH};

        let dir = std::env::temp_dir().join(format!(
            "onspec-recent-pins-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir(&dir)?;
        for name in [
            "Onspec-pin-20261208-143200@1x.png",
            "Onspec-pin-20261208-143200@2x.png",
            "Onspec-pin-20261208-143200@2x-2.png",
            "Onspec-pin-20261208-143200@2x-10.png",
            "Onspec-paste-20261208-143200.png",
            "Onspec-20261208-143200.png",
        ] {
            let file = std::fs::File::create(dir.join(name))?;
            file.set_modified(UNIX_EPOCH)?;
        }
        std::fs::create_dir(dir.join("Onspec-pin-20261208-143200@2x-11.png"))?;
        let result = recent_pins_in(&dir);
        std::fs::remove_dir_all(&dir)?;
        let labels: Vec<_> = result?.into_iter().map(|(label, _)| label).collect();
        assert_eq!(
            labels,
            [
                "2026-12-08 14:32:00 · @2x (10)",
                "2026-12-08 14:32:00 · @2x (2)",
                "2026-12-08 14:32:00 · @1x",
                "2026-12-08 14:32:00 · @2x"
            ]
        );
        assert!(recent_pins_in(&dir)?.is_empty());
        Ok(())
    }

    #[test]
    fn pruning_keeps_pins_that_are_still_on_screen() {
        let dir = std::env::temp_dir().join(format!("onspec-prune-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = |i: u64| dir.join(format!("{i}.png"));
        for i in 0..PINS_KEPT as u64 + 3 {
            let file = std::fs::File::create(path(i)).unwrap();
            file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(i)).unwrap();
        }
        prune_pins_in(&dir, &[path(1)]);
        let left = |i| path(i).exists();
        let kept = (left(0), left(1), left(2), left(3));
        let count = std::fs::read_dir(&dir).unwrap().count();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(kept, (false, true, false, true), "最旧的删掉，还钉着的留下");
        assert_eq!(count, PINS_KEPT + 1);
    }

    #[test]
    fn crop_adds_padding_and_clamps() {
        // 框 (600,250) 100×200，边距 16，Retina
        assert_eq!(crop_rect((600.0, 250.0, 100.0, 200.0), 16.0, 2.0, (3024, 1964)), (1168, 468, 264, 464));
        // 贴着左上角：不越界
        assert_eq!(crop_rect((4.0, 4.0, 10.0, 10.0), 16.0, 2.0, (3024, 1964)), (0, 0, 60, 60));
        // 超出右下角
        assert_eq!(crop_rect((1500.0, 970.0, 50.0, 50.0), 16.0, 2.0, (3024, 1964)).2, 3024 - 2968);
    }

    #[test]
    fn crop_copies_the_right_pixels() {
        // 4×2 的图，像素值 = 序号
        let rgba: Vec<u8> = (0..8u8).flat_map(|i| [i, i, i, 255]).collect();
        let shot = Shot { rgba: rgba.into(), w: 4, h: 2 };
        let part = crop(&shot, (1, 0, 2, 2));
        let values: Vec<u8> = part.rgba.chunks(4).map(|p| p[0]).collect();
        assert_eq!(values, vec![1, 2, 5, 6]);
    }

    #[test]
    fn same_second_does_not_overwrite() {
        let taken = ["/d/a.png", "/d/a-2.png"].map(PathBuf::from);
        let at = |name: &str| PathBuf::from("/d").join(name);
        assert_eq!(unique_path("a", at, |p| taken.contains(p)), PathBuf::from("/d/a-3.png"));
        assert_eq!(unique_path("b", at, |p| taken.contains(p)), PathBuf::from("/d/b.png"));
    }

    #[test]
    fn save_dir_follows_target_and_falls_back_to_desktop() {
        let home = Path::new("/Users/me");
        let desktop = PathBuf::from("/Users/me/Desktop");
        let folder = ExportTarget::Folder { path: PathBuf::from("/Volumes/shots") };
        assert_eq!(save_dir(&ExportTarget::Desktop, home, |_| true), Some((desktop.clone(), false)));
        assert_eq!(save_dir(&ExportTarget::Clipboard, home, |_| true), None);
        assert_eq!(save_dir(&folder, home, |_| true), Some((PathBuf::from("/Volumes/shots"), false)));
        assert_eq!(save_dir(&folder, home, |_| false), Some((desktop, true)), "文件夹不在了退回桌面");
    }

    #[test]
    fn window_under_picks_frontmost_normal_window_of_other_apps() {
        let win = |x: f64, w: f64, layer: i64, pid: i32| WindowInfo {
            id: 0,
            frame: Rect { x, y: 0.0, w, h: 300.0 },
            layer,
            pid,
        };
        let own = 7;
        let windows = [
            win(0.0, 400.0, 101, own), // 自己的覆盖层
            win(0.0, 400.0, 0, own),   // 自己的设置窗口
            win(0.0, 400.0, 25, 50),   // 菜单栏层级
            win(100.0, 400.0, 0, 51),  // 前面的应用窗口，但不在光标下
            win(0.0, 300.0, 0, 52),    // 光标下最靠前
            win(0.0, 500.0, 0, 53),    // 被挡住的
        ];
        assert_eq!(window_under(&windows, (50.0, 50.0), own, &[]), Some(windows[4].frame));
        assert_eq!(window_under(&windows, (350.0, 50.0), own, &[]), Some(windows[3].frame));
        assert_eq!(window_under(&windows, (50.0, 500.0), own, &[]), None, "光标下没有窗口");
        let tiny = [win(0.0, 22.0, 0, 9)];
        assert_eq!(window_under(&tiny, (5.0, 5.0), own, &[]), None, "太小的不算");
        // 设置窗口层级比普通窗口高、又是自己的，也要能选中
        let settings = WindowInfo { id: 9, ..win(20.0, 200.0, 102, own) };
        let windows = [windows[0], settings, windows[4]];
        assert_eq!(window_under(&windows, (50.0, 50.0), own, &[9]), Some(settings.frame));
        assert_eq!(window_under(&windows, (250.0, 50.0), own, &[9]), Some(windows[2].frame));
    }

    #[test]
    fn export_target_round_trips_and_defaults_to_desktop() {
        let folder = ExportTarget::Folder { path: PathBuf::from("/tmp/x") };
        let text = serde_json::to_string(&folder).unwrap();
        assert_eq!(text, r#"{"kind":"folder","path":"/tmp/x"}"#);
        assert_eq!(serde_json::from_str::<ExportTarget>(&text).unwrap(), folder);
        assert_eq!(ExportTarget::default(), ExportTarget::Desktop);
    }

    #[test]
    fn png_round_trip() {
        let shot = Shot { rgba: vec![255, 0, 0, 255, 0, 255, 0, 255].into(), w: 2, h: 1 };
        let bytes = encode_png(&shot).unwrap();
        let back = image::load_from_memory(&bytes).unwrap().to_rgba8();
        assert_eq!(back.get_pixel(1, 0).0, [0, 255, 0, 255]);
    }

    #[test]
    fn frozen_frame_sampling_uses_screen_coordinates_and_clips() {
        let shot = Shot { rgba: (0..24).collect(), w: 3, h: 2 };
        let region = shot.region(-1, 1, 3, 5).unwrap();
        assert_eq!((region.x0, region.y0, region.w, region.h), (0, 1, 2, 1));
        assert_eq!(region.get(0, 1), Some([12, 13, 14]));
        assert_eq!(region.get(1, 1), Some([16, 17, 18]));
        assert_eq!(region.get(2, 1), None);
        assert!(shot.region(0, -3, 1, 2).is_none());
    }

    #[test]
    fn png_carries_srgb_profile() {
        use image::ImageDecoder as _;
        let shot = Shot { rgba: vec![10, 20, 30, 255].into(), w: 1, h: 1 };
        let bytes = encode_png(&shot).unwrap();
        let mut decoder = image::codecs::png::PngDecoder::new(Cursor::new(&bytes)).unwrap();
        let icc = decoder.icc_profile().unwrap().expect("PNG 里应有 iCCP 色彩配置");
        assert_eq!(Some(icc), srgb_icc());
    }

    #[test]
    fn png_rejects_wrong_pixel_count() {
        assert!(encode_png(&Shot { rgba: vec![0; 4].into(), w: 2, h: 1 }).is_err());
    }
}
