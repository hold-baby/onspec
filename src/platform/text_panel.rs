//! 识别文字的结果框：深色面板，和截图工具条、欢迎窗一套颜色。上面一条是图标、标题和 ✕，中间是可以改的文字，
//! 下面是行数、字数和主按钮。大小按文字来：一行字是一个小框，长文到了上限就在里面滚动，也可以拖边调大小。
//!
//! 文字区用原生 NSTextView：输入法、撤销、选择都现成（NSH 只开了核心部分，没有多行输入框）。
//! 和 `mac::prompt_text` 一样跑模态循环，约束也一样：不能在界面回调借用 Ruler 时调。

use std::cell::{Cell, OnceCell};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSApplication,
    NSAttributedStringNSStringDrawing, NSAutoresizingMaskOptions, NSBackingStoreType, NSBezierPath, NSButton,
    NSButtonType, NSCellImagePosition, NSColor, NSEvent, NSEventModifierFlags, NSFont, NSFontAttributeName,
    NSFontWeightMedium, NSFontWeightRegular, NSFontWeightSemibold, NSForegroundColorAttributeName, NSImage,
    NSImageView, NSLineBreakMode, NSMutableParagraphStyle, NSPanel, NSParagraphStyleAttributeName, NSResponder,
    NSScrollView, NSScrollerStyle, NSStringDrawingOptions, NSStringNSExtendedStringDrawing, NSTextDelegate,
    NSTextField, NSTextView, NSTextViewDelegate, NSTitlebarSeparatorStyle, NSTrackingArea, NSTrackingAreaOptions,
    NSView, NSWindow, NSWindowAnimationBehavior, NSWindowButton, NSWindowStyleMask, NSWindowTitleVisibility,
    NSWorkspace,
};
use objc2_foundation::{
    NSAttributedString, NSAttributedStringKey, NSData, NSDictionary, NSMutableAttributedString, NSNotification,
    NSPoint, NSRange, NSRect, NSSize, NSString, ns_string,
};

use crate::platform::mac::{self, Rect};
use crate::ui::icons;
use crate::ui::kit::{ACTIVE, BG, DIM, FILL, TEXT};

/// 左右边距：图标、文字、行数和主按钮都对齐到它。
const MARGIN: f64 = 18.0;
const HEADER_H: f64 = 46.0;
const FOOTER_H: f64 = 54.0;
/// 文字和上下两条线之间的留白。
const TEXT_PAD: f64 = 14.0;
const FONT: f64 = 14.0;
/// 行与行之间多留的。
const LEADING: f64 = 6.0;
/// 文字区的宽、高范围（逻辑点）。最窄也放得下标题和说明。
const TEXT_W: (f64, f64) = (344.0, 560.0);
const TEXT_H: (f64, f64) = (24.0, 380.0);
/// 上下两条线。
const HAIRLINE: u32 = 0xFFFFFF14;
const CLOSE: f64 = 26.0;
const BUTTON_H: f64 = 30.0;

/// 按文字排出来的大小定窗口内容的大小：夹在范围里，不超过屏幕的七成高。
fn content_size(text: (f64, f64), screen_h: f64) -> (f64, f64) {
    let chrome = HEADER_H + FOOTER_H + 2.0 * TEXT_PAD;
    let most = TEXT_H.1.min(screen_h * 0.7 - chrome).max(TEXT_H.0);
    let w = text.0.ceil().clamp(TEXT_W.0, TEXT_W.1) + 2.0 * MARGIN;
    (w, text.1.ceil().clamp(TEXT_H.0, most) + chrome)
}

/// 左下角的行数、字数：空行、空白不算。
fn summary(text: &str) -> String {
    let lines = text.lines().filter(|l| !l.trim().is_empty()).count();
    let chars = text.chars().filter(|c| !c.is_whitespace()).count();
    let (l, c) = (if lines == 1 { "" } else { "s" }, if chars == 1 { "" } else { "s" });
    crate::trf!("{lines} 行 · {chars} 字", "{lines} line{l} · {chars} character{c}")
}

define_class!(
    // SAFETY: NSScrollView 子类只固定了滚动条样式；没有实现 Drop。
    #[unsafe(super(NSScrollView, NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OnspecTextPanelScroll"]
    struct Scroll;

    impl Scroll {
        /// 接着鼠标时，系统会在窗口开出来之后把滚动条换成常驻的宽样式，占掉文字的宽度：
        /// 刚好放得下的一行会折行。不管系统给什么，都用浮在文字上的那种。
        #[unsafe(method(setScrollerStyle:))]
        fn set_scroller_style(&self, _: NSScrollerStyle) {
            // SAFETY: 父类的同名方法
            unsafe { msg_send![super(self), setScrollerStyle: NSScrollerStyle::Overlay] }
        }
    }
);

