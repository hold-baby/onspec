//! 装更新：后台下载这台 Mac 的 DMG，校验后把新版放到正在运行的 .app 旁边（`prepare`）；
//! 主线程等用户手上没事了再换上（`Staged::swap`），退出后重新打开（`mac::relaunch_after_exit`）。
//! 做法和 website/install.sh 一样：先放到同一个文件夹，最后只是两次改名，中途失败不会留下半个应用。

use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};

use super::update::{Appcast, local_http};

const BUNDLE_ID: &str = "io.github.hold-baby.onspec";
const RELEASES: &str = "https://github.com/hold-baby/onspec/releases/download";
/// 临时文件夹的名字：`.onspec-update.<进程号>`，和应用在同一个文件夹里。
const STAGE_PREFIX: &str = ".onspec-update.";
/// 下载时多久看一次下了多少。
const REPORT_EVERY: Duration = Duration::from_millis(100);
/// 启动后多久清理上次没做完的更新：刚退出就又打开时，`UNPACK` 可能还在收尾，等它做完。
const CLEAR_AFTER: Duration = Duration::from_secs(10);

/// 挂上安装包 `$0`（挂载点 `$1`），把应用复制到 `$2`，再推出。三步放在一个子进程里：
/// 做到一半应用退出了（用户退出、崩溃、强制退出），它也会做完，不把安装包留在挂载状态。
const UNPACK: &str = r#"/usr/bin/hdiutil attach -nobrowse -readonly -noautoopen -quiet -mountpoint "$1" "$0" ||
  { echo "hdiutil attach: $?" >&2; exit 1; }
/usr/bin/ditto "$1/Onspec.app" "$2"; copied=$?
/usr/bin/hdiutil detach -quiet -force "$1" || { echo "hdiutil detach: $?" >&2; exit 1; }
exit $copied"#;

/// 准备更新走到哪一步。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// 下了多少字节；`total` 要等服务器答复了才知道。
    Downloading { done: u64, total: Option<u64> },
    /// 下完了，在校验、解包。
    Installing,
}

/// 后台线程报回来的。
pub enum Event {
    Step(Step),
    Done(Result<Staged>),
}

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

/// 后台准备更新：先报几次 `Step`，最后一个是 `Done`。
pub fn start(cast: Appcast) -> mpsc::Receiver<Event> {
    let (tx, rx) = mpsc::channel();
    let dest = objc2_foundation::NSBundle::mainBundle().bundlePath().to_string();
    std::thread::spawn(move || {
        let feed = super::update::APPCAST_URL.unwrap_or_default();
        let staged = prepare(&cast, Path::new(&dest), feed, &|step| {
            let _ = tx.send(Event::Step(step));
        });
        let _ = tx.send(Event::Done(staged));
    });
    rx
}

/// 上次更新没做完应用就没了（退出、崩溃、断电）：推出还挂着的安装包，删掉留在应用旁边的临时文件夹。启动时调一次，在后台做。
pub fn clear_abandoned() {
    let bundle = objc2_foundation::NSBundle::mainBundle().bundlePath().to_string();
    let Some(parent) = Path::new(&bundle).parent().map(Path::to_owned) else { return };
    std::thread::spawn(move || {
        std::thread::sleep(CLEAR_AFTER);
        for dir in abandoned(&parent, running) {
            match clear(&dir) {
                Ok(()) => log::info!("清掉了上次没做完的更新 {}", dir.display()),
                Err(err) => log::warn!("上次没做完的更新清不掉（{}）：{err:#}", dir.display()),
            }
        }
    });
}

/// `parent` 里没人用了的临时文件夹：名字里那个进程已经不在。
fn abandoned(parent: &Path, running: impl Fn(i32) -> bool) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(parent) else { return Vec::new() };
    let gone = |e: &std::fs::DirEntry| {
        let name = e.file_name();
        let pid = name.to_str().and_then(|n| n.strip_prefix(STAGE_PREFIX)).and_then(|pid| pid.parse().ok());
        // file_type 不跟着符号链接走
        pid.is_some_and(|pid| !running(pid)) && e.file_type().is_ok_and(|t| t.is_dir())
    };
    entries.flatten().filter(gone).map(|e| e.path()).collect()
}

fn running(pid: i32) -> bool {
    objc2_app_kit::NSRunningApplication::runningApplicationWithProcessIdentifier(pid).is_some()
}

