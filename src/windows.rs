//! 自己建的窗口：每块显示器一个覆盖层面板（层级 101，盖住菜单栏）和它上面一扇晾衣绳的窗口
//! （同一层级，见 `platform::line_window`），一个工具栏面板（102），设置窗和欢迎窗
//! （带标题栏的普通窗口，平时 100，见 `Ruler::sync_own_windows`）。
//! 窗口层级、点击穿透、截图排除用的窗口编号都由 `mac.rs` 直接对这些 NSWindow 做；
//! 每个窗口的内容视图是一个 NSH `AppView`，加载对应的根组件（`ui::*`）。
//!
//! 设置窗、欢迎窗自己的状态（页、录键、授权查询结果）留在这里，不进模型；窗口里的操作经 `WindowEvent`
//! 送回主线程，模型部分交给 `Ruler::settings_action` 和欢迎窗用的 Ruler 方法，开关窗口、交还前台、
//! 选文件夹框、临时降层级这些窗口层的事在这里做。

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, mpsc};

use nsh_core::element::Root;
use nsh_platform_macos::{AppOptions, AppView};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{NSBackingStoreType, NSColor, NSPanel, NSWindow, NSWindowDelegate, NSWindowStyleMask};
use objc2_core_graphics::CGMainDisplayID;
use objc2_foundation::{NSNotification, NSPoint, NSRect, NSSize, NSString};
use tokio::sync::watch;

use crate::bridge::{self, Bridge, Feed, SettingsFrame, UiEvents, WelcomeFrame};
use crate::i18n::{self, Lang};
use crate::model::settings_model::{Page, SettingsAction, SettingsUi, SystemState, WindowOp, settings_model_for};
use crate::model::welcome_model::{CaptureStatus, WelcomeAction, WelcomeUi, welcome_model};
use crate::ruler::{Ruler, Screen, ToolbarWindow};
use crate::scene::line::LineFrame;
use crate::scene::overlay_scene;
use crate::ui::kit::BG;
use crate::ui::overlay::{OverlayProps, OverlayRoot};
use crate::ui::settings::{SettingsProps, SettingsRoot};
use crate::ui::toolbar::{ToolbarProps, ToolbarRoot};
use crate::ui::welcome::{WelcomeProps, WelcomeRoot};
use crate::{model::toolbar_model, platform::line_window::LineWindow, platform::mac};

/// 设置窗的默认尺寸（逻辑点）：宽高是黄金比例。高度取「通用」页下载更新时的内容 642 加上顶上一条 52，再凑整，
/// 除了「测量」页（内容 769）都不用滚动；「测量」也要放下的话宽要 1328，太大。加了设置项要重新量。
const SETTINGS_SIZE: (f64, f64) = (1126.0, 696.0);
/// 设置窗最小能调到多小：再窄，英文界面的「长度缩放」会和说明叠在一起，「取色格式」会被切掉。
const SETTINGS_MIN: (f64, f64) = (700.0, 480.0);
/// 欢迎窗的高度只是刚开窗时用的，量好内容就换掉（`WindowEvent::WelcomeHeight`）。
const WELCOME_SIZE: (f64, f64) = (460.0, 500.0);

/// 设置窗、欢迎窗发回主线程的操作。
#[derive(Clone, Debug, PartialEq)]
pub enum WindowEvent {
    Settings(SettingsAction),
    Welcome(WelcomeAction),
    /// 欢迎窗成为（true）或不再是（false）key window：从「系统设置」回来时升回层级、重查授权。
    WelcomeFocus(bool),
    /// 欢迎窗的内容有多高（逻辑点，不含标题栏）：没授权、换语言时行数不同，窗口跟着变。
    WelcomeHeight(f32),
    /// 设置窗的大小变了（拖边角、放大）。
    SettingsResized,
}

/// 有标题栏的两个窗口。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Win {
    Settings,
    Welcome,
}

impl Win {
    fn title(self) -> &'static str {
        match self {
            Win::Settings => crate::tr!("Onspec 设置", "Onspec Settings"),
            Win::Welcome => crate::tr!("欢迎使用 Onspec", "Welcome to Onspec"),
        }
    }

    /// 点红点关窗：和 ⌘W 走同一条路（交还前台）。
    fn close_event(self) -> WindowEvent {
        match self {
            Win::Settings => WindowEvent::Settings(SettingsAction::Close),
            Win::Welcome => WindowEvent::Welcome(WelcomeAction::Close),
        }
    }

    /// 成为 / 不再是 key window。
    fn focus_event(self, key: bool) -> WindowEvent {
        match self {
            Win::Settings => WindowEvent::Settings(SettingsAction::Focus(key)),
            Win::Welcome => WindowEvent::WelcomeFocus(key),
        }
    }
}

