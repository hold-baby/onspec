use super::*;
use std::path::PathBuf;

const OFF: SystemState = with_login(LoginState::Off);

const fn with_login(login: LoginState) -> SystemState {
    SystemState { login, screen_recording: true, function_keys: true }
}

fn edit(s: &Settings, key: Key, e: Edit) -> Settings {
    apply(key, s, &OFF, e).0
}

#[test]
fn option_text_input_is_rejected_only_for_new_recordings() {
    use crate::model::shortcuts::Combo;
    let try_key = |text| record("capture", &BTreeMap::new(), Recorded::Combo(Combo::decode(text).unwrap()));
    for text in ["alt+KeyL", "alt+shift+Digit5", "alt+Slash", "alt+Space"] {
        assert!(matches!(try_key(text), Recording::Reject(_)), "{text}");
    }
    for text in ["alt+F5", "alt+ArrowRight", "ctrl+alt+KeyX", "alt+cmd+KeyX"] {
        assert!(matches!(try_key(text), Recording::Save(_)), "{text}");
    }
}

#[test]
fn legacy_option_binding_stays_active_with_an_inline_warning() {
    let mut r = Ruler::new(Default::default(), None);
    let ui = SettingsUi::new(Page::Shortcuts, OFF, None);
    r.settings.hotkeys.insert("capture".into(), "alt+KeyL".into());
    let binding = Bindings::resolve(&r.settings.hotkeys).get("capture").unwrap();
    assert_eq!(binding.encode(), "alt+KeyL");
    let capture = |r: &Ruler| settings_model_for(r, &ui).hotkeys.into_iter().find(|h| h.id == "capture").unwrap();
    for (lang, reason) in [(crate::i18n::Lang::Zh, "输入"), (crate::i18n::Lang::En, "typing")] {
        let row = crate::i18n::with_lang(lang, || capture(&r));
        assert_eq!(row.key, "⌥L");
        assert!(row.message.as_deref().is_some_and(|text| text.contains(reason)));
    }
    r.settings.hotkeys.clear();
    assert!(capture(&r).message.is_none());
}

#[test]
fn shortcut_page_distinguishes_initialization_failure_from_possible_conflicts() {
    let r = Ruler::new(Default::default(), None);
    let ui = SettingsUi::new(Page::Shortcuts, OFF, Some("Rectangle"));
    for (lang, unavailable, possible) in [
        (crate::i18n::Lang::Zh, "初始化失败", "可能"),
        (crate::i18n::Lang::En, "initialization failed", "may conflict"),
    ] {
        let model = crate::i18n::with_lang(lang, || settings_model_for(&r, &ui));
        let warning = model.clash.unwrap();
        assert!(warning.contains(unavailable) && warning.contains(possible), "{warning}");
    }
}

#[test]
fn removing_overlapping_bindings_clears_only_the_possible_conflict() {
    let mut r = Ruler::new(Default::default(), None);
    let ui = SettingsUi::new(Page::Shortcuts, OFF, Some("Rectangle"));
    for action in ACTIONS {
        r.settings.hotkeys.insert(action.id.into(), String::new());
    }
    assert_eq!(settings_model_for(&r, &ui).clash, r.hotkey_warning());
}

