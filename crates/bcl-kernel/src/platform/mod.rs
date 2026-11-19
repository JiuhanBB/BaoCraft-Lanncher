//! 平台抽象层（V2）—— 所有 `#[cfg(target_os)]` OS 调用的唯一入口。
//!
//! 这里定义 [`Platform`] 聚合端口与 [`PathPolicy`] / [`FsPolicy`] / [`JavaDiscovery`] /
//! [`ProcessRunner`] / [`NotificationPort`] / [`WindowEnvironment`] / [`ShellPort`]
//! 七个小端口。
//! 桌面端口包裹现有 OS 相关实现；Android/iOS 端口是零大小类型，未实现的能力统一返回
//! [`crate::error::Unsupported`]（lead decision D2），绝不 panic。
//!
//! **行为约束：** 现有业务模块（paths/java/launch/util/...）继续调用原来的公开函数，
//! 行为保持不变。新代码应通过 [`platform()`] 获取端口；把旧调用点整体迁移到 trait
//! 属于后续阶段（`TODO(v2)`），以免在重命名阶段引入行为变化。

use crate::error::{PlatformResult, Unsupported};
use crate::java::JavaInstall;
use crate::launch::{GameProcess, LaunchPlan};
use crate::paths::Paths;
use crate::window_title::TitleResult;
use std::path::{Path, PathBuf};

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
mod desktop;

pub mod mobile;
pub mod unsupported;

/// 目标平台标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlatformId {
    Windows,
    Linux,
    Macos,
    Android,
    Ios,
}

impl PlatformId {
    /// 稳定的小写名字，用于日志与 [`Unsupported::platform`]。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Macos => "macos",
            Self::Android => "android",
            Self::Ios => "ios",
        }
    }
}

/// 某个能力在当前构建里的支持程度。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    /// 完整实现。
    Full,
    /// 部分实现，附带说明。
    Partial(&'static str),
    /// 未实现，返回 [`Unsupported`]。
    Unsupported,
}

/// 平台能力表——代码、测试与文档共用，避免漂移。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlatformCapabilities {
    pub paths: Support,
    pub fs: Support,
    pub java_discovery: Support,
    pub process_launch: Support,
    pub notifications: Support,
    pub window_title: Support,
    pub shell_open: Support,
    pub loopback_server: Support,
}

/// 启动脚本类型（Windows 批处理 / Unix shell / 不支持）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptKind {
    Bat,
    Sh,
    Unsupported,
}

/// 聚合平台端口。
pub trait Platform {
    fn id(&self) -> PlatformId;
    fn capabilities(&self) -> &'static PlatformCapabilities;
    fn paths(&self) -> PlatformResult<Paths>;
    fn fs(&self) -> &dyn FsPolicy;
    fn java(&self) -> &dyn JavaDiscovery;
    fn process(&self) -> &dyn ProcessRunner;
    fn notifications(&self) -> &dyn NotificationPort;
    fn window(&self) -> &dyn WindowEnvironment;
    fn shell(&self) -> &dyn ShellPort;
}

/// 路径策略。
pub trait PathPolicy {
    fn app_data(&self) -> PlatformResult<PathBuf>;
    fn cache(&self) -> PlatformResult<PathBuf>;
    fn temp(&self) -> PlatformResult<PathBuf>;
    fn executable_dir(&self) -> PlatformResult<PathBuf>;
    fn os_name(&self) -> &'static str;
    fn os_arch(&self) -> &'static str;
}

/// 文件系统策略。
pub trait FsPolicy {
    fn create_dir_all(&self, p: &Path) -> PlatformResult<()>;
    fn write_at(&self, f: &std::fs::File, buf: &[u8], offset: u64) -> PlatformResult<()>;
    fn set_executable(&self, p: &Path) -> PlatformResult<()>;
    fn make_link(&self, src: &Path, dst: &Path) -> PlatformResult<()>;
    fn ensure_game_dir_access(&self, p: &Path) -> PlatformResult<()>;
}

