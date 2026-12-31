//! 设置窗里的控件：开关、分段按钮、色点、步进器、分类、胶囊按钮。
//!
//! 都能只用键盘：按钮和开关各占一个 Tab 停靠点，Return / 空格按下去；一组选项（分段按钮、色点、分类、步进器）
//! 整组占一个，里面用方向键挪（`kit::arrow_group`）；有会弹框的选项时例外（见 `segments`）。读屏念得出名字、是什么控件、眼下的值。

use nsh_core::element::{ElementRef, element_ref};
use nsh_core::prelude::*;
use nsh_core::{AccessibilityActionDef, AccessibilityValue};

use super::Act;
use crate::i18n::T;
use crate::model::settings_model::{Edit, Key, SettingsAction};
use crate::ui::kit::{
    self, ACCENT, Arrow, BUTTON, BUTTON_HOVER, BUTTON_PRESSED, FIELD, FIELD_BORDER, ON_PRIMARY, PRIMARY, SECONDARY,
    SEGMENT_HOVER, SEGMENT_ON, SEGMENT_TEXT, SEGMENT_TRACK, TEXT, TOGGLE_OFF, arrow_group, emphasized, label,
    pressable, row, step_index,
};
use crate::ui::motion::{self, Eased};

/// 按一下发 `action`。`name` 是读屏念的名字。
pub fn on_tap(
    el: View,
    name: impl Into<String>,
    act: &Act,
    action: impl Fn(&PressEvent) -> SettingsAction + 'static,
) -> View {
    let act = act.clone();
    pressable(el, name, move |e| act(action(e)))
}

/// 选中没有、开着没有，给读屏用。
fn checked(on: bool) -> AccessibilityState {
    AccessibilityState { checked: Some(kit::checked(on)), ..Default::default() }
}

/// 一组里只能选一个：`el` 是整组的外框，`actions` 是选每一个时发什么（None：眼下不能改）。
/// `selected` 是选中的第几个和它的元素：焦点停在整组上，读屏靠它知道眼下选的是哪个、换成了哪个。
fn choice_group(
    el: View,
    name: &str,
    actions: Vec<Option<SettingsAction>>,
    selected: Option<(usize, ElementRef)>,
    act: &Act,
) -> View {
    let el = el.role(AccessibilityRole::Radiogroup).label(name.to_owned());
    if actions.iter().all(Option::is_none) {
        return el;
    }
    let act = act.clone();
    let at = selected.map(|(i, _)| i);
    let group = arrow_group(el, move |arrow, _| {
        let next = step_index(at, arrow.offset(), actions.len());
        if let Some(action) = next.and_then(|i| actions[i].clone()) {
            act(action);
        }
    });
    group.accessibility_active_descendant(selected.map(|(_, element)| element))
}

/// 组里的一个选项。Tab 停在整组上，不停在它这里。
fn choice(el: View, name: impl Into<String>, on: bool, action: Option<SettingsAction>, act: &Act) -> View {
    let el = match action {
        Some(action) => on_tap(el.active(|s| s.opacity(0.7)), name, act, move |_| action.clone()),
        None => el.label(name.into()).disabled(true),
    };
    el.focusable(false).role(AccessibilityRole::Radio).accessibility_state(checked(on))
}

pub fn toggle(key: Key, name: &str, on: bool, enabled: bool, act: &Act) -> AnyElement {
    const TRACK: f32 = 36.0;
    const KNOB: f32 = 16.0;
    const INSET: f32 = 2.0;
    // 圆点用位移摆，不用靠左靠右对齐：对齐变了是重新排版，会一下跳过去
    let knob = view()
        .w(px(KNOB))
        .h(px(KNOB))
        .rounded_full()
        .bg(rgb(0xFFFFFF))
        .shadow_sm()
        .translate_x(px(if on { TRACK - KNOB - 2.0 * INSET } else { 0.0 }))
        .transition_transform()
        .ease_spring(motion::glide());
    let track = row()
        .flex_shrink_0()
        .w(px(TRACK))
        .h(px(KNOB + 2.0 * INSET))
        .p(px(INSET))
        .rounded_full()
        .bg(rgb(if on { ACCENT } else { TOGGLE_OFF }))
        .active(|s| s.opacity(0.7))
        .eased_all()
        .child(knob);
    on_tap(track, name, act, move |_| SettingsAction::Edit(key, Edit::Toggle))
        .role(AccessibilityRole::Switch)
        .accessibility_state(checked(on))
        .disabled(!enabled)
        .into_element()
}