#[test]
fn window_model_shows_edits_and_the_row_being_recorded() {
    let mut r = Ruler::new(crate::model::store::Saved::default(), None);
    let mut ui = SettingsUi::new(Page::General, OFF, None);
    let value = |m: &SettingsModel, key: Key| {
        m.sections.iter().flat_map(|s| &s.rows).find(|(item, _)| item.key == key).map(|(_, row)| row.value)
    };
    assert_eq!(value(&settings_model_for(&r, &ui), Key::Unit), Some(Value::Index(0)));
    assert_eq!(r.settings_action(&mut ui, SettingsAction::Edit(Key::Unit, Edit::Pick(2))), None);
    assert_eq!(value(&settings_model_for(&r, &ui), Key::Unit), Some(Value::Index(2)), "改了单位，行跟着变");
    // 换成方格网格：多出方格间距这一行
    assert_eq!(value(&settings_model_for(&r, &ui), Key::GridSpacing), None);
    r.settings_action(&mut ui, SettingsAction::Edit(Key::GridKind, Edit::Pick(1)));
    assert_eq!(value(&settings_model_for(&r, &ui), Key::GridSpacing), Some(Value::Number(8.0)));
    // 选文件夹要窗口层弹框
    let op = r.settings_action(&mut ui, SettingsAction::Edit(Key::ExportTarget, Edit::Pick(1)));
    assert_eq!(op, Some(WindowOp::PickExportFolder));

    let id = ACTIONS[1].id;
    r.settings_action(&mut ui, SettingsAction::ShowPage(Page::Shortcuts));
    r.settings_action(&mut ui, SettingsAction::ToggleRecording(id));
    let recording = |m: &SettingsModel| m.hotkeys.iter().filter(|h| h.recording).map(|h| h.id).collect::<Vec<_>>();
    assert_eq!(recording(&settings_model_for(&r, &ui)), [id]);
    // 录到不能用的键：提示写在正在录的这一行，接着录
    r.settings_action(&mut ui, SettingsAction::Record(Recorded::Unknown("§".into())));
    let model = settings_model_for(&r, &ui);
    let warned: Vec<&str> = model.hotkeys.iter().filter(|h| h.message.is_some()).map(|h| h.id).collect();
    assert_eq!((recording(&model), warned), (vec![id], vec![id]));
    // 切页、换一类看都取消录键：正录的那行已经看不见了
    r.settings_action(&mut ui, SettingsAction::ShowPage(Page::General));
    assert!(recording(&settings_model_for(&r, &ui)).is_empty());
    r.settings_action(&mut ui, SettingsAction::ToggleRecording(id));
    let tools = ShortcutsView { group: Group::Tools, ..Default::default() };
    r.settings_action(&mut ui, SettingsAction::ShowShortcuts(tools));
    let model = settings_model_for(&r, &ui);
    assert!(recording(&model).is_empty() && model.shortcuts == tools);
    assert_eq!(r.settings.hotkeys, Default::default(), "没录成不改快捷键");
}

#[test]
fn every_key_has_one_row_and_zoom_labels_match() {
    // `Key` 是连号的枚举，最后一个是 Licenses
    assert_eq!(ITEMS.len(), Key::Licenses as usize + 1);
    for item in ITEMS {
        assert_eq!(ITEMS.iter().filter(|i| i.key == item.key).count(), 1, "{:?}", item.key);
    }
    let zh = |labels: &[T]| labels.iter().map(|t| t.zh).collect::<Vec<_>>();
    let labels: Vec<String> = ZOOMS.iter().map(|z| format!("{z}×")).collect();
    assert_eq!(zh(ZOOM_LABELS), labels.iter().map(String::as_str).collect::<Vec<_>>());
    let lengths: Vec<String> = LengthScale::PRESETS.iter().map(|p| p.label()).collect();
    assert_eq!(zh(LENGTH_LABELS), lengths.iter().map(String::as_str).collect::<Vec<_>>());
    let colors: Vec<&str> = ColorFormat::ALL.iter().map(|f| f.label()).collect();
    assert_eq!(zh(COLOR_LABELS), colors);
    assert_eq!(LANGUAGE_LABELS.len(), LanguagePref::ALL.len());
    let weights: Vec<&str> = (0..WIDTHS.len()).map(crate::scene::annotate::weight_name).collect();
    assert_eq!(zh(WEIGHT_LABELS), weights);
}

#[test]
fn language_choice_round_trips() {
    let s = Settings::default();
    assert_eq!(row(Key::Language, &s, &OFF).unwrap().value, Value::Index(0), "默认跟随系统");
    // 英文是默认语言、排在前面，中文是其中一种翻译；标签和选项要对得上
    let options = [("System", LanguagePref::System), ("English", LanguagePref::En), ("中文", LanguagePref::Zh)];
    assert_eq!(LANGUAGE_LABELS.iter().map(|t| t.en).collect::<Vec<_>>(), options.map(|(label, _)| label));
    for (i, (_, pref)) in options.into_iter().enumerate() {
        let picked = edit(&s, Key::Language, Edit::Pick(i));
        assert_eq!(picked.language, pref);
        assert_eq!(row(Key::Language, &picked, &OFF).unwrap().value, Value::Index(i));
    }
    let en = edit(&s, Key::Language, Edit::Pick(1));
    assert_eq!(edit(&en, Key::Language, Edit::Pick(9)).language, LanguagePref::En, "越界不改");
    assert!(s.check_updates, "默认检查更新");
    assert!(!edit(&s, Key::CheckUpdates, Edit::Toggle).check_updates);
}

