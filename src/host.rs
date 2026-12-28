//! 模型要窗口层去做的事。模型在处理输入或 tick 时把它们排进 `Ruler::effects`，
//! 驱动层在模型借用之外逐个执行（`Ruler::take_effects`）：开窗口、弹原生输入框都会立刻回调界面框架，
//! 不能在模型被借着的时候做。

use crate::platform::mac::{PromptField, Rect};
use crate::ruler::Ruler;

/// 原生输入框关掉后要做的事：按钮序号和输入内容。点取消或 Esc 时不调。
pub type Reply = Box<dyn FnOnce(&mut Ruler, usize, String)>;

/// 原生输入框的内容。
pub struct Ask {
    pub title: String,
    pub info: String,
    pub default: String,
    /// 非空时输入框带下拉列表（方案名）。
    pub choices: Vec<String>,
    pub buttons: Vec<&'static str>,
    /// 输入区：单行、多行（OCR 结果），或没有（确认框）。
    pub field: PromptField,
}

pub enum Effect {
    /// 打开设置窗口（已经开着就拿到前面），翻到给定页。
    OpenSettings(Option<crate::model::settings_model::Page>),
    /// 打开欢迎窗（已经开着就拿到前面）。
    OpenWelcome,
    /// 弹原生输入框：跑嵌套的模态事件循环。`on` 是框要摆到的屏（全局坐标）。
    /// 答复交给 `Ruler::dialog_answered`。
    Ask { ask: Ask, on: Option<Rect>, reply: Reply },
}
