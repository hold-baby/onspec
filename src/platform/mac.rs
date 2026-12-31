//! 界面框架之外的 macOS 能力：覆盖窗口的穿透/无边框/铺满整屏、工具栏窗口、全局光标与修饰键、
//! 移动光标、屏幕安全区、屏幕录制授权、剪贴板、打开文件框、显示器排列。
//! 坐标统一用 CoreGraphics 的全局坐标：原点在主屏左上角，y 向下，单位逻辑点。

use std::cell::Cell;
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, Message};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAnimationContext, NSEvent, NSEventModifierFlags, NSScreen, NSView, NSWindow,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{
    CGAssociateMouseAndMouseCursorPosition, CGDisplayBounds, CGDisplayCopyDisplayMode, CGDisplayMode,
    CGDisplayScreenSize, CGEvent, CGEventSource, CGEventSourceStateID, CGEventType, CGGetActiveDisplayList,
    CGMainDisplayID, CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess, CGWarpMouseCursorPosition,
};
use objc2_foundation::{NSNumber, NSPoint, NSRect, NSSize, ns_string};
use objc2_quartz_core::{CAMediaTimingFunction, kCAMediaTimingFunctionEaseOut};

/// 全局坐标下的矩形（逻辑点）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn contains(&self, p: (f64, f64)) -> bool {
        p.0 >= self.x && p.0 < self.x + self.w && p.1 >= self.y && p.1 < self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub cmd: bool,
}

/// 显示器在全局坐标中的位置。`id` 即 CGDirectDisplayID。
pub fn display_frame(id: u32) -> Rect {
    let r = CGDisplayBounds(id);
    Rect { x: r.origin.x, y: r.origin.y, w: r.size.width, h: r.size.height }
}

/// 当前在用的显示器（CGDirectDisplayID），按系统给的顺序。
pub fn active_displays() -> Vec<u32> {
    let mut ids = [0u32; 32];
    let mut count = 0u32;
    // SAFETY：缓冲区有 32 个位置，按这个容量传入；系统只写回 count 个。
    if unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) }.0 != 0 {
        return Vec::new();
    }
    ids[..count as usize].to_vec()
}

/// 显示器的 UUID（小写、带连字符），参考线按它归属并持久化；和早期版本存档里的写法一致，
/// 存档里的 UUID 照样认得。系统给不出时 None。
pub fn display_uuid(id: u32) -> Option<String> {
    #[link(name = "ColorSync", kind = "framework")]
    unsafe extern "C" {
        fn CGDisplayCreateUUIDFromDisplayID(display: u32) -> *mut objc2_core_foundation::CFUUID;
    }
    // SAFETY：Create 规则，返回的引用归调用方；空指针表示没有这块屏。
    let raw = std::ptr::NonNull::new(unsafe { CGDisplayCreateUUIDFromDisplayID(id) })?;
    // SAFETY：上面拿到的 +1 引用交给 CFRetained，离开作用域时释放。
    let uuid = unsafe { objc2_core_foundation::CFRetained::from_raw(raw) };
    let b = uuid.uuid_bytes();
    let bytes = [
        b.byte0, b.byte1, b.byte2, b.byte3, b.byte4, b.byte5, b.byte6, b.byte7, b.byte8, b.byte9, b.byte10, b.byte11,
        b.byte12, b.byte13, b.byte14, b.byte15,
    ];
    Some(format_uuid(bytes))
}

fn format_uuid(b: [u8; 16]) -> String {
    let hex = |r: std::ops::Range<usize>| b[r].iter().map(|x| format!("{x:02x}")).collect::<String>();
    format!("{}-{}-{}-{}-{}", hex(0..4), hex(4..6), hex(6..8), hex(8..10), hex(10..16))
}

pub(super) fn main_display_frame() -> Rect {
    display_frame(CGMainDisplayID())
}

fn main_display_height() -> f64 {
    CGDisplayBounds(CGMainDisplayID()).size.height
}

/// 覆盖层的窗口层级：NSPopUpMenuWindowLevel，盖住菜单栏和普通浮动窗口。
const OVERLAY_LEVEL: isize = 101;
/// 工具栏的窗口层级：比覆盖层高一级，编辑工具接管鼠标时也点得到。
const TOOLBAR_LEVEL: isize = OVERLAY_LEVEL + 1;
/// 设置窗口、欢迎窗平时的层级：在覆盖层下面，参考线、测距这些能画到它们上面，和对别的应用一样；
/// 仍高于菜单栏以下的一切。什么时候要提到覆盖层上面见 `Ruler::sync_own_windows`。
const OWN_WINDOW_LEVEL: isize = OVERLAY_LEVEL - 1;
/// 输入框、文字标注的输入条：在覆盖层和工具栏之上，截图压暗、参考线、标注都盖不住它。
pub(crate) const DIALOG_LEVEL: isize = TOOLBAR_LEVEL + 1;

fn to_cocoa(frame: Rect) -> NSRect {
    NSRect::new(NSPoint::new(frame.x, main_display_height() - (frame.y + frame.h)), NSSize::new(frame.w, frame.h))
}

fn from_cocoa(r: NSRect) -> Rect {
    Rect { x: r.origin.x, y: main_display_height() - (r.origin.y + r.size.height), w: r.size.width, h: r.size.height }
}

/// 当前显示器排列：(CGDirectDisplayID, 全局坐标下的位置, 缩放比例)，按 id 排序。
/// 缩放也要比：切换 HiDPI 时逻辑尺寸可能不变，但采集尺寸和像素对齐都依赖它。
pub fn display_layout() -> Vec<(u32, Rect, f32)> {
    let mut layout: Vec<_> =
        active_displays().into_iter().map(|id| (id, display_frame(id), display_scale(id))).collect();
    layout.sort_by_key(|(id, _, _)| *id);
    layout
}

/// 窗口在全局坐标中的位置。
pub fn window_frame(window: &NSWindow) -> Rect {
    from_cocoa(window.frame())
}

pub fn set_window_frame(window: &NSWindow, frame: Rect) {
    window.setFrame_display(to_cocoa(frame), true);
}