struct DelegateIvars {
    win: Win,
    events: UiEvents,
}

define_class!(
    // SAFETY：NSObject 没有子类化要求；WindowDelegate 没有实现 Drop。
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OnspecWindowDelegate"]
    #[ivars = DelegateIvars]
    struct WindowDelegate;

    unsafe impl NSObjectProtocol for WindowDelegate {}

    unsafe impl NSWindowDelegate for WindowDelegate {
        /// 红点：不让 AppKit 直接关，转成和 ⌘W 一样的操作，由窗口层交还前台后再关。
        #[unsafe(method(windowShouldClose:))]
        fn should_close(&self, _: &NSWindow) -> bool {
            let ivars = self.ivars();
            ivars.events.window(ivars.win.close_event());
            false
        }

        /// 欢迎窗不能调大小。NSH 的拖动区双击时会照样让窗口缩放（窗口会跳一下位置），在这里拦下。
        #[unsafe(method(windowShouldZoom:toFrame:))]
        fn should_zoom(&self, _: &NSWindow, _: NSRect) -> bool {
            self.ivars().win == Win::Settings
        }

        #[unsafe(method(windowDidResize:))]
        fn did_resize(&self, _: &NSNotification) {
            let ivars = self.ivars();
            if ivars.win == Win::Settings {
                ivars.events.window(WindowEvent::SettingsResized);
            }
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn did_become_key(&self, _: &NSNotification) {
            let ivars = self.ivars();
            ivars.events.window(ivars.win.focus_event(true));
        }

        #[unsafe(method(windowDidResignKey:))]
        fn did_resign_key(&self, _: &NSNotification) {
            let ivars = self.ivars();
            ivars.events.window(ivars.win.focus_event(false));
        }
    }
);

impl WindowDelegate {
    fn new(mtm: MainThreadMarker, win: Win, events: UiEvents) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(DelegateIvars { win, events });
        // SAFETY：NSObject 的 init。
        unsafe { msg_send![super(this), init] }
    }
}

/// 一个窗口和它里面的 NSH 视图（视图活着引擎才跑）。
struct Hosted {
    window: Retained<NSWindow>,
    view: Rc<AppView>,
    /// 根组件的通道编号（`bridge::register`）。
    feed: u32,
}

impl Hosted {
    /// 无边框、非激活、透明背景的面板，内容是加载了根组件的 `AppView`。
    /// `configure` 设好层级和位置，`feed` 给出根组件的通道，`root` 按通道编号建根组件。
    fn panel(
        mtm: MainThreadMarker,
        configure: impl FnOnce(&NSWindow),
        feed: impl FnOnce(&NSWindow) -> Feed,
        root: impl FnOnce(u32) -> Root,
    ) -> Self {
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            NSRect::ZERO,
            NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );
        let window: Retained<NSWindow> = Retained::into_super(panel);
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        configure(&window);
        let feed = feed(&window);
        Self::host(mtm, window, feed, root, true)
    }

    /// 带标题栏、可关闭的普通窗口，屏幕居中，不透明深色底。
    fn titled(mtm: MainThreadMarker, win: Win, size: (f64, f64), feed: Feed, root: impl FnOnce(u32) -> Root) -> Self {
        // SAFETY：主线程上新建窗口，参数都是普通值；释放由 Hosted 管（`setReleasedWhenClosed(false)`）。
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                NSRect::new(NSPoint::ZERO, NSSize::new(size.0, size.1)),
                NSWindowStyleMask::Titled | NSWindowStyleMask::Closable,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        window.setTitle(&NSString::from_str(win.title()));
        // 底色和根组件画的一样：还没画出第一帧时也不闪白。标题栏透出它，不会在深色窗口顶上留一条系统的浅色
        let [_, r, g, b] = BG.to_be_bytes().map(|c| f64::from(c) / 255.0);
        window.setBackgroundColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 1.0)));
        window.setTitlebarAppearsTransparent(true);
        mac::set_dark(&window);
        // 摆在主屏（有菜单栏的那块）菜单栏以下的区域正中；`center()` 会挑光标所在的屏
        let main = CGMainDisplayID();
        let screen = mac::display_frame(main);
        let top = mac::top_safe_inset(main) as f64;
        let outer = window.frame().size;
        mac::set_window_frame(
            &window,
            mac::Rect {
                x: screen.x + (screen.w - outer.width) / 2.0,
                y: screen.y + top + ((screen.h - top - outer.height) / 2.0).max(0.0),
                w: outer.width,
                h: outer.height,
            },
        );
        Self::host(mtm, window, feed, root, false)
    }

    fn host(
        mtm: MainThreadMarker,
        window: Retained<NSWindow>,
        feed: Feed,
        root: impl FnOnce(u32) -> Root,
        transparent: bool,
    ) -> Self {
        // SAFETY：窗口由 Hosted 持有，关掉时不让 AppKit 再释放一次。
        unsafe { window.setReleasedWhenClosed(false) };
        let feed = bridge::register(feed);
        let view = AppView::new(mtm, AppOptions { transparent, ..AppOptions::default() });
        window.setContentView(Some(&view.view()));
        view.load(root(feed).into());
        Self { window, view, feed }
    }

    /// 停掉引擎、关窗口。
    fn close(self) {
        self.view.stop();
        self.window.setDelegate(None);
        self.window.orderOut(None);
        self.window.close();
        bridge::forget(self.feed);
    }
}

