//! 应用外壳：菜单栏图标、设置窗口、截光标下的窗口，以及退出（关文件框、超时兜底）。这些都在覆盖层和工具栏之外，状态集中放在 `Shell`。

use std::path::PathBuf;
use std::time::Duration;

use global_hotkey::hotkey::HotKey;
use objc2::rc::Retained;
use objc2_app_kit::{NSRunningApplication, NSWindow};

use super::{Ruler, Toast, ToastPlace};
use crate::host::Effect;
use crate::model::settings_model::status::RowStatus;
use crate::model::settings_model::{self, Key, Page, Recording, SettingsAction, SettingsUi, SystemState, WindowOp};
use crate::model::store::Settings;
use crate::platform::export::ExportTarget;
use crate::platform::login_item;
use crate::platform::mac;
use crate::platform::status_item::{MenuCommand, MenuState, StatusItem};

#[derive(Default)]
pub struct Shell {
    status: Option<StatusItem>,
    /// 设置窗口开着：它的 NSWindow。
    settings_ns: Option<Retained<NSWindow>>,
    settings_open: bool,
    /// 打开设置前的前台应用：关掉设置后把焦点还给它。
    previous_app: Option<Retained<NSRunningApplication>>,
    /// 上一轮已经提示过的失败键。等所有键组同步结束后再汇总。
    reported_keys: Vec<HotKey>,
    registration_toast_until: Option<std::time::Instant>,
    /// 设置里点的事的结果，写在点的那一行；关掉窗口就清掉。更新的不在这里，见 `Ruler::update_state`。
    row_status: Vec<(Key, RowStatus)>,
}

impl Shell {
    fn update_failed_keys(&mut self, keys: &[HotKey]) -> Option<String> {
        let added: Vec<_> = keys.iter().copied().filter(|k| !self.reported_keys.contains(k)).collect();
        self.reported_keys.clear();
        self.reported_keys.extend_from_slice(keys);
        registration_message(Some(&added), 4)
    }
}

fn registration_message(failed: Option<&[HotKey]>, limit: usize) -> Option<String> {
    let Some(keys) = failed else {
        return Some(
            crate::tr!("快捷键初始化失败，请重启 Onspec", "Shortcut initialization failed. Restart Onspec.").into(),
        );
    };
    if keys.is_empty() {
        return None;
    }
    let mut names = keys
        .iter()
        .take(limit)
        .map(|&key| crate::model::shortcuts::Combo::from_hotkey(key).display())
        .collect::<Vec<_>>()
        .join(crate::tr!("、", ", "));
    if keys.len() > limit {
        names.push('…');
    }
    Some(crate::trf!("快捷键注册失败：{names}", "Shortcut registration failed: {names}"))
}

/// 官网某一页的地址，按界面语言进中文或英文版。
fn website(page: &str) -> String {
    let lang = crate::tr!("zh/", "");
    format!("https://hold-baby.github.io/onspec/{lang}{page}")
}

impl Ruler {
    fn menu_state(&self) -> MenuState {
        MenuState { visible: self.visible, toolbar_hidden: self.settings.toolbar_hidden, update: self.update_state() }
    }

    /// 启动时在菜单栏放图标。
    pub fn install_status_item(&mut self) {
        self.shell.status = StatusItem::install(&self.menu_state());
        if self.shell.status.is_none() {
            log::warn!("菜单栏图标没放上（不在主线程？）");
        }
    }

    /// 执行菜单里点过的命令，再按当前状态刷新菜单。返回 false 表示要退出。
    pub(super) fn poll_shell(&mut self) -> bool {
        let commands = self.shell.status.as_ref().map(StatusItem::poll).unwrap_or_default();
        for command in commands {
            log::info!("菜单：{command:?}");
            match command {
                MenuCommand::Run(command) => {
                    if !self.apply(command) {
                        return false;
                    }
                }
                MenuCommand::OpenRecentPin(path) => self.load_design(path),
                MenuCommand::ToggleToolbar => self.set_toolbar_hidden(!self.settings.toolbar_hidden),
                MenuCommand::OpenSettings => self.open_settings(),
                MenuCommand::InstallUpdate => self.install_update_from_menu(),
            }
        }
        let state = self.menu_state();
        if let Some(status) = self.shell.status.as_mut() {
            status.update(&state);
        }
        true
    }