/// 我们的窗口固定深色：标题栏的字、红绿灯、滚动条也用深色的，不跟系统。
pub fn set_dark(window: &NSWindow) {
    use objc2_app_kit::{NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua};
    // SAFETY: AppKit 导出的常量
    window.setAppearance(NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref());
}

/// 同 `set_window_frame`，但滑过去（系统开着「减弱动态效果」时一步到位）。
pub fn slide_window_frame(window: &NSWindow, frame: Rect) {
    let to = to_cocoa(frame);
    animate(RESIZE, || window.animator().setFrame_display(to, true), || {});
}

/// 窗口所在的屏上能放窗口的区域（去掉菜单栏和程序坞）；窗口不在任何屏上时 None。
pub fn usable_area(window: &NSWindow) -> Option<Rect> {
    window.screen().map(|screen| from_cocoa(screen.visibleFrame()))
}

/// 把面板改造成工具栏：无边框、非激活、所有 Space 可见、层级高于覆盖层、接收鼠标。
pub fn configure_toolbar(ns_window: &NSWindow, frame: Rect) {
    ns_window.setStyleMask(NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel);
    ns_window.setHasShadow(true);
    ns_window.setCollectionBehavior(
        ns_window.collectionBehavior()
            | NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    ns_window.setLevel(TOOLBAR_LEVEL);
    ns_window.setHidesOnDeactivate(false);
    set_window_frame(ns_window, frame);
    ns_window.setIgnoresMouseEvents(false);
}

/// 工具栏收起、展开时变长变短，欢迎窗跟着内容变高变矮的时长（秒）。
const RESIZE: f64 = 0.2;
/// 工具栏淡入淡出的时长（秒）。
const FADE: f64 = 0.14;

thread_local! {
    /// 工具栏第几次显示 / 隐藏。淡出到一半又要显示时，前一次淡出结束了也不能再把窗口移出屏幕。
    static TOOLBAR_TURN: Cell<u32> = const { Cell::new(0) };
}

/// 在 `seconds` 秒里做完 `change` 里对 `window.animator()` 的改动，完了调 `done`。
/// 系统开着「减弱动态效果」时一步到位。
fn animate(seconds: f64, change: impl Fn(), done: impl Fn() + 'static) {
    let seconds = if reduce_motion() { 0.0 } else { seconds };
    // SAFETY：AppKit 导出的常量字符串，一直有效。
    let ease_out = CAMediaTimingFunction::functionWithName(unsafe { kCAMediaTimingFunctionEaseOut });
    let changes = RcBlock::new(|context: NonNull<NSAnimationContext>| {
        // SAFETY：AppKit 传进来的上下文在这个闭包执行期间有效。
        let context = unsafe { context.as_ref() };
        context.setDuration(seconds);
        context.setTimingFunction(Some(&ease_out));
        change();
    });
    NSAnimationContext::runAnimationGroup_completionHandler(&changes, Some(&RcBlock::new(done)));
}

/// 改屏幕上的工具栏窗口的尺寸。收起、展开是同一个方向上变长变短，直接伸缩；横放竖放互换时形状差太多，
/// 中间会撑成一大块方的，改成在新位置淡入。
pub fn resize_toolbar(window: &NSWindow, frame: Rect) {
    let (now, to) = (window_frame(window), to_cocoa(frame));
    if now.w == frame.w || now.h == frame.h {
        animate(RESIZE, || window.animator().setFrame_display(to, true), || {});
    } else {
        window.setAlphaValue(0.0);
        // 也走 `animator`：上一次伸缩还没完时要接过来，直接改尺寸会被它盖回去
        animate(0.0, || window.animator().setFrame_display(to, true), || {});
        animate(FADE, || window.animator().setAlphaValue(1.0), || {});
    }
}

/// 显示 / 隐藏工具栏窗口，淡入淡出。只移出屏幕、不关窗口：截图和采集流靠它的窗口编号把它排除。
pub fn set_toolbar_shown(window: &NSWindow, on: bool) {
    let turn = TOOLBAR_TURN.get().wrapping_add(1);
    TOOLBAR_TURN.set(turn);
    if on {
        // 还没淡完又要显示时，从眼下的浓淡接着来
        if !window.isVisible() {
            window.setAlphaValue(0.0);
        }
        window.orderFrontRegardless();
        animate(FADE, || window.animator().setAlphaValue(1.0), || {});
    } else {
        let hiding = window.retain();
        let done = move || {
            if TOOLBAR_TURN.get() == turn {
                hiding.orderOut(None);
            }
        };
        animate(FADE, || window.animator().setAlphaValue(0.0), done);
    }
}

/// 把系统光标移到全局坐标 `to`。CGWarpMouseCursorPosition 不需要辅助功能权限；
/// 移动后重新关联鼠标与光标，否则接下来约 0.25 秒内的鼠标移动会被系统吞掉。
pub fn warp_cursor(to: (f64, f64)) {
    CGWarpMouseCursorPosition(CGPoint { x: to.0, y: to.1 });
    CGAssociateMouseAndMouseCursorPosition(true);
}

/// 屏幕顶部不放标签的高度（逻辑点）：刘海屏取安全区顶边，否则取菜单栏占的高度。
pub fn top_safe_inset(display_id: u32) -> f32 {
    let Some(mtm) = MainThreadMarker::new() else { return 0.0 };
    for screen in NSScreen::screens(mtm).iter() {
        let number = screen.deviceDescription().objectForKey(ns_string!("NSScreenNumber"));
        let id = number.and_then(|n| n.downcast::<NSNumber>().ok()).map(|n| n.unsignedIntValue());
        if id != Some(display_id) {
            continue;
        }
        let (frame, visible) = (screen.frame(), screen.visibleFrame());
        let menu_bar = (frame.origin.y + frame.size.height) - (visible.origin.y + visible.size.height);
        return screen.safeAreaInsets().top.max(menu_bar) as f32;
    }
    0.0
}

/// 打开「系统设置 › 隐私与安全性 › 屏幕录制」。
pub fn open_screen_recording_settings() {
    open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture");
}

/// 用系统的 `open` 打开链接（系统设置的面板、网页）。
pub fn open_url(url: &str) {
    if let Err(err) = std::process::Command::new("/usr/bin/open").arg(url).spawn() {
        log::error!("打开 {url} 失败：{err}");
    }
}

/// 装好更新后重新打开时带的参数：`UPDATED` 是刚更新完，`UPDATED_ASK` 还要重新授权屏幕录制。
pub const UPDATED: &str = "--updated";
pub const UPDATED_ASK: &str = "--updated-ask";

/// 本进程退出后重新打开自己：起一个 sh 等本进程结束再 `open` .app。只有以 .app 运行时可用，返回是否起成功。
/// 屏幕录制授权在某些系统版本上要重启进程才生效，这是兜底。
pub fn relaunch_after_exit() -> bool {
    app_bundle().is_some_and(|app| relaunch(&app, None, None))
}

/// 换好新版之后的重新打开：顺手删掉旧版所在的 `leftovers`。`ask`：原来有屏幕录制授权、而它对新版无效，
/// 先清掉这条失效的授权，不然系统设置里显示已允许、实际用不了，用户还得自己删了再加。
pub fn relaunch_updated(leftovers: &std::path::Path, ask: bool) -> bool {
    app_bundle().is_some_and(|app| relaunch(&app, Some(leftovers), Some(ask)))
}

fn app_bundle() -> Option<std::path::PathBuf> {
    let bundle = objc2_foundation::NSBundle::mainBundle().bundlePath().to_string();
    let bundle = bundle.trim_end_matches('/');
    bundle.ends_with(".app").then(|| bundle.into())
}

/// `updated`：None 是单纯重新启动，否则是刚换好新版，值是要不要重新授权。
pub(super) fn relaunch(app: &std::path::Path, leftovers: Option<&std::path::Path>, updated: Option<bool>) -> bool {
    let script = r#"while kill -0 "$0" 2>/dev/null; do sleep 0.2; done
if [ -n "$2" ]; then rm -rf "$2"; fi
if [ "$3" = --updated-ask ]; then /usr/bin/tccutil reset ScreenCapture io.github.hold-baby.onspec >/dev/null 2>&1; fi
if [ -n "$3" ]; then open "$1" --args "$3"; else open "$1"; fi"#;
    let flag = updated.map_or("", |ask| if ask { UPDATED_ASK } else { UPDATED });
    let mut command = std::process::Command::new("/bin/sh");
    command.args(["-c", script, &std::process::id().to_string()]).arg(app);
    command.arg(leftovers.map_or("".as_ref(), |dir| dir.as_os_str())).arg(flag);
    match command.spawn() {
        Ok(_) => true,
        Err(err) => {
            log::error!("起重新启动的进程失败：{err}");
            false
        }
    }
}

/// 主菜单只放一个「编辑」菜单。应用不进 Dock、不显示菜单栏，但输入框里的 ⌘Z / ⇧⌘Z / ⌘X / ⌘C / ⌘V / ⌘A
/// 要靠主菜单里的快捷键才能变成 undo: / paste: 等动作送到输入框；没有它，输入框和 OCR 结果框里粘贴、全选都不起作用。
pub fn install_edit_menu() {
    use objc2::{MainThreadOnly, sel};
    use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
    use objc2_foundation::NSString;

    let Some(mtm) = MainThreadMarker::new() else { return };
    let bar = NSMenu::new(mtm);
    // 第一项是应用菜单（系统按这个位置找），不放东西
    let app_item = NSMenuItem::new(mtm);
    app_item.setSubmenu(Some(&NSMenu::new(mtm)));
    bar.addItem(&app_item);
    let edit = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Edit"));
    let items = [
        ("Undo", sel!(undo:), "z", false),
        ("Redo", sel!(redo:), "z", true),
        ("Cut", sel!(cut:), "x", false),
        ("Copy", sel!(copy:), "c", false),
        ("Paste", sel!(paste:), "v", false),
        ("Select All", sel!(selectAll:), "a", false),
    ];
    for (title, action, key, shift) in items {
        // SAFETY: 标准的编辑动作选择器，由第一响应者（输入框的字段编辑器）实现
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(title),
                Some(action),
                &NSString::from_str(key),
            )
        };
        if shift {
            item.setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Shift);
        }
        edit.addItem(&item);
    }
    let edit_item = NSMenuItem::new(mtm);
    edit_item.setSubmenu(Some(&edit));
    bar.addItem(&edit_item);
    NSApplication::sharedApplication(mtm).setMainMenu(Some(&bar));
}

