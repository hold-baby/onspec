//! 晾衣绳：截过的图做成小照片，用夹子挂在屏幕顶部的一根绳上。截完的照片从屏幕上那块地方飞过去夹住；
//! 光标扫过时像 Dock 一样放大。点一下就从绳上长到屏幕上的原大，也可以直接扯下来，能同时钉好几张；
//! 悬停时右上角的 ✕ 摘掉。右边的木扣点一下收成一沓；拖绳子或木扣换位置（可以换屏，拖回默认位置附近会吸住），
//! 右键把它们整个藏起来。
//!
//! 挂着的图存在 `line/` 目录里（目录里有什么就挂什么，重启后照旧），最多 `MAX_HUNG` 张，再挂就掉最旧的。
//!
//! 这里管挂着哪些、点和拖算什么、存图删图。停稳后各在哪由 `layout` 定，怎么动由 `stage` 算（屏幕每刷新一次
//! 走一步，见 `animate_line`），相纸和缩略图在 `card`，后台线程交回来的东西在 `news`。它画在自己的窗口里
//! （`scene::line` → `platform::line_view`），不经过覆盖层，所以也不会截进图里。

mod card;
mod layout;
mod news;
mod rope;
mod spring;
pub mod stage;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime};

use super::{DesignState, Pointer, RectPt, Ruler, Tool};
use crate::model::design;
use crate::model::geom::Rect;
use crate::model::guides::quantize;
use crate::model::images::{Image, ImageId};
use crate::model::measure::{Metrics, Unit};
use crate::model::store::LineAt;
use crate::platform::export::{self, MAX_HUNG};
use crate::platform::mac;
use crate::scene::line::LineFrame;
use card::{Card, Print};
use layout::{LineLayout, layout};
use news::News;
pub(super) use news::Ticket;
use stage::{Hand, Stage};

/// 拖到离默认位置多近就回到默认。
const SNAP_HOME: f32 = 14.0;
/// 按下后移动超过这么多才算拖。
const DRAG_START: f32 = 5.0;
/// 停在同一样东西上多久才出说明：扫过去时不会闪一串提示。
const TIP_AFTER: Duration = Duration::from_millis(550);

/// 挂着的一张。
struct Photo {
    id: ImageId,
    /// 挂着的那份文件；刚截、还没存好时没有。
    path: Option<PathBuf>,
    /// 原图的逻辑尺寸，每点几个像素。
    size: (f32, f32),
    scale: f32,
    print: Print,
    hung_at: SystemTime,
}

impl Photo {
    /// 白边下沿的小字：尺寸，几点截的（从文件名里看）。
    fn caption(&self, unit: Unit, on: Metrics) -> (String, String) {
        let m = Metrics { scale: self.scale, ..on };
        let size = format!("{} × {}", m.length(unit, self.size.0), m.length(unit, self.size.1));
        let stem = self.path.as_ref().and_then(|p| p.file_stem()?.to_str());
        let time = stem.and_then(design::capture_pin_parts).map(|(at, ..)| format!("{}:{}", &at[9..11], &at[11..13]));
        (size, time.unwrap_or_default())
    }
}

/// 按着的是什么。
enum Held {
    Photo(ImageId),
    /// 绳子，或木扣（`button`：没拖动就松手是收起 / 展开）。`before` 是按下前的位置，Esc 时放回去；
    /// `offset` 是光标相对 `LineLayout::at` 的位置。
    Line {
        before: Option<LineAt>,
        button: bool,
        offset: (f32, f32),
    },
}

struct Grab {
    held: Held,
    from: (usize, (f32, f32)),
    moved: bool,
}

/// 从绳上变出来、正往屏幕上长的一份（见 `Stage::place`）。
struct Copy {
    key: u64,
    /// 它在 pins 目录里的文件：读出来叠上去的是这一份。
    pin: PathBuf,
    /// 长到位之前，屏幕上先不画那一份；本来就钉着的不用藏。
    hides: bool,
}

