//! 移动端应用外壳与导航（全部为规划中的空壳）。

use crate::{Result, Unsupported};

/// TODO(v2): MobileApp 外壳 —— 替代 PC 的 `App::new(cc)`；当前没有 window/egui 上下文（规划中）。
#[derive(Debug, Default)]
pub struct MobileApp;

impl MobileApp {
    /// TODO(mobile): 创建并初始化移动端应用外壳。当前返回 typed Unsupported。
    pub fn new() -> Result<Self> {
        Err(Unsupported::new(
            "mobile_app",
            "mobile",
            "移动端 UI 后端尚未接入",
        ))
    }

    /// TODO(mobile): 主循环 / 帧更新入口。当前返回 typed Unsupported。
    pub fn run(&mut self) -> Result<()> {
        Err(Unsupported::new(
            "mobile_app",
            "mobile",
            "移动端 UI 主循环尚未接入",
        ))
    }
}

/// TODO(v2): 手机窄屏底部导航（<600dp），替代 PC 左侧栏。
#[derive(Debug, Default)]
pub struct MobileNavigation;

impl MobileNavigation {
    /// TODO(mobile): 选择底部导航目标。当前返回 typed Unsupported。
    pub fn select(&mut self, _route: &str) -> Result<()> {
        Err(Unsupported::new("navigation", "mobile", "底部导航尚未接入"))
    }
}

/// TODO(v2): 平板 / iPad 分屏导航（≥840dp，master-detail 两栏）。
#[derive(Debug, Default)]
pub struct TabletNavigation;

impl TabletNavigation {
    /// TODO(mobile): 在宽屏右栏展示选中项。当前返回 typed Unsupported。
    pub fn show_detail(&mut self, _id: &str) -> Result<()> {
        Err(Unsupported::new(
            "navigation",
            "mobile",
            "平板分屏导航尚未接入",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_and_navigation_stubs_are_unsupported() {
        assert_eq!(MobileApp::new().unwrap_err().capability, "mobile_app");
        assert_eq!(MobileApp.run().unwrap_err().platform, "mobile");
        assert_eq!(
            MobileNavigation.select("home").unwrap_err().capability,
            "navigation"
        );
        assert_eq!(
            TabletNavigation.show_detail("x").unwrap_err().capability,
            "navigation"
        );
    }
}
