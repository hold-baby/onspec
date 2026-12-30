//! 定时检查更新、设置里的「检查更新」、菜单里的「更新到 Onspec x.y.z」。
//! 拉取和校验在 crate::platform::update，下载和替换在 crate::platform::update_install。

use std::sync::mpsc;
use std::time::{Duration, SystemTime};

use super::Ruler;
use crate::model::settings_model::{Page, status};
use crate::platform::mac;
use crate::platform::update::{self, Appcast};
use crate::platform::update_install::{self, Event, Staged, Step};

/// 启动后多久第一次检查（别和启动抢资源），之后每隔多久查一次；没查成（比如刚开机还没联网）隔多久重试。
const FIRST_CHECK: Duration = Duration::from_secs(10);
const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const RETRY: Duration = Duration::from_secs(60 * 60);

/// 结果不说在设置里时，说在屏幕顶上多久。
const ANNOUNCE: Duration = Duration::from_secs(6);

pub struct Updates {
    pending: Option<mpsc::Receiver<anyhow::Result<Option<Appcast>>>>,
    /// 墙上时钟：`Instant` 在 Mac 睡眠时不走，每晚合盖的笔记本会拖成好几天才查一次。
    next_check: SystemTime,
    /// 用户在设置里点的这次：结果（包括「已是最新」和失败）要告诉他。
    manual: bool,
    available: Option<Appcast>,
    install: Install,
    /// 上次检查或安装的结果，留在设置的「版本」那一行，关掉设置窗口才清；窗口没开时出的结果说过就算，不留。
    outcome: Option<Outcome>,
    /// 后台查到了新版还没说：等用户手上没事，截图、拖东西时不打断。
    unannounced: bool,
}

/// 用户点了更新之后走到哪一步。
#[derive(Default)]
enum Install {
    #[default]
    No,
    Running {
        rx: mpsc::Receiver<Event>,
        step: Step,
    },
    /// 下载、校验好了，等用户手上没事再换上、重新打开。
    Ready(Staged),
}

#[derive(Clone, Copy, PartialEq)]
enum Outcome {
    UpToDate,
    CheckFailed,
    NoFeed,
    InstallFailed,
    NeedsRestart,
}

/// 更新眼下的样子：设置的「版本」一行、菜单照着它写。
#[derive(Clone, Debug, PartialEq)]
pub enum UpdateState {
    Idle,
    /// 用户点了检查，在等结果（后台自己查时不算）。
    Checking,
    UpToDate,
    CheckFailed,
    /// 自己构建的版本，没编进更新地址。
    NoFeed,
    Available(String),
    Downloading {
        version: String,
        done: u64,
        total: Option<u64>,
    },
    Installing(String),
    /// 装好了，等用户做完手上的事再重新打开。
    Waiting(String),
    InstallFailed(String),
    /// 新版换上了，但没能自己重新打开。
    NeedsRestart,
}

impl UpdateState {
    /// 等着装、正在装的新版本。
    pub fn version(&self) -> Option<&str> {
        match self {
            Self::Available(version)
            | Self::Downloading { version, .. }
            | Self::Installing(version)
            | Self::Waiting(version)
            | Self::InstallFailed(version) => Some(version),
            Self::Idle | Self::Checking | Self::UpToDate | Self::CheckFailed | Self::NoFeed | Self::NeedsRestart => {
                None
            }
        }
    }
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            pending: None,
            next_check: SystemTime::now() + FIRST_CHECK,
            manual: false,
            available: None,
            install: Install::No,
            outcome: None,
            unannounced: false,
        }
    }
}

impl Ruler {
    /// 每个 tick。返回 false 表示新版已经换上，要退出让它重新打开。
    pub(super) fn poll_updates(&mut self) -> bool {
        self.poll_update_check();
        self.announce_update();
        self.poll_install()
    }

