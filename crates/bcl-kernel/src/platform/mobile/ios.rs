//! iOS 平台端口 —— 全部为 [`Unsupported`] 桩（scaffolding only）。
//!
//! App Store 政策与 JIT/代码执行限制使 Java 运行时在 iOS 上受阻（规划中）。
//! 所有未实现能力返回 typed Unsupported，带 `TODO(ios)` 标记；不 panic。

use super::super::*;
use std::path::Path;

pub static CAPABILITIES: PlatformCapabilities = PlatformCapabilities {
    paths: Support::Unsupported,
    fs: Support::Unsupported,
    java_discovery: Support::Unsupported,
    process_launch: Support::Unsupported,
    notifications: Support::Unsupported,
    window_title: Support::Unsupported,
    shell_open: Support::Unsupported,
    loopback_server: Support::Unsupported,
};

fn u(cap: &'static str, reason: &'static str) -> Unsupported {
    Unsupported::new(cap, "ios", reason)
}

/// TODO(ios): iOS 应用沙箱路径尚未接入（scaffolding only）。
pub struct IosPlatform;

impl Platform for IosPlatform {
    fn id(&self) -> PlatformId {
        PlatformId::Ios
    }
    fn capabilities(&self) -> &'static PlatformCapabilities {
        &CAPABILITIES
    }
    fn paths(&self) -> PlatformResult<Paths> {
        Err(u("paths", "iOS 应用沙箱路径尚未接入"))
    }
    fn fs(&self) -> &dyn FsPolicy {
        &IosFsPolicy
    }
    fn java(&self) -> &dyn JavaDiscovery {
        &IosJavaDiscovery
    }
    fn process(&self) -> &dyn ProcessRunner {
        &IosProcessRunner
    }
    fn notifications(&self) -> &dyn NotificationPort {
        &IosNotificationPort
    }
    fn window(&self) -> &dyn WindowEnvironment {
        &IosWindowEnvironment
    }
    fn shell(&self) -> &dyn ShellPort {
        &IosShellPort
    }
}

/// TODO(ios): iOS 应用沙箱目录尚未接入。
pub struct IosPathPolicy;
impl PathPolicy for IosPathPolicy {
    fn app_data(&self) -> PlatformResult<PathBuf> {
        Err(u("paths", "iOS 应用沙箱路径尚未接入"))
    }
    fn cache(&self) -> PlatformResult<PathBuf> {
        Err(u("paths", "iOS 缓存目录尚未接入"))
    }
    fn temp(&self) -> PlatformResult<PathBuf> {
        Err(u("paths", "iOS 临时目录尚未接入"))
    }
    fn executable_dir(&self) -> PlatformResult<PathBuf> {
        Err(u("paths", "iOS 可执行目录无意义"))
    }
    fn os_name(&self) -> &'static str {
        "osx"
    }
    fn os_arch(&self) -> &'static str {
        crate::paths::os_arch()
    }
}

/// TODO(ios): iOS 文件权限 / 文档目录尚未接入。
pub struct IosFsPolicy;
impl FsPolicy for IosFsPolicy {
    fn create_dir_all(&self, _p: &Path) -> PlatformResult<()> {
        Err(u("fs", "iOS 文件系统端口尚未接入"))
    }
    fn write_at(&self, _f: &std::fs::File, _buf: &[u8], _offset: u64) -> PlatformResult<()> {
        Err(u("fs", "iOS 文件系统端口尚未接入"))
    }
    fn set_executable(&self, _p: &Path) -> PlatformResult<()> {
        Err(u("fs", "iOS 无可执行位语义"))
    }
    fn make_link(&self, _src: &Path, _dst: &Path) -> PlatformResult<()> {
        Err(u("fs", "iOS 符号链接尚未接入"))
    }
    fn ensure_game_dir_access(&self, _p: &Path) -> PlatformResult<()> {
        Err(u("fs_permissions", "iOS 文件权限尚未接入"))
    }
}

