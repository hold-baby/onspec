//! NSH 引擎里跑的界面：每个窗口一个根组件。只画主线程发来的数据、把输入转成 `UiEvent` 发回去，
//! 不存业务状态（见 `bridge`）。

pub mod fade;
pub mod icons;
pub mod kit;
pub mod motion;
pub mod overlay;
pub mod paint;
pub mod settings;
pub mod toolbar;
pub mod welcome;
