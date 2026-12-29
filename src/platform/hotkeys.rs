//! 全局快捷键。覆盖层和工具栏都是非激活面板、拿不到键盘焦点，所以键盘操作全部走系统级热键：
//! 常驻的只有 ⌃⌥ 组合；其余键只在「接管鼠标的工具」下注册，切回指针立即归还给其他应用。
//! 不用 ⌃+方向键：它和系统切换桌面冲突（xScope 因此把微调改成了 ⌥+方向键）。

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

use crate::ruler::Tool;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    /// 显示 / 隐藏所有标注。
    ToggleVisible,
    /// 指针 ↔ 上一次用的编辑工具。
    ToggleEdit,
    /// 指针 ↔ 标注工具的直达键。
    ToggleAnnotate,
    CycleUnit,
    /// 长度缩放系数：不缩放 → @2x → @3x → 75% → 50%。
    CycleLengthScale,
    ClearAll,
    /// ⌘⌫：标注工具下只清空标注，截图模式里只清空这张截图上画的，其余编辑工具同 `ClearAll`。
    ClearDrawings,
    /// 只清空屏幕标注（工具栏垃圾桶右键、菜单栏）。
    ClearAnnotations,
    Quit,
    /// 回到指针工具。
    Escape,
    CycleTool,
    SelectTool(Tool),
    /// 方向键：放大镜锁定时移采样点，选中线时微调线，否则移光标。`big` 为按住 ⇧。
    Arrow(i8, i8, bool),
    DeleteSelected,
    /// ⌘C：复制测量结果；叠加工具下复制图片，截图模式里复制选区。
    Copy,
    CopyColor,
    /// ⇧C：循环取色格式。
    CycleColorFormat,
    /// C：记住 / 清除对比色。
    ToggleColorRef,
    Undo,
    Redo,
    LockLoupe,
    /// 显示 / 隐藏放大镜。
    ToggleLoupe,
    /// Return：在光标处执行当前工具的单击。
    Commit,
    ToggleDesign,
    CycleGrid,
    /// 进入 / 退出截图模式。
    Export,
    /// 截上一次截过的区域。
    RepeatRegion,
    /// 光标所在的整屏直接存成文件，不进截图模式。
    QuickCapture,
    /// 进入截图模式，选好区域就识别文字（OCR）。
    Ocr,
    /// 同 `Ocr`，识别完直接复制文字，不弹结果框。
    OcrCopy,
    /// 截图模式：识别选区里的文字。
    CaptureOcr,
    /// 标注工具：切换标注种类（1–9）。
    AnnotateKind(u8),
    /// 截图模式的快捷确认：`save` 为 ⌘S（复制并一定存文件），否则只复制；`padded` 为按住 ⌥（四周加边距）。
    /// 边距由按的是哪个键决定，不看轮询到的修饰键：按键事件排队到 tick 处理时 ⌥ 可能已经松开。
    CaptureConfirm {
        save: bool,
        padded: bool,
    },
    /// 截图模式 ⌘T：把选区钉到屏幕上，作为设计稿叠加。
    CapturePin,
    /// 截图模式 ⌘A：选中光标所在的整屏。
    CaptureScreen,
    /// 截图模式 R：选中上次截过的区域。
    CaptureLast,
    /// 截图模式 ⌘R：输入数值定选区大小。
    CaptureSize,
    /// 截图模式 ⌘W / ⌘Q：直接退出截图（不像 Esc 那样一级一级退）。
    CaptureCancel,
    /// 剪贴板里的图片或文字钉到屏幕上（全局 F3；编辑工具下也可以 ⌘V）。
    PasteDesign,
    /// 叠加工具 ⌘W：关闭叠着的图。
    CloseDesign,
    /// 叠加工具 ⌘S：把叠着的图存成文件。
    SaveDesign,
    /// 叠加工具 ⌘O：识别叠着的图里的文字。
    DesignOcr,
    /// 截图模式：空格。拖动中按住它移动选区，状态靠轮询物理按键；注册它只是为了不让空格落到前台应用里。
    CaptureSpace,
    /// 叠加工具：透明度设成 n×10%（0 表示 100%）。
    Opacity(u8),
    ToggleDifference,
    CycleDesignScale,
    /// 参考线贴到光标下的窗口 / 解除（跟着窗口走）。
    BindWindow,
    /// 弹输入框：按数值放线，选中线时改它的位置。
    PlaceExact,
    /// 弹输入框：按偏移复制选中的线。
    Duplicate,
    /// 弹输入框：在两条平行线之间等分放线。
    Split,
    /// 弹参考线方案框：保存 / 切换 / 删除。
    Schemes,
    NextScheme,
}

