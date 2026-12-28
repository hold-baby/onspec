use super::*;

fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

#[test]
fn reference_lists_every_global_shortcut() {
    for lang in [crate::i18n::Lang::Zh, crate::i18n::Lang::En] {
        let text: String = REFERENCE.iter().map(|(_, body)| body.in_lang(lang)).collect();
        for action in ACTIONS {
            let key = action.default_combo().display();
            assert!(text.contains(&key), "{lang:?} 速查里没有 {} 的 {key}", action.id);
        }
    }
}

#[test]
fn defaults_are_unique_usable_and_round_trip() {
    let mut seen = Vec::new();
    for a in ACTIONS {
        let c = a.default_combo();
        assert!(c.usable(), "{}", a.id);
        assert!(!c.reserved(), "{} 的默认键和按需键撞了", a.id);
        assert!(!seen.contains(&c), "{} 的默认键和别的动作重复", a.id);
        seen.push(c);
        assert_eq!(Combo::decode(&c.encode()), Some(c), "{}", a.id);
    }
    for a in ACTIONS {
        let Some(c) = a.also_combo() else { continue };
        assert!(c.usable() && !c.reserved(), "{} 的备用键不能用", a.id);
        assert!(!seen.contains(&c), "{} 的备用键和别的动作重复", a.id);
        seen.push(c);
    }
    let ids: std::collections::HashSet<_> = ACTIONS.iter().map(|a| a.id).collect();
    assert_eq!(ids.len(), ACTIONS.len(), "id 不能重复");
}

#[test]
fn registered_keys_display_without_making_escape_recordable() {
    for (code, name) in [(Code::Escape, "Esc"), (Code::Backspace, "⌫"), (Code::Tab, "⇥")] {
        assert_eq!(Combo::from_hotkey(HotKey::new(None, code)).display(), name);
    }
    let combo = Combo::decode("ctrl+alt+shift+cmd+KeyK").unwrap();
    assert_eq!(Combo::from_hotkey(combo.hotkey()), combo);
    assert!(Combo::decode("ctrl+Escape").is_none());
}

#[test]
fn display_uses_menu_order() {
    let c = Combo::decode("shift+alt+ctrl+KeyN").unwrap();
    assert_eq!(c.display(), "⌃⌥⇧N");
    assert_eq!(Combo::decode("cmd+shift+Digit2").unwrap().display(), "⇧⌘2");
    assert_eq!(Combo::decode("ctrl+alt+Backspace").unwrap().display(), "⌃⌥⌫");
    assert_eq!(Combo::decode("ctrl+alt+Nope"), None);
    assert_eq!(Combo::decode("ctrl+alt"), None);
}

#[test]
fn usable_needs_ctrl_or_alt_or_cmd_plus_more_or_function_key() {
    let usable = |s: &str| Combo::decode(s).unwrap().usable();
    assert!(usable("ctrl+KeyX"));
    assert!(usable("alt+KeyX"));
    assert!(usable("cmd+shift+Digit2"));
    assert!(usable("F1"));
    assert!(!usable("cmd+KeyC"), "会抢走各应用的 ⌘C");
    assert!(!usable("shift+KeyA"));
    assert!(!usable("KeyA"));
}

#[test]
fn overrides_replace_defaults_and_bad_ones_fall_back() {
    let b = Bindings::resolve(&map(&[
        ("capture", "ctrl+cmd+KeyA"),
        ("quit", ""),
        ("grid", "garbage"),
        ("unit", "cmd+KeyU"),
    ]));
    assert_eq!(b.get("capture").map(Combo::display).as_deref(), Some("⌃⌘A"));
    assert_eq!(b.get("quit"), None, "空串是停用");
    assert_eq!(b.get("grid").map(Combo::display).as_deref(), Some("⌃⌥G"), "写错回落默认");
    assert_eq!(b.get("unit").map(Combo::display).as_deref(), Some("⌃⌥U"), "不能当全局键的回落默认");
    // 退出停用；截图改了键，备用键 ⌃⌥S 跟着失效，只剩识别文字、设计稿两个备用键
    assert_eq!(b.table().len(), ACTIONS.len() - 1 + 2);
    let b = Bindings::resolve(&map(&[("capture", "shift+cmd+KeyZ"), ("grid", "alt+cmd+KeyS")]));
    assert_eq!(b.get("capture").map(Combo::display).as_deref(), Some("F1"), "⇧⌘Z 是编辑工具的重做");
    assert_eq!(b.get("grid").map(Combo::display).as_deref(), Some("⌃⌥G"), "⌥⌘S 是截图模式的保存");
}

