//! 系统录屏服务 replayd 丢流的记账。
//!
//! 实测（2026-12-11）replayd 会进入一种坏状态：新流照样启动成功，却一帧都不送；停流时 replayd 找不到这一路
//! （它的日志是 `RPClient stop … stream=0x0`），返回 -3808「流已停止或不存在」，而会话其实留在 replayd 里一直出帧，
//! 菜单栏录屏指示常亮。一天下来漏了 35 路，只有 `killall -9 replayd` 能清掉。
//! 所以一旦发现漏流就不再起新流（每起一路就多漏一路），直到 replayd 换了进程号（被杀后 launchd 会重新拉起）。

use std::ffi::c_void;
use std::sync::Mutex;

/// 发现漏流时 replayd 的进程号；`Some(None)` 表示当时没找到 replayd，只能等 Onspec 重启。
static LEAK: Mutex<Option<Option<i32>>> = Mutex::new(None);

/// 记一次漏流。只认第一次：之后再漏也还是同一个坏掉的 replayd。
pub(super) fn mark_leak() {
    let Ok(mut leak) = LEAK.lock() else { return };
    if leak.is_none() {
        let pid = replayd_pid();
        log::warn!("系统录屏服务 replayd（进程 {pid:?}）丢了采集流，暂停启动新流，直到它重启");
        *leak = Some(pid);
    }
}

/// replayd 是否还处在漏流状态。它换了进程号就清掉记录，返回 false。
pub fn replayd_broken() -> bool {
    let Ok(mut leak) = LEAK.lock() else { return false };
    let Some(recorded) = *leak else { return false };
    let current = replayd_pid();
    if still_broken(recorded, current) {
        return true;
    }
    log::info!("系统录屏服务 replayd 已重启（进程 {recorded:?} → {current:?}），允许重新启动屏幕采集");
    *leak = None;
    false
}

/// 记录时的进程号还在跑就仍然是坏的；当时没找到进程号就没法判断，一直当坏的。
/// replayd 不在跑（被杀后还没被拉起）算恢复：下次有人用录屏时 launchd 会拉起一个新的。
fn still_broken(recorded: Option<i32>, current: Option<i32>) -> bool {
    match recorded {
        None => true,
        Some(pid) => current == Some(pid),
    }
}

unsafe extern "C" {
    // libproc（在 libSystem 里，不用额外链接）
    fn proc_listallpids(buffer: *mut c_void, buffersize: i32) -> i32;
    fn proc_name(pid: i32, buffer: *mut c_void, buffersize: u32) -> i32;
}

fn replayd_pid() -> Option<i32> {
    // SAFETY：空缓冲区只询问进程数。
    let count = unsafe { proc_listallpids(std::ptr::null_mut(), 0) };
    if count <= 0 {
        return None;
    }
    // 两次调用之间可能有新进程，多留些余量
    let mut pids = vec![0i32; count as usize + 64];
    let bytes = i32::try_from(pids.len() * size_of::<i32>()).ok()?;
    // SAFETY：缓冲区长度按字节传入，系统最多写满它，返回写入的进程数。
    let got = unsafe { proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    if got <= 0 {
        return None;
    }
    pids.truncate(got as usize);
    pids.into_iter().filter(|&pid| pid > 0).find(|&pid| {
        let mut name = [0u8; 64];
        // SAFETY：缓冲区长度如实传入，返回写入的字节数（不含结尾 0）。
        let len = unsafe { proc_name(pid, name.as_mut_ptr().cast(), name.len() as u32) };
        len > 0 && &name[..len as usize] == b"replayd"
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_until_replayd_changes_process() {
        assert!(still_broken(Some(30602), Some(30602)), "同一个 replayd 还在跑");
        assert!(!still_broken(Some(30602), Some(80053)), "被杀后拉起了新的");
        assert!(!still_broken(Some(30602), None), "被杀后还没拉起");
        assert!(still_broken(None, Some(80053)), "当时没找到进程号，没法判断换没换");
    }

    #[test]
    fn finds_running_replayd() {
        // 本机 replayd 是按需拉起的，不在跑时没什么可验
        if let Some(pid) = replayd_pid() {
            assert!(pid > 0);
        }
    }
}