/// 按需注册的键组。按优先级排列：同一个键在几组里都有时，取排在前面的、开着的那一组的命令。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GroupId {
    /// 截图模式。
    Capture = 0,
    /// 叠加工具：数字、D、S、⌘W / ⌘S / ⌘O 太常用，不能在其他编辑工具下也抢走。
    Overlay = 1,
    /// 标注工具：数字 1–9 切种类（和叠加工具的数字是同一批键，不会同时开着）。
    Annotate = 2,
    /// 接管鼠标的工具（和截图模式）下的通用编辑键。
    Edit = 3,
}

const GROUPS: usize = 4;

#[derive(Default)]
struct Group {
    keys: HashMap<u32, Command>,
    active: bool,
}

/// 命令表：常驻键一张，各键组各一张。同一个键可以在不同组里表示不同命令（截图模式的 A、叠加工具的数字），
/// 按开着的组查，所以不能合成一张「键 → 命令」表。纯数据（单测）。
#[derive(Default)]
struct Table {
    global: HashMap<u32, Command>,
    groups: [Group; GROUPS],
}

impl Table {
    /// 开着的组里应该注册的键。
    fn wanted(&self) -> HashSet<u32> {
        self.groups.iter().filter(|g| g.active).flat_map(|g| g.keys.keys().copied()).collect()
    }

    /// 按键事件对应的命令：常驻键优先，其次按优先级找开着的组。所在的组都已关掉时返回 None：
    /// 是注销前按下、注销后才取出的，按键本该给别的应用（见 `Ruler::follow_frontmost`），不能再当命令执行。
    /// `groups_ok` 为 false 时只认常驻键（菜单栏菜单开着时按的 Esc / 方向键是给菜单的）。
    fn resolve(&self, id: u32, groups_ok: bool) -> Option<Command> {
        if let Some(command) = self.global.get(&id) {
            return Some(*command);
        }
        if !groups_ok {
            return None;
        }
        self.groups.iter().filter(|g| g.active).find_map(|g| g.keys.get(&id).copied())
    }
}