#[derive(Default)]
pub(super) struct Clothesline {
    /// 从旧到新。
    photos: Vec<Photo>,
    /// 启动时打开；单测里不打开，不会往用户的目录里写。
    channel: Option<(mpsc::Sender<News>, mpsc::Receiver<News>)>,
    stage: Stage,
    grab: Option<Grab>,
    copies: Vec<Copy>,
    /// 光标停在绳上的什么东西上、从什么时候起（按过了就是 None，不再说明）；说明出来时光标的 x（没出来是 None）。
    over: Option<(LineHit, Option<Instant>)>,
    tip: Option<f32>,
    /// 照片上的小字是按什么单位写的；None 是有新照片、要重写。
    captioned: Option<(Unit, Metrics)>,
}

/// 绳上能点的东西。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineHit {
    Photo(ImageId),
    Remove(ImageId),
    Rope,
    /// 右边的木扣；收起时是整沓照片。
    Fold,
}

/// 绳子走完一步之后。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineStep {
    /// 还在动，下一次屏幕刷新要接着走。
    pub moving: bool,
    /// 夹子刚咬住或崩开。
    pub tapped: bool,
}

impl Ruler {
    /// 启动时：把上次挂着的图在后台读出来挂回去，之后的截图也开始往上挂。
    pub fn open_clothesline(&mut self) {
        let (tx, rx) = mpsc::channel();
        news::restore(tx.clone());
        self.clothesline.channel = Some((tx, rx));
    }

    /// 要截 `screen` 上的 `crop` 了（选区和四周的边距；None 为整屏）：给一张往绳上挂的凭据，晾衣绳关着时没有。
    /// 绳子看得见时，空相纸马上从那块地方冒出来，画面一到就起飞。
    pub(super) fn line_ticket(&mut self, screen: usize, crop: Option<(RectPt, f32)>) -> Option<Ticket> {
        let (tx, _) = self.clothesline.channel.as_ref().filter(|_| self.settings.clothesline)?;
        let id = ImageId::fresh();
        let ticket = Ticket::new(id, tx.clone());
        let s = self.screens.get(screen)?;
        let scale = s.scale;
        let full = ((s.size().0 * scale).round() as usize, (s.size().1 * scale).round() as usize);
        let px = crop.map_or((0, 0, full.0, full.1), |(rect, padding)| export::crop_rect(rect, padding, scale, full));
        let [x, y, w, h] = [px.0, px.1, px.2, px.3].map(|v| v as f32 / scale);
        let print =
            Print { card: Card::new((w, h)), picture: None, paint: Default::default(), caption: Default::default() };
        self.clothesline.photos.push(Photo { id, path: None, size: (w, h), scale, print, hung_at: SystemTime::now() });
        if self.line_screen().is_some() && w >= 1.0 && h >= 1.0 {
            let (x, y) = self.on_all_screens(screen, (x, y));
            self.clothesline.stage.take_off(id, Rect::new(x, y, w, h));
            self.sync_line();
            self.touch();
        } else {
            // 绳子这会儿不在屏幕上：等画面到了直接挂
            self.clothesline.photos.pop();
        }
        Some(ticket)
    }

    pub fn hung_count(&self) -> usize {
        self.clothesline.photos.len()
    }

    /// 设置里开着、也没有藏起来（眼下有没有图、是不是在截图不管）。
    pub(super) fn line_enabled(&self) -> bool {
        self.settings.clothesline && !self.settings.clothesline_hidden
    }

    /// 没拖过时挂在哪块屏：工具栏所在的屏，工具栏隐藏时是主屏。
    fn default_screen(&self) -> usize {
        self.toolbar_screen().unwrap_or(0)
    }

    /// 绳挂在哪块屏：用户拖到的那块，它没接着时回默认的屏。藏着时是它会出现的那块。
    pub fn line_home(&self) -> usize {
        let placed = self.settings.clothesline_at.as_ref();
        placed
            .and_then(|at| self.screens.iter().position(|s| s.key == at.display))
            .unwrap_or_else(|| self.default_screen())
    }