struct ButtonIvars {
    /// 底色 0xRRGGBBAA：平时、悬停。
    rest: u32,
    hover: u32,
    radius: f64,
    over: Cell<bool>,
}

define_class!(
    // SAFETY: NSButton 子类只多画一层圆角底、记悬停；没有实现 Drop。
    #[unsafe(super(NSButton, objc2_app_kit::NSControl, NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OnspecTextPanelButton"]
    #[ivars = ButtonIvars]
    struct FlatButton;

    impl FlatButton {
        #[unsafe(method(drawRect:))]
        fn draw(&self, dirty: NSRect) {
            let ivars = self.ivars();
            let pressed = self.isHighlighted();
            let color = if ivars.over.get() || pressed { ivars.hover } else { ivars.rest };
            let fade = if !self.isEnabled() {
                0.4
            } else if pressed {
                0.75
            } else {
                1.0
            };
            rgba(color, fade).setFill();
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(self.bounds(), ivars.radius, ivars.radius).fill();
            // SAFETY: 父类的同名方法
            unsafe { msg_send![super(self), drawRect: dirty] }
        }

        #[unsafe(method(mouseEntered:))]
        fn entered(&self, _: &NSEvent) {
            self.set_over(true);
        }

        #[unsafe(method(mouseExited:))]
        fn exited(&self, _: &NSEvent) {
            self.set_over(false);
        }

        /// 顶上那条能拖窗口，按钮上不能。
        #[unsafe(method(mouseDownCanMoveWindow))]
        fn moves_window(&self) -> bool {
            false
        }
    }
);

impl FlatButton {
    fn new(mtm: MainThreadMarker, frame: NSRect, rest: u32, hover: u32, radius: f64) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ButtonIvars { rest, hover, radius, over: Cell::new(false) });
        // SAFETY: NSView 的指定初始化方法
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        this.setButtonType(NSButtonType::MomentaryChange);
        this.setBordered(false);
        let options = NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::ActiveAlways
            | NSTrackingAreaOptions::InVisibleRect;
        // SAFETY: 接收者就是按钮自己，区域随它一起释放
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                options,
                Some(&this),
                None,
            )
        };
        this.addTrackingArea(&area);
        this
    }

    fn redraw(&self) {
        let view: &NSView = self;
        view.setNeedsDisplay(true);
    }

    fn set_over(&self, over: bool) {
        self.ivars().over.set(over);
        self.redraw();
    }
}

#[derive(Default)]
struct Ivars {
    /// 改了字要跟着变的：行数字数、主按钮。
    parts: OnceCell<(Retained<NSTextField>, Retained<FlatButton>)>,
    copied: Cell<bool>,
}

define_class!(
    // SAFETY: NSObject 没有子类化要求；PanelDelegate 没有实现 Drop。
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OnspecTextPanelDelegate"]
    #[ivars = Ivars]
    struct PanelDelegate;

    unsafe impl NSObjectProtocol for PanelDelegate {}

    impl PanelDelegate {
        #[unsafe(method(copyAll:))]
        fn copy_all(&self, _: Option<&AnyObject>) {
            self.ivars().copied.set(true);
            stop(self.mtm());
        }

        #[unsafe(method(dismiss:))]
        fn dismiss(&self, _: Option<&AnyObject>) {
            stop(self.mtm());
        }
    }

    unsafe impl NSTextDelegate for PanelDelegate {
        #[unsafe(method(textDidChange:))]
        fn text_did_change(&self, note: &NSNotification) {
            if let Some(view) = note.object().and_then(|o| o.downcast::<NSTextView>().ok()) {
                self.refresh(&view.string().to_string());
            }
        }
    }

    unsafe impl NSTextViewDelegate for PanelDelegate {
        /// Esc 关框。输入法组字时的 Esc 归输入法，不会走到这里。
        #[unsafe(method(textView:doCommandBySelector:))]
        unsafe fn do_command(&self, _: &NSTextView, command: Sel) -> Bool {
            let esc = command == sel!(cancelOperation:);
            if esc {
                stop(self.mtm());
            }
            Bool::new(esc)
        }
    }
);

