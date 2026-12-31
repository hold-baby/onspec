//! 设置窗口的数据模型。纯数据，单测；NSH 视图（`ui/settings.rs`）照着它画、发同一套操作。
//!
//! - 「设置项」表：每一行在哪页哪节、用什么控件、读哪个字段、改了写回哪里。
//!   加一项：`Key` 加一个值，`ITEMS` 加一行，`row` 和 `apply` 各加一个分支。窗口按表渲染，不用改。
//!   一节太短就并进相近的页，别让用户点开一页只看到一两行。
//! - 整个窗口：`settings_model_for` 按模型和窗口自己的状态（`SettingsUi`：页、录键、系统状态）生成要画的内容；
//!   窗口里的操作是 `SettingsAction`，由 `Ruler::settings_action` 落到模型上（见 `ruler/shell.rs`）。

pub mod status;

use std::collections::BTreeMap;

use status::RowStatus;

use crate::i18n::{LanguagePref, T};
use crate::model::annotation::{COLOR_NAMES, COLORS, WIDTHS};
use crate::model::grid::Grid;
use crate::model::guides::{GUIDE_COLOR_NAMES, GUIDE_COLORS};
use crate::model::measure::{LengthScale, Unit};
use crate::model::shortcuts::{ACTIONS, Bindings, Group, Recorded};
use crate::model::store::Settings;
use crate::platform::color::ColorFormat;
use crate::platform::export::ExportTarget;
use crate::platform::login_item::{self, LoginState};
use crate::platform::mac;
use crate::ruler::{Ruler, ZOOMS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Unit,
    LengthScale,
    Snap,
    GuidesLocked,
    OptionGuides,
    GuideColor,
    LoupeOn,
    LoupePosition,
    LoupeZoom,
    ColorFormat,
    GridKind,
    GridSpacing,
    GridMajor,
    GridColumns,
    GridRowCount,
    GridRowHeight,
    GridGutter,
    GridMargin,
    ExportTarget,
    Clothesline,
    ClotheslineShown,
    ClotheslinePosition,
    AnnotateColor,
    AnnotateWeight,
    LaunchAtLogin,
    Language,
    ToolbarShown,
    ToolbarDirection,
    ToolbarPosition,
    ScreenRecording,
    CheckUpdates,
    CheckNow,
    QuickStart,
    Website,
    Support,
    Diagnostics,
    Licenses,
}

#[derive(Debug, PartialEq)]
pub enum Control {
    Toggle,
    /// 分段按钮，值是选项序号。
    Choice(&'static [T]),
    /// 一排色点，值是颜色序号；`names` 和 `colors` 一一对应，给读屏念。
    Swatches {
        colors: &'static [u32],
        names: &'static [T],
    },
    /// 一个按钮，字在 `Value::Button` 里（会随状态变）。
    Button,
    /// − 值 + ；按住 ⇧ 点一次走 10 步。
    Stepper {
        min: f32,
        max: f32,
        step: f32,
        unit: T,
    },
}

#[derive(Debug, PartialEq)]
pub struct Item {
    pub key: Key,
    pub section: Section,
    pub label: T,
    pub control: Control,
}

/// 设置页里的一节：在哪一页、标题。标题在同一页里不重复。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section {
    pub page: Page,
    pub title: T,
}

const fn section(page: Page, title: T) -> Section {
    Section { page, title }
}

const fn item(key: Key, section: Section, label: T, control: Control) -> Item {
    Item { key, section, label, control }
}

const fn stepper(min: f32, max: f32, unit: T) -> Control {
    Control::Stepper { min, max, step: 1.0, unit }
}

/// 两种语言写法一样的文字（单位、格式名）。
const fn same(text: &'static str) -> T {
    T::new(text, text)
}

const STARTUP: Section = section(Page::General, T::new("启动与更新", "Startup & Updates"));
const INTERFACE: Section = section(Page::General, T::new("界面", "Interface"));
const PERMISSION: Section = section(Page::General, T::new("权限", "Permissions"));
const UNITS_SECTION: Section = section(Page::Measure, T::new("单位", "Units"));
const LOUPE: Section = section(Page::Measure, T::new("放大镜与取色", "Magnifier & Color"));
const GUIDES: Section = section(Page::Measure, T::new("参考线", "Guides"));
const GRID: Section = section(Page::Measure, T::new("网格", "Grid"));
const SAVE: Section = section(Page::Capture, T::new("保存", "Saving"));
const CLOTHESLINE: Section = section(Page::Capture, T::new("晾衣绳", "Clothesline"));
const ANNOTATE: Section = section(Page::Capture, T::new("标注默认样式", "Default Annotation Style"));
const HELP: Section = section(Page::About, T::new("帮助", "Help"));
const PT: T = same("pt");

/// 选项文字与 `ZOOMS` 一一对应（单测保证）。
const ZOOM_LABELS: &[T] = &[same("8×"), same("12×"), same("16×"), same("24×")];
const UNITS: [Unit; 3] = [Unit::Pt, Unit::Px, Unit::Mm];
/// 与 `LengthScale::PRESETS`、`ColorFormat::ALL` 一一对应（单测保证）。
const LENGTH_LABELS: &[T] = &[T::new("不缩放", "None"), same("@2x"), same("@3x"), same("75%"), same("50%")];
const COLOR_LABELS: &[T] =
    &[same("HEX"), same("rgb()"), same("hsl()"), same("SwiftUI"), same("UIKit"), same("AppKit"), same("Compose")];
