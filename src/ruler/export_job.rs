//! 截图导出：带标注的截图（复制 / 存文件）、钉图、OCR。截屏、编码和识别的系统调用在 `crate::platform::export`、`crate::platform::ocr`，
//! 这里只接状态与交互：隐藏临时元素、等覆盖层重画、后台编码与识别、超时和结果提示。

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::Result;

use super::clothesline::Ticket;
use super::region_capture::FrozenFrame;
use super::{Phase, RectPt, Ruler, Screen};
use crate::i18n::T;
use crate::platform::export::{self, ExportTarget, PendingShot};
use crate::platform::mac;
use crate::platform::ocr;
use crate::scene::{Prim, overlay_scene};

/// 截图前隐藏临时元素后等多久再截：覆盖层重画只要两帧（约 17ms），但从菜单栏点截图时菜单还在淡出（约 200ms，推断），
/// 等 300ms 免得把菜单截进去。
const EXPORT_SETTLE: Duration = Duration::from_millis(300);
/// 截测量框区域时四周留的边距（逻辑点），参照 PixelSnap 截图的 padding。
/// 16pt 时框上方的尺寸标签（高 18、离框 4）会被裁掉一截，实测后改成 24。
pub(super) const EXPORT_PADDING: f32 = 24.0;

/// 识别多久没回来就算失败：整屏实测约 1 秒，留足余量；否则一直停在识别中，截图和识别都开不了。
const OCR_TIMEOUT: Duration = Duration::from_secs(20);

/// 截屏回调多久没回来就算失败：否则会一直停在「截图中」，临时元素一直不显示。
const EXPORT_TIMEOUT: Duration = Duration::from_secs(5);

/// 后台编码的结果：PNG 字节，以及存文件的结果（只复制时为 `Ok(None)`）。
type Encoded = Result<(Vec<u8>, Result<Option<export::Stored>>)>;

/// 一次截图要做的事。
pub struct ExportJob {
    /// 裁剪区域和四周边距；None 为整屏。
    crop: Option<(RectPt, f32)>,
    /// toast 里说截的是什么。
    what: T,
    /// false 时连覆盖层一起排除，只截下面的真实屏幕。
    annotations: bool,
    /// 存到哪（截图模式的「复制」只复制、「保存」一定存文件，不跟设置走）。
    target: ExportTarget,
    /// 放进剪贴板。快速截图只存文件，不动剪贴板。
    copy: bool,
    /// 截完不存图，识别里面的文字（OCR）。
    ocr: Option<Recognize>,
    /// 参考线等标注不要（钉图，或 Onspec 隐藏着）、但截图上画了标注：覆盖层照样截进去，只是只画这些。
    scratch_only: bool,
    /// 截完不复制不存，钉到屏幕作为设计稿。
    pin: bool,
    /// 只在冻结底图需要和覆盖层标注一起合成时保留。
    frozen: Option<FrozenFrame>,
    /// 往晾衣绳上挂的凭据：任务没做完就作废时，绳上那张空相纸自己掉下去。
    ticket: Option<Ticket>,
}

/// 识别出来的文字怎么交给用户。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recognize {
    /// 弹结果框，可以先改再复制。
    Show,
    /// 直接复制。
    Copy,
}

#[derive(Default)]
pub enum ExportStage {
    #[default]
    Idle,
    /// 已隐藏临时元素，等覆盖层重画后再截。
    Hiding {
        screen: usize,
        job: ExportJob,
        since: Instant,
    },
    Capturing {
        screen: usize,
        job: ExportJob,
        pending: PendingShot,
        since: Instant,
    },
    /// 后台线程在编码 PNG、写文件。写文件失败时仍然交回 PNG，剪贴板照样能用。
    /// 第二项：截的是什么（测量框 / 整屏 / 窗口），toast 要写明；第三项：要不要放进剪贴板。
    Encoding(mpsc::Receiver<Encoded>, T, bool),
    /// 后台线程在识别文字（OCR）。
    Recognizing(mpsc::Receiver<Result<Vec<ocr::Line>>>, Instant, Recognize),
    /// 识别完了，但有对话框开着（弹不出结果框）：等它关掉再弹。
    Recognized(Vec<ocr::Line>),
    /// 后台线程在存钉图；存好后叠在 `screen` 的 `at`（逻辑点）处。
    Pinning {
        rx: mpsc::Receiver<Result<PathBuf>>,
        screen: usize,
        at: (f32, f32),
    },
}