    /// 绳此刻在哪块屏上。测量、标注、选截图区域时收走，不挡要量的东西。
    /// ⌃⌥L 藏的是参考线、测量框这些标注，绳子不归它管：藏着时工具不起作用，也就不用收。
    fn line_screen(&self) -> Option<usize> {
        let shown = self.line_enabled()
            && (!self.visible || matches!(self.tool, Tool::Pointer | Tool::Overlay))
            && !self.capturing()
            && !self.clothesline.photos.is_empty();
        Some(self.line_home()).filter(|home| shown && *home < self.screens.len())
    }

    /// 这块屏上的绳停稳后的样子；不在这块屏上时 None。
    pub fn clothesline(&self, screen: usize) -> Option<LineLayout> {
        (self.line_screen() == Some(screen)).then(|| self.resting_line(screen))
    }

    fn resting_line(&self, screen: usize) -> LineLayout {
        let placed = self.settings.clothesline_at.as_ref().filter(|at| at.display == self.screens[screen].key);
        self.line_at(screen, placed.map(|at| (at.x, at.y)))
    }

    /// 放在 `at`（None 为默认位置）时的样子。
    fn line_at(&self, screen: usize, at: Option<(f32, f32)>) -> LineLayout {
        let s = &self.screens[screen];
        let toolbar = self
            .toolbar_anchor()
            .map(|f| Rect::new((f.x - s.frame.x) as f32, (f.y - s.frame.y) as f32, f.w as f32, f.h as f32));
        let cards: Vec<_> = self.clothesline.photos.iter().map(|p| (p.id, p.print.card.paper)).collect();
        layout(&cards, s.size(), s.top_safe, toolbar, at, self.settings.clothesline_folded)
    }

    /// 绳子的窗口盖在覆盖层上面：会被挂着的照片压住的 `rect` 挪到绳子下面，下面放不下就挪到上面。
    pub fn clear_of_line(&self, screen: usize, rect: Rect) -> Rect {
        // 光标在绳上时照片是放大的，占的地方更高
        let reach = |l: LineLayout| if self.clothesline.over.is_some() { l.reach() } else { l.bounds() };
        let Some(line) = self.clothesline(screen).map(reach).filter(|l| l.overlaps(&rect)) else {
            return rect;
        };
        let below = line.y + line.h + 8.0;
        let fits = below + rect.h <= self.screens[screen].size().1;
        Rect { y: if fits { below } else { (line.y - 8.0 - rect.h).max(0.0) }, ..rect }
    }

    /// 屏内坐标换成全局坐标：绳上的东西会飞过好几块屏，都按全局算。
    fn on_all_screens(&self, screen: usize, (x, y): (f32, f32)) -> (f32, f32) {
        let f = self.screens[screen].frame;
        (f.x as f32 + x, f.y as f32 + y)
    }

    pub fn line_hit(&self, screen: usize, at: (f32, f32)) -> Option<LineHit> {
        if self.picking || self.line_screen().is_none() {
            return None;
        }
        let hit = self.clothesline.stage.hit(self.on_all_screens(screen, at))?;
        // 按住 ⌥ 是在放线，不抓绳子
        (hit != LineHit::Rope || self.placing_axis().is_none()).then_some(hit)
    }

    /// 光标在绳上的什么东西上停够了时间，该出说明了；第二项是那时光标的 x。
    pub fn line_tip(&self) -> Option<(LineHit, f32)> {
        self.clothesline.over.map(|(hit, _)| hit).zip(self.clothesline.tip)
    }

    /// 按着一张照片，或按着绳子（不管拖没拖动）。
    pub(super) fn line_grabbed(&self) -> bool {
        self.clothesline.grab.is_some()
    }

    /// 正拖着照片或整根绳。
    pub fn line_dragging(&self) -> bool {
        self.clothesline.grab.as_ref().is_some_and(|g| g.moved)
    }

    /// 照片正往屏幕上长，还没和真正叠上去的那张交接：交接要赶在它刚好到位时，不能等闲时的慢轮询。
    pub(super) fn line_handing_over(&self) -> bool {
        !self.clothesline.copies.is_empty()
    }

    /// 这张图正从绳上飞过来，到位之前先不画。
    pub fn design_arriving(&self, d: &DesignState) -> bool {
        self.clothesline.copies.iter().any(|c| c.hides && c.pin == d.path)
    }