/// 按需键组：只在接管鼠标的工具 / 叠加工具 / 标注工具 / 截图模式下注册（见 `Ruler::sync_keys`）。纯数据。
fn on_demand() -> [(GroupId, Vec<(HotKey, Command)>); GROUPS] {
    let shift = Some(Modifiers::SHIFT);
    let (cmd, shift_cmd) = (Some(Modifiers::SUPER), Some(Modifiers::SHIFT | Modifiers::SUPER));
    let mut edit = vec![
        (HotKey::new(None, Code::Escape), Command::Escape),
        (HotKey::new(None, Code::Tab), Command::CycleTool),
        (HotKey::new(None, Code::KeyV), Command::SelectTool(Tool::Vertical)),
        (HotKey::new(None, Code::KeyH), Command::SelectTool(Tool::Horizontal)),
        (HotKey::new(None, Code::KeyB), Command::SelectTool(Tool::Box)),
        (HotKey::new(None, Code::KeyM), Command::SelectTool(Tool::Measure)),
        (HotKey::new(None, Code::KeyO), Command::SelectTool(Tool::Overlay)),
        (HotKey::new(None, Code::KeyN), Command::SelectTool(Tool::Annotate)),
        (HotKey::new(None, Code::Backspace), Command::DeleteSelected),
        (HotKey::new(None, Code::Delete), Command::DeleteSelected),
        (HotKey::new(cmd, Code::Backspace), Command::ClearDrawings),
        (HotKey::new(cmd, Code::Delete), Command::ClearDrawings),
        (HotKey::new(None, Code::Enter), Command::Commit),
        // 测距工具里 ⇧ / ⌥ + Return = ⇧ / ⌥ + 单击（元素框、四边参考线）
        (HotKey::new(shift, Code::Enter), Command::Commit),
        (HotKey::new(Some(Modifiers::ALT), Code::Enter), Command::Commit),
        (HotKey::new(cmd, Code::KeyC), Command::Copy),
        (HotKey::new(shift_cmd, Code::KeyC), Command::CopyColor),
        (HotKey::new(None, Code::KeyC), Command::ToggleColorRef),
        (HotKey::new(shift, Code::KeyC), Command::CycleColorFormat),
        (HotKey::new(cmd, Code::KeyZ), Command::Undo),
        (HotKey::new(shift_cmd, Code::KeyZ), Command::Redo),
        (HotKey::new(cmd, Code::KeyY), Command::Redo),
        (HotKey::new(None, Code::KeyZ), Command::ToggleLoupe),
        (HotKey::new(cmd, Code::KeyL), Command::LockLoupe),
        (HotKey::new(cmd, Code::KeyV), Command::PasteDesign),
    ];
    let digits = [
        Code::Digit0,
        Code::Digit1,
        Code::Digit2,
        Code::Digit3,
        Code::Digit4,
        Code::Digit5,
        Code::Digit6,
        Code::Digit7,
        Code::Digit8,
        Code::Digit9,
    ];
    let mut overlay = vec![
        (HotKey::new(None, Code::KeyD), Command::ToggleDifference),
        (HotKey::new(None, Code::KeyS), Command::CycleDesignScale),
        (HotKey::new(cmd, Code::KeyW), Command::CloseDesign),
        (HotKey::new(cmd, Code::KeyS), Command::SaveDesign),
        (HotKey::new(cmd, Code::KeyO), Command::DesignOcr),
    ];
    let mut annotate = Vec::new();
    let mut capture_digits = Vec::new();
    for (n, code) in digits.into_iter().enumerate() {
        overlay.push((HotKey::new(None, code), Command::Opacity(n as u8)));
        if (1..=9).contains(&n) {
            annotate.push((HotKey::new(None, code), Command::AnnotateKind(n as u8)));
            // 截图模式里选好区域后同样用 1–9（或 ⌘1–9）选标注种类
            capture_digits.push((HotKey::new(None, code), Command::AnnotateKind(n as u8)));
            capture_digits.push((HotKey::new(cmd, code), Command::AnnotateKind(n as u8)));
        }
    }
    let alt = Some(Modifiers::ALT);
    let alt_cmd = Some(Modifiers::ALT | Modifiers::SUPER);
    let mut capture = vec![
        (HotKey::new(cmd, Code::KeyS), Command::CaptureConfirm { save: true, padded: false }),
        // 确认时按住 ⌥ 加边距：热键按修饰键精确匹配，⌥⌘C / ⌥⌘S 要单独注册
        (HotKey::new(alt_cmd, Code::KeyC), Command::CaptureConfirm { save: false, padded: true }),
        (HotKey::new(alt_cmd, Code::KeyS), Command::CaptureConfirm { save: true, padded: true }),
        (HotKey::new(None, Code::KeyT), Command::CaptureOcr),
        (HotKey::new(cmd, Code::KeyO), Command::CaptureOcr),
        (HotKey::new(cmd, Code::KeyT), Command::CapturePin),
        (HotKey::new(cmd, Code::KeyA), Command::CaptureScreen),
        (HotKey::new(None, Code::KeyR), Command::CaptureLast),
        (HotKey::new(cmd, Code::KeyR), Command::CaptureSize),
        (HotKey::new(cmd, Code::KeyW), Command::CaptureCancel),
        (HotKey::new(cmd, Code::KeyQ), Command::CaptureCancel),
    ];
    capture.extend(capture_digits);
    // 拖动中常同时按着 ⇧（正方形）/ ⌥（从中心），每种组合都要注册才吞得掉空格。
    // 不注册 ⌘ 空格：那是 Spotlight，截图模式里抢走它得不偿失
    for mods in [None, shift, alt, Some(Modifiers::SHIFT | Modifiers::ALT)] {
        capture.push((HotKey::new(mods, Code::Space), Command::CaptureSpace));
    }
    for (code, dx, dy) in
        [(Code::ArrowLeft, -1, 0), (Code::ArrowRight, 1, 0), (Code::ArrowUp, 0, -1), (Code::ArrowDown, 0, 1)]
    {
        edit.push((HotKey::new(None, code), Command::Arrow(dx, dy, false)));
        edit.push((HotKey::new(shift, code), Command::Arrow(dx, dy, true)));
    }
    // 截图模式里 W A S D 等同方向键（左手移动、右手不离鼠标）
    for (code, dx, dy) in [(Code::KeyA, -1, 0), (Code::KeyD, 1, 0), (Code::KeyW, 0, -1), (Code::KeyS, 0, 1)] {
        capture.push((HotKey::new(None, code), Command::Arrow(dx, dy, false)));
        capture.push((HotKey::new(shift, code), Command::Arrow(dx, dy, true)));
    }

    [(GroupId::Edit, edit), (GroupId::Overlay, overlay), (GroupId::Annotate, annotate), (GroupId::Capture, capture)]
}