#[test]
fn length_scale_color_format_and_row_grid() {
    let s = Settings::default();
    let at2x = edit(&s, Key::LengthScale, Edit::Pick(1));
    assert_eq!(at2x.length_scale, LengthScale::Times(2.0));
    assert_eq!(row(Key::LengthScale, &at2x, &OFF).unwrap().value, Value::Index(1));
    let hundred = Settings { length_scale: LengthScale::Percent(100.0), ..s.clone() };
    assert_eq!(row(Key::LengthScale, &hundred, &OFF).unwrap().value, Value::Index(0), "100% 就是不缩放");
    let custom = Settings { length_scale: LengthScale::Percent(80.0), ..s.clone() };
    let r = row(Key::LengthScale, &custom, &OFF).unwrap();
    assert_eq!(r.value, Value::Index(usize::MAX), "自定义值不点亮任何预设");
    assert!(r.note.unwrap().contains("80%"));
    assert_eq!(edit(&s, Key::ColorFormat, Edit::Pick(3)).color_format, ColorFormat::SwiftUi);
    let rows = edit(&s, Key::GridKind, Edit::Pick(3));
    assert!(matches!(rows.grid, Grid::Rows { .. }), "{:?}", rows.grid);
    assert_eq!(row(Key::GridRowHeight, &rows, &OFF).unwrap().value, Value::Number(44.0));
    assert!(row(Key::GridColumns, &rows, &OFF).is_none());
    let taller = edit(&rows, Key::GridRowHeight, Edit::Step(4));
    assert!(matches!(taller.grid, Grid::Rows { height, .. } if height == 48.0));
    let flat = edit(&rows, Key::GridRowHeight, Edit::Step(-100));
    assert!(matches!(flat.grid, Grid::Rows { count: 0, height, .. } if height == 1.0), "排满时行高至少 1");
    let spaced = edit(&rows, Key::GridGutter, Edit::Step(8));
    assert!(matches!(spaced.grid, Grid::Rows { gutter, .. } if gutter == 8.0));
}

#[test]
fn choices_write_back_and_read_the_same_index() {
    let s = Settings::default();
    for (key, i) in [
        (Key::Unit, 2),
        (Key::LoupePosition, 1),
        (Key::LoupeZoom, 3),
        (Key::GridKind, 2),
        (Key::AnnotateColor, 4),
        (Key::GuideColor, 3),
        (Key::AnnotateWeight, 2),
        (Key::ToolbarDirection, 1),
    ] {
        let changed = edit(&s, key, Edit::Pick(i));
        assert_eq!(row(key, &changed, &OFF).unwrap().value, Value::Index(i), "{key:?}");
    }
    assert_eq!(edit(&s, Key::Unit, Edit::Pick(2)).unit, Unit::Mm);
    assert_eq!(edit(&s, Key::LoupeZoom, Edit::Pick(0)).loupe_zoom, 8);
    assert_eq!(edit(&s, Key::Unit, Edit::Pick(9)).unit, s.unit, "越界不改");
}

#[test]
fn toggles_flip() {
    let s = Settings::default();
    assert_eq!(edit(&s, Key::Snap, Edit::Toggle).snap, !s.snap);
    assert!(edit(&s, Key::GuidesLocked, Edit::Toggle).guides_locked);
    assert!(!edit(&s, Key::OptionGuides, Edit::Toggle).option_guides);
    assert!(edit(&s, Key::ToolbarShown, Edit::Toggle).toolbar_hidden);
}

#[test]
fn grid_rows_follow_grid_kind() {
    let off = Settings::default();
    assert!(row(Key::GridSpacing, &off, &OFF).is_none());
    let square = edit(&off, Key::GridKind, Edit::Pick(1));
    assert_eq!(square.grid, Grid::Square { spacing: 8.0, major_every: 8 });
    assert_eq!(row(Key::GridSpacing, &square, &OFF).unwrap().value, Value::Number(8.0));
    assert!(row(Key::GridColumns, &square, &OFF).is_none());
    let columns = edit(&square, Key::GridKind, Edit::Pick(2));
    assert_eq!(row(Key::GridColumns, &columns, &OFF).unwrap().value, Value::Number(12.0));
    assert!(row(Key::GridSpacing, &columns, &OFF).is_none());
    // 同一类型再点一次不重置手调过的参数
    let tuned = edit(&square, Key::GridSpacing, Edit::Step(2));
    assert_eq!(edit(&tuned, Key::GridKind, Edit::Pick(1)).grid, tuned.grid);
}

