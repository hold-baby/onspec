//! 浮动工具栏的 NSH 根组件：照着 `ToolbarModel` 画按钮，点击、右键、悬停、拖入文件转成 `UiEvent`；
//! 按住把手拖动整个窗口（`window_drag`）。按钮说明和 toast 画在覆盖层上（`toolbar_model::chrome`），
//! 因为工具栏窗口的透明部分也会挡住鼠标，不能把窗口做得比按钮大。
//!
//! 底色、边框渐变，图标换了弹一下（`ui::motion`）。收起、展开、横竖切换、显隐的动画是整个窗口的事，
//! 在窗口层做（`mac::resize_toolbar`、`mac::set_toolbar_shown`）：各格不许被挤扁，窗口有多长就露出多少。

use std::path::PathBuf;

use nsh_core::element::{SignalEquals, signal_with, stored};
use nsh_core::prelude::*;

use crate::bridge::{self, Feed, UiEvents};
use crate::model::shortcuts;
use crate::model::toolbar_model::{BG, BTN, Face, GAP, GRIP, PAD, SEP, Tint, ToolbarModel, ToolbarSlot};
use crate::scene::Color;
use crate::ui::kit::{PRIMARY, checked, pressable};
use crate::ui::motion::{self, Eased};
use crate::ui::{icons, paint};
use crate::ui_event::UiEvent;

const ACTIVE: u32 = 0x0A84FFD9;
const HOVER: u32 = 0xFFFFFF26;
const EDGE: u32 = 0xFFFFFF26;
const LINE: u32 = 0xFFFFFF33;
const ICON: Color = Color::rgb(0xF2F2F7);
const DIM: Color = Color::rgb(0x8E8E93);
const WARN: Color = Color::rgb(0xFFD60A);

#[derive(Clone, PartialEq, Props)]
pub struct ToolbarProps {
    /// 工具栏的通道（`bridge::register`）。
    pub feed: u32,
}

/// 一格要画成什么。格的种类变了就换一个新元素（key 不同），图标、状态变了时沿用：
/// 元素一换，鼠标还停在上面的悬停底色就没了，也没法渐变。
#[derive(Clone, PartialEq)]
struct Cell {
    key: String,
    vertical: bool,
    slot: ToolbarSlot,
}

fn cells(m: &ToolbarModel) -> Vec<Cell> {
    m.slots
        .iter()
        .enumerate()
        .map(|(i, slot)| {
            let kind = match slot {
                ToolbarSlot::Grip { .. } => "grip",
                ToolbarSlot::Separator => "sep",
                ToolbarSlot::Button(b) => match &b.face {
                    Face::Icon(_) => "icon",
                    Face::Text(_) => "text",
                },
            };
            // 展开后占着「展开」那个位置的是指针工具：不是同一个按钮，不能从它的样子渐变过来
            let folded = m.collapsed && kind != "grip";
            Cell { key: format!("{i}:{kind}:{}:{folded}", m.vertical), vertical: m.vertical, slot: slot.clone() }
        })
        .collect()
}

fn tint(t: Tint) -> Color {
    match t {
        Tint::Normal => ICON,
        Tint::Dim => DIM,
        Tint::Warn => WARN,
    }
}

/// 16pt（把手 14pt）的图标画布。
fn icon(name: impl Fn() -> &'static str + 'static, side: f32, color: impl Fn() -> Color + 'static) -> impl IntoElement {
    canvas(move || icons::stroke(Painter::new(), name(), 0.0, 0.0, side, paint::rgba(color()))).w(px(side)).h(px(side))
}