/// 与 `annotation::WIDTHS` 一一对应（单测保证）。
const WEIGHT_LABELS: &[T] = &[T::new("细", "Thin"), T::new("中", "Medium"), T::new("粗", "Thick")];
/// 与 `LanguagePref::ALL` 一一对应；语言名用它自己的文字写。
const LANGUAGE_LABELS: &[T] = &[T::new("跟随系统", "System"), same("English"), same("中文")];

pub const ITEMS: &[Item] = &[
    item(
        Key::Unit,
        UNITS_SECTION,
        T::new("长度单位（⌃⌥U 切换）", "Length unit (⌃⌥U to cycle)"),
        Control::Choice(&[same("pt"), same("px"), same("mm")]),
    ),
    item(
        Key::LengthScale,
        UNITS_SECTION,
        T::new(
            "长度缩放（被测内容是缩放显示的，读数按原始大小换算）",
            "Length scale (for content shown zoomed; readings convert back to its real size)",
        ),
        Control::Choice(LENGTH_LABELS),
    ),
    item(
        Key::Snap,
        GUIDES,
        T::new("吸附到边缘（按住 ⌘ 临时取反）", "Snap to edges (hold ⌘ to toggle temporarily)"),
        Control::Toggle,
    ),
    item(
        Key::GuidesLocked,
        GUIDES,
        T::new("锁定参考线（锁定后不会被拖动或清空）", "Lock guides (locked guides can't be moved or cleared)"),
        Control::Toggle,
    ),
    item(
        Key::OptionGuides,
        GUIDES,
        T::new(
            "按住 ⌥ 放参考线（关掉后 ⌥ 留给别的应用，截图时仍能放）",
            "Hold ⌥ to place guides (off leaves ⌥ to other apps; captures still use it)",
        ),
        Control::Toggle,
    ),
    item(
        Key::GuideColor,
        GUIDES,
        T::new("颜色（右键工具栏的竖线、横线按钮也能换）", "Color (or right-click a guide tool in the toolbar)"),
        Control::Swatches { colors: &GUIDE_COLORS, names: &GUIDE_COLOR_NAMES },
    ),
    item(
        Key::LoupeOn,
        LOUPE,
        T::new(
            "显示放大镜（放线、测量和截图时按 Z 随时开关，别处按 ⌃⌥Z）",
            "Show the magnifier (press Z while placing, measuring or capturing, ⌃⌥Z anywhere)",
        ),
        Control::Toggle,
    ),
    item(
        Key::LoupePosition,
        LOUPE,
        T::new("位置", "Position"),
        Control::Choice(&[T::new("跟随光标", "Follow cursor"), T::new("停靠工具栏", "Dock to toolbar")]),
    ),
    item(
        Key::LoupeZoom,
        LOUPE,
        T::new("倍率（滚轮也能调）", "Zoom (scrolling changes it too)"),
        Control::Choice(ZOOM_LABELS),
    ),
    item(
        Key::ColorFormat,
        LOUPE,
        T::new("取色格式（⇧C 切换）", "Color format (⇧C to cycle)"),
        Control::Choice(COLOR_LABELS),
    ),
    item(
        Key::GridKind,
        GRID,
        T::new("类型（⌃⌥G 切换）", "Type (⌃⌥G to cycle)"),
        Control::Choice(&[
            T::new("关", "Off"),
            T::new("方格", "Square"),
            T::new("列栅格", "Columns"),
            T::new("行栅格", "Rows"),
        ]),
    ),
    item(Key::GridSpacing, GRID, T::new("方格间距", "Square size"), stepper(2.0, 200.0, PT)),
    item(
        Key::GridMajor,
        GRID,
        T::new("每几格一条粗线（0 不画）", "Major line every (0 = none)"),
        stepper(0.0, 64.0, T::new("格", "cells")),
    ),
    item(Key::GridColumns, GRID, T::new("列数", "Columns"), stepper(1.0, 24.0, T::new("列", "cols"))),
    item(
        Key::GridRowCount,
        GRID,
        T::new("行数（0 = 排满）", "Rows (0 = fill)"),
        stepper(0.0, 200.0, T::new("行", "rows")),
    ),
    item(
        Key::GridRowHeight,
        GRID,
        T::new("行高（0 = 按行数铺满）", "Row height (0 = fit rows)"),
        stepper(0.0, 400.0, PT),
    ),
    item(Key::GridGutter, GRID, T::new("间距（列 / 行之间）", "Gutter"), stepper(0.0, 200.0, PT)),
    item(
        Key::GridMargin,
        GRID,
        T::new("边距（列栅格两侧 / 行栅格上下）", "Margin (column sides / row top & bottom)"),
        stepper(0.0, 400.0, PT),
    ),
    item(
        Key::ExportTarget,
        SAVE,
        T::new("保存到（Return 确认时除了复制还存一份）", "Save to (Return copies and also saves here)"),
        Control::Choice(&[
            T::new("桌面", "Desktop"),
            T::new("选文件夹…", "Choose folder…"),
            T::new("不存，只复制", "Clipboard only"),
        ]),
    ),
    item(
        Key::Clothesline,
        CLOTHESLINE,
        T::new("截图自动挂上（留最近 8 张，可拖走、复制、钉住）", "Hang captures on it (last 8, to drag, copy or pin)"),
        Control::Toggle,
    ),
    item(
        Key::ClotheslineShown,
        CLOTHESLINE,
        T::new(
            "显示在屏幕上（隐藏后截图照样挂着，右键绳子也能隐藏）",
            "Show it on screen (captures still hang while hidden; right-click the rope hides it too)",
        ),
        Control::Toggle,
    ),
    item(
        Key::ClotheslinePosition,
        CLOTHESLINE,
        T::new("位置（拖绳子就能挪，也能拖到别的屏）", "Position (drag the rope, even to another display)"),
        Control::Button,
    ),
    item(
        Key::AnnotateColor,
        ANNOTATE,
        T::new("颜色", "Color"),
        Control::Swatches { colors: &COLORS, names: &COLOR_NAMES },
    ),
    item(
        Key::AnnotateWeight,
        ANNOTATE,
        T::new(
            "粗细（文字字号跟着变，画的时候滚轮也能调）",
            "Weight (also sets text size; scroll while drawing to change it)",
        ),
        Control::Choice(WEIGHT_LABELS),
    ),
    item(Key::LaunchAtLogin, STARTUP, T::new("开机启动", "Open at login"), Control::Toggle),
    item(
        Key::CheckUpdates,
        STARTUP,
        T::new("自动检查更新（每天一次）", "Check for updates automatically (once a day)"),
        Control::Toggle,
    ),
    item(Key::CheckNow, STARTUP, T::new("版本", "Version"), Control::Button),
    item(Key::Language, INTERFACE, T::new("界面语言", "Language"), Control::Choice(LANGUAGE_LABELS)),
    item(
        Key::ToolbarShown,
        INTERFACE,
        T::new("显示工具栏（隐藏后快捷键照常用）", "Show the toolbar (shortcuts work without it)"),
        Control::Toggle,
    ),
    item(
        Key::ToolbarDirection,
        INTERFACE,
        T::new("工具栏方向", "Toolbar direction"),
        Control::Choice(&[T::new("横排", "Horizontal"), T::new("竖排", "Vertical")]),
    ),
    item(
        Key::ToolbarPosition,
        INTERFACE,
        T::new("工具栏位置（找不到时挪回主屏顶部）", "Toolbar position (brings a lost toolbar back)"),
        Control::Button,
    ),
    item(Key::ScreenRecording, PERMISSION, T::new("屏幕录制", "Screen Recording"), Control::Button),
    item(
        Key::QuickStart,
        HELP,
        T::new("快速上手（授权状态和几个常用快捷键）", "Quick Start (permission status and a few shortcuts)"),
        Control::Button,
    ),
    item(Key::Website, HELP, T::new("官网（功能介绍和更新日志）", "Website (features and changelog)"), Control::Button),
    item(Key::Support, HELP, T::new("常见问题与反馈", "Help and feedback"), Control::Button),
    item(
        Key::Diagnostics,
        HELP,
        T::new(
            "诊断信息（日志、设置和系统版本，存到桌面，不会自动发送）",
            "Diagnostics (logs, settings and system version, saved to the desktop; nothing is sent)",
        ),
        Control::Button,
    ),
    item(Key::Licenses, HELP, T::new("第三方许可", "Third-party licenses"), Control::Button),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Index(usize),
    Number(f32),
    /// 按钮上的字。
    Button(&'static str),
}

/// 一行眼下的样子。
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub value: Value,
    /// 控件下面的一行小字（自选文件夹的路径、开机启动不可用的原因）。
    pub note: Option<String>,
    pub enabled: bool,
    /// 点过了，正在做：按钮先不接第二下。
    pub busy: bool,
    /// 点了之后走到哪一步、结果怎样。
    pub status: Option<RowStatus>,
}

