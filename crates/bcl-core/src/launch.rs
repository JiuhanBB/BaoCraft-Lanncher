//! 启动 Minecraft —— 对应 PCL 的 `ModLaunch.vb`（`McLaunchArgumentsJVM` /
//! `McLaunchArgumentsGame` / `McLaunchRun` / `McLaunchWait`）与 `ModWatcher.vb`。
//!
//! 拆成两步：
//! 1. [`build_plan`] 纯函数，把版本 JSON + 账号 + 设置拼成一条完整命令行；
//! 2. [`launch`] 真正拉起进程，并把 stdout/stderr 收进日志缓冲。

use crate::auth::AuthInfo;
use crate::instance::Instance;
use crate::meta::{self, VersionJson};
use crate::paths::PATHS;
use crate::util;
use anyhow::{Context, Result};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};

/// 一条可执行的启动计划。
#[derive(Debug, Clone)]
pub struct LaunchPlan {
    /// Java 可执行文件。
    pub java: PathBuf,
    /// 完整参数（不含可执行文件本身）。
    pub args: Vec<String>,
    /// 工作目录。
    pub cwd: PathBuf,
    /// 主类。
    pub main_class: String,
    /// 完整的 classpath。
    pub classpath: Vec<PathBuf>,
    /// natives 目录。
    pub natives_dir: PathBuf,
    /// 分配的内存（MB）。
    pub ram_mb: u32,
    /// 进程优先级（0 高 / 1 中 / 2 低）。
    pub priority: i32,
}

impl LaunchPlan {
    /// 导出为启动脚本（PCL `SaveBatch` /「导出启动脚本」）。
    ///
    /// Windows 生成 `.bat`，其它平台生成 `.sh`，并处理 working directory、
    /// classpath 中的空格与引号转义。
    pub fn to_script(&self) -> String {
        let cmd = self.to_command_line();
        let cwd = self.cwd.to_string_lossy();
        if cfg!(windows) {
            format!("@echo off\r\nchcp 65001 >nul\r\ncd /d \"{cwd}\"\r\n{cmd}\r\npause\r\n")
        } else {
            format!("#!/usr/bin/env bash\n# 由 BCL 生成\ncd \"{cwd}\" || exit 1\nexec {cmd}\n")
        }
    }

    /// 写脚本到文件（Unix 加可执行位）。
    pub fn save_script(&self, path: &std::path::Path) -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::fs::File::create(path)?;
        f.write_all(self.to_script().as_bytes())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut p = f.metadata()?.permissions();
            p.set_mode(p.mode() | 0o111);
            std::fs::set_permissions(path, p)?;
        }
        Ok(())
    }

    /// 便于粘贴到终端复现的命令行。
    pub fn to_command_line(&self) -> String {
        let mut s = String::new();
        s.push('"');
        s.push_str(&self.java.to_string_lossy());
        s.push('"');
        for arg in &self.args {
            s.push(' ');
            if arg.contains(' ') {
                s.push('"');
                s.push_str(arg);
                s.push('"');
            } else {
                s.push_str(arg);
            }
        }
        s
    }
}

/// GC 策略（对标 PCL 的 `LaunchAdvanceGC` 五档）。
///
/// PCL 会先**清除**用户/版本 JSON 里已有的 GC 参数，再按 Java 版本注入；
/// 生成编码相关的 `-D` 参数（对应 PCL `ModLaunch.vb` 的编码处理）。
///
/// * Java 19 起 `sun.stdout.encoding` 改名为 `stdout.encoding`；
/// * Java 18 起 `file.encoding` 默认 UTF-8 会让老 Mod 出错，PCL 用 `COMPAT`
///   让 JVM 回退到系统本地编码（中文 Windows 上是 GBK）。
pub fn encoding_args(java_major: i32) -> Vec<String> {
    let mut out = Vec::new();
    if java_major >= 18 {
        out.push("-Dfile.encoding=COMPAT".to_string());
    } else {
        out.push("-Dfile.encoding=UTF-8".to_string());
    }
    if java_major < 19 {
        out.push("-Dsun.stdout.encoding=UTF-8".to_string());
        out.push("-Dsun.stderr.encoding=UTF-8".to_string());
    } else {
        out.push("-Dstdout.encoding=UTF-8".to_string());
        out.push("-Dstderr.encoding=UTF-8".to_string());
    }
    out
}

