//! 主线程的节拍：一个 NSTimer 驱动模型 tick，忙时 8ms、闲时 33ms；每次先把界面发来的事件交给模型，
//! tick 完把变了的画面发给各个引擎，再在模型借用之外执行模型排出的窗口层操作（`host::Effect`）。
//!
//! 界面事件到达时还会让主线程马上处理一次（`wake` → `pump`），不用等下一个 tick；
//! 显示器变化仍是每秒比一次排列（`mac::display_layout`），变了就重建覆盖层。

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::time::Duration;

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::NSApplication;
use objc2_foundation::{NSDate, NSRunLoop, NSRunLoopCommonModes, NSTimer};

use crate::bridge::{Bridge, Inbound};
use crate::host::Effect;
use crate::platform::hotkeys::Hotkeys;
use crate::ruler::{self, Ruler};
use crate::ui_event::UiEvent;
use crate::windows::Windows;
use crate::{i18n, model::shortcuts, model::store, model::toolbar_model, platform::mac};

/// 轮询光标与修饰键的间隔。穿透期间这是唯一的输入来源：放线/拖动时 8ms 才跟手；
/// 空闲时 33ms 足够及时发现 ⌥ 按下或光标靠近线，实测空闲 CPU 从约 2.5% 降到约 1.4%。
const TICK_BUSY: Duration = Duration::from_millis(8);
const TICK_IDLE: Duration = Duration::from_millis(33);
/// 多久检查一次显示器配置（插拔、改分辨率、调整排列）。
const DISPLAY_CHECK: Duration = Duration::from_secs(1);

struct Shell {
    mtm: MainThreadMarker,
    ruler: Ruler,
    bridge: Bridge,
    windows: Windows,
    /// 上一次建窗时的显示器排列；和现在的用同一个函数取值，不会因为口径不同反复重建。
    known: Vec<(u32, mac::Rect, f32)>,
    since_check: Duration,
}

thread_local! {
    static SHELL: RefCell<Option<Shell>> = const { RefCell::new(None) };
    static TIMER: RefCell<Option<Retained<NSTimer>>> = const { RefCell::new(None) };
    /// 原生输入框开着（嵌套的模态事件循环）：期间不 tick，和模型的约定一致（见 `Ruler::dialog_answered`）。
    static DIALOG: Cell<bool> = const { Cell::new(false) };
}

/// 借用主线程状态做一件事。状态正被借着（这次调用是从外层处理里重入的）或已经清掉时返回 None。
fn with_shell<R>(f: impl FnOnce(&mut Shell) -> R) -> Option<R> {
    SHELL.with(|cell| cell.try_borrow_mut().ok().and_then(|mut shell| shell.as_mut().map(f)))
}

/// NSH 进程级图片预算的上限。默认是内存的 1/16、最多 256MiB，对本程序太大：运行时生成的图
/// （差异图、冻结的截屏、设计稿）每换一次内容就是一个新的缓存 key（`ImageSrc::rgba` 的 key
/// 每次调用都重新生成，永远不会命中），所以缓存里没在显示的条目 100% 是再也用不到的垃圾，
/// 只会堆到预算上限才被 LRU 清掉。差异模式每 250ms 换一张图，几秒就能把 256MiB 顶满。
/// 正在显示的图由视图持有租约，超预算也不会被清掉，所以这个额度只决定垃圾留多久。
const IMAGE_BUDGET: usize = 64 << 20;

