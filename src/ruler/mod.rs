//! 全局状态与交互逻辑。所有覆盖窗口和工具栏共享一个 `Ruler`，各自只画属于自己的部分。
//!
//! 输入有两路：窗口穿透时收不到鼠标事件，所以光标、修饰键、拖动位置都靠 `tick` 轮询；
//! 窗口接管鼠标时，按下/松开/滚轮仍走窗口事件。
//!
//! 子模块：`input` 光标与鼠标，`commands` 快捷键与工具栏按钮，`capture_state` 截屏与放大镜取样，
//! `measuring` 测距、框选与固定标注，`history` 撤销重做，`design_overlay` 设计稿和钉图叠加，`design_bar` 图旁边的按钮条，
//! `grid_overlay` 网格，`export_job` 截图导出、钉图与 OCR，`clothesline` 挂截图的晾衣绳。

mod annotate;
mod box_edit;
mod capture_state;
mod clothesline;
mod color_pick;
mod commands;
mod design_bar;
mod design_overlay;
mod export_job;
mod focus;
mod gap_label;
mod grid_overlay;
mod guide_input;
mod guide_ops;
mod history;
mod input;
mod measuring;
mod onboarding;
mod region_capture;
mod region_confirm;
mod region_geometry;
mod schemes;
mod shell;
mod updater;
mod window_track;

use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2_app_kit::NSWindow;

pub use annotate::PanelItem;
pub use capture_state::{CaptureState, ZOOMS, loupe_cell, loupe_pixels};
pub use clothesline::LineHit;
pub use commands::ToolbarAction;
pub use design_bar::DesignButton;
pub use design_overlay::DesignState;
pub use export_job::ExportStage;
pub use guide_ops::run_dialog;
pub use measuring::{MeasureBox, Pin, Probe};
pub use region_capture::{CaptureButton, Phase};
pub use updater::UpdateState;

use crate::i18n::T;
use crate::model::guides::{Axis, GuideId, Guides};
use crate::model::images::ImageId;
use crate::model::measure::{Metrics, Unit};
use crate::model::snap::Run;
use crate::model::store::{self, Saved, Settings};
use crate::platform::color::Picked;
use crate::platform::hotkeys::{Command, Hotkeys};
use crate::platform::mac::{self, Mods, Rect};
use history::{History, Snapshot};

/// 光标离线多近（逻辑点）算「悬停在线上」，可以直接拖动。
const HOVER_TOLERANCE: f32 = 4.0;
/// 吸附搜索半径（逻辑点）。
const SNAP_RADIUS: f32 = 6.0;
/// 判定为边缘的最小颜色差（0–255）。实测白底上 1px 浅灰分隔线约 30，文字抗锯齿边缘远高于此。
const EDGE_THRESHOLD: u8 = 28;
/// 对齐检查：参考线两侧各看多远（逻辑点），以及多长的连续边才算数。实测 10pt 时一行中文的竖笔画会被误报，界面元素的边通常远长于 16pt。
const ALIGN_REACH: f32 = 2.0;
const ALIGN_MIN_RUN: f32 = 16.0;
const ANALYSIS_INTERVAL: Duration = Duration::from_millis(250);
/// 按下后移动超过这个距离（逻辑点）才开始拖动，单击选中不会让线跳到吸附位置。
const DRAG_THRESHOLD: f32 = 2.0;
/// 修改后停顿这么久才写盘，长按方向键连发时不会每步都写文件。
const SAVE_DELAY: Duration = Duration::from_millis(400);
/// 长按方向键：按下后多久开始连发、连发间隔（与 macOS 默认键盘重复速率接近）。
const REPEAT_DELAY: Duration = Duration::from_millis(350);
const REPEAT_INTERVAL: Duration = Duration::from_millis(35);
/// 采集流停了（锁屏、休眠等）之后，第一次重试等多久。
const CAPTURE_RETRY: Duration = Duration::from_secs(5);
/// 接着失败时重试间隔翻倍的上限。显示器拔了、授权被撤销这类不会自己好的情况下，
/// 固定 5 秒会变成无限循环地去敲系统录屏服务（replayd）。
const CAPTURE_RETRY_MAX: Duration = Duration::from_secs(60);
/// 没有任何输入这么久就让采集休眠。选中参考线、锁定放大镜、开着差异模式时像素需求一直成立，
/// 人离开电脑后流会一直开着；有任何光标移动或按键（`Ruler::note_activity`）立刻恢复。
const CAPTURE_IDLE_SLEEP: Duration = Duration::from_secs(60);
const TOAST: Duration = Duration::from_millis(1600);

/// 屏幕上的一句提示，过一会儿自己消失。
#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub text: String,
    pub until: Instant,
    pub place: ToastPlace,
}