/// 把一行原始字节解码成字符串：优先 UTF-8，失败则按 GB18030（兼容 GBK/GB2312）。
///
/// 游戏输出可能是 GBK（Java 18+ 的 `file.encoding=COMPAT` 在中文 Windows 上就是
/// GBK），直接用 `from_utf8_lossy` 会得到一大堆 `�`，甚至让 `lines()` 直接报错中断。
pub fn decode_line(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => {
            let (text, _, _) = encoding_rs::GB18030.decode(bytes);
            text.into_owned()
        }
    }
}

/// ZGC 需要 Java 15+，分代 ZGC 需要 Java 21+，Java 23+ 默认就是分代，
/// 所以老 Java 上会自动降级到调优 G1GC。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GcStrategy {
    /// 尽量用 ZGC
    Zgc,
    /// 尽量用分代 ZGC
    GenerationalZgc,
    /// 标准 G1GC（不附加调优参数）
    G1,
    /// 不指定任何 GC，完全交给 JVM / 用户自定义参数
    None,
    /// 调优 G1GC（PCL 默认）
    #[default]
    TunedG1,
}

impl GcStrategy {
    pub fn from_i64(v: i64) -> Self {
        match v {
            0 => GcStrategy::Zgc,
            1 => GcStrategy::GenerationalZgc,
            2 => GcStrategy::G1,
            3 => GcStrategy::None,
            _ => GcStrategy::TunedG1,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            GcStrategy::Zgc => "尽量 ZGC",
            GcStrategy::GenerationalZgc => "尽量分代 ZGC",
            GcStrategy::G1 => "标准 G1GC",
            GcStrategy::None => "不指定（自定义）",
            GcStrategy::TunedG1 => "调优 G1GC（推荐）",
        }
    }

    /// 按 Java 主版本降级后返回实际要注入的参数。
    pub fn args(self, java_major: i32) -> Vec<String> {
        let actual = match self {
            GcStrategy::Zgc | GcStrategy::GenerationalZgc if java_major < 15 => GcStrategy::TunedG1,
            GcStrategy::GenerationalZgc if java_major < 21 => GcStrategy::Zgc,
            other => other,
        };
        let s = |x: &str| x.to_string();
        match actual {
            GcStrategy::Zgc => vec![s("-XX:+UnlockExperimentalVMOptions"), s("-XX:+UseZGC")],
            GcStrategy::GenerationalZgc => vec![
                s("-XX:+UnlockExperimentalVMOptions"),
                s("-XX:+UseZGC"),
                s("-XX:+ZGenerational"),
            ],
            GcStrategy::G1 => vec![s("-XX:+UseG1GC")],
            GcStrategy::None => Vec::new(),
            GcStrategy::TunedG1 => [
                "-XX:+UnlockExperimentalVMOptions",
                "-XX:+UseG1GC",
                "-XX:-UseAdaptiveSizePolicy",
                "-XX:-OmitStackTraceInFastThrow",
                "-XX:G1NewSizePercent=20",
                "-XX:G1ReservePercent=20",
                "-XX:MaxGCPauseMillis=50",
                "-XX:G1HeapRegionSize=32M",
            ]
            .iter()
            .map(|x| x.to_string())
            .collect(),
        }
    }
}

impl GcStrategy {
    /// 过滤掉参数串里已有的 GC 相关选项（PCL 的"先清除旧 GC 参数"）。
    pub fn strip_existing(args: &[String]) -> Vec<String> {
        const PREFIXES: &[&str] = &[
            "-XX:+UseG1GC",
            "-XX:-UseG1GC",
            "-XX:+UseZGC",
            "-XX:-UseZGC",
            "-XX:+UseShenandoahGC",
            "-XX:+UseParallelGC",
            "-XX:+UseSerialGC",
            "-XX:+UseConcMarkSweepGC",
            "-XX:+ZGenerational",
            "-XX:-ZGenerational",
            "-XX:G1NewSizePercent",
            "-XX:G1ReservePercent",
            "-XX:G1HeapRegionSize",
            "-XX:MaxGCPauseMillis",
            "-XX:MaxPermSize",
            "-XX:MaxDirectMemorySize",
            "-XX:+UseAdaptiveSizePolicy",
            "-XX:-UseAdaptiveSizePolicy",
            "-XX:-OmitStackTraceInFastThrow",
            "-XX:+UnlockExperimentalVMOptions",
        ];
        args.iter()
            .filter(|a| !PREFIXES.iter().any(|p| a.starts_with(p)))
            .cloned()
            .collect()
    }
}

