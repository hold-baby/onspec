//! 设计稿和钉图叠加：载入（文件框、剪贴板、启动时恢复）、透明度、缩放、拖动微调、差异模式，以及复制、存文件、识别文字。
//! 纯计算在 `crate::model::design`，图旁边的按钮条在 `design_bar`，这里只接状态与交互。
//!
//! 钉图可以同时有很多张，新钉的加在最前面；打开的设计稿文件只有一张，再打开就换掉它。

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[cfg(test)]
use image::RgbaImage;

use super::export_job::Recognize;
use super::{CaptureState, ExportStage, RectPt, Ruler, Tool};
use crate::model::design;
use crate::model::geom::Rect;
use crate::model::guides::quantize;
use crate::model::images::{Image, ImageId, Rgba};
use crate::model::snap::Region;
use crate::model::store::SavedDesign;
use crate::platform::export::{self, ExportTarget};
use crate::platform::mac;

/// `DesignState::scale`（一个逻辑点几个图片像素）的范围：越小显示得越大。
const SCALE_MIN: f32 = 0.25;
const SCALE_MAX: f32 = 8.0;
/// 滚轮一格缩放这么多倍。
const ZOOM_STEP: f32 = 1.1;

/// 差异图多久刷新一次：CPU 逐像素计算，画面变化时最多每秒 4 次。
const DIFF_INTERVAL: Duration = Duration::from_millis(250);

/// 新图和已有的几乎重合时往右下错开多少。
const SPREAD: f32 = 24.0;

/// 算好的差异图：在屏上的位置，以及算它时设计稿的位置和缩放。
struct DiffImage {
    image: Image,
    rect: RectPt,
    source: (f32, f32, f32),
}

pub struct DesignState {
    pub path: PathBuf,
    pub display: String,
    /// 左上角，所在屏内的逻辑点。
    pub x: f32,
    pub y: f32,
    /// 一个逻辑点对应几个图片像素（@2x 为 2）。
    pub scale: f32,
    pub opacity: f32,
    pub visible: bool,
    pub difference: bool,
    /// 设计稿像素：差异计算和画在屏上都用它。不用 `img(path)`：文件被改过时界面层的缓存会显示旧图，和差异计算对不上。
    pub image: Image,
    diff: Option<DiffImage>,
    diff_at: Option<Instant>,
    /// 上次算差异图时的画面帧号与设计稿位置、缩放：都没变就不重算。
    diff_input: Option<(bool, u64, f32, f32, f32)>,
    /// 上次算差异图时重叠区域像素的指纹：别处在动（帧号变了）而这块没变时也不重算。
    diff_pixels: u64,
    /// 前后次序，越大越靠前；存档里也按它排。
    z: u64,
}

impl DesignState {
    fn new(saved: SavedDesign, pixels: Rgba, z: u64) -> Self {
        let image = Image::new(pixels);
        Self {
            path: saved.path,
            display: saved.display,
            x: saved.x,
            y: saved.y,
            scale: saved.scale.clamp(SCALE_MIN, SCALE_MAX),
            opacity: saved.opacity.clamp(0.1, 1.0),
            visible: saved.visible,
            difference: saved.difference,
            image,
            diff: None,
            diff_at: None,
            diff_input: None,
            diff_pixels: 0,
            z,
        }
    }

    pub fn id(&self) -> ImageId {
        self.image.id
    }

    /// 不同采集会话的帧号会重复，旧输入键和旧图都不能跨会话复用。
    pub(super) fn invalidate_capture(&mut self) {
        self.diff_input = None;
        self.diff_at = None;
        self.diff_pixels = 0;
        self.diff = None;
    }

    /// 用 `read` 读图下面的屏幕像素（物理像素的左上角和宽高），重算差异图。返回是否换了新图。
    fn compare(
        &mut self,
        s: f32,
        screen_px: (usize, usize),
        read: impl FnOnce(i64, i64, usize, usize) -> Option<Region>,
    ) -> bool {
        use std::hash::{Hash, Hasher};
        let (w, h) = self.size_pt();
        let Some((ox, oy, ow, oh)) = design::overlap((self.x * s, self.y * s, w * s, h * s), screen_px) else {
            self.diff = None;
            return false;
        };
        let Some(region) = read(ox, oy, ow, oh) else { return false };
        let source = (self.x, self.y, self.scale);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (region.x0, region.y0, region.w, region.h).hash(&mut hasher);
        (self.x.to_bits(), self.y.to_bits(), self.scale.to_bits()).hash(&mut hasher);
        region.px.hash(&mut hasher);
        let fingerprint = hasher.finish();
        if self.diff.is_some() && fingerprint == self.diff_pixels {
            return false;
        }
        self.diff_pixels = fingerprint;
        let started = Instant::now();
        let rgba = design::difference(&region, &self.image.rgba, (self.x * s, self.y * s), self.scale / s);
        let image = Image::new(Rgba { w: region.w as u32, h: region.h as u32, px: rgba.into() });
        let rect = (region.x0 as f32 / s, region.y0 as f32 / s, region.w as f32 / s, region.h as f32 / s);
        log::debug!("差异图 {}×{} 用时 {:?}", region.w, region.h, started.elapsed());
        self.diff = Some(DiffImage { image, rect, source });
        true
    }