/// 一排色点，选中的外面多一圈。
pub fn swatches(key: Key, name: &str, colors: &[u32], names: &[T], selected: usize, act: &Act) -> AnyElement {
    let pick = move |i| SettingsAction::Edit(key, Edit::Pick(i));
    let mut group = row().flex_shrink_0().items_center().gap(px(4.0)).rounded(px(12.0));
    let at = element_ref();
    for (i, (color, color_name)) in colors.iter().zip(names).enumerate() {
        let on = i == selected;
        // 选中的圈从色点那么大撑开，取消时缩回去
        let ring = view()
            .absolute()
            .top(px(0.0))
            .left(px(0.0))
            .size_full()
            .rounded_full()
            .border_2()
            .border_color(rgb(ACCENT))
            .opacity(if on { 1.0 } else { 0.0 })
            .scale(if on { 1.0 } else { 0.7 })
            .eased_all();
        let dot =
            view().w(px(16.0)).h(px(16.0)).rounded_full().bg(rgb(*color)).border_1().border_color(rgba(0xFFFFFF40));
        let cell = row().w(px(24.0)).h(px(24.0)).items_center().justify_center().child(ring).child(dot);
        let cell = if on { cell.element_ref(&at) } else { cell };
        group = group.child(choice(cell, color_name.get(), on, Some(pick(i)), act));
    }
    let actions = (0..colors.len()).map(|i| Some(pick(i))).collect();
    choice_group(group, name, actions, Some((selected, at)), act).into_element()
}

/// 数值框：− 值 单位 +，整块像一个输入框。↑ → 加，↓ ← 减，按着 ⇧ 一次 10 步。
pub fn stepper(key: Key, name: &str, value: f32, unit: &str, act: &Act) -> AnyElement {
    let step = move |n: i32, shift: bool| SettingsAction::Edit(key, Edit::Step(if shift { n * 10 } else { n }));
    let button = |sign: i32, glyph: &'static str| {
        let b = row()
            .w(px(26.0))
            .h_full()
            .items_center()
            .justify_center()
            .text_color(rgb(SECONDARY))
            .hover(|s| s.bg(rgb(BUTTON_HOVER)).text_color(rgb(TEXT)))
            .active(|s| s.bg(rgb(BUTTON_PRESSED)).text_color(rgb(TEXT)))
            .eased()
            .child(text(glyph).text_size(px(14.0)));
        // 键盘和读屏都对着整个步进器加减，两个小按钮只给鼠标用
        on_tap(b, glyph, act, move |e| step(sign, e.modifiers.shift))
            .focusable(false)
            .accessibility_elements_hidden(true)
    };
    let divider = || view().w(px(1.0)).h_full().bg(rgb(FIELD_BORDER));
    let shown = format!("{} {unit}", trim(value));
    let field = row()
        .flex_shrink_0()
        .h(px(26.0))
        .items_center()
        .rounded(px(7.0))
        .overflow_hidden()
        .bg(rgb(FIELD))
        .border_1()
        .border_color(rgb(FIELD_BORDER))
        .child(button(-1, "−"))
        .child(divider())
        .child(
            row().min_w(px(72.0)).px(px(8.0)).justify_center().child(label(shown.clone(), 12.0, TEXT).tabular_nums()),
        )
        .child(divider())
        .child(button(1, "+"));
    let (key_act, voice_act) = (act.clone(), act.clone());
    arrow_group(field, move |arrow, shift| {
        key_act(step(if matches!(arrow, Arrow::Up | Arrow::Right) { 1 } else { -1 }, shift));
    })
    .role(AccessibilityRole::Spinbutton)
    .label(name.to_owned())
    .accessibility_value(Some(AccessibilityValue { text: Some(shown.into()), ..Default::default() }))
    .accessibility_actions(
        ["increment", "decrement"].map(|name| AccessibilityActionDef { name: name.into(), label: None }).to_vec(),
    )
    .on_accessibility_action(move |name: &str| match name {
        "increment" => voice_act(step(1, false)),
        "decrement" => voice_act(step(-1, false)),
        _ => {}
    })
    .into_element()
}

/// 整数不带小数点：8 而不是 8.0。
fn trim(value: f32) -> String {
    if value.fract() == 0.0 { format!("{value:.0}") } else { format!("{value:.1}") }
}

/// 胶囊按钮（「恢复默认」「打开」）的样子。
pub fn capsule(content: &str) -> View {
    row()
        .flex_shrink_0()
        .h(px(24.0))
        .px(px(12.0))
        .items_center()
        .rounded_full()
        .bg(rgb(BUTTON))
        .hover(|s| s.bg(rgb(BUTTON_HOVER)))
        .active(|s| s.bg(rgb(BUTTON_PRESSED)))
        .eased()
        .child(label(content, 12.0, TEXT))
}

/// 进度条：`done` 是 0–1，走的时候滑过去，不一格一格跳。
pub fn progress_bar(name: &str, done: f32) -> View {
    const H: f32 = 4.0;
    let percent = (done * 100.0).floor();
    let value = AccessibilityValue { min: Some(0.0), max: Some(100.0), now: Some(percent), ..Default::default() };
    let fill = view()
        .w_full()
        .h_full()
        .rounded_full()
        .bg(rgb(ACCENT))
        .translate_x(relative(done - 1.0))
        .transition_transform()
        .duration(motion::FAST)
        .ease_out();
    row()
        .w_full()
        .h(px(H))
        .rounded_full()
        .overflow_hidden()
        .bg(rgb(TOGGLE_OFF))
        .role(AccessibilityRole::Progressbar)
        .label(name.to_owned())
        .accessibility_value(Some(value))
        .child(fill)
}

