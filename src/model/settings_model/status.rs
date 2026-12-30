//! 设置行里跟着事情走的一行状态：正在做、做成了、没做成，下载时还有进度。
//! 在设置里点的事，结果就说在点的那一行，不用去屏幕别处找。

use super::{Row, Value};
use crate::ruler::UpdateState;

/// 控件左边、说明下面的一行状态。
#[derive(Clone, Debug, PartialEq)]
pub struct RowStatus {
    pub text: String,
    /// 读屏念的话：进度的数字一直在变，不带进去，换了一步才念一次。
    pub spoken: String,
    /// 没做成，要用户看一眼。
    pub warn: bool,
    /// 进度条，0–1。
    pub progress: Option<f32>,
}

impl RowStatus {
    pub fn plain(text: impl Into<String>) -> Self {
        let text = text.into();
        Self { spoken: text.clone(), text, warn: false, progress: None }
    }

    pub fn warn(text: impl Into<String>) -> Self {
        Self { warn: true, ..Self::plain(text) }
    }
}

/// 「版本」一行：按检查、安装更新走到哪一步定。
pub fn version_row(state: &UpdateState) -> Row {
    let check = crate::tr!("检查更新", "Check Now");
    let update = crate::tr!("更新", "Update");
    let (button, busy, status) = match state {
        UpdateState::Idle => (check, false, None),
        UpdateState::Checking => {
            (check, true, Some(RowStatus::plain(crate::tr!("正在检查更新", "Checking for updates"))))
        }
        UpdateState::UpToDate => {
            (check, false, Some(RowStatus::plain(crate::tr!("已是最新版本", "You're up to date"))))
        }
        UpdateState::CheckFailed => (check, false, Some(RowStatus::warn(check_failed()))),
        UpdateState::NoFeed => (check, false, Some(RowStatus::warn(no_feed()))),
        UpdateState::Available(version) => {
            let text = crate::trf!("有新版本 {version}", "{version} is available");
            (update, false, Some(RowStatus::plain(text)))
        }
        UpdateState::Downloading { version, done, total } => {
            let text = crate::trf!("正在下载 {version}", "Downloading {version}");
            let status = RowStatus {
                text: size(*done, *total).map_or_else(|| text.clone(), |size| format!("{text} · {size}")),
                spoken: text,
                warn: false,
                progress: Some(fraction(*done, *total)),
            };
            (update, true, Some(status))
        }
        UpdateState::Installing(version) => {
            let text = crate::trf!(
                "正在安装 {version}，完成后自动重新打开",
                "Installing {version}. Onspec reopens when it's done."
            );
            (update, true, Some(RowStatus { progress: Some(1.0), ..RowStatus::plain(text) }))
        }
        UpdateState::Waiting(version) => {
            let text = crate::trf!(
                "{version} 已准备好，做完手上的操作就会重新打开",
                "{version} is ready. Onspec reopens once you finish what you're doing."
            );
            (update, true, Some(RowStatus { progress: Some(1.0), ..RowStatus::plain(text) }))
        }
        UpdateState::InstallFailed(_) => {
            (crate::tr!("重试", "Try Again"), false, Some(RowStatus::warn(install_failed())))
        }
        UpdateState::NeedsRestart => (check, false, Some(RowStatus::warn(needs_restart()))),
    };
    Row { note: Some(crate::VERSION.to_owned()), busy, status, ..Row::new(Value::Button(button)) }
}

/// 下了多少（0–1）；还不知道总大小时算 0。
pub fn fraction(done: u64, total: Option<u64>) -> f32 {
    total.filter(|t| *t > 0).map_or(0.0, |t| (done as f64 / t as f64).min(1.0) as f32)
}

/// 「1.8 / 3.9 MB」；还没下到东西时没有。
fn size(done: u64, total: Option<u64>) -> Option<String> {
    let mb = |bytes: u64| format!("{:.1}", bytes as f64 / 1e6);
    match total {
        Some(total) => Some(format!("{} / {} MB", mb(done.min(total)), mb(total))),
        None if done > 0 => Some(format!("{} MB", mb(done))),
        None => None,
    }
}

// 设置窗口不在眼前时，下面这几句改说在屏幕顶上（`Ruler::report`），两处同一句话。

pub fn check_failed() -> &'static str {
    crate::tr!("检查更新失败，请稍后重试", "Couldn't check for updates. Try again later.")
}

pub fn no_feed() -> &'static str {
    crate::tr!("这个版本没有配置更新地址", "This build has no update address configured")
}

pub fn install_failed() -> &'static str {
    crate::tr!("没能自动更新，已打开下载页", "Couldn't update automatically. The download page is open")
}

pub fn needs_restart() -> &'static str {
    crate::tr!("已更新，请退出后重新打开 Onspec", "Updated. Quit and reopen Onspec")
}