    /// 能画的差异图：设计稿挪动后旧图位置不对，在新图算出来之前返回 None（先画原图）。
    pub fn current_diff(&self) -> Option<(&Image, RectPt)> {
        let diff = self.diff.as_ref().filter(|_| self.difference)?;
        (diff.source == (self.x, self.y, self.scale)).then_some((&diff.image, diff.rect))
    }

    /// 是钉图（截图钉的，或从剪贴板来的），不是用户打开的设计稿文件。
    pub fn is_pin(&self) -> bool {
        export::is_pin(&self.path)
    }

    pub fn size_pt(&self) -> (f32, f32) {
        (self.image.rgba.w as f32 / self.scale, self.image.rgba.h as f32 / self.scale)
    }

    pub fn rect(&self) -> Rect {
        let (w, h) = self.size_pt();
        Rect::new(self.x, self.y, w, h)
    }

    fn saved(&self) -> SavedDesign {
        SavedDesign {
            path: self.path.clone(),
            display: self.display.clone(),
            x: self.x,
            y: self.y,
            scale: self.scale,
            opacity: self.opacity,
            visible: self.visible,
            difference: self.difference,
        }
    }
}

/// 和已有的某张几乎重合（左上角或中心挨在一起）时往右下错开，免得一张把另一张完全盖住。
fn spread(mut r: Rect, others: &[Rect]) -> Rect {
    let near = |a: f32, b: f32| (a - b).abs() < SPREAD / 2.0;
    let stacked = |r: &Rect, o: &Rect| {
        near(r.x, o.x) && near(r.y, o.y)
            || near(r.x + r.w / 2.0, o.x + o.w / 2.0) && near(r.y + r.h / 2.0, o.y + o.h / 2.0)
    };
    while others.iter().any(|o| stacked(&r, o)) {
        r.x += SPREAD;
        r.y += SPREAD;
    }
    r
}

type Decoded = anyhow::Result<Rgba>;

fn decode(path: PathBuf) -> (std::thread::JoinHandle<()>, mpsc::Receiver<Decoded>) {
    let (tx, rx) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        let _ = tx.send(design::load(&path).map(design::to_rgba));
    });
    (worker, rx)
}

fn received(rx: &mpsc::Receiver<Decoded>) -> Option<Decoded> {
    match rx.try_recv() {
        Ok(result) => Some(result),
        Err(mpsc::TryRecvError::Empty) => None,
        Err(mpsc::TryRecvError::Disconnected) => {
            Some(Err(anyhow::anyhow!(crate::tr!("读设计稿的线程意外退出", "The design loader stopped unexpectedly"))))
        }
    }
}

/// 用户刚要叠上来的一张。
struct ManualLoad {
    saved: SavedDesign,
    /// 位置不是用户挑的：和已有的图重合时错开。
    spread: bool,
    tool: Tool,
    visible: bool,
    rx: Option<mpsc::Receiver<Decoded>>,
}

/// 启动时在后台读的上次的一张。
struct Restoring {
    saved: SavedDesign,
    z: u64,
    rx: mpsc::Receiver<Decoded>,
}

/// 叠着的图编码好了：⌘C 交回 PNG，⌘S 交回存好的位置。
enum Outbox {
    Copy(anyhow::Result<Vec<u8>>),
    Save(anyhow::Result<Option<export::Stored>>),
}

/// 设计稿和钉图叠在屏上之前、操作中的状态。
#[derive(Default)]
pub(super) struct DesignLoad {
    /// 当前这张：键盘和按钮条对着它（见 `Ruler::current_design`）。
    pub(super) current: Option<ImageId>,
    /// 光标停在当前这张上，或正移向它的按钮条。
    pub(super) bar_open: bool,
    /// 叠加工具拖动当前这张时，光标相对它左上角的偏移。
    pub(super) drag: Option<(f32, f32)>,
    /// 启动时还没读完的（见 `restore_designs`）。
    pending: Vec<Restoring>,
    /// 排队等着读的，先来先叠。丢弃接收端即可放弃结果。新图成功前，保留原图或启动恢复记录。
    manual: VecDeque<ManualLoad>,
    /// 手动读图最多一路。启动恢复可能等系统授权，单独运行。
    worker: Option<std::thread::JoinHandle<()>>,
    /// 没权限读的上次的设计稿（带前后次序）：不叠加，但留在存档里，下次启动再试。
    unreadable: Vec<(u64, SavedDesign)>,
    /// 叠加设计稿的选文件框开着：选好或取消后从这里收到。
    picker: Option<mpsc::Receiver<Option<PathBuf>>>,
    /// ⌘C / ⌘S：后台线程在编码叠着的图。
    outbox: Option<mpsc::Receiver<Outbox>>,
}

