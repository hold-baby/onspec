//! 全局快捷键表：每个全局动作的 id、默认键、命令。
//! 用户在设置窗口里改键，存进 `settings.hotkeys`（动作 id → `"ctrl+alt+KeyS"`，空串表示停用）。
//!
//! 界面文案里照写默认键（如「⌃⌥S」），显示前过 `fill` 换成当前绑定：漏接的地方只会显示默认键，不会露出占位符。
//! 所以默认键的写法必须和 `display` 一致（修饰键按 ⌃⌥⇧⌘ 的顺序），并且各动作互不相同（单测保证）。

use std::collections::BTreeMap;
use std::sync::RwLock;

use global_hotkey::hotkey::{Code, HotKey, Modifiers};

use crate::i18n::T;
use crate::platform::hotkeys::Command;

const CTRL: u8 = 1;
const ALT: u8 = 2;
const SHIFT: u8 = 4;
const CMD: u8 = 8;

/// 设置窗口快捷键页的分组。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Capture,
    Pins,
    Tools,
    Guides,
    General,
}

impl Group {
    pub const ALL: [Group; 5] = [Group::Capture, Group::Pins, Group::Tools, Group::Guides, Group::General];

    pub fn title(self) -> T {
        match self {
            Group::Capture => T::new("截图与识别", "Capture & Text"),
            Group::Pins => T::new("钉图与设计稿", "Pins & Designs"),
            Group::Tools => T::new("工具与显示", "Tools & Display"),
            Group::Guides => T::new("参考线", "Guides"),
            Group::General => T::new("通用", "General"),
        }
    }
}

/// 一个全局动作。
pub struct Action {
    /// 存档里的键名，改了会丢掉用户的设置：只加不改。
    pub id: &'static str,
    pub command: Command,
    pub label: T,
    pub group: Group,
    mods: u8,
    code: Code,
    /// 备用键：没改过这个动作时和默认键一起注册。截图类的默认键是 F 键，
    /// Mac 键盘的 F 键默认是亮度、音量，要按着 fn，所以原来的 ⌃⌥ 组合继续可用。
    also: Option<(u8, Code)>,
}

const fn action(id: &'static str, group: Group, command: Command, label: T, mods: u8, code: Code) -> Action {
    Action { id, command, label, group, mods, code, also: None }
}

impl Action {
    const fn or(self, mods: u8, code: Code) -> Action {
        Action { also: Some((mods, code)), ..self }
    }
}

/// 全部全局动作，设置窗口按这个顺序、按组列出（同一组要连着写）。截图、识别、钉图的默认键用截图工具常见的一套；
/// 其余是 ⌃⌥ 组合，和窗口管理工具撞的几个（⌃⌥E 等）保留原样，设置窗口里检测到它们在运行时提示改键（见 `window_manager_clashes`）。
pub const ACTIONS: &[Action] = &[
    action("capture", Group::Capture, Command::Export, T::new("截图", "Capture"), 0, Code::F1)
        .or(CTRL | ALT, Code::KeyS),
    action(
        "quick-capture",
        Group::Capture,
        Command::QuickCapture,
        T::new("快速截图：光标所在屏直接存成文件", "Quick capture: save this display straight to a file"),
        SHIFT,
        Code::F1,
    ),
    action(
        "capture-previous",
        Group::Capture,
        Command::RepeatRegion,
        T::new("再截一次上次的区域", "Capture the last area again"),
        CTRL | ALT | SHIFT,
        Code::KeyS,
    ),
    action("capture-text", Group::Capture, Command::Ocr, T::new("识别文字", "Recognize text"), 0, Code::F4)
        .or(CTRL | ALT, Code::KeyT),
    action(
        "capture-text-copy",
        Group::Capture,
        Command::OcrCopy,
        T::new("识别文字并直接复制", "Recognize text and copy it"),
        SHIFT,
        Code::F4,
    ),
    action(
        "pin-clipboard",
        Group::Pins,
        Command::PasteDesign,
        T::new("把剪贴板里的图片或文字钉到屏幕", "Pin the clipboard image or text"),
        0,
        Code::F3,
    ),
    action(
        "design",
        Group::Pins,
        Command::ToggleDesign,
        T::new("显示 / 隐藏钉图和设计稿", "Show / hide pins and the design"),
        SHIFT,
        Code::F3,
    )
    .or(CTRL | ALT, Code::KeyO),
    action(
        "toggle-edit",
        Group::Tools,
        Command::ToggleEdit,
        T::new("指针 ↔ 上次的编辑工具", "Pointer ↔ last editing tool"),
        CTRL | ALT,
        Code::KeyE,
    ),
    action(
        "annotate",
        Group::Tools,
        Command::ToggleAnnotate,
        T::new("标注工具（再按回到指针）", "Annotate tool (again for Pointer)"),
        CTRL | ALT,
        Code::KeyA,
    ),
    action(
        "clear",
        Group::Tools,
        Command::ClearAll,
        T::new("清空线、框和标注", "Clear guides, boxes and annotations"),
        CTRL | ALT,
        Code::Backspace,
    ),
    action(
        "toggle-visible",
        Group::Tools,
        Command::ToggleVisible,
        T::new("显示 / 隐藏全部标注", "Show / hide all markings"),
        CTRL | ALT,
        Code::KeyL,
    ),
    action(
        "magnifier",
        Group::Tools,
        Command::ToggleLoupe,
        T::new("打开 / 关闭放大镜", "Magnifier on / off"),
        CTRL | ALT,
        Code::KeyZ,
    ),
    action("grid", Group::Tools, Command::CycleGrid, T::new("切换网格", "Cycle grids"), CTRL | ALT, Code::KeyG),
    action("unit", Group::Tools, Command::CycleUnit, T::new("切换单位", "Cycle units"), CTRL | ALT, Code::KeyU),
    action(
        "length-scale",
        Group::Tools,
        Command::CycleLengthScale,
        T::new("切换长度缩放", "Cycle length scale"),
        CTRL | ALT | SHIFT,
        Code::KeyU,
    ),
    action(
        "bind-window",
        Group::Guides,
        Command::BindWindow,
        T::new("参考线贴到窗口", "Attach guides to window"),
        CTRL | ALT,
        Code::KeyW,
    ),
    action(
        "place",
        Group::Guides,
        Command::PlaceExact,
        T::new("按数值放线", "Place guide at a value"),
        CTRL | ALT,
        Code::KeyP,
    ),
    action(
        "duplicate",
        Group::Guides,
        Command::Duplicate,
        T::new("按偏移复制参考线", "Duplicate guide at an offset"),
        CTRL | ALT,
        Code::KeyR,
    ),
    action(
        "split",
        Group::Guides,
        Command::Split,
        T::new("两条线之间等分", "Split between two guides"),
        CTRL | ALT,
        Code::KeyM,
    ),
    action("schemes", Group::Guides, Command::Schemes, T::new("参考线方案", "Guide sets"), CTRL | ALT, Code::KeyN),
    action(
        "next-scheme",
        Group::Guides,
        Command::NextScheme,
        T::new("下一个参考线方案", "Next guide set"),
        CTRL | ALT | SHIFT,
        Code::KeyN,
    ),
    action("quit", Group::General, Command::Quit, T::new("退出 Onspec", "Quit Onspec"), CTRL | ALT, Code::KeyQ),
];

