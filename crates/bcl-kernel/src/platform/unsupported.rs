//! 通用 unsupported 端口——所有能力返回 [`Unsupported`]。
//!
//! 用于非桌面/非移动目标（如 wasm）以及测试、文档示例中需要一个明确“未实现”端口的场景。
//! 这里没有任何 panic；所有方法都是有类型的错误返回。

use super::*;

/// 通用不支持平台的能力表。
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

fn err(capability: &'static str) -> Unsupported {
    Unsupported::new(capability, "unsupported", "当前构建未实现该能力")
}

/// 通用不支持聚合端口（零大小）。
pub struct UnsupportedPlatform;

impl Platform for UnsupportedPlatform {
    fn id(&self) -> PlatformId {
        // 用 Linux 作为占位 id 仅用于编译；capabilities 全为 Unsupported。
        PlatformId::Linux
    }
    fn capabilities(&self) -> &'static PlatformCapabilities {
        &CAPABILITIES
    }
    fn paths(&self) -> PlatformResult<Paths> {
        Err(err("paths"))
    }
    fn fs(&self) -> &dyn FsPolicy {
        &UnsupportedFsPolicy
    }
    fn java(&self) -> &dyn JavaDiscovery {
        &UnsupportedJavaDiscovery
    }
    fn process(&self) -> &dyn ProcessRunner {
        &UnsupportedProcessRunner
    }
    fn notifications(&self) -> &dyn NotificationPort {
        &UnsupportedNotificationPort
    }
    fn window(&self) -> &dyn WindowEnvironment {
        &UnsupportedWindowEnvironment
    }
    fn shell(&self) -> &dyn ShellPort {
        &UnsupportedShellPort
    }
}

pub struct UnsupportedPathPolicy;
impl PathPolicy for UnsupportedPathPolicy {
    fn app_data(&self) -> PlatformResult<PathBuf> {
        Err(err("paths"))
    }
    fn cache(&self) -> PlatformResult<PathBuf> {
        Err(err("paths"))
    }
    fn temp(&self) -> PlatformResult<PathBuf> {
        Err(err("paths"))
    }
    fn executable_dir(&self) -> PlatformResult<PathBuf> {
        Err(err("paths"))
    }
    fn os_name(&self) -> &'static str {
        std::env::consts::OS
    }
    fn os_arch(&self) -> &'static str {
        std::env::consts::ARCH
    }
}

pub struct UnsupportedFsPolicy;
impl FsPolicy for UnsupportedFsPolicy {
    fn create_dir_all(&self, _p: &Path) -> PlatformResult<()> {
        Err(err("fs"))
    }
    fn write_at(&self, _f: &std::fs::File, _buf: &[u8], _offset: u64) -> PlatformResult<()> {
        Err(err("fs"))
    }
    fn set_executable(&self, _p: &Path) -> PlatformResult<()> {
        Err(err("fs"))
    }
    fn make_link(&self, _src: &Path, _dst: &Path) -> PlatformResult<()> {
        Err(err("fs"))
    }
    fn ensure_game_dir_access(&self, _p: &Path) -> PlatformResult<()> {
        Err(err("fs_permissions"))
    }
}

pub struct UnsupportedJavaDiscovery;
impl JavaDiscovery for UnsupportedJavaDiscovery {
    fn exe_name(&self) -> &'static str {
        "java"
    }
    fn search_roots(&self) -> PlatformResult<Vec<PathBuf>> {
        Err(err("java_discovery"))
    }
    fn from_environment(&self) -> Vec<PathBuf> {
        Vec::new()
    }
    fn runtime_key(&self) -> PlatformResult<&'static str> {
        Err(err("java_discovery"))
    }
    fn run_probe(
        &self,
        _exe: &Path,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = anyhow::Result<JavaInstall>> + Send + 'static>,
    > {
        Box::pin(async { Err(anyhow::Error::new(err("java_discovery"))) })
    }
}

pub struct UnsupportedProcessRunner;
impl ProcessRunner for UnsupportedProcessRunner {
    fn run(
        &self,
        _plan: &LaunchPlan,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = PlatformResult<GameProcess>> + Send + 'static>,
    > {
        Box::pin(async { Err(err("process_launch")) })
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
        Box::pin(async { Err(err("process_launch")) })
    }
}

pub struct UnsupportedNotificationPort;
impl NotificationPort for UnsupportedNotificationPort {
    fn post_progress(&self, _title: &str, _percent: Option<u8>) -> PlatformResult<()> {
        Err(err("notification"))
    }
    fn clear(&self) -> PlatformResult<()> {
        Err(err("notification"))
    }
}

pub struct UnsupportedWindowEnvironment;
impl WindowEnvironment for UnsupportedWindowEnvironment {
    fn set_game_title(&self, _pid: u32, _title: &str) -> PlatformResult<TitleResult> {
        Err(err("window_environment"))
    }
    fn available_memory_mb(&self) -> Option<u64> {
        None
    }
    fn os_version(&self) -> String {
        std::env::consts::OS.to_string()
    }
    fn has_display(&self) -> bool {
        false
    }
}

pub struct UnsupportedShellPort;
impl ShellPort for UnsupportedShellPort {
    fn open_url(&self, _url: &str) -> PlatformResult<()> {
        Err(err("open_url"))
    }
    fn open_folder(&self, _path: &Path) -> PlatformResult<()> {
        Err(err("open_url"))
    }
    fn copy_to_clipboard(&self, _text: &str) -> PlatformResult<()> {
        Err(err("clipboard"))
    }
}

#[must_use]
pub fn platform() -> &'static dyn Platform {
    static P: UnsupportedPlatform = UnsupportedPlatform;
    &P
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_ports_are_typed_not_panics() {
        let p = platform();
        let e = p.paths().unwrap_err();
        assert_eq!(e.capability, "paths");
        assert_eq!(e.platform, "unsupported");
        assert_eq!(
            p.fs().ensure_game_dir_access(Path::new("/tmp")),
            Err(err("fs_permissions"))
        );
        assert_eq!(p.java().runtime_key(), Err(err("java_discovery")));
        assert_eq!(p.notifications().clear(), Err(err("notification")));
        assert_eq!(
            p.shell().open_url("https://example.com"),
            Err(err("open_url"))
        );
    }
}
