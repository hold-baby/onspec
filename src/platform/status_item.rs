//! 菜单栏常驻图标：工具栏收起、被拖丢、或者干脆不想看到工具栏时，从这里找到 Onspec。
//!
//! 菜单项的点击在 AppKit 的菜单循环里回调，那时拿不到 Ruler，所以只记下点了哪一项，
//! 由 `Ruler::tick` 取走执行（和全局快捷键同一条路）。菜单内容由纯函数 `model` 按状态算出，单测。

use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use objc2::rc::Retained;
use objc2::runtime::{NSObject, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSBezierPath, NSColor, NSControlStateValueMixed, NSControlStateValueOff, NSControlStateValueOn,
    NSEventModifierFlags, NSGraphicsContext, NSImage, NSMenu, NSMenuDelegate, NSMenuItem, NSStatusBar, NSStatusItem,
    NSVariableStatusItemLength,
};
use objc2_core_graphics::{CGBlendMode, CGContext};
use objc2_foundation::{NSObjectProtocol, NSPoint, NSRect, NSSize, NSString};

use crate::platform::hotkeys::Command;
use crate::platform::login_item::{self, LoginState};
use crate::ruler::Tool;

/// 菜单能做的事：快捷键命令之外，还有只有菜单才有的几样。
#[derive(Clone, Debug, PartialEq)]
pub enum MenuCommand {
    Run(Command),
    OpenRecentPin(PathBuf),
    /// 隐藏 / 显示工具栏。
    ToggleToolbar,
    /// 隐藏 / 显示晾衣绳。
    ToggleClothesline,
    /// 显示、展开工具栏并挪回主屏顶部居中。
    RecallToolbar,
    OpenSettings,
    ToggleLogin,
    OpenWelcome,
    ExportDiagnostics,
    /// 打开随应用分发的第三方许可声明。
    OpenThirdPartyLicenses,
    CheckUpdates,
    DownloadUpdate,
}

/// 菜单要反映的状态。
#[derive(Clone, Debug, PartialEq)]
pub struct MenuState {
    pub visible: bool,
    pub tool: Tool,
    pub loupe: bool,
    pub has_design: bool,
    pub grid_label: String,
    pub grid_on: bool,
    pub toolbar_collapsed: bool,
    pub toolbar_hidden: bool,
    pub clothesline_shown: bool,
    /// 有新版时的版本号：菜单里「检查更新…」换成「下载 Onspec x.y.z…」。
    pub update: Option<String>,
}