impl Ruler {
    /// 截图进行中：覆盖层隐藏放大镜、光标标签、提示等临时元素。
    pub fn exporting(&self) -> bool {
        matches!(self.export, ExportStage::Hiding { .. } | ExportStage::Capturing { .. })
    }

    /// 正在截一张「不带标注、但截图上画了标注」的图：覆盖层只画截图上的标注。
    pub fn export_scratch_only(&self) -> bool {
        matches!(&self.export, ExportStage::Hiding { job, .. } | ExportStage::Capturing { job, .. } if job.scratch_only)
    }

    /// 这块屏上要截进图里的范围：正在截的那块（含留的边距），或截图模式里选中、高亮的区域。
    pub fn capture_frame(&self, index: usize) -> Option<RectPt> {
        let shot = match &self.export {
            ExportStage::Hiding { screen, job, .. } | ExportStage::Capturing { screen, job, .. } => {
                job.crop.map(|((x, y, w, h), pad)| (*screen, (x - pad, y - pad, w + 2.0 * pad, h + 2.0 * pad)))
            }
            _ => None,
        };
        let picked = || match self.region_phase()? {
            Phase::Hover { target } => target.map(|(screen, _, rect)| (screen, rect)),
            Phase::Drawing { screen, rect, moved, .. } => moved.then_some((screen, rect)),
            Phase::Selected { screen, rect, .. } => Some((screen, rect)),
        };
        shot.or_else(picked).filter(|(screen, _)| *screen == index).map(|(_, rect)| rect)
    }

    pub(super) fn frozen_export_frame(&self, index: usize) -> Option<&FrozenFrame> {
        match &self.export {
            ExportStage::Hiding { screen, job, .. } | ExportStage::Capturing { screen, job, .. }
                if *screen == index =>
            {
                job.frozen.as_ref()
            }
            _ => None,
        }
    }

    pub(super) fn frozen_exporting(&self) -> bool {
        matches!(&self.export, ExportStage::Hiding { job, .. } | ExportStage::Capturing { job, .. } if job.frozen.is_some())
    }

    /// ⌘ 单击测量框：直接截这个框（带标注，四周留边距），存到设置的位置。
    pub(super) fn start_export(&mut self, screen: usize, rect: RectPt) {
        let target = self.settings.export.clone();
        self.begin_export(screen, Some((rect, EXPORT_PADDING)), T::new("测量框", "Measurement box"), target, None);
    }

    /// 截 `screen` 上的 `crop`（None 为整屏）。屏幕上显示着的参考线、测量框、标注一起截进去；
    /// 不想要就先 ⌃⌥L 隐藏再截。
    pub(super) fn begin_export(
        &mut self,
        screen: usize,
        crop: Option<(RectPt, f32)>,
        what: T,
        target: ExportTarget,
        frozen: Option<FrozenFrame>,
    ) {
        self.begin_job(screen, crop, what, target, frozen, true);
    }

    /// 快速截图：整屏直接存成文件，不进剪贴板。
    pub(super) fn begin_file_export(&mut self, screen: usize, what: T, target: ExportTarget) {
        self.begin_job(screen, None, what, target, None, false);
    }

