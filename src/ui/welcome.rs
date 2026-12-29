//! 欢迎窗的 NSH 根组件：首次启动自动打开，之后从设置 › 关于 › 快速上手 打开。讲清楚屏幕录制授权和几个核心快捷键，
//! 「开始使用」切到竖线工具。照着主线程发来的 `WelcomeModel` 画，点击和 ⌘W 转成 `WelcomeAction` 发回主线程。
//! 窗口多高由内容定：量好了告诉窗口层；屏幕放不下时上面的内容滚动，底部那行不动。
//! 授权状态一变，那一块的字换成新的淡入，下面的内容跟着滑过去（`rearranged`）。

use std::rc::Rc;

use nsh_core::element::{SignalEquals, signal_with, stored};
use nsh_core::prelude::*;

use crate::bridge::{self, Feed, WelcomeFrame};
use crate::model::welcome_model::{Permission, WelcomeAction, WelcomeButton, WelcomeModel};
use crate::tr;
use crate::ui::kit::{
    ACCENT, BG, BUTTON, BUTTON_HOVER, BUTTON_PRESSED, CARD, LINE, LINK_HOVER, OK, ON_PRIMARY, PRIMARY, PRIMARY_HOVER,
    PRIMARY_PRESSED, SECONDARY, TEXT, WARN, column, label, pressable, row, small,
};
use crate::ui::motion::{self, Eased};
use crate::windows::WindowEvent;

#[derive(Clone, PartialEq, Props)]
pub struct WelcomeProps {
    /// 欢迎窗的通道（`bridge::register`）。
    pub feed: u32,
}

/// 左右留白：上面滚动的内容和底部那行对齐。
const SIDE: f32 = 24.0;

type Act = Rc<dyn Fn(WelcomeAction)>;

#[component]
pub fn WelcomeRoot(props: WelcomeProps) -> impl IntoElement {
    let Some(Feed::Welcome { frame: mut rx, events }) = bridge::feed(props.feed) else {
        log::error!("欢迎窗拿不到通道 {}", props.feed);
        return view().into_element();
    };
    let frame = signal_with(rx.borrow_and_update().clone(), SignalEquals::Never);
    spawn(async move {
        while rx.changed().await.is_ok() {
            let next = rx.borrow_and_update().clone();
            if frame.with_untracked(|now| rearranged(now, &next)) {
                animate_layout(motion::rearrange());
            }
            frame.set(next);
        }
    });
    let size_events = events.clone();
    let act: Act = Rc::new(move |action| events.window(WindowEvent::Welcome(action)));

    // 里面的按钮拿着焦点、或者谁都没拿时，按键都会送到这里
    let (key_act, footer_act) = (act.clone(), act.clone());
    // 上面的内容和底部那行各多高：窗口照两个加起来的高度开（`WindowEvent::WelcomeHeight`）
    let heights = stored((0.0, 0.0));
    let measured = Rc::new(move |change: fn(&mut (f32, f32), f32), height: f32| {
        let (content, footer) = heights.with(|h| {
            change(h, height);
            *h
        });
        if content > 0.0 && footer > 0.0 {
            size_events.window(WindowEvent::WelcomeHeight(content + footer));
        }
    });
    let footer_measured = measured.clone();
    view()
        .size_full()
        .flex_col()
        .bg(rgb(BG))
        .text_color(rgb(TEXT))
        .text_size(px(13.0))
        .line_height(LINE)
        .on_key_down(move |e: &KeyEvent| {
            if e.modifiers.cmd && &*e.code == "KeyW" {
                key_act(WelcomeAction::Close);
            }
        })
        // 文案写在组件里的部分也在 Frame 变了（包括只改了语言）时重画
        .child(
            scroll().flex_1().min_h(px(0.0)).child(
                column()
                    .on_layout(move |b: &Bounds<Points>| measured(|h, new| h.0 = new, b.size.height.0))
                    .gap(px(14.0))
                    .px(px(SIDE))
                    .pt(px(10.0))
                    .child(dynamic(move || frame.with(|f| body(&f.model, &act)))),
            ),
        )
        .child(
            view()
                .flex_shrink_0()
                .on_layout(move |b: &Bounds<Points>| footer_measured(|h, new| h.1 = new, b.size.height.0))
                .child(dynamic(move || frame.with(|_| footer(&footer_act)))),
        )
        .into_element()
}

/// 授权那一块的内容变了。只换了语言时整窗的字一起换，不算。
fn rearranged(old: &WelcomeFrame, new: &WelcomeFrame) -> bool {
    let shape = |m: &WelcomeModel| (m.permission, m.asked, m.buttons.iter().map(|b| b.action).collect::<Vec<_>>());
    old.lang == new.lang && shape(&old.model) != shape(&new.model)
}