impl Row {
    fn new(value: Value) -> Self {
        Self { value, note: None, enabled: true, busy: false, status: None }
    }
}

/// 系统那边的状态：不在存档里，窗口打开、拿到焦点时重查。
#[derive(Clone, Debug, PartialEq)]
pub struct SystemState {
    pub login: LoginState,
    /// 屏幕录制授权。
    pub screen_recording: bool,
    /// 单按 F1 就是 F1（不用按着 fn）。
    pub function_keys: bool,
}

impl SystemState {
    pub fn read() -> Self {
        Self {
            login: login_item::status(),
            screen_recording: mac::screen_capture_access(false),
            function_keys: mac::function_keys_are_standard(),
        }
    }
}

/// 这一项现在怎么显示；`None` 表示眼下不适用、不显示（例如方格时没有列数）。
pub fn row(key: Key, s: &Settings, system: &SystemState) -> Option<Row> {
    let button = |text: &'static str| Some(Row::new(Value::Button(text)));
    let index = |i: Option<usize>| Some(Row::new(Value::Index(i.unwrap_or(0))));
    match (key, &s.grid) {
        (Key::Unit, _) => index(UNITS.iter().position(|u| *u == s.unit)),
        (Key::LengthScale, _) => Some(
            match LengthScale::PRESETS
                .iter()
                .position(|p| *p == s.length_scale || (p.is_identity() && s.length_scale.is_identity()))
            {
                Some(i) => Row::new(Value::Index(i)),
                // 手改存档写的自定义值：不点亮任何选项，小字写出来
                None => Row {
                    note: Some(crate::trf!("存档里是 {}", "Saved as {}", s.length_scale.label())),
                    ..Row::new(Value::Index(usize::MAX))
                },
            },
        ),
        (Key::ColorFormat, _) => index(ColorFormat::ALL.iter().position(|f| *f == s.color_format)),
        (Key::Snap, _) => Some(Row::new(Value::Bool(s.snap))),
        (Key::GuidesLocked, _) => Some(Row::new(Value::Bool(s.guides_locked))),
        (Key::OptionGuides, _) => Some(Row::new(Value::Bool(s.option_guides))),
        (Key::GuideColor, _) => index(Some(s.guide_color)),
        (Key::LoupeOn, _) => Some(Row::new(Value::Bool(s.loupe_on()))),
        // 关着时位置、倍率不起作用：变灰，不藏，免得开关时下面的行跳动
        (Key::LoupePosition, _) => {
            Some(Row { enabled: s.loupe_on(), ..Row::new(Value::Index(usize::from(s.loupe_docked))) })
        }
        (Key::LoupeZoom, _) => {
            let zoom = ZOOMS.iter().position(|z| *z == s.loupe_zoom).unwrap_or(0);
            Some(Row { enabled: s.loupe_on(), ..Row::new(Value::Index(zoom)) })
        }
        (Key::GridKind, grid) => index(Some(grid_kind(grid))),
        (Key::GridSpacing, Grid::Square { spacing, .. }) => Some(Row::new(Value::Number(*spacing))),
        (Key::GridMajor, Grid::Square { major_every, .. }) => Some(Row::new(Value::Number(*major_every as f32))),
        (Key::GridColumns, Grid::Columns { count, .. }) => Some(Row::new(Value::Number(*count as f32))),
        (Key::GridRowCount, Grid::Rows { count, .. }) => Some(Row::new(Value::Number(*count as f32))),
        (Key::GridRowHeight, Grid::Rows { height, .. }) => Some(Row::new(Value::Number(*height))),
        (Key::GridGutter, Grid::Columns { gutter, .. } | Grid::Rows { gutter, .. }) => {
            Some(Row::new(Value::Number(*gutter)))
        }
        (Key::GridMargin, Grid::Columns { margin, .. } | Grid::Rows { margin, .. }) => {
            Some(Row::new(Value::Number(*margin)))
        }
        (
            Key::GridSpacing
            | Key::GridMajor
            | Key::GridColumns
            | Key::GridRowCount
            | Key::GridRowHeight
            | Key::GridGutter
            | Key::GridMargin,
            _,
        ) => None,
        (Key::ExportTarget, _) => Some(match &s.export {
            ExportTarget::Desktop => Row::new(Value::Index(0)),
            ExportTarget::Folder { path } => {
                Row { note: Some(path.display().to_string()), ..Row::new(Value::Index(1)) }
            }
            ExportTarget::Clipboard => Row::new(Value::Index(2)),
        }),
        (Key::Language, _) => index(LanguagePref::ALL.iter().position(|l| *l == s.language)),
        (Key::Clothesline, _) => Some(Row::new(Value::Bool(s.clothesline))),
        (Key::ClotheslineShown, _) => {
            Some(Row { enabled: s.clothesline, ..Row::new(Value::Bool(s.clothesline && !s.clothesline_hidden)) })
        }
        (Key::ClotheslinePosition, _) => Some(Row {
            enabled: s.clothesline_at.is_some(),
            ..Row::new(Value::Button(crate::tr!("恢复默认", "Reset")))
        }),
        (Key::AnnotateColor, _) => index(Some(s.annotate_color)),
        (Key::AnnotateWeight, _) => index(Some(s.annotate_weight)),
        (Key::ToolbarShown, _) => Some(Row::new(Value::Bool(!s.toolbar_hidden))),
        (Key::ToolbarDirection, _) => index(Some(usize::from(s.toolbar_vertical))),
        (Key::ToolbarPosition, _) => button(crate::tr!("移回主屏", "Move to Main Display")),
        (Key::ScreenRecording, _) => Some(Row {
            note: Some(
                if system.screen_recording {
                    crate::tr!("已授权。画面只在本机处理", "Allowed. Pixels stay on your Mac")
                } else {
                    crate::tr!(
                        "还没授权：放大镜、边缘吸附、截图和识别文字都用不了",
                        "Not allowed yet: the magnifier, edge snapping, capture and text recognition are off"
                    )
                }
                .into(),
            ),
            ..Row::new(Value::Button(crate::tr!("系统设置…", "System Settings…")))
        }),
        (Key::CheckUpdates, _) => Some(Row::new(Value::Bool(s.check_updates))),
        (Key::CheckNow, _) => button(crate::tr!("检查更新", "Check Now")),
        (Key::QuickStart | Key::Website | Key::Support | Key::Licenses, _) => button(crate::tr!("打开", "Open")),
        (Key::Diagnostics, _) => button(crate::tr!("导出", "Export")),
        (Key::LaunchAtLogin, _) => Some(match &system.login {
            LoginState::On => Row::new(Value::Bool(true)),
            LoginState::Off => Row::new(Value::Bool(false)),
            login @ LoginState::NeedsApproval => {
                Row { note: Some(login.label().into()), ..Row::new(Value::Bool(true)) }
            }
            LoginState::Unavailable(reason) => {
                Row { note: Some(reason.get().into()), enabled: false, ..Row::new(Value::Bool(false)) }
            }
        }),
    }
}