    /// 设置里的「第三方许可」：用文本编辑器打开应用包里的声明文件（`bundle/make-app.sh` 生成）。
    /// `cargo run` 出来的裸二进制旁边没有这个文件，只提示一句。
    fn open_third_party_licenses(&mut self) {
        let path = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.ancestors().nth(2).map(|contents| contents.join("Resources/THIRD-PARTY-LICENSES.txt")))
            .filter(|path| path.is_file());
        let Some(path) = path else {
            let text = crate::tr!(
                "只有安装的 Onspec.app 里带第三方许可文件",
                "Third-party licenses ship inside the installed Onspec.app"
            );
            self.set_row_status(Key::Licenses, RowStatus::warn(text));
            return;
        };
        if let Err(err) = std::process::Command::new("/usr/bin/open").arg("-t").arg(&path).spawn() {
            log::error!("打开 {} 失败：{err}", path.display());
            let text = crate::tr!("打不开第三方许可文件", "Couldn't open the license file");
            self.set_row_status(Key::Licenses, RowStatus::warn(text));
        }
    }

    /// 设置里点的 `key` 那一行有了结果：写在那一行；窗口不在眼前就说在屏幕顶上，已经关了就不留到下次打开。
    pub(super) fn set_row_status(&mut self, key: Key, status: RowStatus) {
        self.report(status.text.clone());
        self.shell.row_status.retain(|(k, _)| *k != key);
        if self.shell.settings_open {
            self.shell.row_status.push((key, status));
        }
        self.touch();
    }

    pub fn row_status(&self, key: Key) -> Option<&RowStatus> {
        self.shell.row_status.iter().find(|(k, _)| *k == key).map(|(_, status)| status)
    }

    /// 执行排着的 `onspec://` 链接（见 `crate::model::url_scheme`）。返回 false 表示要退出。
    pub(super) fn poll_links(&mut self) -> bool {
        use crate::model::url_scheme::{self, Link};
        for url in url_scheme::take() {
            log::info!("链接：{url}");
            // 链接是用户从 Raycast、快捷键之类发起的明确操作，和按键、点击一样算一次活动：
            // 采集正休眠时必须唤醒，否则选了测距也不会起流，要等用户碰一下鼠标才恢复。
            self.note_activity();
            let link = url_scheme::parse(&url);
            // 设置窗口本来就要拿前台
            if !matches!(link, Ok(Link::OpenSettings)) {
                self.hand_back_after_link();
            }
            match link {
                Ok(Link::Capture { ocr }) => {
                    // 已经在同一种截图模式里：不像快捷键那样退出
                    if self.capturing() && self.region_ocr() == ocr {
                        self.resume_capture_from_user();
                        continue;
                    }
                    self.exit_region_capture();
                    self.toggle_region_capture(ocr);
                }
                // 同上：已经在等着选要识别的区域
                Ok(Link::Run(crate::platform::hotkeys::Command::OcrCopy)) if self.capturing_ocr_copy() => {
                    self.resume_capture_from_user();
                }
                Ok(Link::Run(crate::platform::hotkeys::Command::Quit)) => {
                    if !self.quit_from_link() {
                        return false;
                    }
                }
                Ok(Link::Run(command)) => {
                    if !self.apply(command) {
                        return false;
                    }
                }
                Ok(Link::Overlay(path)) => self.load_design(path),
                Ok(Link::OpenSettings) => self.open_settings(),
                Ok(Link::ClearAll) => self.confirm_clear(),
                Err(err) => {
                    log::warn!("链接无效：{err:?}");
                    self.toast(err.to_string());
                }
            }
        }
        true
    }

    /// `onspec://quit`：链接可能来自网页。屏幕标注只在本次运行有效、截图模式里画的也会丢，
    /// 有这些时先问一句；没有时直接退出。返回 false 表示要退出。
    pub(super) fn quit_from_link(&mut self) -> bool {
        use crate::platform::hotkeys::Command;
        if !self.capturing() && self.annotations.iter().all(|a| a.scratch) {
            return self.apply(Command::Quit);
        }
        let ask = super::guide_ops::Ask {
            title: crate::tr!("退出 Onspec？", "Quit Onspec?").into(),
            info: crate::tr!(
                "这个请求来自 Raycast 或别的应用。屏幕上和截图里画的标注只在本次运行有效，退出后就没了。",
                "This request came from Raycast or another app. Annotations on screen and in the capture last \
                 only for this session and will be lost."
            )
            .into(),
            default: String::new(),
            choices: Vec::new(),
            buttons: vec![crate::tr!("退出", "Quit"), crate::tr!("取消", "Cancel")],
            field: crate::platform::mac::PromptField::None,
        };
        self.ask(ask, |r, _, _| {
            if !r.apply(Command::Quit) {
                r.quit_requested = true;
            }
        });
        true
    }

    /// `onspec://clear`：链接可能来自网页，先问一句再清空（清空后仍可 ⌘Z）。
    fn confirm_clear(&mut self) {
        if !self.has_markings() {
            self.toast(crate::tr!("没有可清空的内容", "Nothing to clear"));
            return;
        }
        let title = if self.settings.guides_locked {
            crate::tr!("清空测量框和标注？锁定的参考线保留", "Clear Boxes and Annotations? Locked guides are kept")
        } else {
            crate::tr!("清空全部参考线、测量框和标注？", "Clear All Guides, Boxes and Annotations?")
        };
        let ask = super::guide_ops::Ask {
            title: title.into(),
            info: crate::tr!(
                "这个请求来自 Raycast 或别的应用。清空后可以按 ⌘Z 撤销。",
                "This request came from Raycast or another app. You can undo it with ⌘Z."
            )
            .into(),
            default: String::new(),
            choices: Vec::new(),
            buttons: vec![crate::tr!("清空", "Clear"), crate::tr!("取消", "Cancel")],
            field: crate::platform::mac::PromptField::None,
        };
        self.ask(ask, |r, _, _| {
            r.apply(crate::platform::hotkeys::Command::ClearAll);
        });
    }

    /// 打开设置窗口（已经开着就拿到前面）。由驱动层在这次更新结束后开：开窗口时会立即画一帧，那时要读 Ruler。
    pub(super) fn open_settings(&mut self) {
        self.open_settings_page(None);
    }

    /// 打开设置窗口并翻到 `page`（欢迎窗「全部快捷键」用）。
    pub fn open_settings_page(&mut self, page: Option<Page>) {
        self.show_own_over_capture();
        self.effects.push(Effect::OpenSettings(page));
    }

    /// 设置窗口打开或重新拿到前面时记下前台应用；前台就是自己（设置窗口开着时又点了一次）时保留原来记的。
    pub fn settings_opening(&mut self, previous: Option<Retained<NSRunningApplication>>) {
        if previous.is_some() {
            self.shell.previous_app = previous;
        }
    }

    pub fn settings_open(&self) -> bool {
        self.shell.settings_open
    }

    /// 设置窗口正显示着。切到别的应用时它会跟着藏起来，不算。
    pub(super) fn settings_in_sight(&self) -> bool {
        self.shell.settings_open && self.shell.settings_ns.as_ref().is_none_or(|w| mac::in_sight(w))
    }

    /// 用户调过设置窗的大小：下次照这么大打开。
    pub fn settings_resized(&mut self, size: (f64, f64)) {
        self.settings.settings_size = Some(size);
        self.mark_dirty();
    }

    pub fn settings_opened(&mut self, ns: Option<Retained<NSWindow>>) {
        self.shell.settings_open = true;
        self.shell.settings_ns = ns;
    }

    /// 要打开设置窗口或欢迎窗：正在截图的话，它们得在冻结的画面上面才看得见。
    pub(super) fn show_own_over_capture(&mut self) {
        if let Some(region) = self.region.as_mut() {
            region.own_on_top = true;
        }
    }

    /// 设置窗口、欢迎窗平时在覆盖层下面，参考线等能画在它们上面。两种情况要提到上面：
    /// 截图时特意打开的；被设计稿、钉图压住的，不然看不见也点不到（按着 ⌥ 放线时除外）。
    pub(super) fn sync_own_windows(&self) {
        let lines = self.guide_grabbed() || (self.alt_over_own_window() && self.placing_axis().is_some());
        for window in self.own_windows() {
            let above = match &self.region {
                Some(region) => region.own_on_top,
                None => !lines && self.covered_by_design(mac::window_frame(window)),
            };
            mac::set_above_overlay(window, above);
        }
    }

    /// 全局坐标里的 `frame` 有没有被显示着的设计稿、钉图压住。
    fn covered_by_design(&self, frame: mac::Rect) -> bool {
        self.visible
            && self.designs.iter().filter(|d| d.visible).any(|d| {
                let Some(screen) = self.screens.iter().find(|s| s.key == d.display) else { return false };
                let r = d.rect();
                let (x, y) = (screen.frame.x + r.x as f64, screen.frame.y + r.y as f64);
                x < frame.x + frame.w && frame.x < x + r.w as f64 && y < frame.y + frame.h && frame.y < y + r.h as f64
            })
    }

    /// 按着 ⌥，要在设置窗口上也放线、拖线；录快捷键时 ⌥ 是要录的键，不算。
    fn alt_over_own_window(&self) -> bool {
        let recording = self.hotkeys.as_ref().is_some_and(|h| h.suspended());
        self.visible && self.option_places() && !self.mods.ctrl && !recording
    }

    /// 光标在设置窗口、欢迎窗上，这时鼠标归窗口（和在工具栏上一样）。例外：按着 ⌥ 放线、正在截图、
    /// 正拖着东西，或者光标落在画在窗口上面的图片按钮、晾衣绳上。
    pub(super) fn pointer_on_own_window(&self, global: (f64, f64), at: Option<super::Pointer>) -> bool {
        if self.region.is_some() || self.dragging() || self.alt_over_own_window() {
            return false;
        }
        self.own_windows().filter_map(|w| mac::floating_frame(w)).any(|f| f.contains(global))
            && !at.is_some_and(|p| {
                self.design_wants_mouse(p.screen, p.local) || self.line_hit(p.screen, p.local).is_some()
            })
    }

    /// 设置窗口关了：交出该把焦点还给谁。
    pub fn settings_closed(&mut self) -> Option<Retained<NSRunningApplication>> {
        self.shell.settings_open = false;
        self.shell.settings_ns = None;
        self.shell.row_status.clear();
        self.forget_update_outcome();
        let previous = self.shell.previous_app.take();
        if let Some(app) = &previous {
            // 马上要把前台还给它：交还过去不能算「用户离开」（见 focus.rs）
            self.handing_back_to(app.processIdentifier());
        }
        previous
    }

    pub(super) fn status_icon_frame(&self) -> Option<mac::Rect> {
        self.shell.status.as_ref().and_then(StatusItem::button_frame)
    }

    /// 用户可能要截的自己的窗口：设置窗口、欢迎窗。
    pub(super) fn own_windows(&self) -> impl Iterator<Item = &Retained<NSWindow>> {
        self.shell.settings_ns.iter().chain(self.welcome_window())
    }

    pub(super) fn own_window_numbers(&self) -> Vec<u32> {
        self.own_windows().map(|w| mac::window_number(w)).collect()
    }

    /// 选文件夹框开着：覆盖层全部穿透、编辑快捷键让出来（同打开设计稿时）。已经有一个框开着时返回 false。
    pub fn begin_picking(&mut self) -> bool {
        if self.picking {
            return false;
        }
        self.picking = true;
        self.sync_keys();
        true
    }

    /// 设置窗口的选文件夹框关了：恢复穿透和快捷键，选了就存为截图保存位置。
    /// 不经过设置窗口收尾：框开着时窗口可能已经关了，穿透状态也必须复位。
    pub fn export_folder_picked(&mut self, picked: Option<PathBuf>) {
        self.picking = false;
        self.sync_keys();
        if let Some(path) = picked {
            log::info!("截图保存到 {}", path.display());
            self.set_settings(Settings { export: ExportTarget::Folder { path }, ..self.settings.clone() });
        }
    }

    /// 设置窗口改了设置：附带处理和工具栏按钮改同一项时一样的连带状态。
    pub fn set_settings(&mut self, new: Settings) {
        if new == self.settings {
            return;
        }
        let old = std::mem::replace(&mut self.settings, new);
        if (!old.snap && self.settings.snap) || (old.loupe != self.settings.loupe && self.settings.loupe_on()) {
            self.resume_capture_from_user();
        }
        if old.language != self.settings.language {
            crate::i18n::apply(self.settings.language);
            // 工具栏按钮提示、宽度都跟着文字变
            self.relayout_toolbar();
        }
        if old.loupe != self.settings.loupe {
            self.loupe_lock = None;
        }
        if !old.guides_locked && self.settings.guides_locked {
            self.selected = None;
            self.drag = None;
            self.gap_labels = Default::default();
        }
        // 刚放的线是选中的蓝色：放下它，才看得到换成了什么颜色
        if old.guide_color != self.settings.guide_color {
            self.selected = None;
        }
        if (old.toolbar_vertical, old.toolbar_collapsed)
            != (self.settings.toolbar_vertical, self.settings.toolbar_collapsed)
        {
            self.relayout_toolbar();
        }
        if old.toolbar_hidden != self.settings.toolbar_hidden {
            self.toolbar.over = false;
            self.toolbar.hint = None;
        }
        if old.hotkeys != self.settings.hotkeys {
            self.rebind_hotkeys();
        }
        self.mark_dirty();
        self.touch();
    }

    pub(crate) fn hotkey_warning(&self) -> Option<String> {
        registration_message(self.hotkeys.as_ref().map(|h| h.failures()), usize::MAX)
    }

    /// 等所有键组同步结束后再汇总，不把已知失败挤进新提示。
    pub(crate) fn report_hotkey_failures(&mut self, startup: bool) -> bool {
        let message = if let Some(hotkeys) = &self.hotkeys {
            let keys = hotkeys.failures();
            if keys == self.shell.reported_keys {
                return false;
            }
            self.shell.update_failed_keys(keys)
        } else if startup {
            registration_message(None, 4)
        } else {
            return false;
        };
        self.show_registration_change(message);
        true
    }

    fn show_registration_change(&mut self, message: Option<String>) {
        // 已经是实际键名，不能再用 toast_for 按默认键替换。恢复时只清理本次提示。
        if let Some(message) = message {
            let until = std::time::Instant::now() + Duration::from_secs(6);
            self.shell.registration_toast_until = Some(until);
            self.toast = Some(Toast { text: message, until, place: ToastPlace::Toolbar });
        } else if let Some(until) = self.shell.registration_toast_until.take()
            && self.toast.as_ref().is_some_and(|t| t.until == until)
        {
            self.toast = None;
        }
        self.touch();
    }

    /// 设置里改了快捷键：按新表重注册常驻键，文案（`shortcuts::fill`）和菜单跟着变。
    fn rebind_hotkeys(&mut self) {
        let bindings = crate::model::shortcuts::Bindings::resolve(&self.settings.hotkeys);
        if let Some(h) = self.hotkeys.as_mut() {
            h.set_global(&bindings.table());
        }
        log::info!(
            "快捷键已更新：{}",
            self.settings.hotkeys.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(", ")
        );
        crate::model::shortcuts::install(bindings);
        // 按钮说明里有快捷键文字
        self.relayout_toolbar();
    }

    /// 设置窗口录键时暂停 / 恢复全部快捷键。
    pub fn suspend_hotkeys(&mut self, on: bool) {
        if let Some(h) = self.hotkeys.as_mut() {
            h.suspend(on);
        }
        log::info!("{}快捷键（设置窗口录键）", if on { "暂停" } else { "恢复" });
    }

    /// 设置窗口里的一次操作落到模型上；`ui` 是窗口自己的状态。返回要窗口层接着做的事（弹选文件夹框、关窗口）。
    pub fn settings_action(&mut self, ui: &mut SettingsUi, action: SettingsAction) -> Option<WindowOp> {
        match action {
            SettingsAction::ShowPage(page) => {
                if ui.page != page {
                    self.stop_recording(ui);
                    ui.page = page;
                }
            }
            SettingsAction::ShowShortcuts(view) => {
                if ui.shortcuts != view {
                    self.stop_recording(ui);
                    ui.shortcuts = view;
                }
            }
            SettingsAction::Edit(key, edit) => {
                let (settings, effect) = settings_model::apply(key, &self.settings, &ui.system, edit);
                self.set_settings(settings);
                match effect {
                    None => {}
                    Some(settings_model::Effect::SetLaunchAtLogin(on)) => match login_item::set(on) {
                        Ok(state) => {
                            ui.system.login = state;
                            ui.message = None;
                        }
                        Err(err) => {
                            log::warn!("开机启动设置失败：{err:#}", err = crate::i18n::Zh(&err));
                            ui.system.login = login_item::status();
                            ui.message =
                                Some(crate::trf!("开机启动设置失败：{err}", "Couldn't change Open at Login: {err}"));
                        }
                    },
                    Some(settings_model::Effect::OpenLoginItemsSettings) => login_item::open_system_settings(),
                    Some(settings_model::Effect::PickExportFolder) => return Some(WindowOp::PickExportFolder),
                    Some(settings_model::Effect::OpenScreenRecording) => self.ask_permission(),
                    Some(settings_model::Effect::Update) => self.install_update(),
                    Some(settings_model::Effect::RecallToolbar) => self.recall_toolbar(),
                    Some(settings_model::Effect::OpenQuickStart) => self.open_welcome(),
                    Some(settings_model::Effect::OpenWebsite) => mac::open_url(&website("")),
                    Some(settings_model::Effect::OpenSupport) => mac::open_url(&website("support")),
                    Some(settings_model::Effect::ExportDiagnostics) => self.export_diagnostics(),
                    Some(settings_model::Effect::OpenLicenses) => self.open_third_party_licenses(),
                }
            }
            SettingsAction::ToggleRecording(id) => {
                if ui.recording == Some(id) {
                    self.stop_recording(ui);
                } else {
                    if ui.recording.is_none() {
                        self.suspend_hotkeys(true);
                    }
                    ui.recording = Some(id);
                    ui.hotkey_message = None;
                }
            }
            SettingsAction::Record(pressed) => {
                let id = ui.recording?;
                match settings_model::record(id, &self.settings.hotkeys, pressed) {
                    Recording::Cancel => self.stop_recording(ui),
                    Recording::Reject(message) => ui.hotkey_message = Some(message),
                    Recording::Save(hotkeys) => {
                        ui.hotkey_message = None;
                        ui.before_reset = None;
                        self.set_settings(Settings { hotkeys, ..self.settings.clone() });
                        self.stop_recording(ui);
                    }
                }
            }
            SettingsAction::ResetHotkeys => {
                self.stop_recording(ui);
                ui.hotkey_message = None;
                if !self.settings.hotkeys.is_empty() {
                    ui.before_reset = Some(self.settings.hotkeys.clone());
                }
                self.set_settings(Settings { hotkeys: Default::default(), ..self.settings.clone() });
            }
            SettingsAction::UndoResetHotkeys => {
                self.stop_recording(ui);
                if let Some(hotkeys) = ui.before_reset.take() {
                    self.set_settings(Settings { hotkeys, ..self.settings.clone() });
                }
            }
            SettingsAction::OpenKeyboardSettings => mac::open_keyboard_settings(),
            // 开机启动、授权、功能键都可能刚在系统设置里被改过：回到这个窗口时重新查
            SettingsAction::Focus(true) => {
                ui.system = SystemState::read();
                ui.window_manager = mac::running_window_manager();
            }
            SettingsAction::Focus(false) => self.stop_recording(ui),
            SettingsAction::Close => return Some(WindowOp::Close),
        }
        None
    }

    /// 结束录键，恢复全部快捷键。
    fn stop_recording(&mut self, ui: &mut SettingsUi) {
        if ui.recording.take().is_some() {
            self.suspend_hotkeys(false);
        }
    }

    /// 隐藏 / 显示工具栏（记进存档）。窗口在下一次 tick 跟着变（见 `poll_toolbar`）：
    /// 隐藏常从工具栏自己的按钮发起，那时正在它的事件里。
    pub(super) fn set_toolbar_hidden(&mut self, hidden: bool) {
        if self.settings.toolbar_hidden == hidden {
            return;
        }
        self.settings.toolbar_hidden = hidden;
        self.toolbar.over = false;
        self.toolbar.hint = None;
        self.mark_dirty();
        self.touch();
        if hidden {
            self.toast(crate::tr!(
                "工具栏已隐藏：快捷键照常用，从菜单栏图标可以再打开",
                "Toolbar hidden. Shortcuts still work; show it again from the menu bar icon"
            ));
        }
    }

    /// 显示并展开工具栏，挪回主屏顶部居中：工具栏拖到别处找不到、或收起后不好点时用。
    fn recall_toolbar(&mut self) {
        self.set_toolbar_hidden(false);
        if self.settings.toolbar_collapsed {
            self.settings.toolbar_collapsed = false;
            // 下面找不到主屏或窗口而提前返回时，也要让 tick 按展开后的尺寸重排
            self.relayout_toolbar();
            self.mark_dirty();
        }
        // 尺寸要按展开后的算，这里直接用算好的尺寸摆位置，不等下一次 tick
        let (w, h) = crate::model::toolbar_model::size(&self.settings, self.capture_warning());
        // 主屏是全局坐标原点所在的那块
        let Some(main) = self.screens.iter().find(|s| s.frame.x == 0.0 && s.frame.y == 0.0) else { return };
        let to = mac::Rect {
            x: main.frame.x + (main.frame.w - w) / 2.0,
            y: main.frame.y + main.top_safe as f64 + 8.0,
            w,
            h,
        };
        let Some(toolbar) = &self.toolbar.window else { return };
        let Some(ns) = &toolbar.ns else { return };
        log::info!("工具栏移回主屏：{to:?}");
        mac::set_window_frame(ns, to);
        self.touch();
    }
}

