//! 开机启动：`SMAppService.mainAppService`。开关状态以系统为准，不在存档里另记一份：
//! 用户可能在「系统设置 › 通用 › 登录项」里关掉它。
//!
//! 只对打包好的 .app 有效：`make dev` 跑的是裸二进制，没有 bundle，系统登记不了。
//! 不额外引入 objc2-service-management：只用到一个类的 5 个方法，按名字取类、直接发消息。

use crate::i18n::T;
use anyhow::{Result, anyhow};
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::{NSBundle, NSError};

// 让链接器带上 ServiceManagement，运行时才按名字找得到 SMAppService。
#[link(name = "ServiceManagement", kind = "framework")]
unsafe extern "C" {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginState {
    /// 这里设置不了（原因）。
    Unavailable(T),
    Off,
    On,
    /// 已登记，但用户在系统设置里关掉了，要去那里重新打开。
    NeedsApproval,
}

impl LoginState {
    pub fn label(&self) -> &'static str {
        match self {
            LoginState::Unavailable(reason) => reason.get(),
            LoginState::Off => crate::tr!("关", "Off"),
            LoginState::On => crate::tr!("开", "On"),
            LoginState::NeedsApproval => crate::tr!(
                "已登记，等你在「系统设置 › 通用 › 登录项」里打开",
                "Registered — turn it on in System Settings › General › Login Items"
            ),
        }
    }
}

/// `SMAppServiceStatus`：0 未登记、1 已启用、2 需要用户批准、3 找不到（也当作未登记）。
fn classify(raw: isize) -> LoginState {
    match raw {
        1 => LoginState::On,
        2 => LoginState::NeedsApproval,
        _ => LoginState::Off,
    }
}

/// 能不能在这里设置：要从 .app 里跑起来。
fn availability(bundle_path: &str) -> Result<(), T> {
    if !bundle_path.trim_end_matches('/').ends_with(".app") {
        return Err(T::new("只有安装的 .app 能设置（make install）", "Only available in the installed app"));
    }
    Ok(())
}

fn service() -> Result<Retained<AnyObject>, T> {
    let bundle = NSBundle::mainBundle().bundlePath().to_string();
    availability(&bundle)?;
    let class =
        AnyClass::get(c"SMAppService").ok_or(T::new("系统里没有 SMAppService", "SMAppService is not available"))?;
    // SAFETY: `+[SMAppService mainAppService]` 无参数，返回对象。
    let service: Option<Retained<AnyObject>> = unsafe { msg_send![class, mainAppService] };
    service.ok_or(T::new("取不到 SMAppService.mainAppService", "Couldn't get SMAppService.mainAppService"))
}

pub fn status() -> LoginState {
    match service() {
        Err(reason) => LoginState::Unavailable(reason),
        // SAFETY: `status` 返回 NSInteger。
        Ok(service) => classify(unsafe { msg_send![&service, status] }),
    }
}

/// 打开 / 关闭开机启动，返回之后的状态。
pub fn set(on: bool) -> Result<LoginState> {
    let service = service().map_err(|reason| anyhow!(reason))?;
    // SAFETY: 两个方法都是 `- (BOOL)xxxAndReturnError:(NSError **)error`。
    let result: Result<(), Retained<NSError>> = unsafe {
        if on {
            msg_send![&service, registerAndReturnError: _]
        } else {
            msg_send![&service, unregisterAndReturnError: _]
        }
    };
    result.map_err(|err| anyhow!("{}", err.localizedDescription()))?;
    let state = status();
    log::info!("开机启动：{}", crate::i18n::with_lang(crate::i18n::Lang::Zh, || state.label()));
    Ok(state)
}

/// 打开「系统设置 › 通用 › 登录项」。
pub fn open_system_settings() {
    if let Some(class) = AnyClass::get(c"SMAppService") {
        // SAFETY: `+[SMAppService openSystemSettingsLoginItems]` 无参数无返回值。
        let () = unsafe { msg_send![class, openSystemSettingsLoginItems] };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_codes_map_to_states() {
        assert_eq!(classify(0), LoginState::Off);
        assert_eq!(classify(1), LoginState::On);
        assert_eq!(classify(2), LoginState::NeedsApproval);
        assert_eq!(classify(3), LoginState::Off, "找不到当作未登记");
    }

    #[test]
    fn only_app_bundles_can_register() {
        assert_eq!(availability("/Applications/Onspec.app"), Ok(()));
        assert_eq!(availability("/Applications/Onspec.app/"), Ok(()));
        assert!(availability("/Users/me/onspec/target/debug").is_err(), "make dev 的裸二进制");
    }
}