/// 这个组合是不是按需键组里的键（⇧⌘Z 重做、⌥⌘S 截图保存等）：常驻键不能改成它们，
/// 否则常驻键优先（`Table::resolve`），编辑工具里的那个键就没了。
pub fn is_on_demand(key: &HotKey) -> bool {
    on_demand().iter().any(|(_, keys)| keys.iter().any(|(k, _)| k == key))
}

/// 保存最近一次实际注册失败的键。退出工具或暂停录键不代表注册已经恢复。
#[derive(Default)]
struct Failures(Vec<HotKey>);

impl Failures {
    fn record(&mut self, key: HotKey, success: bool) {
        if success {
            self.0.retain(|k| *k != key);
        } else if !self.0.contains(&key) {
            self.0.push(key);
            self.0.sort_unstable_by_key(HotKey::id);
        }
    }
}

pub struct Hotkeys {
    manager: GlobalHotKeyManager,
    table: Table,
    /// 所有按需键的 id → HotKey（注册 / 注销要用 HotKey 本身）。
    hotkeys: HashMap<u32, HotKey>,
    /// 现在注册着的按需键。
    registered: HashSet<u32>,
    failures: Failures,
    /// 配置的常驻键，包含失败项，录键结束时一起重试。
    global: Vec<HotKey>,
    /// 设置窗口在录键：什么都不注册（见 `suspend`）。
    suspended: bool,
}

impl Hotkeys {
    /// 必须在主线程创建（Carbon 热键挂在主线程的事件循环上）。`global` 是常驻键（`shortcuts::Bindings::table`，用户可改）。
    pub fn new(global: &[(HotKey, Command)]) -> Result<Self> {
        let manager = GlobalHotKeyManager::new()?;
        let mut table = Table::default();
        let mut hotkeys = HashMap::new();
        for (id, keys) in on_demand() {
            for (key, command) in keys {
                hotkeys.insert(key.id(), key);
                table.groups[id as usize].keys.insert(key.id(), command);
            }
        }
        let mut this = Self {
            manager,
            table,
            hotkeys,
            failures: Failures::default(),
            registered: HashSet::new(),
            global: Vec::new(),
            suspended: false,
        };
        this.set_global(global);
        Ok(this)
    }

    pub fn failures(&self) -> &[HotKey] {
        &self.failures.0
    }

    fn unregister_globals(&self) {
        for &key in &self.global {
            if !self.failures.0.contains(&key)
                && let Err(err) = self.manager.unregister(key)
            {
                log::warn!("全局快捷键 {key:?} 注销失败：{err}");
            }
        }
    }

    fn register_globals(&mut self) {
        for &key in &self.global {
            let result = self.manager.register(key);
            self.failures.record(key, result.is_ok());
            if let Err(err) = result {
                log::warn!("全局快捷键 {key:?} 注册失败：{err}");
            }
        }
    }

    /// Carbon 非独占，注册成功也不代表与其他应用没有冲突。
    pub fn set_global(&mut self, global: &[(HotKey, Command)]) {
        if !self.suspended {
            self.unregister_globals();
        }
        self.global = global.iter().map(|(key, _)| *key).collect();
        self.failures.0.retain(|k| self.hotkeys.contains_key(&k.id()) || self.global.contains(k));
        self.table.global = global.iter().map(|(key, command)| (key.id(), *command)).collect();
        if !self.suspended {
            self.register_globals();
        }
    }

    /// 正在录键。
    pub fn suspended(&self) -> bool {
        self.suspended
    }

    /// 录键期间暂停所有快捷键，结束后按最新配置恢复。
    pub fn suspend(&mut self, on: bool) {
        if self.suspended == on {
            return;
        }
        self.suspended = on;
        if on {
            self.unregister_globals();
            for id in self.registered.drain() {
                let key = self.hotkeys[&id];
                if let Err(err) = self.manager.unregister(key) {
                    log::warn!("暂停快捷键 {key:?} 失败：{err}");
                }
            }
        } else {
            self.register_globals();
            self.sync_registered();
        }
    }

