//! 设置窗的 NSH 根组件，版式：左边侧栏分页（彩色图标），右边顶上页名，
//! 下面每节一个标题加一张圆角卡片，卡片里一行行的设置（行间细线）。照着主线程发来的 `SettingsModel` 画；
//! 点击和按键转成 `SettingsAction` 发回主线程（`WindowEvent::Settings`），由窗口层交给 `Ruler::settings_action`。
//! 数值用步进按钮（按住 ⇧ 一次 10 步），选项用分段按钮。
//!
//! 动效（时长、曲线见 `ui::motion`）：每次内容变了整页都重做一遍，但元素按位置沿用原来的，所以样式照样能过渡。
//! 开关、分段按钮、侧栏的选中块滑过去；翻页、换分类淡入；行增减时其余的行滑到新位置（`rearranged`）。
//!
//! 录快捷键：根视图拿着键盘焦点，按键（NSH 的物理键 `code` + 修饰键）经 `key_action` 换成 `Record`；
//! 录键时所有键都由这个视图吃掉（`KeyCapture::All`），Tab、⌘Z 之类不会先被系统或菜单拿走。

use std::rc::Rc;

use nsh_core::element::{SignalEquals, element_ref, signal_with, stored};
use nsh_core::prelude::*;

use crate::bridge::{self, Feed, SettingsFrame};
use crate::model::settings_model::{
    Control, Edit, HotkeyRow, Item, Key, Page, Row, SettingsAction, SettingsModel, ShortcutsView, Value,
};
use crate::model::shortcuts::{self, Group};
use crate::platform::mac::Mods;
use crate::ui::icons;
use crate::ui::kit::{LINE, WARN, column, emphasized, label, row};
use crate::ui::motion::{self, Eased};
use crate::ui::overlay::mods;
use crate::windows::WindowEvent;

// 设置窗的深色配色
/// 窗口底色（右侧内容区）；窗口层也用它铺 NSWindow 的底，免得打开时先闪一下别的颜色。
pub const WINDOW_BG: [u8; 3] = [0x0B, 0x0F, 0x13];
const BG: u32 = 0x0B0F13;
const SIDEBAR: u32 = 0x0F1217;
const CARD: u32 = 0x12161A;
/// 侧栏选中行。
const SELECTED: u32 = 0x191D22;
/// 侧栏悬停行。
const SIDEBAR_HOVER: u32 = 0x15191E;
const SEPARATOR: u32 = 0x26292D;
const TEXT: u32 = 0xE1EAF1;
const SECONDARY: u32 = 0x8A9096;
const ACCENT: u32 = 0x0676FD;
const TOGGLE_OFF: u32 = 0x292D30;
const SEGMENT_TRACK: u32 = 0x24282C;
const SEGMENT_ON: u32 = 0x41464B;
const SEGMENT_HOVER: u32 = 0x2E3338;
/// 分段按钮、分类里没选中的字。
const SEGMENT_TEXT: u32 = 0xC2C8CE;
/// 胶囊按钮、键帽。
const BUTTON: u32 = 0x22262A;
const BUTTON_HOVER: u32 = 0x2D3237;
const BUTTON_PRESSED: u32 = 0x3A4046;
const FIELD: u32 = 0x1C1D20;
const FIELD_BORDER: u32 = 0x2B2D30;

/// 侧栏宽度。
const SIDEBAR_W: f32 = 200.0;
/// 顶上一条（标题栏，含红绿灯）的高度：窗口层装了一条空的统一工具栏，红绿灯落在这条正中。
const HEADER_H: f32 = 52.0;

#[derive(Clone, PartialEq, Props)]
pub struct SettingsProps {
    /// 设置窗的通道（`bridge::register`）。
    pub feed: u32,
}

/// 发一个操作。
type Act = Rc<dyn Fn(SettingsAction)>;

/// 侧栏的一行：页、Lucide 图标名和底色渐变（上 → 下）。
struct Entry {
    page: Page,
    icon: &'static str,
    from: u32,
    to: u32,
}

const fn entry(page: Page, icon: &'static str, from: u32, to: u32) -> Entry {
    Entry { page, icon, from, to }
}

