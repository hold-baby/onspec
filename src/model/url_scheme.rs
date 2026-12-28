//! `onspec://` 链接：Raycast、Alfred、快捷指令、终端 `open` 从外面调 Onspec。
//!
//! 链接在 AppKit 的 `application:openURLs:` 回调里到达，那时拿不到 Ruler（Onspec 没运行时 Ruler 还没建出来），
//! 只排进队列，由 `Ruler::tick` 取走执行——和菜单栏菜单同一条路。
//!
//! 链接表是对外契约（README「自动化」、`integrations/raycast/commands.json`、官网），只加不改。任何网页都能
//! （经浏览器确认后）打开 `onspec://`：清空要在 Onspec 里再确认一次，不提供往任意路径写文件这类命令。

use std::path::PathBuf;
use std::sync::Mutex;

use crate::platform::hotkeys::Command;
use crate::ruler::Tool;

/// 一个链接要做的事。
#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    /// 进入截图模式；`ocr` 为识别文字。已经在同一种截图模式里时什么都不做（不像快捷键那样再按一次退出）。
    Capture {
        ocr: bool,
    },
    /// 其余直接对应一条快捷键命令。
    Run(Command),
    /// 把这张图作为设计稿叠加。
    Overlay(PathBuf),
    OpenSettings,
    /// 清空线、框和标注：先弹确认框（快捷键 ⌃⌥⌫ 不问，链接可能来自网页）。
    ClearAll,
}

/// 解析失败的原因，toast 给用户看。
#[derive(Clone, Debug, PartialEq)]
pub enum LinkError {
    NotOnspec,
    Unknown(String),
    BadTool(String),
    MissingPath,
    RelativePath(String),
}

impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LinkError::NotOnspec => f.write_str(crate::tr!("不是 onspec:// 链接", "Not an onspec:// link")),
            LinkError::Unknown(what) => f.write_str(&crate::trf!("不认识的链接：{what}", "Unknown link: {what}")),
            LinkError::BadTool(name) => f.write_str(&crate::trf!(
                "没有叫 {name} 的工具（可用 pointer、vertical、horizontal、box、measure、annotate、overlay）",
                "No tool called {name} (use pointer, vertical, horizontal, box, measure, annotate or overlay)"
            )),
            LinkError::MissingPath => f.write_str(crate::tr!(
                "onspec://overlay 要带 path=图片的绝对路径",
                "onspec://overlay needs path=<absolute path to an image>"
            )),
            LinkError::RelativePath(path) => {
                f.write_str(&crate::trf!("要用绝对路径：{path}", "Use an absolute path: {path}"))
            }
        }
    }
}

const TOOLS: [(&str, Tool); 7] = [
    ("pointer", Tool::Pointer),
    ("vertical", Tool::Vertical),
    ("horizontal", Tool::Horizontal),
    ("box", Tool::Box),
    ("measure", Tool::Measure),
    ("annotate", Tool::Annotate),
    ("overlay", Tool::Overlay),
];