/// 窗口外框的宽、高。
fn window_size(window: &NSWindow) -> (f64, f64) {
    let frame = mac::window_frame(window);
    (frame.w, frame.h)
}

/// 开着的设置窗。
struct SettingsWindow {
    hosted: Hosted,
    _delegate: Retained<WindowDelegate>,
    ui: SettingsUi,
    frame: watch::Sender<Arc<SettingsFrame>>,
    /// 上次查授权时的 `Ruler::permission_grants`。
    grants: u64,
    /// 上次看到的大小：和它不一样才是用户调过。
    size: (f64, f64),
}

/// 开着的欢迎窗。
struct WelcomeWindow {
    hosted: Hosted,
    _delegate: Retained<WindowDelegate>,
    ui: WelcomeUi,
    /// 已经按内容定过高度。
    fitted: bool,
    frame: watch::Sender<Arc<WelcomeFrame>>,
    /// 上次看到的采集状态：变了就重查授权（授权在复查到之后才会启动采集）。
    capture: CaptureStatus,
    /// 上次查授权时的 `Ruler::permission_grants`。
    grants: u64,
}

impl WelcomeWindow {
    /// 让内容正好放下。刚开窗时直接定好；之后内容变了（授权好了、多出一行说明）滑过去。
    fn fit(&mut self, content: f64) {
        let window = &self.hosted.window;
        let Some(area) = mac::usable_area(window) else { return };
        let now = mac::window_frame(window);
        let title_bar = now.h - window.contentRectForFrameRect(window.frame()).size.height;
        let first = !std::mem::replace(&mut self.fitted, true);
        let frame = fitted(now, (content + title_bar).ceil(), area, first);
        if first {
            mac::set_window_frame(window, frame);
        } else {
            mac::slide_window_frame(window, frame);
        }
    }
}

/// 窗口改成 `h` 高后放在哪：`centered` 时中心不动，否则上沿不动（用户可能挪过窗口）；整个留在 `area` 里，
/// 放不下就和 `area` 一样高。
fn fitted(now: mac::Rect, h: f64, area: mac::Rect, centered: bool) -> mac::Rect {
    let h = h.min(area.h);
    let y = if centered { now.y + ((now.h - h) / 2.0).round() } else { now.y };
    mac::Rect { y: y.min(area.y + area.h - h).max(area.y), h, ..now }
}

/// 设置窗打开时放在哪：`area` 正中，用户调过大小就照那么大（`saved`）；屏幕放不下就缩到放得下。
fn settings_frame(area: mac::Rect, saved: Option<(f64, f64)>) -> mac::Rect {
    let (w, h) = saved.unwrap_or(SETTINGS_SIZE);
    let (w, h) = (w.max(SETTINGS_MIN.0).min(area.w), h.max(SETTINGS_MIN.1).min(area.h));
    let middle = |from: f64, room: f64| from + (room / 2.0).round();
    mac::Rect { x: middle(area.x, area.w - w), y: middle(area.y, area.h - h), w, h }
}

/// 切走时降到普通层级，保持窗口可见；从系统设置等应用回来时再重查授权。
fn update_welcome_focus(ui: &mut WelcomeUi, key: bool, raise: impl FnOnce(bool), granted: impl FnOnce() -> bool) {
    raise(key);
    if key {
        ui.granted = granted();
    }
}