/// 键盘等价键：只用来在菜单右侧显示。`Global` 是可改的常驻键，按当前绑定（`shortcuts::current`）显示。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shortcut {
    None,
    Plain(&'static str),
    /// 常驻键：键等价字符和 ⌃⌥⇧⌘ 位（`shortcuts::Combo::menu_key`）。停用了就不显示。
    Global(&'static str, u8),
}

/// 常驻动作 `id` 现在绑的键（菜单显示用）。
fn global(id: &str) -> Shortcut {
    crate::model::shortcuts::current().get(id).map_or(Shortcut::None, |c| {
        let (key, mods) = c.menu_key();
        Shortcut::Global(key, mods)
    })
}

/// 菜单项的键等价字符和修饰键。
fn key_equivalent(shortcut: Shortcut) -> (&'static str, NSEventModifierFlags) {
    match shortcut {
        Shortcut::None => ("", NSEventModifierFlags::empty()),
        Shortcut::Plain(k) => (k, NSEventModifierFlags::empty()),
        Shortcut::Global(k, mods) => {
            use crate::model::shortcuts::Combo;
            let mut mask = NSEventModifierFlags::empty();
            for (on, flag) in [
                (Combo::ctrl(mods), NSEventModifierFlags::Control),
                (Combo::alt(mods), NSEventModifierFlags::Option),
                (Combo::shift(mods), NSEventModifierFlags::Shift),
                (Combo::cmd(mods), NSEventModifierFlags::Command),
            ] {
                if on {
                    mask |= flag;
                }
            }
            (k, mask)
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub title: String,
    pub shortcut: Shortcut,
    /// `None`：不归模型管（开机启动的勾在菜单打开时向系统查）。
    pub checked: Option<bool>,
    pub enabled: bool,
    pub command: Option<MenuCommand>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Separator,
    RecentPins(&'static str),
    Item(MenuItem),
}

fn item(title: impl Into<String>, shortcut: Shortcut, command: MenuCommand) -> Entry {
    Entry::Item(MenuItem { title: title.into(), shortcut, checked: None, enabled: true, command: Some(command) })
}

pub(crate) fn download_title(version: &str) -> String {
    crate::trf!("下载 Onspec {version}…", "Download Onspec {version}…")
}

/// 菜单内容。条目的个数和顺序不随状态变，状态变了只改文字、勾和可用性（见 `StatusItem::update`）。
pub fn model(s: &MenuState) -> Vec<Entry> {
    let run = MenuCommand::Run;
    let mut out = vec![
        item(
            if s.visible {
                crate::tr!("隐藏全部标注", "Hide All Markings")
            } else {
                crate::tr!("显示全部标注", "Show All Markings")
            },
            global("toggle-visible"),
            run(Command::ToggleVisible),
        ),
        item(
            crate::tr!("清空线、框和标注", "Clear Guides, Boxes and Annotations"),
            global("clear"),
            run(Command::ClearAll),
        ),
        item(crate::tr!("只清空标注", "Clear Annotations Only"), Shortcut::None, run(Command::ClearAnnotations)),
        Entry::Separator,
    ];
    for tool in Tool::ALL {
        // 指针工具不配 Esc：菜单开着时 Esc 应该关菜单
        let shortcut = if tool == Tool::Pointer { Shortcut::None } else { Shortcut::Plain(tool.key()) };
        let Entry::Item(mut entry) = item(tool.label(), shortcut, run(Command::SelectTool(tool))) else {
            unreachable!()
        };
        entry.checked = Some(s.visible && s.tool == tool);
        // 没有设计稿时叠加工具什么都做不了
        entry.enabled = tool != Tool::Overlay || s.has_design;
        out.push(Entry::Item(entry));
    }
    out.push(Entry::Separator);
    let Entry::Item(mut grid) = item(&s.grid_label, global("grid"), run(Command::CycleGrid)) else { unreachable!() };
    grid.checked = Some(s.grid_on);
    let Entry::Item(mut loupe) =
        item(crate::tr!("放大镜", "Magnifier"), global("magnifier"), run(Command::ToggleLoupe))
    else {
        unreachable!()
    };
    loupe.checked = Some(s.loupe);
    out.extend([
        Entry::Item(grid),
        Entry::Item(loupe),
        Entry::Separator,
        item(crate::tr!("截图…", "Capture…"), global("capture"), run(Command::Export)),
        item(
            crate::tr!("快速截图（整屏存成文件）", "Quick Capture (Full Screen to File)"),
            global("quick-capture"),
            run(Command::QuickCapture),
        ),
        item(crate::tr!("识别文字…", "Recognize Text…"), global("capture-text"), run(Command::Ocr)),
        item(crate::tr!("钉剪贴板里的内容", "Pin Clipboard"), global("pin-clipboard"), run(Command::PasteDesign)),
        Entry::RecentPins(crate::tr!("最近钉图", "Recent Pins")),
        Entry::Separator,
        item(
            if s.toolbar_hidden {
                crate::tr!("显示工具栏", "Show Toolbar")
            } else {
                crate::tr!("隐藏工具栏", "Hide Toolbar")
            },
            Shortcut::None,
            MenuCommand::ToggleToolbar,
        ),
        item(
            if s.toolbar_collapsed {
                crate::tr!("展开工具栏并移回主屏", "Expand Toolbar and Move to Main Display")
            } else {
                crate::tr!("工具栏移回主屏", "Move Toolbar to Main Display")
            },
            Shortcut::None,
            MenuCommand::RecallToolbar,
        ),
        item(
            if s.clothesline_shown {
                crate::tr!("隐藏晾衣绳", "Hide Clothesline")
            } else {
                crate::tr!("显示晾衣绳", "Show Clothesline")
            },
            Shortcut::None,
            MenuCommand::ToggleClothesline,
        ),
        item(crate::tr!("设置…", "Settings…"), Shortcut::None, MenuCommand::OpenSettings),
        item(crate::tr!("开机启动", "Open at Login"), Shortcut::None, MenuCommand::ToggleLogin),
        Entry::Separator,
        item(crate::tr!("快速上手…", "Quick Start…"), Shortcut::None, MenuCommand::OpenWelcome),
        item(crate::tr!("导出诊断信息…", "Export Diagnostics…"), Shortcut::None, MenuCommand::ExportDiagnostics),
        item(crate::tr!("第三方许可…", "Third-Party Licenses…"), Shortcut::None, MenuCommand::OpenThirdPartyLicenses),
        match &s.update {
            Some(version) => item(download_title(version), Shortcut::None, MenuCommand::DownloadUpdate),
            None => item(crate::tr!("检查更新…", "Check for Updates…"), Shortcut::None, MenuCommand::CheckUpdates),
        },
        Entry::Item(MenuItem {
            title: format!("Onspec {}", crate::VERSION),
            shortcut: Shortcut::None,
            checked: None,
            enabled: false,
            command: None,
        }),
        item(crate::tr!("退出 Onspec", "Quit Onspec"), global("quit"), run(Command::Quit)),
    ]);
    out
}

const RECENT_PINS_TAG: isize = -2;

enum Click {
    Root(isize),
    RecentPin(PathBuf),
}

thread_local! {
    static CLICKED: RefCell<Vec<Click>> = const { RefCell::new(Vec::new()) };
    static RECENT_PATHS: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    /// 「开机启动」那一项的 tag：菜单打开时向系统查状态，更新它的勾。
    static LOGIN_TAG: Cell<isize> = const { Cell::new(-1) };
    /// 菜单开着；`MENU_SEEN` 记「开过」，让关掉后的第一个 tick 也知道（菜单跟踪期间 tick 可能不跑）。
    static MENU_OPEN: Cell<bool> = const { Cell::new(false) };
    static MENU_SEEN: Cell<bool> = const { Cell::new(false) };
}

/// 菜单开着，或者上一个 tick 之后开过：这期间收到的编辑键（Esc、方向键、Return）是用户在操作菜单。
pub fn menu_busy() -> bool {
    MENU_OPEN.with(Cell::get) | MENU_SEEN.with(|c| c.replace(false))
}

define_class!(
    // SAFETY: NSObject 没有子类化要求；MenuTarget 没有实现 Drop。
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OnspecMenuTarget"]
    struct MenuTarget;

    impl MenuTarget {
        #[unsafe(method(pick:))]
        fn pick(&self, sender: &NSMenuItem) {
            CLICKED.with(|c| c.borrow_mut().push(Click::Root(sender.tag())));
        }

        #[unsafe(method(pickRecentPin:))]
        fn pick_recent_pin(&self, sender: &NSMenuItem) {
            let Ok(index) = usize::try_from(sender.tag()) else { return };
            if let Some(path) = RECENT_PATHS.with(|paths| paths.borrow().get(index).cloned()) {
                CLICKED.with(|clicks| clicks.borrow_mut().push(Click::RecentPin(path)));
            }
        }
    }

    unsafe impl NSObjectProtocol for MenuTarget {}

    unsafe impl NSMenuDelegate for MenuTarget {
        #[unsafe(method(menuDidClose:))]
        fn menu_did_close(&self, _menu: &NSMenu) {
            MENU_OPEN.with(|c| c.set(false));
            // 关菜单的那一下按键（Esc / Return）也可能作为热键排进了队列，关掉后的第一个 tick 照样丢
            MENU_SEEN.with(|c| c.set(true));
        }

        #[unsafe(method(menuWillOpen:))]
        fn menu_will_open(&self, menu: &NSMenu) {
            MENU_OPEN.with(|c| c.set(true));
            MENU_SEEN.with(|c| c.set(true));
            if let Some(recent) = menu.itemWithTag(RECENT_PINS_TAG).and_then(|entry| entry.submenu()) {
                self.refresh_recent_pins(&recent);
            }
            let Some(entry) = menu.itemWithTag(LOGIN_TAG.with(Cell::get)) else { return };
            let state = login_item::status();
            entry.setEnabled(!matches!(state, LoginState::Unavailable(_)));
            entry.setToolTip(Some(&NSString::from_str(state.label())));
            entry.setState(match state {
                LoginState::On => NSControlStateValueOn,
                LoginState::NeedsApproval => NSControlStateValueMixed,
                LoginState::Off | LoginState::Unavailable(_) => NSControlStateValueOff,
            });
        }
    }
);

impl MenuTarget {
    fn refresh_recent_pins(&self, menu: &NSMenu) {
        menu.removeAllItems();
        let (pins, empty_label) = match crate::platform::export::recent_pins() {
            Ok(pins) => (pins, crate::tr!("暂无钉图", "No Pinned Captures")),
            Err(err) => {
                log::warn!("读取最近钉图失败：{err}");
                (Vec::new(), crate::tr!("无法读取最近钉图", "Couldn’t Load Recent Pins"))
            }
        };
        let mut paths = Vec::with_capacity(pins.len());
        for (title, path) in pins {
            // SAFETY: `pickRecentPin:` 由持有菜单的 StatusItem 的 target 实现。
            let entry = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(self.mtm()),
                    &NSString::from_str(&title),
                    Some(sel!(pickRecentPin:)),
                    &NSString::from_str(""),
                )
            };
            unsafe { entry.setTarget(Some(self)) };
            entry.setTag(paths.len() as isize);
            menu.addItem(&entry);
            paths.push(path);
        }
        if paths.is_empty() {
            let entry = NSMenuItem::new(self.mtm());
            entry.setTitle(&NSString::from_str(empty_label));
            entry.setEnabled(false);
            menu.addItem(&entry);
        }
        RECENT_PATHS.with(|current| current.replace(paths));
    }

    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: NSObject 的 init。
        unsafe { msg_send![super(this), init] }
    }
}

/// 菜单栏图标：App 图标（`bundle/icon/make-icon.swift`）的单色版，深色方块上的刻度和十字线镂空。
/// 18pt 下放不下那么多刻度，每边只留四根。模板图：颜色由系统按菜单栏深浅上。
fn icon() -> Retained<NSImage> {
    const SIDE: f64 = 18.0;
    /// 方块离图边 1pt，圆角和边长的比例同 App 图标。
    const BODY: (f64, f64) = (1.0, 16.0);
    const RADIUS: f64 = 3.6;
    /// 十字线交点。线都是 1pt 宽、落在半点上，1x 的屏上也清楚。
    const CROSS: f64 = 11.5;
    let draw = block2::RcBlock::new(|_: NSRect| -> objc2::runtime::Bool {
        let Some(context) = NSGraphicsContext::currentContext().map(|c| c.CGContext()) else { return false.into() };
        let square = |x: f64, side: f64| NSRect::new(NSPoint::new(x, x), NSSize::new(side, side));
        let line = |path: &NSBezierPath, from: (f64, f64), to: (f64, f64)| {
            path.moveToPoint(NSPoint::new(from.0, from.1));
            path.lineToPoint(NSPoint::new(to.0, to.1));
        };
        // 镂空只作用在这一层里，不会擦掉菜单栏
        // SAFETY：不带附加选项，没有要满足类型约定的字典。
        unsafe { CGContext::begin_transparency_layer(Some(&context), None) };
        NSColor::blackColor().set();
        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(square(BODY.0, BODY.1), RADIUS, RADIUS).fill();
        CGContext::set_blend_mode(Some(&context), CGBlendMode::Clear);
        let (ticks, cross) = (NSBezierPath::new(), NSBezierPath::new());
        for (at, len) in [(5.5, 3.0), (8.5, 2.0), (11.5, 3.0), (14.5, 2.0)] {
            line(&ticks, (at, BODY.0), (at, BODY.0 + len));
            line(&ticks, (BODY.0, at), (BODY.0 + len, at));
        }
        ticks.stroke();
        line(&cross, (CROSS, 6.0), (CROSS, BODY.0 + BODY.1));
        line(&cross, (6.0, CROSS), (BODY.0 + BODY.1, CROSS));
        cross.stroke();
        NSBezierPath::bezierPathWithOvalInRect(square(CROSS - 2.5, 5.0)).fill();
        CGContext::set_blend_mode(Some(&context), CGBlendMode::Normal);
        NSBezierPath::bezierPathWithOvalInRect(square(CROSS - 1.1, 2.2)).fill();
        CGContext::end_transparency_layer(Some(&context));
        true.into()
    });
    let image = NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(SIDE, SIDE), true, &draw);
    image.setTemplate(true);
    image
}

