//! BCL 图形界面库。
//!
//! 结构与 PCL 的 `FormMain` + `Pages` + `Controls` 对应：
//! * [`app`] —— 主窗口外壳、导航、后台任务调度
//! * [`theme`] —— 配色与字体
//! * [`widgets`] —— 基础控件
//! * [`pages`] —— 各个功能页面

pub mod app;
pub mod filedialog;
pub mod pages;
pub mod theme;
pub mod widgets;
pub mod window_effects;

pub use app::App;