/// 文字用系统字体（中等字重，和标注的文字一样）排出来的宽度（逻辑点）。不在主线程时返回 None。
pub fn text_width(text: &str, size: f32) -> Option<f32> {
    use objc2::runtime::AnyObject;
    use objc2_app_kit::{NSFont, NSFontAttributeName, NSFontWeightMedium, NSStringDrawing};
    use objc2_foundation::{NSDictionary, NSString};

    MainThreadMarker::new()?;
    // SAFETY: 两个都是 AppKit 导出的常量
    let (key, weight) = unsafe { (NSFontAttributeName, NSFontWeightMedium) };
    let font = NSFont::systemFontOfSize_weight(f64::from(size), weight);
    let value: &AnyObject = &font;
    let attrs = NSDictionary::from_slices(&[key], &[value]);
    // SAFETY: 字典里是 NSFontAttributeName → NSFont，符合 sizeWithAttributes 对属性类型的要求
    let measured = unsafe { NSString::from_str(text).sizeWithAttributes(Some(&attrs)) };
    Some(measured.width as f32)
}

/// 系统首选语言（「系统设置 › 通用 › 语言与地区」里排第一的），比如 `zh-Hans-CN`、`en-US`。
pub fn preferred_language() -> Option<String> {
    objc2_foundation::NSLocale::preferredLanguages().firstObject().map(|s| s.to_string())
}

/// 当前光标位置（全局坐标）。另一个应用在前台时也能读，不需要任何权限。
/// 用 CGEvent 而不是 NSEvent::mouseLocation：后者是左下原点，翻转后屏幕最底一行会落在边界外。
pub fn cursor() -> (f64, f64) {
    let p = CGEvent::location(CGEvent::new(None).as_deref());
    (p.x, p.y)
}