pub struct LaunchParams {
    /// 分配内存（MB）。
    pub ram_mb: u32,
    /// 窗口宽。
    pub window_width: u32,
    /// 窗口高。
    pub window_height: u32,
    /// 直接进入的服务器。
    pub server: Option<String>,
    /// 额外的 JVM 参数。
    pub extra_jvm: Vec<String>,
    /// 额外的游戏参数。
    pub extra_game: Vec<String>,
    /// GC 策略（默认调优 G1GC）。
    pub gc: GcStrategy,
    /// 实际使用的 Java 主版本（用于 ZGC 自动降级）。
    pub gc_java_major: i32,
    /// 自定义窗口标题。
    pub title: Option<String>,
    /// 全屏启动。
    pub fullscreen: bool,
    /// 最大化窗口。
    pub maximized: bool,
    /// 游戏主界面左下角自定义信息（PCL 的 LaunchArgumentInfo）。
    pub custom_info: Option<String>,
    /// 进程优先级（0 高 / 1 中 / 2 低），仅影响 spawn 时的 nice/优先级。
    pub priority: i32,
    /// 游戏数据目录（`--gameDir` / `${game_directory}`），由版本隔离决定。
    pub game_dir: Option<PathBuf>,
    /// 是否禁用 Java Launch Wrapper（A15）。
    pub disable_jlw: bool,
    /// 是否禁用 LWJGL Unsafe Agent（A15）。
    pub disable_lua: bool,
}

impl Default for LaunchParams {
    fn default() -> Self {
        LaunchParams {
            ram_mb: 2048,
            window_width: 854,
            window_height: 480,
            server: None,
            extra_jvm: Vec::new(),
            extra_game: Vec::new(),
            gc: GcStrategy::TunedG1,
            gc_java_major: 21,
            title: None,
            fullscreen: false,
            maximized: false,
            custom_info: None,
            priority: 1,
            game_dir: None,
            disable_jlw: false,
            disable_lua: false,
        }
    }
}

/// 路径分隔符。
fn classpath_separator() -> char {
    if cfg!(windows) {
        ';'
    } else {
        ':'
    }
}

/// 拼出 classpath（依赖库 + 客户端 jar）。
pub fn build_classpath(json: &VersionJson, instance: &Instance) -> Vec<PathBuf> {
    let mut cp: Vec<PathBuf> = Vec::new();

    for lib in &json.libraries {
        if !lib.allowed() {
            continue;
        }
        if let Some(art) = lib.artifact() {
            let path = PATHS.libraries().join(&art.path);
            if path.is_file() {
                cp.push(path);
            } else {
                log::warn!("依赖库缺失：{}", path.display());
            }
        }
    }

    let jar = instance.jar_path();
    if jar.is_file() {
        cp.push(jar);
    } else {
        log::warn!("客户端 jar 缺失：{}", jar.display());
    }

    cp
}