fn clear(dir: &Path) -> Result<()> {
    let mount = dir.join("dmg");
    // 挂着东西的文件夹和外面不在同一个设备上
    if std::fs::metadata(&mount).is_ok_and(|m| std::fs::metadata(dir).is_ok_and(|d| d.dev() != m.dev())) {
        run(Command::new("/usr/bin/hdiutil").args(["detach", "-quiet", "-force"]).arg(&mount))?;
    }
    Ok(std::fs::remove_dir_all(dir)?)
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

fn prepare(cast: &Appcast, dest: &Path, feed: &str, report: &dyn Fn(Step)) -> Result<Staged> {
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
    let started = Instant::now();
    download(&url, &dmg, &staged.dir.join("headers"), report)
        .context(crate::msg!("下载失败", "The download failed"))?;
    let size = std::fs::metadata(&dmg).map_or(0, |m| m.len());
    log::info!("安装包下载完：{size} 字节，用时 {:.1?}", started.elapsed());
    report(Step::Installing);
    let started = Instant::now();

    let sum = run(Command::new("/usr/bin/shasum").args(["-a", "256"]).arg(&dmg))?;
    if !sum.split_whitespace().next().is_some_and(|s| s.eq_ignore_ascii_case(expected)) {
        bail!(crate::msg!("安装包校验不对", "The download doesn't match its checksum"));
    }

    let mount = staged.dir.join("dmg");
    std::fs::create_dir(&mount)?;
    let app = staged.new_app();
    run(Command::new("/bin/sh").args(["-c", UNPACK]).arg(&dmg).arg(&mount).arg(&app))?;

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
    log::info!(
        "更新 {version} 准备好了（校验、解包用时 {:.1?}）；屏幕录制授权{}",
        started.elapsed(),
        if staged.loses_permission { "要重新给" } else { "保留" }
    );
    Ok(staged)
}

/// 用 curl 把 `url` 下到 `to`，边下边报下了多少。总大小从 `headers`（curl 存的响应头）里看。
fn download(url: &str, to: &Path, headers: &Path, report: &dyn Fn(Step)) -> Result<()> {
    let proto = if local_http(url) { "=http" } else { "=https" };
    let mut child = Command::new("/usr/bin/curl")
        .args(["-q", "--silent", "--show-error", "--fail", "--location", "--proto", proto, "--proto-redir", proto])
        .args(["--retry", "2", "--connect-timeout", "15", "--max-time", "600", "--max-filesize", "67108864"])
        .arg("--dump-header")
        .arg(headers)
        .arg("-o")
        .arg(to)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("curl")?;
    while child.try_wait()?.is_none() {
        let done = std::fs::metadata(to).map_or(0, |m| m.len());
        let total = std::fs::read_to_string(headers).ok().and_then(|h| content_length(&h));
        report(Step::Downloading { done, total });
        std::thread::sleep(REPORT_EVERY);
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        bail!("curl（{}）：{}", out.status, String::from_utf8_lossy(&out.stderr).trim()); // i18n: 不翻（只进日志）
    }
    Ok(())
}

/// 安装包有多大：响应头里最后一次成功答复的 Content-Length。跳转、重试时头是一段接一段的，跳转那段的长度不算。
fn content_length(headers: &str) -> Option<u64> {
    let (mut ok, mut length) = (false, None);
    for line in headers.lines() {
        if line.starts_with("HTTP/") {
            ok = line.split_whitespace().nth(1) == Some("200");
            length = None;
        } else if let Some((name, value)) = line.split_once(':')
            && ok
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().ok().filter(|n| *n > 0);
        }
    }
    length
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

    #[test]
    fn the_size_comes_from_the_last_successful_response() {
        let redirect = "HTTP/2 302 \r\nlocation: https://x\r\ncontent-length: 12\r\n\r\n";
        assert_eq!(content_length(redirect), None, "跳转那段的长度不是安装包的");
        assert_eq!(content_length(&format!("{redirect}HTTP/2 200 \r\nContent-Length: 3919382\r\n")), Some(3919382));
        assert_eq!(content_length("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n"), None);
        assert_eq!(content_length("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n"), None);
        assert_eq!(content_length("HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nHTTP/1.1 503 Busy\r\n"), None);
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
    fn only_folders_of_processes_that_are_gone_are_cleared() {
        let root = std::env::temp_dir().join(format!("onspec-abandoned-{}", std::process::id()));
        for dir in ["11/dmg", "11/Onspec.app", "22", "x"] {
            std::fs::create_dir_all(root.join(format!("{STAGE_PREFIX}{dir}"))).unwrap();
        }
        std::fs::create_dir_all(root.join("Onspec.app")).unwrap();
        std::fs::write(root.join(format!("{STAGE_PREFIX}33")), "").unwrap();
        std::os::unix::fs::symlink(root.join("Onspec.app"), root.join(format!("{STAGE_PREFIX}44"))).unwrap();
        let left = root.join(format!("{STAGE_PREFIX}11"));
        assert_eq!(
            abandoned(&root, |pid| pid == 22),
            std::slice::from_ref(&left),
            "22 还在更新；其余的不是更新留下的文件夹"
        );
        clear(&left).unwrap();
        assert!(!left.exists() && root.join("Onspec.app").exists());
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
        let err = prepare(&wrong, Path::new(&app), &feed, &|_| ()).unwrap_err();
        assert!(crate::i18n::with_lang(crate::i18n::Lang::En, || format!("{err}")).contains("checksum"), "{err}");
        let steps = std::cell::RefCell::new(Vec::new());
        let staged = prepare(&cast, Path::new(&app), &feed, &|step| steps.borrow_mut().push(step)).unwrap();
        assert!(matches!(steps.borrow().first(), Some(Step::Downloading { .. })), "{steps:?}");
        assert_eq!(steps.borrow().last(), Some(&Step::Installing));
        let keeps = std::env::var_os("UPDATE_KEEPS_PERMISSION").is_some();
        assert_eq!(staged.loses_permission, !keeps, "同一张证书签的保留授权，ad-hoc 签名的不保留");
        assert!(same_app_to_macos(Path::new(&app), Path::new(&app)));
        staged.swap().unwrap();
        assert!(super::super::mac::relaunch(Path::new(&app), Some(&staged.into_leftovers()), Some(false)));
    }
}
