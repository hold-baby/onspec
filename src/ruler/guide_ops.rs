//! 参考线的附加操作共用的部分：运行期状态、原生输入框，以及「贴到窗口」（参考线跟着窗口走）。
//! 数值放线 / 复制 / 等分在 `guide_input`，方案在 `schemes`，窗口查询与跟随计算在 `window_track`。

use std::collections::HashMap;
use std::time::{Duration, Instant};

pub(super) use crate::host::Ask;
use crate::host::Effect;

use super::Ruler;
use super::window_track::{self, Display, WinInfo};
use crate::model::guides::{Anchor, Axis, Guide, GuideId};
use crate::model::shortcuts::fill;
use crate::model::store::SavedScheme;
use crate::platform::mac;

/// 多久读一次绑定窗口的位置。拖窗口时线晚一两帧跟上可以接受；只在有绑定的线时才读。
const TRACK_INTERVAL: Duration = Duration::from_millis(150);
/// 存档 / 方案里带绑定的线：按应用名和标题找窗口。头 10 秒每秒找一次，之后每 5 秒一次一直找——
/// 开机启动时目标应用往往还没打开，过期解绑会把存档里的绑定永久丢掉。
const REMATCH_INTERVAL: Duration = Duration::from_secs(1);
const REMATCH_SLOW: Duration = Duration::from_secs(5);
const REMATCH_FOR: Duration = Duration::from_secs(10);

pub struct GuideOps {
    track_at: Option<Instant>,
    rematch_at: Option<Instant>,
    rematch_until: Option<Instant>,
    pub(super) schemes: Vec<SavedScheme>,
    /// 最近一次保存或切换到的方案名：方案框预填它，⌃⌥⇧N 从它的下一个开始。
    pub(super) scheme: Option<String>,
    /// 上次「按偏移复制」填的内容，下次预填。
    pub(super) last_offset: String,
}

impl GuideOps {
    pub fn new(schemes: Vec<SavedScheme>) -> Self {
        Self {
            track_at: None,
            rematch_at: None,
            rematch_until: Some(Instant::now() + REMATCH_FOR),
            schemes,
            scheme: None,
            last_offset: "16".into(),
        }
    }

    /// 刚换了一批可能带绑定的线（切换方案）：重新开始找窗口。
    pub(super) fn restart_rematch(&mut self) {
        self.rematch_at = None;
        self.rematch_until = Some(Instant::now() + REMATCH_FOR);
    }
}

/// 弹一次原生输入框（在模型借用之外，由驱动层调）：第一个按钮是默认（Return，排在最右；
/// 按钮多时竖排在最上），最后一个是取消（Esc）。返回按下的按钮序号和输入内容；取消返回 None。
pub fn run_dialog(ask: &Ask, on: Option<mac::Rect>) -> Option<(usize, String)> {
    mac::prompt_text(&fill(&ask.title), &fill(&ask.info), &ask.default, &ask.choices, &ask.buttons, ask.field, on)
}

/// 线在全局坐标里的位置（竖线是 x，横线是 y）。
pub(super) fn global_pos(guide: &Guide, frame: mac::Rect) -> f64 {
    match guide.axis {
        Axis::Vertical => frame.x + guide.pos as f64,
        Axis::Horizontal => frame.y + guide.pos as f64,
    }
}

impl Ruler {
    /// 弹原生输入框，用户点了非取消按钮时调 `then(按钮序号, 输入内容)`。
    ///
    /// 约束：输入框跑嵌套的模态事件循环，不能在模型被借着时弹，所以排成 `Effect::Ask` 交给驱动层；
    /// 驱动层弹完把答复交回 `dialog_answered`。模态期间 tick 停着，弹之前先注销编辑快捷键，否则输入的字母会被热键吞掉。
    pub(super) fn ask(&mut self, ask: Ask, then: impl FnOnce(&mut Self, usize, String) + 'static) {
        // 文字输入条开着又弹输入框（⌃⌥P 等全局键）：先把字放下，两个框不同时抢键盘
        self.finish_text_entry(true);
        if self.picking {
            self.toast(crate::tr!("先关掉开着的对话框", "Close the open dialog first"));
            return;
        }
        self.picking = true;
        self.sync_keys();
        // 模态期间 tick 停着，覆盖层不会自己切到穿透：标注、框选等工具下它接管着鼠标，会把框的按钮挡住
        self.sync_click_through();
        // 弹在用户正在用的屏上：光标所在屏，其次工具栏所在屏
        let on = self
            .pointer
            .map(|p| p.screen)
            .or_else(|| self.toolbar_screen())
            .and_then(|i| self.screens.get(i))
            .map(|s| s.frame);
        self.effects.push(Effect::Ask { ask, on, reply: Box::new(then) });
    }