/// 侧栏分组（组间留空）。每一页都要在这里有一项（单测保证）。
const GROUPS: &[&[Entry]] = &[
    &[entry(Page::General, "settings-2", 0x9A9DA3, 0x6B6F75)],
    &[
        entry(Page::Measure, "ruler-dimension-line", 0x3A95FF, 0x0062E0),
        entry(Page::Capture, "camera", 0xC86BF5, 0x9A3BD8),
        entry(Page::Shortcuts, "command", 0xFFAA33, 0xFF7A00),
    ],
    &[entry(Page::About, "info", 0x6F7378, 0x46494D)],
];

/// 设置窗里按下一个键要做什么：⌘W 关窗（录键时也是，只要没带别的修饰键）；录键时其余的键交给 `Record`。
pub fn key_action(recording: bool, code: &str, key: &str, m: Mods) -> Option<SettingsAction> {
    let plain_cmd = m.cmd && !(m.ctrl || m.alt || m.shift);
    if code == "KeyW" && (plain_cmd || (m.cmd && !recording)) {
        return Some(SettingsAction::Close);
    }
    if !recording {
        return None;
    }
    shortcuts::recorded(code, key, m.ctrl, m.alt, m.shift, m.cmd).map(SettingsAction::Record)
}

#[component]
pub fn SettingsRoot(props: SettingsProps) -> impl IntoElement {
    let Some(Feed::Settings { frame: mut rx, events }) = bridge::feed(props.feed) else {
        log::error!("设置窗拿不到通道 {}", props.feed);
        return view().into_element();
    };
    // 主线程只在内容变了时才发，这里不再比较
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
    let act: Act = Rc::new(move |action| events.window(WindowEvent::Settings(action)));
    let recording = computed(move || frame.with(|f| f.model.hotkeys.iter().any(|h| h.recording)));
    // 看哪一页由模型定：欢迎窗能直接打开快捷键页
    let current = computed(move || frame.with(|f| f.model.page));
    // 侧栏、页名的文字写在这里，语言变了也要重画
    let nav_state = computed(move || (current.get(), frame.with(|f| (f.lang, f.model.version.clone()))));

    // 翻页时整页淡入，快捷键页里换分类时只有下面的列表淡入；窗口刚打开时不动
    let (turned, sorted) = (motion(), motion());
    let place = computed(move || frame.with(|f| (f.model.page, f.model.shortcuts)));
    let seen = stored(place.get_untracked());
    effect(move || {
        let now = place.get();
        let before = seen.replace(now);
        if before.0 != now.0 {
            motion::arrive(&turned);
        } else if before.1 != now.1 {
            motion::arrive(&sorted);
        }
    });

    // 拿着键盘焦点才收得到按键；点按钮不会把焦点拿走（NSH 的按钮不抢焦点）
    let root = element_ref();
    spawn(async move { root.focus() });

    let key_act = act.clone();
    let mut detail = column().flex_1().min_w(px(0.0)).h_full().bg(rgb(BG)).child(dynamic(move || {
        let (page, _) = nav_state.get();
        header(page)
    }));
    // 每一项一个滚动区，切走时只藏起来：各自记着滚动位置
    for group in GROUPS {
        for e in *group {
            detail = detail.child(page_scroll(frame, current, e.page, (turned, sorted), act.clone()));
        }
    }
    row()
        .element_ref(&root)
        .focusable(true)
        .size_full()
        .bg(rgb(BG))
        .text_color(rgb(TEXT))
        .text_size(px(13.0))
        .line_height(LINE)
        .capture_keys(move || if recording.get() { KeyCapture::All } else { KeyCapture::None })
        .on_key_down(move |e: &KeyEvent| {
            if let Some(action) = key_action(recording.get_untracked(), &e.code, &e.key, mods(e.modifiers)) {
                key_act(action);
            }
        })
        .child(dynamic(move || {
            let (page, (_, version)) = nav_state.get();
            sidebar(page, &version, &act)
        }))
        .child(detail)
        .into_element()
}

/// 右侧顶上的页名（和红绿灯同一条）。内容铺到了标题栏下面，系统不再管拖动，这一条自己标成可拖。
fn header(page: Page) -> AnyElement {
    row()
        .flex_shrink_0()
        .h(px(HEADER_H))
        .px(px(20.0))
        .items_center()
        .window_drag(true)
        .child(label(page.title(), 15.0, TEXT).font_weight(FontWeight::BOLD))
        .into_element()
}

