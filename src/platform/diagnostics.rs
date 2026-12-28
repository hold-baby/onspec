//! 导出诊断信息：日志、存档、系统和显示器信息打成一个 zip 放到桌面，用户出问题时整包发过来。
//! 打包用系统自带的 ditto，不引入压缩库。

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};

/// 写进 info.txt 的运行时状态（系统信息由这里自己查）。
pub struct Snapshot {
    pub screen_recording: bool,
    pub capture: String,
    pub tool: String,
    pub displays: Vec<String>,
}

/// 打包到桌面，返回 zip 路径。
pub fn export(snapshot: &Snapshot) -> Result<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME").context(crate::msg!("没有 HOME", "HOME is not set"))?);
    let stamp = stamp();
    // 文件名用英文：zip 里的中文名在别的系统上解压可能乱码
    let name = format!("Onspec-diagnostics-{stamp}");
    let staging = std::env::temp_dir().join(&name);
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging)
        .with_context(|| crate::msg!("建临时目录 {}", "Couldn't create the folder {}", staging.display()))?;
    let desktop = home.join("Desktop");
    let result = fill(&staging, snapshot).and_then(|()| {
        // 只有写桌面这一步失败才查权限：前面失败时还没碰过桌面，查一下反而会第一次弹出授权框
        zip(&staging, &desktop.join(format!("{name}.zip"))).map_err(|err| {
            if denied(&desktop) {
            err.context(crate::msg!(
                "没有桌面的写入权限：在「系统设置 › 隐私与安全性 › 文件和文件夹」里允许 Onspec 访问桌面",
                "Onspec can't write to your Desktop. Allow it in System Settings › Privacy & Security › Files and Folders"
                ))
            } else {
                err
            }
        })
    });
    let _ = std::fs::remove_dir_all(&staging);
    result
}

/// 系统的隐私保护不让写这个目录（用户在授权框里点了不允许）。只在写桌面已经失败后查，不会再弹一次框。
/// 隐私保护拒绝是 EPERM；普通的文件权限不够是 EACCES，那种去系统设置里也解决不了。
fn denied(dir: &Path) -> bool {
    const EPERM: i32 = 1;
    let probe = dir.join(".onspec-write-test");
    match std::fs::File::create_new(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            false
        }
        Err(err) => err.raw_os_error() == Some(EPERM),
    }
}

fn fill(dir: &Path, snapshot: &Snapshot) -> Result<()> {
    let system = System {
        os: run("/usr/bin/sw_vers", &[]).replace('\n', "  "),
        model: run("/usr/sbin/sysctl", &["-n", "hw.model"]),
        arch: run("/usr/bin/uname", &["-m"]),
    };
    std::fs::write(dir.join("info.txt"), report(crate::VERSION, &system, snapshot))?;
    let mut sources: Vec<(PathBuf, &str)> = Vec::new();
    if let Some(log) = crate::log::path() {
        sources.push((log.with_extension("log.1"), "Onspec.log.1"));
        sources.push((log, "Onspec.log"));
    }
    if let Some(store) = crate::model::store::path() {
        sources.push((store, "guides.json"));
    }
    for (from, to) in sources {
        if from.exists() {
            std::fs::copy(&from, dir.join(to))
                .with_context(|| crate::msg!("复制 {}", "Couldn't copy {}", from.display()))?;
        }
    }
    Ok(())
}

fn zip(dir: &Path, dest: &Path) -> Result<PathBuf> {
    let status = Command::new("/usr/bin/ditto")
        // 不带资源分支和扩展属性，否则 zip 里多出一堆 ._ 文件
        .args(["-c", "-k", "--norsrc", "--noextattr", "--noacl", "--keepParent"])
        .arg(dir)
        .arg(dest)
        .status()
        .context(crate::msg!("运行 ditto", "Couldn't run ditto"))?;
    if !status.success() {
        bail!(crate::msg!("ditto 打包失败（{status}）", "ditto couldn't create the zip ({status})"));
    }
    Ok(dest.to_path_buf())
}

struct System {
    os: String,
    model: String,
    arch: String,
}

fn report(version: &str, system: &System, s: &Snapshot) -> String {
    // i18n: 不翻（诊断报告）下面几行是 info.txt 的内容，只给开发者看
    let mut out = format!(
        // i18n: 不翻（诊断报告）
        "Onspec {version}\n系统：{}\n机型：{}（{}）\n屏幕录制授权：{}\n采集：{}\n当前工具：{}\n",
        system.os,
        system.model,
        system.arch,
        // i18n: 不翻（诊断报告）
        if s.screen_recording { "已授权" } else { "未授权" },
        s.capture,
        s.tool,
    );
    // i18n: 不翻（诊断报告）
    out.push_str(&format!("显示器（{} 块）：\n", s.displays.len()));
    for display in &s.displays {
        out.push_str(&format!("  {display}\n"));
    }
    out
}

/// 本地时间的「年月日-时分秒」，文件名用；`date` 跑不了时退回秒数。
fn stamp() -> String {
    let local = run("/bin/date", &["+%Y%m%d-%H%M%S"]);
    if local.is_empty() {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        secs.to_string()
    } else {
        local
    }
}

/// 跑一个系统命令取输出（去掉首尾空白）；失败时返回空串，诊断信息缺一项不影响打包。
fn run(program: &str, args: &[&str]) -> String {
    match Command::new(program).args(args).output() {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).trim().to_string(),
        Ok(out) => {
            log::warn!("{program} 退出码 {}", out.status);
            String::new()
        }
        Err(err) => {
            log::warn!("运行 {program} 失败：{err}");
            String::new()
        }
    }
}

/// 在访达里选中这个文件。
pub fn reveal(path: &Path) {
    if let Err(err) = Command::new("/usr/bin/open").arg("-R").arg(path).spawn() {
        log::warn!("在访达里显示 {} 失败：{err}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_lists_permission_capture_and_every_display() {
        let system = System { os: "macOS 15.3".into(), model: "Mac15,8".into(), arch: "arm64".into() };
        let snapshot = Snapshot {
            screen_recording: false,
            capture: "未授权".into(),
            tool: "指针（穿透）".into(),
            displays: vec!["1：1512×982 @2x".into(), "2：2560×1440 @1x".into()],
        };
        let text = report("0.5.0 (abc)", &system, &snapshot);
        assert!(text.starts_with("Onspec 0.5.0 (abc)\n"));
        assert!(text.contains("屏幕录制授权：未授权"));
        assert!(text.contains("机型：Mac15,8（arm64）"));
        assert!(text.contains("显示器（2 块）"));
        assert!(text.contains("  2：2560×1440 @1x\n"));
    }

    #[test]
    fn missing_command_gives_empty_string() {
        assert_eq!(run("/nonexistent/onspec-test", &[]), "");
    }
}
