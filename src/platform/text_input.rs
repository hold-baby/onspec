//! 文字标注的就地输入条：在单击处开一个无边框小面板，字号、颜色、衬底和确认后的标注一样，
//! 看起来就是直接在屏幕上打字。不跑模态循环：层级不会被系统重设（见 `mac::prompt_text`），tick 照常跑。
//!
//! 覆盖层是不激活面板拿不到键盘，这里和 `mac::prompt_text` 一样先把 Onspec 提到前台（中文输入法要这样才稳），
//! 结束后把前台还给原来的应用。Return 确认、Esc 取消、输入条失去焦点（点到了别处）也算确认。

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSBackingStoreType, NSBox, NSBoxType, NSColor, NSControl, NSControlTextEditingDelegate, NSFocusRingType, NSFont,
    NSFontWeightMedium, NSLineBreakMode, NSPanel, NSResponder, NSRunningApplication, NSTextField, NSTextFieldDelegate,
    NSTextView, NSTitlePosition, NSView, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{NSNotification, NSPoint, NSRect, NSSize, NSString};

use crate::platform::mac::{self, Rect};

/// 文字框的左右内边距，和 `scene::annotate` 里文字的 px(6) 一致。
const PAD: f64 = 6.0;
/// NSTextField 的单元格在左右各留 2pt 才开始画字：输入框往左挪这么多，字和确认后的标注对齐。
const CELL_INSET: f64 = 2.0;
/// 还没输入时的最小文字宽度：放得下占位文字。
const MIN_TEXT_W: f64 = 72.0;
/// 文字末尾给光标留的地方：没有它光标会压在右边框上。确认后的文字框不含这一截。
const CARET: f64 = 4.0;
/// 编辑中的边框色（系统蓝），一眼看出这是输入框而不是已经放好的文字。
const EDITING_BORDER: u32 = 0x0A84FF;

/// 输入条的外观：和确认后的文字标注一样。
#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub size: f32,
    /// 文字颜色 0xRRGGBB。
    pub color: u32,
    /// 衬底颜色 0xRRGGBBAA。
    pub backdrop: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Commit(String),
    Cancel,
}

#[derive(Clone, Copy, PartialEq)]
enum Key {
    Return,
    Escape,
}

#[derive(Default)]
struct Ivars {
    key: Cell<Option<Key>>,
    changed: Cell<bool>,
}

define_class!(
    // SAFETY: NSPanel 子类只改了能不能成为键盘窗口；没有实现 Drop。
    #[unsafe(super(NSPanel, NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OnspecTextInputPanel"]
    struct InputPanel;

    impl InputPanel {
        /// 无边框窗口默认不能成为键盘窗口，不改就打不了字。
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }
    }
);

define_class!(
    // SAFETY: NSObject 没有子类化要求；FieldDelegate 没有实现 Drop。
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OnspecTextInputDelegate"]
    #[ivars = Ivars]
    struct FieldDelegate;

    unsafe impl NSObjectProtocol for FieldDelegate {}

    unsafe impl NSControlTextEditingDelegate for FieldDelegate {
        #[unsafe(method(controlTextDidChange:))]
        fn text_did_change(&self, _obj: &NSNotification) {
            self.ivars().changed.set(true);
        }

        /// Return / Esc 先到这里。输入法组字时的 Return 是上屏，不会走到这里。
        #[unsafe(method(control:textView:doCommandBySelector:))]
        unsafe fn do_command(&self, _control: &NSControl, _view: &NSTextView, command: Sel) -> Bool {
            let key = if command == sel!(insertNewline:)
                || command == sel!(insertNewlineIgnoringFieldEditor:)
                || command == sel!(insertTab:)
            {
                Key::Return
            } else if command == sel!(cancelOperation:) {
                Key::Escape
            } else {
                return Bool::NO;
            };
            self.ivars().key.set(Some(key));
            Bool::YES
        }
    }

    unsafe impl NSTextFieldDelegate for FieldDelegate {}
);

impl FieldDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars::default());
        unsafe { msg_send![super(this), init] }
    }
}

pub struct TextInput {
    panel: Retained<InputPanel>,
    field: Retained<NSTextField>,
    delegate: Retained<FieldDelegate>,
    /// 文字框左上角（全局坐标）。
    at: (f64, f64),
    style: Style,
    previous: Option<Retained<NSRunningApplication>>,
    /// 已经拿到过键盘焦点：之后丢了焦点才算点到了别处。
    was_key: bool,
}

