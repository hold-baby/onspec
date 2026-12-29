//! 更新检查：拉官网的 appcast.json，比版本号，有新版就提示；用户点了才下载安装（`update_install`），装不了时打开下载页。
//! 地址打包时用 `ONSPEC_APPCAST_URL` 编进来，没配就完全不联网。

use std::collections::BTreeMap;
use std::process::Command;
use std::sync::mpsc;

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

/// 打包时编进来的 appcast 地址；None 表示这个构建不检查更新。
pub const APPCAST_URL: Option<&str> = option_env!("ONSPEC_APPCAST_URL");

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Appcast {
    pub version: String,
    /// 下载页：不能自己装更新时打开它。
    pub url: String,
    /// 每种芯片的安装包的 SHA-256（键同 Release 附件名里的芯片）。
    #[serde(default)]
    pub sha256: BTreeMap<String, String>,
    #[serde(default)]
    pub notes: Notes,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Notes {
    #[serde(default)]
    pub zh: String,
    #[serde(default)]
    pub en: String,
}

/// `latest` 比 `current` 新：按点分的数字逐段比，缺的段当 0；`current` 可以带构建信息（`0.5.0 (abc)`）。
pub fn newer(current: &str, latest: &str) -> bool {
    // 远端只接受正式版。本地先去掉构建信息，避免把构建号里的连字符当作预发布标记。
    let version = current.split_whitespace().next().unwrap_or_default();
    let version = version.split_once('+').map_or(version, |(v, _)| v);
    let (core, prerelease) = version.split_once('-').map_or((version, false), |(v, _)| (v, true));
    let parts = |v: &str| -> Vec<u64> { v.split('.').map(|p| p.parse().unwrap_or(0)).collect() };
    let (a, b) = (parts(core), parts(latest));
    let len = a.len().max(b.len());
    let at = |v: &[u64], i: usize| v.get(i).copied().unwrap_or(0);
    (0..len).map(|i| at(&b, i).cmp(&at(&a, i))).find(|o| o.is_ne()).map_or(prerelease, |o| o.is_gt())
}

/// 解析并校验：下载页必须和 appcast 同一个主机，且是 https（本机调试的 127.0.0.1 / localhost 允许 http），
/// 免得 appcast 被篡改时把人引到别处。
pub fn parse(json: &str, appcast_url: &str) -> Result<Appcast> {
    let cast: Appcast = serde_json::from_str(json).context("appcast 格式不对")?; // i18n: 不翻（只进日志）
    if !plain_version(&cast.version) {
        bail!("appcast 版本号不对：{:?}", cast.version); // i18n: 不翻（只进日志）
    }
    let (feed_scheme, feed_host) = origin(appcast_url).context("appcast 地址不对")?; // i18n: 不翻（只进日志）
    let (scheme, host) = origin(&cast.url).context("下载页地址不对")?; // i18n: 不翻（只进日志）
    if host != feed_host {
        bail!("下载页 {} 和 appcast 不在同一个主机", cast.url); // i18n: 不翻（只进日志）
    }
    if scheme != "https" && !(local_http(&cast.url) && feed_scheme == "http") {
        bail!("下载页不是 https：{}", cast.url); // i18n: 不翻（只进日志）
    }
    Ok(cast)
}

/// 版本号会显示在菜单和 toast 里：只认「数字.数字…」（最多 4 段、20 个字符），被篡改的 appcast 塞不进别的文字。
fn plain_version(v: &str) -> bool {
    v.len() <= 20
        && v.split('.').count() <= 4
        && v.split('.').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// `scheme://host[:port]/…` 的 scheme 和 host（含端口，小写）。带 `@`、`\`、空白、控制字符的一律不认：
/// 各家 URL 解析器对它们的理解不一样（浏览器把 `\` 当 `/`），这里认出的主机可能不是最后打开的主机。
fn origin(url: &str) -> Option<(String, String)> {
    if url.chars().any(|c| c == '@' || c == '\\' || c.is_whitespace() || c.is_control()) {
        return None;
    }
    let (scheme, rest) = url.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?.to_ascii_lowercase();
    let (name, port) = host.rsplit_once(':').map_or((host.as_str(), None), |(n, p)| (n, Some(p)));
    let name_ok = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    let port_ok = port.is_none_or(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    (name_ok && port_ok).then(|| (scheme.to_ascii_lowercase(), host.clone()))
}

/// 本机调试用的 http 地址（http://127.0.0.1…、http://localhost…）。
pub(super) fn local_http(url: &str) -> bool {
    origin(url).is_some_and(|(scheme, host)| {
        let name = host.rsplit_once(':').map_or(host.as_str(), |(n, _)| n);
        scheme == "http" && matches!(name, "127.0.0.1" | "localhost")
    })
}

/// 后台拉一次 appcast。结果：Ok(Some) 有新版，Ok(None) 已是最新。
pub fn check(current: &'static str) -> Option<mpsc::Receiver<Result<Option<Appcast>>>> {
    let url = APPCAST_URL?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(
            fetch(url).and_then(|json| parse(&json, url)).map(|cast| newer(current, &cast.version).then_some(cast)),
        );
    });
    Some(rx)
}

fn fetch(url: &str) -> Result<String> {
    // -q 必须是第一个参数：不读用户的 ~/.curlrc；只走 https，重定向也不能降级（本机调试除外）
    let proto = if local_http(url) { "=http" } else { "=https" };
    let out = Command::new("/usr/bin/curl")
        .args(["-q", "--silent", "--show-error", "--fail", "--location", "--proto", proto, "--proto-redir", proto])
        .args(["--max-time", "15", "--max-filesize", "65536", url])
        .output()
        .context("运行 curl")?; // i18n: 不翻（只进日志）
    if !out.status.success() {
        bail!("拉 appcast 失败（{}）：{}", out.status, String::from_utf8_lossy(&out.stderr).trim()); // i18n: 不翻（只进日志）
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_release_supersedes_only_matching_or_older_prereleases() {
        assert!(newer("0.8.0-beta.1 (abc)", "0.8.0"));
        assert!(newer("0.8.0-rc.2+build.7", "0.8"));
        assert!(newer("0.8.1-beta.9", "0.8.2"));
        assert!(!newer("0.8.2-beta.1", "0.8.1"));
        assert!(!newer("0.8.1+ci-12 (abc-dirty)", "0.8.1"));
        assert!(!newer("0.8.1 (abc-dirty)", "0.8.1"));
    }

    #[test]
    fn version_comparison() {
        assert!(newer("0.5.0 (abc-dirty)", "0.6.0"));
        assert!(newer("0.5.0", "0.5.1"));
        assert!(newer("0.9.9", "0.10.0"), "按数字比，不按字符串比");
        assert!(!newer("0.5.0", "0.5.0"));
        assert!(!newer("0.5.0", "0.5"));
        assert!(!newer("0.6.0", "0.5.9"));
        assert!(!newer("1.0.0", "garbage"));
        let feed = "https://hold-baby.github.io/onspec/appcast.json";
        let with = |v: &str| format!(r#"{{"version":"{v}","url":"https://hold-baby.github.io/onspec/download"}}"#);
        assert!(parse(&with("0.6.0"), feed).is_ok());
        for bad in ["", "0.6.0-beta.2", "免费领取 99.0", "1..0", "1.2.3.4.5", "999999999999999999999"] {
            assert!(parse(&with(bad), feed).is_err(), "{bad}");
        }
    }

    #[test]
    fn download_page_must_be_on_the_appcast_host() {
        let feed = "https://hold-baby.github.io/onspec/appcast.json";
        let ok =
            r#"{"version":"0.6.0","url":"https://hold-baby.github.io/onspec/download","notes":{"zh":"新","en":"New"}}"#;
        let cast = parse(ok, feed).unwrap();
        assert_eq!((cast.version.as_str(), cast.notes.en.as_str()), ("0.6.0", "New"));
        let elsewhere = r#"{"version":"0.6.0","url":"https://evil.example/download"}"#;
        assert!(parse(elsewhere, feed).is_err());
        let sneaky = r#"{"version":"0.6.0","url":"https://hold-baby.github.io@evil.example/x"}"#;
        assert!(parse(sneaky, feed).is_err(), "用户名部分不能骗过主机检查");
        let backslash = r#"{"version":"0.6.0","url":"https://evil.example\@hold-baby.github.io/x"}"#;
        assert!(parse(backslash, feed).is_err(), "浏览器把反斜杠当斜杠，主机其实是 evil.example");
        let spaced = r#"{"version":"0.6.0","url":"https://hold-baby.github.io /x"}"#;
        assert!(parse(spaced, feed).is_err());
        let plain = r#"{"version":"0.6.0","url":"http://hold-baby.github.io/onspec/download"}"#;
        assert!(parse(plain, feed).is_err(), "线上必须 https");
        let local = r#"{"version":"0.6.0","url":"http://127.0.0.1:8787/download"}"#;
        assert!(parse(local, "http://127.0.0.1:8787/appcast.json").is_ok(), "本机调试允许 http");
        assert!(parse(r#"{"version":"","url":"https://hold-baby.github.io/onspec/"}"#, feed).is_err());
        assert!(parse("not json", feed).is_err());
    }
}