/// 提示画在哪。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ToastPlace {
    /// 工具栏旁边；工具栏藏着时在屏幕顶上。
    Toolbar,
    /// 第 `screen` 块屏的顶部居中。
    Top { screen: usize },
}

/// 光标停下后还保持高频轮询多久；之后降频，静止时不重画。
const MOTION_HOLD: Duration = Duration::from_millis(300);

/// 屏内矩形 (x, y, w, h)，逻辑点。
pub type RectPt = (f32, f32, f32, f32);

/// 工具：指针不接管鼠标（穿透），其余工具接管鼠标、单击执行各自的动作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Pointer,
    Vertical,
    Horizontal,
    /// 拖出矩形测宽高。
    Box,
    /// 悬停实时测距，单击固定。
    Measure,
    /// 拖动、微调设计稿叠加。
    Overlay,
    /// 在屏幕上画标注（矩形、箭头、文字等）。
    Annotate,
}

impl Tool {
    pub const ALL: [Tool; 7] =
        [Tool::Pointer, Tool::Vertical, Tool::Horizontal, Tool::Box, Tool::Measure, Tool::Annotate, Tool::Overlay];

    /// Tab 在编辑工具之间循环（不经过指针）。
    pub fn next(self) -> Self {
        match self {
            Tool::Pointer | Tool::Measure | Tool::Overlay | Tool::Annotate => Tool::Vertical,
            Tool::Vertical => Tool::Horizontal,
            Tool::Horizontal => Tool::Box,
            Tool::Box => Tool::Measure,
        }
    }

    pub fn axis(self) -> Option<Axis> {
        match self {
            Tool::Vertical => Some(Axis::Vertical),
            Tool::Horizontal => Some(Axis::Horizontal),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        self.name().get()
    }

    /// 中英两版（日志用 `.zh`）。
    pub fn name(self) -> T {
        match self {
            Tool::Pointer => T::new("指针（穿透）", "Pointer (click-through)"),
            Tool::Vertical => T::new("竖线", "Vertical guide"),
            Tool::Horizontal => T::new("横线", "Horizontal guide"),
            Tool::Box => T::new("框选", "Box"),
            Tool::Measure => T::new("测距", "Measure"),
            Tool::Overlay => T::new("设计稿叠加", "Design overlay"),
            Tool::Annotate => T::new("标注", "Annotate"),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Tool::Pointer => "Esc",
            Tool::Vertical => "V",
            Tool::Horizontal => "H",
            Tool::Box => "B",
            Tool::Measure => "M",
            Tool::Overlay => "O",
            Tool::Annotate => "N",
        }
    }
}

pub struct Screen {
    /// 显示器 UUID，参考线按它归属并持久化。
    pub key: String,
    pub display_id: u32,
    pub frame: Rect,
    pub scale: f32,
    /// 每逻辑点多少毫米；显示器没报物理尺寸时为 None。
    pub mm_per_pt: Option<f32>,
    /// 顶部不放标签的高度（刘海 / 菜单栏）。
    pub top_safe: f32,
    ns_window: Option<Retained<NSWindow>>,
    /// 晾衣绳自己的窗口，叠在覆盖层上面（见 `platform::line_window`）。
    line_window: Option<Retained<NSWindow>>,
    click_through: bool,
}

impl Screen {
    pub fn new(key: String, display_id: u32, frame: Rect, scale: f32, ns_window: Option<Retained<NSWindow>>) -> Self {
        Self {
            key,
            mm_per_pt: mac::display_mm_per_pt(display_id),
            top_safe: mac::top_safe_inset(display_id),
            display_id,
            frame,
            scale,
            ns_window,
            line_window: None,
            click_through: true,
        }
    }

    pub fn set_line_window(&mut self, window: Retained<NSWindow>) {
        self.line_window = Some(window);
    }

    /// 晾衣绳的窗口编号：截图里没有它。
    fn line_window_number(&self) -> Option<u32> {
        self.line_window.as_deref().map(mac::window_number)
    }

    pub fn metrics(&self) -> Metrics {
        Metrics { scale: self.scale, mm_per_pt: self.mm_per_pt, factor: 1.0 }
    }