    fn begin_job(
        &mut self,
        screen: usize,
        crop: Option<(RectPt, f32)>,
        what: T,
        target: ExportTarget,
        frozen: Option<FrozenFrame>,
        copy: bool,
    ) {
        // 输入条不在截图的排除表里：先把字放下，不然截进去的是带蓝框的输入条
        self.finish_text_entry(true);
        if !matches!(self.export, ExportStage::Idle) {
            return;
        }
        if frozen.is_none() && !self.export_allowed() {
            return;
        }
        log::info!("截图：{} 屏 {screen} 区域 {crop:?}", what.zh);
        // Onspec 原本是隐藏的（截完回到隐藏）时覆盖层什么都不画，但截图上画的标注一定要截进去。拖到一半就确认的那一笔也算（覆盖层照样画它）
        let scratch = self.annotations.iter().chain(self.annotate.drawing.as_ref()).any(|a| a.scratch);
        let job = ExportJob {
            crop,
            what,
            annotations: true,
            target,
            copy,
            ocr: None,
            scratch_only: scratch && !self.visible,
            pin: false,
            frozen: None,
            ticket: None,
        };
        self.start_export_job(screen, job, frozen);
    }

    /// 从选区原始的冻结像素中识别文字。`copy`：识别完直接复制，不弹结果框。
    pub(super) fn begin_ocr(&mut self, screen: usize, rect: RectPt, frozen: FrozenFrame, copy: bool) {
        log::info!("识别文字：屏 {screen} 区域 {rect:?}{}", if copy { "（直接复制）" } else { "" });
        let job = ExportJob {
            crop: Some((rect, 0.0)),
            what: T::new("文字", "Text"),
            annotations: false,
            target: ExportTarget::Clipboard,
            copy: false,
            ocr: Some(if copy { Recognize::Copy } else { Recognize::Show }),
            scratch_only: false,
            pin: false,
            frozen: None,
            ticket: None,
        };
        self.start_export_job(screen, job, Some(frozen));
    }

    /// 钉图：截 `rect`（不带参考线、测量框、屏幕标注；截图上画的标注照带），存好后原位叠成设计稿。
    pub(super) fn begin_pin(&mut self, screen: usize, rect: RectPt, frozen: FrozenFrame) {
        let scratch = self.annotations.iter().chain(self.annotate.drawing.as_ref()).any(|a| a.scratch);
        log::info!("钉到屏幕：屏 {screen} 区域 {rect:?}");
        let job = ExportJob {
            crop: Some((rect, 0.0)),
            what: T::new("钉图", "Pin"),
            annotations: scratch,
            target: ExportTarget::Clipboard,
            copy: false,
            ocr: None,
            scratch_only: scratch,
            pin: true,
            frozen: None,
            ticket: None,
        };
        self.start_export_job(screen, job, Some(frozen));
    }

    fn start_export_job(&mut self, screen: usize, mut job: ExportJob, frozen: Option<FrozenFrame>) {
        if job.ocr.is_none() {
            job.ticket = self.line_ticket(screen, job.crop);
        }
        if let Some(frame) = frozen {
            if !job.annotations || (!self.visible && !job.scratch_only) {
                self.process_export_shot(screen, job, frame.shot);
                return;
            }
            job.frozen = Some(frame);
        }
        self.export = ExportStage::Hiding { screen, job, since: Instant::now() };
        self.skip_bare_overlay();
        self.touch();
    }

    /// 要带标注，可覆盖层上除了冻结的画面什么都没有：不用等它重画再截一遍，直接用冻结的那份。
    /// 不然每次截区域都要空等三百多毫秒，照片也晚这么久才从屏幕上起飞。
    fn skip_bare_overlay(&mut self) {
        let ExportStage::Hiding { screen, job, .. } = &self.export else { return };
        let bare = |prims: &[Prim]| matches!(prims, [Prim::Image { image, .. }] if job.frozen.as_ref().is_some_and(|f| f.image == *image));
        if !bare(&overlay_scene(self, *screen).prims) {
            return;
        }
        if let ExportStage::Hiding { screen, mut job, .. } = std::mem::take(&mut self.export)
            && let Some(frame) = job.frozen.take()
        {
            self.process_export_shot(screen, job, frame.shot);
        }
    }