/// 一个组合键：修饰键位（`CTRL` 等）和键。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Combo {
    mods: u8,
    code: Code,
}

const MOD_FLAGS: [(u8, Modifiers); 4] =
    [(CTRL, Modifiers::CONTROL), (ALT, Modifiers::ALT), (SHIFT, Modifiers::SHIFT), (CMD, Modifiers::SUPER)];

impl Combo {
    pub(crate) fn from_hotkey(key: HotKey) -> Self {
        let mods = MOD_FLAGS.into_iter().filter(|(_, flag)| key.mods.contains(*flag)).fold(0, |m, (bit, _)| m | bit);
        Self { mods, code: key.key }
    }

    pub fn hotkey(self) -> HotKey {
        let mut m = Modifiers::empty();
        for (bit, flag) in MOD_FLAGS {
            if self.mods & bit != 0 {
                m |= flag;
            }
        }
        HotKey::new(Some(m), self.code)
    }

    /// 「⌃⌥S」：修饰键按 macOS 菜单的顺序 ⌃⌥⇧⌘。
    pub fn display(self) -> String {
        let mut out = String::new();
        for (bit, sign) in [(CTRL, '⌃'), (ALT, '⌥'), (SHIFT, '⇧'), (CMD, '⌘')] {
            if self.mods & bit != 0 {
                out.push(sign);
            }
        }
        // Esc 仅在编辑和截图时注册，不能加入可录入的 KEYS。
        out.push_str(if self.code == Code::Escape { "Esc" } else { key(self.code).map_or("?", |k| k.label) });
        out
    }

    /// 存档写法：`"ctrl+alt+shift+cmd+KeyS"`。
    pub fn encode(self) -> String {
        let mut parts: Vec<&str> = [(CTRL, "ctrl"), (ALT, "alt"), (SHIFT, "shift"), (CMD, "cmd")]
            .into_iter()
            .filter(|(bit, _)| self.mods & bit != 0)
            .map(|(_, name)| name)
            .collect();
        parts.push(key(self.code).map_or("", |k| k.name));
        parts.join("+")
    }