#[test]
fn steppers_move_by_step_and_clamp() {
    let square = Settings { grid: Grid::Square { spacing: 8.0, major_every: 1 }, ..Settings::default() };
    assert_eq!(edit(&square, Key::GridSpacing, Edit::Step(1)).grid, Grid::Square { spacing: 9.0, major_every: 1 });
    assert_eq!(edit(&square, Key::GridSpacing, Edit::Step(-10)).grid, Grid::Square { spacing: 2.0, major_every: 1 });
    assert_eq!(edit(&square, Key::GridMajor, Edit::Step(-10)).grid, Grid::Square { spacing: 8.0, major_every: 0 });
    let columns = Settings { grid: Grid::Columns { count: 24, gutter: 0.0, margin: 24.0 }, ..Settings::default() };
    let more = edit(&columns, Key::GridColumns, Edit::Step(1));
    assert_eq!(more.grid, columns.grid, "列数到顶");
    let wider = edit(&columns, Key::GridGutter, Edit::Step(10));
    assert_eq!(wider.grid, Grid::Columns { count: 24, gutter: 10.0, margin: 24.0 });
    // 不适用的步进（网格关着）原样返回
    let off = Settings::default();
    assert_eq!(edit(&off, Key::GridGutter, Edit::Step(1)), off);
}

#[test]
fn export_target_choices() {
    let s = Settings::default();
    assert_eq!(edit(&s, Key::ExportTarget, Edit::Pick(2)).export, ExportTarget::Clipboard);
    let (same, effect) = apply(Key::ExportTarget, &s, &OFF, Edit::Pick(1));
    assert_eq!((same.export, effect), (ExportTarget::Desktop, Some(Effect::PickExportFolder)), "选完文件夹才改");
    let folder = Settings { export: ExportTarget::Folder { path: PathBuf::from("/tmp/shots") }, ..s };
    let r = row(Key::ExportTarget, &folder, &OFF).unwrap();
    assert_eq!((r.value, r.note.as_deref()), (Value::Index(1), Some("/tmp/shots")));
}

#[test]
fn launch_at_login_follows_system_state() {
    let s = Settings::default();
    let effect = |login: LoginState| apply(Key::LaunchAtLogin, &s, &with_login(login), Edit::Toggle).1;
    assert_eq!(effect(LoginState::Off), Some(Effect::SetLaunchAtLogin(true)));
    assert_eq!(effect(LoginState::On), Some(Effect::SetLaunchAtLogin(false)));
    assert_eq!(effect(LoginState::NeedsApproval), Some(Effect::OpenLoginItemsSettings));
    assert_eq!(effect(LoginState::Unavailable(crate::i18n::T::new("x", "x"))), None);
    let unavailable = with_login(LoginState::Unavailable(crate::i18n::T::new("只有 .app", "app only")));
    let r = row(Key::LaunchAtLogin, &s, &unavailable).unwrap();
    assert!(!r.enabled);
    assert_eq!(r.note.as_deref(), Some("只有 .app"));
    assert_eq!(apply(Key::LaunchAtLogin, &s, &OFF, Edit::Toggle).0, s, "开机启动不写进存档");
}

#[test]
fn pages_are_full_and_titles_do_not_repeat() {
    let r = Ruler::new(Default::default(), None);
    let model = settings_model_for(&r, &SettingsUi::new(Page::General, OFF, None));
    for page in [Page::General, Page::Measure, Page::Capture, Page::About] {
        let sections: Vec<_> = model.sections.iter().filter(|s| s.section.page == page).collect();
        let rows: usize = sections.iter().map(|s| s.rows.len()).sum();
        assert!(rows >= 5, "{page:?} 只有 {rows} 行");
        let mut titles: Vec<&str> = sections.iter().map(|s| s.section.title.zh).collect();
        titles.dedup();
        titles.sort_unstable();
        let all = titles.len();
        titles.dedup();
        assert_eq!(titles.len(), all, "{page:?} 的同一节要连着写");
    }
}