pub fn modifiers() -> Mods {
    let f = NSEvent::modifierFlags_class();
    Mods {
        ctrl: f.contains(NSEventModifierFlags::Control),
        alt: f.contains(NSEventModifierFlags::Option),
        shift: f.contains(NSEventModifierFlags::Shift),
        cmd: f.contains(NSEventModifierFlags::Command),
    }
}

/// 任一方向键（或截图模式里当方向键用的 W A S D）是否按着（物理键盘状态）。
/// 虚拟键码 123–126 是 ← → ↓ ↑，0 / 1 / 2 / 13 是 A / S / D / W。
pub fn arrow_key_down() -> bool {
    [123, 124, 125, 126, 0, 1, 2, 13]
        .into_iter()
        .any(|key| CGEventSource::key_state(CGEventSourceStateID::HIDSystemState, key))
}

/// 空格是否按着（虚拟键码 49）。截图模式拖动中按住它移动选区：热键按修饰键精确匹配，
/// 按下 / 松开事件在中途换修饰键时会丢，轮询按键状态才可靠。用合并状态：物理键盘和模拟按键都算。
pub fn space_down() -> bool {
    CGEventSource::key_state(CGEventSourceStateID::CombinedSessionState, 49)
}

/// 每逻辑点对应多少毫米，按显示器经 EDID 上报的物理宽度换算；报 0 的显示器（投影仪等）返回 None。
/// 内建屏实测 301.2mm / 1512pt ≈ 0.1992，与 MacBook Pro 14" 的 254ppi 一致；外接屏精度取决于厂商上报。
pub fn display_mm_per_pt(id: u32) -> Option<f32> {
    let width_mm = CGDisplayScreenSize(id).width;
    let width_pt = CGDisplayBounds(id).size.width;
    (width_mm > 0.0 && width_pt > 0.0).then(|| (width_mm / width_pt) as f32)
}

/// 显示器的缩放比例：物理像素宽度 / 逻辑点宽度。
pub fn display_scale(id: u32) -> f32 {
    let mode = CGDisplayCopyDisplayMode(id);
    let (points, pixels) = (CGDisplayMode::width(mode.as_deref()), CGDisplayMode::pixel_width(mode.as_deref()));
    if points == 0 { 1.0 } else { pixels as f32 / points as f32 }
}

pub fn left_button_down() -> bool {
    NSEvent::pressedMouseButtons() & 1 != 0
}

/// 系统设置里开了「减弱动态效果」。
pub fn reduce_motion() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

/// 让触控板轻轻敲一下（手指正放在上面时才感觉得到）。
pub fn tap_trackpad() {
    use objc2_app_kit::{
        NSHapticFeedbackManager, NSHapticFeedbackPattern, NSHapticFeedbackPerformanceTime, NSHapticFeedbackPerformer,
    };
    NSHapticFeedbackManager::defaultPerformer().performFeedbackPattern_performanceTime(
        NSHapticFeedbackPattern::Alignment,
        NSHapticFeedbackPerformanceTime::Now,
    );
}

/// 系统累计的鼠标按下次数（左键 + 右键，不管落在哪个应用）。穿透时窗口收不到按下事件，
/// 轮询按键状态又会漏掉两次轮询之间的轻点；比较计数不会漏，也不需要额外授权。
pub fn mouse_down_count() -> u32 {
    let count = |kind| CGEventSource::counter_for_event_type(CGEventSourceStateID::CombinedSessionState, kind);
    count(CGEventType::LeftMouseDown).wrapping_add(count(CGEventType::RightMouseDown))
}

/// 屏幕录制授权：已授权返回 true；未授权时 `request` 为 true 会弹系统授权框（本次运行仍返回 false）。
pub fn screen_capture_access(request: bool) -> bool {
    CGPreflightScreenCaptureAccess() || (request && CGRequestScreenCaptureAccess())
}

/// 把面板改造成覆盖层：无边框、无阴影、层级 101、铺满 `frame`（盖住菜单栏）、所有 Space 可见、默认穿透。
/// 保留 NonactivatingPanel，点击它不会激活本应用；应用失去前台时不隐藏。
pub fn configure_overlay(ns_window: &NSWindow, frame: Rect) {
    ns_window.setStyleMask(NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel);
    ns_window.setHasShadow(false);
    ns_window.setCollectionBehavior(
        ns_window.collectionBehavior()
            | NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    ns_window.setLevel(OVERLAY_LEVEL);
    ns_window.setHidesOnDeactivate(false);
    set_window_frame(ns_window, frame);
    ns_window.setIgnoresMouseEvents(true);
}

pub fn set_click_through(window: &NSWindow, click_through: bool) {
    window.setIgnoresMouseEvents(click_through);
}

/// 窗口在 WindowServer 里的编号，用来在截屏时排除自己。
pub fn window_number(window: &NSWindow) -> u32 {
    window.windowNumber() as u32
}

/// 原生对话框里的输入区。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptField {
    /// 单行输入框（`choices` 非空时带下拉列表）。
    Line,
    /// 多行文字：自己画的面板（`text_panel`），只有主按钮（第一个）和关闭（最后一个）。
    Lines,
    /// 没有输入区：只是确认框。
    None,
}