    pub fn decode(text: &str) -> Option<Combo> {
        let mut mods = 0;
        let mut code = None;
        for part in text.split('+').map(str::trim) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => mods |= CTRL,
                "alt" | "option" => mods |= ALT,
                "shift" => mods |= SHIFT,
                "cmd" | "command" | "super" => mods |= CMD,
                _ => code = Some(KEYS.iter().find(|k| k.name.eq_ignore_ascii_case(part))?.code),
            }
        }
        Some(Combo { mods, code: code? })
    }

    /// 设置窗口录到的一次按键：NSH 键事件的物理键 `code`（W3C 写法，`"KeyA"`、`"Digit1"`）和修饰键。认不出的键返回 None。
    /// 按物理键认，和全局快捷键（也按物理键注册）一致：⇧1 就是 ⇧ 加数字键 1，不会变成「!」；
    /// 非美式布局（AZERTY 的数字、QWERTZ 的 Y / Z）界面上写的是美式键帽，见 README 已知限制。
    pub fn from_code(code: &str, ctrl: bool, alt: bool, shift: bool, cmd: bool) -> Option<Combo> {
        let code = KEYS.iter().find(|k| k.name == code)?.code;
        let mods = [(ctrl, CTRL), (alt, ALT), (shift, SHIFT), (cmd, CMD)]
            .into_iter()
            .filter(|(on, _)| *on)
            .fold(0, |m, (_, bit)| m | bit);
        Some(Combo { mods, code })
    }

    /// F1–F12：Mac 键盘默认要按着 fn 才是它们（见 `mac::function_keys_are_standard`）。
    pub fn is_function_key(self) -> bool {
        key(self.code).is_some_and(|k| k.name.starts_with('F') && k.name.len() <= 3)
    }

    /// 能不能当全局快捷键：要带 ⌃ 或 ⌥，或 ⌘ 加别的修饰键，或者是 F 键。只带 ⌘ / ⇧ 的会抢走各应用自己的键（⌘C、⇧A）。
    pub fn usable(self) -> bool {
        self.mods & (CTRL | ALT) != 0 || (self.mods & CMD != 0 && self.mods & !CMD != 0) || self.is_function_key()
    }

    /// ⌥（可带 ⇧）加可打印键会截走其他应用的字符输入。仅限制新录入，旧存档仍按 usable 解析。
    pub(super) fn interferes_with_typing(self) -> bool {
        self.mods & !SHIFT == ALT && !self.is_function_key() && self.menu_key().0.chars().any(|ch| !ch.is_control())
    }

    /// 这个组合在编辑工具 / 截图模式里另有用处（⇧⌘Z 重做、⌥⌘S 截图保存…）：常驻键不能占用它。
    pub fn reserved(self) -> bool {
        crate::platform::hotkeys::is_on_demand(&self.hotkey())
    }

    /// 菜单栏菜单右侧显示的键：(键等价字符, ⌃⌥⇧⌘ 位)。字母要小写，否则菜单会理解成要按 ⇧。
    pub fn menu_key(self) -> (&'static str, u8) {
        (key(self.code).map_or("", |k| k.menu), self.mods)
    }

    pub const fn ctrl(m: u8) -> bool {
        m & CTRL != 0
    }
    pub const fn alt(m: u8) -> bool {
        m & ALT != 0
    }
    pub const fn shift(m: u8) -> bool {
        m & SHIFT != 0
    }
    pub const fn cmd(m: u8) -> bool {
        m & CMD != 0
    }
}

/// 设置窗口录键时按下的一个键。界面框架的按键先在窗口里换成它（`recorded`）。
#[derive(Clone, Debug, PartialEq)]
pub enum Recorded {
    /// 不带修饰键的 Esc：取消录键。
    Cancel,
    /// 不带修饰键的 ⌫ / ⌦：停用这个动作。
    Clear,
    Combo(Combo),
    /// 认不出的键（键名），不能当快捷键。
    Unknown(String),
}

/// 录键时的一次按下（NSH 键事件：物理键 `code`、键盘布局给的 `key`、修饰键）换成 `Recorded`。
/// 只按了修饰键（还没按完）时返回 None，等下一个键。
pub fn recorded(code: &str, key: &str, ctrl: bool, alt: bool, shift: bool, cmd: bool) -> Option<Recorded> {
    let plain = !(ctrl || alt || shift || cmd);
    match code {
        "Escape" if plain => Some(Recorded::Cancel),
        "Backspace" | "Delete" if plain => Some(Recorded::Clear),
        _ => match Combo::from_code(code, ctrl, alt, shift, cmd) {
            Some(combo) => Some(Recorded::Combo(combo)),
            None if MODIFIER_KEYS.contains(&key) || MODIFIER_KEYS.iter().any(|m| code.starts_with(m)) => None,
            None => {
                Some(Recorded::Unknown(if key.is_empty() || key == "Unidentified" { code } else { key }.to_owned()))
            }
        },
    }
}

/// 修饰键自己的键名（NSH 把修饰键的按下也报成键事件，`code` 是 `"ShiftLeft"` 这样带左右的）。
const MODIFIER_KEYS: [&str; 7] = ["Shift", "Control", "Alt", "Meta", "CapsLock", "Fn", "OS"];

impl Action {
    pub fn default_combo(&self) -> Combo {
        Combo { mods: self.mods, code: self.code }
    }

    fn also_combo(&self) -> Option<Combo> {
        self.also.map(|(mods, code)| Combo { mods, code })
    }
}