pub struct StatusItem {
    item: Retained<NSStatusItem>,
    menu: Retained<NSMenu>,
    target: Retained<MenuTarget>,
    entries: Vec<Entry>,
}

impl StatusItem {
    /// 菜单栏图标在屏幕上的位置（全局坐标）：编辑工具下光标在它上面时覆盖层要让点击穿过去。
    pub fn button_frame(&self) -> Option<crate::platform::mac::Rect> {
        let mtm = MainThreadMarker::new()?;
        let window = self.item.button(mtm)?.window()?;
        Some(crate::platform::mac::window_frame(&window))
    }

    /// 在菜单栏放图标。必须在主线程调用。
    pub fn install(entries: Vec<Entry>) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        if let Some(button) = item.button(mtm) {
            let name = NSString::from_str("Onspec");
            let image = icon();
            image.setAccessibilityDescription(Some(&name));
            button.setImage(Some(&image));
            button.setToolTip(Some(&name));
        }
        let menu = NSMenu::new(mtm);
        // 自己管可用性：默认会按「target 能不能响应」自动启用，禁用不了
        menu.setAutoenablesItems(false);
        let target = MenuTarget::new(mtm);
        menu.setDelegate(Some(ProtocolObject::from_ref(&*target)));
        item.setMenu(Some(&menu));
        let mut status = Self { item, menu, target, entries: Vec::new() };
        status.rebuild(mtm, entries);
        Some(status)
    }

    fn rebuild(&mut self, mtm: MainThreadMarker, entries: Vec<Entry>) {
        self.menu.removeAllItems();
        for (tag, entry) in entries.iter().enumerate() {
            let native = match entry {
                Entry::Separator => NSMenuItem::separatorItem(mtm),
                Entry::RecentPins(title) => {
                    let native = NSMenuItem::new(mtm);
                    let title = NSString::from_str(title);
                    let submenu = NSMenu::new(mtm);
                    submenu.setTitle(&title);
                    submenu.setAutoenablesItems(false);
                    native.setTitle(&title);
                    native.setSubmenu(Some(&submenu));
                    native
                }
                Entry::Item(item) => {
                    let (key, mask) = key_equivalent(item.shortcut);
                    // SAFETY: `pick:` 是 MenuTarget 上定义的方法，target 由 StatusItem 持有、活得比菜单久。
                    let native = unsafe {
                        NSMenuItem::initWithTitle_action_keyEquivalent(
                            NSMenuItem::alloc(mtm),
                            &NSString::from_str(&item.title),
                            item.command.as_ref().map(|_| sel!(pick:)),
                            // 大写字母在菜单里表示要按 ⇧，工具键是小写
                            &NSString::from_str(&key.to_lowercase()),
                        )
                    };
                    native.setKeyEquivalentModifierMask(mask);
                    // SAFETY: 同上。
                    unsafe { native.setTarget(Some(&self.target)) };
                    if item.command == Some(MenuCommand::ToggleLogin) {
                        LOGIN_TAG.with(|t| t.set(tag as isize));
                    }
                    native
                }
            };
            native.setTag(if matches!(entry, Entry::RecentPins(_)) { RECENT_PINS_TAG } else { tag as isize });
            self.menu.addItem(&native);
        }
        self.entries.clear();
        self.apply(entries);
    }

    /// 模型变了才动菜单：结构不变时只改文字、勾和可用性（菜单开着时也安全）。
    pub fn update(&mut self, entries: Vec<Entry>) {
        if entries == self.entries {
            return;
        }
        let same_shape = entries.len() == self.entries.len()
            && entries.iter().zip(&self.entries).all(|(a, b)| std::mem::discriminant(a) == std::mem::discriminant(b));
        if same_shape {
            self.apply(entries);
        } else if let Some(mtm) = MainThreadMarker::new() {
            self.rebuild(mtm, entries);
        }
    }

    fn apply(&mut self, entries: Vec<Entry>) {
        for (tag, entry) in entries.iter().enumerate() {
            if let Entry::RecentPins(title) = entry {
                if let Some(native) = self.menu.itemWithTag(RECENT_PINS_TAG) {
                    let title = NSString::from_str(title);
                    native.setTitle(&title);
                    if let Some(submenu) = native.submenu() {
                        submenu.setTitle(&title);
                    }
                }
                continue;
            }
            let (Entry::Item(item), Some(native)) = (entry, self.menu.itemWithTag(tag as isize)) else { continue };
            native.setTitle(&NSString::from_str(&item.title));
            // 设置里改了快捷键：键等价跟着换（结构没变，不重建菜单）
            let (key, mask) = key_equivalent(item.shortcut);
            native.setKeyEquivalent(&NSString::from_str(&key.to_lowercase()));
            native.setKeyEquivalentModifierMask(mask);
            // 开机启动的可用性和勾都由 menuWillOpen 向系统查，这里改了会把禁用冲掉
            if item.command == Some(MenuCommand::ToggleLogin) {
                continue;
            }
            native.setEnabled(item.enabled);
            if let Some(checked) = item.checked {
                native.setState(if checked { NSControlStateValueOn } else { NSControlStateValueOff });
            }
        }
        self.entries = entries;
    }

    /// 取出自上次以来点过的菜单命令。
    pub fn poll(&self) -> Vec<MenuCommand> {
        let tags = CLICKED.with(|c| std::mem::take(&mut *c.borrow_mut()));
        commands_for(&self.entries, &tags)
    }
}