impl Ruler {
    /// 当前这张：光标最近停过、按过或刚叠上来的那张；它关了或藏起来时是最靠前的那张。都藏着时没有。
    pub fn current_design(&self) -> Option<&DesignState> {
        self.current_index().map(|i| &self.designs[i])
    }

    fn current_design_mut(&mut self) -> Option<&mut DesignState> {
        self.current_index().map(|i| &mut self.designs[i])
    }

    fn current_index(&self) -> Option<usize> {
        let current = self.design_load.current;
        self.designs
            .iter()
            .position(|d| d.visible && Some(d.id()) == current)
            .or_else(|| self.designs.iter().rposition(|d| d.visible))
    }

    /// 拿到最前面，作为当前这张。
    pub(super) fn raise_design(&mut self, id: ImageId) {
        self.design_load.current = Some(id);
        if self.designs.last().is_none_or(|top| top.id() == id) {
            return;
        }
        let z = self.next_id();
        if let Some(d) = self.designs.iter_mut().find(|d| d.id() == id) {
            d.z = z;
            self.designs.sort_by_key(|d| d.z);
            self.mark_dirty();
        }
    }

    /// `display` 屏上显示着的图各自的位置。
    fn design_rects(&self, display: &str) -> Vec<Rect> {
        self.designs.iter().filter(|d| d.visible && d.display == display).map(DesignState::rect).collect()
    }

    /// 启动时恢复上次的设计稿和钉图。放后台线程读：文件可能在「文稿」这类受保护目录，签名身份变了（改名、换证书）后
    /// 第一次读会一直等系统授权框，在主线程读的话启动卡住、什么界面都没有（实测 26 秒）。
    /// 每张一个线程：一张在等授权不耽误别的。
    pub(super) fn restore_designs(&mut self, saved: Vec<SavedDesign>) {
        for saved in saved {
            let (_, rx) = decode(saved.path.clone());
            let z = self.next_id();
            self.design_load.pending.push(Restoring { saved, z, rx });
        }
    }

    pub(super) fn poll_pending_design(&mut self) {
        // 换图和切工具都会改变画面，不能打断读图期间开始的截图、导出或拖动。
        if self.interaction_in_progress() || self.picking {
            return;
        }
        if let Some(request) = self.design_load.manual.front_mut() {
            let Some(rx) = &request.rx else {
                if self.design_load.worker.as_ref().is_none_or(|worker| worker.is_finished()) {
                    let (worker, rx) = decode(request.saved.path.clone());
                    self.design_load.worker = Some(worker);
                    request.rx = Some(rx);
                }
                return;
            };
            let Some(result) = received(rx) else { return };
            let request = self.design_load.manual.pop_front().unwrap();
            self.finish_manual_design(request, result);
            return;
        }
        let ready = self.design_load.pending.iter().enumerate().find_map(|(i, p)| Some((i, received(&p.rx)?)));
        let Some((i, result)) = ready else { return };
        let Restoring { saved: s, z, .. } = self.design_load.pending.remove(i);
        match result {
            Ok(pixels) => {
                log::info!("已恢复设计稿 {}（{}×{}，后台读取）", s.path.display(), pixels.w, pixels.h);
                self.designs.push(DesignState::new(s, pixels, z));
                self.designs.sort_by_key(|d| d.z);
                self.relocate_design();
            }
            // 没权限（隐私授权被拒）：存档里留着，下次启动再试；文件没了或坏了才移除
            Err(err) if design::permission_denied(&err) => {
                log::warn!("设计稿没有读取权限，保留在存档里：{err:#}", err = crate::i18n::Zh(&err));
                self.toast_for(
                    crate::tr!(
                        "没有权限读上次的设计稿：在系统设置 › 隐私与安全性 › 文件与文件夹里允许 Onspec，下次启动自动恢复",
                        "Can't read the last design. Allow Onspec in Privacy & Security › Files and Folders; it reloads at next launch"
                    ),
                    Duration::from_secs(6),
                );
                self.design_load.unreadable.push((z, s));
            }
            Err(err) => {
                log::warn!("设计稿恢复失败：{err:#}", err = crate::i18n::Zh(&err));
                let reason = design::load_error(&err);
                self.toast(crate::trf!("上次的设计稿已移除：{reason}", "Last design removed: {reason}"));
                self.mark_dirty();
            }
        }
        self.touch();
    }

    /// 从后往前排。还在后台读的、没权限读的也要原样写回存档，否则下一次保存会把它们丢掉。
    pub(super) fn saved_designs(&self) -> Vec<SavedDesign> {
        let mut all: Vec<(u64, SavedDesign)> = self.designs.iter().map(|d| (d.z, d.saved())).collect();
        all.extend(self.design_load.pending.iter().map(|p| (p.z, p.saved.clone())));
        all.extend(self.design_load.unreadable.iter().cloned());
        all.sort_by_key(|(z, _)| *z);
        all.into_iter().map(|(_, saved)| saved).collect()
    }

