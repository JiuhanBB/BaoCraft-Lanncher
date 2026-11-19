//! 桌面平台实现（Windows / Linux / macOS）—— 包裹现有 OS 相关代码。
//!
//! 这里不复制业务逻辑：所有方法转发到已有的公开函数，确保重命名阶段行为不变。
//! 新的调用点应通过 [`super::platform()`] 使用这些端口；
//! `TODO(v2)`: 旧业务模块中的直接 OS 调用将在后续阶段逐个切换到端口。

use super::*;
use std::path::Path;

/// 桌面平台能力表。
pub static CAPABILITIES: PlatformCapabilities = PlatformCapabilities {
    paths: Support::Full,
    fs: Support::Full,
    java_discovery: Support::Full,
    process_launch: Support::Full,
    // 通知端口在桌面端尚未实现（保留 typed Unsupported 语义）。
    notifications: Support::Unsupported,
    window_title: {
        #[cfg(target_os = "windows")]
        {
            Support::Full
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            Support::Partial("X11 only; Wayland 无桌面端口")
        }
        #[cfg(target_os = "macos")]
        {
            Support::Unsupported
        }
    },
    shell_open: Support::Full,
    loopback_server: Support::Full,
};

/// 桌面聚合端口（零大小）。
pub struct DesktopPlatform;

impl Platform for DesktopPlatform {
    fn id(&self) -> PlatformId {
        #[cfg(target_os = "windows")]
        {
            PlatformId::Windows
        }
        #[cfg(target_os = "linux")]
        {
            PlatformId::Linux
        }
        #[cfg(target_os = "macos")]
        {
            PlatformId::Macos
        }
    }

    fn capabilities(&self) -> &'static PlatformCapabilities {
        &CAPABILITIES
    }

    fn paths(&self) -> PlatformResult<Paths> {
        // PATHS 是进程级 Lazy；克隆布局而不是重新探测，保证与现有行为一致。
        Ok(crate::paths::PATHS.clone())
    }

    fn fs(&self) -> &dyn FsPolicy {
        &DesktopFsPolicy
    }

    fn java(&self) -> &dyn JavaDiscovery {
        &DesktopJavaDiscovery
    }

    fn process(&self) -> &dyn ProcessRunner {
        &DesktopProcessRunner
    }

    fn notifications(&self) -> &dyn NotificationPort {
        &DesktopNotificationPort
    }

    fn window(&self) -> &dyn WindowEnvironment {
        &DesktopWindowEnvironment
    }

    fn shell(&self) -> &dyn ShellPort {
        &DesktopShellPort
    }
}

/// 桌面路径策略。
pub struct DesktopPathPolicy;

impl PathPolicy for DesktopPathPolicy {
    fn app_data(&self) -> PlatformResult<PathBuf> {
        Ok(crate::paths::PATHS.appdata.clone())
    }
    fn cache(&self) -> PlatformResult<PathBuf> {
        Ok(crate::paths::PATHS.temp.clone())
    }
    fn temp(&self) -> PlatformResult<PathBuf> {
        Ok(std::env::temp_dir().join(crate::paths::APP_NAME))
    }
    fn executable_dir(&self) -> PlatformResult<PathBuf> {
        Ok(crate::paths::PATHS.base.clone())
    }
    fn os_name(&self) -> &'static str {
        // 与旧 paths::os_name 完全一致；直接读 consts 避免与业务函数相互递归。
        if cfg!(target_os = "windows") {
            "windows"
        } else if cfg!(target_os = "macos") {
            "osx"
        } else {
            "linux"
        }
    }
    fn os_arch(&self) -> &'static str {
        match std::env::consts::ARCH {
            "x86_64" => "x86_64",
            "x86" => "x86",
            "aarch64" => "arm64",
            "arm" => "arm32",
            other => other,
        }
    }
}

/// 桌面 FS 策略（包裹 existing `util` / `download` / `jre` 的 OS 分支）。
pub struct DesktopFsPolicy;