    pub fn size(&self) -> (f32, f32) {
        (self.frame.w as f32, self.frame.h as f32)
    }
}

#[cfg(test)]
impl Screen {
    /// 单测用：不开窗口、不查显示器的屏（顶部安全区 0，没有物理尺寸）。
    pub fn for_test(key: &str, frame: Rect, scale: f32) -> Self {
        Self {
            key: key.into(),
            display_id: 0,
            frame,
            scale,
            mm_per_pt: None,
            top_safe: 0.0,
            ns_window: None,
            line_window: None,
            click_through: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    pub screen: usize,
    /// 屏幕内坐标（逻辑点，左上为原点）。
    pub local: (f32, f32),
}

/// 正在放置的预览线。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub screen: usize,
    pub axis: Axis,
    pub pos: f32,
    pub snapped: bool,
}

/// 放大镜内容：以 `center`（物理像素）为中心的 n×n 个像素。
pub struct Loupe {
    pub screen: usize,
    /// 左上角像素坐标，贴近屏幕边时可以是负数（屏幕外的格子画成黑色），光标像素始终在正中。
    pub origin: (i64, i64),
    pub n: usize,
    pub pixels: Vec<[u8; 3]>,
    /// 锁定（⌘L）时固定在这个像素上，不跟光标走。
    pub locked: bool,
    /// 中心像素换成 sRGB 后的颜色：读数、复制、对比度都用它；`pixels` 保持显示器色彩空间，只用来画。
    pub color: Picked,
}

impl Loupe {
    /// 像素、位置、锁定状态的指纹，用来判断要不要重画。
    fn fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.screen, self.origin, self.n, self.locked, &self.pixels).hash(&mut h);
        h.finish()
    }

    /// 中心像素在屏幕内的逻辑点坐标。
    pub fn center_pt(&self, scale: f32) -> (f32, f32) {
        let half = (self.n / 2) as i64;
        ((self.origin.0 + half) as f32 / scale, (self.origin.1 + half) as f32 / scale)
    }
}

/// 当前选中/拖动的线沿途的对齐情况。
pub struct Analysis {
    pub guide: GuideId,
    pub pos: f32,
    pub runs: Vec<Run>,
    at: Instant,
}

/// 写盘节流与失败提示。
#[derive(Default)]
struct SaveState {
    /// 有未写盘的修改时记下最后一次修改的时间。
    dirty_at: Option<Instant>,
    /// 上一次写盘没成：已经提示过，接着失败不再重复提示，写成一次后清掉。
    failing: bool,
}

/// 浮动工具栏在模型里的状态：窗口、位置、悬停。
#[derive(Default)]
pub struct Toolbar {
    pub window: Option<ToolbarWindow>,
    pub frame: Option<Rect>,
    /// 光标在工具栏上：覆盖层不显示预览、不测距。
    pub over: bool,
    /// 光标悬停的工具栏按钮的说明。
    pub hint: Option<String>,
    /// 工具栏尺寸要按设置重算（朝向、折叠、警告按钮变了）。
    relayout: bool,
}

/// 工具栏窗口。位置由用户拖动决定，每次 tick 从 AppKit 读回来。
pub struct ToolbarWindow {
    ns: Option<Retained<NSWindow>>,
    /// 窗口此刻是否在屏幕上；和 `settings.toolbar_hidden` 不一致时由 `poll_toolbar` 同步。
    shown: bool,
}

impl ToolbarWindow {
    pub fn new(ns: Option<Retained<NSWindow>>, shown: bool) -> Self {
        Self { ns, shown }
    }
}

/// 一次 tick 的结果。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tick {
    /// false：应用要退出。
    pub running: bool,
    /// 画面相关的状态变了，要重画。
    pub redraw: bool,
}