impl PanelDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars::default());
        // SAFETY: NSObject 的 init。
        unsafe { msg_send![super(this), init] }
    }

    fn refresh(&self, text: &str) {
        if let Some((count, copy)) = self.ivars().parts.get() {
            count.setStringValue(&NSString::from_str(&summary(text)));
            // 删空了就没什么可复制的，免得把剪贴板清掉
            copy.setEnabled(!text.trim().is_empty());
            copy.redraw();
        }
    }
}

fn stop(mtm: MainThreadMarker) {
    NSApplication::sharedApplication(mtm).stopModal();
}

define_class!(
    // SAFETY: NSPanel 子类只接了 Esc；没有实现 Drop。
    #[unsafe(super(NSPanel, NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OnspecTextPanel"]
    struct Panel;

    impl Panel {
        /// 焦点不在文字里时（按 Tab 走到了按钮上）的 Esc。
        #[unsafe(method(cancelOperation:))]
        fn cancel(&self, _: Option<&AnyObject>) {
            stop(self.mtm());
        }
    }
);

/// 弹出结果框，等用户按主按钮或关掉。按主按钮返回改过的文字，✕ / Esc / ⌘W 返回 None。
/// `on` 是用户正在用的那块屏（全局坐标），没有就用主屏。
pub fn run(title: &str, info: &str, text: &str, action: &str, close: &str, on: Option<Rect>) -> Option<String> {
    let mtm = MainThreadMarker::new()?;
    let previous = NSWorkspace::sharedWorkspace().frontmostApplication();
    mac::activate_self();

    let screen = on.unwrap_or_else(mac::main_display_frame);
    let (w, h) = content_size(measure(text), screen.h);
    let panel = panel(mtm, title, (w, h));
    let delegate = PanelDelegate::new(mtm);
    let root = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, w, h));
    panel.setContentView(Some(&root));

    header(mtm, &root, &delegate, (title, info, close));
    let editor = editor(mtm, &root, text);
    footer(mtm, &root, &delegate, action);
    delegate.refresh(text);
    // SAFETY: 代理是弱引用，下面的模态循环结束前 `delegate` 一直活着
    editor.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

    panel.setInitialFirstResponder(Some(&editor));
    let outer = panel.frame().size;
    let at = mac::dialog_origin(screen, (outer.width, outer.height));
    mac::set_window_frame(&panel, Rect { x: at.0, y: at.1, w: outer.width, h: outer.height });
    panel.setLevel(mac::DIALOG_LEVEL);
    panel.makeKeyAndOrderFront(None);
    // 位置已经摆好，只要它看着层级
    let raise = mac::raise_once_modal(None);
    NSApplication::sharedApplication(mtm).runModalForWindow(&panel);
    raise.invalidate();
    panel.orderOut(None);
    let out = delegate.ivars().copied.get().then(|| editor.string().to_string());
    editor.setDelegate(None);
    mac::hand_front_back(previous);
    out
}

/// 窗口本身：有标题栏的样式才有系统的圆角、影子和拖边调大小，标题栏藏起来，内容铺满。
fn panel(mtm: MainThreadMarker, title: &str, (w, h): (f64, f64)) -> Retained<Panel> {
    let mask = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Resizable
        | NSWindowStyleMask::FullSizeContentView;
    let this = Panel::alloc(mtm).set_ivars(());
    // SAFETY: NSWindow 的指定初始化方法，参数类型和它的声明一致
    let panel: Retained<Panel> = unsafe {
        msg_send![super(this), initWithContentRect: rect(0.0, 0.0, w, h), styleMask: mask, backing: NSBackingStoreType::Buffered, defer: false]
    };
    // SAFETY: 手里拿着 Retained，关窗时不能再让 AppKit 释放一次
    unsafe { panel.setReleasedWhenClosed(false) };
    // 藏起来的标题照样读给旁白听
    panel.setTitle(&NSString::from_str(title));
    panel.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    panel.setTitlebarAppearsTransparent(true);
    panel.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
    for button in [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton] {
        if let Some(button) = panel.standardWindowButton(button) {
            button.setHidden(true);
        }
    }
    // 和其他窗口一样固定深色：滚动条、选中的底色跟着走
    // SAFETY: AppKit 导出的常量
    panel.setAppearance(NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref());
    panel.setBackgroundColor(Some(&rgb(BG)));
    panel.setMovableByWindowBackground(true);
    panel.setHidesOnDeactivate(false);
    panel.setAnimationBehavior(NSWindowAnimationBehavior::AlertPanel);
    let (min_w, min_h) = content_size((0.0, 0.0), f64::INFINITY);
    panel.setContentMinSize(NSSize::new(min_w, min_h));
    panel
}