impl FsPolicy for DesktopFsPolicy {
    fn create_dir_all(&self, p: &Path) -> PlatformResult<()> {
        crate::util::create_dir_all(p)
            .map_err(|_| Unsupported::new("fs", Self::platform_str(), "create_dir_all 失败"))
    }
    fn write_at(&self, f: &std::fs::File, buf: &[u8], offset: u64) -> PlatformResult<()> {
        crate::download::write_at(f, buf, offset)
            .map_err(|_| Unsupported::new("fs", Self::platform_str(), "定位写入失败"))
    }
    fn set_executable(&self, p: &Path) -> PlatformResult<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let meta = std::fs::metadata(p)
                .map_err(|_| Unsupported::new("fs", Self::platform_str(), "读取文件元数据失败"))?;
            let mut perm = meta.permissions();
            perm.set_mode(perm.mode() | 0o111);
            std::fs::set_permissions(p, perm)
                .map_err(|_| Unsupported::new("fs", Self::platform_str(), "设置可执行位失败"))
        }
        #[cfg(not(unix))]
        {
            let _ = p; // Windows 无可执行位概念，no-op
            Ok(())
        }
    }
    fn make_link(&self, src: &Path, dst: &Path) -> PlatformResult<()> {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(src, dst)
                .map_err(|_| Unsupported::new("fs", Self::platform_str(), "创建符号链接失败"))
        }
        #[cfg(windows)]
        {
            std::fs::copy(src, dst)
                .map(|_| ())
                .map_err(|_| Unsupported::new("fs", Self::platform_str(), "复制文件失败"))
        }
    }
    fn ensure_game_dir_access(&self, p: &Path) -> PlatformResult<()> {
        // 桌面端游戏目录就是普通文件系统路径，create_dir_all 即可确保可写。
        self.create_dir_all(p)
    }
}

impl DesktopFsPolicy {
    fn platform_str() -> &'static str {
        #[cfg(target_os = "windows")]
        {
            "windows"
        }
        #[cfg(target_os = "linux")]
        {
            "linux"
        }
        #[cfg(target_os = "macos")]
        {
            "macos"
        }
    }
}

/// 桌面 Java 发现策略。
pub struct DesktopJavaDiscovery;

impl JavaDiscovery for DesktopJavaDiscovery {
    fn exe_name(&self) -> &'static str {
        if cfg!(windows) {
            "java.exe"
        } else {
            "java"
        }
    }
    fn search_roots(&self) -> PlatformResult<Vec<PathBuf>> {
        Ok(crate::java::search_roots_impl())
    }
    fn from_environment(&self) -> Vec<PathBuf> {
        crate::java::from_environment()
    }
    fn runtime_key(&self) -> PlatformResult<&'static str> {
        Ok(crate::jre::platform_key())
    }
    fn run_probe(
        &self,
        exe: &Path,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = anyhow::Result<JavaInstall>> + Send + 'static>,
    > {
        let exe = exe.to_path_buf();
        Box::pin(async move { crate::java::probe(&exe).await })
    }
}

/// 桌面进程启动策略。
pub struct DesktopProcessRunner;

impl ProcessRunner for DesktopProcessRunner {
    fn run(
        &self,
        plan: &LaunchPlan,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = PlatformResult<GameProcess>> + Send + 'static>,
    > {
        let plan = plan.clone();
        Box::pin(async move {
            crate::launch::launch(&plan)
                .await
                .map_err(|e| Unsupported::new("process_launch", Self::platform_str(), leak_err(e)))
        })
    }
    fn supports_priority(&self) -> bool {
        true
    }
    fn script_kind(&self) -> ScriptKind {
        if cfg!(windows) {
            ScriptKind::Bat
        } else {
            ScriptKind::Sh
        }
    }
    fn quote_arg(&self, arg: &str) -> String {
        crate::launch::quote_arg_impl(arg)
    }
    fn run_shell(
        &self,
        command: &str,
        cwd: &Path,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = PlatformResult<()>> + Send + 'static>>
    {
        let command = command.to_string();
        let cwd = cwd.to_path_buf();
        Box::pin(async move {
            let status = tokio::process::Command::new(if cfg!(windows) { "cmd" } else { "sh" })
                .args(if cfg!(windows) { ["/C"] } else { ["-c"] })
                .arg(&command)
                .current_dir(&cwd)
                .status()
                .await
                .map_err(|_| {
                    Unsupported::new("process_launch", Self::platform_str(), "执行 shell 失败")
                })?;
            if status.success() {
                Ok(())
            } else {
                Err(Unsupported::new(
                    "process_launch",
                    Self::platform_str(),
                    "shell 命令失败",
                ))
            }
        })
    }
}

impl DesktopProcessRunner {
    fn platform_str() -> &'static str {
        #[cfg(target_os = "windows")]
        {
            "windows"
        }
        #[cfg(target_os = "linux")]
        {
            "linux"
        }
        #[cfg(target_os = "macos")]
        {
            "macos"
        }
    }
}

/// 把 `anyhow::Error` 转成静态字符串（Unsupported 只接受静态文本）。
fn leak_err(e: anyhow::Error) -> &'static str {
    let _ = e;
    "启动失败"
}