#[test]
fn magnifier_switch_remembers_where_it_was() {
    use crate::model::store::LoupeMode;
    let docked = edit(&Settings::default(), Key::LoupePosition, Edit::Pick(1));
    assert_eq!(docked.loupe, LoupeMode::Docked);
    let off = edit(&docked, Key::LoupeOn, Edit::Toggle);
    assert_eq!(off.loupe, LoupeMode::Off);
    assert!(!row(Key::LoupePosition, &off, &OFF).unwrap().enabled && !row(Key::LoupeZoom, &off, &OFF).unwrap().enabled);
    assert_eq!(edit(&off, Key::LoupeOn, Edit::Toggle).loupe, LoupeMode::Docked, "再打开回到停靠");
}

#[test]
fn buttons_only_ask_for_an_effect() {
    let s = Settings::default();
    // 晾衣绳的「恢复默认」是例外：直接改设置（见下一个测试）
    let buttons = ITEMS.iter().filter(|i| i.control == Control::Button && i.key != Key::ClotheslinePosition);
    for item in buttons {
        let (same, effect) = apply(item.key, &s, &OFF, Edit::Press);
        assert_eq!(same, s);
        assert!(effect.is_some(), "{:?}", item.key);
        assert!(matches!(row(item.key, &s, &OFF).unwrap().value, Value::Button(text) if !text.is_empty()));
    }
}

#[test]
fn clothesline_can_be_hidden_and_put_back() {
    let shown = |s: &Settings| row(Key::ClotheslineShown, s, &OFF).unwrap();
    let s = Settings::default();
    assert_eq!((shown(&s).value, shown(&s).enabled), (Value::Bool(true), true));
    let hidden = edit(&s, Key::ClotheslineShown, Edit::Toggle);
    assert!(hidden.clothesline && hidden.clothesline_hidden, "只是不显示，截图照样挂");
    assert_eq!(shown(&hidden).value, Value::Bool(false));
    let off = edit(&s, Key::Clothesline, Edit::Toggle);
    assert_eq!((shown(&off).value, shown(&off).enabled), (Value::Bool(false), false));
    assert_eq!(edit(&off, Key::ClotheslineShown, Edit::Toggle), off, "整个关着时点它没用");

    assert!(!row(Key::ClotheslinePosition, &s, &OFF).unwrap().enabled, "本来就在默认位置");
    let at = crate::model::store::LineAt { display: "main".into(), x: 300.0, y: 400.0 };
    let moved = Settings { clothesline_at: Some(at), ..s.clone() };
    assert!(row(Key::ClotheslinePosition, &moved, &OFF).unwrap().enabled);
    assert_eq!(edit(&moved, Key::ClotheslinePosition, Edit::Press), s);
}

#[test]
fn missing_permission_and_fn_keys_are_pointed_out() {
    let r = Ruler::new(Default::default(), None);
    let system = SystemState { screen_recording: false, function_keys: false, ..OFF };
    let model = settings_model_for(&r, &SettingsUi::new(Page::General, system, None));
    assert!(model.needs_fn);
    let note = |m: &SettingsModel| {
        let mut rows = m.sections.iter().flat_map(|s| &s.rows);
        rows.find(|(i, _)| i.key == Key::ScreenRecording).and_then(|(_, r)| r.note.clone()).unwrap()
    };
    assert!(note(&model).contains("还没授权"));
    let fine = settings_model_for(&r, &SettingsUi::new(Page::General, OFF, None));
    assert!(!fine.needs_fn && note(&fine).contains("已授权"));
    let capture = fine.hotkeys.iter().find(|h| h.id == "capture").unwrap();
    assert_eq!((capture.key.as_str(), capture.also.as_deref()), ("F1", Some("⌃⌥S")));
}

