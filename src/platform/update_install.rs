//! 装更新：后台下载这台 Mac 的 DMG，校验后把新版放到正在运行的 .app 旁边（`prepare`）；
//! 主线程等用户手上没事了再换上（`Staged::swap`），退出后重新打开（`mac::relaunch_after_exit`）。
//! 做法和 website/install.sh 一样：先放到同一个文件夹，最后只是两次改名，中途失败不会留下半个应用。

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;

use anyhow::{Context as _, Result, bail};

use super::update::{Appcast, local_http};

const BUNDLE_ID: &str = "io.github.hold-baby.onspec";
const RELEASES: &str = "https://github.com/hold-baby/onspec/releases/download";
/// 临时文件夹的名字：`.onspec-update.<进程号>`，和应用在同一个文件夹里。
const STAGE_PREFIX: &str = ".onspec-update.";

/// 下载、校验好的新版，等着换上。没换成就丢掉时，临时文件夹一起删。
#[derive(Debug)]
pub struct Staged {
    dir: PathBuf,
    dest: PathBuf,
    /// 系统会把新版当成另一个应用，原来的屏幕录制授权对它无效（ad-hoc 签名每个版本都不一样）。
    pub loses_permission: bool,
}

impl Staged {
    fn new_app(&self) -> PathBuf {
        self.dir.join("Onspec.app")
    }

    /// 换上新版。旧的先留在临时文件夹里（进程还在用它），退出后由重新打开的脚本删掉；换不成时放回去。
    pub fn swap(&self) -> Result<()> {
        let old = self.dir.join("old.app");
        std::fs::rename(&self.dest, &old).with_context(|| {
            crate::msg!("macOS 不让替换 {}", "macOS didn't allow replacing {}", self.dest.display())
        })?;
        if let Err(err) = std::fs::rename(self.new_app(), &self.dest) {
            std::fs::rename(&old, &self.dest).context("旧版放不回去")?; // i18n: 不翻（只进日志）
            return Err(err).context(crate::msg!("换不上新版", "Couldn't put the new version in place"));
        }
        Ok(())
    }