impl Drop for StatusItem {
    fn drop(&mut self) {
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}

fn commands_for(entries: &[Entry], clicks: &[Click]) -> Vec<MenuCommand> {
    clicks
        .iter()
        .filter_map(|click| match click {
            Click::Root(tag) => match entries.get(usize::try_from(*tag).ok()?)? {
                Entry::Item(item) => item.command.clone(),
                Entry::Separator | Entry::RecentPins(_) => None,
            },
            Click::RecentPin(path) => Some(MenuCommand::OpenRecentPin(path.clone())),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> MenuState {
        MenuState {
            visible: true,
            tool: Tool::Vertical,
            loupe: true,
            has_design: false,
            grid_label: "网格：关".into(),
            grid_on: false,
            toolbar_collapsed: false,
            toolbar_hidden: false,
            clothesline_shown: true,
            update: None,
        }
    }

    fn items(entries: &[Entry]) -> Vec<&MenuItem> {
        entries
            .iter()
            .filter_map(|e| match e {
                Entry::Item(i) => Some(i),
                Entry::Separator | Entry::RecentPins(_) => None,
            })
            .collect()
    }

    fn find(entries: &[Entry], command: MenuCommand) -> &MenuItem {
        items(entries).into_iter().find(|i| i.command.as_ref() == Some(&command)).expect("菜单里应该有这一项")
    }

    /// 菜单栏图标和 App 图标是同一个造型：深色方块，刻度和十字线镂空，交点实心。
    #[test]
    fn the_icon_is_the_app_icon_in_one_color() {
        let image = icon();
        assert!(image.isTemplate());
        let tiff = image.TIFFRepresentation().expect("画得出来");
        let bitmap = objc2_app_kit::NSBitmapImageRep::imageRepWithData(&tiff).expect("是位图");
        let scale = bitmap.pixelsWide() as f64 / image.size().width;
        let alpha = |x: f64, y: f64| {
            bitmap.colorAtX_y((x * scale) as isize, (y * scale) as isize).expect("在图里").alphaComponent()
        };
        assert!(alpha(7.0, 7.0) > 0.9, "方块");
        assert!(alpha(11.5, 11.5) > 0.7, "交点");
        assert!(alpha(11.5, 15.5) < 0.1 && alpha(15.5, 11.5) < 0.1, "十字线");
        assert!(alpha(5.5, 2.5) < 0.1 && alpha(2.5, 5.5) < 0.1, "刻度");
        assert!(alpha(0.2, 0.2) < 0.1, "圆角外");
    }

    #[test]
    fn shape_does_not_depend_on_state() {
        let a = model(&state());
        let other = MenuState {
            visible: false,
            tool: Tool::Overlay,
            loupe: false,
            has_design: true,
            grid_label: "网格：8pt 方格".into(),
            grid_on: true,
            toolbar_collapsed: true,
            toolbar_hidden: true,
            clothesline_shown: false,
            update: Some("9.9.9".into()),
        };
        let b = model(&other);
        let shape = |m: &[Entry]| m.iter().map(|e| matches!(e, Entry::Separator)).collect::<Vec<_>>();
        assert_eq!(shape(&a), shape(&b));
        assert_ne!(a, b);
    }

    #[test]
    fn current_tool_is_checked_only_when_visible() {
        let m = model(&state());
        let tool = |t| find(&m, MenuCommand::Run(Command::SelectTool(t))).checked;
        assert_eq!(tool(Tool::Vertical), Some(true));
        assert_eq!(tool(Tool::Pointer), Some(false));
        let hidden = model(&MenuState { visible: false, ..state() });
        assert_eq!(find(&hidden, MenuCommand::Run(Command::SelectTool(Tool::Vertical))).checked, Some(false));
        assert_eq!(find(&hidden, MenuCommand::Run(Command::ToggleVisible)).title, "显示全部标注");
    }

    #[test]
    fn overlay_tool_needs_a_design() {
        let overlay = MenuCommand::Run(Command::SelectTool(Tool::Overlay));
        assert!(!find(&model(&state()), overlay.clone()).enabled);
        assert!(find(&model(&MenuState { has_design: true, ..state() }), overlay).enabled);
    }

    #[test]
    fn menu_reaches_the_app_when_toolbar_is_gone() {
        let m = model(&MenuState { toolbar_collapsed: true, ..state() });
        assert_eq!(find(&m, MenuCommand::RecallToolbar).title, "展开工具栏并移回主屏");
        for command in [
            MenuCommand::OpenSettings,
            MenuCommand::ToggleLogin,
            MenuCommand::OpenWelcome,
            MenuCommand::ExportDiagnostics,
            MenuCommand::OpenThirdPartyLicenses,
            MenuCommand::CheckUpdates,
            MenuCommand::Run(Command::Quit),
        ] {
            assert!(find(&m, command.clone()).enabled, "{command:?}");
        }
        assert_eq!(find(&m, MenuCommand::ToggleLogin).checked, None, "开机启动的勾向系统查，不归模型");
        // 工具栏隐藏后只能从菜单栏调回来
        assert_eq!(find(&model(&state()), MenuCommand::ToggleToolbar).title, "隐藏工具栏");
        let hidden = model(&MenuState { toolbar_hidden: true, ..state() });
        assert_eq!(find(&hidden, MenuCommand::ToggleToolbar).title, "显示工具栏");
        assert!(find(&hidden, MenuCommand::ToggleToolbar).enabled);
        assert_eq!(find(&hidden, MenuCommand::ToggleClothesline).title, "隐藏晾衣绳");
        let hidden = model(&MenuState { clothesline_shown: false, ..state() });
        assert_eq!(find(&hidden, MenuCommand::ToggleClothesline).title, "显示晾衣绳");
    }

    #[test]
    fn recent_pins_is_available_without_an_overlay_or_toolbar() {
        let menu = model(&MenuState { toolbar_hidden: true, ..state() });
        assert!(menu.iter().any(|entry| matches!(entry, Entry::RecentPins(_))));
    }

    #[test]
    fn clicked_tags_map_back_to_commands() {
        let m = model(&state());
        let quit =
            m.iter().position(|e| matches!(e, Entry::Item(i) if i.command == Some(MenuCommand::Run(Command::Quit))));
        let separator = m.iter().position(|e| matches!(e, Entry::Separator)).unwrap() as isize;
        let tags = [0, separator, quit.unwrap() as isize, 999, -1].map(Click::Root);
        assert_eq!(
            commands_for(&m, &tags),
            vec![MenuCommand::Run(Command::ToggleVisible), MenuCommand::Run(Command::Quit)]
        );
    }

    #[test]
    fn update_item_turns_into_download_when_a_new_version_is_known() {
        let none = model(&state());
        assert_eq!(find(&none, MenuCommand::CheckUpdates).title, "检查更新…");
        let newer = model(&MenuState { update: Some("0.6.0".into()), ..state() });
        assert_eq!(find(&newer, MenuCommand::DownloadUpdate).title, "下载 Onspec 0.6.0…");
        assert!(items(&newer).iter().all(|i| i.command != Some(MenuCommand::CheckUpdates)));
    }
}