fn grid_kind(grid: &Grid) -> usize {
    match grid {
        Grid::Off => 0,
        Grid::Square { .. } => 1,
        Grid::Columns { .. } => 2,
        Grid::Rows { .. } => 3,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edit {
    Toggle,
    Pick(usize),
    /// 加几步（负数为减）。
    Step(i32),
    /// 按了按钮。
    Press,
}

/// 改设置之外还要做的事：交给窗口去做（要弹框或调系统接口）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Effect {
    SetLaunchAtLogin(bool),
    OpenLoginItemsSettings,
    PickExportFolder,
    OpenScreenRecording,
    /// 检查更新；已经查到新版本时下载安装。
    Update,
    /// 显示、展开工具栏并挪回主屏顶部居中。
    RecallToolbar,
    OpenQuickStart,
    OpenWebsite,
    OpenSupport,
    ExportDiagnostics,
    OpenLicenses,
}

/// 对一项做一次编辑，返回新设置和附带的动作。不适用的编辑原样返回。
pub fn apply(key: Key, s: &Settings, system: &SystemState, edit: Edit) -> (Settings, Option<Effect>) {
    let mut out = s.clone();
    let mut effect = None;
    let step = |current: f32| match (control(key), edit) {
        (Control::Stepper { min, max, step, .. }, Edit::Step(n)) => (current + n as f32 * step).clamp(*min, *max),
        _ => current,
    };
    match (key, edit) {
        (Key::Unit, Edit::Pick(i)) => out.unit = UNITS.get(i).copied().unwrap_or(s.unit),
        (Key::LengthScale, Edit::Pick(i)) => {
            out.length_scale = LengthScale::PRESETS.get(i).copied().unwrap_or(s.length_scale)
        }
        (Key::ColorFormat, Edit::Pick(i)) => {
            out.color_format = ColorFormat::ALL.get(i).copied().unwrap_or(s.color_format)
        }
        (Key::Snap, Edit::Toggle) => out.snap = !s.snap,
        (Key::GuidesLocked, Edit::Toggle) => out.guides_locked = !s.guides_locked,
        (Key::OptionGuides, Edit::Toggle) => out.option_guides = !s.option_guides,
        (Key::GuideColor, Edit::Pick(i)) if i < GUIDE_COLORS.len() => out.guide_color = i,
        (Key::LoupeOn, Edit::Toggle) => out.set_loupe_on(!s.loupe_on()),
        (Key::LoupePosition, Edit::Pick(i)) => out.set_loupe_docked(i == 1),
        (Key::LoupeZoom, Edit::Pick(i)) => out.loupe_zoom = ZOOMS.get(i).copied().unwrap_or(s.loupe_zoom),
        (Key::GridKind, Edit::Pick(i)) if i != grid_kind(&s.grid) => {
            // 换类型时用 ⌃⌥G 循环预设里该类型的第一档（预设只在 grid.rs 维护一份）；类型没变不动参数
            out.grid = std::iter::successors(Some(Grid::Off), |g| Some(g.next()))
                .take(16)
                .find(|g| grid_kind(g) == i)
                .unwrap_or_else(|| s.grid.clone());
        }
        (
            Key::GridSpacing
            | Key::GridMajor
            | Key::GridColumns
            | Key::GridRowCount
            | Key::GridRowHeight
            | Key::GridGutter
            | Key::GridMargin,
            Edit::Step(_),
        ) => match &mut out.grid {
            Grid::Square { spacing, major_every } => match key {
                Key::GridSpacing => *spacing = step(*spacing),
                Key::GridMajor => *major_every = step(*major_every as f32) as u32,
                _ => {}
            },
            Grid::Columns { count, gutter, margin } => match key {
                Key::GridColumns => *count = step(*count as f32) as u32,
                Key::GridGutter => *gutter = step(*gutter),
                Key::GridMargin => *margin = step(*margin),
                _ => {}
            },
            Grid::Rows { count, height, gutter, margin } => match key {
                // 行数和行高不能同时为 0（排满又不定行高，什么都画不出来）
                Key::GridRowCount => *count = (step(*count as f32) as u32).max(u32::from(*height <= 0.0)),
                Key::GridRowHeight => *height = step(*height).max(if *count == 0 { 1.0 } else { 0.0 }),
                Key::GridGutter => *gutter = step(*gutter),
                Key::GridMargin => *margin = step(*margin),
                _ => {}
            },
            Grid::Off => {}
        },
        (Key::Clothesline, Edit::Toggle) => out.clothesline = !s.clothesline,
        (Key::ClotheslineShown, Edit::Toggle) if s.clothesline => out.clothesline_hidden = !s.clothesline_hidden,
        (Key::ClotheslinePosition, Edit::Press) => out.clothesline_at = None,
        (Key::AnnotateColor, Edit::Pick(i)) if i < COLORS.len() => out.annotate_color = i,
        (Key::AnnotateWeight, Edit::Pick(i)) if i < WIDTHS.len() => out.annotate_weight = i,
        (Key::ToolbarShown, Edit::Toggle) => out.toolbar_hidden = !s.toolbar_hidden,
        (Key::ToolbarDirection, Edit::Pick(i)) => out.toolbar_vertical = i == 1,
        (Key::ScreenRecording, Edit::Press) => effect = Some(Effect::OpenScreenRecording),
        (Key::CheckNow, Edit::Press) => effect = Some(Effect::Update),
        (Key::ToolbarPosition, Edit::Press) => effect = Some(Effect::RecallToolbar),
        (Key::QuickStart, Edit::Press) => effect = Some(Effect::OpenQuickStart),
        (Key::Website, Edit::Press) => effect = Some(Effect::OpenWebsite),
        (Key::Support, Edit::Press) => effect = Some(Effect::OpenSupport),
        (Key::Diagnostics, Edit::Press) => effect = Some(Effect::ExportDiagnostics),
        (Key::Licenses, Edit::Press) => effect = Some(Effect::OpenLicenses),
        (Key::CheckUpdates, Edit::Toggle) => out.check_updates = !s.check_updates,
        (Key::Language, Edit::Pick(i)) => out.language = LanguagePref::ALL.get(i).copied().unwrap_or(s.language),
        (Key::ExportTarget, Edit::Pick(0)) => out.export = ExportTarget::Desktop,
        (Key::ExportTarget, Edit::Pick(1)) => effect = Some(Effect::PickExportFolder),
        (Key::ExportTarget, Edit::Pick(2)) => out.export = ExportTarget::Clipboard,
        (Key::LaunchAtLogin, Edit::Toggle) => {
            effect = match system.login {
                LoginState::On => Some(Effect::SetLaunchAtLogin(false)),
                LoginState::Off => Some(Effect::SetLaunchAtLogin(true)),
                LoginState::NeedsApproval => Some(Effect::OpenLoginItemsSettings),
                LoginState::Unavailable(_) => None,
            }
        }
        _ => {}
    }
    (out, effect)
}

fn control(key: Key) -> &'static Control {
    &ITEMS.iter().find(|i| i.key == key).expect("每个 Key 在表里都有一行").control
}