#[test]
fn restoring_default_shortcuts_can_be_undone_until_a_key_changes() {
    let mut r = Ruler::new(Default::default(), None);
    let mut ui = SettingsUi::new(Page::Shortcuts, OFF, None);
    let button = |r: &Ruler, ui: &SettingsUi| settings_model_for(r, ui).reset;
    assert_eq!(button(&r, &ui), HotkeyReset::Nothing, "没改过键：没什么可恢复的");
    // 这时来的恢复（比如连点两下）不留一份空的「之前」
    r.settings_action(&mut ui, SettingsAction::ResetHotkeys);
    assert_eq!(button(&r, &ui), HotkeyReset::Nothing);

    let changed = BTreeMap::from([("capture".to_owned(), "ctrl+alt+KeyX".to_owned())]);
    r.settings.hotkeys = changed.clone();
    assert_eq!(button(&r, &ui), HotkeyReset::Reset);
    r.settings_action(&mut ui, SettingsAction::ResetHotkeys);
    assert!(r.settings.hotkeys.is_empty());
    assert_eq!(button(&r, &ui), HotkeyReset::Undo);
    r.settings_action(&mut ui, SettingsAction::UndoResetHotkeys);
    assert_eq!(r.settings.hotkeys, changed);
    assert_eq!(button(&r, &ui), HotkeyReset::Reset);

    // 恢复之后又录了新键：撤销会把新键冲掉，所以不再给撤销
    r.settings_action(&mut ui, SettingsAction::ResetHotkeys);
    r.settings_action(&mut ui, SettingsAction::ToggleRecording("capture"));
    let combo = crate::model::shortcuts::Combo::decode("ctrl+alt+KeyY").unwrap();
    r.settings_action(&mut ui, SettingsAction::Record(Recorded::Combo(combo)));
    assert_eq!(r.settings.hotkeys["capture"], "ctrl+alt+KeyY");
    assert_eq!(button(&r, &ui), HotkeyReset::Reset);
}

/// `opens_dialog` 按序号认选项：和真会弹框的那一个对得上。
#[test]
fn only_the_folder_choice_is_marked_as_opening_a_dialog() {
    let s = Settings::default();
    for item in ITEMS {
        let Control::Choice(options) = &item.control else { continue };
        for i in 0..options.len() {
            let opens = apply(item.key, &s, &OFF, Edit::Pick(i)).1 == Some(Effect::PickExportFolder);
            let marked = SettingsAction::Edit(item.key, Edit::Pick(i)).opens_dialog();
            assert_eq!(marked, opens, "{:?} 第 {i} 项", item.key);
        }
    }
}

#[test]
fn the_version_row_follows_the_update() {
    use crate::ruler::UpdateState;
    let row = |state| crate::i18n::with_lang(crate::i18n::Lang::Zh, || status::version_row(&state));
    let version = || "0.8.0".to_owned();
    let idle = row(UpdateState::Idle);
    assert_eq!((idle.value, idle.busy, idle.status), (Value::Button("检查更新"), false, None));

    let loading = |done, total| row(UpdateState::Downloading { version: version(), done, total });
    let (half, more) = (loading(1_900_000, Some(3_800_000)), loading(2_850_000, Some(3_800_000)));
    assert!(half.busy);
    let (half, more) = (half.status.unwrap(), more.status.unwrap());
    assert_eq!((half.text.as_str(), half.progress), ("正在下载 0.8.0 · 1.9 / 3.8 MB", Some(0.5)));
    assert_eq!(more.progress, Some(0.75));
    assert_eq!(half.spoken, more.spoken, "数字在走时读屏不重复念");
    let unknown = loading(0, None).status.unwrap();
    assert_eq!((unknown.text.as_str(), unknown.progress), ("正在下载 0.8.0", Some(0.0)), "还没连上");
    assert_eq!(loading(1_200_000, None).status.unwrap().text, "正在下载 0.8.0 · 1.2 MB", "服务器没说多大");

    let failed = row(UpdateState::InstallFailed(version()));
    assert_eq!((failed.value, failed.busy), (Value::Button("重试"), false));
    assert!(failed.status.is_some_and(|s| s.warn && s.progress.is_none()));
}

#[test]
fn what_a_row_did_is_written_on_that_row_until_settings_closes() {
    let mut r = Ruler::new(Default::default(), None);
    r.settings_opened(None);
    let mut ui = SettingsUi::new(Page::About, OFF, None);
    // 单测的可执行文件旁边没有许可文件
    r.settings_action(&mut ui, SettingsAction::Edit(Key::Licenses, Edit::Press));
    let status = |r: &Ruler, ui: &SettingsUi, key| {
        let model = settings_model_for(r, ui);
        let mut rows = model.sections.into_iter().flat_map(|s| s.rows);
        rows.find(|(i, _)| i.key == key).and_then(|(_, row)| row.status)
    };
    assert!(status(&r, &ui, Key::Licenses).is_some_and(|s| s.warn));
    assert!(status(&r, &ui, Key::Diagnostics).is_none(), "别的行没有");
    assert!(r.toast_text().is_none(), "窗口在眼前，屏幕上不再说一遍");
    r.settings_closed();
    assert!(status(&r, &ui, Key::Licenses).is_none());
}