/// 同一页里行多了、少了或者变高变矮（换网格类型、录键的提示、多出一行小字）：重排时要滑过去，不然下面的行一下跳开。
/// 翻页、换分类是整块换掉，另有淡入；语言换了每一行都变，也直接换。
fn rearranged(old: &SettingsFrame, new: &SettingsFrame) -> bool {
    let place = |f: &SettingsFrame| (f.lang, f.model.page, f.model.shortcuts);
    let shape = |m: &SettingsModel| {
        let rows: Vec<_> = (m.sections.iter().filter(|s| s.section.page == m.page).flat_map(|s| &s.rows))
            .map(|(item, row)| (item.key, row.note.is_some()))
            .collect();
        (rows, m.message.is_some(), m.clash.is_some(), m.needs_fn)
    };
    place(old) == place(new) && (shape(&old.model) != shape(&new.model) || old.model.hotkeys != new.model.hotkeys)
}

/// 左侧分类：红绿灯下面按组排，选中的一行铺浅底、字加粗；最下面是版本号。
fn sidebar(current: Page, version: &str, act: &Act) -> AnyElement {
    // 浅底只有一块，换页时滑到选中的那一行；排在最前面，压在各行下面
    let selected = element_ref();
    let mut list = column().gap(px(12.0)).child(
        view()
            .absolute()
            .left(px(0.0))
            .right(px(0.0))
            .rounded(px(8.0))
            .bg(rgb(SELECTED))
            .follow(Some(selected))
            .follow_transition(Some(motion::slide())),
    );
    for group in GROUPS {
        let mut items = column();
        for e in *group {
            let on = e.page == current;
            let line = sidebar_row(e, on, act);
            items = items.child(if on { line.element_ref(&selected) } else { line });
        }
        list = list.child(items);
    }
    column()
        .flex_shrink_0()
        .w(px(SIDEBAR_W))
        .h_full()
        .bg(rgb(SIDEBAR))
        .border_r_1()
        .border_color(rgb(SEPARATOR))
        .px(px(10.0))
        .pt(px(HEADER_H + 4.0))
        .pb(px(14.0))
        // 红绿灯那一条和空白处都能拖窗口；分类行自己接点击，不受影响
        .window_drag(true)
        .justify_between()
        .child(list)
        .child(view().px(px(8.0)).child(label(version.to_owned(), 11.0, SECONDARY)))
        .into_element()
}

fn sidebar_row(e: &'static Entry, selected: bool, act: &Act) -> View {
    let title = emphasized(e.page.title(), 13.0, selected, (TEXT, TEXT), FontWeight::SEMIBOLD);
    let line = row().h(px(32.0)).px(px(6.0)).gap(px(8.0)).items_center().rounded(px(8.0)).eased();
    let line = if selected { line } else { line.hover(|s| s.bg(rgb(SIDEBAR_HOVER))) };
    on_down(line.child(tile(e)).child(title), act, |_| SettingsAction::ShowPage(e.page))
}

/// 侧栏图标：渐变圆角方块里一个白色线条图标。
fn tile(e: &'static Entry) -> AnyElement {
    const SIDE: f32 = 20.0;
    const GLYPH: f32 = 13.0;
    let icon = e.icon;
    let glyph =
        canvas(move || icons::stroke(Painter::new(), icon, 0.0, 0.0, GLYPH, rgb(0xFFFFFF))).w(px(GLYPH)).h(px(GLYPH));
    row()
        .flex_shrink_0()
        .w(px(SIDE))
        .h(px(SIDE))
        .rounded(px(5.0))
        .items_center()
        .justify_center()
        .bg_linear_to_b()
        .gradient_from(rgb(e.from))
        .gradient_to(rgb(e.to))
        .child(glyph)
        .into_element()
}