/// 设置窗口的页，也是侧栏的一行。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Page {
    #[default]
    General,
    Measure,
    Capture,
    Shortcuts,
    About,
}

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Page::General => crate::tr!("通用", "General"),
            Page::Measure => crate::tr!("测量", "Measurement"),
            Page::Capture => crate::tr!("截图与标注", "Capture & Annotate"),
            Page::Shortcuts => crate::tr!("快捷键", "Shortcuts"),
            Page::About => crate::tr!("关于", "About"),
        }
    }
}

/// 快捷键页在看哪一类：一次只列一类，不用在一长页里滑着找。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShortcutsView {
    /// false：可以改的全局键；true：全部快捷键速查。
    pub reference: bool,
    /// 两边各自记着看到哪一类。
    pub group: Group,
    /// `shortcuts::REFERENCE` 的序号。
    pub topic: usize,
}

impl Default for ShortcutsView {
    fn default() -> Self {
        Self { reference: false, group: Group::ALL[0], topic: 0 }
    }
}

/// 设置窗口自己的状态：不进模型、不进存档，窗口关了就没了。
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsUi {
    pub page: Page,
    pub shortcuts: ShortcutsView,
    pub system: SystemState,
    /// 设置页底部的一行提示（开机启动设置失败等）。
    pub message: Option<String>,
    /// 正在给这个动作录快捷键（`shortcuts::Action::id`）；录键期间全部快捷键暂停。
    pub recording: Option<&'static str>,
    /// 快捷键一节的提示（录到的键不能用、和别的动作撞了）。
    pub hotkey_message: Option<String>,
    /// 点「全部恢复默认」之前的改键表：能撤销。之后又改了键就作废，撤销不能把新改的冲掉。
    pub before_reset: Option<BTreeMap<String, String>>,
    /// 正在运行的窗口管理工具（Rectangle / Magnet）：窗口拿到焦点时查一次。
    pub window_manager: Option<&'static str>,
}