fn body(model: &WelcomeModel, act: &Act) -> Vec<AnyElement> {
    let mut keys = column().gap(px(6.0));
    for (key, what) in &model.keys {
        keys = keys.child(
            row()
                .items_center()
                .gap(px(12.0))
                .child(
                    row()
                        .flex_shrink_0()
                        // 平时一样宽、说明对齐；改过的键太长时撑开，不让字伸到框外
                        .min_w(px(64.0))
                        .px(px(6.0))
                        .justify_center()
                        .py(px(2.0))
                        .rounded(px(5.0))
                        .bg(rgb(BUTTON))
                        .child(small(key.clone())),
                )
                .child(view().flex_1().min_w(px(0.0)).child(small(what.clone()))),
        );
    }
    let link_act = act.clone();
    let link = view()
        .rounded(px(4.0))
        .text_color(rgb(ACCENT))
        .hover(|s| s.text_color(rgb(LINK_HOVER)))
        .active(|s| s.opacity(0.5))
        .eased_all()
        .child(small(tr!("全部快捷键 ›", "All shortcuts ›")));
    let link =
        pressable(link, tr!("全部快捷键", "All shortcuts"), move |_| link_act(WelcomeAction::ShowAllShortcuts));
    vec![
        text(tr!("欢迎使用 Onspec", "Welcome to Onspec"))
            .role(AccessibilityRole::Header)
            .text_size(px(20.0))
            .font_weight(FontWeight::SEMIBOLD)
            .into_element(),
        label(
            tr!(
                "屏幕上的参考线、标尺和截图标注，给对稿和像素验收用。",
                "Guides, rulers and annotated captures on your screen — for checking a build against the design."
            ),
            13.0,
            SECONDARY,
        )
        .into_element(),
        permission(model, act),
        row()
            .items_center()
            .justify_between()
            .child(label(tr!("几个常用快捷键", "A few shortcuts"), 12.0, SECONDARY))
            .child(link)
            .into_element(),
        keys.into_element(),
    ]
}

/// 最下面一行：固定在窗口底部，不跟着上面滚。上面的字再多（没授权、英文、大号字体），「开始使用」也一直看得到。
fn footer(act: &Act) -> AnyElement {
    let start =
        WelcomeButton { action: WelcomeAction::Start, label: tr!("开始使用", "Get Started"), primary: true };
    row()
        .items_center()
        .justify_between()
        .px(px(SIDE))
        .pt(px(14.0))
        .pb(px(20.0))
        .child(label(
            tr!("以后从设置 › 关于 › 快速上手 再打开", "Reopen from Settings › About › Quick Start"),
            12.0,
            SECONDARY,
        ))
        .child(button(start, act))
        .into_element()
}

fn permission(model: &WelcomeModel, act: &Act) -> AnyElement {
    let state = model.permission;
    let note = |content: &'static str| label(content, 12.0, SECONDARY);
    let (title, color, detail) = match state {
        Permission::Ready => (tr!("✓ 已授权屏幕录制", "✓ Screen Recording allowed"), OK, None),
        Permission::Starting => {
            (tr!("已授权，正在启动屏幕采集…", "Allowed — starting screen capture…"), SECONDARY, None)
        }
        Permission::Failed => (
            tr!("已授权，但屏幕采集没能启动", "Allowed, but screen capture didn't start"),
            WARN,
            Some(tr!(
                "重新启动 Onspec 通常能解决；还不行请在设置 › 关于里导出诊断信息发给开发者。",
                "Restarting Onspec usually fixes it. If not, export diagnostics from Settings › About and send them to us."
            )),
        ),
        Permission::Denied => (
            tr!("还没授权屏幕录制", "Screen Recording not allowed yet"),
            WARN,
            Some(tr!(
                "放大镜、吸附到像素边缘、截图和文字识别需要它。画面只在本机处理，不会上传。",
                "The magnifier, edge snapping, capture and text recognition need it. Pixels stay on your Mac."
            )),
        ),
    };
    // 按状态给 key：换了状态是新的一段淡入，不是在旧字上直接改
    let mut told = column().key(format!("{state:?}")).gap(px(8.0)).child(label(title, 13.0, color));
    if let Some(detail) = detail {
        told = told.child(note(detail));
    }
    let mut panel = column().gap(px(8.0)).p(px(12.0)).rounded(px(8.0)).bg(rgb(CARD)).overflow_hidden().child(told);
    if !model.buttons.is_empty() {
        let mut buttons = row().key("buttons").gap(px(8.0));
        for b in &model.buttons {
            buttons = buttons.child(button(*b, act).key(format!("{:?}", b.action)));
        }
        panel = panel.child(buttons);
    }
    if state == Permission::Denied && model.asked {
        panel = panel.child(view().key("asked").child(note(tr!(
            "在「屏幕录制」里打开 Onspec 后会自动启用；没反应再点重新启动。",
            "Turn Onspec on under Screen Recording and it starts by itself. If nothing happens, restart."
        ))));
    }
    panel.into_element()
}

fn button(b: WelcomeButton, act: &Act) -> View {
    let act = act.clone();
    let action = b.action;
    let face = row().px(px(14.0)).py(px(6.0)).rounded(px(6.0));
    let (face, ink) = if b.primary {
        let face = face.bg(rgb(PRIMARY)).hover(|s| s.bg(rgb(PRIMARY_HOVER))).active(|s| s.bg(rgb(PRIMARY_PRESSED)));
        (face, ON_PRIMARY)
    } else {
        (face.bg(rgb(BUTTON)).hover(|s| s.bg(rgb(BUTTON_HOVER))).active(|s| s.bg(rgb(BUTTON_PRESSED))), TEXT)
    };
    pressable(face.eased().child(label(b.label, 13.0, ink)), b.label, move |_| act(action))
}