    /// 原生输入框关掉了（`answer` 为 None 表示取消）：恢复快捷键，执行 `reply`。
    pub fn dialog_answered(&mut self, answer: Option<(usize, String)>, reply: crate::host::Reply) {
        self.picking = false;
        // 输入框关掉时 prompt_text 已把前台还给原应用；交还完成前看到 Onspec 自己不能算「用户离开」
        self.dialog_handed_back();
        // 模态期间 tick 停着，在框里误按的 ⌃⌥ 组合排在队列里，关掉后不能补执行
        if let Some(hotkeys) = &self.hotkeys {
            let dropped = hotkeys.poll(true).len();
            if dropped > 0 {
                log::info!("丢掉输入框开着时按下的 {dropped} 个快捷键事件");
            }
        }
        self.sync_keys();
        if let Some((button, text)) = answer {
            reply(self, button, text);
        }
        self.touch();
    }

    /// ⌃⌥W：选中了线时，把它贴到光标下的窗口（已贴在这个窗口上就解除）；没选中时，
    /// 把光标所在屏上、落在这个窗口范围内的线都贴上去，都已贴上时全部解除。
    pub(super) fn toggle_window_binding(&mut self) {
        let Some(p) = self.pointer else {
            self.toast(crate::tr!(
                "把光标移到要跟随的窗口上，再按 ⌃⌥W",
                "Move the cursor over the window to follow, then press ⌃⌥W"
            ));
            return;
        };
        let (key, frame) = (self.screens[p.screen].key.clone(), self.screens[p.screen].frame);
        let at = (frame.x + p.local.0 as f64, frame.y + p.local.1 as f64);
        let windows = window_track::on_screen();
        let Some(win) = window_track::under(&windows, at, std::process::id() as i32).cloned() else {
            self.toast(crate::tr!("光标下没有别的应用的窗口", "There's no other app's window under the cursor"));
            return;
        };
        let here = |g: &Guide| g.anchor.as_ref().is_some_and(|a| a.window == win.id);
        let (bind, unbind): (Vec<GuideId>, Vec<GuideId>) = match self.selected.and_then(|id| self.guides.get(id)) {
            Some(g) if here(g) => (Vec::new(), vec![g.id]),
            Some(g) => (vec![g.id], Vec::new()),
            None => {
                let inside: Vec<GuideId> = self
                    .guides
                    .on_display(&key)
                    .filter(|g| !here(g) && spans(g.axis, global_pos(g, frame), win.bounds))
                    .map(|g| g.id)
                    .collect();
                if inside.is_empty() {
                    (Vec::new(), self.guides.all().filter(|g| here(g)).map(|g| g.id).collect())
                } else {
                    (inside, Vec::new())
                }
            }
        };
        if bind.is_empty() && unbind.is_empty() {
            self.toast(crate::trf!(
                "「{}」的窗口范围内没有参考线：先放线，或选中一条线再按 ⌃⌥W",
                "No guides within the “{}” window. Place a guide first, or select one and press ⌃⌥W",
                win.app
            ));
            return;
        }
        self.checkpoint();
        for id in &bind {
            self.bind_guide(*id, &win);
        }
        for id in &unbind {
            if let Some(g) = self.guides.get_mut(*id) {
                g.anchor = None;
                g.hidden = false;
            }
        }
        // 标题可能含文档名、邮件主题，日志只记应用名
        log::info!("参考线绑定窗口（{} #{}）：绑定 {:?} 解除 {:?}", win.app, win.id, bind, unbind);
        self.mark_dirty();
        if bind.is_empty() {
            let n = unbind.len();
            self.toast(crate::trf!("{n} 条{}不再跟随「{}」", "Detached {n} {} from “{}”", guides_word(n), win.app));
        } else {
            let n = bind.len();
            self.toast(crate::trf!(
                "{n} 条{}已贴到「{}」的窗口：窗口移动时跟着走（再按 ⌃⌥W 解除）",
                "Attached {n} {} to the “{}” window to follow it as it moves (press ⌃⌥W again to detach)",
                guides_word(n),
                win.app
            ));
        }
    }

    fn bind_guide(&mut self, id: GuideId, win: &WinInfo) {
        let Some(g) = self.guides.get(id) else { return };
        let Some(frame) = self.screens.iter().find(|s| s.key == g.display).map(|s| s.frame) else { return };
        let edge = match g.axis {
            Axis::Vertical => win.bounds.x,
            Axis::Horizontal => win.bounds.y,
        };
        let anchor = Anchor {
            window: win.id,
            app: win.app.clone(),
            title: win.title.clone(),
            offset: (global_pos(g, frame) - edge) as f32,
            synced: Some((g.display.clone(), g.pos)),
        };
        if let Some(g) = self.guides.get_mut(id) {
            g.anchor = Some(anchor);
            g.hidden = false;
        }
    }

