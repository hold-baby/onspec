//! 定时检查更新、设置里的「检查更新」、菜单里的「更新到 Onspec x.y.z」。
//! 拉取和校验在 crate::platform::update，下载和替换在 crate::platform::update_install。

use std::sync::mpsc;
use std::time::{Duration, SystemTime};

use super::Ruler;
use crate::platform::mac;
use crate::platform::update::{self, Appcast};
use crate::platform::update_install::{self, Staged};

/// 启动后多久第一次检查（别和启动抢资源），之后每隔多久查一次；没查成（比如刚开机还没联网）隔多久重试。
const FIRST_CHECK: Duration = Duration::from_secs(10);
const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const RETRY: Duration = Duration::from_secs(60 * 60);

pub struct Updates {
    pending: Option<mpsc::Receiver<anyhow::Result<Option<Appcast>>>>,
    /// 墙上时钟：`Instant` 在 Mac 睡眠时不走，每晚合盖的笔记本会拖成好几天才查一次。
    next_check: SystemTime,
    /// 用户在设置里点的这次：结果（包括「已是最新」和失败）要告诉他。
    manual: bool,
    available: Option<Appcast>,
    install: Install,
}

/// 用户点了更新之后走到哪一步。
#[derive(Default)]
enum Install {
    #[default]
    No,
    Downloading(mpsc::Receiver<anyhow::Result<Staged>>),
    /// 下载、校验好了，等用户手上没事再换上、重新打开。
    Ready(Staged),
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            pending: None,
            next_check: SystemTime::now() + FIRST_CHECK,
            manual: false,
            available: None,
            install: Install::No,
        }
    }
}

impl Ruler {
    /// 每个 tick。返回 false 表示新版已经换上，要退出让它重新打开。
    pub(super) fn poll_updates(&mut self) -> bool {
        self.poll_update_check();
        self.poll_install()
    }

    /// 到点就在后台查一次，查完收结果。
    fn poll_update_check(&mut self) {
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
                    let item = crate::platform::status_item::update_title(&cast.version);
                    self.toast_for(
                        crate::trf!("有新版本，点菜单栏图标 › {item}", "Update available. Menu bar icon › {item}"),
                        Duration::from_secs(6),
                    );
                }
                self.updates.available = Some(cast);
            }
            Ok(None) => {
                log::info!("已是最新版本");
                self.updates.available = None;
                if manual {
                    self.toast(crate::trf!("已是最新版本（{}）", "You're up to date ({})", crate::VERSION));
                }
            }
            Err(err) => {
                log::warn!("检查更新失败：{err:#}", err = crate::i18n::Zh(&err));
                if manual {
                    self.toast(crate::tr!("检查更新失败，请稍后重试", "Couldn't check for updates. Try again later."));
                }
            }
        }
        self.touch();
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
                self.toast(crate::tr!("这个版本没有配置更新地址", "This build has no update address configured"))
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

    /// 菜单「更新到 Onspec x.y.z」、设置里的「更新」：下载安装，完了自动重新打开。还不知道有没有新版时先查。
    pub(super) fn install_update(&mut self) {
        if self.updating() {
            return;
        }
        let Some(cast) = self.updates.available.clone() else {
            self.check_updates_now();
            return;
        };
        self.toast_for(
            crate::trf!(
                "正在下载 Onspec {}，完成后自动重新打开",
                "Downloading Onspec {}. It reopens when done",
                cast.version
            ),
            Duration::from_secs(6),
        );
        self.updates.install = Install::Downloading(update_install::start(cast));
        self.touch();
    }

    /// 正在下载、安装更新。
    pub fn updating(&self) -> bool {
        !matches!(self.updates.install, Install::No)
    }

    fn poll_install(&mut self) -> bool {
        if let Install::Downloading(rx) = &self.updates.install {
            let result = match rx.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(mpsc::TryRecvError::Disconnected) => Err(anyhow::anyhow!("更新的线程意外退出")), // i18n: 不翻（只进日志）
            };
            match result {
                Ok(staged) => self.updates.install = Install::Ready(staged),
                Err(err) => self.install_failed(&err),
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
            self.toast(crate::tr!("已更新，请退出后重新打开 Onspec", "Updated. Quit and reopen Onspec"));
            self.updates.available = None;
            return true;
        }
        log::info!("更新已换上，退出后重新打开");
        self.apply(crate::platform::hotkeys::Command::Quit)
    }

    /// 自己装不了：说一声，打开下载页让用户手动装。
    fn install_failed(&mut self, err: &anyhow::Error) {
        log::error!("更新失败：{err:#}", err = crate::i18n::Zh(err));
        self.updates.install = Install::No;
        self.toast_for(
            crate::tr!("没能自动更新，已打开下载页", "Couldn't update automatically. The download page is open"),
            Duration::from_secs(6),
        );
        if let Some(cast) = self.updates.available.as_ref().filter(|_| !cfg!(test)) {
            mac::open_url(&cast.url);
        }
        self.touch();
    }

    /// 更新完重新打开的第一次：说一声；屏幕录制要重新授权时打开欢迎窗，那里有授权按钮。
    pub fn greet_after_update(&mut self, args: impl Iterator<Item = String>) {
        let args: Vec<String> = args.collect();
        let ask = args.iter().any(|a| a == mac::UPDATED_ASK);
        if !ask && !args.iter().any(|a| a == mac::UPDATED) {
            return;
        }
        let version = crate::VERSION.split_whitespace().next().unwrap_or_default();
        self.toast_for(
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

    #[test]
    fn a_failed_install_can_be_tried_again() {
        let cast = Appcast {
            version: "0.8.0".into(),
            url: "https://example.org/download".into(),
            notes: Default::default(),
            sha256: Default::default(),
        };
        let mut r = complete(false, Ok(Some(cast)));
        let (tx, rx) = mpsc::channel();
        r.updates.install = Install::Downloading(rx);
        assert!(r.updating());
        assert!(r.poll_updates(), "还在下载");
        tx.send(Err(anyhow::anyhow!("断网"))).unwrap();
        assert!(r.poll_updates());
        assert!(!r.updating());
        assert_eq!(r.update_available().as_deref(), Some("0.8.0"), "菜单里还在，可以再点");
        assert!(r.toast_text().is_some_and(|t| t.contains("下载页")));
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