    /// 载入一张图：叠在光标所在（没有就工具栏所在）的屏上，左上角对齐安全区下沿，切到叠加工具。
    pub fn load_design(&mut self, path: PathBuf) {
        self.load_design_at(path, None, true);
    }

    /// 同 `load_design`；`at` 给了就叠在那块屏的那个位置。`spread`：位置不是用户挑的，和已有的钉图重合时错开。
    pub(super) fn load_design_at(&mut self, path: PathBuf, at: Option<(usize, (f32, f32))>, spread: bool) {
        let screen = at
            .map(|(s, _)| s)
            .or_else(|| self.pointer.map(|p| p.screen))
            .or_else(|| self.toolbar_screen())
            .unwrap_or(0);
        let Some(s) = self.screens.get(screen) else { return };
        let (x, y) = at.map_or((0.0, s.top_safe), |(_, p)| p);
        let saved = SavedDesign {
            scale: design::scale_from_name(&path).unwrap_or(s.scale),
            path,
            display: s.key.clone(),
            x,
            y,
            opacity: 0.5,
            visible: true,
            difference: false,
        };
        if export::is_pin(&saved.path) {
            if self.show_pinned(&saved, spread) {
                return;
            }
            self.design_load.manual.retain(|m| m.saved.path != saved.path);
        } else {
            // 设计稿只叠一张，只有最后选的那张算数
            self.design_load.manual.retain(|m| export::is_pin(&m.saved.path));
        }
        self.design_load.manual.push_back(ManualLoad {
            rx: None,
            saved,
            spread,
            tool: self.tool,
            visible: self.visible,
        });
    }

    /// 这张还在排队，或正在后台读。
    pub(super) fn design_queued(&self, path: &std::path::Path) -> bool {
        self.design_load.manual.iter().any(|m| m.saved.path == path)
    }

    /// 这张钉图已经在屏幕上：拿到最前面，不再叠一张一样的；位置是用户挑的才挪过去。返回是否已经在。
    fn show_pinned(&mut self, saved: &SavedDesign, spread: bool) -> bool {
        let Some(d) = self.designs.iter_mut().find(|d| d.path == saved.path) else { return false };
        d.visible = true;
        if !spread {
            (d.display, d.x, d.y) = (saved.display.clone(), saved.x, saved.y);
            d.invalidate_capture();
        }
        let id = d.id();
        self.raise_design(id);
        if !self.interaction_in_progress() {
            self.set_tool(Tool::Overlay);
        }
        self.mark_dirty();
        self.toast(crate::tr!("这张已经钉在屏幕上了", "This one is already pinned"));
        true
    }

    fn finish_manual_design(&mut self, request: ManualLoad, result: Decoded) {
        let ManualLoad { saved, spread: apart, tool, visible, .. } = request;
        match result {
            Ok(pixels) => {
                let scale = saved.scale;
                let name = saved.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                log::info!("叠加设计稿 {}（{}×{} 像素，@{scale}x）", saved.path.display(), pixels.w, pixels.h);
                let mut design = DesignState::new(saved, pixels, self.next_id());
                let pinned = design.is_pin();
                if !pinned {
                    // 换成这一张：上次那张还没在后台读完也不要了（新图载入失败时留着它）。钉图不受影响
                    self.designs.retain(DesignState::is_pin);
                    self.design_load.pending.retain(|p| export::is_pin(&p.saved.path));
                    self.design_load.unreadable.retain(|(_, s)| export::is_pin(&s.path));
                } else if apart {
                    let at = spread(design.rect(), &self.design_rects(&design.display));
                    (design.x, design.y) = (at.x, at.y);
                }
                self.design_load.current = Some(design.id());
                self.designs.push(design);
                if pinned {
                    self.prune_pins();
                }
                // 用户已切换工具或隐藏覆盖层时，保留他的选择。
                if self.tool == tool && self.visible == visible {
                    self.set_tool(Tool::Overlay);
                }
                self.mark_dirty();
                if self.relocate_design() {
                    return;
                }
                if pinned {
                    self.toast_for(
                        crate::tr!(
                            "已钉到屏幕：拖动移动，滚轮缩放，⌥ 滚轮透明度，双击或 Esc 关闭；点图外照常操作应用",
                            "Pinned: drag to move, scroll to zoom, ⌥-scroll for opacity, double-click or Esc to close; click outside to use your apps"
                        ),
                        Duration::from_secs(4),
                    );
                    self.touch();
                    return;
                }
                self.toast_for(
                    crate::trf!(
                        "已叠加 {name}（@{scale}x）：拖动或方向键对齐，D 差异，0–9 透明度",
                        "Overlaid {name} (@{scale}x): drag or use arrow keys to align, D for Difference mode, 0–9 for opacity"
                    ),
                    Duration::from_secs(4),
                );
            }
            Err(err) => {
                log::warn!("{err:#}", err = crate::i18n::Zh(&err));
                self.toast(design::load_error(&err));
            }
        }
        self.touch();
    }