/// 载入存档、建模型和窗口，开始 tick。
pub fn start(mtm: MainThreadMarker) {
    nsh_core::image::budget().set_limit(IMAGE_BUDGET);
    log::info!(
        "运行时生成的图，内存预算 {}MiB（NSH 默认 {}MiB）",
        IMAGE_BUDGET >> 20,
        nsh_core::image::default_budget() >> 20
    );
    let saved = store::load();
    let bindings = shortcuts::Bindings::resolve(&saved.settings.hotkeys);
    let hotkeys = Hotkeys::new(&bindings.table())
        .inspect_err(|err| log::error!("全局快捷键不可用：{err:#}", err = i18n::Zh(err)))
        .ok();
    shortcuts::install(bindings);
    // 先定语言再建界面：之后建的菜单、工具栏、toast 都按它出文字
    i18n::apply(saved.settings.language);
    log::info!(
        "载入 {} 条参考线、{} 个测量框、{} 个固定标注；屏幕录制授权：{}",
        saved.guides.len(),
        saved.boxes.len(),
        saved.pins.len(),
        mac::screen_capture_access(false)
    );
    let mut ruler = Ruler::new(saved, hotkeys);
    ruler.welcome_unless_granted(mac::screen_capture_access(false));
    ruler.report_hotkey_failures(true);
    ruler.install_status_item();
    ruler.open_clothesline();
    let mut bridge = Bridge::new(toolbar_model::toolbar_model(&ruler), wake);
    let mut windows = Windows::default();
    // 先开工具栏：采集启动时要把它也排除掉
    windows.open_toolbar(mtm, &mut ruler, &bridge);
    windows.open_overlays(mtm, &mut ruler, &mut bridge, on_beat);
    // 说在光标所在的屏上：要等上面把各块屏建好
    ruler.greet_after_update(std::env::args().skip(1));
    crate::platform::update_install::clear_abandoned();
    let mut shell = Shell { mtm, ruler, bridge, windows, known: mac::display_layout(), since_check: Duration::ZERO };
    shell.publish();
    let effects = shell.ruler.take_effects();
    SHELL.set(Some(shell));

    let block = RcBlock::new(|_: NonNull<NSTimer>| on_timer());
    // SAFETY：block 只在主线程（主 run loop）上被调用；定时器由 TIMER 持有到退出。
    let timer = unsafe { NSTimer::timerWithTimeInterval_repeats_block(TICK_BUSY.as_secs_f64(), true, &block) };
    // 菜单展开、模态框、拖动窗口时 run loop 不在默认模式，加到 common modes 里照样走
    // SAFETY：主 run loop、common modes 都是系统常量。
    unsafe { NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
    TIMER.set(Some(timer));
    run_effects(effects);
}

/// 退出前：停流、落盘（`applicationWillTerminate:`）。
pub fn shutdown() {
    TIMER.with_borrow_mut(|timer| {
        if let Some(timer) = timer.take() {
            timer.invalidate();
        }
    });
    if with_shell(|shell| shell.ruler.shutdown()).is_none() {
        log::warn!("退出时模型不可用，没能停流落盘");
    }
}

/// 让主线程尽快处理排着的界面事件。任意线程都可以调。
fn wake() {
    dispatch2::DispatchQueue::main().exec_async(pump);
}

/// 屏幕要刷新了（只在晾衣绳上有东西在动时）：走一步，画出来。
fn on_beat(dt: f32) {
    with_shell(|shell| shell.animate(dt));
}

/// 处理排着的界面事件（不 tick），把变了的画面发出去，再执行窗口层操作。
fn pump() {
    if DIALOG.get() {
        return;
    }
    let effects = with_shell(|shell| {
        if shell.handle_events() {
            shell.publish();
            shell.wake_line();
        }
        shell.ruler.take_effects()
    });
    run_effects(effects.unwrap_or_default());
}

enum Step {
    Next { interval: Duration, effects: Vec<Effect> },
    Quit,
}

fn on_timer() {
    if DIALOG.get() {
        return;
    }
    match with_shell(Shell::step) {
        None => {}
        Some(Step::Quit) => {
            if let Some(mtm) = MainThreadMarker::new() {
                // 停流、落盘在 applicationWillTerminate: 里（`shutdown`），所有退出路径都经过它
                NSApplication::sharedApplication(mtm).terminate(None);
            }
        }
        Some(Step::Next { interval, effects }) => {
            TIMER.with_borrow(|timer| {
                if let Some(timer) = timer {
                    timer.setFireDate(&NSDate::dateWithTimeIntervalSinceNow(interval.as_secs_f64()));
                }
            });
            run_effects(effects);
        }
    }
}

impl Shell {
    /// 界面事件交给模型，设置窗 / 欢迎窗的操作交给窗口层；有事件时返回 true。
    fn handle_events(&mut self) -> bool {
        let events = self.bridge.drain();
        let any = !events.is_empty();
        for event in events {
            log::debug!("界面事件：{event:?}");
            match event {
                Inbound::Ui(event) => {
                    let pressed = matches!(event, UiEvent::Down { .. } | UiEvent::Right { .. });
                    self.ruler.handle(event);
                    if pressed {
                        self.windows.raise_lines();
                    }
                }
                Inbound::Window(event) => self.windows.handle(&mut self.ruler, event),
            }
        }
        any
    }

    /// 把变了的画面发给各个引擎。
    fn publish(&mut self) {
        self.bridge.publish(&self.ruler);
        self.windows.publish(&self.ruler);
    }

    /// 晾衣绳走一步、画出来；都停下了就不再跟着屏幕刷新。
    fn animate(&mut self, dt: f32) {
        let step = self.ruler.animate_line(dt, mac::cursor(), mac::left_button_down());
        self.windows.draw_line(&self.ruler.line_frame());
        self.windows.run_line(step.moving.then(|| self.ruler.line_home()));
        if step.tapped {
            mac::tap_trackpad();
        }
    }

    /// 晾衣绳上有东西要动了：从下一次屏幕刷新开始走。
    fn wake_line(&mut self) {
        self.ruler.set_line_still(mac::reduce_motion());
        if self.ruler.line_stirs(mac::cursor(), mac::left_button_down()) {
            self.windows.run_line(Some(self.ruler.line_home()));
        }
    }

    fn step(&mut self) -> Step {
        let handled = self.handle_events();
        let tick = self.ruler.tick();
        if !tick.running {
            return Step::Quit;
        }
        let busy = self.ruler.busy();
        let interval = if busy { TICK_BUSY } else { TICK_IDLE };
        self.since_check += interval;
        let mut rebuilt = false;
        // 拖动中不重建，等松手后的下一次检查
        if self.since_check >= DISPLAY_CHECK && !busy {
            self.since_check = Duration::ZERO;
            let current = mac::display_layout();
            // 所有显示器都在休眠时列表可能暂时为空，这时保持原样
            if !current.is_empty() && current != self.known {
                self.windows.rebuild_overlays(self.mtm, &mut self.ruler, &mut self.bridge, on_beat);
                self.known = current;
                rebuilt = true;
            } else {
                self.windows.realign_overlays(&self.ruler);
            }
        }
        let picked = self.windows.poll_folder(&mut self.ruler);
        let shortcuts_changed = self.ruler.report_hotkey_failures(false);
        if handled || tick.redraw || rebuilt || picked || shortcuts_changed {
            self.publish();
        }
        self.wake_line();
        Step::Next { interval, effects: self.ruler.take_effects() }
    }
}

/// 执行模型排着的窗口层操作。在模型借用之外做：原生输入框跑嵌套的模态事件循环。
fn run_effects(effects: Vec<Effect>) {
    for effect in effects {
        match effect {
            Effect::OpenSettings(page) => {
                let more = with_shell(|shell| {
                    shell.windows.open_settings(shell.mtm, &mut shell.ruler, &shell.bridge.events, page);
                    shell.publish();
                    shell.ruler.take_effects()
                });
                run_effects(more.unwrap_or_default());
            }
            Effect::OpenWelcome => {
                let more = with_shell(|shell| {
                    shell.windows.open_welcome(shell.mtm, &mut shell.ruler, &shell.bridge.events);
                    shell.publish();
                    shell.ruler.take_effects()
                });
                run_effects(more.unwrap_or_default());
            }
            Effect::Ask { ask, on, reply } => {
                DIALOG.set(true);
                let answer = ruler::run_dialog(&ask, on);
                DIALOG.set(false);
                let more = with_shell(|shell| {
                    shell.ruler.dialog_answered(answer, reply);
                    shell.publish();
                    shell.ruler.take_effects()
                });
                run_effects(more.unwrap_or_default());
            }
        }
    }
}