/// 一项的滚动区：不是当前项时藏起来；内容随 Frame 重画。`turned` 是翻页的淡入，`sorted` 是快捷键页换分类的。
fn page_scroll(
    frame: Signal<std::sync::Arc<SettingsFrame>>,
    current: Memo<Page>,
    page: Page,
    (turned, sorted): (Motion, Motion),
    act: Act,
) -> AnyElement {
    let shown = computed(move || current.get() == page);
    scroll()
        .flex_1()
        .min_h(px(0.0))
        .style_with(move |s| if shown.get() { s } else { s.hidden() })
        .child(column().px(px(20.0)).pt(px(4.0)).pb(px(24.0)).bind_motion(&turned).child(dynamic(move || {
            if !shown.get() {
                return Vec::new();
            }
            frame.with(|f| match page {
                Page::Shortcuts => shortcuts_page(&f.model, &sorted, &act),
                _ => settings_page(&f.model, page, &act),
            })
        })))
        .into_element()
}

/// 点一下（按下时）就发 `action`。
fn on_down(el: View, act: &Act, action: impl Fn(&PressEvent) -> SettingsAction + 'static) -> View {
    let act = act.clone();
    el.on_press_down(move |e: &PressEvent| act(action(e)))
}

/// 卡片：圆角深底，行与行之间一条左右各缩进 12pt 的细线。每行带一个名字：增减行时认得出哪一行是原来的。
fn card(rows: impl IntoIterator<Item = (String, AnyElement)>) -> AnyElement {
    // 增减行时卡片的高度是滑过去的，淡入的行不能先露在卡片外面
    let mut out = column().rounded(px(10.0)).bg(rgb(CARD)).overflow_hidden();
    for (i, (name, r)) in rows.into_iter().enumerate() {
        let line = column().key(name);
        let line = if i > 0 { line.child(view().h(px(1.0)).mx(px(12.0)).bg(rgb(SEPARATOR))) } else { line };
        out = out.child(line.child(r));
    }
    out.into_element()
}

/// 卡片上面的一节标题（第一节不留上边距）。
fn section_header(title: &str, first: bool) -> View {
    row()
        .items_center()
        .justify_between()
        .px(px(10.0))
        .pt(px(if first { 0.0 } else { 22.0 }))
        .pb(px(8.0))
        .child(label(title, 13.0, TEXT).font_weight(FontWeight::SEMIBOLD))
}

/// 卡片下面的灰色小字说明。
fn footnote(content: impl Into<String>, color: u32) -> AnyElement {
    view().px(px(10.0)).pt(px(8.0)).child(label(content, 11.0, color)).into_element()
}

/// 设置项标签里括号中的补充说明拆出来作副标题：「吸附到边缘（按住 ⌘ 临时取反）」→「吸附到边缘」+「按住 ⌘ 临时取反」。
fn split_label(text: &str) -> (&str, Option<&str>) {
    // i18n: 不翻（只是括号，用来拆标签）
    for (open, close) in [("（", "）"), (" (", ")")] {
        if let Some(at) = text.find(open)
            && let Some(inner) = text[at + open.len()..].strip_suffix(close)
        {
            return (&text[..at], Some(inner));
        }
    }
    (text, None)
}

/// 一页设置：每节一个标题加一张卡片。
fn settings_page(model: &SettingsModel, page: Page, act: &Act) -> Vec<AnyElement> {
    let mut body = column();
    if page == Page::About {
        body = body.child(about_header(model));
    }
    for (i, s) in model.sections.iter().filter(|s| s.section.page == page).enumerate() {
        body = body
            .child(section_header(s.section.title.get(), i == 0))
            .child(card(s.rows.iter().map(|(item, row)| (format!("{:?}", item.key), setting_row(item, row, act)))));
    }
    if page == Page::General
        && let Some(message) = &model.message
    {
        body = body.child(footnote(message.clone(), WARN));
    }
    // 日志位置：排查问题时要报给我们
    if page == Page::About
        && let Some(log) = &model.log
    {
        body = body.child(footnote(log.clone(), SECONDARY));
    }
    vec![body.into_element()]
}

/// 关于页顶上：应用名、版本和一句话介绍。
fn about_header(model: &SettingsModel) -> AnyElement {
    column()
        .items_center()
        .gap(px(4.0))
        .pt(px(6.0))
        .pb(px(18.0))
        .child(label(model.version.clone(), 20.0, TEXT).font_weight(FontWeight::BOLD))
        .child(label(
            crate::tr!(
                "屏幕上的参考线、标尺和截图标注，给对稿和像素验收用。",
                "Guides, rulers and annotated captures on your screen — for checking a build against the design."
            ),
            12.0,
            SECONDARY,
        ))
        .into_element()
}