/// 一个键：存档名（W3C code，也是 NSH 键事件的 `code`）、界面上的写法、菜单键等价字符（空串表示菜单里不显示；
/// F 键是 AppKit 的 `NSF1FunctionKey` 等私有区字符）。
struct Key {
    name: &'static str,
    label: &'static str,
    menu: &'static str,
    code: Code,
}

const fn k(name: &'static str, label: &'static str, menu: &'static str, code: Code) -> Key {
    Key { name, label, menu, code }
}

const KEYS: &[Key] = &[
    k("KeyA", "A", "a", Code::KeyA),
    k("KeyB", "B", "b", Code::KeyB),
    k("KeyC", "C", "c", Code::KeyC),
    k("KeyD", "D", "d", Code::KeyD),
    k("KeyE", "E", "e", Code::KeyE),
    k("KeyF", "F", "f", Code::KeyF),
    k("KeyG", "G", "g", Code::KeyG),
    k("KeyH", "H", "h", Code::KeyH),
    k("KeyI", "I", "i", Code::KeyI),
    k("KeyJ", "J", "j", Code::KeyJ),
    k("KeyK", "K", "k", Code::KeyK),
    k("KeyL", "L", "l", Code::KeyL),
    k("KeyM", "M", "m", Code::KeyM),
    k("KeyN", "N", "n", Code::KeyN),
    k("KeyO", "O", "o", Code::KeyO),
    k("KeyP", "P", "p", Code::KeyP),
    k("KeyQ", "Q", "q", Code::KeyQ),
    k("KeyR", "R", "r", Code::KeyR),
    k("KeyS", "S", "s", Code::KeyS),
    k("KeyT", "T", "t", Code::KeyT),
    k("KeyU", "U", "u", Code::KeyU),
    k("KeyV", "V", "v", Code::KeyV),
    k("KeyW", "W", "w", Code::KeyW),
    k("KeyX", "X", "x", Code::KeyX),
    k("KeyY", "Y", "y", Code::KeyY),
    k("KeyZ", "Z", "z", Code::KeyZ),
    k("Digit0", "0", "0", Code::Digit0),
    k("Digit1", "1", "1", Code::Digit1),
    k("Digit2", "2", "2", Code::Digit2),
    k("Digit3", "3", "3", Code::Digit3),
    k("Digit4", "4", "4", Code::Digit4),
    k("Digit5", "5", "5", Code::Digit5),
    k("Digit6", "6", "6", Code::Digit6),
    k("Digit7", "7", "7", Code::Digit7),
    k("Digit8", "8", "8", Code::Digit8),
    k("Digit9", "9", "9", Code::Digit9),
    k("Minus", "-", "-", Code::Minus),
    k("Equal", "=", "=", Code::Equal),
    k("BracketLeft", "[", "[", Code::BracketLeft),
    k("BracketRight", "]", "]", Code::BracketRight),
    k("Semicolon", ";", ";", Code::Semicolon),
    k("Quote", "'", "'", Code::Quote),
    k("Comma", ",", ",", Code::Comma),
    k("Period", ".", ".", Code::Period),
    k("Slash", "/", "/", Code::Slash),
    k("Backslash", "\\", "\\", Code::Backslash),
    k("Backquote", "`", "`", Code::Backquote),
    k("Space", "Space", " ", Code::Space),
    k("Enter", "↩", "\r", Code::Enter),
    k("Tab", "⇥", "\t", Code::Tab),
    k("Backspace", "⌫", "\u{8}", Code::Backspace),
    k("Delete", "⌦", "", Code::Delete),
    k("ArrowLeft", "←", "", Code::ArrowLeft),
    k("ArrowRight", "→", "", Code::ArrowRight),
    k("ArrowUp", "↑", "", Code::ArrowUp),
    k("ArrowDown", "↓", "", Code::ArrowDown),
    k("F1", "F1", "\u{f704}", Code::F1),
    k("F2", "F2", "\u{f705}", Code::F2),
    k("F3", "F3", "\u{f706}", Code::F3),
    k("F4", "F4", "\u{f707}", Code::F4),
    k("F5", "F5", "\u{f708}", Code::F5),
    k("F6", "F6", "\u{f709}", Code::F6),
    k("F7", "F7", "\u{f70a}", Code::F7),
    k("F8", "F8", "\u{f70b}", Code::F8),
    k("F9", "F9", "\u{f70c}", Code::F9),
    k("F10", "F10", "\u{f70d}", Code::F10),
    k("F11", "F11", "\u{f70e}", Code::F11),
    k("F12", "F12", "\u{f70f}", Code::F12),
];

fn key(code: Code) -> Option<&'static Key> {
    KEYS.iter().find(|k| k.code == code)
}

/// 每个动作当前的键（与 `ACTIONS` 同序）；None 表示停用。
#[derive(Clone, Debug, PartialEq)]
pub struct Bindings {
    keys: Vec<Option<Combo>>,
    /// 现在有效的备用键（`Action::also`）：动作用着默认键、备用键没被别的动作占用时才有。
    also: Vec<Option<Combo>>,
}

impl Bindings {
    pub fn defaults() -> Self {
        Self::resolve(&BTreeMap::new())
    }

