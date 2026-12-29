//! 界面框架之外的 macOS 能力：窗口与输入的系统接口、屏幕采集与截图、OCR、全局快捷键、菜单栏图标、
//! 开机启动、取色的色彩空间换算，以及调用系统命令的更新检查和诊断导出。

pub mod capture;
pub mod color;
pub mod diagnostics;
pub mod export;
pub mod hotkeys;
pub mod line_art;
pub mod line_view;
pub mod line_window;
pub mod login_item;
pub mod mac;
pub mod ocr;
pub mod status_item;
pub mod text_input;
pub mod text_panel;
pub mod update;
pub mod update_install;
