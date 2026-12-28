//! 日志同时写终端和 ~/Library/Logs/Onspec.log。以 .app 启动时没有终端，出了问题（授权、截屏流、
//! 快捷键冲突）只能靠这个文件查。文件超过上限时（启动时和运行中都查）把旧的改名为 Onspec.log.1，只保留一份。

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Mutex;

const MAX_BYTES: u64 = 5 * 1024 * 1024;

/// 正在写的日志文件：写满 `limit` 就改名成 .log.1（只留一份旧的）、开一个新的。
struct LogFile {
    path: PathBuf,
    file: File,
    written: u64,
    limit: u64,
}

impl LogFile {
    fn open(path: PathBuf, limit: u64) -> Option<Self> {
        std::fs::create_dir_all(path.parent()?).ok()?;
        let written = std::fs::metadata(&path).map_or(0, |m| m.len());
        let file = OpenOptions::new().create(true).append(true).open(&path).ok()?;
        let mut log = Self { path, file, written, limit };
        log.rotate_if_full();
        Some(log)
    }

    fn write(&mut self, buf: &[u8]) {
        if self.file.write_all(buf).is_ok() {
            self.written += buf.len() as u64;
        }
        self.rotate_if_full();
    }

    /// 写满了就滚动。在一条日志写完之后检查，不会把一条拆到两个文件里。
    fn rotate_if_full(&mut self) {
        if self.written <= self.limit {
            return;
        }
        let _ = self.file.flush();
        // 改名失败（权限、被占用）时不能截断，否则这 5MB 日志就丢了：接着往当前文件写，再写满一轮时重试。
        // 上一轮改名成功、新文件却没开成时，这里的文件已经不在了，直接新开。这里不能写日志（就在日志里面）
        let renamed = std::fs::rename(&self.path, self.path.with_extension("log.1")).is_ok();
        if (renamed || !self.path.exists())
            && let Ok(file) = OpenOptions::new().create(true).write(true).truncate(true).open(&self.path)
        {
            self.file = file;
        }
        self.written = 0;
    }
}

struct Tee {
    file: Option<Mutex<LogFile>>,
}

impl Write for Tee {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Some(file) = &self.file
            && let Ok(mut file) = file.lock()
        {
            // 写文件失败不影响终端输出
            file.write(buf);
        }
        io::stderr().write_all(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some(file) = &self.file
            && let Ok(mut file) = file.lock()
        {
            let _ = file.file.flush();
        }
        io::stderr().flush()
    }
}

pub fn path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join("Library/Logs/Onspec.log"))
}

/// 初始化日志。`RUST_LOG` 可覆盖默认级别。
pub fn init(default_filter: &str) {
    let tee = Tee { file: path().and_then(|p| LogFile::open(p, MAX_BYTES)).map(Mutex::new) };
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(default_filter))
        .target(env_logger::Target::Pipe(Box::new(tee)))
        .init();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_rotates_while_running_and_keeps_one_old_file() {
        let dir = std::env::temp_dir().join(format!("onspec-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("Onspec.log");
        let mut log = LogFile::open(path.clone(), 10).unwrap();
        log.write(b"12345\n");
        assert!(!path.with_extension("log.1").exists(), "没写满不滚动");
        log.write(b"67890\n");
        assert_eq!(std::fs::read_to_string(path.with_extension("log.1")).unwrap(), "12345\n67890\n");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "", "滚动后新开一个空文件");
        log.write(b"next\n");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "next\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn log_is_kept_when_rotation_cannot_rename() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("onspec-log-locked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("Onspec.log");
        let mut log = LogFile::open(path.clone(), 10).unwrap();
        log.write(b"12345\n");
        // 目录只读：已打开的文件照样能写，但改不了名
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        let is_root = std::fs::write(dir.join("probe"), b"").is_ok();
        log.write(b"67890\n");
        log.write(b"more\n");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        if is_root {
            eprintln!("root 不受目录权限限制，跳过「改名失败」的断言");
        } else {
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "12345\n67890\nmore\n", "没滚动成也不丢日志");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
