//! 移动端 8 个页面空壳 + 权限页（全部为规划中的桩）。
//!
//! 对应 PC 的 8 个页面（dashboard/launch/instance/download/setup/server/other/tasks）。

use crate::{Result, Unsupported};

macro_rules! screen_stub {
    ($name:ident, $doc:expr) => {
        #[doc = $doc]
        #[derive(Debug, Default)]
        pub struct $name;

        impl $name {
            /// TODO(v2): 空壳 show() —— 当前不渲染任何内容，返回 typed Unsupported。
            pub fn show(&self) -> Result<()> {
                Err(Unsupported::new("screen", "mobile", $doc))
            }
        }
    };
}

screen_stub!(
    DashboardScreen,
    "TODO(v2): 首页 / 概览屏（对应 PC dashboard）；尚未实现"
);
screen_stub!(LaunchScreen, "TODO(v2): 启动屏（对应 PC launch）；尚未实现");
screen_stub!(
    InstanceScreen,
    "TODO(v2): 实例列表屏（对应 PC instance）；尚未实现"
);
screen_stub!(
    DownloadScreen,
    "TODO(v2): 下载 / 安装屏（对应 PC download）；尚未实现"
);
screen_stub!(SetupScreen, "TODO(v2): 设置屏（对应 PC setup）；尚未实现");
screen_stub!(
    ServerScreen,
    "TODO(v2): 服务器屏（对应 PC link/server）；尚未实现"
);
screen_stub!(OtherScreen, "TODO(v2): 其它屏（对应 PC other）；尚未实现");
screen_stub!(TasksScreen, "TODO(v2): 任务屏（对应 PC task）；尚未实现");

/// TODO(v2): 权限页 + 存储权限流程（Scoped Storage / SAF）。
#[derive(Debug, Default)]
pub struct PermissionsScreen;

impl PermissionsScreen {
    /// TODO(android): 请求 Scoped Storage 访问权限。当前返回 typed Unsupported。
    pub fn request_storage_access(&self) -> Result<()> {
        Err(Unsupported::new(
            "fs_permissions",
            "mobile",
            "Scoped Storage 权限流程尚未接入",
        ))
    }
}

/// TODO(v2): 存储权限端口（与内核 FsPolicy::ensure_game_dir_access 对应的 UI 侧桩）。
#[derive(Debug, Default)]
pub struct StoragePermission;

impl StoragePermission {
    /// TODO(android): SAF ACTION_OPEN_DOCUMENT_TREE 尚未接入。
    pub fn ensure(&self) -> Result<()> {
        Err(Unsupported::new(
            "fs_permissions",
            "android",
            "SAF 文档树授权尚未接入",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_screen_stubs_are_unsupported() {
        assert_eq!(DashboardScreen.show().unwrap_err().capability, "screen");
        assert_eq!(LaunchScreen.show().unwrap_err().capability, "screen");
        assert_eq!(InstanceScreen.show().unwrap_err().capability, "screen");
        assert_eq!(DownloadScreen.show().unwrap_err().capability, "screen");
        assert_eq!(SetupScreen.show().unwrap_err().capability, "screen");
        assert_eq!(ServerScreen.show().unwrap_err().capability, "screen");
        assert_eq!(OtherScreen.show().unwrap_err().capability, "screen");
        assert_eq!(TasksScreen.show().unwrap_err().capability, "screen");
        assert_eq!(
            PermissionsScreen
                .request_storage_access()
                .unwrap_err()
                .capability,
            "fs_permissions"
        );
        assert_eq!(StoragePermission.ensure().unwrap_err().platform, "android");
    }
}