    pub fn set_edit_keys(&mut self, active: bool) {
        self.set(GroupId::Edit, active);
    }

    pub fn set_overlay_keys(&mut self, active: bool) {
        self.set(GroupId::Overlay, active);
    }

    pub fn set_annotate_keys(&mut self, active: bool) {
        self.set(GroupId::Annotate, active);
    }

    pub fn set_capture_keys(&mut self, active: bool) {
        self.set(GroupId::Capture, active);
    }

    /// 开关一组，然后按「开着的组要哪些键」增量注册 / 注销：同一个键在两组里时，
    /// 关一组、开另一组的先后顺序不会把另一组还要用的键注销掉。
    fn set(&mut self, group: GroupId, active: bool) {
        if self.table.groups[group as usize].active == active {
            return;
        }
        self.table.groups[group as usize].active = active;
        if !self.suspended {
            self.sync_registered();
        }
    }

    /// 按「开着的组要哪些键」增量注册 / 注销。
    fn sync_registered(&mut self) {
        let wanted = self.table.wanted();
        // 逐个处理：register_all 遇到第一个失败就停，后面的键会全部没注册
        for id in self.registered.difference(&wanted).copied().collect::<Vec<_>>() {
            if let Err(err) = self.manager.unregister(self.hotkeys[&id]) {
                log::warn!("快捷键 {:?} 注销失败：{err}", self.hotkeys[&id]);
            }
            self.registered.remove(&id);
        }
        for id in wanted.difference(&self.registered).copied().collect::<Vec<_>>() {
            let key = self.hotkeys[&id];
            let result = self.manager.register(key);
            self.failures.record(key, result.is_ok());
            match result {
                Ok(()) => {
                    self.registered.insert(id);
                }
                Err(err) => log::warn!("按需快捷键 {:?} 注册失败：{err}", self.hotkeys[&id]),
            }
        }
    }