/// 解析一个链接。命令名不区分大小写；`onspec:capture`（没有 `//`）也认。
pub fn parse(url: &str) -> Result<Link, LinkError> {
    let rest = strip_scheme(url.trim()).ok_or(LinkError::NotOnspec)?;
    // `#` 之后是片段，不属于命令也不属于参数（文件名里的 # 要写成 %23）
    let rest = rest.split('#').next().unwrap_or_default();
    let (target, query) = rest.split_once('?').unwrap_or((rest, ""));
    let target = target.trim_end_matches('/');
    let (command, arg) = target.split_once('/').unwrap_or((target, ""));
    let command = command.to_ascii_lowercase();
    let unknown = || LinkError::Unknown(truncate(target, 40));
    let link = match command.as_str() {
        "capture" => Link::Capture { ocr: false },
        "capture-text" => Link::Capture { ocr: true },
        "capture-text-copy" => Link::Run(Command::OcrCopy),
        "capture-previous" => Link::Run(Command::RepeatRegion),
        "quick-capture" => Link::Run(Command::QuickCapture),
        "toggle" => Link::Run(Command::ToggleVisible),
        "grid" => Link::Run(Command::CycleGrid),
        "magnifier" => Link::Run(Command::ToggleLoupe),
        "settings" => Link::OpenSettings,
        "toggle-edit" => Link::Run(Command::ToggleEdit),
        "design" => Link::Run(Command::ToggleDesign),
        "unit" => Link::Run(Command::CycleUnit),
        "length-scale" => Link::Run(Command::CycleLengthScale),
        "bind-window" => Link::Run(Command::BindWindow),
        "place" => Link::Run(Command::PlaceExact),
        "duplicate" => Link::Run(Command::Duplicate),
        "split" => Link::Run(Command::Split),
        "schemes" => Link::Run(Command::Schemes),
        "next-scheme" => Link::Run(Command::NextScheme),
        "overlay-clipboard" => Link::Run(Command::PasteDesign),
        "clear" => Link::ClearAll,
        "quit" => Link::Run(Command::Quit),
        "tool" => {
            let name = percent_decode(arg).to_ascii_lowercase();
            let tool = TOOLS.iter().find(|(n, _)| *n == name).map(|&(_, t)| t);
            Link::Run(Command::SelectTool(tool.ok_or(LinkError::BadTool(truncate(&name, 24)))?))
        }
        "overlay" => {
            let path = query_value(query, "path").ok_or(LinkError::MissingPath)?;
            let path = PathBuf::from(path);
            if !path.is_absolute() {
                return Err(LinkError::RelativePath(truncate(&path.to_string_lossy(), 60)));
            }
            Link::Overlay(path)
        }
        _ => return Err(unknown()),
    };
    // 除了 tool，命令后面不该再有路径段：`onspec://capture/xxx` 多半是拼错了，不要悄悄照做
    if command != "tool" && !arg.is_empty() {
        return Err(unknown());
    }
    Ok(link)
}

fn strip_scheme(url: &str) -> Option<&str> {
    let (scheme, rest) = url.split_once(':')?;
    if !scheme.eq_ignore_ascii_case("onspec") {
        return None;
    }
    Some(rest.strip_prefix("//").unwrap_or(rest))
}

fn query_value(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        (k == key && !v.is_empty()).then(|| percent_decode(&v.replace('+', " ")))
    })
}

/// `%XX` 解码；解出来不是合法 UTF-8 的部分按替换字符处理。坏的 `%` 原样保留。
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match (bytes[i], bytes.get(i + 1).copied().and_then(hex), bytes.get(i + 2).copied().and_then(hex)) {
            (b'%', Some(hi), Some(lo)) => {
                out.push((hi * 16 + lo) as u8);
                i += 3;
            }
            (b, ..) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn truncate(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &s[..at]),
        None => s.to_string(),
    }
}

static PENDING: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// AppKit 回调里调：只排队。
pub fn enqueue(urls: Vec<String>) {
    match PENDING.lock() {
        Ok(mut pending) => pending.extend(urls),
        Err(err) => log::error!("链接队列锁坏了，丢掉 {} 个链接：{err}", urls.len()),
    }
}