    pub(super) fn line_press(&mut self, screen: usize, at: (f32, f32), hit: LineHit) {
        self.hush_tip();
        let held = match hit {
            LineHit::Remove(id) => return self.take_down(id),
            LineHit::Photo(id) => Held::Photo(id),
            LineHit::Rope | LineHit::Fold => {
                let Some(line) = self.clothesline(screen) else { return };
                Held::Line {
                    before: self.settings.clothesline_at.clone(),
                    button: hit == LineHit::Fold,
                    offset: (at.0 - line.at.0, at.1 - line.at.1),
                }
            }
        };
        self.clothesline.grab = Some(Grab { held, from: (screen, at), moved: false });
        self.touch();
    }

    /// 摘下来：照片掉下去，挂着的那份文件一起删（存到桌面、钉住的是另外的文件，不动）。
    fn take_down(&mut self, id: ImageId) {
        let line = &mut self.clothesline;
        let Some(i) = line.photos.iter().position(|p| p.id == id) else { return };
        line.stage.fall(id);
        if let Some(path) = line.photos.remove(i).path {
            export::remove_hung(&path);
        }
        self.touch();
    }

    /// 把绳子挪到 `screen` 屏的 `at`（夹进屏内）；离默认位置很近时就是默认位置。
    fn move_line(&mut self, screen: usize, at: (f32, f32)) {
        let (x, y) = self.line_at(screen, Some(at)).at;
        let home = self.default_screen();
        let at_home = screen == home && {
            let (hx, hy) = self.line_at(home, None).at;
            (x - hx).hypot(y - hy) <= SNAP_HOME
        };
        let s = &self.screens[screen];
        let to =
            (!at_home).then(|| LineAt { display: s.key.clone(), x: quantize(x, s.scale), y: quantize(y, s.scale) });
        if to != self.settings.clothesline_at {
            self.settings.clothesline_at = to;
            self.mark_dirty();
            self.touch();
        }
    }

    /// 藏起 / 显示整根绳（右键绳子、菜单栏）。藏着时截图照样往上挂。
    pub(super) fn set_line_shown(&mut self, shown: bool) {
        self.cancel_line_drag();
        self.settings.clothesline_hidden = !shown;
        if shown {
            // 从菜单里要它出来是想看上面的图：不留在收起、关掉的状态
            self.settings.clothesline = true;
            self.settings.clothesline_folded = false;
        }
        self.mark_dirty();
        self.touch();
        if !shown {
            self.toast_for(
                crate::tr!(
                    "晾衣绳已隐藏，截图照样往上挂；菜单栏图标 › 显示晾衣绳 可以再打开",
                    "Clothesline hidden. Captures still hang on it; bring it back from the menu bar icon › Show Clothesline"
                ),
                Duration::from_secs(4),
            );
        } else if self.clothesline.photos.is_empty() {
            self.toast(crate::tr!(
                "绳上还没有截图，截一张就会挂出来",
                "Nothing on the clothesline yet. Your next capture will hang there"
            ));
        }
    }

    /// 右键照片：把原图复制到剪贴板；右键绳子、木扣：整个藏起来。正拖着时不理。
    pub(super) fn line_right_click(&mut self, hit: LineHit) {
        if self.line_grabbed() {
            return;
        }
        self.hush_tip();
        let (LineHit::Photo(id) | LineHit::Remove(id)) = hit else { return self.set_line_shown(false) };
        let photo = self.clothesline.photos.iter().find(|p| p.id == id);
        let Some(path) = photo.and_then(|p| p.path.as_ref()) else { return };
        match std::fs::read(path) {
            Ok(png) if mac::write_clipboard_png(&png) => {
                self.clothesline.stage.glint(id);
                self.toast(crate::tr!("已复制这张截图", "Capture copied"));
            }
            Ok(_) => self.toast(crate::tr!("没能写入剪贴板", "Couldn't write to the clipboard")),
            Err(err) => {
                log::warn!("挂着的图读不出来：{err}");
                self.toast(crate::trf!("打不开这张图：{err}", "Couldn't open this image: {err}"));
            }
        }
    }

