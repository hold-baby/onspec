//! 晾衣绳的窗口：每块屏一扇，透明、始终穿透，紧贴在覆盖层上面。和覆盖层分开是为了跟手：
//! 覆盖层要在另一个线程上重画整块画布，这里只在屏幕刷新时改图层的位置，由系统合成。
//!
//! 点击仍由覆盖层接（见 `Ruler::sync_click_through`）。

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSBackingStoreType, NSColor, NSPanel, NSView, NSWindow, NSWindowOrderingMode, NSWindowStyleMask};
use objc2_foundation::{NSRect, NSRunLoop, NSRunLoopCommonModes};
use objc2_quartz_core::{CADisplayLink, CALayer};

use super::line_art::rect;
use super::line_view::{LineView, quietly};
use super::mac;
use crate::scene::line::LineFrame;

struct ClockIvars {
    /// 屏幕要刷新了；参数是离上一次过了多少秒。
    beat: fn(f32),
    last: Cell<Option<f64>>,
}

define_class!(
    // SAFETY：NSObject 没有子类化要求；Clock 没有实现 Drop。
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OnspecLineClock"]
    #[ivars = ClockIvars]
    struct Clock;

    unsafe impl NSObjectProtocol for Clock {}

    impl Clock {
        #[unsafe(method(beat:))]
        fn beat(&self, link: &CADisplayLink) {
            // 按这一帧真正上屏的时刻算，回调早一点晚一点都不影响步子
            let (now, ivars) = (link.targetTimestamp(), self.ivars());
            let dt = ivars.last.replace(Some(now)).map_or(link.duration(), |last| now - last);
            (ivars.beat)(dt as f32);
        }
    }
);

impl Clock {
    fn new(mtm: MainThreadMarker, beat: fn(f32)) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ClockIvars { beat, last: Cell::new(None) });
        // SAFETY：NSObject 的 init。
        unsafe { msg_send![super(this), init] }
    }
}

pub struct LineWindow {
    window: Retained<NSWindow>,
    view: LineView,
    link: Retained<CADisplayLink>,
    clock: Retained<Clock>,
}

impl LineWindow {
    /// 铺满 `frame`（这块屏，全局逻辑点），叠在 `overlay` 上面。开着就一直在屏幕上：截图要按窗口编号排除它，
    /// 没显示出来的窗口系统不认。没有东西时整扇都是透明的。
    pub fn open(mtm: MainThreadMarker, frame: mac::Rect, density: f64, overlay: &NSWindow, beat: fn(f32)) -> Self {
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
        // SAFETY：窗口由这里持有，关掉时不让 AppKit 再释放一次。
        unsafe { window.setReleasedWhenClosed(false) };
        mac::configure_overlay(&window, frame);

        // 图层树全归自己管（先给图层再开），AppKit 不会改里面的东西
        let content = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, frame.w, frame.h));
        let (host, root) = (CALayer::new(), CALayer::new());
        quietly(|| {
            root.setFrame(rect(0.0, 0.0, frame.w, frame.h));
            host.addSublayer(&root);
        });
        content.setLayer(Some(&host));
        content.setWantsLayer(true);
        window.setContentView(Some(&content));

        let clock = Clock::new(mtm, beat);
        // SAFETY：`beat:` 就是上面定义的方法，参数是 CADisplayLink。
        let link = unsafe { content.displayLinkWithTarget_selector(&clock, sel!(beat:)) };
        link.setPaused(true);
        // SAFETY：主 run loop、common modes 都是系统常量；菜单展开、拖动窗口时照样走。
        unsafe { link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes) };

        let this = Self { window, view: LineView::new(root, frame, density), link, clock };
        this.raise(overlay);
        this
    }

    pub fn window(&self) -> &Retained<NSWindow> {
        &self.window
    }

    pub fn draw(&mut self, frame: &LineFrame) {
        self.view.render(frame);
    }

    /// 要不要跟着这块屏的刷新走；停着时不耗电。
    pub fn run(&self, on: bool) {
        if self.link.isPaused() == on {
            // 停过一段再走：不能把停着的时间也算成一步
            self.clock.ivars().last.set(None);
            self.link.setPaused(!on);
        }
    }

    /// 放回覆盖层上面一层：点一下覆盖层，系统会把它提到同层级的最前面。不盖住更前面的东西（菜单）。
    pub fn raise(&self, overlay: &NSWindow) {
        self.window.orderWindow_relativeTo(NSWindowOrderingMode::Above, overlay.windowNumber());
    }

    pub fn close(self) {
        // 时钟握着回调对象，不停掉的话窗口关了还在走
        self.link.invalidate();
        self.window.orderOut(None);
        self.window.close();
    }
}