    /// 存档里的改键覆盖默认值；写错的、不能当全局键的、和前面改过的撞了的回落默认，写进日志。
    /// 先定改过的、再填默认键：新版本多出来的默认键撞上用户自己设的键时，用户设的优先，默认的那个改用备用键（没有就停用）。
    pub fn resolve(overrides: &BTreeMap<String, String>) -> Self {
        let mut keys: Vec<Option<Combo>> = vec![None; ACTIONS.len()];
        let mut settled = vec![false; ACTIONS.len()];
        for (i, a) in ACTIONS.iter().enumerate() {
            match overrides.get(a.id).map(String::as_str) {
                None => {}
                Some("") => settled[i] = true,
                Some(text) => match Combo::decode(text).filter(|c| c.usable() && !c.reserved()) {
                    Some(c) if keys.contains(&Some(c)) => {
                        log::warn!("快捷键 {} 和前面的动作撞了（{}），用默认值", a.id, c.display());
                    }
                    Some(c) => {
                        keys[i] = Some(c);
                        settled[i] = true;
                    }
                    None => {
                        log::warn!("快捷键 {} 的设置 {text:?} 认不出来、不能当全局键或和编辑键撞了，用默认值", a.id);
                    }
                },
            }
        }
        for (i, a) in ACTIONS.iter().enumerate().filter(|(i, _)| !settled[*i]) {
            keys[i] =
                [Some(a.default_combo()), a.also_combo()].into_iter().flatten().find(|c| !keys.contains(&Some(*c)));
            if keys[i] != Some(a.default_combo()) {
                let now = keys[i].map(Combo::display);
                log::warn!("快捷键 {} 的默认键 {} 被别的动作占用，改用 {now:?}", a.id, a.default_combo().display());
            }
        }
        let also = ACTIONS
            .iter()
            .zip(&keys)
            .map(|(a, now)| {
                a.also_combo().filter(|also| *now == Some(a.default_combo()) && !keys.contains(&Some(*also)))
            })
            .collect();
        Self { keys, also }
    }

    pub fn get(&self, id: &str) -> Option<Combo> {
        ACTIONS.iter().position(|a| a.id == id).and_then(|i| self.keys[i])
    }

    /// 动作 `id` 现在有效的备用键。
    pub fn also(&self, id: &str) -> Option<Combo> {
        ACTIONS.iter().position(|a| a.id == id).and_then(|i| self.also[i])
    }

    /// 要注册的全局热键（含备用键）。
    pub fn table(&self) -> Vec<(HotKey, Command)> {
        let pair = |(a, c): (&Action, &Option<Combo>)| c.map(|c| (c.hotkey(), a.command));
        ACTIONS.iter().zip(&self.keys).filter_map(pair).chain(ACTIONS.iter().zip(&self.also).filter_map(pair)).collect()
    }

    /// 已经绑给别的动作的同一个键（录键时查重）。备用键不算：别的动作要用时直接让出来。
    pub fn owner_of(&self, combo: Combo, except: &str) -> Option<&'static Action> {
        ACTIONS.iter().zip(&self.keys).find(|(a, c)| a.id != except && **c == Some(combo)).map(|(a, _)| a)
    }

    /// 有没有动作绑着 F 键（Mac 键盘上要不要提醒按 fn）。
    pub fn uses_function_keys(&self) -> bool {
        self.keys.iter().flatten().any(|c| c.is_function_key())
    }

    /// 把文案里的默认键换成当前绑定（停用的写「未设置」）。一次扫描、每处取最长匹配：
    /// 「⌃⌥⇧S」不会被当成「⌃⌥」+「⇧S」，换上去的键也不会再被换一次。
    pub fn fill(&self, text: &str) -> String {
        let changed: Vec<(String, String)> = ACTIONS
            .iter()
            .zip(&self.keys)
            .filter(|(a, c)| **c != Some(a.default_combo()))
            .map(|(a, c)| {
                let now = c.map_or_else(|| crate::tr!("未设置", "not set").to_owned(), Combo::display);
                (a.default_combo().display(), now)
            })
            .collect();
        if changed.is_empty() {
            return text.to_owned();
        }
        let defaults: Vec<(String, bool)> =
            ACTIONS.iter().map(|a| (a.default_combo().display(), a.default_combo().is_function_key())).collect();
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        let mut before = None;
        while let Some(c) = rest.chars().next() {
            // 先找最长的默认键（任何动作的），只有改过的才替换：没改的那个照抄，也不会被拆开
            let longest = defaults
                .iter()
                .filter(|(d, f_key)| rest.starts_with(d.as_str()) && (!f_key || stands_alone(before, &rest[d.len()..])))
                .max_by_key(|(d, _)| d.len());
            let used = match longest {
                Some((d, _)) => {
                    match changed.iter().find(|(from, _)| from == d) {
                        Some((_, to)) => out.push_str(to),
                        None => out.push_str(d),
                    }
                    d.len()
                }
                None => {
                    out.push(c);
                    c.len_utf8()
                }
            };
            before = rest[..used].chars().next_back();
            rest = &rest[used..];
        }
        out
    }
}