    /// 清掉 pins 目录里最旧的。屏幕上的、还在读的都要留着，不然重启恢复不了。
    fn prune_pins(&self) {
        let shown = self.saved_designs().into_iter().map(|s| s.path);
        let keep: Vec<PathBuf> = shown.chain(self.design_load.manual.iter().map(|m| m.saved.path.clone())).collect();
        export::prune_pins(&keep);
    }

    /// 屏幕列表重建完或图片解码完成后，按屏幕键核对归属。暂时无屏时保留原位置。
    pub(crate) fn relocate_design(&mut self) -> bool {
        if self.screens.is_empty() {
            return false;
        }
        let target = &self.screens[self.toolbar_screen().unwrap_or(0)];
        let (key, top) = (target.key.clone(), target.top_safe);
        let mut moved = false;
        for i in 0..self.designs.len() {
            if self.screens.iter().any(|s| s.key == self.designs[i].display) {
                continue;
            }
            let (w, h) = self.designs[i].size_pt();
            let at = spread(Rect::new(0.0, top, w, h), &self.design_rects(&key));
            let d = &mut self.designs[i];
            (d.display, d.x, d.y) = (key.clone(), at.x, at.y);
            d.invalidate_capture();
            moved = true;
        }
        if moved {
            self.design_load.drag = None;
            self.mark_dirty();
            self.toast(crate::tr!(
                "原显示器已断开，设计稿已移到可用屏幕",
                "Display disconnected. Design moved to an available screen"
            ));
        }
        moved
    }

    /// 工具栏「叠加」按钮在没有设计稿时：弹系统打开文件框。
    pub(super) fn open_design_picker(&mut self) {
        // 已经开着一个：再开一个的话，先关的那个会提前把 picking 复位
        if self.picking {
            return;
        }
        // 后台应用要先到前台，打开文件框才会出现在最上面
        self.picker_opening();
        mac::activate_self();
        self.picking = true;
        self.sync_keys();
        self.design_load.picker = Some(mac::pick_file(crate::tr!("叠加", "Overlay")));
    }