/// 括号里拆出来的英文说明单独成行时，首字母大写。
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

fn setting_row(item: &'static Item, row_state: &Row, act: &Act) -> AnyElement {
    let key = item.key;
    let control = match (&item.control, row_state.value) {
        (Control::Toggle, Value::Bool(on)) => toggle(key, on, row_state.enabled, act),
        (Control::Choice(options), Value::Index(selected)) => {
            let pick = |i| row_state.enabled.then_some(SettingsAction::Edit(key, Edit::Pick(i)));
            segments(options.iter().enumerate().map(|(i, o)| (o.get(), i == selected, pick(i))), 22.0, act)
                .into_element()
        }
        (Control::Stepper { unit, .. }, Value::Number(value)) => stepper(key, value, unit.get(), act),
        (Control::Swatches(colors), Value::Index(selected)) => swatches(key, colors, selected, act),
        (Control::Button, Value::Button(text)) => {
            on_down(capsule(text), act, move |_| SettingsAction::Edit(key, Edit::Press)).into_element()
        }
        _ => view().into_element(),
    };
    // 说明里提到的快捷键换成当前绑定
    let text = shortcuts::current().fill(item.label.get());
    let (name, hint) = split_label(&text);
    let mut title = column().flex_1().min_w(px(150.0)).gap(px(1.0)).child(label(name, 13.0, TEXT));
    for sub in hint.map(sentence).into_iter().chain(row_state.note.clone()) {
        title = title.child(label(sub, 11.0, SECONDARY));
    }
    let line = row().items_center().gap(px(16.0)).min_h(px(40.0)).px(px(12.0)).py(px(8.0)).child(title);
    // 控件一律靠右；选项多（取色格式 7 个）的放到标签下面占一整行，不挤成两行、剩一个孤零零的
    let wide = matches!(item.control, Control::Choice(options) if options.len() > 5);
    let line = if wide {
        column().child(line).child(row().px(px(12.0)).pb(px(10.0)).child(control))
    } else {
        line.child(row().flex_shrink(1.0).min_w(px(0.0)).justify_end().child(control))
    };
    line.opacity(if row_state.enabled { 1.0 } else { 0.5 }).eased_all().into_element()
}

fn toggle(key: Key, on: bool, enabled: bool, act: &Act) -> AnyElement {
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
        .eased()
        .child(knob);
    if enabled {
        on_down(track, act, move |_| SettingsAction::Edit(key, Edit::Toggle)).into_element()
    } else {
        track.into_element()
    }
}

/// 一排色点，选中的外面多一圈。
fn swatches(key: Key, colors: &'static [u32], selected: usize, act: &Act) -> AnyElement {
    let mut group = row().flex_shrink_0().items_center().gap(px(4.0));
    for (i, color) in colors.iter().enumerate() {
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
        group = group.child(on_down(cell, act, move |_| SettingsAction::Edit(key, Edit::Pick(i))));
    }
    group.into_element()
}

/// 数值框：− 值 单位 +，整块像一个输入框。
fn stepper(key: Key, value: f32, unit: &str, act: &Act) -> AnyElement {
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
        on_down(b, act, move |e| {
            SettingsAction::Edit(key, Edit::Step(if e.modifiers.shift { sign * 10 } else { sign }))
        })
    };
    let divider = || view().w(px(1.0)).h_full().bg(rgb(FIELD_BORDER));
    row()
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
            row()
                .min_w(px(72.0))
                .px(px(8.0))
                .justify_center()
                .child(label(format!("{} {unit}", trim(value)), 12.0, TEXT).tabular_nums()),
        )
        .child(divider())
        .child(button(1, "+"))
        .into_element()
}

/// 整数不带小数点：8 而不是 8.0。
fn trim(value: f32) -> String {
    if value.fract() == 0.0 { format!("{value:.0}") } else { format!("{value:.1}") }
}

