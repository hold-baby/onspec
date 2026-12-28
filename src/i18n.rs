//! 界面语言：中文 / 英文。译文和原文写在同一处（`tr!`、`trf!`、`T`），编译期保证每句都有英文。
//! 日志、诊断报告不翻（只有开发者看）。
//! 同一段文字既上界面又进日志的（错误、原因），用 `Msg` / `msg!` 两种语言都存，进日志时用 `Zh(…)` 包一下。

use std::cell::Cell;
use std::fmt;
use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Zh,
    En,
}

/// 当前界面语言。默认中文：单测里断言的都是中文文案。
static CURRENT: AtomicU8 = AtomicU8::new(0);

thread_local! {
    /// [`with_lang`] 临时指定的语言，只对当前线程有效。
    static FORCED: Cell<Option<Lang>> = const { Cell::new(None) };
}

pub fn lang() -> Lang {
    FORCED.get().unwrap_or(if CURRENT.load(Ordering::Relaxed) == 1 { Lang::En } else { Lang::Zh })
}

/// 在 `f` 里临时按 `lang` 出文案（只影响当前线程，`f` panic 也会恢复）：写日志要中文、`msg!` 两种语言各格式化一次时用。
pub fn with_lang<R>(lang: Lang, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Lang>);
    impl Drop for Restore {
        fn drop(&mut self) {
            FORCED.set(self.0);
        }
    }
    let _restore = Restore(FORCED.replace(Some(lang)));
    f()
}

pub fn set(lang: Lang) {
    CURRENT.store(u8::from(lang == Lang::En), Ordering::Relaxed);
}

pub fn is_en() -> bool {
    lang() == Lang::En
}

/// 一句界面文案的中英两版：静态表里存它，用的时候 `get()`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct T {
    pub zh: &'static str,
    pub en: &'static str,
}

impl T {
    pub const fn new(zh: &'static str, en: &'static str) -> Self {
        Self { zh, en }
    }

    pub fn get(self) -> &'static str {
        self.in_lang(lang())
    }

    pub fn in_lang(self, lang: Lang) -> &'static str {
        match lang {
            Lang::Zh => self.zh,
            Lang::En => self.en,
        }
    }
}

impl fmt::Display for T {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.get())
    }
}

impl std::error::Error for T {}

/// 一句带参数的文案的中英两版，都已格式化好（`msg!` 生成）。界面按当前语言显示；
/// 当错误用时 toast 里是当前语言，日志里用 `Zh(&err)` 取中文。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Msg {
    pub zh: String,
    pub en: String,
}

impl Msg {
    pub fn get(&self) -> &str {
        match lang() {
            Lang::Zh => &self.zh,
            Lang::En => &self.en,
        }
    }
}

impl fmt::Display for Msg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.get())
    }
}

impl std::error::Error for Msg {}

impl From<T> for Msg {
    fn from(t: T) -> Self {
        Self { zh: t.zh.into(), en: t.en.into() }
    }
}

/// 写进日志的东西按中文显示（`{:#}` 照样展开整条错误链）：`log::warn!("激活失败：{:#}", Zh(&err))`。
pub struct Zh<D>(pub D);

impl<D: fmt::Display> fmt::Display for Zh<D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let alternate = f.alternate();
        let text = with_lang(Lang::Zh, || if alternate { format!("{:#}", self.0) } else { self.0.to_string() });
        f.write_str(&text)
    }
}

/// 按当前语言取一句：`tr!("退出", "Quit")`。
#[macro_export]
macro_rules! tr {
    ($zh:expr, $en:expr $(,)?) => {
        $crate::i18n::T::new($zh, $en).get()
    };
}

/// 带插值的一句：两边各写一个完整模板（语序各管各的），`trf!("已叠加 {name}", "Overlaid {name}")`。
#[macro_export]
macro_rules! trf {
    ($zh:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::is_en() { format!($en $(, $arg)*) } else { format!($zh $(, $arg)*) }
    };
}