#[test]
fn duplicates_fall_back_to_default_or_off() {
    // 用户把截图改成 ⌃⌥E（指针键的默认值）：用户设的优先，指针键没有备用键，停用
    let b = Bindings::resolve(&map(&[("capture", "ctrl+alt+KeyE")]));
    assert_eq!(b.get("capture").map(Combo::display).as_deref(), Some("⌃⌥E"));
    assert_eq!(b.get("toggle-edit"), None);
    // 两个都抢 ⌃⌥X：后一个回落默认
    let b = Bindings::resolve(&map(&[("capture", "ctrl+alt+KeyX"), ("grid", "ctrl+alt+KeyX")]));
    assert_eq!(b.get("capture").map(Combo::display).as_deref(), Some("⌃⌥X"));
    assert_eq!(b.get("grid").map(Combo::display).as_deref(), Some("⌃⌥G"));
    assert_eq!(b.owner_of(Combo::decode("ctrl+alt+KeyX").unwrap(), "grid").map(|a| a.id), Some("capture"));
}

/// 截图工具常见的默认键。
#[test]
fn capture_defaults_follow_common_tools() {
    let b = Bindings::defaults();
    for (id, key) in [
        ("capture", "F1"),
        ("quick-capture", "⇧F1"),
        ("pin-clipboard", "F3"),
        ("design", "⇧F3"),
        ("capture-text", "F4"),
        ("capture-text-copy", "⇧F4"),
    ] {
        assert_eq!(b.get(id).map(Combo::display).as_deref(), Some(key), "{id}");
    }
}

#[test]
fn old_capture_keys_keep_working_until_the_action_is_rebound() {
    let also = |b: &Bindings, id: &str| b.also(id).map(Combo::display);
    let has = |b: &Bindings, text: &str, command: Command| {
        b.table().contains(&(Combo::decode(text).unwrap().hotkey(), command))
    };
    let b = Bindings::defaults();
    assert_eq!(also(&b, "capture").as_deref(), Some("⌃⌥S"));
    assert!(has(&b, "F1", Command::Export) && has(&b, "ctrl+alt+KeyS", Command::Export));
    assert!(has(&b, "ctrl+alt+KeyT", Command::Ocr) && has(&b, "ctrl+alt+KeyO", Command::ToggleDesign));
    // 改了键：备用键一起放掉
    let b = Bindings::resolve(&map(&[("capture", "ctrl+cmd+KeyA")]));
    assert_eq!(also(&b, "capture"), None);
    assert!(!has(&b, "ctrl+alt+KeyS", Command::Export));
    // 停用了也一样
    assert_eq!(also(&Bindings::resolve(&map(&[("capture", "")])), "capture"), None);
    // 别的动作占用了备用键：归别的动作
    let b = Bindings::resolve(&map(&[("grid", "ctrl+alt+KeyS")]));
    assert_eq!((also(&b, "capture"), b.get("capture").map(Combo::display).as_deref()), (None, Some("F1")));
    assert!(has(&b, "ctrl+alt+KeyS", Command::CycleGrid) && !has(&b, "ctrl+alt+KeyS", Command::Export));
    // 升级前就把 F1 给了别的动作：不抢，截图退回原来的 ⌃⌥S
    let b = Bindings::resolve(&map(&[("grid", "F1")]));
    assert_eq!(b.get("grid").map(Combo::display).as_deref(), Some("F1"));
    assert_eq!(b.get("capture").map(Combo::display).as_deref(), Some("⌃⌥S"));
}

#[test]
fn groups_are_contiguous() {
    let mut seen: Vec<Group> = Vec::new();
    for a in ACTIONS {
        if seen.last() != Some(&a.group) {
            assert!(!seen.contains(&a.group), "{:?} 被拆成了两段", a.group);
            seen.push(a.group);
        }
    }
    assert_eq!(seen, Group::ALL);
}

#[test]
fn fill_swaps_changed_keys_only_and_never_splits_longer_ones() {
    let defaults = Bindings::defaults();
    assert_eq!(defaults.fill("按 F1 截图"), "按 F1 截图");
    let b = Bindings::resolve(&map(&[("capture", "ctrl+cmd+KeyA"), ("capture-previous", "")]));
    assert_eq!(b.fill("F1 截图，⌃⌥⇧S 再截，⌃⌥L 隐藏"), "⌃⌘A 截图，未设置 再截，⌃⌥L 隐藏");
    // 改成别的动作的默认写法也不会被二次替换
    let b = Bindings::resolve(&map(&[("unit", "ctrl+alt+KeyX"), ("grid", "ctrl+alt+KeyU")]));
    assert_eq!(b.fill("⌃⌥U / ⌃⌥G"), "⌃⌥X / ⌃⌥U");
}