/// 胶囊按钮（「恢复默认」「打开」）。
fn capsule(content: &str) -> View {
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

/// 快捷键页：顶上切「改全局键 / 全部快捷键」，下面一排分类，一次只列选中的那一类。
fn shortcuts_page(model: &SettingsModel, sorted: &Motion, act: &Act) -> Vec<AnyElement> {
    let view = model.shortcuts;
    let mode = |text: &'static str, reference: bool| {
        (text, view.reference == reference, Some(SettingsAction::ShowShortcuts(ShortcutsView { reference, ..view })))
    };
    let modes = segments(
        [
            mode(crate::tr!("全局快捷键", "Global Shortcuts"), false),
            mode(crate::tr!("全部快捷键", "All Shortcuts"), true),
        ],
        24.0,
        act,
    );
    let mut top = row().items_center().justify_between().pb(px(12.0)).child(modes);
    if !view.reference {
        let reset = capsule(crate::tr!("全部恢复默认", "Restore All Defaults"));
        top = top.child(on_down(reset, act, |_| SettingsAction::ResetHotkeys));
    }
    let body = if view.reference { reference_section(model, sorted, act) } else { hotkeys_section(model, sorted, act) };
    vec![column().child(top).child(body).into_element()]
}

/// 分段按钮：每段是文字、是否选中、点了发什么（None：眼下不能改）；`h` 是每段的高度。选中的那段下面垫一块浅色，换一段时滑过去。
///
/// 只能排成一行：垫的那块只跟着选中的那段左右走（见 `View::follow`），换了行它就对不上了。
/// 选项多的放到标签下面占一整行（见 `setting_row`），那里 516pt 宽，现有的选项中英文都放得下。
fn segments(items: impl IntoIterator<Item = (&'static str, bool, Option<SettingsAction>)>, h: f32, act: &Act) -> View {
    const PAD: f32 = 2.0;
    let mut selected = None;
    let mut cells = Vec::new();
    for (text, on, action) in items {
        let title = emphasized(text, 12.0, on, (TEXT, SEGMENT_TEXT), FontWeight::MEDIUM);
        let cell = row().h(px(h)).px(px(h - 12.0)).items_center().rounded(px(6.0)).eased().child(title);
        let cell = if on {
            let at = element_ref();
            selected = Some(at);
            cell.element_ref(&at)
        } else if action.is_some() {
            cell.hover(|s| s.bg(rgb(SEGMENT_HOVER)))
        } else {
            cell
        };
        cells.push(match action {
            Some(action) => on_down(cell, act, move |_| action.clone()),
            None => cell,
        });
    }
    let thumb = view()
        .absolute()
        .top(px(PAD))
        .bottom(px(PAD))
        .rounded(px(6.0))
        .bg(rgb(SEGMENT_ON))
        .shadow_sm()
        .follow(selected)
        .follow_transition(Some(motion::slide()));
    // 存档里是手写的值时没有哪段是选中的
    let thumb = if selected.is_some() { thumb } else { thumb.hidden() };
    row().flex_shrink_0().p(px(PAD)).gap(px(PAD)).rounded(px(8.0)).bg(rgb(SEGMENT_TRACK)).child(thumb).children(cells)
}

/// 一排分类，放不下就换行；选中的实心。
fn categories(items: impl IntoIterator<Item = (&'static str, bool, SettingsAction)>, act: &Act) -> View {
    let mut line = row().flex_wrap().gap(px(6.0)).pb(px(12.0));
    for (text, on, action) in items {
        let title = emphasized(text, 12.0, on, (0xFFFFFF, TEXT), FontWeight::MEDIUM);
        let item = row().flex_shrink_0().h(px(24.0)).px(px(10.0)).items_center().rounded_full().eased();
        // 会换行，选中的底色没法滑过去，就地渐变
        let item = if on {
            item.bg(rgb(ACCENT))
        } else {
            item.bg(rgb(BUTTON)).hover(|s| s.bg(rgb(BUTTON_HOVER))).active(|s| s.bg(rgb(BUTTON_PRESSED)))
        };
        line = line.child(on_down(item.child(title), act, move |_| action.clone()));
    }
    line
}

/// F 键要按着 fn 才有效时，在最上面说一声，并给出系统设置的入口。
fn fn_notice(act: &Act) -> AnyElement {
    let text = column()
        .flex_1()
        .min_w(px(0.0))
        .gap(px(1.0))
        .child(label(crate::tr!("F 键要和 fn 一起按", "Hold fn with the F keys"), 13.0, TEXT))
        .child(label(
            crate::tr!(
                "这台 Mac 的键盘上，F 键默认是调亮度、音量。想单按就在系统设置 › 键盘 › 键盘快捷键 › 功能键 里打开「将 F1、F2 等键用作标准功能键」；也可以直接用旁边的备用键。",
                "On this Mac the F keys change brightness and volume. To use them alone, turn on “Use F1, F2, etc. keys as standard function keys” in System Settings › Keyboard › Keyboard Shortcuts › Function Keys, or use the alternative keys below."
            ),
            11.0,
            SECONDARY,
        ));
    let open = capsule(crate::tr!("键盘设置…", "Keyboard Settings…"));
    let line =
        row()
            .items_center()
            .gap(px(16.0))
            .px(px(12.0))
            .py(px(10.0))
            .child(text)
            .child(on_down(open, act, |_| SettingsAction::OpenKeyboardSettings));
    column().pb(px(16.0)).child(card([("fn".to_owned(), line.into_element())])).into_element()
}

/// 可以改的全局快捷键：一个动作一行，点键帽录新键。
fn hotkeys_section(model: &SettingsModel, sorted: &Motion, act: &Act) -> AnyElement {
    let view = model.shortcuts;
    let mut section = column();
    if model.needs_fn {
        section = section.child(fn_notice(act));
    }
    let groups = Group::ALL.map(|group| {
        let action = SettingsAction::ShowShortcuts(ShortcutsView { group, ..view });
        (group.title().get(), group == view.group, action)
    });
    let rows = (model.hotkeys.iter().filter(|line| line.group == view.group))
        .map(|line| (line.id.to_owned(), hotkey_row(line, act)));
    let mut list = column().bind_motion(sorted).child(card(rows));
    if let Some(clash) = &model.clash {
        list = list.child(footnote(clash.clone(), WARN));
    }
    let list = list
        .child(footnote(
            crate::tr!(
                "点击右侧录入快捷键。字符键请加 ⌃，或用 ⌘ 搭配其他修饰键。也可用 F 键。Esc 取消，⌫ 停用。",
                "Click to record. For character keys, use ⌃ or combine ⌘ with another modifier. F keys also work. Esc cancels, ⌫ disables."
            ),
            SECONDARY,
        ))
        .child(footnote(
            crate::tr!(
                "键名按美式键盘的物理位置显示。⌃⌥ 组合可能与 VoiceOver 或窗口管理工具冲突。",
                "Key labels use US keyboard positions. ⌃⌥ shortcuts may conflict with VoiceOver or window managers."
            ),
            SECONDARY,
        ));
    section.child(categories(groups, act)).child(list).into_element()
}

fn hotkey_row(line: &HotkeyRow, act: &Act) -> AnyElement {
    let id = line.id;
    let key =
        row().flex_shrink_0().min_w(px(96.0)).h(px(24.0)).px(px(10.0)).items_center().justify_center().rounded(px(6.0));
    let key = key.eased();
    let key = if line.recording {
        key.bg(rgb(ACCENT)).child(label(line.key.clone(), 12.0, 0xFFFFFF))
    } else {
        key.bg(rgb(BUTTON)).hover(|s| s.bg(rgb(BUTTON_HOVER))).active(|s| s.bg(rgb(BUTTON_PRESSED))).child(label(
            line.key.clone(),
            12.0,
            TEXT,
        ))
    };
    let mut title = column().flex_1().min_w(px(0.0)).gap(px(1.0)).child(label(line.label, 13.0, TEXT));
    if let Some(message) = &line.message {
        title = title.child(label(message.clone(), 11.0, WARN));
    }
    let mut out = row().items_center().gap(px(12.0)).min_h(px(40.0)).px(px(12.0)).py(px(8.0)).child(title);
    if line.changed && !line.recording {
        out = out.child(label(crate::tr!("已改", "Changed"), 11.0, SECONDARY));
    }
    if let Some(also) = &line.also {
        out = out.child(label(crate::trf!("或 {also}", "or {also}"), 11.0, SECONDARY));
    }
    out.child(on_down(key, act, move |_| SettingsAction::ToggleRecording(id))).into_element()
}

/// 全部快捷键速查（只读）：选中的那一类，条目一行一个，键按当前绑定显示。
fn reference_section(model: &SettingsModel, sorted: &Motion, act: &Act) -> AnyElement {
    let view = model.shortcuts;
    let topics = model.reference.iter().enumerate().map(|(topic, (title, _))| {
        (*title, topic == view.topic, SettingsAction::ShowShortcuts(ShortcutsView { topic, ..view }))
    });
    let lines = model.reference.get(view.topic).map(|(_, lines)| lines.as_slice()).unwrap_or_default();
    let rows = lines.iter().map(|line| {
        let text = row()
            .min_h(px(32.0))
            .px(px(12.0))
            .py(px(6.0))
            .items_center()
            // 子项默认不收缩，包一层能缩的，长句子才会换行
            .child(column().flex_1().min_w(px(0.0)).child(label(line.clone(), 12.0, TEXT)));
        (line.clone(), text.into_element())
    });
    let list = column().bind_motion(sorted).child(card(rows)).child(footnote(
        crate::tr!(
            "全局键在「全局快捷键」里改；工具键、方向键这些只在编辑工具或截图模式里有效，不能改。",
            "Change the global ones under Global Shortcuts. Tool keys, arrow keys and the rest work only in editing tools or Capture mode and can't be changed."
        ),
        SECONDARY,
    ));
    column().child(categories(topics, act)).child(list).into_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::shortcuts::Recorded;

    const NONE: Mods = Mods { ctrl: false, alt: false, shift: false, cmd: false };

    #[test]
    fn hints_in_brackets_become_subtitles() {
        assert_eq!(split_label("吸附到边缘（按住 ⌘ 临时取反）"), ("吸附到边缘", Some("按住 ⌘ 临时取反")));
        assert_eq!(split_label("Rows (0 = fill)"), ("Rows", Some("0 = fill")));
        assert_eq!(split_label("Units"), ("Units", None));
        // 括号不在末尾的不拆
        assert_eq!(split_label("@2x (retina) scale"), ("@2x (retina) scale", None));
    }

    #[test]
    fn every_page_has_a_sidebar_entry() {
        use crate::model::settings_model::ITEMS;
        let pages: Vec<Page> = GROUPS.iter().flat_map(|g| g.iter().map(|e| e.page)).collect();
        for item in ITEMS {
            assert!(pages.contains(&item.section.page), "{} 所在的页不在侧栏里", item.label.get());
        }
        assert!(pages.contains(&Page::default()) && pages.contains(&Page::Shortcuts));
    }

    #[test]
    fn ctrl_alt_k_while_recording_is_recorded() {
        let m = Mods { ctrl: true, alt: true, ..NONE };
        match key_action(true, "KeyK", "k", m) {
            Some(SettingsAction::Record(Recorded::Combo(c))) => assert_eq!(c.encode(), "ctrl+alt+KeyK"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn shift_digit_records_the_digit() {
        let m = Mods { ctrl: true, alt: true, shift: true, ..NONE };
        match key_action(true, "Digit1", "!", m) {
            Some(SettingsAction::Record(Recorded::Combo(c))) => assert_eq!(c.display(), "⌃⌥⇧1"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn cmd_w_closes_and_is_not_recorded() {
        let cmd = Mods { cmd: true, ..NONE };
        assert_eq!(key_action(false, "KeyW", "w", cmd), Some(SettingsAction::Close));
        assert_eq!(key_action(true, "KeyW", "w", cmd), Some(SettingsAction::Close));
        // 录键时 ⌘⇧W 是要录的组合
        let cmd_shift = Mods { cmd: true, shift: true, ..NONE };
        assert!(matches!(key_action(true, "KeyW", "W", cmd_shift), Some(SettingsAction::Record(_))));
    }

    #[test]
    fn keys_outside_recording_do_nothing() {
        assert_eq!(key_action(false, "KeyK", "k", Mods { ctrl: true, alt: true, ..NONE }), None);
        assert_eq!(key_action(false, "Escape", "Escape", NONE), None);
    }

    #[test]
    fn escape_cancels_and_backspace_clears_while_recording() {
        assert_eq!(key_action(true, "Escape", "Escape", NONE), Some(SettingsAction::Record(Recorded::Cancel)));
        assert_eq!(key_action(true, "Backspace", "Backspace", NONE), Some(SettingsAction::Record(Recorded::Clear)));
        // 只按了修饰键：等下一个键
        assert_eq!(key_action(true, "ControlLeft", "Control", Mods { ctrl: true, ..NONE }), None);
    }
}