/// 发出退出后等多久还没退出，就直接结束进程（存档已经写了）。正常退出在 100ms 内完成。
const QUIT_GRACE: Duration = Duration::from_secs(2);

impl Ruler {
    /// 退出前调（之后驱动层让界面框架退出）。退出是异步发给 AppKit 的 `terminate:`，
    /// 文件框开着时实测不退出：先把文件框关掉；再加一道兜底，到时还没退出就直接结束进程。
    /// 轮询循环在发出退出后就停了，不兜底的话会变成一个按键全失灵、退不掉的进程。
    pub(super) fn prepare_quit(&mut self) {
        log::info!("退出（选文件框{}）", if self.picking { "开着，先关掉" } else { "没开" });
        self.shutdown();
        if self.picking {
            // 排在 terminate: 前面执行；不在这里同步关：此刻 Ruler 正被借用，关框引起的窗口回调会重入
            dispatch2::DispatchQueue::main().exec_async(close_file_panels);
        }
        if cfg!(test) {
            // 单测会走到这里：真兜底的话，两秒后整个测试进程就没了，后面的测试没跑还算通过
            return;
        }
        std::thread::spawn(|| {
            std::thread::sleep(QUIT_GRACE);
            log::warn!("退出请求 {QUIT_GRACE:?} 内没有生效，直接结束进程");
            // 不用 process::exit：那会跑 atexit 清理，和主线程上可能正在进行的 terminate: 抢着拆同一批东西
            unsafe extern "C" {
                fn _exit(code: i32) -> !;
            }
            // SAFETY：libc 的 _exit 直接结束进程，存档和日志在这之前都已写完（日志无缓冲）
            unsafe { _exit(0) }
        });
    }
}