    /// Esc：拖到一半的照片放回绳上，绳子回到原位。返回是否在拖。
    pub(super) fn cancel_line_drag(&mut self) -> bool {
        let Some(grab) = self.clothesline.grab.take() else { return false };
        match grab.held {
            Held::Photo(id) => self.clothesline.stage.put_back(id),
            Held::Line { before, .. } => {
                self.settings.clothesline_at = before;
                self.mark_dirty();
            }
        }
        true
    }

    /// 松开：没拖动是点一下，放在屏幕中间；扯下来了就放在光标处；还在绳子跟前就夹回去。
    pub(super) fn line_release(&mut self) {
        let Some(grab) = self.clothesline.grab.take() else { return };
        self.touch();
        match grab.held {
            Held::Line { .. } if grab.moved => log::info!("晾衣绳挪到 {:?}", self.settings.clothesline_at),
            Held::Line { button: true, .. } => {
                self.settings.clothesline_folded = !self.settings.clothesline_folded;
                self.mark_dirty();
            }
            Held::Line { .. } => {}
            Held::Photo(id) if !grab.moved => self.lay_down(id, grab.from.0, None),
            Held::Photo(id) => match self.pointer.filter(|p| !self.back_on_line(id, *p)) {
                Some(p) => self.lay_down(id, p.screen, Some(p.local)),
                None => self.clothesline.stage.put_back(id),
            },
        }
    }

    /// 在 `p` 松手算不算放回绳上：夹子还夹着，或者就在绳子跟前、不低于照片下沿。
    fn back_on_line(&self, id: ImageId, p: Pointer) -> bool {
        let Some(line) = self.clothesline(p.screen) else { return false };
        let bottom = line.photos.iter().find(|h| h.id == id).map(|h| h.rect.y + h.rect.h);
        self.clothesline.stage.clipped(id) || (line.near(p.local) && bottom.is_some_and(|b| p.local.1 <= b))
    }

    /// 从绳上变出一份放到屏幕上，中心在 `at`（None 为屏幕正中，和别的钉图重合时错开）；绳上那张还挂着。
    fn lay_down(&mut self, id: ImageId, screen: usize, at: Option<(f32, f32)>) {
        let photo = self.clothesline.photos.iter().find(|p| p.id == id);
        let photo = photo.and_then(|p| Some((p.path.clone()?, p.size)));
        let (Some((path, (w, h))), Some(s)) = (photo, self.screens.get(screen)) else {
            // 刚截的还没存好，等一下再点
            return self.clothesline.stage.put_back(id);
        };
        let (cx, cy) = at.unwrap_or((s.size().0 / 2.0, s.size().1 / 2.0));
        let (x, y) = (quantize(cx - w / 2.0, s.scale), quantize(cy - h / 2.0, s.scale).max(s.top_safe));
        // 绳上的图随时可能被摘掉或挤掉，叠在屏上的要在 pins 目录里另有一份，重启才恢复得了
        match export::pin_hung(&path) {
            Ok(pin) => self.fly_to_screen(id, pin, screen, Rect::new(x, y, w, h), at.is_some()),
            Err(err) => {
                log::warn!("挂着的图打不开：{err:#}", err = crate::i18n::Zh(&err));
                self.clothesline.stage.put_back(id);
                self.toast(crate::trf!("打不开这张图：{err}", "Couldn't open this image: {err}"));
            }
        }
    }

    /// 把 `pin` 叠到 `screen` 屏的 `to`，同时从绳上的 `id` 变出一份往那里长。`chosen`：位置是用户挑的。
    fn fly_to_screen(&mut self, id: ImageId, pin: PathBuf, screen: usize, to: Rect, chosen: bool) {
        // 已经钉着的：点一下只是拿到前面，那份一直画着；扯下来是要挪过去，到位之前先不画
        let hides = chosen || !self.designs.iter().any(|d| d.path == pin);
        self.load_design_at(pin.clone(), Some((screen, (to.x, to.y))), !chosen);
        let (x, y) = self.on_all_screens(screen, (to.x, to.y));
        if let Some(key) = self.clothesline.stage.place(id, Rect { x, y, ..to }) {
            self.clothesline.copies.push(Copy { key, pin, hides });
        }
    }