/// TODO(ios): JIT/代码执行受限，Java 发现与 JRE 分发均不可用（scaffolding only）。
pub struct IosJavaDiscovery;
impl JavaDiscovery for IosJavaDiscovery {
    fn exe_name(&self) -> &'static str {
        "java"
    }
    fn search_roots(&self) -> PlatformResult<Vec<PathBuf>> {
        Err(u("java_discovery", "iOS 无系统 JVM"))
    }
    fn from_environment(&self) -> Vec<PathBuf> {
        Vec::new()
    }
    fn runtime_key(&self) -> PlatformResult<&'static str> {
        Err(u("java_discovery", "Mojang 无 iOS 运行时 key"))
    }
    fn run_probe(
        &self,
        _exe: &Path,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = anyhow::Result<JavaInstall>> + Send + 'static>,
    > {
        Box::pin(async { Err(anyhow::Error::new(u("java_discovery", "iOS 无系统 JVM"))) })
    }
}

/// TODO(ios): iOS 进程启动受 App Store 政策限制，尚未接入。
pub struct IosProcessRunner;
impl ProcessRunner for IosProcessRunner {
    fn run(
        &self,
        _plan: &LaunchPlan,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = PlatformResult<GameProcess>> + Send + 'static>,
    > {
        Box::pin(async { Err(u("process_launch", "iOS 进程启动尚未接入")) })
    }
    fn supports_priority(&self) -> bool {
        false
    }
    fn script_kind(&self) -> ScriptKind {
        ScriptKind::Unsupported
    }
    fn quote_arg(&self, arg: &str) -> String {
        arg.to_string()
    }
    fn run_shell(
        &self,
        _command: &str,
        _cwd: &Path,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = PlatformResult<()>> + Send + 'static>>
    {
        Box::pin(async { Err(u("process_launch", "iOS shell 启动尚未接入")) })
    }
}

/// TODO(ios): 本地通知 / 后台任务尚未接入（scaffolding only）。
pub struct IosNotificationPort;
impl NotificationPort for IosNotificationPort {
    fn post_progress(&self, _title: &str, _percent: Option<u8>) -> PlatformResult<()> {
        Err(u("notification", "iOS 通知尚未接入"))
    }
    fn clear(&self) -> PlatformResult<()> {
        Err(u("notification", "iOS 通知尚未接入"))
    }
}

/// TODO(ios): 游戏窗口标题在 iOS 上无对应概念。
pub struct IosWindowEnvironment;
impl WindowEnvironment for IosWindowEnvironment {
    fn set_game_title(&self, _pid: u32, _title: &str) -> PlatformResult<TitleResult> {
        Err(u("window_environment", "iOS 无窗口标题端口"))
    }
    fn available_memory_mb(&self) -> Option<u64> {
        None
    }
    fn os_version(&self) -> String {
        "ios".to_string()
    }
    fn has_display(&self) -> bool {
        true
    }
}

/// TODO(ios): UIApplication / UIPasteboard 桥接尚未接入。
pub struct IosShellPort;
impl ShellPort for IosShellPort {
    fn open_url(&self, _url: &str) -> PlatformResult<()> {
        Err(u("open_url", "iOS UIApplication 尚未接入"))
    }
    fn open_folder(&self, _path: &Path) -> PlatformResult<()> {
        Err(u("open_url", "iOS 文件共享尚未接入"))
    }
    fn copy_to_clipboard(&self, _text: &str) -> PlatformResult<()> {
        Err(u("clipboard", "iOS UIPasteboard 尚未接入"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ios_stubs_are_explicitly_unsupported() {
        let p: &dyn Platform = &IosPlatform;
        assert_eq!(p.id(), PlatformId::Ios);
        assert_eq!(p.paths().unwrap_err().platform, "ios");
        assert_eq!(
            p.java().runtime_key().unwrap_err().capability,
            "java_discovery"
        );
        assert!(!p.process().supports_priority());
    }
}