/// 构造启动计划。
pub fn build_plan(
    instance: &Instance,
    json: &VersionJson,
    java: &Path,
    auth: &AuthInfo,
    params: &LaunchParams,
) -> Result<LaunchPlan> {
    let main_class = json
        .main_class
        .clone()
        .context("版本 JSON 缺少 mainClass")?;

    let classpath = build_classpath(json, instance);
    if classpath.is_empty() {
        anyhow::bail!("classpath 为空，版本可能未安装完整");
    }

    let natives_dir = instance.dir.join("natives");
    let assets_index = json
        .asset_index
        .as_ref()
        .map(|a| a.id.clone())
        .or_else(|| json.assets.clone())
        .unwrap_or_else(|| "legacy".to_string());

    // 替换变量
    let subst = Substitution {
        auth_player_name: auth.name.clone(),
        auth_uuid: auth.uuid.clone(),
        auth_access_token: auth.access_token.clone(),
        auth_session: format!("token:{}", auth.access_token),
        user_type: auth.user_type.clone(),
        version_name: instance.id.clone(),
        version_type: json
            .version_type
            .clone()
            .unwrap_or_else(|| "release".to_string()),
        game_directory: params
            .game_dir
            .clone()
            .unwrap_or_else(|| instance.dir.clone())
            .to_string_lossy()
            .to_string(),
        assets_root: PATHS.assets().to_string_lossy().to_string(),
        game_assets: PATHS
            .assets()
            .join("virtual/legacy")
            .to_string_lossy()
            .to_string(),
        assets_index_name: assets_index,
        natives_directory: natives_dir.to_string_lossy().to_string(),
        library_directory: PATHS.libraries().to_string_lossy().to_string(),
        classpath: classpath
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join(&classpath_separator().to_string()),
        classpath_separator: classpath_separator().to_string(),
        launcher_name: crate::APP_NAME.to_string(),
        launcher_version: crate::VERSION.to_string(),
        user_properties: "{}".to_string(),
        resolution_width: params.window_width.to_string(),
        resolution_height: params.window_height.to_string(),
        auth_xuid: String::new(),
        clientid: String::new(),
    };

    // ---- JVM 参数 ----
    // 先按 PCL 的做法清掉用户/版本 JSON 里的旧 GC 参数，再按策略注入
    let extra_jvm = GcStrategy::strip_existing(&params.extra_jvm);
    let mut args: Vec<String> = Vec::new();
    args.push(format!("-Xmx{}M", params.ram_mb.max(512)));
    args.extend(params.gc.args(params.gc_java_major));

    args.push(format!(
        "-Djava.library.path={}",
        natives_dir.to_string_lossy()
    ));
    args.push(format!("-Dminecraft.launcher.brand={}", crate::APP_NAME));
    args.push(format!("-Dminecraft.launcher.version={}", crate::VERSION));
    // 编码参数（对应 PCL ModLaunch.vb:1374-1393）
    args.extend(encoding_args(params.gc_java_major));
    // PCL ModLaunch.vb:1373 —— Log4Shell (CVE-2021-44228) 防御
    args.push("-Dlog4j2.formatMsgNoLookups=true".to_string());

    // 版本 JSON 自带的 jvm 参数
    if let Some(arguments) = &json.arguments {
        for arg in meta::evaluate_arguments(&arguments.jvm) {
            args.push(subst.apply(&arg));
        }
    }

    // 用户自定义
    args.extend(extra_jvm.iter().cloned());

    // A15：JLW（Java Launch Wrapper）—— 修复 Java 18- 中文路径启动失败。
    // PCL 在用户已有自定义 javaagent 时会自动禁用 JLW，这里照搬。
    let has_custom_agent = extra_jvm.iter().any(|a| a.contains("-javaagent"));
    let use_jlw = !params.disable_jlw && !has_custom_agent;
    if use_jlw {
        args.push(format!("-Doolloo.jlw.tmpdir={}", PATHS.base.display()));
    }
    // A15：LUA（LWJGL Unsafe Agent）—— 仅当依赖里含 lwjgl 3.4.1 时才注入
    let has_lwjgl_341 = json
        .libraries
        .iter()
        .any(|l| l.name.starts_with("org.lwjgl:lwjgl:3.4.1"));
    if !params.disable_lua && has_lwjgl_341 {
        let jar = PATHS.appdata.join("Launch").join("LwjglUnsafeAgent.jar");
        if jar.is_file() {
            args.push(format!("-javaagent:{}", jar.display()));
        }
    }

    // classpath 必须放在 -cp 后面
    if !args.iter().any(|a| a == "-cp" || a == "-classpath") {
        args.push("-cp".to_string());
        args.push(subst.classpath.clone());
    }

    args.push(main_class.clone());

    // ---- 游戏参数 ----
    if let Some(arguments) = &json.arguments {
        for arg in meta::evaluate_arguments(&arguments.game) {
            let replaced = subst.apply(&arg);
            if !replaced.is_empty() {
                args.push(replaced);
            }
        }
    } else if let Some(legacy) = &json.minecraft_arguments {
        // 老版本：空格分隔的模板串
        for arg in legacy.split_whitespace() {
            let replaced = subst.apply(arg);
            if !replaced.is_empty() {
                args.push(replaced);
            }
        }
    }

    // 分辨率（老版本没有 arguments 时才需要手动补）
    if json.arguments.is_none() {
        args.push("--width".to_string());
        args.push(params.window_width.to_string());
        args.push("--height".to_string());
        args.push(params.window_height.to_string());
    }

    if let Some(title) = &params.title {
        if !title.trim().is_empty() {
            args.push("--title".to_string());
            args.push(title.clone());
        }
    }
    if params.fullscreen {
        args.push("--fullscreen".to_string());
    } else if params.maximized {
        // Minecraft 没有 --maximized，用屏幕分辨率近似
        args.push("--width".to_string());
        args.push("1920".to_string());
        args.push("--height".to_string());
        args.push("1080".to_string());
    }
    if let Some(info) = &params.custom_info {
        if !info.trim().is_empty() && !info.contains(['"', '\'']) {
            // 通过系统属性注入，模组/资源包可读取
            args.push(format!("-Dbcl.customInfo={}", info.trim()));
        }
    }

    if let Some(server) = &params.server {
        if !server.trim().is_empty() {
            let (host, port) = match server.split_once(':') {
                Some((h, p)) => (h.to_string(), p.to_string()),
                None => (server.clone(), "25565".to_string()),
            };
            args.push("--server".to_string());
            args.push(host);
            args.push("--port".to_string());
            args.push(port);
        }
    }

    args.extend(params.extra_game.iter().cloned());

    Ok(LaunchPlan {
        java: java.to_path_buf(),
        args,
        cwd: instance.dir.clone(),
        main_class,
        classpath,
        natives_dir,
        ram_mb: params.ram_mb,
        priority: params.priority,
    })
}

