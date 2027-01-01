//! Onspec：macOS 屏幕参考线。每块显示器一个透明、置顶、默认点击穿透的覆盖窗口，
//! 在上面放横竖参考线，检查屏幕上的界面元素是否对齐。
//!
//! 应用外壳自己用 objc2 管：NSApplication（不进 Dock）和它的 delegate、主线程定时器（`run_loop`）、
//! 窗口（`windows`）；每个窗口里面画什么交给 NSH（`ui`）。

mod bridge;
mod host;
mod i18n;
mod log;
mod model;
mod platform;
mod ruler;
mod run_loop;
mod scene;
mod ui;
mod ui_event;
mod windows;

use model::url_scheme;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate};
use objc2_foundation::{NSArray, NSNotification, NSURL};
use platform::mac;

/// 版本：打包脚本会注入「版本号 (提交)」，`cargo run` 时只有 Cargo.toml 里的版本号。
pub const VERSION: &str = match option_env!("ONSPEC_BUILD") {
    Some(build) => build,
    None => env!("CARGO_PKG_VERSION"),
};

fn main() {
    // NSH 各层只看警告：引擎的调试日志量很大
    let filter = "onspec=info,nsh_core=warn,nsh_engine=warn,nsh_platform_macos=warn,nsh_base=warn";
    log::init(filter);
    ::log::info!("Onspec {VERSION} 启动；日志 {:?}", log::path());
    log_panics();
    let Some(mtm) = MainThreadMarker::new() else {
        ::log::error!("启动失败：不在主线程");
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    // 不出现在 Dock 和 ⌘Tab 里；配合非激活面板，点击覆盖层不会把焦点从你正在检查的应用上抢走。
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    // 要在 run 之前挂上：Onspec 没运行时用链接启动它，链接在启动过程中就到了，先排队等 tick
    let delegate = AppDelegate::new(mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    catch_sigterm();
    app.run();
    drop(delegate);
}

define_class!(
    // SAFETY: NSObject 没有子类化要求；AppDelegate 没有实现 Drop。
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OnspecAppDelegate"]
    struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _: &NSNotification) {
            mac::install_edit_menu();
            run_loop::start(self.mtm());
        }

        /// 系统让应用退出（⌃⌥Q、菜单「退出」、SIGTERM 之后的正常流程、安装脚本、注销关机）时都要停流、落盘。
        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _: &NSNotification) {
            run_loop::shutdown();
        }

        #[unsafe(method(application:openURLs:))]
        fn open_urls(&self, _: &NSApplication, urls: &NSArray<NSURL>) {
            url_scheme::enqueue(urls.iter().filter_map(|u| u.absoluteString()).map(|s| s.to_string()).collect());
        }

        /// 已经在运行时用户又打开了 Onspec（Launchpad、Finder、Spotlight）：当成「我要用工具栏」。
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _: &NSApplication, _visible: bool) -> bool {
            REOPEN_REQUESTED.store(true, std::sync::atomic::Ordering::SeqCst);
            false
        }
    }
);

impl AppDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: NSObject 的 init。
        unsafe { msg_send![super(this), init] }
    }
}

/// 崩溃时把原因和调用栈写进日志：以 .app 运行时没有终端，不写进去就什么都留不下（「导出诊断信息」会带上日志）。
fn log_panics() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        ::log::error!("崩溃：{info}\n调用栈（{}）：\n{}", std::env::consts::ARCH, call_stack());
        default(info);
    }));
}

/// 当前线程的调用栈。.app 里的程序去掉了函数名（见 bundle/make-app.sh），标准库的 `Backtrace` 每一层都只会写成
/// `__mh_execute_header`，所以发布版改记每一层在程序里的偏移，事后用没去掉函数名的那份还原
/// （做法见 docs/manual.zh-CN.md「数据与日志」）。
fn call_stack() -> String {
    if cfg!(debug_assertions) {
        return std::backtrace::Backtrace::force_capture().to_string();
    }
    unsafe extern "C" {
        /// 链接器给程序开头起的名字，它的地址就是载入地址
        static _mh_execute_header: u8;
        fn backtrace(frames: *mut usize, size: i32) -> i32;
    }
    let mut frames = [0usize; 128];
    // SAFETY：libc 的 backtrace，最多写 frames.len() 个返回地址，返回写了几个
    let depth = unsafe { backtrace(frames.as_mut_ptr(), frames.len() as i32) } as usize;
    // 返回地址减一才落在发起调用的那条指令上：panic 不返回，那条指令后面可能已经是另一个函数
    let start = &raw const _mh_execute_header as usize + 1;
    let offsets: Vec<String> = frames[..depth].iter().map(|ip| format!("{:#x}", ip.wrapping_sub(start))).collect();
    offsets.join(" ")
}

/// 收到 SIGTERM（`pkill`、安装脚本）时只记一笔，下一个 tick 按 ⌃⌥Q 的流程退出：停流、落盘。
/// 默认处理是直接结束进程，采集流来不及停（见 `Ruler::shutdown`）。
pub static TERM_REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 用户在 Onspec 运行时又打开了它（见 `should_handle_reopen`），tick 取走后显示工具栏。
pub static REOPEN_REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 只由信号处理函数置位、从不清零：看门狗线程看它，`TERM_REQUESTED` 会被 tick 取走。
static TERM_SEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// 收到 SIGTERM 后这么久还没退出（输入框开着、主线程卡住，tick 不跑）就直接结束进程。
const TERM_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

extern "C" fn on_sigterm(_: i32) {
    // 信号处理函数里只做原子写入（异步信号安全）
    TERM_REQUESTED.store(true, std::sync::atomic::Ordering::SeqCst);
    TERM_SEEN.store(true, std::sync::atomic::Ordering::SeqCst);
}

fn catch_sigterm() {
    unsafe extern "C" {
        fn signal(signum: i32, handler: extern "C" fn(i32)) -> usize;
    }
    const SIGTERM: i32 = 15;
    // SAFETY：libc 的 signal，处理函数只写原子量
    unsafe { signal(SIGTERM, on_sigterm) };
    std::thread::spawn(|| {
        while !TERM_SEEN.load(std::sync::atomic::Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        std::thread::sleep(TERM_GRACE);
        ::log::warn!("收到 SIGTERM {TERM_GRACE:?} 后还没退出（输入框开着或主线程卡住），直接结束进程");
        unsafe extern "C" {
            fn _exit(code: i32) -> !;
        }
        // SAFETY：libc 的 _exit；正常情况下进程早已退出，走到这里时存档在改动 0.4 秒后就已写过
        unsafe { _exit(0) }
    });
}