/// 顶上一条：图标、标题、说明，右边 ✕。
fn header(mtm: MainThreadMarker, root: &NSView, target: &PanelDelegate, (title, info, close): (&str, &str, &str)) {
    let NSSize { width: w, height: h } = root.frame().size;
    let mid = h - HEADER_H / 2.0;
    let top = NSAutoresizingMaskOptions::ViewMinYMargin;

    let icon = NSImageView::initWithFrame(NSImageView::alloc(mtm), rect(MARGIN, mid - 8.0, 16.0, 16.0));
    icon.setImage(image("scan-text", 16.0).as_deref());
    icon.setContentTintColor(Some(&rgb(ACTIVE)));
    icon.setAutoresizingMask(top);
    root.addSubview(&icon);

    // SAFETY: AppKit 导出的常量
    let (semibold, regular) = unsafe { (NSFontWeightSemibold, NSFontWeightRegular) };
    let title = label(mtm, title, 13.0, semibold, TEXT);
    let size = title.frame().size;
    let x = MARGIN + 16.0 + 8.0;
    title.setFrameOrigin(NSPoint::new(x, (mid - size.height / 2.0).round()));
    title.setAutoresizingMask(top);
    root.addSubview(&title);

    let info = label(mtm, info, 12.0, regular, DIM);
    let left = x + size.width + 6.0;
    let room = w - MARGIN - CLOSE - left;
    let size = info.frame().size;
    info.setFrame(rect(left, (mid - size.height / 2.0).round(), size.width.min(room), size.height));
    info.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    info.setAutoresizingMask(top);
    root.addSubview(&info);

    // ✕ 的底只在悬停时出现，所以按笔画而不是按底来对齐右边距
    let at = rect(w - MARGIN - CLOSE + 6.0, mid - CLOSE / 2.0, CLOSE, CLOSE);
    let x = FlatButton::new(mtm, at, 0, FILL, 7.0);
    x.setImage(image("x", 14.0).as_deref());
    x.setImagePosition(NSCellImagePosition::ImageOnly);
    x.setContentTintColor(Some(&rgb(DIM)));
    x.setToolTip(Some(&NSString::from_str(&format!("{close}  Esc"))));
    // SAFETY: 标准的无障碍属性
    unsafe {
        let _: () = msg_send![&x, setAccessibilityLabel: &*NSString::from_str(close)];
    }
    x.setKeyEquivalent(ns_string!("w"));
    x.setKeyEquivalentModifierMask(NSEventModifierFlags::Command);
    act(&x, target, sel!(dismiss:));
    x.setAutoresizingMask(top | NSAutoresizingMaskOptions::ViewMinXMargin);
    root.addSubview(&x);

    root.addSubview(&hairline(mtm, w, h - HEADER_H, top));
}