impl SettingsUi {
    pub fn new(page: Page, system: SystemState, window_manager: Option<&'static str>) -> Self {
        Self {
            page,
            shortcuts: ShortcutsView::default(),
            system,
            message: None,
            recording: None,
            hotkey_message: None,
            before_reset: None,
            window_manager,
        }
    }
}

/// 设置窗口里的操作：视图把点击、按键、窗口焦点变化转成它，交给 `Ruler::settings_action`。
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsAction {
    /// 切页：录键录到一半切走就当取消。
    ShowPage(Page),
    /// 快捷键页换一类看：录键录到一半同样当取消。
    ShowShortcuts(ShortcutsView),
    /// 改一项设置（`ITEMS` 里的一行）。
    Edit(Key, Edit),
    /// 点了某个动作的快捷键按钮：开始录（再点一次取消）。
    ToggleRecording(&'static str),
    /// 录键时按下的键。
    Record(Recorded),
    /// 全局快捷键恢复默认。
    ResetHotkeys,
    /// 撤销刚才的「全部恢复默认」。
    UndoResetHotkeys,
    /// 打开系统设置的键盘面板（把 F1–F12 设成标准功能键）。
    OpenKeyboardSettings,
    /// 窗口拿到焦点（重查开机启动和窗口管理工具）或失去焦点（录到一半就取消，不能一直暂停着快捷键）。
    Focus(bool),
    /// ⌘W 关窗口。
    Close,
}

impl SettingsAction {
    /// 会弹系统的框（选保存文件夹）：用方向键挪过一组选项时不能路过就弹。
    pub fn opens_dialog(&self) -> bool {
        matches!(self, Self::Edit(Key::ExportTarget, Edit::Pick(1)))
    }
}

/// 操作之后要窗口层接着做的事。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WindowOp {
    /// 弹选文件夹框（截图保存位置）；选完交给 `Ruler::export_folder_picked`。
    PickExportFolder,
    /// 交还前台、关掉窗口。
    Close,
}