    /// 截图的前提：屏幕录制授权。没有时带用户去授权并返回 false。
    pub(super) fn export_allowed(&mut self) -> bool {
        if !mac::screen_capture_access(false) {
            self.capture_needs_permission();
            return false;
        }
        true
    }

    fn process_export_shot(&mut self, screen: usize, job: ExportJob, shot: export::Shot) {
        let scale = self.screens[screen].scale;
        let crop = job.crop.map(|(rect, padding)| export::crop_rect(rect, padding, scale, (shot.w, shot.h)));
        let cut = move || match crop {
            Some(rect) => export::crop(&shot, rect),
            None => shot,
        };
        if let Some(how) = job.ocr {
            self.recognize(how, move || {
                let shot = cut();
                (shot.rgba, shot.w, shot.h)
            });
        } else if job.pin {
            let Some((rect, _)) = job.crop else { return };
            let (tx, rx) = mpsc::channel();
            let ticket = job.ticket;
            std::thread::spawn(move || {
                let shot = cut();
                if let Some(ticket) = &ticket {
                    ticket.develop(&shot, scale);
                }
                let result = export::encode_png(&shot)
                    .and_then(|bytes| export::store_pin(&bytes, "pin", Some(scale)).map(|path| (path, bytes)));
                match result {
                    Ok((path, bytes)) => {
                        let _ = tx.send(Ok(path.clone()));
                        if let Some(ticket) = ticket {
                            ticket.store(&bytes, scale, Some(&path));
                        }
                    }
                    Err(err) => {
                        let _ = tx.send(Err(err));
                    }
                }
            });
            self.export = ExportStage::Pinning { rx, screen, at: (rect.0, rect.1) };
        } else {
            let (target, what, to_clipboard, ticket) = (job.target, job.what, job.copy, job.ticket);
            let (tx, rx) = mpsc::channel();
            // 编码一张 Retina 整屏 PNG 要上百毫秒，放后台线程，不卡界面。
            std::thread::spawn(move || {
                let shot = cut();
                if let Some(ticket) = &ticket {
                    ticket.develop(&shot, scale);
                }
                let mut copy = None;
                let result = export::encode_png(&shot).map(|bytes| {
                    let stored = export::store(&bytes, &target);
                    copy = ticket.map(|ticket| (ticket, bytes.clone()));
                    (bytes, stored)
                });
                // 先交结果（剪贴板等着用），再存挂着的那份
                let _ = tx.send(result);
                if let Some((ticket, bytes)) = copy {
                    ticket.store(&bytes, scale, None);
                }
            });
            self.export = ExportStage::Encoding(rx, what, to_clipboard);
        }
        self.touch();
    }

    /// 后台识别一张图里的文字。`pixels`（RGBA、宽、高）在后台线程里取：裁剪大图也要时间。
    pub(super) fn recognize(
        &mut self,
        how: Recognize,
        pixels: impl FnOnce() -> (std::sync::Arc<[u8]>, usize, usize) + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        // Vision 识别是同步的，交给后台线程。
        std::thread::spawn(move || {
            let (rgba, w, h) = pixels();
            let started = Instant::now();
            let result = ocr::recognize(&rgba, w, h);
            log::info!("识别文字 {w}×{h} 用时 {:?}", started.elapsed());
            let _ = tx.send(result);
        });
        self.export = ExportStage::Recognizing(rx, Instant::now(), how);
        self.toast(crate::tr!("正在识别文字…", "Recognizing text…"));
        self.touch();
    }