/// 拖进来的 `file:` URL → 本地路径。
fn paths(uris: &[String]) -> Vec<PathBuf> {
    uris.iter().filter_map(|u| u.strip_prefix("file://")).map(|p| PathBuf::from(percent_decode(p))).collect()
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && let (Some(Some(hi)), Some(Some(lo))) =
                (bytes.get(i + 1).map(|b| hex(*b)), bytes.get(i + 2).map(|b| hex(*b)))
        {
            out.push((hi * 16 + lo) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn cell(item: ReadSignal<Cell>, events: UiEvents) -> AnyElement {
    let first = item.get_untracked();
    let vertical = first.vertical;
    match first.slot {
        ToolbarSlot::Grip { hint } => {
            let (w, h) = if vertical { (BTN, GRIP) } else { (GRIP, BTN) };
            let name = if vertical { "grip-horizontal" } else { "grip-vertical" };
            let (enter, leave) = (events.clone(), events);
            view()
                .w(px(w))
                .h(px(h))
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .cursor(Cursor::Grab)
                .window_drag(true)
                .child(icon(move || name, 14.0, || DIM))
                .on_mouse_enter(move |_: &MouseEvent| enter.send(UiEvent::ToolbarHint(Some(hint.to_owned()))))
                .on_mouse_leave(move |_: &MouseEvent| leave.send(UiEvent::ToolbarHint(None)))
                .into_element()
        }
        ToolbarSlot::Separator => {
            let (w, h) = if vertical { (BTN, SEP) } else { (SEP, BTN) };
            let (lw, lh) = if vertical { (BTN - 8.0, 1.0) } else { (1.0, BTN - 8.0) };
            view()
                .w(px(w))
                .h(px(h))
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .child(view().w(px(lw)).h(px(lh)).bg(rgba(LINE)))
                .into_element()
        }
        ToolbarSlot::Button(b) => {
            let button = move || match item.get().slot {
                ToolbarSlot::Button(b) => Some(b),
                _ => None,
            };
            let color = move || button().map(|b| tint(b.tint)).unwrap_or(ICON);
            // 常亮时上面有字的用深一点的蓝，字才看得清
            let lit = if matches!(b.face, Face::Text(_)) { rgb(PRIMARY) } else { rgba(ACTIVE) };
            let content = match b.face {
                Face::Icon(first) => {
                    let name = computed(move || match button().map(|b| b.face) {
                        Some(Face::Icon(name)) => name,
                        _ => first,
                    });
                    let swapped = motion();
                    let shown = stored(first);
                    effect(move || {
                        let name = name.get();
                        if shown.replace(name) != name {
                            motion::swap(&swapped);
                        }
                    });
                    view().bind_motion(&swapped).child(icon(move || name.get(), 16.0, color)).into_element()
                }
                Face::Text(_) => text(move || match button().map(|b| b.face) {
                    Some(Face::Text(t)) => t,
                    _ => String::new(),
                })
                .text_size(px(12.0))
                .text_color(move || paint::rgba(color()))
                .into_element(),
            };
            let name = move || SharedString::from(button().map(|b| b.name).unwrap_or_default());
            let hint = move || SharedString::from(button().map(|b| shortcuts::fill(&b.hint)).unwrap_or_default());
            let state = move || {
                let pressed = button().and_then(|b| b.pressed);
                AccessibilityState { pressed: pressed.map(checked), ..Default::default() }
            };
            let (press, secondary, enter, leave) = (events.clone(), events.clone(), events.clone(), events);
            // 悬停底色自己管：NSH 的 hover 样式会盖掉常亮的蓝底，常亮的按钮悬停时不变
            let hovered = signal(false);
            let cell = view()
                .w(px(BTN))
                .h(px(BTN))
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .rounded(px(6.0))
                // 常亮的蓝底按下时也要看得出，所以变淡，不换底色
                .active(|s| s.opacity(0.7))
                .bg(move || match (button().is_some_and(|b| b.active), hovered.get()) {
                    (true, _) => lit,
                    (false, true) => rgba(HOVER),
                    (false, false) => rgba(0),
                })
                .eased_all()
                .child(content);
            let press = move |_: &PressEvent| {
                if let Some(b) = button() {
                    press.send(UiEvent::Toolbar(b.action));
                }
            };
            pressable(cell, String::new(), press)
                .label(name)
                .hint(hint)
                .accessibility_state(state)
                .on_context_menu(move |_: &ContextMenuEvent| {
                    if let Some(action) = button().and_then(|b| b.secondary) {
                        secondary.send(UiEvent::Toolbar(action));
                    }
                })
                .on_mouse_enter(move |_: &MouseEvent| {
                    hovered.set(true);
                    enter.send(UiEvent::ToolbarHint(button().map(|b| b.hint)));
                })
                .on_mouse_leave(move |_: &MouseEvent| {
                    hovered.set(false);
                    leave.send(UiEvent::ToolbarHint(None));
                })
                .into_element()
        }
    }
}

#[component]
pub fn ToolbarRoot(props: ToolbarProps) -> impl IntoElement {
    let Some(Feed::Toolbar { model: mut rx, events }) = bridge::feed(props.feed) else {
        log::error!("工具栏拿不到通道 {}", props.feed);
        return view().into_element();
    };
    let model = signal_with(rx.borrow_and_update().clone(), SignalEquals::Never);
    spawn(async move {
        while rx.changed().await.is_ok() {
            let next = rx.borrow_and_update().clone();
            // 收起、展开时按钮跟着窗口的伸缩淡入淡出；横竖切换是整个窗口淡入，里面的不用动
            if model.with_untracked(|now| now.vertical == next.vertical && now.slots.len() != next.slots.len()) {
                animate_layout(motion::come_and_go());
            }
            model.set(next);
        }
    });
    let vertical = computed(move || model.with(|m| m.vertical));
    let slots = computed(move || model.with(|m| cells(m)));
    // 文件拖进来时边框变蓝，拖走或放下后复原
    let dragging = signal(false);
    let (drop, row) = (events.clone(), events);
    view()
        .role(AccessibilityRole::Toolbar)
        .label("Onspec")
        .size_full()
        .items_center()
        .gap(px(GAP))
        .p(px(PAD))
        .rounded(px(10.0))
        .bg(rgba(BG))
        .border_1()
        .border_color(move || if dragging.get() { rgba(ACTIVE) } else { rgba(EDGE) })
        .eased()
        .overflow_hidden()
        .style_with(move |s| if vertical.get() { s.flex_col() } else { s.flex_row() })
        // 把图片拖到工具栏上叠加
        .on_file_drag_enter(move || dragging.set(true))
        .on_file_drag_leave(move || dragging.set(false))
        .on_file_drop(move |e: &FileDropEvent| {
            dragging.set(false);
            drop.send(UiEvent::DropFiles(paths(&e.uris)));
        })
        .child(each(move || slots.get(), |c: &Cell| c.key.clone(), move |item, _| cell(item, row.clone())))
        .into_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_file_urls_become_paths() {
        let uris = vec!["file:///Users/me/My%20Design%E7%A8%BF.png".to_owned(), "https://x/y.png".to_owned()];
        assert_eq!(paths(&uris), vec![PathBuf::from("/Users/me/My Design稿.png")]);
    }
}