/// 中英两版都格式化好的一句（[`Msg`]）：`msg!("打不开图片 {}", "Can't open the image {}", path.display())`。
/// 参数各在对应语言下格式化一次，参数里嵌着的 `Msg` / 错误也就跟着是对应语言。
#[macro_export]
macro_rules! msg {
    ($zh:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        $crate::i18n::Msg {
            zh: $crate::i18n::with_lang($crate::i18n::Lang::Zh, || format!($zh $(, $arg)*)),
            en: $crate::i18n::with_lang($crate::i18n::Lang::En, || format!($en $(, $arg)*)),
        }
    };
}

/// 设置里的「界面语言」。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LanguagePref {
    #[default]
    System,
    Zh,
    En,
}

impl LanguagePref {
    pub const ALL: [LanguagePref; 3] = [LanguagePref::System, LanguagePref::En, LanguagePref::Zh];

    /// 跟随系统时看系统首选语言：中文（简体、繁体都算）用中文，其他一律英文。
    pub fn resolve(self, system: Option<&str>) -> Lang {
        match self {
            LanguagePref::Zh => Lang::Zh,
            LanguagePref::En => Lang::En,
            LanguagePref::System if system.is_some_and(|s| s.starts_with("zh")) => Lang::Zh,
            LanguagePref::System => Lang::En,
        }
    }
}

/// 按设置定下界面语言（启动时、设置改了时调）。
pub fn apply(pref: LanguagePref) {
    let lang = pref.resolve(crate::platform::mac::preferred_language().as_deref());
    if lang != self::lang() {
        log::info!("界面语言：{lang:?}（设置 {pref:?}）");
    }
    set(lang);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_chinese_of_any_script_means_chinese_ui() {
        let system = LanguagePref::System;
        assert_eq!(system.resolve(Some("zh-Hans-CN")), Lang::Zh);
        assert_eq!(system.resolve(Some("zh-Hant-TW")), Lang::Zh);
        assert_eq!(system.resolve(Some("en-US")), Lang::En);
        assert_eq!(system.resolve(Some("ja-JP")), Lang::En, "没有日文，其他语言一律英文");
        assert_eq!(system.resolve(None), Lang::En);
        assert_eq!(LanguagePref::Zh.resolve(Some("en-US")), Lang::Zh, "设置优先于系统");
        assert_eq!(LanguagePref::En.resolve(Some("zh-Hans")), Lang::En);
    }

    #[test]
    fn errors_show_in_the_ui_language_but_log_in_chinese() {
        let inner = anyhow::Error::from(msg!("打不开图片 {}", "Can't open the image {}", "a.png"));
        let err = inner.context(msg!("设计稿恢复失败", "Couldn't restore the design"));
        let io =
            anyhow::Error::from(std::io::Error::other("disk full")).context(msg!("写入 {}", "Couldn't write {}", 1));
        let nested = msg!("采集失败：{err}", "Capture failed: {err}");
        with_lang(Lang::En, || {
            assert_eq!(format!("{err:#}"), "Couldn't restore the design: Can't open the image a.png", "toast");
            assert_eq!(format!("{:#}", Zh(&err)), "设计稿恢复失败: 打不开图片 a.png", "日志");
            assert_eq!(Zh(&err).to_string(), "设计稿恢复失败");
            assert_eq!(format!("{:#}", Zh(&io)), "写入 1: disk full", "系统错误原样");
            assert_eq!(nested.to_string(), "Capture failed: Couldn't restore the design");
            assert_eq!(Zh(&nested).to_string(), "采集失败：设计稿恢复失败", "嵌在参数里的错误也跟着换语言");
            assert_eq!(Zh(T::new("竖线", "Vertical guide")).to_string(), "竖线");
        });
        assert_eq!(lang(), Lang::Zh, "with_lang 结束后恢复");
    }

    #[test]
    fn text_follows_the_language() {
        let quit = T::new("退出", "Quit");
        assert_eq!(quit.in_lang(Lang::Zh), "退出");
        assert_eq!(quit.in_lang(Lang::En), "Quit");
    }
}