pub struct Ruler {
    pub tool: Tool,
    /// 眼睛开关：false 时什么都不画、鼠标全部穿透。
    pub visible: bool,
    last_edit_tool: Tool,
    pub screens: Vec<Screen>,
    pub guides: Guides,
    pub settings: Settings,
    pub pointer: Option<Pointer>,
    pub mods: Mods,
    pub hover: Option<GuideId>,
    pub selected: Option<GuideId>,
    pub drag: Option<GuideId>,
    gap_labels: gap_label::GapLabels,
    pub placement: Option<Placement>,
    pub loupe: Option<Loupe>,
    /// ⌘L 锁定的放大镜采样点（屏幕序号，物理像素）。
    loupe_lock: Option<(usize, (i64, i64))>,
    /// 记住的对比色（sRGB）：放大镜底部显示它与中心颜色的 WCAG 对比度。
    color_ref: Option<[u8; 3]>,
    pub analysis: Option<Analysis>,
    pub capture: CaptureState,
    /// 主动测距工具下，光标处上下左右到边缘的测量。
    pub probe: Option<Probe>,
    pub pins: Vec<Pin>,
    pub boxes: Vec<MeasureBox>,
    /// 框选工具的交互状态：正在框的、选中的、正在拖动的测量框。
    pub box_tool: box_edit::BoxTool,
    next_id: u64,
    /// 最近一次测量的文字，⌘C 复制它。
    last_measure: Option<String>,
    pub toast: Option<Toast>,
    pub toolbar: Toolbar,
    history: History<Snapshot>,
    /// 任何会影响画面的修改都加一，`tick` 据此判断要不要重画。
    version: u64,
    hotkeys: Option<Hotkeys>,
    /// 正在长按连发的方向键命令，以及下一次触发的时间。
    repeat: Option<(Command, Instant)>,
    /// 采集流的重试、闲置、暂停与休眠记账（流本身是 `capture`）。
    stream: capture_state::StreamUpkeep,
    /// 最近一次输入（光标移动、快捷键、界面事件）的时刻。只用来判断「人还在不在」。
    last_activity: Instant,
    /// 叠着的设计稿和钉图，从后往前排。
    pub designs: Vec<DesignState>,
    /// 它们叠在屏上之前、操作中的状态：后台读取、选文件框、没权限读的、当前是哪张、拖动偏移。
    design_load: design_overlay::DesignLoad,
    /// 屏幕顶部挂着的截图。
    clothesline: clothesline::Clothesline,
    pub export: ExportStage,
    /// 打开文件框或输入框开着：编辑快捷键要让出来，否则在框里输入的字会被当成工具快捷键吞掉。
    picking: bool,
    /// 已经开始退出：不再启动采集。
    quitting: bool,
    /// 前台应用：用户切到别的应用时编辑工具自动切回指针。
    focus: focus::FocusWatch,
    /// 参考线贴窗口、数值放线、方案（`guide_ops`、`guide_input`、`schemes`）。
    guide_ops: guide_ops::GuideOps,
    /// 菜单栏图标、设置窗口。
    shell: shell::Shell,
    /// 截图模式（F1）：开着时接管鼠标和按键，盖在当前工具之上，退出后回到原来的工具。
    region: Option<region_capture::RegionCapture>,
    /// 屏幕标注（只在本次运行有效，不存档）和标注工具的状态。
    pub annotations: Vec<crate::model::annotation::Annotation>,
    pub annotate: annotate::AnnotateState,
    /// 文字标注的输入条开着（单击处就地输入）：编辑键让出来，点覆盖层是确认这段字。
    text_entry: Option<annotate::TextEntry>,
    /// 上次截过的区域（显示器、屏内矩形）：⌃⌥⇧S 再截一次。
    last_region: Option<(String, RectPt)>,
    onboarding: onboarding::Onboarding,
    updates: updater::Updates,
    /// 要窗口层去做的事（开窗口、弹输入框……），驱动层在模型借用之外执行（`take_effects`）。
    effects: Vec<crate::host::Effect>,
    /// 工具栏上点了「退出」：下一个 tick 返回 false。
    quit_requested: bool,
    /// 写盘节流与失败提示的记账（见 `save`）。
    saving: SaveState,
    /// 光标、按下、滚轮这些输入的过程记账（见 `input`）。
    input: input::InputTrack,
}

/// `tick` 前后比较它，决定是否通知覆盖窗口和工具栏重画。
#[derive(PartialEq)]
struct ViewKey {
    version: u64,
    tool: Tool,
    visible: bool,
    hover: Option<GuideId>,
    gap_hover: Option<GuideId>,
    selected: Option<GuideId>,
    placement: Option<Placement>,
    /// 光标一动画面就要变的状态下，光标位置也算进来。
    tracking: Option<Pointer>,
    /// 按钮条在哪张图旁边、光标在不在图上、在哪个按钮上：按钮条的显示、悬停和光标样式跟着变。
    design: (Option<ImageId>, bool, Option<DesignButton>),
    probe: Option<Probe>,
    /// 放大镜内容的指纹：像素没变就不重画。
    loupe: u64,
    toast: bool,
    capture_ready: bool,
    over_toolbar: bool,
    exporting: bool,
}

