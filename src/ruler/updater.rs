//! 定时检查更新、菜单里的「检查更新…」/「下载 Onspec x.y.z…」。拉取和校验在 crate::platform::update。

use std::sync::mpsc;
use std::time::{Duration, SystemTime};

use super::Ruler;
use crate::platform::update::{self, Appcast};

/// 启动后多久第一次检查（别和启动抢资源），之后每隔多久查一次；没查成（比如刚开机还没联网）隔多久重试。
const FIRST_CHECK: Duration = Duration::from_secs(10);
const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const RETRY: Duration = Duration::from_secs(60 * 60);

pub struct Updates {
    pending: Option<mpsc::Receiver<anyhow::Result<Option<Appcast>>>>,
    /// 墙上时钟：`Instant` 在 Mac 睡眠时不走，每晚合盖的笔记本会拖成好几天才查一次。
    next_check: SystemTime,
    /// 用户从菜单点的这次：结果（包括「已是最新」和失败）要告诉他。
    manual: bool,
    available: Option<Appcast>,
}

impl Default for Updates {
    fn default() -> Self {
        Self { pending: None, next_check: SystemTime::now() + FIRST_CHECK, manual: false, available: None }
    }
}

impl Ruler {
    /// 每个 tick：到点就在后台查一次，查完收结果。
    pub(super) fn poll_updates(&mut self) {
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
                    let item = crate::platform::status_item::download_title(&cast.version);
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

    /// 菜单「检查更新…」。
    pub(super) fn check_updates_now(&mut self) {
        if self.updates.pending.is_none() {
            self.start_update_check(true);
        } else {
            self.updates.manual = true;
        }
        self.touch();
    }

    /// 菜单「下载 Onspec x.y.z…」：打开下载页。
    pub(super) fn download_update(&mut self) {
        let Some(cast) = &self.updates.available else {
            self.check_updates_now();
            return;
        };
        log::info!("打开下载页 {}", cast.url);
        crate::platform::mac::open_url(&cast.url);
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
    fn download_hint_names_the_versioned_menu_item() {
        for (lang, item) in [(Lang::Zh, "下载 Onspec 0.8.0…"), (Lang::En, "Download Onspec 0.8.0…")] {
            let cast = Appcast {
                version: "0.8.0".into(),
                url: "https://example.org/download".into(),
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
}