/// 原生输入框（模态）：标题、说明、预填内容，`field` 决定输入区：单行（`choices` 非空时带下拉列表），或者没有（只是确认框）；
/// 多行（OCR 结果）不用系统的框，走 `text_panel`。返回按下的按钮序号和输入的文字；
/// 按最后一个按钮（取消）或 Esc 返回 None。`on` 是用户正在用的那块屏（全局坐标）：系统默认把框摆在主屏，
/// 截图选区、光标在另一块屏时要挪过去。
///
/// 覆盖层和工具栏是不激活面板，拿不到键盘焦点，所以先把 Onspec 提到前台，关掉后把前台还给原来的应用。
/// 约束：会跑嵌套的模态事件循环，不能在界面回调借用 Ruler 时调（见 `Ruler::ask`）。
pub fn prompt_text(
    title: &str,
    info: &str,
    default: &str,
    choices: &[String],
    buttons: &[&str],
    field: PromptField,
    on: Option<Rect>,
) -> Option<(usize, String)> {
    use objc2::MainThreadOnly;
    use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSComboBox, NSTextField, NSWorkspace};
    use objc2_foundation::NSString;

    if field == PromptField::Lines {
        let (action, close) = (buttons.first()?, buttons.last()?);
        return super::text_panel::run(title, info, default, action, close, on).map(|text| (0, text));
    }
    let mtm = MainThreadMarker::new()?;
    let previous = NSWorkspace::sharedWorkspace().frontmostApplication();
    activate_self();

    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(info));
    let mut last = None;
    for title in buttons {
        last = Some(alert.addButtonWithTitle(&NSString::from_str(title)));
    }
    if let Some(cancel) = &last {
        cancel.setKeyEquivalent(ns_string!("\u{1b}"));
    }
    if field == PromptField::None {
        let window = alert.window();
        window.setLevel(DIALOG_LEVEL);
        let raise = raise_once_modal(on);
        let response = alert.runModal();
        raise.invalidate();
        hand_front_back(previous);
        let index = usize::try_from(response - NSAlertFirstButtonReturn).ok()?;
        return (index + 1 < buttons.len()).then_some((index, String::new()));
    }
    let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(300.0, 24.0));
    let field: Retained<NSTextField> = if choices.is_empty() {
        NSTextField::initWithFrame(NSTextField::alloc(mtm), frame)
    } else {
        let combo = NSComboBox::initWithFrame(NSComboBox::alloc(mtm), frame);
        for choice in choices {
            // SAFETY: 下拉项是 NSString；NSComboBox 没设 dataSource 时直接按对象值显示。
            unsafe { combo.addItemWithObjectValue(&NSString::from_str(choice)) };
        }
        Retained::into_super(combo)
    };
    field.setStringValue(&NSString::from_str(default));
    let view: &NSView = &field;
    alert.setAccessoryView(Some(view));
    alert.layout();
    let window = alert.window();
    window.setInitialFirstResponder(Some(view));
    // 覆盖层铺满整屏、层级比普通模态框高：提到工具栏之上，免得输入框被线和标签盖住
    window.setLevel(DIALOG_LEVEL);
    let raise = raise_once_modal(on);
    let response = alert.runModal();
    raise.invalidate();
    let text = field.stringValue().to_string();
    hand_front_back(previous);
    let index = usize::try_from(response - NSAlertFirstButtonReturn).ok()?;
    (index + 1 < buttons.len()).then_some((index, text))
}

/// runModal 开始时会把框的层级重设成模态面板层（8，低于覆盖层），之前设的不算数：标注、截图压暗会盖在框上面。
/// 框开着期间每 50ms 看一次，不在 `DIALOG_LEVEL` 就提上去；第一次顺便把框挪到 `on`（位置也是模态开始后才定下来）。
///
/// 陷阱（2026-10-26 用 Swift 小程序实测）：
/// - 不能排进 GCD 主队列：调用方本身可能就跑在主队列的 block 里，嵌套的模态循环不再服务主队列，block 要等框关掉才执行；
///   加在 NSModalPanelRunLoopMode 的定时器才会在框开着时跑。
/// - 只提一次不够：Onspec 被激活（`activateIgnoringOtherApps`）是异步的，激活完成时系统会把模态框的层级再改回 8。
///
/// 返回定时器：框关掉后调用方要 invalidate（它只在模态模式下跑，框关了自己发现不了，会留到下一个框）。
pub(super) fn raise_once_modal(on: Option<Rect>) -> Retained<objc2_foundation::NSTimer> {
    use std::cell::Cell;

    use objc2_app_kit::NSModalPanelRunLoopMode;
    use objc2_foundation::{NSRunLoop, NSTimer};
    // 第一次看到的模态框编号：之后模态框换了或没了，这个定时器就停
    let window: Cell<Option<isize>> = Cell::new(None);
    let block = block2::RcBlock::new(move |timer: std::ptr::NonNull<NSTimer>| {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let modal = objc2_app_kit::NSApplication::sharedApplication(mtm).modalWindow();
        let ours = match (&modal, window.get()) {
            (Some(w), None) => {
                window.set(Some(w.windowNumber()));
                if let Some(frame) = on.and_then(|screen| place_dialog(screen, window_frame(w))) {
                    set_window_frame(w, frame);
                }
                true
            }
            (Some(w), Some(number)) => w.windowNumber() == number,
            (None, _) => false,
        };
        let Some(w) = modal.filter(|_| ours) else {
            // SAFETY: 定时器把自己传进来，此刻还活着
            unsafe { timer.as_ref().invalidate() };
            return;
        };
        if w.level() != DIALOG_LEVEL {
            log::info!("输入框提层级：从 {} 提到 {DIALOG_LEVEL}", w.level());
            w.setLevel(DIALOG_LEVEL);
        }
    });
    // SAFETY: 定时器只加在主线程的运行循环上，block 只在主线程执行；NSModalPanelRunLoopMode 是 AppKit 导出的常量
    unsafe {
        let timer = NSTimer::timerWithTimeInterval_repeats_block(0.05, true, &block);
        NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSModalPanelRunLoopMode);
        timer
    }
}

/// 对话框不在 `screen` 上（中心点在屏外）时，挪到这块屏水平居中、上三分之一处（和系统摆框的习惯一致）；已经在了就不动。
fn place_dialog(screen: Rect, dialog: Rect) -> Option<Rect> {
    if screen.contains((dialog.x + dialog.w / 2.0, dialog.y + dialog.h / 2.0)) {
        return None;
    }
    let (x, y) = dialog_origin(screen, (dialog.w, dialog.h));
    Some(Rect { x, y, ..dialog })
}

/// 对话框在一块屏上的位置：水平居中、上三分之一处。
pub(super) fn dialog_origin(screen: Rect, (w, h): (f64, f64)) -> (f64, f64) {
    (screen.x + (screen.w - w) / 2.0, screen.y + ((screen.h - h) / 3.0).max(0.0))
}