    /// 每个 tick（光标更新之后）：收后台交回来的、跟着拖动走、交接长到位的、看光标停在什么上。
    pub(super) fn poll_clothesline(&mut self) {
        self.read_news();
        self.follow_grab();
        self.land_copies();
        self.write_captions();
        self.sync_line();
        self.watch_line_hover();
    }

    fn read_news(&mut self) {
        let news: Vec<News> = self.clothesline.channel.iter().flat_map(|(_, rx)| rx.try_iter()).collect();
        for item in news {
            let line = &mut self.clothesline;
            line.captioned = None;
            match item {
                News::Developed { id, size, scale, big, developed } => {
                    let print = Print::new(size, developed);
                    match line.photos.iter_mut().find(|p| p.id == id) {
                        Some(p) => (p.size, p.scale, p.print) = (size, scale, print),
                        // 截的时候绳子没露面，没有先占位置
                        None => {
                            line.photos.push(Photo { id, path: None, size, scale, print, hung_at: SystemTime::now() })
                        }
                    }
                    if let Some(big) = big {
                        line.stage.expose(id, Image::new(big));
                    }
                }
                News::Stored { id, path } => match line.photos.iter_mut().find(|p| p.id == id) {
                    Some(p) => p.path = Some(path),
                    // 存好之前就被摘掉了
                    None => export::remove_hung(&path),
                },
                News::Lost(id) => self.take_down(id),
                News::Restored { path, size, scale, developed, hung_at } => {
                    let print = Print::new(size, developed);
                    line.photos.push(Photo { id: ImageId::fresh(), path: Some(path), size, scale, print, hung_at });
                    line.photos.sort_by_key(|p| p.hung_at);
                }
            }
            self.drop_oldest();
            self.touch();
        }
    }

    /// 挂满了掉最旧的。刚截、还没存好的不算数：万一没存成，旧的不能白掉。
    fn drop_oldest(&mut self) {
        loop {
            let mut stored = self.clothesline.photos.iter().filter(|p| p.path.is_some());
            let oldest = stored.next().map(|p| p.id);
            let Some(id) = oldest.filter(|_| stored.count() >= MAX_HUNG) else { return };
            self.take_down(id);
        }
    }

    fn follow_grab(&mut self) {
        let (Some(grab), Some(p)) = (&mut self.clothesline.grab, self.pointer) else { return };
        let (screen, from) = grab.from;
        let started =
            !grab.moved && (p.screen != screen || (p.local.0 - from.0).hypot(p.local.1 - from.1) >= DRAG_START);
        grab.moved |= started;
        match grab.held {
            Held::Line { offset, .. } if grab.moved => {
                self.move_line(p.screen, (p.local.0 - offset.0, p.local.1 - offset.1));
            }
            Held::Photo(id) if started => {
                // 捏着按下去的那一点：甩得快时光标已经跑到照片外面了
                let at = self.on_all_screens(screen, from);
                self.clothesline.stage.pick_up(id, at);
            }
            _ => {}
        }
        if started {
            self.touch();
        }
    }

    /// 长到位、原图也读出来了的：屏幕上开始画真正叠上去的那张，绳上变出来的这份化进去。
    fn land_copies(&mut self) {
        let mut landed = false;
        let copies = std::mem::take(&mut self.clothesline.copies);
        for c in copies {
            let design = self.designs.iter().find(|d| d.path == c.pin);
            let screen = design.and_then(|d| self.screens.iter().find(|s| s.key == d.display));
            let waiting = match (design, screen) {
                (Some(d), Some(s)) => {
                    let (r, f) = (d.rect(), s.frame);
                    let at = Rect { x: f.x as f32 + r.x, y: f.y as f32 + r.y, ..r };
                    self.clothesline.stage.aim_copy(c.key, at, &d.image);
                    !self.clothesline.stage.grown(c.key)
                }
                // 还在后台读；不在排队的是打不开，或已经被关掉了
                _ => self.design_queued(&c.pin),
            };
            if waiting {
                self.clothesline.copies.push(c);
            } else {
                self.clothesline.stage.hand_over(c.key);
                landed = true;
            }
        }
        if landed {
            self.touch();
        }
    }