/// 录键时按下一个键之后怎么办。
#[derive(Clone, Debug, PartialEq)]
pub enum Recording {
    /// 取消录键（Esc）。
    Cancel,
    /// 这个键不能用：给出提示，接着录。
    Reject(String),
    /// 存下新的快捷键表，录键结束。
    Save(BTreeMap<String, String>),
}

/// 给动作 `id` 录到 `pressed`：⌫ 停用，其余组合查过能用、不重复才存。`hotkeys` 是存档里现在的改键表。
pub fn record(id: &str, hotkeys: &BTreeMap<String, String>, pressed: Recorded) -> Recording {
    let mut hotkeys = hotkeys.clone();
    match pressed {
        Recorded::Cancel => return Recording::Cancel,
        Recorded::Clear => {
            hotkeys.insert(id.to_owned(), String::new());
        }
        Recorded::Unknown(key) => {
            return Recording::Reject(crate::trf!("{key} 不能当快捷键", "{key} can't be used as a shortcut"));
        }
        Recorded::Combo(combo) => {
            if !combo.usable() {
                return Recording::Reject(crate::trf!(
                    "{} 不行：请加上 ⌃、用 ⌘ 搭配其他修饰键，或用 F 键",
                    "{} won't work. Use ⌃, combine ⌘ with another modifier, or use an F key.",
                    combo.display()
                ));
            }
            if combo.interferes_with_typing() {
                return Recording::Reject(crate::trf!(
                    "{} 会影响字符输入，请加上 ⌃ 或 ⌘",
                    "{} interferes with typing. Add ⌃ or ⌘.",
                    combo.display()
                ));
            }
            if combo.reserved() {
                return Recording::Reject(crate::trf!(
                    "{} 在编辑工具或截图模式里另有用处，换一个",
                    "{} is already used inside editing tools or Capture mode. Pick another",
                    combo.display()
                ));
            }
            if let Some(owner) = Bindings::resolve(&hotkeys).owner_of(combo, id) {
                return Recording::Reject(crate::trf!(
                    "{} 已经给「{}」用了，先改掉那个",
                    "{} is already used for “{}”. Change that one first",
                    combo.display(),
                    owner.label.get()
                ));
            }
            let default = ACTIONS.iter().find(|a| a.id == id).map(|a| a.default_combo());
            if default == Some(combo) {
                hotkeys.remove(id);
            } else {
                hotkeys.insert(id.to_owned(), combo.encode());
            }
        }
    }
    Recording::Save(hotkeys)
}

/// 快捷键页右上角的按钮眼下是什么。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyReset {
    /// 都是默认键，没有可恢复的。
    Nothing,
    /// 全部恢复默认。
    Reset,
    /// 刚恢复过：撤销。
    Undo,
}

