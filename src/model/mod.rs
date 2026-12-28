//! 自己不调用 macOS 接口、不碰界面框架的数据与逻辑：参考线、测距、标注、吸附、网格、设计稿、标签摆放、存档、
//! 快捷键表、`onspec://` 链接解析，以及工具栏、设置窗、欢迎窗的数据模型。大多有单测。
//! 约束：可以借用 `platform`、`ruler`、`scene` 里的类型（如 `ExportTarget`、`Command`、`Color`），但不调用它们的系统接口。

pub mod annotation;
pub mod design;
pub mod geom;
pub mod grid;
pub mod guides;
pub mod images;
pub mod labels;
pub mod measure;
pub mod settings_model;
pub mod shortcuts;
pub mod snap;
pub mod store;
pub mod toolbar_model;
pub mod url_scheme;
pub mod welcome_model;