/// 设置窗的选文件夹框开着：框关了时从通道收到结果。
type FolderPick = mpsc::Receiver<Option<PathBuf>>;

#[derive(Default)]
pub struct Windows {
    /// 下标同 `Ruler::screens`。
    overlays: Vec<Hosted>,
    /// 晾衣绳的窗口，下标同上。
    lines: Vec<LineWindow>,
    toolbar: Option<Hosted>,
    settings: Option<SettingsWindow>,
    welcome: Option<WelcomeWindow>,
    folder: Option<FolderPick>,
    /// 窗口标题眼下的语言：语言改了就把开着的窗口的标题换掉。
    lang: Option<Lang>,
}

// 刚接屏时 AppKit 可能把面板暂放在别的屏上。创建面板前按目标 ID 取倍率，避免缓存错屏的值。
fn overlay_targets(ids: Vec<u32>, scale: impl Fn(u32) -> f32) -> impl Iterator<Item = (u32, f32)> {
    ids.into_iter().map(move |id| (id, scale(id)))
}

impl Windows {
    /// 每块显示器开一个覆盖窗口（和它上面晾衣绳的那扇），然后启动屏幕采集。
    /// `beat`：晾衣绳上有东西在动时，屏幕每刷新一次调一次。
    pub fn open_overlays(&mut self, mtm: MainThreadMarker, ruler: &mut Ruler, bridge: &mut Bridge, beat: fn(f32)) {
        for (id, scale) in overlay_targets(mac::active_displays(), mac::display_scale) {
            let key = mac::display_uuid(id).unwrap_or_else(|| format!("display-{id}"));
            let frame = mac::display_frame(id);
            let index = ruler.screens.len();
            let hosted = Hosted::panel(
                mtm,
                |ns| mac::configure_overlay(ns, frame),
                |ns| {
                    ruler.screens.push(Screen::new(key.clone(), id, frame, scale, Some(ns.retain())));
                    let (tx, scenes) = watch::channel(Arc::new(overlay_scene(ruler, index)));
                    bridge.screens.push(tx);
                    Feed::Overlay { scenes, events: bridge.events.clone() }
                },
                |feed| {
                    let props = OverlayProps {
                        screen: index as u32,
                        width: frame.w as f32,
                        height: frame.h as f32,
                        scale,
                        feed,
                    };
                    Root::new::<OverlayRoot>(move || props.clone())
                },
            );
            hosted.window.orderFrontRegardless();
            ::log::info!("显示器 {id}（{key}）：{frame:?} @{}x", ruler.screens[index].scale);
            if ruler.screens[index].mm_per_pt.is_none() {
                ::log::warn!("显示器 {id} 没有上报物理尺寸，mm 单位将回退为 pt");
            }
            let line = LineWindow::open(mtm, frame, scale as f64, &hosted.window, beat);
            ruler.screens[index].set_line_window(line.window().clone());
            self.overlays.push(hosted);
            self.lines.push(line);
        }
        self.draw_line(&ruler.line_frame());
        ruler.start_capture();
    }

    /// 把晾衣绳画成 `frame` 的样子。每块屏各画自己看得见的部分：照片可以从一块屏飞到另一块。
    pub fn draw_line(&mut self, frame: &LineFrame) {
        self.lines.iter_mut().for_each(|line| line.draw(frame));
    }

    /// 让晾衣绳跟着第几块屏的刷新走；None 是都停下了。
    pub fn run_line(&self, on: Option<usize>) {
        self.lines.iter().enumerate().for_each(|(i, line)| line.run(on == Some(i)));
    }

    /// 覆盖层被点过：把晾衣绳的窗口放回它上面。
    pub fn raise_lines(&self) {
        self.lines.iter().zip(&self.overlays).for_each(|(line, overlay)| line.raise(&overlay.window));
    }

    /// 显示器配置变了：关掉所有覆盖窗口（引擎一并停掉），按现在的显示器重开。
    pub fn rebuild_overlays(&mut self, mtm: MainThreadMarker, ruler: &mut Ruler, bridge: &mut Bridge, beat: fn(f32)) {
        ::log::info!("显示器配置变化，重建覆盖层：{:?}", mac::display_layout());
        ruler.reset_screens();
        bridge.screens.clear();
        self.lines.drain(..).for_each(LineWindow::close);
        for hosted in self.overlays.drain(..) {
            hosted.close();
        }
        self.open_overlays(mtm, ruler, bridge, beat);
        keep_toolbar_visible(ruler);
        ruler.relocate_design();
    }