/// 输入框关掉后把前台还给弹框前的应用。用户在框开着时已经切到别的应用了，就不抢回来。
pub(crate) fn hand_front_back(previous: Option<Retained<objc2_app_kit::NSRunningApplication>>) {
    use objc2_app_kit::{NSApplicationActivationOptions, NSWorkspace};
    let me = std::process::id() as i32;
    let still_mine = NSWorkspace::sharedWorkspace().frontmostApplication().is_some_and(|a| a.processIdentifier() == me);
    if let Some(app) = previous.filter(|app| still_mine && app.processIdentifier() != me) {
        app.activateWithOptions(NSApplicationActivationOptions::empty());
    }
}

/// 设置窗口：层级见 `OWN_WINDOW_LEVEL`；应用转到后台时自动隐藏，免得一直压在别的应用上面（再打开设置时随应用激活重新出现）。
///
/// 标题栏透明、内容铺满整个窗口：红绿灯落在侧栏顶上，页名由内容自己画在右侧顶部。
/// 能调大小，最小到 `min`；绿色按钮只放大窗口，不进全屏。
pub fn configure_settings_window(ns_window: &NSWindow, min: (f64, f64)) {
    use objc2_app_kit::{NSTitlebarSeparatorStyle, NSToolbar, NSWindowTitleVisibility, NSWindowToolbarStyle};
    ns_window.setLevel(OWN_WINDOW_LEVEL);
    ns_window.setHidesOnDeactivate(true);
    ns_window
        .setStyleMask(ns_window.styleMask() | NSWindowStyleMask::FullSizeContentView | NSWindowStyleMask::Resizable);
    ns_window.setCollectionBehavior(ns_window.collectionBehavior() | NSWindowCollectionBehavior::FullScreenNone);
    ns_window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    // 一条空的统一工具栏把标题栏撑到 52pt，红绿灯落在这条正中，和右侧的页名对齐
    let toolbar = NSToolbar::new(objc2::MainThreadOnly::mtm(ns_window));
    ns_window.setToolbar(Some(&toolbar));
    ns_window.setToolbarStyle(NSWindowToolbarStyle::Unified);
    ns_window.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
    // 内容铺满整窗，内容多大窗口就多大；`setMinSize` 会把上面加高的标题栏多算一次（实测多 24）
    ns_window.setContentMinSize(NSSize::new(min.0, min.1));
}

/// 欢迎窗：层级同设置窗口，但切到「系统设置」去授权时不能自己藏起来，
/// 不然用户回来找不到它；去授权时由调用方临时降到普通层级（`set_welcome_window_raised`）。
pub fn configure_welcome_window(ns_window: &NSWindow) {
    ns_window.setLevel(OWN_WINDOW_LEVEL);
    ns_window.setHidesOnDeactivate(false);
}

/// 临时把欢迎窗降到普通层级：「系统设置」是普通层级，不降的话会被欢迎窗挡住。
/// 升回来时，已经在覆盖层上面的不动。
pub fn set_welcome_window_raised(window: &NSWindow, raised: bool) {
    if !raised {
        window.setLevel(0);
    } else if window.level() < OWN_WINDOW_LEVEL {
        window.setLevel(OWN_WINDOW_LEVEL);
    }
}

/// 自己的窗口（设置、欢迎）放到覆盖层上面还是下面。降到普通层级的（见 `set_welcome_window_raised`）不动。
pub fn set_above_overlay(window: &NSWindow, above: bool) {
    let want = if above { TOOLBAR_LEVEL } else { OWN_WINDOW_LEVEL };
    let level = window.level();
    if level >= OWN_WINDOW_LEVEL && level != want {
        window.setLevel(want);
    }
}

/// 自己的窗口（设置、欢迎）正显示着、压在普通应用上面时的位置；藏着、降到普通层级时为 None。
pub fn floating_frame(window: &NSWindow) -> Option<Rect> {
    (window.isVisible() && window.level() >= OWN_WINDOW_LEVEL).then(|| window_frame(window))
}

/// 窗口眼下显示着。转到后台就自动藏起来的窗口（`hidesOnDeactivate`）那时 `isVisible` 不可靠，另看应用在不在前台。
pub fn in_sight(window: &NSWindow) -> bool {
    let active = objc2_app_kit::NSApplication::sharedApplication(objc2::MainThreadOnly::mtm(window)).isActive();
    window.isVisible() && (active || !window.hidesOnDeactivate())
}

/// 当前前台应用（不是自己时）。打开设置窗口前记下，关掉后把焦点还给它。
pub fn frontmost_other_app() -> Option<Retained<objc2_app_kit::NSRunningApplication>> {
    let app = objc2_app_kit::NSWorkspace::sharedWorkspace().frontmostApplication()?;
    (app.processIdentifier() != std::process::id() as i32).then_some(app)
}

/// 正在运行的窗口管理工具（它们默认占用一批 ⌃⌥ 组合，见 `shortcuts::window_manager_clashes`）。
pub fn running_window_manager() -> Option<&'static str> {
    const KNOWN: [(&str, &str); 3] = [
        ("com.knollsoft.Rectangle", "Rectangle"),
        ("com.knollsoft.Hookshot", "Rectangle Pro"),
        ("com.crowdcafe.windowmagnet", "Magnet"),
    ];
    objc2::rc::autoreleasepool(|_| {
        let apps = objc2_app_kit::NSWorkspace::sharedWorkspace().runningApplications();
        apps.iter().find_map(|app| {
            let id = app.bundleIdentifier()?.to_string();
            KNOWN.iter().find(|(bundle, _)| *bundle == id).map(|(_, name)| *name)
        })
    })
}

pub fn activate_app(app: &objc2_app_kit::NSRunningApplication) {
    if !app.activateWithOptions(objc2_app_kit::NSApplicationActivationOptions::empty()) {
        log::info!("没能把焦点还给 {:?}（可能已退出）", app.localizedName());
    }
}

/// 把本应用提到前台（后台应用打开的文件框才会出现在最上面）。
pub fn activate_self() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    // 不用 macOS 14 的 activate()：它是协作式的，用户正在别的应用里（全局快捷键触发）时系统可以不让激活
    #[allow(deprecated)]
    objc2_app_kit::NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
}

