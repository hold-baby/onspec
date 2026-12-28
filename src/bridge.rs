//! 主线程（模型）和 NSH 引擎线程（界面）之间的管道。
//!
//! - 主线程 → 引擎：每块屏一个 `watch` 通道放这块屏的 `Scene`，工具栏一个放 `ToolbarModel`。
//!   只在内容真的变了时才发：没变的屏不重画（换 NSH 前的验证实测，每块屏都重画时 CPU 和内存都翻倍）。
//!   `watch` 只留最新一份，引擎慢了也只画最后一帧。
//! - 引擎 → 主线程：界面事件（`UiEvent`，交给模型）和设置窗 / 欢迎窗的操作（`WindowEvent`，交给窗口层）
//!   进 `std::sync::mpsc`，主线程在 tick 开头取完；发事件时顺带让主线程尽快处理一次（`wake`），不用等下一个 tick。
//! - 设置窗、欢迎窗开着时各有一个 `watch`，放要画的内容和界面语言（`SettingsFrame` / `WelcomeFrame`），由窗口层发。

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError, mpsc};

use tokio::sync::watch;

use crate::i18n::Lang;
use crate::model::settings_model::SettingsModel;
use crate::model::toolbar_model::{ToolbarModel, toolbar_model};
use crate::model::welcome_model::WelcomeModel;
use crate::ruler::Ruler;
use crate::scene::{Scene, overlay_scene};
use crate::ui_event::UiEvent;
use crate::windows::WindowEvent;

/// 只发变化了的值：和通道里现有的一份比较，相同就不通知接收方。返回是否发了。
pub fn publish<T: PartialEq>(tx: &watch::Sender<Arc<T>>, value: T) -> bool {
    tx.send_if_modified(|current| {
        if **current == value {
            return false;
        }
        *current = Arc::new(value);
        true
    })
}

/// 引擎发给主线程的一件事。
#[derive(Clone, Debug, PartialEq)]
pub enum Inbound {
    /// 交给模型（`Ruler::handle`）。
    Ui(UiEvent),
    /// 交给窗口层（`Windows::handle`）：设置窗、欢迎窗的操作要连带开关窗口、交还前台。
    Window(WindowEvent),
}

/// 引擎里的组件（和窗口 delegate）用它把事件交给主线程。
#[derive(Clone)]
pub struct UiEvents {
    tx: mpsc::Sender<Inbound>,
    wake: fn(),
}

impl UiEvents {
    /// `wake`：在任意线程调用，让主线程尽快处理排着的事件。
    pub fn new(wake: fn()) -> (Self, mpsc::Receiver<Inbound>) {
        let (tx, rx) = mpsc::channel();
        (Self { tx, wake }, rx)
    }

    pub fn send(&self, event: UiEvent) {
        self.post(Inbound::Ui(event));
    }

    pub fn window(&self, event: WindowEvent) {
        self.post(Inbound::Window(event));
    }

    fn post(&self, event: Inbound) {
        // 接收端只在退出时才没了，这时丢掉事件无妨
        if self.tx.send(event).is_ok() {
            (self.wake)();
        }
    }
}

/// 设置窗要画的内容。带上语言：只改了语言时，窗口里写死在组件里的文字（页签、小标题）也要重画。
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsFrame {
    pub lang: Lang,
    pub model: SettingsModel,
}

/// 欢迎窗要画的内容（同 `SettingsFrame`）。
#[derive(Clone, Debug, PartialEq)]
pub struct WelcomeFrame {
    pub lang: Lang,
    pub model: WelcomeModel,
}

/// 一个窗口的根组件要的通道。NSH 组件的 props 只能是能交给 JS 的值（数字、字符串……），
/// 通道放不进去：开窗口前把它们存在这里，props 只带编号，组件建起来时按编号取（`feed`）。
#[derive(Clone)]
pub enum Feed {
    Overlay { scenes: watch::Receiver<Arc<Scene>>, events: UiEvents },
    Toolbar { model: watch::Receiver<Arc<ToolbarModel>>, events: UiEvents },
    Settings { frame: watch::Receiver<Arc<SettingsFrame>>, events: UiEvents },
    Welcome { frame: watch::Receiver<Arc<WelcomeFrame>>, events: UiEvents },
}

static FEEDS: LazyLock<Mutex<HashMap<u32, Feed>>> = LazyLock::new(Mutex::default);

fn feeds() -> std::sync::MutexGuard<'static, HashMap<u32, Feed>> {
    // 锁里只有插入、查找、删除，持锁时不会 panic；真坏了也照样能用里面的表
    FEEDS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 存下一个窗口的通道，返回给组件 props 用的编号。
pub fn register(feed: Feed) -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    feeds().insert(id, feed);
    id
}

/// 组件按编号取通道（引擎线程上）。
pub fn feed(id: u32) -> Option<Feed> {
    feeds().get(&id).cloned()
}

/// 窗口关了：通道不再给。
pub fn forget(id: u32) {
    feeds().remove(&id);
}

/// 主线程这一侧：每块屏的场景通道、工具栏通道、事件接收端。
pub struct Bridge {
    pub screens: Vec<watch::Sender<Arc<Scene>>>,
    pub toolbar: watch::Sender<Arc<ToolbarModel>>,
    pub events: UiEvents,
    inbox: mpsc::Receiver<Inbound>,
}

impl Bridge {
    pub fn new(toolbar: ToolbarModel, wake: fn()) -> Self {
        let (events, inbox) = UiEvents::new(wake);
        let (toolbar, _) = watch::channel(Arc::new(toolbar));
        Self { screens: Vec::new(), toolbar, events, inbox }
    }

    /// 排着的事件（不阻塞）。
    pub fn drain(&self) -> Vec<Inbound> {
        self.inbox.try_iter().collect()
    }

    /// 按模型现在的状态更新各块屏和工具栏；没变的不发。
    pub fn publish(&self, r: &Ruler) {
        for (i, tx) in self.screens.iter().enumerate() {
            publish(tx, overlay_scene(r, i));
        }
        publish(&self.toolbar, toolbar_model(r));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receiver_sees_latest_value_after_send() {
        let (tx, rx) = watch::channel(Arc::new(1));
        assert!(publish(&tx, 2));
        assert_eq!(**rx.borrow(), 2);
    }

    #[test]
    fn three_sends_leave_only_the_last_one_for_the_receiver() {
        let (tx, mut rx) = watch::channel(Arc::new(0));
        for v in 1..=3 {
            publish(&tx, v);
        }
        assert!(rx.has_changed().unwrap_or(false));
        assert_eq!(**rx.borrow_and_update(), 3);
        // 取过一次就没有新的了：前两帧不会再送到
        assert!(!rx.has_changed().unwrap_or(true));
    }

    #[test]
    fn unchanged_value_does_not_notify() {
        let (tx, mut rx) = watch::channel(Arc::new(5));
        rx.borrow_and_update();
        assert!(!publish(&tx, 5));
        assert!(!rx.has_changed().unwrap_or(true));
    }

    #[test]
    fn events_reach_the_inbox_and_wake_the_main_thread() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static WOKEN: AtomicUsize = AtomicUsize::new(0);
        let (events, inbox) = UiEvents::new(|| {
            WOKEN.fetch_add(1, Ordering::SeqCst);
        });
        let sender = events.clone();
        std::thread::spawn(move || sender.send(UiEvent::Up)).join().ok();
        assert_eq!(inbox.try_iter().collect::<Vec<_>>(), vec![Inbound::Ui(UiEvent::Up)]);
        assert_eq!(WOKEN.load(Ordering::SeqCst), 1);
    }
}