    fn write_captions(&mut self) {
        let Some(on) = self.screens.get(self.line_home()).map(|s| self.metrics(s)) else { return };
        let by = (self.unit(), on);
        if self.clothesline.captioned == Some(by) {
            return;
        }
        for p in &mut self.clothesline.photos {
            p.print.caption = p.caption(by.0, by.1);
        }
        self.clothesline.captioned = Some(by);
    }

    /// 把要的样子交给 `stage`：哪几张、绳在哪、藏没藏。
    fn sync_line(&mut self) {
        let line = self.line_screen().map(|i| {
            let screen = layout::frame(&self.screens[i]);
            (self.resting_line(i).shifted(screen.x, screen.y), screen)
        });
        let Clothesline { stage, photos, .. } = &mut self.clothesline;
        stage.sync(line, photos.iter().map(|p| (p.id, &p.print)));
    }

    fn watch_line_hover(&mut self) {
        let hit = self.pointer.and_then(|p| self.line_hit(p.screen, p.local));
        let line = &mut self.clothesline;
        let changed = line.over.map(|(old, _)| old) != hit;
        if changed {
            line.over = hit.map(|hit| (hit, Some(Instant::now())));
        }
        let since = line.over.and_then(|(_, since)| since);
        let ripe = line.grab.is_none() && since.is_some_and(|since| since.elapsed() >= TIP_AFTER);
        if changed || ripe != line.tip.is_some() {
            line.tip = self.pointer.filter(|_| ripe).map(|p| p.local.0);
            self.touch();
        }
    }

    /// 已经动手了，不用再说明；移到别的东西上再出。
    fn hush_tip(&mut self) {
        if let Some((_, since)) = &mut self.clothesline.over {
            *since = None;
        }
    }

    /// 光标此刻能碰绳上的什么。`pressed`：左键按着。
    fn line_hand(&self, at: (f64, f64), pressed: bool) -> Hand {
        // 按着左键而绳上什么都没抓：在拖别的东西，路过时照片不放大、不挡着
        let elsewhere = pressed && !self.line_grabbed();
        Hand {
            at: (at.0 as f32, at.1 as f32),
            free: !self.picking && !self.toolbar.over && !elsewhere,
            moving_line: self.line_dragging() && self.moving_line(),
        }
    }

    fn moving_line(&self) -> bool {
        matches!(self.clothesline.grab, Some(Grab { held: Held::Line { .. }, .. }))
    }

    /// 系统开着「减弱动态效果」时不飞、不摆、不放大。
    pub fn set_line_still(&mut self, still: bool) {
        self.clothesline.stage.set_still(still);
    }

    /// 绳上有没有东西要动（光标在全局的 `at`）：没有时不用跟着屏幕刷新走。
    pub fn line_stirs(&self, at: (f64, f64), pressed: bool) -> bool {
        self.clothesline.stage.stirs(Some(self.line_hand(at, pressed)))
    }

    /// 屏幕刷新了一次：走 `dt` 秒。
    pub fn animate_line(&mut self, dt: f32, at: (f64, f64), pressed: bool) -> LineStep {
        self.sync_line();
        let hand = Some(self.line_hand(at, pressed));
        let stage = &mut self.clothesline.stage;
        stage.step(dt, hand);
        LineStep { moving: stage.stirs(hand), tapped: std::mem::take(&mut stage.tapped) }
    }

    /// 此刻该画成什么样。
    pub fn line_frame(&self) -> LineFrame {
        self.clothesline.stage.frame()
    }

    /// 显示器重建：正在拖的放回去，正往屏幕上长的直接交接。
    pub(super) fn forget_line_drag(&mut self) {
        self.cancel_line_drag();
        self.clothesline.over = None;
        for c in std::mem::take(&mut self.clothesline.copies) {
            self.clothesline.stage.hand_over(c.key);
        }
    }
}