    /// 每个 tick：打开设计稿的文件框关了没有，选了就叠加。
    pub(super) fn poll_design_picker(&mut self) {
        let Some(rx) = &self.design_load.picker else { return };
        let picked = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => None,
            Ok(picked) => picked,
        };
        self.design_load.picker = None;
        self.picking = false;
        self.picker_closed();
        self.sync_keys();
        match picked {
            Some(path) => self.load_design(path),
            None => self.touch(),
        }
    }

    /// 关掉一张，别的不动。
    pub(super) fn close_design(&mut self, id: ImageId) {
        let Some(i) = self.designs.iter().position(|d| d.id() == id) else { return };
        let design = self.designs.remove(i);
        self.after_designs_removed();
        self.toast(if design.is_pin() {
            crate::tr!(
                "已关闭钉图（菜单栏图标 › 最近钉图 可以再打开）",
                "Pin closed (reopen it from the menu bar icon › Recent Pins)"
            )
        } else {
            crate::tr!("已移除设计稿叠加", "Design overlay removed")
        });
    }

    /// Esc、⌘W：关掉当前这张。
    pub(super) fn close_current_design(&mut self) {
        if let Some(id) = self.current_design().map(DesignState::id) {
            self.close_design(id);
        }
    }

    /// 全部移除，还没读完的也不要了。
    pub(super) fn remove_designs(&mut self) {
        self.design_load.manual.clear();
        self.design_load.pending.clear();
        self.design_load.unreadable.clear();
        match self.designs[..] {
            [] => self.after_designs_removed(),
            [ref only] => self.close_design(only.id()),
            _ => {
                let n = self.designs.len();
                self.designs.clear();
                self.after_designs_removed();
                self.toast(crate::trf!(
                    "已关闭 {n} 张图（菜单栏图标 › 最近钉图 可以再打开钉图）",
                    "{n} images closed (reopen pins from the menu bar icon › Recent Pins)"
                ));
            }
        }
    }

    /// 屏幕上没有图了就离开叠加工具；还有别的时留着，可以接着操作它们。
    fn after_designs_removed(&mut self) {
        self.design_load.drag = None;
        if self.tool == Tool::Overlay && self.current_design().is_none() {
            self.set_tool(Tool::Pointer);
        }
        // 否则 ⌃⌥E 会切回一个没有设计稿的叠加工具，点击全被吞掉
        if self.last_edit_tool == Tool::Overlay && self.designs.is_empty() {
            self.last_edit_tool = Tool::Vertical;
        }
        self.mark_dirty();
    }

    /// 有显示着的就全部藏起来，都藏着时全部显示。
    pub(super) fn toggle_design(&mut self) {
        if self.designs.is_empty() {
            return self.open_design_picker();
        }
        let shown = self.current_design().is_none();
        self.designs.iter_mut().for_each(|d| d.visible = shown);
        if !shown && self.tool == Tool::Overlay {
            // 只切底层工具。set_tool 会退出正在进行的截图，还会强制显示覆盖层。
            self.design_load.drag = None;
            self.tool = Tool::Pointer;
            self.color_ref = None;
            self.sync_keys();
        }
        self.mark_dirty();
        self.toast(if shown {
            crate::tr!("钉图和设计稿：显示", "Pins and design: shown")
        } else {
            crate::tr!("钉图和设计稿：隐藏（⇧F3 显示）", "Pins and design: hidden (⇧F3 shows them)")
        });
    }

    pub(super) fn set_design_opacity(&mut self, n: u8) {
        if let Some(id) = self.current_design().map(DesignState::id) {
            self.fade_design(id, if n == 0 { 1.0 } else { n as f32 / 10.0 });
        }
    }

    fn fade_design(&mut self, id: ImageId, opacity: f32) {
        let Some(d) = self.designs.iter_mut().find(|d| d.id() == id) else { return };
        d.opacity = opacity;
        self.mark_dirty();
        self.toast(crate::trf!("透明度 {}%", "Opacity {}%", (opacity * 100.0).round()));
    }

    /// 按钮条的 − / +、⌥ 滚轮：透明度每格 10%。
    pub(super) fn step_design_opacity(&mut self, id: ImageId, up: bool) -> bool {
        let Some(now) = self.designs.iter().find(|d| d.id() == id).map(|d| d.opacity) else { return false };
        let next = ((now * 10.0).round() + if up { 1.0 } else { -1.0 }).clamp(1.0, 10.0) / 10.0;
        if next == now {
            return false;
        }
        self.fade_design(id, next);
        true
    }

    /// 滚轮缩放：每格 10%，光标处的那个点不动。按格数算，滚回去正好回到 100%。
    pub(super) fn zoom_design(&mut self, id: ImageId, up: bool) -> bool {
        let pointer = self.pointer;
        let dragged = self.current_design().is_some_and(|d| d.id() == id);
        let Some(d) = self.designs.iter_mut().find(|d| d.id() == id) else { return false };
        let Some((index, screen)) = self.screens.iter().enumerate().find(|(_, s)| s.key == d.display) else {
            return false;
        };
        let natural = design::scale_from_name(&d.path).unwrap_or(screen.scale);
        let notch = (natural / d.scale).log(ZOOM_STEP).round() + if up { 1.0 } else { -1.0 };
        let next = natural / ZOOM_STEP.powf(notch);
        if !(SCALE_MIN..=SCALE_MAX).contains(&next) {
            return false;
        }
        let (w, h) = d.size_pt();
        let at = pointer.filter(|p| p.screen == index).map_or((d.x + w / 2.0, d.y + h / 2.0), |p| p.local);
        let ratio = d.scale / next;
        d.x = quantize(at.0 - (at.0 - d.x) * ratio, screen.scale);
        d.y = quantize(at.1 - (at.1 - d.y) * ratio, screen.scale);
        d.scale = next;
        // 正拖着时跟手的偏移也要按新大小算
        if let Some(offset) = self.design_load.drag.as_mut().filter(|_| dragged) {
            *offset = (at.0 - d.x, at.1 - d.y);
        }
        let text = crate::trf!("缩放 {}%", "Zoom {}%", (natural / next * 100.0).round());
        self.mark_dirty();
        self.toast(text);
        true
    }

    /// 叠加工具 ⌘C：复制叠着的图。
    pub(super) fn copy_design(&mut self) {
        self.encode_design(|shot| Outbox::Copy(export::encode_png(&shot)));
    }

    /// 叠加工具 ⌘S：把叠着的图存成文件（设置为只复制时存到桌面）。
    pub(super) fn save_design(&mut self) {
        let target = match &self.settings.export {
            ExportTarget::Clipboard => ExportTarget::Desktop,
            target => target.clone(),
        };
        self.encode_design(move |shot| {
            Outbox::Save(export::encode_png(&shot).and_then(|bytes| export::store(&bytes, &target)))
        });
    }

    /// 大图编码要上百毫秒，放后台线程；结果由 `poll_design_out` 收。
    fn encode_design(&mut self, work: impl FnOnce(export::Shot) -> Outbox + Send + 'static) {
        let Some(d) = self.current_design() else { return };
        let rgba = &d.image.rgba;
        let shot = export::Shot { rgba: rgba.px.clone(), w: rgba.w as usize, h: rgba.h as usize };
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(work(shot));
        });
        self.design_load.outbox = Some(rx);
    }

    pub(super) fn poll_design_out(&mut self) {
        let Some(rx) = &self.design_load.outbox else { return };
        let done = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => None,
            Ok(done) => Some(done),
        };
        self.design_load.outbox = None;
        let failed = |err: anyhow::Error| {
            log::error!("导出叠着的图失败：{err:#}", err = crate::i18n::Zh(&err));
            crate::trf!("导出图片失败：{err}", "Couldn't export the image: {err}")
        };
        let text = match done {
            Some(Outbox::Copy(Ok(bytes))) => {
                mac::write_clipboard_png(&bytes);
                crate::tr!("已复制图片", "Image copied").to_owned()
            }
            Some(Outbox::Save(Ok(Some(stored)))) => {
                log::info!("叠着的图已保存 {}", stored.path.display());
                let name = stored.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let dir = stored.path.parent().and_then(|p| p.file_name()).unwrap_or_default().to_string_lossy();
                crate::trf!("图片已存到 {dir}/{name}", "Image saved to {dir}/{name}")
            }
            Some(Outbox::Copy(Err(err)) | Outbox::Save(Err(err))) => failed(err),
            Some(Outbox::Save(Ok(None))) | None => {
                failed(anyhow::anyhow!(crate::msg!("编码中断", "encoding was interrupted")))
            }
        };
        self.toast(text);
        self.touch();
    }

    /// 叠加工具 ⌘O：识别叠着的图里的文字，弹结果框。
    pub(super) fn recognize_design(&mut self) {
        let Some(d) = self.current_design() else { return };
        if !matches!(self.export, ExportStage::Idle) {
            self.toast(crate::tr!(
                "上一张截图仍在处理中，请稍后重试",
                "Still processing the previous capture. Try again shortly"
            ));
            return;
        }
        let rgba = &d.image.rgba;
        let (px, w, h) = (rgba.px.clone(), rgba.w as usize, rgba.h as usize);
        self.recognize(Recognize::Show, move || (px, w, h));
    }

    /// 读得到屏幕像素，或者马上就能读到：放大镜关着时采集是闲置的，开了差异模式才启动，不能当成没授权。
    fn can_read_pixels(&self, access: bool) -> bool {
        self.capture_ready() || (access && !self.capture_warning())
    }

    pub(super) fn toggle_difference(&mut self) {
        let ready = self.can_read_pixels(mac::screen_capture_access(false));
        let Some(d) = self.current_design_mut() else {
            self.toast(crate::tr!("还没有叠加设计稿", "No design overlaid yet"));
            return;
        };
        d.difference = !d.difference;
        d.diff_at = None;
        let on = d.difference;
        d.diff = None;
        self.mark_dirty();
        self.toast(match (on, ready) {
            (true, true) => crate::tr!(
                "差异模式：一样的像素变黑，对不齐的地方会亮",
                "Difference mode: matching pixels turn black, misaligned areas light up"
            ),
            (true, false) => {
                crate::tr!("差异模式需要屏幕录制授权", "Difference mode needs Screen Recording permission")
            }
            (false, _) => crate::tr!("差异模式：关", "Difference mode: off"),
        });
    }

    pub(super) fn cycle_design_scale(&mut self) {
        let Some(d) = self.current_design_mut() else { return };
        d.scale = match d.scale.round() as i32 {
            1 => 2.0,
            2 => 3.0,
            _ => 1.0,
        };
        let text = crate::trf!("设计稿按 @{}x 显示", "Design shown at @{}x", d.scale);
        self.mark_dirty();
        self.toast(text);
    }

    /// 叠加工具下方向键：微调设计稿位置，1 个物理像素，按住 ⇧ 时 10pt。
    pub(super) fn nudge_design(&mut self, dx: i8, dy: i8, big: bool) -> bool {
        let Some(i) = self.current_index() else { return false };
        let d = &mut self.designs[i];
        let Some(screen) = self.screens.iter().find(|s| s.key == d.display) else { return false };
        let step = if big { 10.0 } else { 1.0 / screen.scale };
        d.x = quantize(d.x + dx as f32 * step, screen.scale);
        d.y = quantize(d.y + dy as f32 * step, screen.scale);
        self.mark_dirty();
        self.touch();
        true
    }

    /// 叠加工具下点了图外（点击已穿透给下面的应用）：回到指针，数字、字母键也还给那个应用。
    pub(super) fn leave_design_on_outside_press(&mut self) {
        if !self.editing()
            || self.tool != Tool::Overlay
            || self.picking
            || self.interaction_in_progress()
            || self.input.menu_busy
            // 按住 ⌥ 点的是放线，没穿透给别的应用
            || self.placing_axis().is_some()
        {
            return;
        }
        // 光标在工具栏上时 pointer 为 None：点工具栏不算
        let Some(p) = self.pointer else { return };
        let frame = self.screens[p.screen].frame;
        let global = (frame.x + p.local.0 as f64, frame.y + p.local.1 as f64);
        let on_icon = self.status_icon_frame().is_some_and(|f| f.contains(global));
        if on_icon || self.design_wants_mouse(p.screen, p.local) || self.line_hit(p.screen, p.local).is_some() {
            return;
        }
        self.set_tool(Tool::Pointer);
        self.toast(crate::tr!(
            "已回到指针：悬停图片，用旁边的按钮移动、调透明度或关闭",
            "Back to Pointer. Hover over an image to move, fade or close it"
        ));
    }

    /// 叠加工具下按下鼠标：拿到最前面，开始拖动（记下光标相对左上角的偏移）。
    pub(super) fn start_design_drag(&mut self, screen: usize, local: (f32, f32)) {
        let Some(id) = self.design_at(screen, local) else { return };
        self.raise_design(id);
        self.design_load.drag = self.current_design().map(|d| (local.0 - d.x, local.1 - d.y));
    }

    /// 图跟着光标走；光标到了别的屏，图也换到那块屏（一张图只画在一块屏上）。
    pub(super) fn drag_design(&mut self) {
        let (Some(offset), Some(p)) = (self.design_load.drag, self.pointer) else { return };
        let Some(i) = self.current_index() else { return };
        let d = &mut self.designs[i];
        let screen = &self.screens[p.screen];
        let moved_screen = screen.key != d.display;
        if moved_screen {
            log::info!("设计稿拖到另一块屏：{} → {}", d.display, screen.key);
            d.display = screen.key.clone();
            // 差异图的输入键里没有屏幕，换屏后旧图作废
            d.invalidate_capture();
        }
        let (x, y) = (quantize(p.local.0 - offset.0, screen.scale), quantize(p.local.1 - offset.1, screen.scale));
        if moved_screen || (x, y) != (d.x, d.y) {
            d.x = x;
            d.y = y;
            self.mark_dirty();
            self.touch();
        }
    }

    /// 差异图：开着差异模式时按间隔重算（拖动中也一样，不能每帧都在主线程算）。
    /// 截屏流排除了本应用的窗口，读到的是设计稿下面的真实屏幕。
    pub(super) fn refresh_difference(&mut self) {
        if !self.visible || self.frozen_exporting() {
            return;
        }
        // 只借字段，下面还要改 `designs`
        let live = match &self.capture {
            CaptureState::Ready(capture) => Some(capture),
            _ => None,
        };
        let mut changed = false;
        for d in &mut self.designs {
            if !(d.visible && d.difference) || d.diff_at.is_some_and(|t| t.elapsed() < DIFF_INTERVAL) {
                continue;
            }
            let Some((index, screen)) = self.screens.iter().enumerate().find(|(_, s)| s.key == d.display) else {
                continue;
            };
            let frozen = self.region.as_ref().and_then(|r| r.frame(index));
            let seq = if self.region.is_some() {
                frozen.map(|f| f.image.id.0)
            } else {
                live.and_then(|c| c.frame_seq(screen.display_id))
            };
            let input = seq.map(|seq| (frozen.is_some(), seq, d.x, d.y, d.scale));
            if input.is_none() || (input == d.diff_input && d.diff.is_some()) {
                continue;
            }
            d.diff_at = Some(Instant::now());
            d.diff_input = input;
            let s = screen.scale;
            let screen_px = ((screen.frame.w * s as f64) as usize, (screen.frame.h * s as f64) as usize);
            changed |= d.compare(s, screen_px, |x, y, w, h| match frozen {
                Some(frame) => frame.shot.region(x, y, w, h),
                None => live.and_then(|c| c.region(screen.display_id, x, y, w, h)),
            });
        }
        if changed {
            self.touch();
        }
    }

    /// F3（编辑工具下 ⌘V 也行）：剪贴板里的图片或文字钉到屏幕上。
    pub(super) fn paste_design(&mut self) {
        let screen = self.pointer.map(|p| p.screen).or_else(|| self.toolbar_screen()).unwrap_or(0);
        // 文字按这块屏的倍率排成图，倍率写进文件名，叠上去正好是原字号
        let text_scale = self.screens.get(screen).map_or(2.0, |s| s.scale);
        let (png, scale) = match mac::clipboard_image_png() {
            Some(png) => (png, None),
            None => match mac::clipboard_text().and_then(|text| mac::text_png(&text, text_scale)) {
                Some(png) => (png, Some(text_scale)),
                None => {
                    self.toast(crate::tr!("剪贴板里没有图片或文字", "There's no image or text on the clipboard"));
                    return;
                }
            },
        };
        match export::store_pin(&png, "paste", scale) {
            Ok(path) => {
                log::info!("从剪贴板钉到屏幕（{}，{} 字节）", if scale.is_some() { "文字" } else { "图片" }, png.len());
                self.load_design(path);
            }
            Err(err) => {
                log::error!("存剪贴板图片失败：{err:#}", err = crate::i18n::Zh(&err));
                self.toast(crate::trf!("叠加失败：{err}", "Couldn't overlay the image: {err}"));
            }
        }
    }
}

#[cfg(test)]
mod tests;