    /// 到点就在后台查一次，查完收结果。
    fn poll_update_check(&mut self) {
        // 正在装：不查，查到的也先不收，免得界面上的版本和正在装的对不上
        if !matches!(self.updates.install, Install::No) {
            return;
        }
        let Some(rx) = &self.updates.pending else {
            if self.settings.check_updates && SystemTime::now() >= self.updates.next_check {
                self.start_update_check(false);
            }
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(anyhow::anyhow!("检查更新的线程意外退出")), // i18n: 不翻（只进日志）
        };
        self.updates.pending = None;
        self.updates.next_check = SystemTime::now() + if result.is_ok() { INTERVAL } else { RETRY };
        let manual = std::mem::take(&mut self.updates.manual);
        match result {
            Ok(Some(cast)) => {
                let fresh = self.updates.available.as_ref().is_none_or(|a| a.version != cast.version);
                if fresh || manual {
                    log::info!("有新版本 {}：{}", cast.version, cast.url);
                    // 用户点的、窗口还在眼前：「版本」那一行已经写着了
                    self.updates.unannounced = !(manual && self.settings_in_sight());
                }
                self.updates.available = Some(cast);
                self.updates.outcome = None;
            }
            Ok(None) => {
                log::info!("已是最新版本");
                self.updates.available = None;
                self.updates.outcome = (manual && self.settings_open()).then_some(Outcome::UpToDate);
                if manual {
                    self.report(crate::trf!("已是最新版本（{}）", "You're up to date ({})", crate::VERSION));
                }
            }
            Err(err) => {
                log::warn!("检查更新失败：{err:#}", err = crate::i18n::Zh(&err));
                if manual {
                    self.updates.outcome = self.settings_open().then_some(Outcome::CheckFailed);
                    self.report(status::check_failed());
                }
            }
        }
        self.touch();
    }

    /// 说一声有新版本：在屏幕顶上，菜单栏图标上另有一个点一直留着。
    fn announce_update(&mut self) {
        // 别的提示（比如刚截完图的结果）还在说，也等它说完
        if !self.updates.unannounced || self.picking || self.interaction_in_progress() || self.toast_text().is_some() {
            return;
        }
        self.updates.unannounced = false;
        let Some(version) = self.update_available() else { return };
        let item = crate::platform::status_item::update_title(&version);
        self.announce(
            crate::trf!("有新版本，点菜单栏图标 › {item}", "Update available. Menu bar icon › {item}"),
            ANNOUNCE,
        );
    }

    fn start_update_check(&mut self, manual: bool) {
        self.updates.next_check = SystemTime::now() + INTERVAL;
        match update::check(crate::VERSION) {
            Some(rx) => {
                log::info!("检查更新：{}", update::APPCAST_URL.unwrap_or_default());
                self.updates.pending = Some(rx);
                self.updates.manual = manual;
            }
            None if manual => {
                self.updates.outcome = self.settings_open().then_some(Outcome::NoFeed);
                self.report(status::no_feed());
            }
            None => {}
        }
    }

    /// 设置里的「检查更新」。
    pub(super) fn check_updates_now(&mut self) {
        if self.updates.pending.is_none() {
            self.start_update_check(true);
        } else {
            self.updates.manual = true;
        }
        self.touch();
    }

    /// 菜单「更新到 Onspec x.y.z」：菜单一关就没地方看进度了，打开设置，进度在「版本」那一行。
    /// 已经在更新时同一项是「正在下载更新 42%」，点它只打开设置。
    pub(super) fn install_update_from_menu(&mut self) {
        self.open_settings_page(Some(Page::General));
        self.install_update();
    }

    /// 下载安装，完了自动重新打开。还不知道有没有新版时先查。
    pub(super) fn install_update(&mut self) {
        if !matches!(self.updates.install, Install::No) {
            return;
        }
        let Some(cast) = self.updates.available.clone() else {
            self.check_updates_now();
            return;
        };
        self.updates.outcome = None;
        self.updates.unannounced = false;
        self.updates.install =
            Install::Running { rx: update_install::start(cast), step: Step::Downloading { done: 0, total: None } };
        self.touch();
    }