impl Ruler {
    pub fn new(saved: Saved, mut hotkeys: Option<Hotkeys>) -> Self {
        // 启动一律从指针开始，不接管鼠标：开机启动、系统「退出并重新打开」、用户自己打开都一样，
        // 一上来就接管全屏鼠标和单字母键会挡住正在做的事（实测重开后点屏幕误放了参考线）。⌃⌥E 进上次的编辑工具。
        let first_run = saved.first_run;
        let tool = Tool::Pointer;
        // 编辑快捷键要在这里注册，之后由 sync_keys 维护。
        if let Some(hotkeys) = hotkeys.as_mut() {
            hotkeys.set_edit_keys(tool != Tool::Pointer);
        }
        let mut ruler = Self {
            tool,
            input: input::InputTrack { last_cursor: crate::platform::mac::cursor(), ..Default::default() },
            saving: SaveState::default(),
            visible: true,
            last_edit_tool: Tool::Vertical,
            screens: Vec::new(),
            guides: Guides::from_saved(saved.guides),
            settings: saved.settings,
            pointer: None,
            mods: Mods::default(),
            hover: None,
            selected: None,
            drag: None,
            gap_labels: Default::default(),
            placement: None,
            loupe: None,
            color_ref: None,
            loupe_lock: None,
            analysis: None,
            capture: CaptureState::Idle,
            probe: None,
            pins: Vec::new(),
            boxes: Vec::new(),
            box_tool: box_edit::BoxTool::default(),
            next_id: 0,
            last_measure: None,
            toast: None,
            toolbar: Toolbar::default(),
            history: History::default(),
            version: 0,
            hotkeys,
            repeat: None,
            stream: capture_state::StreamUpkeep::default(),
            last_activity: Instant::now(),
            designs: Vec::new(),
            design_load: design_overlay::DesignLoad::default(),
            clothesline: Default::default(),
            export: ExportStage::Idle,
            picking: false,
            quitting: false,
            focus: focus::FocusWatch::new(),
            guide_ops: guide_ops::GuideOps::new(saved.schemes),
            shell: shell::Shell::default(),
            region: None,
            annotations: Vec::new(),
            annotate: annotate::AnnotateState::default(),
            text_entry: None,
            last_region: None,
            onboarding: onboarding::Onboarding::new(first_run),
            updates: updater::Updates::default(),
            effects: Vec::new(),
            quit_requested: false,
        };
        ruler.restore_measurements(saved.boxes, saved.pins);
        ruler.restore_designs(saved.designs);
        // 存档里的倍率可能被手改过：夹回支持的档位，否则放大镜取样尺寸会失控
        if !capture_state::ZOOMS.contains(&ruler.settings.loupe_zoom) {
            ruler.settings.loupe_zoom = 16;
        }
        ruler
    }

    pub fn unit(&self) -> Unit {
        self.settings.unit
    }

    /// 当前工具接管鼠标（竖线、横线、框选、测距）。
    pub fn editing(&self) -> bool {
        self.visible && self.tool != Tool::Pointer
    }

    /// 正在放线、拖动、框选、测距或按着修饰键时需要高频轮询，其余时候低频即可。
    pub fn busy(&self) -> bool {
        self.interaction_in_progress()
            || self.line_handing_over()
            || self.input.last_motion.is_some_and(|t| t.elapsed() < MOTION_HOLD)
    }

    fn interaction_in_progress(&self) -> bool {
        self.guide_grabbed()
            || self.box_tool.start.is_some()
            || self.repeat.is_some()
            || self.design_load.drag.is_some()
            || self.line_grabbed()
            || self.box_tool.edit.is_some()
            || self.region.is_some()
            || self.annotate_busy()
            || self.text_entry.is_some()
            || !matches!(self.export, ExportStage::Idle)
    }

    pub fn capture_ready(&self) -> bool {
        matches!(self.capture, CaptureState::Ready(_))
    }

    /// 没有功能要读像素，采集没开。
    pub fn capture_idle(&self) -> bool {
        matches!(self.capture, CaptureState::Idle)
    }

    /// 工具栏要不要显示屏幕录制警告按钮。工具栏尺寸和渲染都用它，两边才一致。
    pub fn capture_warning(&self) -> bool {
        matches!(self.capture, CaptureState::Unavailable(_))
    }

    fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    pub fn toast_text(&self) -> Option<&str> {
        self.shown_toast().map(|t| t.text.as_str())
    }

    /// 还没到期的提示。
    pub fn shown_toast(&self) -> Option<&Toast> {
        self.toast.as_ref().filter(|t| Instant::now() < t.until)
    }

    fn toast(&mut self, text: impl Into<String>) {
        self.toast_for(text, TOAST);
    }

    /// 刚才那下操作的结果：说在工具栏旁边。
    fn toast_for(&mut self, text: impl Into<String>, duration: Duration) {
        self.show_toast(text.into(), duration, ToastPlace::Toolbar);
    }

    /// 应用自己的事（有新版本、更新好了），不是哪次操作的结果：说在用户正看着的那块屏的顶上。
    fn announce(&mut self, text: impl Into<String>, duration: Duration) {
        let screen = self.cursor_screen().unwrap_or(0);
        self.show_toast(text.into(), duration, ToastPlace::Top { screen });
    }

    fn show_toast(&mut self, text: String, duration: Duration, place: ToastPlace) {
        // 文案里写的是默认键，换成当前绑定（见 `shortcuts::fill`）
        let text = crate::model::shortcuts::fill(&text);
        self.toast = Some(Toast { text, until: Instant::now() + duration, place });
        self.touch();
    }