/// 文案里的「F1」前后是不是都断开了：`F12`、`⌥F1`、颜色 `#3F1A2B` 里的不是快捷键 F1。
fn stands_alone(before: Option<char>, after: &str) -> bool {
    let joins = |c: char| c.is_ascii_alphanumeric() || "#⌃⌥⇧⌘".contains(c);
    !before.is_some_and(joins) && !after.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
}

/// 设置窗口「快捷键」页「全部快捷键」的内容（只读）：分类标题 + 用「·」隔开的条目，每条显示成一行。
/// 写的是默认键，显示前过 `Bindings::fill` 换成当前绑定；可改的全局键都要在这里出现（单测保证）。
pub const REFERENCE: &[(T, T)] = &[
    (
        T::new("截图", "Capture"),
        T::new(
            "F1 或相机按钮进入截图 · ⇧F1 光标所在屏直接存成文件 · ⌃⌥⇧S 再截上次的区域 · 悬停高亮元素，滚轮或 Tab 换大一级 / 小一级，单击选中 · 拖动框选（按住 ⇧ 正方形、⌥ 从中心、空格移动、⌘ 关吸附） · ⌥ 单击放参考线（加 ⇧ 放横线），按住 ⌥ 也能拖动、双击删除已有的线 · 没选时 Return 截高亮的目标、⌘A 选整屏、R 选上次的区域、C 复制光标处的颜色",
            "F1 or the camera button starts a capture · ⇧F1 saves this display straight to a file · ⌃⌥⇧S recaptures the last region · hover highlights an element; scroll or Tab for a larger / smaller target, click to select · drag a region (hold ⇧ square, ⌥ from center, Space to move, ⌘ turns off Snap) · ⌥-click places a guide (⇧ for a horizontal one); hold ⌥ to drag or double-click-delete one · before selecting: Return captures the highlighted target, ⌘A selects the full screen, R the last region, C copies the color under the cursor",
        ),
    ),
    (
        T::new("截图确认", "Finishing a capture"),
        T::new(
            "选好后拖手柄调整 · ←↑↓→ 或 W A S D 移动 1 像素（⇧ 10pt） · ⌘R 输入大小 · Return / 双击确认：复制，并按设置存文件（⌥Return 四周加边距） · ⌘C 只复制 · ⌘S 存文件 · ⌘T 或中键钉到屏幕 · 屏幕上的参考线、测量框、标注会一起截进去，不想要就先 ⌃⌥L 隐藏 · 右键 / Esc 一级一级退 · ⌘W 直接退出截图",
            "Drag the handles to adjust · ←↑↓→ or W A S D move 1 pixel (⇧ 10pt) · ⌘R enters a size · Return / double-click confirms: copies, and saves as set in Settings (⌥Return adds padding) · ⌘C copies only · ⌘S saves a file · ⌘T or middle-click pins it on screen · guides, boxes and annotations on screen are included; hide them first with ⌃⌥L to leave them out · right-click / Esc steps back · ⌘W leaves capture",
        ),
    ),
    (
        T::new("截图上画标注", "Drawing on a capture"),
        T::new(
            "1–9（或 ⌘1–9）矩形、椭圆、直线、箭头、画笔、荧光笔、马赛克、文字、序号 · 滚轮改粗细、⌥ 滚轮改透明度、⇧ 滚轮改矩形圆角 · 单击选中后拖动、←↑↓→ 或 W A S D 微调、⌫ 删除 · ⌘⌫ 清空截图上的标注 · ⌘Z 撤销、⇧⌘Z / ⌘Y 重做",
            "1–9 (or ⌘1–9): rectangle, ellipse, line, arrow, pen, highlighter, pixelate, text, number · scroll changes weight, ⌥-scroll opacity, ⇧-scroll rectangle corners · click to select, then drag, ←↑↓→ or W A S D to nudge, ⌫ deletes · ⌘⌫ clears the drawings on this capture · ⌘Z undo, ⇧⌘Z / ⌘Y redo",
        ),
    ),
    (
        T::new("识别文字", "Recognize text"),
        T::new(
            "F4 选一块区域识别文字（可先改再复制） · ⇧F4 识别并直接复制 · 截图时 ⌘O 或 T 识别选区、⇧⌘C 识别并直接复制",
            "F4 selects an area and recognizes its text (edit before copying) · ⇧F4 recognizes and copies · while capturing, ⌘O or T recognizes the selection, ⇧⌘C recognizes and copies",
        ),
    ),
    (
        T::new("钉图与叠加", "Pins & overlay"),
        T::new(
            "F3 把剪贴板里的图片或文字钉到屏幕（编辑工具下 ⌘V 也行） · ⇧F3 显示 / 隐藏 · 也可以把 PNG 拖到工具栏，或截图时 ⌘T · O 叠加工具：拖动 / 方向键微调、滚轮缩放、⌥ 滚轮或 1–9、0 调透明度、D 差异、S 切 @1x/2x/3x · ⌘C 复制、⌘S 存文件、⌘O 识别文字 · 双击、Esc 或 ⌘W 关闭钉图",
            "F3 pins the clipboard image or text (⌘V in an editing tool works too) · ⇧F3 show / hide · or drag a PNG onto the toolbar, or press ⌘T while capturing · O Overlay tool: drag / arrow keys to nudge, scroll to zoom, ⌥-scroll or 1–9, 0 for opacity, D Difference mode, S switches @1x/2x/3x · ⌘C copies, ⌘S saves, ⌘O recognizes text · double-click, Esc or ⌘W closes a pin",
        ),
    ),
    (
        T::new("工具", "Tools"),
        T::new(
            "V 竖线 · H 横线 · B 框选 · M 测距 · N 标注 · O 叠加 · Esc 回到指针（穿透） · Tab 循环 · ⌃⌥E 指针 ↔ 上次的工具 · ⌃⌥A 直接进标注 · ⌘Tab 切到别的应用时自动回指针",
            "V vertical · H horizontal · B box · M measure · N annotate · O overlay · Esc back to Pointer (click-through) · Tab cycles · ⌃⌥E Pointer ↔ last tool · ⌃⌥A straight to Annotate · ⌘Tab to another app returns to Pointer",
        ),
    ),
    (
        T::new("标注", "Annotate"),
        T::new(
            "N 或 ⌃⌥A 标注工具：1 矩形 2 椭圆 3 直线 4 箭头 5 画笔 6 荧光笔 7 马赛克 8 文字 9 序号（面板里选颜色、粗细） · 滚轮改粗细、⌥ 滚轮改透明度、⇧ 滚轮改矩形圆角 · ⇧ 正方形 / 45° · 单击选中后拖动、←↑↓→ 微调、⌫ 或右键删除，双击文字修改 · ⌘⌫ 清空全部标注 · 标注任何工具下都显示，退出 Onspec 就没了",
            "N or ⌃⌥A Annotate tool: 1 rectangle 2 ellipse 3 line 4 arrow 5 pen 6 highlighter 7 pixelate 8 text 9 number (pick color and weight in the panel) · scroll changes weight, ⌥-scroll opacity, ⇧-scroll rectangle corners · ⇧ square / 45° · click to select, then drag, ←↑↓→ nudge, ⌫ or right-click deletes, double-click text to edit · ⌘⌫ clears all annotations · annotations show in every tool and are gone when you quit Onspec",
        ),
    ),
    (
        T::new("放大镜", "Magnifier"),
        T::new(
            "⌃⌥Z 打开 / 关闭（编辑工具下和截图时按 Z 也行） · 滚轮切换倍率 · ⌘L 锁定（方向键移动采样点） · 没选中线时方向键把光标移 1 个物理像素，Return 在该处单击",
            "⌃⌥Z on / off (just Z in an editing tool or while capturing) · scroll to change zoom · ⌘L locks (arrow keys move the sample point) · with no guide selected, arrow keys move the cursor 1 device pixel and Return clicks there",
        ),
    ),
    (
        T::new("放线", "Place"),
        T::new(
            "单击放线（按住 ⇧ 反向），和相邻线的距离标在单击处 · 拖动距离的数字沿线挪开，单击复制 · 拖动线移动 · 双击或右键删除 · 选中后 ←↑↓→ 微调 1pt（⇧ 10pt） · ⌫ 删除选中",
            "Click to place a guide (hold ⇧ for the other axis); its distance to the next guide shows where you clicked · drag that number along the guide, or click it to copy · drag a guide to move it · double-click or right-click to delete · when selected, ←↑↓→ nudge 1pt (⇧ 10pt) · ⌫ deletes",
        ),
    ),
    (
        T::new("测量框", "Boxes"),
        T::new(
            "B 框选工具：拖空白处画框 · 拖框内移动 · 拖边或角改大小（吸附边缘） · 单击框选中，←↑↓→ 微调、⌫ 删除 · 选中后悬停另一个框看两者间距（测距工具下也可量到元素） · 按住 ⌥ 在框里画新框 · ⌘ 单击框直接截这个框",
            "B Box tool: drag on empty space to draw · drag inside to move · drag an edge or corner to resize (snaps to edges) · click to select, ←↑↓→ nudge, ⌫ delete · with one selected, hover another box to see the gap (the Measure tool also measures to elements) · hold ⌥ to draw inside a box · ⌘-click a box to capture it",
        ),
    ),
    (
        T::new("测距", "Measure"),
        T::new(
            "M 选择测距工具 · 单击固定 · ⇧ 单击量元素框 · ⌥ 单击沿元素四边生成参考线",
            "M selects the Measure tool · click to pin · ⇧-click measures an element · ⌥-click adds guides along an element's edges",
        ),
    ),
    (
        T::new("参考线", "Guides"),
        T::new(
            "⌃⌥W 贴到光标下的窗口（跟着窗口走，再按解除） · ⌃⌥P 按数值放线 / 改选中线的位置 · ⌃⌥R 按偏移复制选中线 · ⌃⌥M 在两条线之间等分 · ⌃⌥N 方案（保存 / 切换） · ⌃⌥⇧N 下一个方案",
            "⌃⌥W attach to the window under the cursor (moves with it; press again to detach) · ⌃⌥P place at a value / move the selected guide · ⌃⌥R duplicate the selected guide at an offset · ⌃⌥M split evenly between two guides · ⌃⌥N guide sets (save / switch) · ⌃⌥⇧N next guide set",
        ),
    ),
    (
        T::new("指针工具", "Pointer"),
        T::new(
            "下层应用照常用 · 按住 ⌥ 临时放线（钉着图时也行，可在设置 › 测量里关掉） · 贴着线可直接拖动",
            "Apps underneath work as usual · hold ⌥ to place a guide (also with an image pinned; can be turned off in Settings › Measurement) · drag a guide by grabbing it right on the line",
        ),
    ),
    (
        T::new("复制与取色", "Copy & color"),
        T::new(
            "⌘C 复制最近一次测量 · 单击测量标签复制它 · ⇧⌘C 复制光标处的颜色（sRGB） · ⇧C 切换格式（HEX / rgb / hsl / SwiftUI / UIKit / AppKit / Compose） · C 记住对比色，再取一个颜色看 WCAG 对比度，C 或 Esc 清除",
            "⌘C copies the last measurement · click a measurement label to copy it · ⇧⌘C copies the color under the cursor (sRGB) · ⇧C switches format (HEX / rgb / hsl / SwiftUI / UIKit / AppKit / Compose) · C remembers a color, then pick another to see WCAG contrast; C or Esc clears",
        ),
    ),
    (
        T::new("通用", "General"),
        T::new(
            "⌘Z / ⇧⌘Z 撤销重做 · ⌘⌫ 清空（标注工具下只清空标注） · ⌃⌥⌫ 任何时候清空线、框和标注 · ⌃⌥L 显示 / 隐藏 · ⌃⌥G 切换网格（选中测量框时网格画进框里） · ⌃⌥U 单位 · ⌃⌥⇧U 长度缩放（@2x、75% 等，右键单位按钮也行） · 按住 ⌘ 临时取反吸附 · ⌃⌥Q 退出",
            "⌘Z / ⇧⌘Z undo / redo · ⌘⌫ clear (annotations only, in the Annotate tool) · ⌃⌥⌫ clears guides, boxes and annotations at any time · ⌃⌥L show / hide · ⌃⌥G cycles grids (drawn inside the measurement box when one is selected) · ⌃⌥U units · ⌃⌥⇧U length scale (@2x, 75%, etc.; or right-click the unit button) · hold ⌘ to toggle Snap temporarily · ⌃⌥Q quit",
        ),
    ),
];