    /// 覆盖层被系统挪离了自己那块屏时放回去。显示器刚接回来就建窗口、或者短暂断开又接上（排列没变、不触发重建）时，
    /// AppKit 会把窗口挪进它认得的屏里（实测 2026-12-07：屏 2 的覆盖层从 x=-1920 被挪到 x=0，叠在屏 1 上），
    /// 截图界面就画到了另一块屏上。
    pub fn realign_overlays(&self, ruler: &Ruler) {
        let windows = self.overlays.iter().map(|o| &o.window).zip(self.lines.iter().map(LineWindow::window));
        for (window, screen) in windows.zip(&ruler.screens).flat_map(|((a, b), s)| [(a, s), (b, s)]) {
            let actual = mac::window_frame(window);
            let want = screen.frame;
            let off = (actual.x - want.x).abs().max((actual.y - want.y).abs());
            let resized = (actual.w - want.w).abs().max((actual.h - want.h).abs());
            if off < 0.5 && resized < 0.5 {
                continue;
            }
            ::log::warn!("显示器 {} 的覆盖层被挪到了 {actual:?}，放回 {want:?}", screen.display_id);
            mac::set_window_frame(window, want);
        }
    }

    /// 打开工具栏：独立的非激活面板，位置和朝向从设置恢复，第一次用时放在主屏顶部居中。
    pub fn open_toolbar(&mut self, mtm: MainThreadMarker, ruler: &mut Ruler, bridge: &Bridge) {
        let settings = &ruler.settings;
        // 与 Ruler::capture_warning 一致：此刻采集还没启动，按授权状态预估；启动后由 tick 校正
        let (w, h) = toolbar_model::size(settings, !mac::screen_capture_access(false));
        let main = CGMainDisplayID();
        let main_frame = mac::display_frame(main);
        let top = mac::top_safe_inset(main) as f64;
        let (x, y) = settings.toolbar_at.unwrap_or((main_frame.x + (main_frame.w - w) / 2.0, main_frame.y + top + 8.0));
        let frame = mac::Rect { x, y, w, h };
        let hosted = Hosted::panel(
            mtm,
            |ns| mac::configure_toolbar(ns, frame),
            |_| Feed::Toolbar { model: bridge.toolbar.subscribe(), events: bridge.events.clone() },
            |feed| Root::new::<ToolbarRoot>(move || ToolbarProps { feed }),
        );
        // 用户隐藏过工具栏：一开始就不显示（链接冷启动 Onspec 时也一样）
        let shown = !settings.toolbar_hidden;
        if shown {
            hosted.window.orderFrontRegardless();
        }
        ruler.toolbar.window = Some(ToolbarWindow::new(Some(hosted.window.clone()), shown));
        self.toolbar = Some(hosted);
        keep_toolbar_visible(ruler);
    }
}

impl Windows {
    /// 打开设置窗（已经开着就拿到前面），`page` 给了就翻到那页；新开的窗口在设置页。
    /// 打开时激活应用，关掉后把焦点还给原来的前台应用。
    pub fn open_settings(&mut self, mtm: MainThreadMarker, ruler: &mut Ruler, events: &UiEvents, page: Option<Page>) {
        let previous = mac::frontmost_other_app();
        log::info!("打开设置窗口；开之前前台是 {:?}", previous.as_ref().and_then(|a| a.localizedName()));
        ruler.settings_opening(previous);
        mac::activate_self();
        if let Some(open) = &mut self.settings {
            open.ui.system = SystemState::read();
            if let Some(page) = page {
                // 翻页不会要求窗口层再做什么
                ruler.settings_action(&mut open.ui, SettingsAction::ShowPage(page));
            }
            open.hosted.window.makeKeyAndOrderFront(None);
            return;
        }
        let ui = SettingsUi::new(page.unwrap_or_default(), SystemState::read(), mac::running_window_manager());
        let (frame, rx) =
            watch::channel(Arc::new(SettingsFrame { lang: i18n::lang(), model: settings_model_for(ruler, &ui) }));
        let hosted = Hosted::titled(
            mtm,
            Win::Settings,
            SETTINGS_SIZE,
            Feed::Settings { frame: rx, events: events.clone() },
            |feed| Root::new::<SettingsRoot>(move || SettingsProps { feed }),
        );
        let delegate = WindowDelegate::new(mtm, Win::Settings, events.clone());
        hosted.window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        mac::configure_settings_window(&hosted.window, SETTINGS_MIN);
        // 换了标题栏样式，外框才定下来：到这里再摆
        if let Some(area) = mac::usable_area(&hosted.window) {
            mac::set_window_frame(&hosted.window, settings_frame(area, ruler.settings.settings_size));
        }
        let size = window_size(&hosted.window);
        hosted.window.makeKeyAndOrderFront(None);
        ruler.settings_opened(Some(hosted.window.clone()));
        let grants = ruler.permission_grants();
        self.settings = Some(SettingsWindow { hosted, _delegate: delegate, ui, frame, grants, size });
    }