/// 分段按钮：每段是文字、是否选中、点了发什么（None：眼下不能改）；`h` 是每段的高度。选中的那段下面垫一块浅色，换一段时滑过去。
///
/// 只能排成一行：垫的那块只跟着选中的那段左右走（见 `View::follow`），换了行它就对不上了。
/// 选项多的放到标签下面占一整行（见 `setting_row`），那里 516pt 宽，现有的选项中英文都放得下。
pub fn segments(
    name: &str,
    items: impl IntoIterator<Item = (&'static str, bool, Option<SettingsAction>)>,
    h: f32,
    act: &Act,
) -> View {
    const PAD: f32 = 2.0;
    let items: Vec<_> = items.into_iter().map(|item| (item, element_ref())).collect();
    let selected = items.iter().position(|((_, on, _), _)| *on).map(|i| (i, items[i].1));
    let elements: Vec<ElementRef> = items.iter().map(|(_, at)| *at).collect();
    let actions: Vec<Option<SettingsAction>> = items.iter().map(|((_, _, action), _)| action.clone()).collect();
    // 有会弹框的选项：方向键只挪焦点，按空格才选。不然路过就弹框，选好的文件夹也会被碰一下就丢掉
    let deliberate = actions.iter().flatten().any(SettingsAction::opens_dialog);
    let cells = items.into_iter().enumerate().map(|(i, ((text, on, action), at))| {
        let title = emphasized(text, 12.0, on, (TEXT, SEGMENT_TEXT), FontWeight::MEDIUM);
        let cell = row().h(px(h)).px(px(h - 12.0)).items_center().rounded(px(6.0)).eased_all().child(title);
        let cell = if on || action.is_none() { cell } else { cell.hover(|s| s.bg(rgb(SEGMENT_HOVER))) };
        let cell = choice(cell.element_ref(&at), text, on, action, act);
        if !deliberate {
            return cell;
        }
        let elements = elements.clone();
        arrow_group(cell, move |arrow, _| {
            if let Some(next) = step_index(Some(i), arrow.offset(), elements.len()) {
                elements[next].focus();
            }
        })
    });
    let cells: Vec<View> = cells.collect();
    let thumb = view()
        .absolute()
        .top(px(PAD))
        .bottom(px(PAD))
        .rounded(px(6.0))
        .bg(rgb(SEGMENT_ON))
        .shadow_sm()
        .follow(selected.map(|(_, at)| at))
        .follow_transition(Some(motion::slide()));
    // 存档里是手写的值时没有哪段是选中的
    let thumb = if selected.is_some() { thumb } else { thumb.hidden() };
    let track = row().flex_shrink_0().p(px(PAD)).gap(px(PAD)).rounded(px(8.0)).bg(rgb(SEGMENT_TRACK));
    let track = track.child(thumb).children(cells);
    if deliberate {
        return track.role(AccessibilityRole::Radiogroup).label(name.to_owned());
    }
    choice_group(track, name, actions, selected, act)
}

/// 一排分类，放不下就换行；选中的实心。
pub fn categories(items: impl IntoIterator<Item = (&'static str, bool, SettingsAction)>, act: &Act) -> View {
    let mut line = row().flex_wrap().gap(px(6.0)).rounded(px(12.0));
    let (mut actions, mut selected) = (Vec::new(), None);
    for (i, (text, on, action)) in items.into_iter().enumerate() {
        let title = emphasized(text, 12.0, on, (ON_PRIMARY, TEXT), FontWeight::MEDIUM);
        let item = row().flex_shrink_0().h(px(24.0)).px(px(10.0)).items_center().rounded_full().eased_all();
        // 会换行，选中的底色没法滑过去，就地渐变
        let item = if on {
            let at = element_ref();
            selected = Some((i, at));
            item.bg(rgb(PRIMARY)).element_ref(&at)
        } else {
            item.bg(rgb(BUTTON)).hover(|s| s.bg(rgb(BUTTON_HOVER)))
        };
        line = line.child(choice(item.child(title), text, on, Some(action.clone()), act));
        actions.push(Some(action));
    }
    // 底边距放在外面一层：焦点环要贴着这一排，不能把空白也圈进去
    view().pb(px(12.0)).child(choice_group(line, crate::tr!("分类", "Category"), actions, selected, act))
}

/// 侧栏那一列：整列占一个 Tab 停靠点，↑↓ 换页。
pub fn tab_list(
    el: View,
    name: &str,
    pages: Vec<SettingsAction>,
    selected: Option<(usize, ElementRef)>,
    act: &Act,
) -> View {
    let actions = pages.into_iter().map(Some).collect();
    choice_group(el, name, actions, selected, act).role(AccessibilityRole::Tablist)
}

/// 侧栏里的一行。
pub fn tab(el: View, name: &str, on: bool, action: SettingsAction, act: &Act) -> View {
    let el = on_tap(el, name, act, move |_| action.clone()).focusable(false);
    el.role(AccessibilityRole::Tab).accessibility_state(AccessibilityState { selected: on, ..Default::default() })
}