/// 速查里的一条单独成行时，英文首字母大写（中文和按键符号原样）。
pub fn sentence(line: &str) -> String {
    let mut chars = line.chars();
    chars.next().map(|first| first.to_ascii_uppercase().to_string() + chars.as_str()).unwrap_or_default()
}

static CURRENT: RwLock<Option<Bindings>> = RwLock::new(None);

/// 启动时和改键后调：之后所有 `fill` / `current` 都按它。
pub fn install(bindings: Bindings) {
    if let Ok(mut current) = CURRENT.write() {
        *current = Some(bindings);
    }
}

pub fn current() -> Bindings {
    CURRENT.read().ok().and_then(|c| c.clone()).unwrap_or_else(Bindings::defaults)
}

/// 界面文案显示前过一遍：默认键换成当前绑定。
pub fn fill(text: &str) -> String {
    current().fill(text)
}

/// 窗口管理工具默认占用的 ⌃⌥ 组合（Rectangle 的推荐默认键，Magnet 是它的子集）：
/// https://github.com/rxhanson/Rectangle/blob/main/Rectangle/WindowAction.swift `alternateDefault`。
const WINDOW_MANAGER_KEYS: &[Code] = &[
    Code::ArrowLeft,
    Code::ArrowRight,
    Code::ArrowUp,
    Code::ArrowDown,
    Code::Enter,
    Code::Equal,
    Code::Minus,
    Code::KeyC,
    Code::Backspace,
    Code::KeyD,
    Code::KeyE,
    Code::KeyF,
    Code::KeyG,
    Code::KeyR,
    Code::KeyT,
    Code::KeyU,
    Code::KeyI,
    Code::KeyJ,
    Code::KeyK,
];

/// 当前绑定里和窗口管理工具默认键撞的（只看 ⌃⌥ 不带别的修饰键的）。撞键时系统不报错，哪边响应说不准。
pub fn window_manager_clashes(bindings: &Bindings) -> Vec<String> {
    bindings
        .keys
        .iter()
        .zip(&bindings.also)
        .flat_map(|(key, also)| [*key, *also])
        .flatten()
        .filter(|c| c.mods == CTRL | ALT && WINDOW_MANAGER_KEYS.contains(&c.code))
        .map(Combo::display)
        .collect()
}

#[cfg(test)]
mod tests;