    pub(super) fn poll_export(&mut self) {
        match std::mem::take(&mut self.export) {
            ExportStage::Idle => {}
            ExportStage::Hiding { screen, job, since } if since.elapsed() >= EXPORT_SETTLE => {
                let s = &self.screens[screen];
                let (w, h) = s.size();
                let size = ((w * s.scale).round() as usize, (h * s.scale).round() as usize);
                let pending = if job.frozen.is_some() {
                    let Some(window) = s.ns_window.as_deref() else {
                        self.toast(crate::tr!(
                            "截图失败：找不到截图标注层",
                            "Capture failed: overlay window not found"
                        ));
                        return;
                    };
                    export::capture_overlay(s.display_id, size, mac::window_number(window))
                } else {
                    let toolbar = self.toolbar.window.as_ref().and_then(|t| t.ns.as_deref()).map(mac::window_number);
                    let overlays = self
                        .screens
                        .iter()
                        .filter(|_| !job.annotations)
                        .filter_map(|s| s.ns_window.as_deref())
                        .map(mac::window_number);
                    let lines = self.screens.iter().filter_map(Screen::line_window_number);
                    let excluded = toolbar.into_iter().chain(lines).chain(overlays).collect();
                    export::capture(s.display_id, size, excluded)
                };
                self.export = ExportStage::Capturing { screen, job, pending, since: Instant::now() };
            }
            hiding @ ExportStage::Hiding { .. } => self.export = hiding,
            ExportStage::Capturing { since, .. } if since.elapsed() >= EXPORT_TIMEOUT => {
                log::error!("截图超时：截屏 {EXPORT_TIMEOUT:?} 没有返回");
                self.toast(crate::tr!("截图失败：截屏超时", "Capture failed: the screenshot timed out"));
            }
            ExportStage::Capturing { screen, mut job, pending, since } => match pending.try_recv() {
                Err(mpsc::TryRecvError::Empty) => self.export = ExportStage::Capturing { screen, job, pending, since },
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.toast(crate::tr!("截图失败：截屏没有返回", "Capture failed: no screenshot came back"));
                }
                Ok(Err(err)) => {
                    log::error!("截图失败：{err:#}", err = crate::i18n::Zh(&err));
                    self.toast(crate::trf!("截图失败：{err}", "Capture failed: {err}"));
                }
                Ok(Ok(shot)) => {
                    // 冻结底图用完了，先放掉（几十 MB）
                    job.frozen = None;
                    self.process_export_shot(screen, job, shot);
                }
            },
            ExportStage::Recognizing(_, since, _) if since.elapsed() >= OCR_TIMEOUT => {
                log::error!("识别文字超时：{OCR_TIMEOUT:?} 没有返回");
                self.toast(crate::tr!("识别失败：超时", "Text recognition failed: timed out"));
            }
            ExportStage::Recognized(lines) if self.picking => self.export = ExportStage::Recognized(lines),
            ExportStage::Recognized(lines) => self.show_ocr_result(&lines),
            ExportStage::Recognizing(rx, since, how) => match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => self.export = ExportStage::Recognizing(rx, since, how),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.toast(crate::tr!("识别失败：识别中断", "Text recognition failed: interrupted"))
                }
                Ok(Err(err)) => {
                    log::error!("识别文字失败：{err:#}", err = crate::i18n::Zh(&err));
                    self.toast(crate::trf!("识别失败：{err}", "Text recognition failed: {err}"));
                }
                Ok(Ok(lines)) if lines.is_empty() => {
                    self.toast(crate::tr!("这块区域里没有识别到文字", "No text found in this area"))
                }
                Ok(Ok(lines)) if how == Recognize::Copy => {
                    log::info!("识别到 {} 行文字，直接复制", lines.len());
                    let text = ocr::to_text(&lines);
                    mac::write_clipboard_text(&text);
                    self.toast(crate::trf!(
                        "已复制识别的文字：{}",
                        "Recognized text copied: {}",
                        crate::model::url_scheme::truncate(&text.replace('\n', " "), 24)
                    ));
                }
                Ok(Ok(lines)) if self.picking => self.export = ExportStage::Recognized(lines),
                Ok(Ok(lines)) => self.show_ocr_result(&lines),
            },
            ExportStage::Pinning { rx, screen, at } => match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => self.export = ExportStage::Pinning { rx, screen, at },
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.toast(crate::tr!("钉图失败：存图中断", "Pin failed: saving was interrupted"))
                }
                Ok(Err(err)) => {
                    log::error!("钉图失败：{err:#}", err = crate::i18n::Zh(&err));
                    self.toast(crate::trf!("钉图失败：{err}", "Pin failed: {err}"));
                }
                Ok(Ok(path)) => self.load_design_at(path, Some((screen, at)), false),
            },
            ExportStage::Encoding(rx, what, copy) => match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => self.export = ExportStage::Encoding(rx, what, copy),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.toast(crate::tr!("截图失败：编码中断", "Capture failed: encoding interrupted"))
                }
                Ok(Err(err)) => {
                    log::error!("截图编码失败：{err:#}", err = crate::i18n::Zh(&err));
                    self.toast(crate::trf!("截图失败：{err}", "Capture failed: {err}"));
                }
                Ok(Ok((bytes, stored))) => {
                    if copy {
                        mac::write_clipboard_png(&bytes);
                    }
                    let text = match stored {
                        Ok(None) => crate::trf!("已截{what}并复制", "{what} captured and copied"),
                        Ok(Some(stored)) => {
                            log::info!("截图（{}）已保存 {}", what.zh, stored.path.display());
                            let name = |p: Option<&std::path::Path>| {
                                p.and_then(|p| p.file_name())
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_default()
                            };
                            let (dir, file) = (name(stored.path.parent()), name(Some(&stored.path)));
                            if !copy {
                                crate::trf!(
                                    "已截{what}，存到 {dir}/{file}",
                                    "{what} captured and saved to {dir}/{file}"
                                )
                            } else if stored.fell_back {
                                crate::trf!(
                                    "已截{what}：已复制；设置的文件夹不在了，改存到 {dir}/{file}",
                                    "{what} captured and copied. The chosen folder is missing, saved to {dir}/{file} instead"
                                )
                            } else {
                                crate::trf!(
                                    "已截{what}：已复制，并存到 {dir}/{file}",
                                    "{what} captured, copied and saved to {dir}/{file}"
                                )
                            }
                        }
                        Err(err) if !copy => {
                            log::error!("截图存文件失败：{err:#}", err = crate::i18n::Zh(&err));
                            crate::trf!("截图存文件失败：{err}", "Saving the capture failed: {err}")
                        }
                        Err(err) => {
                            log::error!("截图存文件失败：{err:#}", err = crate::i18n::Zh(&err));
                            crate::trf!(
                                "已截{what}并复制，但存文件失败：{err}",
                                "{what} captured and copied, but saving the file failed: {err}"
                            )
                        }
                    };
                    self.toast_for(text, Duration::from_secs(3));
                }
            },
        }
    }

    /// 识别结果：弹结果框（`platform::text_panel`），可以先改再「复制全部」；不自动改剪贴板。
    fn show_ocr_result(&mut self, lines: &[ocr::Line]) {
        log::info!("识别到 {} 行文字", lines.len());
        let ask = super::guide_ops::Ask {
            title: crate::tr!("识别结果", "Recognized Text").into(),
            info: crate::tr!("可以先改再复制", "Edit before you copy").into(),
            default: ocr::to_text(lines),
            choices: Vec::new(),
            buttons: vec![crate::tr!("复制全部", "Copy All"), crate::tr!("关闭", "Close")],
            field: crate::platform::mac::PromptField::Lines,
        };
        self.ask(ask, |r, _, text| {
            mac::write_clipboard_text(&text);
            r.toast(crate::tr!("已复制识别的文字", "Recognized text copied"));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 单测用：停在「已隐藏临时元素，等覆盖层重画」这一步（不截屏）。带标注、没有截图上画的标注。
    impl Ruler {
        pub(crate) fn start_export_for_test(&mut self, screen: usize) {
            let job = ExportJob {
                crop: None,
                what: T::new("区域", "Area"),
                annotations: true,
                target: ExportTarget::Clipboard,
                copy: true,
                ocr: None,
                scratch_only: false,
                pin: false,
                frozen: None,
                ticket: None,
            };
            self.export = ExportStage::Hiding { screen, job, since: Instant::now() };
        }
    }
}