/// 执行一条自定义 shell 命令（对应 PCL 的「启动前 / 启动后执行命令」）。
pub async fn run_shell(command: &str, cwd: &Path) -> Result<()> {
    let command = command.trim();
    if command.is_empty() {
        return Ok(());
    }
    log::info!("执行自定义命令：{command}");

    #[cfg(windows)]
    let mut cmd = {
        let mut c = tokio::process::Command::new("cmd");
        c.args(["/C", command]);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = tokio::process::Command::new("sh");
        c.args(["-c", command]);
        c
    };

    let output = cmd
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
        .with_context(|| format!("执行命令失败：{command}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !stdout.trim().is_empty() {
        log::info!("命令输出：{}", stdout.trim());
    }
    if !output.status.success() {
        anyhow::bail!(
            "命令退出码 {}：{}",
            output.status.code().unwrap_or(-1),
            stderr.trim()
        );
    }
    Ok(())
}

/// G1GC 参数。
///
/// **顺序很重要**：`G1NewSizePercent` / `G1ReservePercent` 是实验参数，
/// 必须先 `-XX:+UnlockExperimentalVMOptions` 解锁，否则现代 JVM 直接
/// `Could not create the Java Virtual Machine`。PCL 在 `ModLaunch.vb` 里也是这么排的。
pub fn gc_args() -> Vec<String> {
    [
        "-XX:+UnlockExperimentalVMOptions",
        "-XX:+UseG1GC",
        "-XX:-UseAdaptiveSizePolicy",
        "-XX:-OmitStackTraceInFastThrow",
        "-XX:G1NewSizePercent=20",
        "-XX:G1ReservePercent=20",
        "-XX:MaxGCPauseMillis=50",
        "-XX:G1HeapRegionSize=32M",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// 变量替换表。
struct Substitution {
    auth_player_name: String,
    auth_uuid: String,
    auth_access_token: String,
    auth_session: String,
    user_type: String,
    version_name: String,
    version_type: String,
    game_directory: String,
    assets_root: String,
    game_assets: String,
    assets_index_name: String,
    natives_directory: String,
    library_directory: String,
    classpath: String,
    classpath_separator: String,
    launcher_name: String,
    launcher_version: String,
    user_properties: String,
    resolution_width: String,
    resolution_height: String,
    auth_xuid: String,
    clientid: String,
}

impl Substitution {
    fn apply(&self, arg: &str) -> String {
        let mut out = arg.to_string();
        let pairs: [(&str, &str); 22] = [
            ("${auth_player_name}", &self.auth_player_name),
            ("${auth_uuid}", &self.auth_uuid),
            ("${auth_access_token}", &self.auth_access_token),
            ("${auth_session}", &self.auth_session),
            ("${user_type}", &self.user_type),
            ("${version_name}", &self.version_name),
            ("${version_type}", &self.version_type),
            ("${game_directory}", &self.game_directory),
            ("${assets_root}", &self.assets_root),
            ("${game_assets}", &self.game_assets),
            ("${assets_index_name}", &self.assets_index_name),
            ("${natives_directory}", &self.natives_directory),
            ("${library_directory}", &self.library_directory),
            ("${classpath}", &self.classpath),
            ("${classpath_separator}", &self.classpath_separator),
            ("${launcher_name}", &self.launcher_name),
            ("${launcher_version}", &self.launcher_version),
            ("${user_properties}", &self.user_properties),
            ("${resolution_width}", &self.resolution_width),
            ("${resolution_height}", &self.resolution_height),
            ("${auth_xuid}", &self.auth_xuid),
            ("${clientid}", &self.clientid),
        ];
        for (key, value) in pairs {
            if out.contains(key) {
                out = out.replace(key, value);
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------
// 进程
// ---------------------------------------------------------------------------

/// 日志缓冲。
pub type LogBuffer = Arc<Mutex<VecDeque<String>>>;

/// 运行中的游戏进程。
pub struct GameProcess {
    pub child: tokio::process::Child,
    pub log: LogBuffer,
    pub started_at: std::time::Instant,
    pid: Option<u32>,
}

impl GameProcess {
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    pub fn elapsed(&self) -> std::time::Duration {
        self.started_at.elapsed()
    }

    /// 读取并清空日志。
    pub fn drain_log(&self) -> Vec<String> {
        let mut log = self.log.lock().unwrap();
        log.drain(..).collect()
    }

    /// 非阻塞地检查是否已退出。
    pub fn try_wait(&mut self) -> Result<Option<std::process::ExitStatus>> {
        Ok(self.child.try_wait()?)
    }

    /// 结束进程。
    pub async fn kill(&mut self) -> Result<()> {
        let _ = self.child.kill().await;
        Ok(())
    }
}

/// 启动游戏。
/// 设置子进程优先级（PCL `LaunchArgumentPriority` 的跨平台等价物）。
///
/// Windows 上直接用 `CREATE_HIGH_PRIORITY_CLASS` / `BELOW_NORMAL_PRIORITY_CLASS`，
/// Unix 上用 `nice`（只有降低优先级一定成功，提高需要 CAP_SYS_NICE，失败静默忽略）。
fn set_priority(cmd: &mut tokio::process::Command, priority: i32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const HIGH: u32 = 0x0000_0080;
        const BELOW_NORMAL: u32 = 0x0000_4000;
        let flag = match priority {
            0 => HIGH,
            2 => BELOW_NORMAL,
            _ => return,
        };
        cmd.creation_flags(flag);
    }
    #[cfg(unix)]
    {
        if priority == 2 {
            // SAFETY: pre_exec 在 fork 之后、exec 之前运行，只调用 async-signal-safe 的 nice(2)
            unsafe {
                cmd.pre_exec(|| {
                    libc_compat_nice(10);
                    Ok(())
                });
            }
        }
    }
    #[cfg(not(any(unix, windows)))]
    let _ = (cmd, priority);
    #[cfg(windows)]
    let _ = cmd;
}

#[cfg(unix)]
fn libc_compat_nice(inc: i32) {
    // 不引入 libc crate，直接走 /proc 无法改 nice；用 shell 无法在 exec 前生效。
    // 这里用 Rust 标准库没有的 nice(2)，通过 extern 声明调用。
    extern "C" {
        fn nice(inc: i32) -> i32;
    }
    // SAFETY: nice(2) 无参数校验风险，返回值忽略
    unsafe {
        nice(inc);
    }
}

pub async fn launch(plan: &LaunchPlan) -> Result<GameProcess> {
    util::create_dir_all(&plan.natives_dir)?;
    util::create_dir_all(&plan.cwd)?;

    log::info!("启动：{}", plan.to_command_line());

    let mut cmd = tokio::process::Command::new(&plan.java);
    cmd.args(&plan.args)
        .current_dir(&plan.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    set_priority(&mut cmd, plan.priority);
    let mut child = cmd
        .spawn()
        .with_context(|| format!("启动 Java 失败：{}", plan.java.display()))?;

    let pid = child.id();
    let log_buffer: LogBuffer = Arc::new(Mutex::new(VecDeque::with_capacity(512)));

    if let Some(stdout) = child.stdout.take() {
        spawn_reader(stdout, log_buffer.clone(), "stdout");
    }
    if let Some(stderr) = child.stderr.take() {
        spawn_reader(stderr, log_buffer.clone(), "stderr");
    }

    Ok(GameProcess {
        child,
        log: log_buffer,
        started_at: std::time::Instant::now(),
        pid,
    })
}

fn spawn_reader<R>(reader: R, buffer: LogBuffer, tag: &'static str)
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        use tokio::io::{AsyncBufReadExt, BufReader};
        let mut reader = BufReader::new(reader);
        let mut raw: Vec<u8> = Vec::new();
        loop {
            raw.clear();
            // 按字节读到换行，避免非法 UTF-8 让整条日志流中断
            match reader.read_until(b'\n', &mut raw).await {
                Ok(0) => break,
                Ok(_) => {}
                Err(e) => {
                    log::debug!("[{tag}] 读取日志失败：{e}");
                    break;
                }
            }
            while matches!(raw.last(), Some(b'\n') | Some(b'\r')) {
                raw.pop();
            }
            let line = decode_line(&raw);
            log::debug!("[{tag}] {line}");
            let mut buf = buffer.lock().unwrap();
            if buf.len() >= 2000 {
                buf.pop_front();
            }
            buf.push_back(line);
        }
    });
}

/// 判断进程输出里是否已经出现游戏窗口（粗粒度）。
pub fn looks_like_started(lines: &[String]) -> bool {
    lines.iter().any(|l| {
        l.contains("Setting user:")
            || l.contains("LWJGL Version")
            || l.contains("Backend library")
            || l.contains("OpenAL initialized")
            || l.contains("Created: ")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::{Instance, LoaderKind};

    #[test]
    fn substitution_replaces_known_variables() {
        let s = Substitution {
            auth_player_name: "Steve".into(),
            auth_uuid: "abc".into(),
            auth_access_token: "t".into(),
            auth_session: "s".into(),
            user_type: "legacy".into(),
            version_name: "1.20.1".into(),
            version_type: "release".into(),
            game_directory: "/g".into(),
            assets_root: "/a".into(),
            game_assets: "/av".into(),
            assets_index_name: "5".into(),
            natives_directory: "/n".into(),
            library_directory: "/l".into(),
            classpath: "/c".into(),
            classpath_separator: ":".into(),
            launcher_name: "BCL".into(),
            launcher_version: "0.1".into(),
            user_properties: "{}".into(),
            resolution_width: "854".into(),
            resolution_height: "480".into(),
            auth_xuid: String::new(),
            clientid: String::new(),
        };
        assert_eq!(s.apply("${auth_player_name}"), "Steve");
        assert_eq!(s.apply("--uuid ${auth_uuid}"), "--uuid abc");
        assert_eq!(s.apply("no-vars"), "no-vars");
    }

    #[tokio::test]
    async fn runs_shell_command() {
        let dir = std::env::temp_dir();
        // 用一个一定存在的命令
        let result = run_shell("echo bcl-test", &dir).await;
        assert!(result.is_ok());

        // 空命令直接返回
        assert!(run_shell("   ", &dir).await.is_ok());
    }

    #[test]
    fn log4j_defense_is_always_present() {
        let dir = std::env::temp_dir().join(format!("bcl-log4j-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("1.16.5.jar"), b"fake").unwrap();
        let inst = crate::instance::Instance::new("1.16.5", &dir);
        let json: crate::meta::VersionJson = serde_json::from_str(
            r#"{"id":"1.16.5","mainClass":"net.minecraft.client.main.Main",
                "minecraftArguments":"--username ${auth_player_name}"}"#,
        )
        .unwrap();
        let plan = build_plan(
            &inst,
            &json,
            &std::path::PathBuf::from("/opt/jdk/bin/java"),
            &crate::auth::offline("Steve"),
            &LaunchParams::default(),
        )
        .unwrap();
        assert!(plan
            .args
            .iter()
            .any(|a| a == "-Dlog4j2.formatMsgNoLookups=true"));
        assert!(plan.to_script().contains("#!/usr/bin/env bash") || cfg!(windows));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn window_flags_are_added_to_game_args() {
        let dir = std::env::temp_dir().join(format!("bcl-window-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("1.16.5.jar"), b"fake").unwrap();
        let inst = crate::instance::Instance::new("1.16.5", &dir);
        let json: crate::meta::VersionJson = serde_json::from_str(
            r#"{"id":"1.16.5","mainClass":"net.minecraft.client.main.Main",
                "libraries":[{"name":"org.lwjgl:lwjgl:3.3.1"}],
                "minecraftArguments":"--username ${auth_player_name}"}"#,
        )
        .unwrap();
        let auth = crate::auth::offline("Steve");
        let java = std::path::PathBuf::from("/opt/jdk/bin/java");
        let params = LaunchParams {
            fullscreen: true,
            title: Some("我的世界 {version}".into()),
            custom_info: Some("hello".into()),
            priority: 2,
            ..Default::default()
        };
        let plan = build_plan(&inst, &json, &java, &auth, &params).unwrap();
        assert!(plan.args.iter().any(|a| a == "--fullscreen"));
        assert!(plan.args.iter().any(|a| a == "--title"));
        assert!(plan.args.iter().any(|a| a.contains("bcl.customInfo")));
        assert_eq!(plan.priority, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn gc_strategy_downgrades_on_old_java() {
        // Java 8 上 ZGC 会直接让 JVM 起不来，必须降级到调优 G1
        let args = GcStrategy::Zgc.args(8);
        assert!(args.iter().any(|a| a == "-XX:+UseG1GC"));
        assert!(!args.iter().any(|a| a == "-XX:+UseZGC"));
        // Java 21 才允许分代 ZGC
        let args = GcStrategy::GenerationalZgc.args(17);
        assert!(args.iter().any(|a| a == "-XX:+UseZGC"));
        assert!(!args.iter().any(|a| a == "-XX:+ZGenerational"));
        let args = GcStrategy::GenerationalZgc.args(21);
        assert!(args.iter().any(|a| a == "-XX:+ZGenerational"));
    }

    #[test]
    fn gc_strategy_strips_conflicting_user_args() {
        let args: Vec<String> = [
            "-XX:+UseZGC",
            "-XX:G1HeapRegionSize=16M",
            "-Xmx4096M",
            "-Dfile.encoding=UTF-8",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let clean = GcStrategy::strip_existing(&args);
        assert_eq!(clean, vec!["-Xmx4096M", "-Dfile.encoding=UTF-8"]);
        assert!(GcStrategy::None.args(21).is_empty());
    }

    #[test]
    fn gc_strategy_round_trips_from_setting() {
        for v in 0..=4 {
            assert!(!GcStrategy::from_i64(v).label().is_empty());
        }
        assert_eq!(GcStrategy::from_i64(99), GcStrategy::TunedG1);
    }

    #[test]
    fn gc_args_unlock_experimental_first() {
        let args = gc_args();
        let unlock = args
            .iter()
            .position(|a| a == "-XX:+UnlockExperimentalVMOptions")
            .expect("必须包含解锁参数");
        let experimental = args
            .iter()
            .position(|a| a.contains("G1NewSizePercent"))
            .expect("必须包含 G1NewSizePercent");
        assert!(
            unlock < experimental,
            "解锁参数必须在实验参数之前，否则 JVM 起不来"
        );
        assert_eq!(unlock, 0, "解锁参数应当排在最前");
    }

    #[test]
    fn classpath_separator_matches_platform() {
        if cfg!(windows) {
            assert_eq!(classpath_separator(), ';');
        } else {
            assert_eq!(classpath_separator(), ':');
        }
    }

    #[test]
    fn plan_requires_main_class() {
        let json = VersionJson {
            main_class: None,
            ..Default::default()
        };
        let instance = Instance::new("x", Path::new("/tmp/nonexistent-bcl"));
        let mut i = instance;
        i.loader = LoaderKind::Vanilla;
        let auth = crate::auth::offline("Steve");
        let err = build_plan(
            &i,
            &json,
            Path::new("/usr/bin/java"),
            &auth,
            &LaunchParams::default(),
        );
        assert!(err.is_err());
    }
    #[test]
    fn encoding_args_switch_names_by_java_version() {
        // Java 8：file.encoding=UTF-8，用 sun.* 名字
        let a8 = encoding_args(8);
        assert!(a8.contains(&"-Dfile.encoding=UTF-8".to_string()));
        assert!(a8.contains(&"-Dsun.stdout.encoding=UTF-8".to_string()));
        assert!(a8.contains(&"-Dsun.stderr.encoding=UTF-8".to_string()));
        // Java 21：file.encoding=COMPAT，用新名字
        let a21 = encoding_args(21);
        assert!(a21.contains(&"-Dfile.encoding=COMPAT".to_string()));
        assert!(a21.contains(&"-Dstdout.encoding=UTF-8".to_string()));
        assert!(a21.contains(&"-Dstderr.encoding=UTF-8".to_string()));
        assert!(!a21.iter().any(|a| a.starts_with("-Dsun.")));
        // Java 18 是分界点
        assert!(encoding_args(18).contains(&"-Dfile.encoding=COMPAT".to_string()));
        assert!(encoding_args(17).contains(&"-Dfile.encoding=UTF-8".to_string()));
    }

    #[test]
    fn decode_line_handles_utf8_and_gbk() {
        assert_eq!(decode_line("hello".as_bytes()), "hello");
        assert_eq!(decode_line("中文".as_bytes()), "中文");
        // GBK 编码的「中文」= D6 D0 CE C4
        let gbk = [0xD6u8, 0xD0, 0xCE, 0xC4];
        assert_eq!(decode_line(&gbk), "中文");
        // 非法字节不 panic，得到替换字符或可读文本
        let bad = [0xFFu8, 0xFE, 0x00];
        let _ = decode_line(&bad);
    }
}