    /// 每个 tick 调：有绑定窗口的线时低频读窗口位置，窗口动了线跟着平移；
    /// 窗口最小化 / 切到别的桌面时隐藏线，关掉时解绑、线留在原处。
    pub(super) fn track_windows(&mut self) {
        if !self.guides.all().any(|g| g.anchor.is_some()) {
            return;
        }
        let now = Instant::now();
        if self.guide_ops.track_at.is_some_and(|t| now < t) {
            return;
        }
        self.guide_ops.track_at = Some(now + TRACK_INTERVAL);
        self.rematch_windows(now);

        let displays: Vec<Display> =
            self.screens.iter().map(|s| Display { key: &s.key, frame: s.frame, scale: s.scale }).collect();
        let mut windows: HashMap<u32, Option<Option<WinInfo>>> = HashMap::new();
        let (mut moved, mut changed, mut closed) = (false, false, Vec::new());
        for g in self.guides.all_mut() {
            // 正在拖的线不跟，松手后按新位置重算偏移
            let Some(a) = g.anchor.as_mut().filter(|a| a.window != 0 && self.drag != Some(g.id)) else { continue };
            let info = windows.entry(a.window).or_insert_with(|| window_track::by_id(a.window));
            let hidden = match info {
                // 查询失败：这一轮不动，下一轮再看
                None => continue,
                Some(None) => {
                    closed.push(a.app.clone());
                    g.anchor = None;
                    false
                }
                Some(Some(w)) if !w.onscreen => true,
                Some(Some(w)) => match window_track::follow(g.axis, &g.display, g.pos, a, w.bounds, &displays) {
                    Some(f) => {
                        if f.display != g.display || f.pos != g.pos {
                            moved = true;
                        }
                        a.offset = f.offset;
                        a.synced = Some((f.display.clone(), f.pos));
                        g.display = f.display;
                        g.pos = f.pos;
                        false
                    }
                    None => true,
                },
            };
            if g.hidden != hidden {
                g.hidden = hidden;
                changed = true;
                if hidden && self.selected == Some(g.id) {
                    self.selected = None;
                }
            }
        }
        if moved || !closed.is_empty() {
            self.mark_dirty();
        }
        if let Some(app) = closed.first() {
            log::info!("绑定的窗口已关闭（{app}），{} 条参考线解绑、留在原处", closed.len());
            let n = closed.len();
            self.toast(crate::trf!(
                "「{app}」的窗口关了：{n} 条{}留在原处，不再跟随",
                "The “{app}” window closed: {n} {} left in place, no longer following it",
                guides_word(n)
            ));
        }
        if moved || changed {
            self.touch();
        }
    }

    /// 存档 / 方案里带绑定的线还没找回窗口：按应用名 + 标题找；找不到的过一阵子解绑（线留在原处）。
    fn rematch_windows(&mut self, now: Instant) {
        if !self.guides.all().any(|g| g.anchor.as_ref().is_some_and(|a| a.window == 0)) {
            return;
        }
        let ops = &mut self.guide_ops;
        if ops.rematch_at.is_some_and(|t| now < t) {
            return;
        }
        let slow = ops.rematch_until.is_none_or(|t| now >= t);
        ops.rematch_at = Some(now + if slow { REMATCH_SLOW } else { REMATCH_INTERVAL });
        let windows = window_track::all();
        let pid = std::process::id() as i32;
        let mut found = 0;
        for g in self.guides.all_mut() {
            let Some(a) = g.anchor.as_mut().filter(|a| a.window == 0) else { continue };
            // 头 10 秒之后只认标题完全一样的：没有标题时「这个应用只有一个窗口就认」，几小时后新开的窗口会被错认
            if slow && a.title.is_empty() {
                continue;
            }
            if let Some(id) = window_track::rematch(&a.app, &a.title, &windows, pid) {
                a.window = id;
                found += 1;
            }
        }
        if found > 0 {
            log::info!("找回绑定窗口：{found} 条线");
            self.touch();
        }
    }
}

/// 句子里的「参考线」。英文按条数分单复数，中文不变。
pub(super) fn guides_word(count: usize) -> &'static str {
    if count == 1 { crate::tr!("参考线", "guide") } else { crate::tr!("参考线", "guides") }
}

/// 线（全局坐标 `at`）是否落在窗口的横向（竖线）或纵向（横线）范围内，含边。
fn spans(axis: Axis, at: f64, win: mac::Rect) -> bool {
    match axis {
        Axis::Vertical => at >= win.x && at <= win.x + win.w,
        Axis::Horizontal => at >= win.y && at <= win.y + win.h,
    }
}