    /// toast 到期：清掉并要求重画。到期只是时间走过，不是哪次操作的结果，而 `tick` 只比较自己
    /// 这一轮前后的画面状态——不在这里改状态就没人把它从屏幕上抹掉（实测截完区域后提示一直停着，
    /// 要等下一次光标移动之类的改动才消失）。
    fn expire_toast(&mut self) {
        if self.toast.as_ref().is_some_and(|t| Instant::now() >= t.until) {
            self.toast = None;
            self.touch();
        }
    }

    fn view_key(&self) -> ViewKey {
        ViewKey {
            version: self.version,
            tool: self.tool,
            visible: self.visible,
            hover: self.hover,
            gap_hover: self.gap_labels.hover,
            selected: self.selected,
            placement: self.placement,
            tracking: self.pointer.filter(|_| self.tracks_pointer()),
            design: self.pointer.map_or((None, false, None), |p| {
                (
                    self.design_bar(p.screen).and(self.current_design()).map(DesignState::id),
                    self.design_wants_mouse(p.screen, p.local),
                    self.design_button_at(p.screen, p.local),
                )
            }),
            probe: self.probe,
            loupe: self.loupe.as_ref().map_or(0, Loupe::fingerprint),
            toast: self.toast_text().is_some(),
            capture_ready: self.capture_ready(),
            over_toolbar: self.toolbar.over,
            exporting: self.exporting(),
        }
    }

    fn touch(&mut self) {
        self.version += 1;
    }

    fn to_saved(&self) -> Saved {
        let (boxes, pins) = self.saved_measurements();
        Saved {
            guides: self.guides.to_saved(),
            settings: self.settings.clone(),
            boxes,
            pins,
            designs: self.saved_designs(),
            schemes: self.guide_ops.schemes.clone(),
            first_run: false,
        }
    }

    /// 退出前：停掉采集流、落盘。被直接结束的进程来不及停流，系统录屏服务里会留下没人要的流
    /// （推断：连续多次强杀后 replayd 不再给新流出帧，见 `Capture::silent`），所以每条退出路径都走这里。
    pub fn shutdown(&mut self) {
        // 退出流程里不能再起新流（锁屏重试、显示器变化都会调 start_capture）
        self.quitting = true;
        self.stream.retry_at = None;
        match std::mem::replace(&mut self.capture, CaptureState::Idle) {
            CaptureState::Ready(capture) => capture.stop_and_wait(Duration::from_millis(200)),
            CaptureState::Stopping(stopping) => stopping.stop_and_wait(Duration::from_millis(200)),
            // 准备中的结果没有启动，丢弃接收端即可取消。
            _ => {}
        }
        if self.saving.dirty_at.is_some() || self.saving.failing {
            self.save();
        }
    }

    /// 写盘失败不自动重试（`dirty_at` 先清掉了）：下一次修改 400ms 后再写一次，磁盘坏着也不会每个 tick 写一遍；
    /// 退出和重建覆盖层时再补写一次（磁盘可能已经好了）。
    fn save(&mut self) {
        self.saving.dirty_at = None;
        match store::save(&self.to_saved()) {
            Ok(()) => self.saving.failing = false,
            Err(err) => {
                log::error!("保存失败：{err:#}", err = crate::i18n::Zh(&err));
                // 只在连续失败的第一次提示：之后每改一下都会再失败一次，不能每次都弹
                if !std::mem::replace(&mut self.saving.failing, true) {
                    // 最里层的原因（磁盘满、没有权限）；外面几层是带路径的日志用语
                    let reason = err.root_cause().to_string();
                    self.toast_for(
                        crate::trf!(
                            "参考线和设置保存不了（{reason}）：退出前的改动可能丢失",
                            "Couldn't save guides and settings ({reason}): changes may be lost when you quit"
                        ),
                        Duration::from_secs(8),
                    );
                }
            }
        }
    }

    fn mark_dirty(&mut self) {
        self.saving.dirty_at = Some(Instant::now());
    }

    fn flush_if_idle(&mut self) {
        if self.saving.dirty_at.is_some_and(|t| t.elapsed() >= SAVE_DELAY) {
            self.save();
        }
    }

    /// 编辑快捷键只在接管鼠标的工具下注册。
    fn sync_keys(&mut self) {
        // 输入框、文件框、文字输入条开着：键要留给它们，不然打的字会被当成工具快捷键吞掉
        let held = self.picking || self.text_entry.is_some();
        let capturing = self.capturing() && !held;
        // 截图模式也要 Esc / Return / Tab / 方向键
        let editing = (self.editing() || self.region.is_some()) && !held;
        if !editing {
            // 编辑键注销后收不到方向键的松开事件，连发要在这里停
            self.repeat = None;
        }
        let overlay = editing && self.tool == Tool::Overlay;
        let annotate = editing && self.tool == Tool::Annotate;
        if let Some(hotkeys) = self.hotkeys.as_mut() {
            hotkeys.set_edit_keys(editing);
            hotkeys.set_overlay_keys(overlay && !capturing);
            hotkeys.set_annotate_keys(annotate && !capturing);
            hotkeys.set_capture_keys(capturing);
        }
    }