    /// 取出自上次以来的按键事件：(命令, 是否按下)。Carbon 热键按住不会自动重复，
    /// 所以松开事件也要交出去，由调用方自己做长按连发。
    /// `edit_ok` 为 false 时连编辑键、叠加工具键的事件也丢掉（菜单栏菜单开着时按的 Esc / 方向键是给菜单的）。
    pub fn poll(&self, edit_ok: bool) -> Vec<(Command, bool)> {
        let receiver = GlobalHotKeyEvent::receiver();
        std::iter::from_fn(|| receiver.try_recv().ok())
            .filter_map(|e| self.table.resolve(e.id, edit_ok).map(|c| (c, e.state == HotKeyState::Pressed)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registration_failures_are_deduplicated_and_clear_individually() {
        let edit = HotKey::new(None, Code::Escape);
        let global = HotKey::new(Some(Modifiers::CONTROL), Code::KeyL);
        let mut failures = Failures::default();
        failures.record(global, false);
        failures.record(edit, false);
        failures.record(edit, false);
        assert_eq!(failures.0.len(), 2);
        failures.record(global, true);
        assert_eq!(failures.0, [edit]);
        failures.record(edit, true);
        assert!(failures.0.is_empty());
    }

    fn table() -> (Table, u32, u32, u32) {
        let (a, v, l) = (HotKey::new(None, Code::KeyA), HotKey::new(None, Code::KeyV), HotKey::new(None, Code::KeyL));
        let mut t = Table::default();
        t.global.insert(l.id(), Command::ToggleVisible);
        t.groups[GroupId::Edit as usize].keys.insert(v.id(), Command::SelectTool(Tool::Vertical));
        t.groups[GroupId::Edit as usize].keys.insert(a.id(), Command::Escape);
        t.groups[GroupId::Capture as usize].keys.insert(a.id(), Command::CapturePin);
        (t, a.id(), v.id(), l.id())
    }

    /// 同一组里一个键只能有一个命令：后写的会悄悄盖掉前面的。
    #[test]
    fn keys_are_unique_within_a_group() {
        for (group, keys) in on_demand() {
            let ids: HashSet<u32> = keys.iter().map(|(k, _)| k.id()).collect();
            assert_eq!(ids.len(), keys.len(), "{group:?}");
        }
    }

    /// 截图模式的键位和常见截图工具一致（⌃ 在 macOS 上是 ⌘）。
    #[test]
    fn capture_keys_follow_common_tools() {
        let groups = on_demand();
        // 截图模式下「截图」「编辑」两组同时开着，截图组优先
        let find = |mods: Option<Modifiers>, code: Code| {
            let key = HotKey::new(mods, code);
            [GroupId::Capture, GroupId::Edit].into_iter().find_map(|want| {
                let (_, keys) = groups.iter().find(|(id, _)| *id == want)?;
                keys.iter().find(|(k, _)| *k == key).map(|(_, c)| *c)
            })
        };
        let (cmd, shift) = (Some(Modifiers::SUPER), Some(Modifiers::SHIFT));
        let shift_cmd = Some(Modifiers::SHIFT | Modifiers::SUPER);
        for (mods, code, command) in [
            (None, Code::Enter, Command::Commit),
            (None, Code::Escape, Command::Escape),
            (cmd, Code::KeyC, Command::Copy),
            (cmd, Code::KeyS, Command::CaptureConfirm { save: true, padded: false }),
            (cmd, Code::KeyT, Command::CapturePin),
            (cmd, Code::KeyO, Command::CaptureOcr),
            (shift_cmd, Code::KeyC, Command::CopyColor),
            (cmd, Code::KeyR, Command::CaptureSize),
            (cmd, Code::KeyA, Command::CaptureScreen),
            (None, Code::KeyR, Command::CaptureLast),
            (cmd, Code::KeyZ, Command::Undo),
            (shift_cmd, Code::KeyZ, Command::Redo),
            (cmd, Code::KeyY, Command::Redo),
            (cmd, Code::KeyW, Command::CaptureCancel),
            (cmd, Code::KeyQ, Command::CaptureCancel),
            (None, Code::Delete, Command::DeleteSelected),
            (None, Code::KeyW, Command::Arrow(0, -1, false)),
            (shift, Code::KeyD, Command::Arrow(1, 0, true)),
            (cmd, Code::Digit1, Command::AnnotateKind(1)),
            (cmd, Code::Digit9, Command::AnnotateKind(9)),
        ] {
            assert_eq!(find(mods, code), Some(command), "{mods:?} {code:?}");
        }
    }

    #[test]
    fn same_key_resolves_by_active_group_priority() {
        let (mut t, a, _, _) = table();
        assert_eq!(t.resolve(a, true), None, "两组都关着：丢掉");
        t.groups[GroupId::Edit as usize].active = true;
        assert_eq!(t.resolve(a, true), Some(Command::Escape), "只开编辑组");
        t.groups[GroupId::Capture as usize].active = true;
        assert_eq!(t.resolve(a, true), Some(Command::CapturePin), "截图模式排在前面");
        t.groups[GroupId::Edit as usize].active = false;
        assert_eq!(t.resolve(a, true), Some(Command::CapturePin));
    }

    #[test]
    fn events_of_inactive_groups_are_dropped() {
        let (mut t, _, v, l) = table();
        t.groups[GroupId::Edit as usize].active = true;
        assert_eq!(t.resolve(v, true), Some(Command::SelectTool(Tool::Vertical)), "开着的组照常执行");
        t.groups[GroupId::Edit as usize].active = false;
        assert_eq!(t.resolve(v, true), None, "注销后才取出的事件丢掉");
        assert_eq!(t.resolve(l, true), Some(Command::ToggleVisible), "常驻键总在");
        t.groups[GroupId::Edit as usize].active = true;
        assert_eq!(t.resolve(v, false), None, "菜单开着时编辑键丢掉");
        assert_eq!(t.resolve(l, false), Some(Command::ToggleVisible), "常驻键不受影响");
    }

    #[test]
    fn wanted_is_union_of_active_groups() {
        let (mut t, a, v, l) = table();
        assert!(t.wanted().is_empty());
        t.groups[GroupId::Capture as usize].active = true;
        assert_eq!(t.wanted(), HashSet::from([a]), "共用的键关了编辑组也还要");
        t.groups[GroupId::Edit as usize].active = true;
        assert_eq!(t.wanted(), HashSet::from([a, v]));
        assert!(!t.wanted().contains(&l), "常驻键不归它管");
    }
}