/// 打开系统的选文件框（不阻塞：框开着时轮询照常跑）。选好或取消后，从返回的通道收到路径或 None。
/// 不在主线程时直接收到 None。
pub fn pick_file(prompt: &str) -> std::sync::mpsc::Receiver<Option<std::path::PathBuf>> {
    open_panel(prompt, false)
}

/// 打开系统的选文件夹框（只能选文件夹，其余同 `pick_file`）。
pub fn pick_folder(prompt: &str) -> std::sync::mpsc::Receiver<Option<std::path::PathBuf>> {
    open_panel(prompt, true)
}

fn open_panel(prompt: &str, directories: bool) -> std::sync::mpsc::Receiver<Option<std::path::PathBuf>> {
    use objc2_app_kit::{NSModalResponseOK, NSOpenPanel};
    let (tx, rx) = std::sync::mpsc::channel();
    let Some(mtm) = MainThreadMarker::new() else {
        let _ = tx.send(None);
        return rx;
    };
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseFiles(!directories);
    panel.setCanChooseDirectories(directories);
    if directories {
        panel.setCanCreateDirectories(true);
    }
    panel.setAllowsMultipleSelection(false);
    panel.setPrompt(Some(&objc2_foundation::NSString::from_str(prompt)));
    let picked = panel.clone();
    let done = block2::RcBlock::new(move |response: isize| {
        let path = (response == NSModalResponseOK)
            .then(|| picked.URLs().firstObject().and_then(|url| url.path()).map(|p| p.to_string().into()))
            .flatten();
        let _ = tx.send(path);
    });
    panel.beginWithCompletionHandler(&done);
    // 系统的框是普通层级：参考线、标签、截图压暗会画在框上面，编辑工具接管鼠标时还点不到它，
    // 设置窗口（工具栏层级）也会挡住它。提到输入框的层级（覆盖层、工具栏、设置窗之上）
    panel.setLevel(DIALOG_LEVEL);
    rx
}

/// 把文字放进剪贴板（纯文本）。单测里不碰系统剪贴板。
pub fn write_clipboard_text(text: &str) {
    if cfg!(test) {
        return;
    }
    let board = objc2_app_kit::NSPasteboard::generalPasteboard();
    board.clearContents();
    // SAFETY：NSPasteboardTypeString 是 AppKit 导出的常量。
    let kind = unsafe { objc2_app_kit::NSPasteboardTypeString };
    if !board.setString_forType(&objc2_foundation::NSString::from_str(text), kind) {
        log::warn!("写剪贴板失败（文字）");
    }
}

/// 把 PNG 放进剪贴板（public.png）。返回是否写成了。
pub fn write_clipboard_png(png: &[u8]) -> bool {
    if cfg!(test) {
        return true;
    }
    let board = objc2_app_kit::NSPasteboard::generalPasteboard();
    board.clearContents();
    // SAFETY：NSPasteboardTypePNG 是 AppKit 导出的常量。
    let kind = unsafe { objc2_app_kit::NSPasteboardTypePNG };
    let written = board.setData_forType(Some(&objc2_foundation::NSData::with_bytes(png)), kind);
    if !written {
        log::warn!("写剪贴板失败（PNG）");
    }
    written
}

/// 屏幕上的一个窗口：窗口号、全局坐标、层级（0 为普通应用窗口）、所属进程。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowInfo {
    pub id: u32,
    pub frame: Rect,
    pub layer: i64,
    pub pid: i32,
}

/// 屏幕上的窗口，从前到后。读位置、层级、进程不需要屏幕录制授权（读标题才需要）。
pub fn on_screen_windows() -> Vec<WindowInfo> {
    use objc2_core_foundation::{CFDictionary, CFNumber, CFString, CFType, CGRect};
    use objc2_core_graphics::{
        CGRectMakeWithDictionaryRepresentation, CGWindowListCopyWindowInfo, CGWindowListOption, kCGNullWindowID,
        kCGWindowAlpha, kCGWindowBounds, kCGWindowLayer, kCGWindowNumber, kCGWindowOwnerPID,
    };
    let option = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let Some(list) = CGWindowListCopyWindowInfo(option, kCGNullWindowID) else { return Vec::new() };
    // SAFETY: 文档约定数组元素是 CFDictionary，键是 CFString。
    let list = unsafe { list.cast_unchecked::<CFDictionary<CFString, CFType>>() };
    // SAFETY: 读的是系统导出的常量键。
    let (id_key, layer_key, pid_key, bounds_key, alpha_key) =
        unsafe { (kCGWindowNumber, kCGWindowLayer, kCGWindowOwnerPID, kCGWindowBounds, kCGWindowAlpha) };
    let number = |d: &CFDictionary<CFString, CFType>, key: &CFString| {
        d.get(key).and_then(|v| v.downcast::<CFNumber>().ok()).and_then(|n| n.as_i64())
    };
    list.iter()
        .filter_map(|d| {
            // 全透明的窗口（有些应用盖在上面接事件用）看不见，不算
            let alpha = d.get(alpha_key).and_then(|v| v.downcast::<CFNumber>().ok()).and_then(|n| n.as_f64());
            if alpha == Some(0.0) {
                return None;
            }
            let bounds = d.get(bounds_key)?.downcast::<CFDictionary>().ok()?;
            let mut r = CGRect::default();
            // SAFETY: 传入的是有效字典和本地变量的指针。
            if !unsafe { CGRectMakeWithDictionaryRepresentation(Some(&bounds), &mut r) } {
                return None;
            }
            Some(WindowInfo {
                id: number(&d, id_key)? as u32,
                frame: Rect { x: r.origin.x, y: r.origin.y, w: r.size.width, h: r.size.height },
                layer: number(&d, layer_key)?,
                pid: number(&d, pid_key)? as i32,
            })
        })
        .collect()
}

/// 剪贴板里的文字；空的、全是空白的不算。
pub fn clipboard_text() -> Option<String> {
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
    // SAFETY：NSPasteboardTypeString 是 AppKit 导出的常量。
    let text = NSPasteboard::generalPasteboard().stringForType(unsafe { NSPasteboardTypeString })?.to_string();
    (!text.trim().is_empty()).then_some(text)
}