/// 中间的文字：没有边框，直接写在面板上，左边和图标对齐。
fn editor(mtm: MainThreadMarker, root: &NSView, text: &str) -> Retained<NSTextView> {
    let NSSize { width: w, height: h } = root.frame().size;
    let frame = rect(0.0, FOOTER_H, w, h - HEADER_H - FOOTER_H);
    let both = NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable;
    let this = Scroll::alloc(mtm).set_ivars(());
    // SAFETY: NSView 的指定初始化方法
    let scroll: Retained<Scroll> = unsafe { msg_send![super(this), initWithFrame: frame] };
    scroll.setScrollerStyle(NSScrollerStyle::Overlay);
    scroll.setAutoresizingMask(both);
    scroll.setDrawsBackground(false);
    scroll.setHasVerticalScroller(true);
    scroll.setAutohidesScrollers(true);
    // 内容铺到标题栏下面时系统会自己加内边距
    scroll.setAutomaticallyAdjustsContentInsets(false);

    let view = NSTextView::initWithFrame(NSTextView::alloc(mtm), rect(0.0, 0.0, w, frame.size.height));
    view.setMinSize(NSSize::new(0.0, frame.size.height));
    view.setMaxSize(NSSize::new(f64::MAX, f64::MAX));
    view.setVerticallyResizable(true);
    view.setHorizontallyResizable(false);
    view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    view.setTextContainerInset(NSSize::new(MARGIN, TEXT_PAD));
    // SAFETY: 文本容器由文本视图持有，这里只在它活着时用
    if let Some(container) = unsafe { view.textContainer() } {
        container.setLineFragmentPadding(0.0);
        container.setWidthTracksTextView(true);
    }
    view.setDrawsBackground(false);
    view.setRichText(false);
    view.setAllowsUndo(true);
    // 识别出来什么就是什么：不改引号、破折号，不画拼写错误的红线
    view.setAutomaticQuoteSubstitutionEnabled(false);
    view.setAutomaticDashSubstitutionEnabled(false);
    view.setAutomaticTextReplacementEnabled(false);
    view.setAutomaticSpellingCorrectionEnabled(false);
    view.setContinuousSpellCheckingEnabled(false);
    view.setInsertionPointColor(Some(&rgb(ACTIVE)));
    let look = text_look();
    // SAFETY: 属性名和值的类型对得上（见 text_look）
    unsafe {
        view.setTypingAttributes(&look);
        if let Some(storage) = view.textStorage() {
            storage.setAttributedString(&NSAttributedString::new_with_attributes(&NSString::from_str(text), &look));
        }
    }
    view.setSelectedRange(NSRange::new(0, 0));
    scroll.setDocumentView(Some(&view));
    root.addSubview(&scroll);
    view
}

/// 下面一条：左边行数、字数，右边主按钮（⌘Return）。
fn footer(mtm: MainThreadMarker, root: &NSView, target: &PanelDelegate, action: &str) {
    let w = root.frame().size.width;
    root.addSubview(&hairline(mtm, w, FOOTER_H - 1.0, NSAutoresizingMaskOptions::empty()));

    // SAFETY: AppKit 导出的常量
    let (medium, regular) = unsafe { (NSFontWeightMedium, NSFontWeightRegular) };
    let caption = NSMutableAttributedString::new();
    caption.appendAttributedString(&run_of(action, 13.0, medium, rgba(0xFFFFFFFF, 1.0)));
    caption.appendAttributedString(&run_of("  ⌘↩", 12.0, regular, rgba(0xFFFFFFFF, 0.7)));
    let bw = caption.size().width.ceil() + 28.0;
    let copy = FlatButton::new(
        mtm,
        rect(w - MARGIN - bw, (FOOTER_H - 1.0 - BUTTON_H) / 2.0, bw, BUTTON_H),
        ACTIVE << 8 | 0xFF,
        0x2F98FFFF,
        8.0,
    );
    copy.setAttributedTitle(&caption);
    // SAFETY: 标准的无障碍属性；不念出键帽
    unsafe {
        let _: () = msg_send![&copy, setAccessibilityLabel: &*NSString::from_str(action)];
    }
    copy.setKeyEquivalent(ns_string!("\r"));
    copy.setKeyEquivalentModifierMask(NSEventModifierFlags::Command);
    act(&copy, target, sel!(copyAll:));
    copy.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
    root.addSubview(&copy);

    let count = label(mtm, "0", 12.0, regular, DIM);
    let line = count.frame().size.height;
    let room = w - 2.0 * MARGIN - bw - 12.0;
    // 标签自己在左边留 2pt，往左挪回来和文字对齐
    count.setFrame(rect(MARGIN - 2.0, ((FOOTER_H - 1.0 - line) / 2.0).round(), room, line));
    count.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    root.addSubview(&count);
    // 只装一次，不会失败
    let _ = target.ivars().parts.set((count, copy));
}

fn act(button: &FlatButton, target: &PanelDelegate, action: Sel) {
    // SAFETY: 按钮不持有接收者；`run` 里 delegate 活到模态循环结束，动作方法的签名是 (id) -> void
    unsafe {
        button.setTarget(Some(target));
        button.setAction(Some(action));
    }
}

/// 一条 1pt 的横线，跟着窗口变宽。
fn hairline(mtm: MainThreadMarker, w: f64, y: f64, stick: NSAutoresizingMaskOptions) -> Retained<NSView> {
    let line = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, y, w, 1.0));
    line.setWantsLayer(true);
    if let Some(layer) = line.layer() {
        layer.setBackgroundColor(Some(&rgba(HAIRLINE, 1.0).CGColor()));
    }
    line.setAutoresizingMask(stick | NSAutoresizingMaskOptions::ViewWidthSizable);
    line
}