    /// 换好了：临时文件夹（里面是旧版）交给重新打开的脚本删。
    pub fn into_leftovers(self) -> PathBuf {
        let dir = self.dir.clone();
        std::mem::forget(self);
        dir
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        // 旧版还在里面（没放回去）时不能删
        if !self.dir.join("old.app").exists() {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

/// 后台准备更新。
pub fn start(cast: Appcast) -> mpsc::Receiver<Result<Staged>> {
    let (tx, rx) = mpsc::channel();
    let dest = objc2_foundation::NSBundle::mainBundle().bundlePath().to_string();
    std::thread::spawn(move || {
        let _ = tx.send(prepare(&cast, Path::new(&dest), super::update::APPCAST_URL.unwrap_or_default()));
    });
    rx
}

/// 这台 Mac 的芯片，写法同 Release 附件名。问系统，不看自己编的是哪种：Intel 版可能跑在 Rosetta 里。
fn chip() -> &'static str {
    let arm = run(Command::new("/usr/sbin/sysctl").args(["-n", "hw.optional.arm64"]));
    if arm.is_ok_and(|out| out.trim() == "1") { "apple-silicon" } else { "intel" }
}

/// 安装包地址：GitHub Release 的附件；本机调试时和 appcast 放在一起。
fn dmg_url(version: &str, chip: &str, feed: &str) -> String {
    match feed.rsplit_once('/') {
        Some((base, _)) if local_http(feed) => format!("{base}/Onspec-{chip}.dmg"),
        _ => format!("{RELEASES}/v{version}/Onspec-{chip}.dmg"),
    }
}

fn prepare(cast: &Appcast, dest: &Path, feed: &str) -> Result<Staged> {
    let chip = chip();
    let expected = cast.sha256.get(chip).context("appcast 里没有安装包的校验值")?; // i18n: 不翻（只进日志）
    // 没装好的（直接在 DMG 里、或被系统挪到只读的临时位置运行）换不了
    if dest.extension().is_none_or(|e| e != "app") || dest.components().any(|c| c.as_os_str() == "AppTranslocation") {
        bail!(crate::msg!("Onspec 没有装进「应用程序」", "Onspec isn't installed in Applications"));
    }
    let parent = dest.parent().context("应用没有上级文件夹")?; // i18n: 不翻（只进日志）
    let dir = parent.join(format!("{STAGE_PREFIX}{}", std::process::id()));
    std::fs::create_dir(&dir).with_context(|| crate::msg!("{} 写不进去", "Can't write to {}", parent.display()))?;
    let mut staged = Staged { dir, dest: dest.to_owned(), loses_permission: true };

    let url = dmg_url(&cast.version, chip, feed);
    log::info!("下载更新 {url}");
    let dmg = staged.dir.join("Onspec.dmg");
    let proto = if local_http(&url) { "=http" } else { "=https" };
    run(Command::new("/usr/bin/curl")
        .args(["-q", "--silent", "--show-error", "--fail", "--location", "--proto", proto, "--proto-redir", proto])
        .args(["--retry", "2", "--connect-timeout", "15", "--max-time", "600", "--max-filesize", "67108864", "-o"])
        .arg(&dmg)
        .arg(&url))
    .context(crate::msg!("下载失败", "The download failed"))?;

    let sum = run(Command::new("/usr/bin/shasum").args(["-a", "256"]).arg(&dmg))?;
    if !sum.split_whitespace().next().is_some_and(|s| s.eq_ignore_ascii_case(expected)) {
        bail!(crate::msg!("安装包校验不对", "The download doesn't match its checksum"));
    }

    let mount = staged.dir.join("dmg");
    std::fs::create_dir(&mount)?;
    run(Command::new("/usr/bin/hdiutil")
        .args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-quiet", "-mountpoint"])
        .arg(&mount)
        .arg(&dmg))?;
    let copied = run(Command::new("/usr/bin/ditto").arg(mount.join("Onspec.app")).arg(staged.new_app()));
    let detached = run(Command::new("/usr/bin/hdiutil").args(["detach", "-quiet", "-force"]).arg(&mount));
    copied?;
    detached?;

    let app = staged.new_app();
    run(Command::new("/usr/bin/codesign").args(["--verify", "--strict"]).arg(&app))?;
    let info = |key: &str| {
        run(Command::new("/usr/bin/plutil")
            .args(["-extract", key, "raw", "-o", "-"])
            .arg(app.join("Contents/Info.plist")))
        .map(|s| s.trim().to_owned())
    };
    let (id, version) = (info("CFBundleIdentifier")?, info("CFBundleShortVersionString")?);
    if id != BUNDLE_ID || version != cast.version {
        bail!("安装包里是 {id} {version}，不是 Onspec {}", cast.version); // i18n: 不翻（只进日志）
    }
    staged.loses_permission = !same_app_to_macos(dest, &app);
    log::info!("更新 {version} 准备好了；屏幕录制授权{}", if staged.loses_permission { "要重新给" } else { "保留" });
    Ok(staged)
}

/// 新版满不满足旧版的签名要求：系统按它认应用，满足时授权跟着过去。
fn same_app_to_macos(old: &Path, new: &Path) -> bool {
    let Ok(text) = run(Command::new("/usr/bin/codesign").args(["-d", "-r-"]).arg(old)) else { return false };
    let Some((_, requirement)) = text.split_once("designated => ") else { return false };
    let requirement = format!("-R={}", requirement.lines().next().unwrap_or_default());
    run(Command::new("/usr/bin/codesign").args(["--verify", &requirement]).arg(new)).is_ok()
}

/// 跑一个系统命令，返回标准输出；失败时带上它的报错。
fn run(command: &mut Command) -> Result<String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let out = command.stdin(Stdio::null()).output().with_context(|| name.clone())?;
    if !out.status.success() {
        bail!("{name}（{}）：{}", out.status, String::from_utf8_lossy(&out.stderr).trim()); // i18n: 不翻（只进日志）
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_package_comes_from_the_release_of_that_version() {
        let feed = "https://hold-baby.github.io/onspec/appcast.json";
        assert_eq!(
            dmg_url("0.2.0", "intel", feed),
            "https://github.com/hold-baby/onspec/releases/download/v0.2.0/Onspec-intel.dmg"
        );
        assert_eq!(
            dmg_url("0.2.0", "intel", "http://127.0.0.1:8787/appcast.json"),
            "http://127.0.0.1:8787/Onspec-intel.dmg"
        );
    }

    fn stage(name: &str) -> (PathBuf, Staged) {
        let root = std::env::temp_dir().join(format!("onspec-{name}-{}", std::process::id()));
        let dir = root.join("stage");
        std::fs::create_dir_all(dir.join("Onspec.app")).unwrap();
        std::fs::write(dir.join("Onspec.app/v"), "new").unwrap();
        std::fs::create_dir_all(root.join("Onspec.app")).unwrap();
        std::fs::write(root.join("Onspec.app/v"), "old").unwrap();
        let staged = Staged { dir, dest: root.join("Onspec.app"), loses_permission: true };
        (root, staged)
    }

    #[test]
    fn swapping_puts_the_new_app_in_place_and_keeps_the_old_one_until_exit() {
        let (root, staged) = stage("swap");
        staged.swap().unwrap();
        assert_eq!(std::fs::read_to_string(root.join("Onspec.app/v")).unwrap(), "new");
        let left = staged.into_leftovers();
        assert_eq!(std::fs::read_to_string(left.join("old.app/v")).unwrap(), "old");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_failed_swap_puts_the_old_app_back() {
        let (root, staged) = stage("back");
        std::fs::remove_dir_all(staged.new_app()).unwrap();
        assert!(staged.swap().is_err());
        assert_eq!(std::fs::read_to_string(root.join("Onspec.app/v")).unwrap(), "old");
        drop(staged);
        assert!(!root.join("stage").exists(), "没换成时临时文件夹要删掉");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// 真的下载、校验、替换一遍。要本机起一个放着 appcast.json 和 DMG 的服务，用环境变量指过来：
    /// `UPDATE_FEED=http://127.0.0.1:8790/appcast.json UPDATE_APP=/tmp/x/Onspec.app cargo test -- --ignored updates_for_real`
    /// 新旧两版用同一张证书签时再加 `UPDATE_KEEPS_PERMISSION=1`。
    #[test]
    #[ignore = "要本机服务和一份可以替换的应用"]
    fn updates_for_real() {
        let (feed, app) = (std::env::var("UPDATE_FEED").unwrap(), std::env::var("UPDATE_APP").unwrap());
        let json = run(Command::new("/usr/bin/curl").args(["-sf", &feed])).unwrap();
        let cast = super::super::update::parse(&json, &feed).unwrap();
        let mut wrong = cast.clone();
        wrong.sha256.values_mut().for_each(|sum| *sum = "0".repeat(64));
        let err = prepare(&wrong, Path::new(&app), &feed).unwrap_err();
        assert!(crate::i18n::with_lang(crate::i18n::Lang::En, || format!("{err}")).contains("checksum"), "{err}");
        let staged = prepare(&cast, Path::new(&app), &feed).unwrap();
        let keeps = std::env::var_os("UPDATE_KEEPS_PERMISSION").is_some();
        assert_eq!(staged.loses_permission, !keeps, "同一张证书签的保留授权，ad-hoc 签名的不保留");
        assert!(same_app_to_macos(Path::new(&app), Path::new(&app)));
        staged.swap().unwrap();
        assert!(super::super::mac::relaunch(Path::new(&app), Some(&staged.into_leftovers()), Some(false)));
    }
}