/// 关掉本进程开着的打开 / 存储文件框（取消，完成回调照常收到「没选」）。
fn close_file_panels() {
    let Some(mtm) = objc2::MainThreadMarker::new() else { return };
    let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
    for window in app.windows() {
        if let Some(panel) = window.downcast_ref::<objc2_app_kit::NSSavePanel>() {
            log::info!("关闭选文件框");
            // SAFETY：主线程上对自己进程的面板发 cancel:，sender 可以为空
            unsafe { panel.cancel(None) };
        }
    }
}

#[cfg(test)]
mod registration_tests {
    use super::*;
    use global_hotkey::hotkey::{Code, Modifiers};

    #[test]
    fn initialization_failure_is_reported_once_and_stays_in_settings() {
        let mut r = Ruler::new(Default::default(), None);
        assert!(r.report_hotkey_failures(true));
        assert_eq!(r.toast_text(), r.hotkey_warning().as_deref());
        r.toast = None;
        assert!(!r.report_hotkey_failures(false));
        assert!(r.toast_text().is_none() && r.hotkey_warning().is_some());
    }

    #[test]
    fn new_failure_is_not_hidden_by_old_keys_and_recovery_preserves_other_toasts() {
        let mut r = Ruler::new(Default::default(), None);
        let keys = [Code::KeyA, Code::KeyB, Code::KeyC, Code::KeyD, Code::Escape].map(|c| HotKey::new(None, c));
        assert!(r.shell.update_failed_keys(&keys[..4]).is_some());
        let message = r.shell.update_failed_keys(&keys).unwrap();
        assert!(message.ends_with("Esc"));
        assert!(r.shell.update_failed_keys(&keys).is_none());
        r.show_registration_change(Some(message.clone()));
        r.show_registration_change(None);
        assert!(r.toast_text().is_none());
        r.show_registration_change(Some(message));
        r.toast("已复制");
        r.show_registration_change(None);
        assert_eq!(r.toast_text(), Some("已复制"));
    }

    #[test]
    fn registration_summary_names_keys_and_limits_only_the_toast() {
        let keys = [HotKey::new(Some(Modifiers::CONTROL), Code::KeyL), HotKey::new(None, Code::Escape)];
        assert!(registration_message(Some(&[]), 4).is_none());
        assert!(registration_message(Some(&keys), 1).unwrap().ends_with("⌃L…"));
        assert!(registration_message(Some(&keys), usize::MAX).unwrap().ends_with("⌃L、Esc"));
    }
}