/// 钉文字：字号、行宽上限和四周留白（逻辑点）。
const TEXT_PIN_SIZE: f64 = 14.0;
const TEXT_PIN_WIDTH: f64 = 560.0;
const TEXT_PIN_PAD: f64 = 14.0;
/// 最多排这么多字、这么高：再长就不是「钉一段字」了，图也会大得载不进来。
const TEXT_PIN_CHARS: usize = 4000;
const TEXT_PIN_HEIGHT: f64 = 2000.0;

/// 把一段文字排成白底图（PNG），`scale` 是一个逻辑点几个像素。
pub fn text_png(text: &str, scale: f32) -> Option<Vec<u8>> {
    use objc2::AnyThread;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::{
        NSBitmapImageFileType, NSBitmapImageRep, NSColor, NSDeviceRGBColorSpace, NSFont, NSFontAttributeName,
        NSForegroundColorAttributeName, NSGraphicsContext, NSRectFill, NSStringDrawingOptions,
        NSStringNSExtendedStringDrawing,
    };
    use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};

    let text: String = text.trim_end().chars().take(TEXT_PIN_CHARS).collect();
    objc2::rc::autoreleasepool(|_| {
        // SAFETY：两个都是 AppKit 导出的常量。
        let keys = unsafe { [NSFontAttributeName, NSForegroundColorAttributeName] };
        let font = NSFont::systemFontOfSize(TEXT_PIN_SIZE);
        // 白底上的字色写死：跟随系统外观的话，深色模式下是白字
        let ink = NSColor::colorWithSRGBRed_green_blue_alpha(0.11, 0.11, 0.12, 1.0);
        let values: [&AnyObject; 2] = [&font, &ink];
        let attrs = NSDictionary::from_slices(&keys, &values);
        let string = NSString::from_str(&text);
        let options = NSStringDrawingOptions::UsesLineFragmentOrigin | NSStringDrawingOptions::UsesFontLeading;
        let limit = NSSize::new(TEXT_PIN_WIDTH, TEXT_PIN_HEIGHT);
        // SAFETY：属性字典里是 NSFont 和 NSColor，符合各自的键。
        let size =
            unsafe { string.boundingRectWithSize_options_attributes_context(limit, options, Some(&attrs), None) }.size;
        let (w, h) =
            (size.width.ceil() + 2.0 * TEXT_PIN_PAD, size.height.min(TEXT_PIN_HEIGHT).ceil() + 2.0 * TEXT_PIN_PAD);
        let scale = f64::from(scale);
        // SAFETY：planes 传空由系统分配；8 位、4 通道、非平面的参数组合有效。
        let rep = unsafe {
            NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                std::ptr::null_mut(),
                (w * scale).round() as isize,
                (h * scale).round() as isize,
                8,
                4,
                true,
                false,
                NSDeviceRGBColorSpace,
                0,
                0,
            )
        }?;
        rep.setSize(NSSize::new(w, h));
        let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&context));
        NSColor::whiteColor().setFill();
        NSRectFill(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h)));
        let area = NSRect::new(
            NSPoint::new(TEXT_PIN_PAD, TEXT_PIN_PAD),
            NSSize::new(w - 2.0 * TEXT_PIN_PAD, h - 2.0 * TEXT_PIN_PAD),
        );
        // SAFETY：同上。
        unsafe { string.drawWithRect_options_attributes_context(area, options, Some(&attrs), None) };
        NSGraphicsContext::restoreGraphicsState_class();
        // SAFETY：properties 传空字典，是文档允许的
        let png = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }?;
        Some(png.to_vec())
    })
}

/// F1–F12 直接就是功能键（系统设置 › 键盘 › 键盘快捷键 › 功能键 里的开关）。关着时 Mac 自带键盘上
/// 单按 F1 是调亮度，要按着 fn 才是 F1；第三方键盘多数不受它影响。
pub fn function_keys_are_standard() -> bool {
    let key = objc2_foundation::NSString::from_str("com.apple.keyboard.fnState");
    objc2_foundation::NSUserDefaults::standardUserDefaults().boolForKey(&key)
}

/// 打开系统设置的键盘面板。
pub fn open_keyboard_settings() {
    open_url("x-apple.systempreferences:com.apple.Keyboard-Settings.extension");
}

/// 剪贴板里的图片转成 PNG（截图工具的 PNG、微信等复制出来的 TIFF、Finder 里复制的图片文件都认）。没有图片时返回 None。
pub fn clipboard_image_png() -> Option<Vec<u8>> {
    use objc2::AnyThread;
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage, NSPasteboard};
    use objc2_foundation::NSDictionary;
    objc2::rc::autoreleasepool(|_| {
        let board = NSPasteboard::generalPasteboard();
        let image = NSImage::initWithPasteboard(NSImage::alloc(), &board)?;
        let tiff = image.TIFFRepresentation()?;
        let rep = NSBitmapImageRep::imageRepWithData(&tiff)?;
        // SAFETY：properties 传空字典，是文档允许的
        let png = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }?;
        Some(png.to_vec())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_moves_to_the_screen_in_use_only_when_it_is_elsewhere() {
        let main = Rect { x: 0.0, y: 0.0, w: 1512.0, h: 982.0 };
        let left = Rect { x: -1920.0, y: -98.0, w: 1920.0, h: 1080.0 };
        let dialog = Rect { x: 556.0, y: 300.0, w: 400.0, h: 300.0 };
        assert_eq!(place_dialog(main, dialog), None, "已经在这块屏上就不动");
        let moved = place_dialog(left, dialog).unwrap();
        assert_eq!((moved.x, moved.y, moved.w, moved.h), (-1160.0, 162.0, 400.0, 300.0));
        assert!(left.contains((moved.x + moved.w / 2.0, moved.y + moved.h / 2.0)));
    }

    #[test]
    fn uuid_is_lowercase_and_hyphenated_like_saved_keys() {
        let bytes = [0x37, 0xD8, 0x83, 0x2A, 0x2D, 0x66, 0x02, 0xCA, 0xB9, 0xF7, 0x8F, 0x30, 0xA3, 0x01, 0xB2, 0x30];
        assert_eq!(format_uuid(bytes), "37d8832a-2d66-02ca-b9f7-8f30a301b230");
    }
}