/// 取走排着的链接（tick 里调）。
pub fn take() -> Vec<String> {
    PENDING.lock().map(|mut p| std::mem::take(&mut *p)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_commands() {
        assert_eq!(parse("onspec://capture"), Ok(Link::Capture { ocr: false }));
        assert_eq!(parse("onspec://capture-text"), Ok(Link::Capture { ocr: true }));
        assert_eq!(parse("onspec://capture-previous"), Ok(Link::Run(Command::RepeatRegion)));
        assert_eq!(parse("onspec://toggle"), Ok(Link::Run(Command::ToggleVisible)));
        assert_eq!(parse("onspec://grid"), Ok(Link::Run(Command::CycleGrid)));
        assert_eq!(parse("onspec://settings"), Ok(Link::OpenSettings));
        assert_eq!(parse("onspec://toggle-edit"), Ok(Link::Run(Command::ToggleEdit)));
        assert_eq!(parse("onspec://design"), Ok(Link::Run(Command::ToggleDesign)));
        assert_eq!(parse("onspec://unit"), Ok(Link::Run(Command::CycleUnit)));
        assert_eq!(parse("onspec://length-scale"), Ok(Link::Run(Command::CycleLengthScale)));
        assert_eq!(parse("onspec://bind-window"), Ok(Link::Run(Command::BindWindow)));
        assert_eq!(parse("onspec://place"), Ok(Link::Run(Command::PlaceExact)));
        assert_eq!(parse("onspec://duplicate"), Ok(Link::Run(Command::Duplicate)));
        assert_eq!(parse("onspec://split"), Ok(Link::Run(Command::Split)));
        assert_eq!(parse("onspec://schemes"), Ok(Link::Run(Command::Schemes)));
        assert_eq!(parse("onspec://next-scheme"), Ok(Link::Run(Command::NextScheme)));
        assert_eq!(parse("onspec://overlay-clipboard"), Ok(Link::Run(Command::PasteDesign)));
        assert_eq!(parse("onspec://clear"), Ok(Link::ClearAll), "清空走确认框，不直接执行");
        assert_eq!(parse("onspec://quit"), Ok(Link::Run(Command::Quit)));
    }

    #[test]
    fn scheme_and_command_are_case_insensitive_and_tolerate_trailing_slash() {
        assert_eq!(parse("ONSPEC://Capture/"), Ok(Link::Capture { ocr: false }));
        assert_eq!(parse("onspec:capture"), Ok(Link::Capture { ocr: false }));
        assert_eq!(parse(" onspec://toggle\n"), Ok(Link::Run(Command::ToggleVisible)));
    }

    #[test]
    fn tools() {
        assert_eq!(parse("onspec://tool/vertical"), Ok(Link::Run(Command::SelectTool(Tool::Vertical))));
        assert_eq!(parse("onspec://tool/Pointer"), Ok(Link::Run(Command::SelectTool(Tool::Pointer))));
        assert_eq!(parse("onspec://tool/annotate"), Ok(Link::Run(Command::SelectTool(Tool::Annotate))));
        assert!(matches!(parse("onspec://tool/eraser"), Err(LinkError::BadTool(n)) if n == "eraser"));
        assert!(matches!(parse("onspec://tool"), Err(LinkError::BadTool(_))));
    }

    #[test]
    fn overlay_path_is_decoded_and_must_be_absolute() {
        assert_eq!(
            parse("onspec://overlay?path=%2FUsers%2Fme%2F%E8%AE%BE%E8%AE%A1%20%E7%A8%BF%402x.png"),
            Ok(Link::Overlay(PathBuf::from("/Users/me/设计 稿@2x.png")))
        );
        assert_eq!(parse("onspec://overlay?x=1&path=/tmp/a+b.png"), Ok(Link::Overlay(PathBuf::from("/tmp/a b.png"))));
        assert_eq!(parse("onspec://overlay?path=/tmp/a.png#top"), Ok(Link::Overlay(PathBuf::from("/tmp/a.png"))));
        assert_eq!(parse("onspec://overlay"), Err(LinkError::MissingPath));
        assert_eq!(parse("onspec://overlay?path="), Err(LinkError::MissingPath));
        assert!(matches!(parse("onspec://overlay?path=a.png"), Err(LinkError::RelativePath(_))));
    }

    #[test]
    fn rejects_other_schemes_unknown_commands_and_extra_segments() {
        assert_eq!(parse("https://hold-baby.github.io/onspec/"), Err(LinkError::NotOnspec));
        assert_eq!(parse("cleanshot://capture-area"), Err(LinkError::NotOnspec));
        assert!(matches!(parse("onspec://format-disk"), Err(LinkError::Unknown(_))));
        assert!(matches!(parse("onspec://clear/all"), Err(LinkError::Unknown(_))));
        assert!(matches!(parse("onspec://capture/now"), Err(LinkError::Unknown(_))));
        assert!(matches!(parse("onspec://"), Err(LinkError::Unknown(_))));
    }

    #[test]
    fn percent_decode_keeps_malformed_escapes() {
        assert_eq!(percent_decode("a%2"), "a%2");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz"), "%zz");
    }

    #[test]
    fn long_unknown_commands_are_truncated() {
        let long = format!("onspec://{}", "x".repeat(100));
        let Err(LinkError::Unknown(shown)) = parse(&long) else { panic!() };
        assert_eq!(shown.chars().count(), 41);
    }
}
