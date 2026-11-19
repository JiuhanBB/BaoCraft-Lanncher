//! Android 平台端口 —— 全部为 [`Unsupported`] 桩（当前阶段）。
//!
//! 能力边界：纯逻辑可用，所有 OS 相关能力当前为预留桩（规划中）。
//! 每个未实现的端口都带结构化 `TODO(android)` 标记；不使用 panic 式占位宏。

use super::super::*;
use std::path::Path;

/// Android 能力表。纯逻辑（Java 版本解析、启动参数构造）保持可用；
/// 所有 OS 相关能力当前为 Unsupported。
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
    Unsupported::new(cap, "android", reason)
}

/// TODO(android): Scoped Storage / SAF tree URI 尚未接入（规划中）。
pub struct AndroidPlatform;

impl Platform for AndroidPlatform {
    fn id(&self) -> PlatformId {
        PlatformId::Android
    }
    fn capabilities(&self) -> &'static PlatformCapabilities {
        &CAPABILITIES
    }
    fn paths(&self) -> PlatformResult<Paths> {
        Err(u("paths", "Android 应用沙箱路径尚未接入"))
    }
    fn fs(&self) -> &dyn FsPolicy {
        &AndroidFsPolicy
    }
    fn java(&self) -> &dyn JavaDiscovery {
        &AndroidJavaDiscovery
    }
    fn process(&self) -> &dyn ProcessRunner {
        &AndroidProcessRunner
    }
    fn notifications(&self) -> &dyn NotificationPort {
        &AndroidNotificationPort
    }
    fn window(&self) -> &dyn WindowEnvironment {
        &AndroidWindowEnvironment
    }
    fn shell(&self) -> &dyn ShellPort {
        &AndroidShellPort
    }
}

/// TODO(android): 应用私有目录 / SAF 路径尚未接入。纯路径工具（maven_to_path 等）保持可用。
pub struct AndroidPathPolicy;
impl PathPolicy for AndroidPathPolicy {
    fn app_data(&self) -> PlatformResult<PathBuf> {
        Err(u("paths", "Android 应用私有目录尚未接入"))
    }
    fn cache(&self) -> PlatformResult<PathBuf> {
        Err(u("paths", "Android 缓存目录尚未接入"))
    }
    fn temp(&self) -> PlatformResult<PathBuf> {
        Err(u("paths", "Android 临时目录尚未接入"))
    }
    fn executable_dir(&self) -> PlatformResult<PathBuf> {
        Err(u("paths", "Android 可执行目录无意义"))
    }
    fn os_name(&self) -> &'static str {
        "android"
    }
    fn os_arch(&self) -> &'static str {
        crate::paths::os_arch()
    }
}

/// TODO(android): Scoped Storage / SAF tree URI。预留桩，返回 typed error。
pub struct AndroidFsPolicy;
impl FsPolicy for AndroidFsPolicy {
    fn create_dir_all(&self, _p: &Path) -> PlatformResult<()> {
        Err(u("fs", "Scoped Storage 尚未接入"))
    }
    fn write_at(&self, _f: &std::fs::File, _buf: &[u8], _offset: u64) -> PlatformResult<()> {
        Err(u("fs", "Scoped Storage 尚未接入"))
    }
    fn set_executable(&self, _p: &Path) -> PlatformResult<()> {
        Err(u("fs", "Android 无可执行位语义"))
    }
    fn make_link(&self, _src: &Path, _dst: &Path) -> PlatformResult<()> {
        Err(u("fs", "Scoped Storage 不支持符号链接"))
    }
    fn ensure_game_dir_access(&self, _p: &Path) -> PlatformResult<()> {
        Err(u("fs_permissions", "Scoped Storage 尚未接入"))
    }
}

/// TODO(android): Android 无系统 JVM；JRE 分发（Pojav 风格）尚未实现（规划中）。
pub struct AndroidJavaDiscovery;
impl JavaDiscovery for AndroidJavaDiscovery {
    fn exe_name(&self) -> &'static str {
        "java"
    }
    fn search_roots(&self) -> PlatformResult<Vec<PathBuf>> {
        Err(u("java_discovery", "Android 无系统 JVM"))
    }
    fn from_environment(&self) -> Vec<PathBuf> {
        Vec::new()
    }
    fn runtime_key(&self) -> PlatformResult<&'static str> {
        Err(u("java_discovery", "Mojang 无 Android 运行时 key"))
    }
    fn run_probe(
        &self,
        _exe: &Path,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = anyhow::Result<JavaInstall>> + Send + 'static>,
    > {
        Box::pin(async {
            Err(anyhow::Error::new(u(
                "java_discovery",
                "Android 无系统 JVM",
            )))
        })
    }
}

/// TODO(android): HotSpot 进程在 Android 上的启动/管理尚未实现（含 native 库与日志流）。
pub struct AndroidProcessRunner;
impl ProcessRunner for AndroidProcessRunner {
    fn run(
        &self,
        _plan: &LaunchPlan,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = PlatformResult<GameProcess>> + Send + 'static>,
    > {
        Box::pin(async { Err(u("process_launch", "Android 进程启动尚未接入")) })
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
        Box::pin(async { Err(u("process_launch", "Android shell 启动尚未接入")) })
    }
}

/// TODO(android): 前台服务 / 通知渠道尚未接入（规划中）。
pub struct AndroidNotificationPort;
impl NotificationPort for AndroidNotificationPort {
    fn post_progress(&self, _title: &str, _percent: Option<u8>) -> PlatformResult<()> {
        Err(u("notification", "Android 通知尚未接入"))
    }
    fn clear(&self) -> PlatformResult<()> {
        Err(u("notification", "Android 通知尚未接入"))
    }
}

/// TODO(android): 游戏窗口标题在 Android 上无对应概念。
pub struct AndroidWindowEnvironment;
impl WindowEnvironment for AndroidWindowEnvironment {
    fn set_game_title(&self, _pid: u32, _title: &str) -> PlatformResult<TitleResult> {
        Err(u("window_environment", "Android 无窗口标题端口"))
    }
    fn available_memory_mb(&self) -> Option<u64> {
        None
    }
    fn os_version(&self) -> String {
        "android".to_string()
    }
    fn has_display(&self) -> bool {
        true
    }
}

/// TODO(android): Intent / ClipboardManager 桥接尚未接入。
pub struct AndroidShellPort;
impl ShellPort for AndroidShellPort {
    fn open_url(&self, _url: &str) -> PlatformResult<()> {
        Err(u("open_url", "Android Intent 尚未接入"))
    }
    fn open_folder(&self, _path: &Path) -> PlatformResult<()> {
        Err(u("open_url", "Android Intent 尚未接入"))
    }
    fn copy_to_clipboard(&self, _text: &str) -> PlatformResult<()> {
        Err(u("clipboard", "Android ClipboardManager 尚未接入"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn android_stubs_are_explicitly_unsupported() {
        let p = AndroidFsPolicy;
        let e = p.ensure_game_dir_access(Path::new("/sdcard")).unwrap_err();
        assert_eq!(e.capability, "fs_permissions");
        assert_eq!(e.platform, "android");
    }

    #[test]
    fn android_platform_ports_are_object_safe() {
        let p: &dyn Platform = &AndroidPlatform;
        assert_eq!(p.id(), PlatformId::Android);
        assert_eq!(p.paths().unwrap_err().platform, "android");
        assert_eq!(
            p.java().runtime_key().unwrap_err().capability,
            "java_discovery"
        );
        assert_eq!(
            p.notifications().clear().unwrap_err().capability,
            "notification"
        );
    }
}