fn label(mtm: MainThreadMarker, text: &str, size: f64, weight: f64, color: u32) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    label.setFont(Some(&NSFont::systemFontOfSize_weight(size, weight)));
    label.setTextColor(Some(&rgb(color)));
    label.sizeToFit();
    label
}

/// 内嵌的 Lucide 图标，做成跟着着色的模板图。
fn image(name: &str, size: f64) -> Option<Retained<NSImage>> {
    let image = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(icons::svg(name)?.as_bytes()))?;
    image.setSize(NSSize::new(size, size));
    image.setTemplate(true);
    Some(image)
}

type Look = NSDictionary<NSAttributedStringKey, AnyObject>;

/// 文字区的样子：字体、颜色、行距。
fn text_look() -> Retained<Look> {
    let style = NSMutableParagraphStyle::new();
    style.setLineSpacing(LEADING);
    let (font, color) = (NSFont::systemFontOfSize(FONT), rgb(TEXT));
    // SAFETY: AppKit 导出的常量
    let keys = unsafe { [NSFontAttributeName, NSForegroundColorAttributeName, NSParagraphStyleAttributeName] };
    let values: [&AnyObject; 3] = [&font, &color, &style];
    NSDictionary::from_slices(&keys, &values)
}

/// 文字按最宽的文字区折行后占多大。
fn measure(text: &str) -> (f64, f64) {
    let room = NSSize::new(TEXT_W.1, f64::MAX);
    let options = NSStringDrawingOptions::UsesLineFragmentOrigin | NSStringDrawingOptions::UsesFontLeading;
    // SAFETY: 属性名和值的类型对得上（见 text_look）
    let size = unsafe {
        NSString::from_str(text).boundingRectWithSize_options_attributes_context(
            room,
            options,
            Some(&text_look()),
            None,
        )
    }
    .size;
    (size.width, size.height)
}

fn run_of(text: &str, size: f64, weight: f64, color: Retained<NSColor>) -> Retained<NSAttributedString> {
    let font = NSFont::systemFontOfSize_weight(size, weight);
    // SAFETY: AppKit 导出的常量
    let keys = unsafe { [NSFontAttributeName, NSForegroundColorAttributeName] };
    let values: [&AnyObject; 2] = [&font, &color];
    // SAFETY: 属性名和值的类型对得上
    unsafe {
        NSAttributedString::new_with_attributes(&NSString::from_str(text), &NSDictionary::from_slices(&keys, &values))
    }
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

/// 0xRRGGBB。
fn rgb(color: u32) -> Retained<NSColor> {
    rgba(color << 8 | 0xFF, 1.0)
}

/// 0xRRGGBBAA，再乘一个不透明度。
fn rgba(color: u32, fade: f64) -> Retained<NSColor> {
    let [r, g, b, a] = color.to_be_bytes().map(|c| f64::from(c) / 255.0);
    NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a * fade)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Lang, with_lang};

    #[test]
    fn panel_grows_with_the_text_up_to_a_limit() {
        let chrome = HEADER_H + FOOTER_H + 2.0 * TEXT_PAD;
        // 一行短字：最小的框
        assert_eq!(content_size((60.0, 17.0), 900.0), (TEXT_W.0 + 2.0 * MARGIN, TEXT_H.0 + chrome));
        // 中等：正好包住文字
        assert_eq!(content_size((420.3, 200.2), 900.0), (421.0 + 2.0 * MARGIN, 201.0 + chrome));
        // 长文：到上限，里面滚动
        assert_eq!(content_size((9000.0, 9000.0), 900.0), (TEXT_W.1 + 2.0 * MARGIN, TEXT_H.1 + chrome));
        // 矮屏：不超过屏高的七成
        assert_eq!(content_size((500.0, 9000.0), 600.0).1, 420.0);
    }

    #[test]
    fn summary_counts_what_is_visible() {
        assert_eq!(summary("你好 世界\n\n  \nabc"), "2 行 · 7 字");
        assert_eq!(summary(""), "0 行 · 0 字");
        with_lang(Lang::En, || {
            assert_eq!(summary("a"), "1 line · 1 character");
            assert_eq!(summary("ab\ncd"), "2 lines · 4 characters");
        });
    }

    #[test]
    fn header_icons_are_embedded() {
        assert!(icons::svg("scan-text").is_some() && icons::svg("x").is_some());
    }
}