    /// 显示器配置变了：先落盘、停掉采集、清掉所有和屏幕相关的瞬时状态。旧窗口由驱动层关闭。
    pub fn reset_screens(&mut self) {
        self.finish_text_entry(true);
        self.end_drag();
        self.cancel_box();
        if self.saving.dirty_at.is_some() || self.saving.failing {
            self.save();
        }
        self.pointer = None;
        self.hover = None;
        self.gap_labels.hover = None;
        // 选中的线可能在拔掉的屏上：留着的话方向键、⌃⌥P/R/W 都对着一条看不见的线
        self.selected = None;
        self.placement = None;
        self.loupe = None;
        self.loupe_lock = None;
        self.analysis = None;
        self.probe = None;
        self.design_load.drag = None;
        self.forget_line_drag();
        self.forget_annotation_edit();
        self.exit_region_capture();
        self.export = ExportStage::Idle;
        self.stop_capture();
        self.forget_missing_display();
        self.touch();
        self.screens.clear();
    }

    /// 每个轮询周期调一次：`running` 为 false 表示应用要退出，`redraw` 表示画面相关的状态变了。
    pub fn tick(&mut self) -> Tick {
        let quit = Tick { running: false, redraw: false };
        if std::mem::take(&mut self.quit_requested) {
            return quit;
        }
        let before = self.view_key();
        self.follow_frontmost();
        if crate::TERM_REQUESTED.swap(false, std::sync::atomic::Ordering::SeqCst) {
            log::info!("收到 SIGTERM，按正常流程退出");
            self.apply(Command::Quit);
            return quit;
        }
        // 菜单栏菜单开着时（或刚关），菜单跟踪期间排进来的编辑键是用户在操作菜单，丢掉
        let menu_busy = crate::platform::status_item::menu_busy();
        self.input.menu_busy = menu_busy;
        let events = self.hotkeys.as_ref().map(|h| h.poll(!menu_busy)).unwrap_or_default();
        for (command, pressed) in events {
            log::debug!("快捷键：{command:?} {}", if pressed { "按下" } else { "松开" });
            if !self.on_key(command, pressed) {
                return quit;
            }
        }
        if crate::REOPEN_REQUESTED.swap(false, std::sync::atomic::Ordering::SeqCst) {
            log::info!("再次打开 Onspec：显示工具栏");
            self.set_toolbar_hidden(false);
        }
        if !self.poll_shell() || !self.poll_links() || !self.poll_onboarding() {
            return quit;
        }
        self.poll_design_picker();
        self.poll_design_out();
        self.repeat_arrow();
        self.expire_toast();
        self.flush_if_idle();
        self.poll_toolbar();
        self.poll_pending_design();
        if !self.poll_updates() {
            return quit;
        }
        self.poll_region_freeze();
        self.poll_export();
        self.poll_text_entry();
        self.drop_finished_scratch();
        self.apply_toolbar_layout();
        self.poll_pointer();
        self.poll_clothesline();
        if !self.capturing() && !self.frozen_exporting() {
            self.track_windows();
        }
        self.follow_capture_target();
        self.update_analysis();
        self.refresh_difference();
        self.sync_own_windows();
        self.sync_click_through();
        // 只在画面相关的状态变了时重画（放大镜按像素指纹判断）
        Tick { running: true, redraw: before != self.view_key() }
    }

    /// 交出排着的窗口层操作，由驱动层在模型借用之外执行。
    pub fn take_effects(&mut self) -> Vec<crate::host::Effect> {
        std::mem::take(&mut self.effects)
    }

    /// 界面层转来的输入（覆盖层鼠标、工具栏）。调用方之后要重画、并执行 `take_effects`。
    pub fn handle(&mut self, event: crate::ui_event::UiEvent) {
        use crate::ui_event::UiEvent;
        self.note_activity();
        match event {
            UiEvent::Down { screen, at, clicks, mods } => self.overlay_down(screen, at, clicks, mods),
            UiEvent::Up => self.mouse_up(),
            UiEvent::Right { screen, at } => {
                // 同左键：输入条开着时只是「写完了」，不删标注、不重选
                if self.text_entry_open() {
                    self.finish_text_entry(true);
                } else {
                    self.right_click(screen, at);
                }
            }
            UiEvent::Middle { screen, at } => self.middle_click(screen, at),
            UiEvent::Wheel { delta, mods } => {
                if let Some(up) = input::wheel_step(&mut self.input.wheel, delta) {
                    self.scroll(up, mods);
                }
            }
            UiEvent::Toolbar(action) => self.toolbar_action(action),
            UiEvent::ToolbarHint(hint) => self.toolbar.hint = hint,
            UiEvent::DropFiles(paths) => {
                if let Some(path) = paths.into_iter().next() {
                    self.load_design(path);
                }
            }
        }
        self.touch();
    }