impl TextInput {
    /// 在全局坐标 `at`（文字框左上角）打开输入条，预填 `text` 并全选。不在主线程时返回 None。
    pub fn open(at: (f64, f64), text: &str, placeholder: &str, style: Style) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let previous = NSWorkspace::sharedWorkspace().frontmostApplication();
        let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(MIN_TEXT_W + 2.0 * PAD, line_height(style)));
        let mask = NSWindowStyleMask::Borderless;
        let this = InputPanel::alloc(mtm).set_ivars(());
        // SAFETY: NSWindow 的指定初始化方法，参数类型和它的声明一致
        let panel: Retained<InputPanel> = unsafe {
            msg_send![super(this), initWithContentRect: rect, styleMask: mask, backing: NSBackingStoreType::Buffered, defer: false]
        };
        // 手里拿着 Retained，关窗时不能再让 AppKit 释放一次
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(true);
        panel.setHidesOnDeactivate(false);
        panel.setLevel(mac::DIALOG_LEVEL);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );

        let backdrop = NSBox::new(mtm);
        backdrop.setBoxType(NSBoxType::Custom);
        backdrop.setTitlePosition(NSTitlePosition::NoTitle);
        backdrop.setContentViewMargins(NSSize::new(0.0, 0.0));
        backdrop.setCornerRadius(4.0);
        backdrop.setBorderWidth(1.0);
        backdrop.setBorderColor(&ns_color(EDITING_BORDER, 1.0));
        let (rgb, alpha) = (style.backdrop >> 8, f64::from(style.backdrop & 0xFF) / 255.0);
        backdrop.setFillColor(&ns_color(rgb, alpha));
        panel.setContentView(Some(&backdrop));

        let field = NSTextField::new(mtm);
        field.setBezeled(false);
        field.setBordered(false);
        field.setDrawsBackground(false);
        field.setEditable(true);
        field.setSelectable(true);
        field.setFocusRingType(NSFocusRingType::None);
        field.setUsesSingleLineMode(true);
        field.setLineBreakMode(NSLineBreakMode::ByClipping);
        if let Some(cell) = field.cell() {
            cell.setScrollable(true);
        }
        // SAFETY: AppKit 导出的常量
        let font = NSFont::systemFontOfSize_weight(f64::from(style.size), unsafe { NSFontWeightMedium });
        field.setFont(Some(&font));
        field.setTextColor(Some(&ns_color(style.color, 1.0)));
        field.setPlaceholderString(Some(&NSString::from_str(placeholder)));
        field.setStringValue(&NSString::from_str(text));
        let delegate = FieldDelegate::new(mtm);
        // SAFETY: 代理是弱引用，`TextInput` 持有它直到关掉输入条
        unsafe { field.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
        let view: &NSView = &field;
        backdrop.addSubview(view);

        let input = Self { panel, field, delegate, at, style, previous, was_key: false };
        input.relayout();
        crate::platform::mac::activate_self();
        input.panel.makeKeyAndOrderFront(None);
        unsafe { input.field.selectText(None) };
        Some(input)
    }

    /// 每个 tick 调：按了 Return / Esc，或者输入条丢了键盘焦点（点到了别处）时返回结果。
    pub fn poll(&mut self) -> Option<Outcome> {
        if self.delegate.ivars().changed.replace(false) {
            self.relayout();
        }
        match self.delegate.ivars().key.take() {
            Some(Key::Return) => return Some(Outcome::Commit(self.text())),
            Some(Key::Escape) => return Some(Outcome::Cancel),
            None => {}
        }
        let key = self.panel.isKeyWindow();
        if key {
            self.was_key = true;
        }
        (self.was_key && !key).then(|| Outcome::Commit(self.text()))
    }

    pub fn text(&self) -> String {
        self.field.stringValue().to_string()
    }

    /// 关掉输入条，把前台还给打开前的应用（用户已经切走了就不抢回来）。
    pub fn close(self) {
        self.panel.orderOut(None);
        mac::hand_front_back(self.previous);
    }

    /// 按当前文字的宽度摆面板：左上角固定在单击处，宽度跟着字变长。
    fn relayout(&self) {
        let text = self.text();
        let measured = mac::text_width(&text, self.style.size).map_or(0.0, f64::from);
        let text_w = measured.ceil().max(MIN_TEXT_W);
        let (w, h) = (text_w + 2.0 * PAD + CARET, line_height(self.style));
        mac::set_window_frame(&self.panel, Rect { x: self.at.0, y: self.at.1, w, h });
        // 字形高度取单元格要的高度，竖直居中；左右各让出单元格自己的 2pt
        let cell_h = self.field.cell().map_or(h, |c| c.cellSize().height).min(h);
        let field: &NSView = &self.field;
        // 宽度含光标那一截，不然末尾的字会被单元格的滚动挤出去
        field.setFrame(NSRect::new(
            NSPoint::new(PAD - CELL_INSET, (h - cell_h) / 2.0),
            NSSize::new(text_w + 2.0 * CELL_INSET + CARET, cell_h),
        ));
    }
}

/// 文字框高度：1.5 倍字号，和 `Annotation::text_box` 一致。
fn line_height(style: Style) -> f64 {
    f64::from(style.size) * 1.5
}

fn ns_color(rgb: u32, alpha: f64) -> Retained<NSColor> {
    let c = |shift: u32| f64::from((rgb >> shift) & 0xFF) / 255.0;
    NSColor::colorWithSRGBRed_green_blue_alpha(c(16), c(8), c(0), alpha)
}