/// 桌面通知端口：桌面端尚无原生通知实现。
pub struct DesktopNotificationPort;

impl NotificationPort for DesktopNotificationPort {
    fn post_progress(&self, _title: &str, _percent: Option<u8>) -> PlatformResult<()> {
        // TODO(v2): 桌面通知尚未接入；保留 typed Unsupported，行为和旧版一致（无通知）。
        Err(Unsupported::new(
            "notification",
            Self::platform_str(),
            "桌面通知尚未接入",
        ))
    }
    fn clear(&self) -> PlatformResult<()> {
        Err(Unsupported::new(
            "notification",
            Self::platform_str(),
            "桌面通知尚未接入",
        ))
    }
}

impl DesktopNotificationPort {
    fn platform_str() -> &'static str {
        #[cfg(target_os = "windows")]
        {
            "windows"
        }
        #[cfg(target_os = "linux")]
        {
            "linux"
        }
        #[cfg(target_os = "macos")]
        {
            "macos"
        }
    }
}

/// 桌面窗口环境端口。
pub struct DesktopWindowEnvironment;

impl WindowEnvironment for DesktopWindowEnvironment {
    fn set_game_title(&self, pid: u32, title: &str) -> PlatformResult<TitleResult> {
        Ok(crate::window_title::set_window_title(pid, title))
    }
    fn available_memory_mb(&self) -> Option<u64> {
        Some(crate::memory::available_mb())
    }
    fn os_version(&self) -> String {
        crate::meta::os_version_string()
    }
    fn has_display(&self) -> bool {
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            std::env::var("DISPLAY").is_ok() || std::env::var("WAYLAND_DISPLAY").is_ok()
        }
        #[cfg(not(all(unix, not(target_os = "macos"))))]
        {
            true
        }
    }
}

/// 桌面 Shell 端口。
pub struct DesktopShellPort;

impl ShellPort for DesktopShellPort {
    fn open_url(&self, url: &str) -> PlatformResult<()> {
        crate::util::open_url(url)
            .map_err(|_| Unsupported::new("open_url", Self::platform_str(), "打开 URL 失败"))
    }
    fn open_folder(&self, path: &Path) -> PlatformResult<()> {
        crate::util::open_folder(path)
            .map_err(|_| Unsupported::new("open_url", Self::platform_str(), "打开目录失败"))
    }
    fn copy_to_clipboard(&self, text: &str) -> PlatformResult<()> {
        // 旧函数失败时只记日志（返回 ()），端口保留相同尽力而为语义。
        crate::util::copy_to_clipboard(text);
        Ok(())
    }
}

impl DesktopShellPort {
    fn platform_str() -> &'static str {
        #[cfg(target_os = "windows")]
        {
            "windows"
        }
        #[cfg(target_os = "linux")]
        {
            "linux"
        }
        #[cfg(target_os = "macos")]
        {
            "macos"
        }
    }
}

#[must_use]
pub fn platform() -> &'static dyn Platform {
    static P: DesktopPlatform = DesktopPlatform;
    &P
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_capabilities_are_declared() {
        let caps = platform().capabilities();
        assert_eq!(caps.paths, Support::Full);
        assert_eq!(caps.java_discovery, Support::Full);
    }

    #[test]
    fn desktop_ports_are_wired_to_existing_behavior() {
        let p = platform();
        assert_eq!(p.java().exe_name(), crate::java::java_exe_name());
        assert_eq!(p.java().runtime_key().unwrap(), crate::jre::platform_key());
        assert_eq!(p.shell().copy_to_clipboard("x"), Ok(()));
    }
}