/// Java 发现策略。
pub trait JavaDiscovery {
    fn exe_name(&self) -> &'static str;
    fn search_roots(&self) -> PlatformResult<Vec<PathBuf>>;
    #[allow(clippy::wrong_self_convention)]
    fn from_environment(&self) -> Vec<PathBuf>;
    fn runtime_key(&self) -> PlatformResult<&'static str>;
    fn run_probe(
        &self,
        exe: &Path,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = anyhow::Result<JavaInstall>> + Send + 'static>,
    >;
}

/// 进程启动策略。
pub trait ProcessRunner {
    fn run(
        &self,
        plan: &LaunchPlan,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = PlatformResult<GameProcess>> + Send + 'static>,
    >;
    fn supports_priority(&self) -> bool;
    fn script_kind(&self) -> ScriptKind;
    fn quote_arg(&self, arg: &str) -> String;
    fn run_shell(
        &self,
        command: &str,
        cwd: &Path,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = PlatformResult<()>> + Send + 'static>>;
}

/// 通知端口。
pub trait NotificationPort {
    fn post_progress(&self, title: &str, percent: Option<u8>) -> PlatformResult<()>;
    fn clear(&self) -> PlatformResult<()>;
}

/// 窗口/运行环境端口。
pub trait WindowEnvironment {
    fn set_game_title(&self, pid: u32, title: &str) -> PlatformResult<TitleResult>;
    fn available_memory_mb(&self) -> Option<u64>;
    fn os_version(&self) -> String;
    fn has_display(&self) -> bool;
}

/// Shell 端口。
pub trait ShellPort {
    fn open_url(&self, url: &str) -> PlatformResult<()>;
    fn open_folder(&self, path: &Path) -> PlatformResult<()>;
    fn copy_to_clipboard(&self, text: &str) -> PlatformResult<()>;
}

/// 当前构建的路径策略（与 [`platform()`] 同源的 cfg 选择点）。
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
#[must_use]
pub fn path_policy() -> &'static dyn PathPolicy {
    &desktop::DesktopPathPolicy
}

#[cfg(target_os = "android")]
#[must_use]
pub fn path_policy() -> &'static dyn PathPolicy {
    static P: mobile::android::AndroidPathPolicy = mobile::android::AndroidPathPolicy;
    &P
}

#[cfg(target_os = "ios")]
#[must_use]
pub fn path_policy() -> &'static dyn PathPolicy {
    static P: mobile::ios::IosPathPolicy = mobile::ios::IosPathPolicy;
    &P
}

#[cfg(not(any(
    target_os = "windows",
    target_os = "linux",
    target_os = "macos",
    target_os = "android",
    target_os = "ios"
)))]
#[must_use]
pub fn path_policy() -> &'static dyn PathPolicy {
    &unsupported::UnsupportedPathPolicy
}

/// 当前构建的目标平台。唯一的 cfg 选择点。
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
#[must_use]
pub fn platform() -> &'static dyn Platform {
    desktop::platform()
}

#[cfg(target_os = "android")]
#[must_use]
pub fn platform() -> &'static dyn Platform {
    static P: mobile::android::AndroidPlatform = mobile::android::AndroidPlatform;
    &P
}

#[cfg(target_os = "ios")]
#[must_use]
pub fn platform() -> &'static dyn Platform {
    static P: mobile::ios::IosPlatform = mobile::ios::IosPlatform;
    &P
}

/// 其它目标（例如 wasm）没有专用实现，返回通用 unsupported 端口。
#[cfg(not(any(
    target_os = "windows",
    target_os = "linux",
    target_os = "macos",
    target_os = "android",
    target_os = "ios"
)))]
#[must_use]
pub fn platform() -> &'static dyn Platform {
    unsupported::platform()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_id_strings_are_stable() {
        assert_eq!(PlatformId::Windows.as_str(), "windows");
        assert_eq!(PlatformId::Linux.as_str(), "linux");
        assert_eq!(PlatformId::Macos.as_str(), "macos");
        assert_eq!(PlatformId::Android.as_str(), "android");
        assert_eq!(PlatformId::Ios.as_str(), "ios");
    }

    #[test]
    fn current_platform_reports_consistent_id_and_capabilities() {
        let p = platform();
        let caps = p.capabilities();
        let expected = match p.id() {
            PlatformId::Windows => "windows",
            PlatformId::Linux => "linux",
            PlatformId::Macos | PlatformId::Ios => "osx",
            PlatformId::Android => "android",
        };
        assert_eq!(crate::paths::os_name(), expected);
        assert_eq!(caps.java_discovery, Support::Full);
    }
}