    fn poll_install(&mut self) -> bool {
        if let Install::Running { rx, step } = &mut self.updates.install {
            let before = *step;
            let result = loop {
                match rx.try_recv() {
                    Ok(Event::Step(next)) => *step = next,
                    Ok(Event::Done(result)) => break Some(result),
                    Err(mpsc::TryRecvError::Empty) => break None,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        break Some(Err(anyhow::anyhow!("更新的线程意外退出"))); // i18n: 不翻（只进日志）
                    }
                }
            };
            let moved = *step != before;
            match result {
                Some(Ok(staged)) => {
                    self.updates.install = Install::Ready(staged);
                    self.touch();
                }
                Some(Err(err)) => self.install_failed(&err),
                None => {}
            }
            if moved {
                self.touch();
            }
        }
        // 正在截图、画标注、写字、拖东西、选文件：等做完
        if self.picking || self.interaction_in_progress() || !matches!(self.updates.install, Install::Ready(_)) {
            return true;
        }
        let Install::Ready(staged) = std::mem::take(&mut self.updates.install) else { return true };
        if let Err(err) = staged.swap() {
            self.install_failed(&err);
            return true;
        }
        let ask = staged.loses_permission && mac::screen_capture_access(false);
        let leftovers = staged.into_leftovers();
        if !mac::relaunch_updated(&leftovers, ask) {
            // 新版已经换上，只是没能自己重新打开
            self.updates.outcome = Some(Outcome::NeedsRestart);
            self.updates.available = None;
            self.report(status::needs_restart());
            self.touch();
            return true;
        }
        log::info!("更新已换上，退出后重新打开");
        self.apply(crate::platform::hotkeys::Command::Quit)
    }

    /// 自己装不了：说一声，打开下载页让用户手动装。
    fn install_failed(&mut self, err: &anyhow::Error) {
        log::error!("更新失败：{err:#}", err = crate::i18n::Zh(err));
        self.updates.install = Install::No;
        self.updates.outcome = Some(Outcome::InstallFailed);
        // 浏览器一到前面，设置窗口就跟着应用藏起来了：屏幕顶上也说一遍
        self.announce(status::install_failed(), ANNOUNCE);
        if let Some(cast) = self.updates.available.as_ref().filter(|_| !cfg!(test)) {
            mac::open_url(&cast.url);
        }
        self.touch();
    }

    /// 在设置里点的事有了结果。窗口在眼前就不用再说，那一行已经写着；关了或藏起来了才说在屏幕顶上。
    pub(super) fn report(&mut self, text: impl Into<String>) {
        if !self.settings_in_sight() {
            self.announce(text, ANNOUNCE);
        }
    }

    /// 设置窗口关了：看过的结果不留到下次打开。
    pub(super) fn forget_update_outcome(&mut self) {
        self.updates.outcome = self.updates.outcome.filter(|o| *o == Outcome::NeedsRestart);
    }

    /// 更新眼下的样子。
    pub fn update_state(&self) -> UpdateState {
        let version = || self.update_available().unwrap_or_default();
        match &self.updates.install {
            Install::Running { step: Step::Downloading { done, total }, .. } => {
                return UpdateState::Downloading { version: version(), done: *done, total: *total };
            }
            Install::Running { step: Step::Installing, .. } => return UpdateState::Installing(version()),
            Install::Ready(_) => return UpdateState::Waiting(version()),
            Install::No => {}
        }
        if self.updates.pending.is_some() && self.updates.manual {
            return UpdateState::Checking;
        }
        match (self.updates.outcome, self.update_available()) {
            (Some(Outcome::InstallFailed), Some(version)) => UpdateState::InstallFailed(version),
            (_, Some(version)) => UpdateState::Available(version),
            (Some(Outcome::NeedsRestart), None) => UpdateState::NeedsRestart,
            (Some(Outcome::UpToDate), None) => UpdateState::UpToDate,
            (Some(Outcome::CheckFailed), None) => UpdateState::CheckFailed,
            (Some(Outcome::NoFeed), None) => UpdateState::NoFeed,
            (Some(Outcome::InstallFailed) | None, None) => UpdateState::Idle,
        }
    }

    /// 更新完重新打开的第一次：说一声；屏幕录制要重新授权时打开欢迎窗，那里有授权按钮。
    pub fn greet_after_update(&mut self, args: impl Iterator<Item = String>) {
        let args: Vec<String> = args.collect();
        let ask = args.iter().any(|a| a == mac::UPDATED_ASK);
        if !ask && !args.iter().any(|a| a == mac::UPDATED) {
            return;
        }
        let version = crate::VERSION.split_whitespace().next().unwrap_or_default();
        self.announce(
            if ask {
                crate::trf!(
                    "已更新到 {version}。请重新允许一次屏幕录制",
                    "Updated to {version}. Please allow Screen Recording once more"
                )
            } else {
                crate::trf!("已更新到 {version}", "Updated to {version}")
            },
            Duration::from_secs(8),
        );
        if ask {
            self.open_welcome();
        }
    }

    /// 有新版时的版本号（菜单显示用）。
    pub fn update_available(&self) -> Option<String> {
        self.updates.available.as_ref().map(|cast| cast.version.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Lang, with_lang};

    fn complete(manual: bool, result: anyhow::Result<Option<Appcast>>) -> Ruler {
        let mut r = Ruler::new(Default::default(), None);
        let (tx, rx) = mpsc::channel();
        r.updates.pending = Some(rx);
        r.updates.manual = manual;
        tx.send(result).unwrap();
        r.poll_updates();
        r
    }

    #[test]
    fn update_hint_names_the_versioned_menu_item() {
        for (lang, item) in [(Lang::Zh, "更新到 Onspec 0.8.0"), (Lang::En, "Update to Onspec 0.8.0")] {
            let cast = Appcast {
                version: "0.8.0".into(),
                url: "https://example.org/download".into(),
                sha256: Default::default(),
                notes: Default::default(),
            };
            let r = with_lang(lang, || complete(true, Ok(Some(cast))));
            assert_eq!(r.update_available().as_deref(), Some("0.8.0"));
            assert!(r.toast_text().unwrap().contains(item));
        }
    }

    #[test]
    fn invalid_feed_does_not_report_a_network_outage() {
        let failure = || update::parse("{}", "https://example.org/appcast.json").map(Some);
        assert!(complete(false, failure()).toast_text().is_none());
        for (lang, expected) in
            [(Lang::Zh, "检查更新失败，请稍后重试"), (Lang::En, "Couldn't check for updates. Try again later.")]
        {
            let r = with_lang(lang, || complete(true, failure()));
            assert_eq!(r.toast_text(), Some(expected));
        }
    }

    fn cast(version: &str) -> Appcast {
        Appcast {
            version: version.into(),
            url: "https://example.org/download".into(),
            notes: Default::default(),
            sha256: Default::default(),
        }
    }

    /// 查到了 0.8.0、点了更新，等着 `tx` 报进度。
    fn installing() -> (Ruler, mpsc::Sender<Event>) {
        let mut r = complete(false, Ok(Some(cast("0.8.0"))));
        let (tx, rx) = mpsc::channel();
        r.updates.install = Install::Running { rx, step: Step::Downloading { done: 0, total: None } };
        (r, tx)
    }

    #[test]
    fn a_failed_install_can_be_tried_again() {
        let (mut r, tx) = installing();
        assert!(r.poll_updates(), "还在下载");
        tx.send(Event::Done(Err(anyhow::anyhow!("断网")))).unwrap();
        assert!(r.poll_updates());
        assert_eq!(r.update_state(), UpdateState::InstallFailed("0.8.0".into()));
        assert_eq!(r.update_available().as_deref(), Some("0.8.0"), "菜单里还在，可以再点");
        assert!(r.toast_text().is_some_and(|t| t.contains("下载页")));
    }

    #[test]
    fn the_download_reports_how_far_it_is() {
        let (mut r, tx) = installing();
        let state = |done, total| UpdateState::Downloading { version: "0.8.0".into(), done, total };
        assert_eq!(r.update_state(), state(0, None));
        tx.send(Event::Step(Step::Downloading { done: 1, total: Some(4) })).unwrap();
        tx.send(Event::Step(Step::Downloading { done: 2, total: Some(4) })).unwrap();
        let before = r.view_key();
        assert!(r.poll_updates());
        assert_eq!(r.update_state(), state(2, Some(4)), "一次收完，只看最新的");
        assert!(r.view_key() != before, "进度变了要重画");
        let before = r.view_key();
        r.poll_updates();
        assert!(r.view_key() == before, "没变就不重画");
        tx.send(Event::Step(Step::Installing)).unwrap();
        r.poll_updates();
        assert_eq!(r.update_state(), UpdateState::Installing("0.8.0".into()));
    }

    #[test]
    fn results_show_in_settings_and_move_to_the_top_of_the_screen_only_when_it_is_away() {
        let outcomes = || {
            [
                (Ok(None), UpdateState::UpToDate),
                (Err(anyhow::anyhow!("断网")), UpdateState::CheckFailed),
                (Ok(Some(cast("0.8.0"))), UpdateState::Available("0.8.0".into())),
            ]
        };
        for open in [true, false] {
            for (result, state) in outcomes() {
                let mut r = Ruler::new(Default::default(), None);
                if open {
                    r.settings_opened(None);
                }
                let (tx, rx) = mpsc::channel();
                (r.updates.pending, r.updates.manual) = (Some(rx), true);
                assert_eq!(r.update_state(), UpdateState::Checking);
                tx.send(result).unwrap();
                r.poll_updates();
                // 窗口关着时说过就算，不留到下次打开；新版本一直在
                let kept = open || matches!(state, UpdateState::Available(_));
                assert_eq!(r.update_state(), if kept { state.clone() } else { UpdateState::Idle });
                assert_eq!(r.toast_text().is_some(), !open, "{state:?}，设置开着 {open}");
                if let Some(toast) = r.shown_toast() {
                    assert!(matches!(toast.place, crate::ruler::ToastPlace::Top { .. }));
                }
            }
        }
    }

    #[test]
    fn a_version_found_in_the_background_waits_until_the_capture_is_over() {
        let mut r = Ruler::new(Default::default(), None);
        r.start_export_for_test(0);
        let (tx, rx) = mpsc::channel();
        r.updates.pending = Some(rx);
        tx.send(Ok(Some(cast("0.8.0")))).unwrap();
        r.poll_updates();
        assert_eq!(r.update_state(), UpdateState::Available("0.8.0".into()), "菜单和设置马上就有");
        assert!(r.toast_text().is_none(), "正在截图，不打断");
        r.export = Default::default();
        r.toast("已截区域并复制");
        r.poll_updates();
        assert_eq!(r.toast_text(), Some("已截区域并复制"), "截图的结果先说完");
        r.toast = None;
        r.poll_updates();
        assert!(r.toast_text().is_some_and(|t| t.contains("0.8.0")));
    }

    #[test]
    fn a_check_during_the_install_does_not_change_what_is_being_installed() {
        for found in [Some(cast("0.9.0")), None] {
            let (mut r, _tx) = installing();
            r.toast = None;
            let (tx, rx) = mpsc::channel();
            r.updates.pending = Some(rx);
            tx.send(Ok(found)).unwrap();
            r.poll_updates();
            assert_eq!(r.update_state().version(), Some("0.8.0"));
            assert!(r.toast_text().is_none());
        }
    }

    #[test]
    fn closing_settings_forgets_the_result() {
        let mut r = Ruler::new(Default::default(), None);
        r.settings_opened(None);
        r.updates.outcome = Some(Outcome::UpToDate);
        assert_eq!(r.update_state(), UpdateState::UpToDate);
        r.settings_closed();
        assert_eq!(r.update_state(), UpdateState::Idle);
    }

    #[test]
    fn updating_from_the_menu_opens_settings_to_show_the_progress() {
        let (mut r, _tx) = installing();
        r.take_effects();
        r.install_update_from_menu();
        assert!(matches!(
            r.take_effects().as_slice(),
            [crate::host::Effect::OpenSettings(Some(crate::model::settings_model::Page::General))]
        ));
    }

    #[test]
    fn the_first_launch_after_an_update_asks_for_permission_only_when_needed() {
        for (arg, toast, welcome) in [("--updated", true, false), ("--updated-ask", true, true), ("-x", false, false)] {
            let mut r = Ruler::new(Default::default(), None);
            r.take_effects();
            r.greet_after_update([arg.to_string()].into_iter());
            assert_eq!(r.toast_text().is_some(), toast, "{arg}");
            assert_eq!(!r.take_effects().is_empty(), welcome, "{arg}");
        }
    }
}