    /// 打开欢迎窗（已经开着就拿到前面）。
    pub fn open_welcome(&mut self, mtm: MainThreadMarker, ruler: &mut Ruler, events: &UiEvents) {
        let previous = mac::frontmost_other_app();
        mac::activate_self();
        if let Some(open) = &self.welcome {
            open.hosted.window.makeKeyAndOrderFront(None);
            ruler.welcome_opened(None, previous);
            return;
        }
        log::info!("打开欢迎窗；开之前前台是 {:?}", previous.as_ref().and_then(|a| a.localizedName()));
        let ui = WelcomeUi { granted: mac::screen_capture_access(false), asked: false };
        let (frame, rx) =
            watch::channel(Arc::new(WelcomeFrame { lang: i18n::lang(), model: welcome_model(ruler, &ui) }));
        let hosted = Hosted::titled(
            mtm,
            Win::Welcome,
            WELCOME_SIZE,
            Feed::Welcome { frame: rx, events: events.clone() },
            |feed| Root::new::<WelcomeRoot>(move || WelcomeProps { feed }),
        );
        let delegate = WindowDelegate::new(mtm, Win::Welcome, events.clone());
        hosted.window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        mac::configure_welcome_window(&hosted.window);
        hosted.window.makeKeyAndOrderFront(None);
        ruler.welcome_opened(Some(hosted.window.clone()), previous);
        let capture = CaptureStatus::of(ruler);
        let grants = ruler.permission_grants();
        self.welcome = Some(WelcomeWindow { hosted, _delegate: delegate, ui, fitted: false, frame, capture, grants });
    }

    /// 设置窗、欢迎窗发来的操作。
    pub fn handle(&mut self, ruler: &mut Ruler, event: WindowEvent) {
        match event {
            WindowEvent::Settings(action) => self.settings_action(ruler, action),
            WindowEvent::Welcome(action) => self.welcome_action(ruler, action),
            WindowEvent::WelcomeHeight(height) => {
                if let Some(open) = &mut self.welcome {
                    open.fit(height as f64);
                }
            }
            // 开窗时摆位置也会发一次，大小没变就不算用户调过
            WindowEvent::SettingsResized => {
                if let Some(open) = &mut self.settings {
                    let size = window_size(&open.hosted.window);
                    if size != open.size {
                        open.size = size;
                        ruler.settings_resized(size);
                    }
                }
            }
            WindowEvent::WelcomeFocus(key) => {
                if let Some(open) = &mut self.welcome {
                    update_welcome_focus(
                        &mut open.ui,
                        key,
                        |raised| mac::set_welcome_window_raised(&open.hosted.window, raised),
                        || mac::screen_capture_access(false),
                    );
                }
            }
        }
    }

    /// 设置窗里的操作：模型部分交给 `Ruler::settings_action`，窗口层的事（选文件夹、关窗口）在这里做。
    fn settings_action(&mut self, ruler: &mut Ruler, action: SettingsAction) {
        // 窗口已经关了还收到的（关窗时失去焦点）不用管
        let Some(open) = &mut self.settings else { return };
        match ruler.settings_action(&mut open.ui, action) {
            None => {}
            Some(WindowOp::PickExportFolder) => self.pick_folder(ruler),
            // 应用没有主菜单，⌘W 要自己接；和点红点走同一条关窗路径（交还前台）
            Some(WindowOp::Close) => self.close_settings(ruler),
        }
    }

    /// 弹选文件夹框（在设置窗之上，见 `mac::pick_folder`）。
    fn pick_folder(&mut self, ruler: &mut Ruler) {
        // 已经开着一个选文件框（这里的或设计稿的）：再开一个的话，先关的那个会提前把穿透复位
        if self.settings.is_none() || !ruler.begin_picking() {
            return;
        }
        self.folder = Some(mac::pick_folder(crate::tr!("截图存到这里", "Save Captures Here")));
    }