#[test]
fn fill_leaves_text_that_only_looks_like_a_function_key() {
    let b = Bindings::resolve(&map(&[("capture", "ctrl+cmd+KeyA"), ("quick-capture", "ctrl+cmd+KeyB")]));
    assert_eq!(b.fill("已复制 #3F1A2B"), "已复制 #3F1A2B");
    assert_eq!(b.fill("已复制 #F1F1F1，F12、⌥F1"), "已复制 #F1F1F1，F12、⌥F1");
    assert_eq!(b.fill("F1/⇧F1（F1）"), "⌃⌘A/⌃⌘B（⌃⌘A）");
}

#[test]
fn key_codes_map_to_combos() {
    assert_eq!(Combo::from_code("KeyS", true, true, false, false).map(Combo::display).as_deref(), Some("⌃⌥S"));
    assert_eq!(Combo::from_code("F5", false, false, false, false).map(Combo::display).as_deref(), Some("F5"));
    assert_eq!(Combo::from_code("IntlBackslash", true, true, false, false), None);
    // 物理键：⇧2 就是 ⇧ 加数字键 2
    assert_eq!(Combo::from_code("Digit2", true, true, true, false).map(Combo::display).as_deref(), Some("⌃⌥⇧2"));
    assert_eq!(Combo::from_code("Slash", false, false, true, true).map(Combo::display).as_deref(), Some("⇧⌘/"));
}

#[test]
fn recorded_keys() {
    let combo = |r: Option<Recorded>| match r {
        Some(Recorded::Combo(c)) => Some(c.encode()),
        _ => None,
    };
    // ⌃⌥K
    assert_eq!(combo(recorded("KeyK", "k", true, true, false, false)).as_deref(), Some("ctrl+alt+KeyK"));
    // QWERTZ 的 Z 在美式 Y 键位置，存档和显示都跟随物理键。
    let Some(Recorded::Combo(y)) = recorded("KeyY", "z", true, true, false, false) else { panic!() };
    assert_eq!(y.encode(), "ctrl+alt+KeyY");
    assert_eq!(y.display(), "⌃⌥Y");
    // ⇧1：键盘布局给的是「!」，录的是数字键 1
    assert_eq!(combo(recorded("Digit1", "!", true, false, true, false)).as_deref(), Some("ctrl+shift+Digit1"));
    assert_eq!(recorded("Escape", "Escape", false, false, false, false), Some(Recorded::Cancel));
    assert_eq!(recorded("Backspace", "Backspace", false, false, false, false), Some(Recorded::Clear));
    // 带修饰键的 Esc 不是取消，认不出就是 Unknown
    assert_eq!(recorded("Escape", "Escape", true, false, false, false), Some(Recorded::Unknown("Escape".into())));
    // 只按了修饰键：等下一个键
    assert_eq!(recorded("ShiftLeft", "Shift", false, false, true, false), None);
    assert_eq!(recorded("MetaRight", "Meta", false, false, false, true), None);
    assert_eq!(recorded("IntlBackslash", "§", true, true, false, false), Some(Recorded::Unknown("§".into())));
}

#[test]
fn measurement_reference_uses_explicit_tool_instead_of_control() {
    let (_, help) = REFERENCE.iter().find(|(title, _)| title.zh == "测距").unwrap();
    assert!(!help.zh.contains('⌃'), "测距应由主动选择工具触发");
    assert!(!help.en.contains('⌃'), "英文说明也不能提示按 Ctrl 测距");
    assert!(help.zh.contains('M'));
    assert!(help.en.contains('M'));
    let (_, boxes) = REFERENCE.iter().find(|(title, _)| title.zh == "测量框").unwrap();
    assert!(!boxes.zh.contains('⌃'));
    assert!(!boxes.en.contains('⌃'));
}

#[test]
fn clashes_with_window_managers_are_listed() {
    let clashes = window_manager_clashes(&Bindings::defaults());
    for key in ["⌃⌥E", "⌃⌥T", "⌃⌥G", "⌃⌥R", "⌃⌥U", "⌃⌥⌫"] {
        assert!(clashes.iter().any(|c| c == key), "{key}");
    }
    assert!(!clashes.iter().any(|c| c == "⌃⌥S" || c == "⌃⌥A" || c == "⌃⌥⇧U" || c == "⌃⌥Z"));
    let b = Bindings::resolve(&map(&[("toggle-edit", "ctrl+alt+KeyX")]));
    assert!(!window_manager_clashes(&b).iter().any(|c| c == "⌃⌥E"));
}