    /// 按设置显示 / 隐藏工具栏窗口，读回它的位置（用户可能刚拖过它），记进设置。
    fn poll_toolbar(&mut self) {
        let shown = self.toolbar_shown();
        let Some(toolbar) = self.toolbar.window.as_mut() else { return };
        let Some(ns) = toolbar.ns.clone() else { return };
        if toolbar.shown != shown {
            log::info!("工具栏{}", if shown { "显示" } else { "隐藏" });
            mac::set_toolbar_shown(&ns, shown);
            toolbar.shown = shown;
            self.touch();
        }
        let frame = mac::window_frame(&ns);
        if self.toolbar.frame != Some(frame) {
            self.toolbar.frame = Some(frame);
            self.settings.toolbar_at = Some((frame.x, frame.y));
            self.mark_dirty();
            self.touch();
        }
        // 隐藏的窗口 frame 还在：不能让原来那块区域继续当成工具栏，否则那里放不了线、测不了距
        let over = shown && frame.contains(mac::cursor());
        if over != self.toolbar.over {
            self.toolbar.over = over;
            if !over {
                self.toolbar.hint = None;
            }
        }
    }

    pub fn toolbar_shown(&self) -> bool {
        !self.settings.toolbar_hidden
    }

    /// 屏幕上的工具栏的位置；隐藏时为 None，贴着工具栏画的东西（toast、标注面板、停靠的放大镜）改放别处。
    pub fn toolbar_anchor(&self) -> Option<Rect> {
        self.toolbar.frame.filter(|_| self.toolbar_shown())
    }

    /// 屏幕上的工具栏所在的屏幕（按中心点判断）；隐藏时为 None。
    pub fn toolbar_screen(&self) -> Option<usize> {
        let f = self.toolbar_anchor()?;
        let center = (f.x + f.w / 2.0, f.y + f.h / 2.0);
        self.screens.iter().position(|s| s.frame.contains(center))
    }

    /// toast、标注面板画在哪块屏：工具栏所在的屏；工具栏隐藏时跟着光标。
    pub fn chrome_screen(&self) -> usize {
        self.toolbar_screen().or_else(|| self.cursor_screen()).unwrap_or(0)
    }

    /// 屏幕顶上的提示和它在哪块屏；那块屏刚拔掉时改到第一块。
    pub fn announcement(&self) -> Option<(&Toast, usize)> {
        let toast = self.shown_toast()?;
        let ToastPlace::Top { screen } = toast.place else { return None };
        Some((toast, if screen < self.screens.len() { screen } else { 0 }))
    }

    /// 光标在哪块屏。
    fn cursor_screen(&self) -> Option<usize> {
        self.pointer.map(|p| p.screen).or_else(|| {
            let cursor = mac::cursor();
            self.screens.iter().position(|s| s.frame.contains(cursor))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_export_keeps_display_rebuild_on_hold() {
        let mut r = Ruler::new(Saved::default(), None);
        assert!(!r.busy());
        r.start_export_for_test(0);
        assert!(r.busy());
    }

    /// toast 到期后画面上要没有它，并且这一变化要让 `tick` 重画：到期只是时间走过，
    /// `tick` 比的是自己这一轮前后的画面状态，少了 `expire_toast` 这一步提示就一直停在屏幕上。
    #[test]
    fn an_expired_toast_clears_itself_so_the_next_tick_redraws() {
        let mut r = Ruler::new(Saved::default(), None);
        r.toast_for("已截区域并复制", TOAST);
        assert!(r.view_key().toast, "刚提示完，画面上有 toast");
        // 等到期：把到期时刻拨到过去
        r.toast.as_mut().expect("有 toast").until = Instant::now() - Duration::from_millis(1);
        // 之后的那一轮 tick：先取这一轮开始时的画面状态，再走各个 poll
        let before = r.view_key();
        r.expire_toast();
        assert!(r.toast_text().is_none(), "到期后画面上没有 toast");
        assert!(before != r.view_key(), "到期要在这一轮 tick 里算成画面变了，否则不重画，提示就一直停着");
    }
}