/// 设置窗口眼下要画的全部内容。
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsModel {
    pub page: Page,
    pub shortcuts: ShortcutsView,
    /// 全部设置页的行，按节分好（眼下不适用的项不在里面）。
    pub sections: Vec<SectionRows>,
    /// 通用页底部的一行提示（开机启动设置失败等）。
    pub message: Option<String>,
    /// 版本号；关于页底部的日志位置（排查问题时要报给我们）。
    pub version: String,
    pub log: Option<String>,
    /// 快捷键页：默认键用着 F 键、而这台 Mac 的 F 键要按着 fn 时提醒一句。
    pub needs_fn: bool,
    /// 快捷键页：注册错误及可能的外部冲突。
    pub clash: Option<String>,
    /// 快捷键页：每个常驻动作一行。
    pub hotkeys: Vec<HotkeyRow>,
    /// 快捷键页：右上角「全部恢复默认」眼下能做什么。
    pub reset: HotkeyReset,
    /// 全部快捷键速查：每个分类的标题和条目（键已换成当前绑定）。
    pub reference: Vec<(&'static str, Vec<String>)>,
}

/// 设置页的一节：标题和它下面的行。
#[derive(Clone, Debug, PartialEq)]
pub struct SectionRows {
    pub section: Section,
    pub rows: Vec<(&'static Item, Row)>,
}

/// 快捷键页的一行。
#[derive(Clone, Debug, PartialEq)]
pub struct HotkeyRow {
    pub id: &'static str,
    pub group: Group,
    pub label: &'static str,
    /// 按钮上的字：当前的键、「未设置」，录键时是「按下新的组合…」。
    pub key: String,
    /// 现在也有效的备用键（没改过时才有）。
    pub also: Option<String>,
    pub recording: bool,
    /// 改过默认键（录键时不显示「已改」）。
    pub changed: bool,
    /// 当前行的录入错误或旧绑定的输入冲突提示。
    pub message: Option<String>,
}

/// 按模型和窗口状态生成设置窗口的内容。
pub fn settings_model_for(r: &Ruler, ui: &SettingsUi) -> SettingsModel {
    let s = &r.settings;
    let mut sections: Vec<SectionRows> = Vec::new();
    for item in ITEMS {
        let Some(mut row) = row(item.key, s, &ui.system) else { continue };
        match item.key {
            Key::CheckNow => row = status::version_row(&r.update_state()),
            Key::Diagnostics => row.busy = r.exporting_diagnostics(),
            _ => {}
        }
        if let Some(status) = r.row_status(item.key) {
            row.status = Some(status.clone());
        }
        match sections.last_mut() {
            Some(rows) if rows.section == item.section => rows.rows.push((item, row)),
            _ => sections.push(SectionRows { section: item.section, rows: vec![(item, row)] }),
        }
    }
    let log = crate::log::path().map(|p| {
        let p = p.display().to_string();
        let log = std::env::var("HOME")
            .ok()
            .and_then(|home| p.strip_prefix(&home).map(|rest| format!("~{rest}")))
            .unwrap_or(p);
        crate::trf!("日志：{log}", "Log: {log}")
    });

    let bindings = Bindings::resolve(&s.hotkeys);
    let clashes = crate::model::shortcuts::window_manager_clashes(&bindings);
    let clash = ui.window_manager.filter(|_| !clashes.is_empty()).map(|name| {
        crate::trf!(
            "{name} 正在运行，以下快捷键可能与它冲突：{}。请核对两边的设置。",
            "These shortcuts may conflict with {name}: {}. Check both apps’ settings.",
            clashes.join(crate::tr!("、", ", "))
        )
    });
    let clash = match (r.hotkey_warning(), clash) {
        (Some(error), Some(hint)) => Some(format!("{error}\n{hint}")),
        (error, hint) => error.or(hint),
    };
    let hotkeys = ACTIONS
        .iter()
        .map(|action| {
            let recording = ui.recording == Some(action.id);
            let key = if recording {
                crate::tr!("按下新的组合…", "Press keys…").to_owned()
            } else {
                bindings.get(action.id).map_or_else(|| crate::tr!("未设置", "Not set").to_owned(), |c| c.display())
            };
            HotkeyRow {
                id: action.id,
                group: action.group,
                label: action.label.get(),
                key,
                also: bindings.also(action.id).filter(|_| !recording).map(|c| c.display()),
                recording,
                changed: s.hotkeys.contains_key(action.id),
                message: if recording {
                    ui.hotkey_message.clone()
                } else if bindings.get(action.id).is_some_and(|c| c.interferes_with_typing()) {
                    Some(
                        crate::tr!(
                            "可能影响字符输入，建议加上 ⌃ 或 ⌘",
                            "May interfere with typing. Consider adding ⌃ or ⌘."
                        )
                        .to_owned(),
                    )
                } else {
                    None
                },
            }
        })
        .collect();
    let reference = crate::model::shortcuts::REFERENCE
        .iter()
        .map(|(title, body)| {
            // 「·」前后不一定有空格（中文括号后面直接接「·」）
            let text = bindings.fill(body.get());
            (
                title.get(),
                text.split('·')
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(crate::model::shortcuts::sentence)
                    .collect(),
            )
        })
        .collect();

    SettingsModel {
        page: ui.page,
        shortcuts: ui.shortcuts,
        sections,
        message: ui.message.clone(),
        version: crate::trf!("Onspec {}", "Onspec {}", crate::VERSION),
        log,
        needs_fn: !ui.system.function_keys && bindings.uses_function_keys(),
        clash,
        hotkeys,
        reset: match (&ui.before_reset, s.hotkeys.is_empty()) {
            (Some(_), _) => HotkeyReset::Undo,
            (None, false) => HotkeyReset::Reset,
            (None, true) => HotkeyReset::Nothing,
        },
        reference,
    }
}

#[cfg(test)]
mod tests;