    /// 选文件夹框关了就收尾：结果交给模型。不经过设置窗：框开着时它可能已经关了，
    /// 穿透状态也必须复位。收尾了返回 true。
    pub fn poll_folder(&mut self, ruler: &mut Ruler) -> bool {
        let Some(picked) = &self.folder else { return false };
        let picked = match picked.try_recv() {
            Ok(picked) => picked,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => None,
        };
        self.folder = None;
        ruler.export_folder_picked(picked);
        true
    }

    /// 设置窗关了：前台还在 Onspec 时才还给打开设置前的应用（用户已经切走就不抢回来）。
    fn close_settings(&mut self, ruler: &mut Ruler) {
        let Some(open) = self.settings.take() else { return };
        // 录键录到一半关窗口：快捷键要恢复
        if open.ui.recording.is_some() {
            ruler.suspend_hotkeys(false);
        }
        let previous = ruler.settings_closed();
        let still_mine = mac::frontmost_other_app().is_none();
        log::info!(
            "设置窗口关闭；前台{}",
            match (&previous, still_mine) {
                (Some(app), true) => format!("还给 {:?}", app.localizedName()),
                (Some(_), false) => "已被用户切走，不抢回".into(),
                (None, _) => "不用交还".into(),
            }
        );
        if let Some(app) = previous.filter(|_| still_mine) {
            mac::activate_app(&app);
        }
        open.hosted.close();
    }

    /// 欢迎窗里的操作。模型部分是 `Ruler` 的现成方法；开系统设置、降层级、关窗口在这里做。
    fn welcome_action(&mut self, ruler: &mut Ruler, action: WelcomeAction) {
        let Some(open) = &mut self.welcome else { return };
        match action {
            WelcomeAction::AskPermission => {
                log::info!("欢迎窗：去授权屏幕录制");
                open.ui.asked = true;
                // 「系统设置」是普通层级，不降下来会被这个窗口挡住
                mac::set_welcome_window_raised(&open.hosted.window, false);
                ruler.ask_permission();
            }
            WelcomeAction::Relaunch => {
                log::info!("欢迎窗：重新启动");
                ruler.request_relaunch();
            }
            // 设置窗由模型排的 `Effect::OpenSettings` 打开
            WelcomeAction::ShowAllShortcuts => ruler.open_settings_page(Some(Page::Shortcuts)),
            WelcomeAction::Start => {
                self.close_welcome(ruler);
                ruler.start_using();
            }
            WelcomeAction::Close => self.close_welcome(ruler),
        }
    }

    /// 欢迎窗关了：前台还在 Onspec 时才还给打开前的应用（用户已经切走就不抢回来）。
    fn close_welcome(&mut self, ruler: &mut Ruler) {
        let Some(open) = self.welcome.take() else { return };
        let still_mine = mac::frontmost_other_app().is_none();
        let previous = ruler.welcome_closed(still_mine);
        log::info!("欢迎窗关闭；{}", if previous.is_some() { "交还前台" } else { "不用交还" });
        if let Some(app) = previous {
            mac::activate_app(&app);
        }
        open.hosted.close();
    }

    /// 把设置窗、欢迎窗要画的内容发给它们的引擎（没变的不发）；界面语言变了就换窗口标题。
    pub fn publish(&mut self, ruler: &Ruler) {
        let lang = i18n::lang();
        if self.lang.is_some_and(|l| l != lang) {
            for (open, win) in [
                (self.settings.as_ref().map(|w| &w.hosted), Win::Settings),
                (self.welcome.as_ref().map(|w| &w.hosted), Win::Welcome),
            ] {
                if let Some(hosted) = open {
                    hosted.window.setTitle(&NSString::from_str(win.title()));
                }
            }
        }
        self.lang = Some(lang);
        if let Some(open) = &mut self.settings {
            let grants = ruler.permission_grants();
            if grants != open.grants {
                open.grants = grants;
                open.ui.system.screen_recording = mac::screen_capture_access(false);
            }
            bridge::publish(&open.frame, SettingsFrame { lang, model: settings_model_for(ruler, &open.ui) });
        }
        if let Some(open) = &mut self.welcome {
            let capture = CaptureStatus::of(ruler);
            let grants = ruler.permission_grants();
            if capture != open.capture || grants != open.grants {
                (open.capture, open.grants) = (capture, grants);
                open.ui.granted = mac::screen_capture_access(false);
            }
            bridge::publish(&open.frame, WelcomeFrame { lang, model: welcome_model(ruler, &open.ui) });
        }
    }
}

/// 工具栏所在的显示器被拔掉（或存档里的位置已不在任何屏上）时，挪回主屏顶部居中。
fn keep_toolbar_visible(ruler: &mut Ruler) {
    let main = CGMainDisplayID();
    let frames: Vec<mac::Rect> = mac::active_displays().into_iter().map(mac::display_frame).collect();
    ruler.ensure_toolbar_on_screen(&frames, mac::display_frame(main), mac::top_safe_inset(main) as f64);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlays_use_each_target_scale_in_system_order() {
        // 系统顺序与 ID 排序不同，交换两块屏的倍率也要保持对应关系。
        for (first, second) in [(1.0, 2.0), (2.0, 1.0)] {
            let displays = |id| if id == 9 { first } else { second };
            let targets: Vec<_> = overlay_targets(vec![9, 3], displays).collect();
            assert_eq!(targets, [(9, first), (3, second)]);
        }
    }

    #[test]
    fn welcome_window_fits_its_content_and_stays_on_screen() {
        let rect = |y: f64, h: f64| mac::Rect { x: 100.0, y, w: 460.0, h };
        let area = mac::Rect { x: 0.0, y: 24.0, w: 1280.0, h: 700.0 };
        let now = rect(150.0, 528.0);
        assert_eq!(fitted(now, 628.0, area, true), rect(96.0, 628.0), "中心不动会伸出下面：往上挪");
        assert_eq!(fitted(now, 488.0, area, true), rect(170.0, 488.0), "刚开窗：中心不动");
        assert_eq!(fitted(now, 488.0, area, false), rect(150.0, 488.0), "之后变矮：上沿不动");
        assert_eq!(fitted(now, 694.0, area, false), rect(30.0, 694.0), "变高放不下：往上挪");
        assert_eq!(fitted(now, 900.0, area, false), rect(24.0, 700.0), "比屏还高：占满，里面滚动");
    }

    #[test]
    fn settings_window_opens_centered_at_the_size_the_user_left_it() {
        let rect = |x, y, w, h| mac::Rect { x, y, w, h };
        let area = rect(0.0, 38.0, 1512.0, 944.0);
        assert_eq!(settings_frame(area, None), rect(193.0, 162.0, 1126.0, 696.0), "没调过：默认大小");
        assert!((SETTINGS_SIZE.0 / SETTINGS_SIZE.1 - 1.618).abs() < 0.001, "默认是黄金比例");
        assert_eq!(settings_frame(area, Some((900.0, 600.0))), rect(306.0, 210.0, 900.0, 600.0), "照上次的大小");
        assert_eq!(settings_frame(area, Some((10.0, 10.0))), rect(406.0, 270.0, 700.0, 480.0), "存档写错：不小于最小");
        let small = rect(0.0, 25.0, 1280.0, 600.0);
        assert_eq!(settings_frame(small, None), rect(77.0, 25.0, 1126.0, 600.0), "屏幕矮：占满高度，里面滚动");
        assert_eq!(settings_frame(small, Some((3000.0, 2000.0))), small, "上次在大屏上调的：不伸出屏幕");
    }

    #[test]
    fn titles_follow_the_language() {
        assert_eq!(i18n::with_lang(Lang::Zh, || Win::Settings.title()), "Onspec 设置");
        assert_eq!(i18n::with_lang(Lang::En, || Win::Settings.title()), "Onspec Settings");
        assert_eq!(i18n::with_lang(Lang::En, || Win::Welcome.title()), "Welcome to Onspec");
    }

    #[test]
    fn welcome_lowers_on_blur_and_rechecks_permission_only_on_focus() {
        let mut ui = WelcomeUi { granted: false, asked: true };
        let mut raised = true;
        update_welcome_focus(&mut ui, false, |on| raised = on, || panic!("失焦时不重查授权"));
        assert!(!raised && !ui.granted && ui.asked);
        update_welcome_focus(&mut ui, true, |on| raised = on, || true);
        assert!(raised && ui.granted && ui.asked);
    }

    #[test]
    fn red_button_and_key_changes_become_window_events() {
        assert_eq!(Win::Settings.close_event(), WindowEvent::Settings(SettingsAction::Close));
        assert_eq!(Win::Welcome.close_event(), WindowEvent::Welcome(WelcomeAction::Close));
        assert_eq!(Win::Settings.focus_event(false), WindowEvent::Settings(SettingsAction::Focus(false)));
        assert_eq!(Win::Welcome.focus_event(false), WindowEvent::WelcomeFocus(false));
        assert_eq!(Win::Welcome.focus_event(true), WindowEvent::WelcomeFocus(true));
    }
}
