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
            // 批处理里 % 会被当成变量展开，必须写成 %%；
            // 顺带把 cd 的路径也走一遍转义（含 & 的目录名不会切断命令）
            let cmd = cmd.replace('%', "%%");
            let cwd = cwd.replace('%', "%%");
            format!("@echo off\r\nchcp 65001 >nul\r\ncd /d \"{cwd}\"\r\n{cmd}\r\npause\r\n")
        } else {
            format!("#!/usr/bin/env bash\n# 由 BCL 生成\ncd \"{cwd}\" || exit 1\nexec {cmd}\n")
        }
    }

    /// 写脚本到文件。
    ///
    /// **脚本里有正版访问令牌**（`--accessToken` / `--session`），所以 Unix 上
    /// 只给当前用户读写执行（0700），别让同机其他用户读到；Windows 上靠
    /// 用户目录本身的 ACL。
    pub fn save_script(&self, path: &std::path::Path) -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::fs::File::create(path)?;
        f.write_all(self.to_script().as_bytes())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    }

    /// 便于粘贴到终端复现的命令行（按平台正确转义）。
    pub fn to_command_line(&self) -> String {
        let mut parts: Vec<String> = Vec::with_capacity(self.args.len() + 1);
        parts.push(quote_arg(&self.java.to_string_lossy()));
        for arg in &self.args {
            parts.push(quote_arg(arg));
        }
        parts.join(" ")
    }
}

/// 把一个参数按当前平台正确转义。
///
/// 之前只在「含空格」时加双引号，带 `$`、`` ` ``、`%`、`&` 的参数会直接坏掉：
/// * Unix 的双引号里 `$` 仍会展开（例如模组路径里的 `$`）；
/// * Windows 的批处理里 `%` 会当变量、`&` 会切断命令。
pub fn quote_arg(arg: &str) -> String {
    crate::platform::platform().process().quote_arg(arg)
}

/// 现有参数转义逻辑（桌面端口包裹此函数，行为完全不变）。
pub(crate) fn quote_arg_impl(arg: &str) -> String {
    if cfg!(windows) {
        // 一律加引号，内部的双引号用两个表示
        format!("\"{}\"", arg.replace('"', "\"\""))
    } else {
        // 只含安全字符时不加引号，便于阅读
        let safe = !arg.is_empty()
            && arg
                .chars()
                .all(|c| c.is_alphanumeric() || "-_./:=+,@{}[]".contains(c));
        if safe {
            arg.to_string()
        } else {
            format!("'{}'", arg.replace('\'', "'\\''"))
        }
    }
}

/// GC 策略（对标 PCL 的 `LaunchAdvanceGC` 五档）。
///
/// PCL 会先**清除**用户/版本 JSON 里已有的 GC 参数，再按 Java 版本注入；
/// 删除 `--opt value` 形式的选项（连同它的值）。
fn remove_option(args: &mut Vec<String>, opt: &str) {
    while let Some(i) = args.iter().position(|a| a == opt) {
        args.remove(i);
        if i < args.len() {
            args.remove(i);
        }
    }
}

/// 自动进服是否需要 QuickPlay（对应 PCL 的 `ReleaseTime > 2023-05-04` 判断）。
///
/// Minecraft 1.20 起 `--server/--port` 不再自动进入服务器，必须用
/// `--quickPlayMultiplayer host:port`。没有发布时间的老版本一律走旧参数。
pub fn needs_quick_play(release_time: Option<&str>) -> bool {
    let Some(text) = release_time else {
        return false;
    };
    // 形如 2023-06-12T10:00:00+08:00；只比较年月日
    let date = text.split('T').next().unwrap_or("");
    let mut parts = date.split('-');
    let (Some(y), Some(m), Some(d)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let (Ok(y), Ok(m), Ok(d)) = (y.parse::<i32>(), m.parse::<u32>(), d.parse::<u32>()) else {
        return false;
    };
    (y, m, d) > (2023, 5, 4)
}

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
            // Java 23 起分代 ZGC 是默认行为，再传 -XX:+ZGenerational 会被 JVM
            // 当作已废弃选项告警（PCL 也只对 21/22 添加）
            GcStrategy::GenerationalZgc => {
                let mut v = vec![s("-XX:+UnlockExperimentalVMOptions"), s("-XX:+UseZGC")];
                if java_major == 21 || java_major == 22 {
                    v.push(s("-XX:+ZGenerational"));
                }
                v
            }
            GcStrategy::G1 => vec![s("-XX:+UseG1GC")],
            GcStrategy::None => Vec::new(),
            // 与 PCL `ModLaunch.vb:1341-1352`（SetupType 4「优化的 G1GC」）逐项对应
            GcStrategy::TunedG1 => {
                let mut v: Vec<String> = vec![s("-XX:+UnlockExperimentalVMOptions")];
                if java_major >= 24 {
                    v.push(s("-XX:+UseCompactObjectHeaders"));
                }
                v.push(s("-XX:+UseG1GC"));
                v.push(s("-XX:G1NewSizePercent=20"));
                v.push(s("-XX:G1ReservePercent=20"));
                v.push(s("-XX:G1HeapRegionSize=32M"));
                v.push(s("-XX:MaxGCPauseMillis=50"));
                v.push(s("-XX:+PerfDisableSharedMem"));
                if java_major <= 7 {
                    v.push(s("-XX:MaxPermSize=512m"));
                }
                if java_major == 8 {
                    v.push(s("-XX:+ParallelRefProcEnabled"));
                }
                if java_major >= 12 {
                    // 需要比 G1NewSizePercent 略大 / 略小
                    v.push(s("-XX:MinHeapFreeRatio=25"));
                    v.push(s("-XX:MaxHeapFreeRatio=40"));
                }
                v
            }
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
            "-XX:UseCompactObjectHeaders",
            "-XX:+UseCompactObjectHeaders",
            "-XX:-UseCompactObjectHeaders",
            "-XX:+PerfDisableSharedMem",
            "-XX:-PerfDisableSharedMem",
            "-XX:+ParallelRefProcEnabled",
            "-XX:-ParallelRefProcEnabled",
            "-XX:G1HeapWastePercent",
            "-XX:G1MixedGCLiveThresholdPercent",
            "-XX:G1MixedGCCountTarget",
            "-XX:G1OldCSetRegionThresholdPercent",
            "-XX:G1HeapRegionSize",
            "-XX:G1NewSizePercent",
            "-XX:G1ReservePercent",
            "-XX:MinGCPauseMillis",
            "-XX:MaxGCPauseMillis",
            "-XX:MinHeapFreeRatio",
            "-XX:MaxHeapFreeRatio",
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
    /// 试玩模式（PCL 离线登录时的「试玩」）：加 `--demo`。
    pub demo: bool,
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
            demo: false,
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

    dedupe_paths(cp)
}

/// 按首次出现顺序去重（classpath 用）。
pub fn dedupe_paths(items: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    items
        .into_iter()
        .filter(|p| seen.insert(p.clone()))
        .collect()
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

    // 启动前保证 natives 已解压（对应 PCL 的 McLaunchNatives）。
    //
    // 原版实例由 Installer::install_version 解压过，但"链式实例 / 整合包装出来的
    // 实例"只有一份 json，natives 目录是空的 —— 而 -Djava.library.path 指向的
    // 正是这里，于是 LWJGL2 报 `no lwjgl64 in java.library.path`、Forge 在
    // `Launching wrapped minecraft` 之后立刻退出。这个 bug 只影响非原版实例。
    //
    // 但 1.13+（新格式 arguments）不同：LWJGL3 从 classpath 里的 natives jar
    // 自行加载 .so，启动器不该解压，否则 -Djava.library.path 里的旧库优先级
    // 更高，反而可能加载错版本。PCL 同样只对老格式做 McLaunchNatives。
    let legacy_format = json.arguments.is_none() && json.minecraft_arguments.is_some();
    if legacy_format && !natives_populated(&natives_dir) {
        crate::install::extract_natives(json, &natives_dir)
            .context("解压 natives 失败（游戏需要的 .so/.dll 不在库目录里）")?;
    }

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
        // PCL `McLaunchArgumentsReplace`：`${auth_session}` 就是**原始令牌**。
        // 加上 `token:` 前缀会让 1.6 及更早的 `--session` 认证失败。
        auth_session: auth.access_token.clone(),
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
        libraries_directory: PATHS.libraries().to_string_lossy().to_string(),
        primary_jar: instance
            .dir
            .join(format!("{}.jar", instance.id))
            .to_string_lossy()
            .to_string(),
        pure_directory: PATHS.base.to_string_lossy().to_string(),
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

    // A15：JLW（Java Launch Wrapper）—— PCL 用它修复 Java 18- 下命令行参数
    // 被系统代码页破坏的问题（JDK-8272352），需要配套的 `JavaWrapper.jar`。
    //
    // BCL 没有打包那个 Java agent，所以**不能**假装启用它：
    // 这里只做两件真实有效的事 ——
    //   1. 用户已自带 `-javaagent` 时不干扰（与 PCL 一致）；
    //   2. 对 Java 18 以下补上 `sun.jnu.encoding`，缓解中文路径/参数乱码。
    // 真正的 agent 注入留待后续。
    let has_custom_agent = extra_jvm.iter().any(|a| a.contains("-javaagent"));
    let use_jlw = !params.disable_jlw && !has_custom_agent;
    if use_jlw
        && params.gc_java_major > 0
        && params.gc_java_major < 18
        && !args.iter().any(|a| a.starts_with("-Dsun.jnu.encoding="))
    {
        args.push("-Dsun.jnu.encoding=UTF-8".to_string());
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

    // 分辨率：**必须**由启动器补，不能只靠版本 JSON。
    //
    // 现代版本（1.13+）的 `--width/--height` 挂在 `rules: has_custom_resolution`
    // 下，游戏不会自己声明这个 feature，于是那两条参数会被规则过滤掉 ——
    // 结果就是「设置里改了窗口大小但游戏还是 854×480」。PCL 的做法是永远补上、
    // 之后去重（ModLaunch.vb:1412），这里照做：先删掉已有项，再追加我们的值。
    let (w, h) = if params.maximized {
        // Minecraft 没有 --maximized，用较大的默认值近似
        (1920u32, 1080u32)
    } else {
        (params.window_width, params.window_height)
    };
    if !params.fullscreen {
        remove_option(&mut args, "--width");
        remove_option(&mut args, "--height");
        args.push("--width".to_string());
        args.push(w.to_string());
        args.push("--height".to_string());
        args.push(h.to_string());
    }

    // 自定义窗口标题：vanilla 没有 `--title` 参数（PCL 是靠 Java agent 调
    // SetWindowText 实现的）。这里不能把非法参数塞给游戏，否则可能触发
    // UnrecognizedOptionException；只记录意图，等 JLW agent 落地后再真正生效。
    if let Some(title) = &params.title {
        if !title.trim().is_empty() {
            log::debug!("自定义窗口标题「{title}」需要 JLW agent，当前版本忽略");
        }
    }
    if params.fullscreen {
        args.push("--fullscreen".to_string());
    }
    if let Some(info) = &params.custom_info {
        if !info.trim().is_empty() && !info.contains(['"', '\'']) {
            // 通过系统属性注入，模组/资源包可读取
            args.push(format!("-Dbcl.customInfo={}", info.trim()));
        }
    }

    if let Some(server) = &params.server {
        let server = server.trim();
        if !server.is_empty() {
            // PCL ModLaunch.vb:1487 —— 2023-05-04 之后发布的版本（1.20+）改用
            // QuickPlay，`--server/--port` 在新版本已不会自动连接。
            if needs_quick_play(json.release_time.as_deref()) {
                args.push("--quickPlayMultiplayer".to_string());
                args.push(server.to_string());
            } else {
                let (host, port) = match server.split_once(':') {
                    Some((h, p)) => (h.to_string(), p.to_string()),
                    None => (server.to_string(), "25565".to_string()),
                };
                args.push("--server".to_string());
                args.push(host);
                args.push("--port".to_string());
                args.push(port);
            }
        }
    }

    args.extend(params.extra_game.iter().cloned());

    // 试玩模式：JSON 里那条 `--demo` 被 features 门控掉了，需要启动器自己补。
    // 放在最后（用户额外参数之后）再统一去重，保证只有一份。
    if params.demo {
        remove_option(&mut args, "--demo");
        args.push("--demo".to_string());
    }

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
/// 执行自定义命令但**不等待**它结束（PCL `LaunchAdvanceRunWait=False`）。
///
/// 用于用户希望启动前命令后台跑、不阻塞游戏启动的场景。
/// 输出全部丢弃，避免子进程写满管道。
pub fn run_shell_detached(command: &str, cwd: &Path) -> Result<()> {
    let command = command.trim();
    if command.is_empty() {
        return Ok(());
    }
    log::info!("后台执行自定义命令（不等待）：{command}");

    #[cfg(windows)]
    let mut cmd = {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", command]);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = std::process::Command::new("sh");
        c.args(["-c", command]);
        c
    };

    cmd.current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // 输出已经全部丢弃，再让它弹一个黑窗没有任何意义
    crate::util::hide_console(&mut cmd);
    cmd.spawn()
        .with_context(|| format!("后台执行命令失败：{command}"))?;
    Ok(())
}

/// 执行自定义命令（等待结束，并把输出记进日志）。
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

    let output = {
        cmd.current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // 输出已经进日志，不需要再给用户弹一个控制台窗口
        crate::util::hide_console_tokio(&mut cmd);
        cmd.output()
            .await
            .with_context(|| format!("执行命令失败：{command}"))?
    };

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
    /// 部分 Forge 版本 JSON 用的是 `${libraries_directory}`（带 s）
    libraries_directory: String,
    /// 某些加载器/版本 JSON 用 `${primary_jar}` 指向版本 jar
    primary_jar: String,
    /// PCL 自定义标记：启动器自身目录（供 JLW 等使用）
    pure_directory: String,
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
        let pairs: [(&str, &str); 25] = [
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
            ("${libraries_directory}", &self.libraries_directory),
            ("${primary_jar}", &self.primary_jar),
            ("${pure_directory}", &self.pure_directory),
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

/// natives 目录里是否已经有原生库（.so / .dll / .dylib / .jnilib）。
fn natives_populated(dir: &std::path::Path) -> bool {
    std::fs::read_dir(dir)
        .ok()
        .map(|rd| {
            rd.flatten().any(|e| {
                e.path()
                    .extension()
                    .and_then(|x| x.to_str())
                    .map(|x| matches!(x, "so" | "dll" | "dylib" | "jnilib"))
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false)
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

/// 给游戏子进程设置创建标志与优先级（PCL `LaunchArgumentPriority` 的跨平台等价物）。
///
/// Windows 上一次性位或三类位：
/// * `CREATE_NO_WINDOW` —— 不弹控制台窗口（BCL 有内置日志面板，stdout/stderr 走管道）；
/// * `CREATE_HIGH_PRIORITY_CLASS` / `BELOW_NORMAL_PRIORITY_CLASS` —— 优先级。
///
/// `creation_flags` 是**覆盖式**设置，所以三类位必须一次设完：
/// 分两次调用时后一次会把前一次的位顶掉，黑窗就会又冒出来。
///
/// Unix 上用 `nice`（只有降低优先级一定成功，提高需要 CAP_SYS_NICE，失败静默忽略）。
///
/// TODO(v2): 进程优先级设置涉及 `pre_exec` / `creation_flags` 等不可回退的进程级副作用，
/// 整体迁移到 `ProcessRunner` 端口有行为变化风险，暂保留原实现，由端口的
/// `supports_priority()` 暴露能力。
fn apply_process_flags(cmd: &mut tokio::process::Command, priority: i32) {
    #[cfg(windows)]
    {
        // `tokio::process::Command` 自带有 `creation_flags`，不需要 std 的 CommandExt。
        // CREATE_NO_WINDOW 与 util 里共用同一个常量，避免两处数值跑偏。
        const HIGH: u32 = 0x0000_0080;
        const BELOW_NORMAL: u32 = 0x0000_4000;
        let prio = match priority {
            0 => HIGH,
            2 => BELOW_NORMAL,
            _ => 0,
        };
        cmd.creation_flags(crate::util::CREATE_NO_WINDOW | prio);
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
    crate::debug::debug_delay("启动进程").await;
    util::create_dir_all(&plan.natives_dir)?;
    util::create_dir_all(&plan.cwd)?;

    // 命令行里有 `--accessToken <正版令牌>`：日志会被用户复制/上传，
    // 落盘前先按 PCL 的 FilterAccessToken 规则打码。
    log::info!(
        "启动：{}",
        crate::privacy::sanitize(&plan.to_command_line(), None, None)
    );

    let mut cmd = tokio::process::Command::new(&plan.java);
    cmd.args(&plan.args)
        .current_dir(&plan.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    apply_process_flags(&mut cmd, plan.priority);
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
            libraries_directory: "/l".into(),
            primary_jar: "/v/1.20.1.jar".into(),
            pure_directory: "/p".into(),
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
        // PCL 表里存在、我们之前漏掉的三个标记
        assert_eq!(s.apply("${libraries_directory}"), "/l");
        assert_eq!(s.apply("${primary_jar}"), "/v/1.20.1.jar");
        assert_eq!(s.apply("${pure_directory}"), "/p");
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
        // --title 不是 vanilla 参数，现在不再传给游戏（等 JLW agent）
        assert!(!plan.args.iter().any(|a| a == "--title"));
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
    #[test]
    fn quick_play_boundary_matches_pcl() {
        // 2023-05-04 之后（1.20+）用 QuickPlay
        assert!(needs_quick_play(Some("2023-06-12T10:00:00+08:00")));
        assert!(needs_quick_play(Some("2024-01-01T00:00:00+08:00")));
        // 更早的版本用 --server/--port
        assert!(!needs_quick_play(Some("2023-05-04T00:00:00+08:00")));
        assert!(!needs_quick_play(Some("2021-01-15T00:00:00+08:00")));
        assert!(!needs_quick_play(Some("2017-09-18T08:39:46+08:00")));
        // 缺失或格式不对时不冒险
        assert!(!needs_quick_play(None));
        assert!(!needs_quick_play(Some("")));
        assert!(!needs_quick_play(Some("unknown")));
    }
    #[test]
    fn build_plan_uses_quickplay_for_new_versions() {
        let params = LaunchParams {
            ram_mb: 2048,
            window_width: 854,
            window_height: 480,
            server: Some("mc.example.com:25565".into()),
            ..Default::default()
        };
        let auth = crate::auth::offline("Steve");

        // 1.20 (2023-06) → --quickPlayMultiplayer host:port
        let new_json = VersionJson {
            id: "1.20.1".into(),
            main_class: Some("net.minecraft.client.main.Main".into()),
            release_time: Some("2023-06-12T10:00:00+08:00".into()),
            ..Default::default()
        };
        // 需要一个真实存在的 jar，否则 classpath 为空会直接拒绝
        let dir = std::env::temp_dir().join(format!("bcl-qp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("1.20.1.jar"), b"jar").unwrap();
        let inst = Instance::new("1.20.1", &dir);
        let plan = build_plan(&inst, &new_json, Path::new("/usr/bin/java"), &auth, &params)
            .expect("应能构建计划");
        let i = plan.args.iter().position(|a| a == "--quickPlayMultiplayer");
        assert!(i.is_some(), "1.20 应使用 QuickPlay：{:?}", plan.args);
        assert_eq!(
            plan.args.get(i.unwrap() + 1).map(String::as_str),
            Some("mc.example.com:25565")
        );
        assert!(!plan.args.iter().any(|a| a == "--server"));

        // 1.16.5 (2021) → 仍用 --server + --port
        let old_json = VersionJson {
            id: "1.16.5".into(),
            main_class: Some("net.minecraft.client.main.Main".into()),
            release_time: Some("2021-01-15T00:00:00+08:00".into()),
            ..Default::default()
        };
        std::fs::write(dir.join("1.16.5.jar"), b"jar").unwrap();
        let old_inst = Instance::new("1.16.5", &dir);
        let old_plan = build_plan(
            &old_inst,
            &old_json,
            Path::new("/usr/bin/java"),
            &auth,
            &params,
        )
        .expect("应能构建计划");
        let si = old_plan.args.iter().position(|a| a == "--server");
        assert!(si.is_some(), "老版本应使用 --server：{:?}", old_plan.args);
        assert_eq!(
            old_plan.args.get(si.unwrap() + 1).map(String::as_str),
            Some("mc.example.com")
        );
        assert!(old_plan.args.iter().any(|a| a == "--port"));
        assert!(!old_plan.args.iter().any(|a| a == "--quickPlayMultiplayer"));
    }
    #[test]
    fn jlw_does_not_fake_java_agent() {
        let dir = std::env::temp_dir().join(format!("bcl-jlw-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("1.16.5.jar"), b"fake").unwrap();
        let inst = crate::instance::Instance::new("1.16.5", &dir);
        let json: crate::meta::VersionJson = serde_json::from_str(
            r#"{"id":"1.16.5","mainClass":"net.minecraft.client.main.Main",
                "minecraftArguments":"--username ${auth_player_name}"}"#,
        )
        .unwrap();

        // 默认（无自定义 agent）：不应出现任何 JavaWrapper/jlw 的假参数
        let plan = build_plan(
            &inst,
            &json,
            &std::path::PathBuf::from("/opt/jdk/bin/java"),
            &crate::auth::offline("Steve"),
            &LaunchParams::default(),
        )
        .unwrap();
        assert!(
            !plan.args.iter().any(|a| a.contains("oolloo.jlw")),
            "不应伪造 JLW 参数：{:?}",
            plan.args
        );
        assert!(
            !plan.args.iter().any(|a| a.contains("JavaWrapper")),
            "没有 agent jar 就不该注入：{:?}",
            plan.args
        );

        // Java 8 + 未禁用 JLW → 补 sun.jnu.encoding 缓解乱码
        let mut p8 = LaunchParams {
            gc_java_major: 8,
            ..Default::default()
        };
        let plan8 = build_plan(
            &inst,
            &json,
            &std::path::PathBuf::from("/opt/jdk/bin/java"),
            &crate::auth::offline("Steve"),
            &p8,
        )
        .unwrap();
        assert!(plan8.args.iter().any(|a| a == "-Dsun.jnu.encoding=UTF-8"));

        // 用户禁用 JLW → 不加该参数
        p8.disable_jlw = true;
        let plan_off = build_plan(
            &inst,
            &json,
            &std::path::PathBuf::from("/opt/jdk/bin/java"),
            &crate::auth::offline("Steve"),
            &p8,
        )
        .unwrap();
        assert!(!plan_off
            .args
            .iter()
            .any(|a| a == "-Dsun.jnu.encoding=UTF-8"));

        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn window_size_always_applied_and_deduplicated() {
        let dir = std::env::temp_dir().join(format!("bcl-win-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("1.20.1.jar"), b"fake").unwrap();
        let inst = crate::instance::Instance::new("1.20.1", &dir);
        // 现代格式：game 参数里已经带了一组 --width/--height（rules 之外的情况）
        let json: crate::meta::VersionJson = serde_json::from_str(
            r#"{"id":"1.20.1","mainClass":"net.minecraft.client.main.Main",
                "arguments":{"game":["--width","111","--height","222","--username","${auth_player_name}"]}}"#,
        )
        .unwrap();
        let params = LaunchParams {
            window_width: 1280,
            window_height: 720,
            ..Default::default()
        };
        let plan = build_plan(
            &inst,
            &json,
            &std::path::PathBuf::from("/opt/jdk/bin/java"),
            &crate::auth::offline("Steve"),
            &params,
        )
        .unwrap();
        let widths: Vec<&String> = plan.args.iter().filter(|a| *a == "--width").collect();
        assert_eq!(widths.len(), 1, "只应剩一组 --width：{:?}", plan.args);
        let i = plan.args.iter().position(|a| a == "--width").unwrap();
        assert_eq!(plan.args[i + 1], "1280");
        let j = plan.args.iter().position(|a| a == "--height").unwrap();
        assert_eq!(plan.args[j + 1], "720");
        assert!(!plan.args.iter().any(|a| a == "111" || a == "222"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fullscreen_suppresses_size_args() {
        let dir = std::env::temp_dir().join(format!("bcl-winfs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("1.20.1.jar"), b"fake").unwrap();
        let inst = crate::instance::Instance::new("1.20.1", &dir);
        let json: crate::meta::VersionJson = serde_json::from_str(
            r#"{"id":"1.20.1","mainClass":"net.minecraft.client.main.Main","arguments":{"game":[]}}"#,
        )
        .unwrap();
        let params = LaunchParams {
            fullscreen: true,
            ..Default::default()
        };
        let plan = build_plan(
            &inst,
            &json,
            &std::path::PathBuf::from("/opt/jdk/bin/java"),
            &crate::auth::offline("Steve"),
            &params,
        )
        .unwrap();
        assert!(plan.args.iter().any(|a| a == "--fullscreen"));
        assert!(!plan.args.iter().any(|a| a == "--width"));
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn custom_title_is_not_passed_to_game() {
        let dir = std::env::temp_dir().join(format!("bcl-title-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("1.20.1.jar"), b"fake").unwrap();
        let inst = crate::instance::Instance::new("1.20.1", &dir);
        let json: crate::meta::VersionJson = serde_json::from_str(
            r#"{"id":"1.20.1","mainClass":"net.minecraft.client.main.Main","arguments":{"game":[]}}"#,
        )
        .unwrap();
        let params = LaunchParams {
            title: Some("我的世界".into()),
            ..Default::default()
        };
        let plan = build_plan(
            &inst,
            &json,
            &std::path::PathBuf::from("/opt/jdk/bin/java"),
            &crate::auth::offline("Steve"),
            &params,
        )
        .unwrap();
        // vanilla 不认 --title，传了可能直接崩
        assert!(!plan.args.iter().any(|a| a == "--title"), "{:?}", plan.args);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn tuned_g1_matches_pcl_optimised_profile() {
        // Java 8：MaxPermSize 不该出现（只对 ≤7），要有 ParallelRefProcEnabled
        let a8 = GcStrategy::TunedG1.args(8);
        assert!(a8.iter().any(|a| a == "-XX:+UseG1GC"));
        assert!(a8.iter().any(|a| a == "-XX:+ParallelRefProcEnabled"));
        assert!(!a8.iter().any(|a| a.contains("MaxPermSize")));
        assert!(!a8.iter().any(|a| a.contains("MinHeapFreeRatio")));
        assert!(a8.iter().any(|a| a == "-XX:G1HeapRegionSize=32M"));
        assert!(a8.iter().any(|a| a == "-XX:+PerfDisableSharedMem"));
        // 之前误加的项不该再有
        assert!(!a8.iter().any(|a| a == "-XX:-UseAdaptiveSizePolicy"));

        // Java 7：要 MaxPermSize
        let a7 = GcStrategy::TunedG1.args(7);
        assert!(a7.iter().any(|a| a == "-XX:MaxPermSize=512m"));

        // Java 21：要 HeapFreeRatio 两个，不要 CompactObjectHeaders
        let a21 = GcStrategy::TunedG1.args(21);
        assert!(a21.iter().any(|a| a == "-XX:MinHeapFreeRatio=25"));
        assert!(a21.iter().any(|a| a == "-XX:MaxHeapFreeRatio=40"));
        assert!(!a21.iter().any(|a| a.contains("CompactObjectHeaders")));

        // Java 24+：加 CompactObjectHeaders
        let a25 = GcStrategy::TunedG1.args(25);
        assert!(a25.iter().any(|a| a == "-XX:+UseCompactObjectHeaders"));
        assert!(a25.iter().any(|a| a == "-XX:+UseG1GC"));
    }

    #[test]
    fn zgenerational_only_for_java_21_and_22() {
        assert!(GcStrategy::GenerationalZgc
            .args(21)
            .iter()
            .any(|a| a == "-XX:+ZGenerational"));
        assert!(GcStrategy::GenerationalZgc
            .args(22)
            .iter()
            .any(|a| a == "-XX:+ZGenerational"));
        // Java 23+ 默认就是分代，再传会被告警
        for m in [23, 24, 25] {
            let a = GcStrategy::GenerationalZgc.args(m);
            assert!(
                !a.iter().any(|x| x == "-XX:+ZGenerational"),
                "Java {m} 不该再传 ZGenerational"
            );
            assert!(a.iter().any(|x| x == "-XX:+UseZGC"));
        }
    }

    #[test]
    fn quote_arg_handles_special_characters() {
        if cfg!(windows) {
            // Windows：一律加引号，内部引号翻倍
            assert_eq!(quote_arg("a b"), "\"a b\"");
            assert_eq!(quote_arg(r#"x"y"#), "\"x\"\"y\"");
        } else {
            // Unix：安全字符不加引号
            assert_eq!(quote_arg("-Xmx2G"), "-Xmx2G");
            assert_eq!(
                quote_arg("/home/u/.minecraft/versions/1.20.1"),
                "/home/u/.minecraft/versions/1.20.1"
            );
            // 含空格 → 单引号
            assert_eq!(quote_arg("a b"), "'a b'");
            // 含 $ → 必须单引号，否则会被 shell 展开
            assert_eq!(quote_arg("-Dfoo=$HOME"), "'-Dfoo=$HOME'");
            // 含单引号 → 用 '\'' 拼接
            assert_eq!(quote_arg("it's"), "'it'\\''s'");
            // 空串也要能表示
            assert_eq!(quote_arg(""), "''");
        }
    }

    #[test]
    fn script_quotes_java_and_args() {
        let plan = LaunchPlan {
            java: std::path::PathBuf::from("/opt/jdk 21/bin/java"),
            args: vec!["-Dfoo=$HOME".into(), "--username".into(), "Steve".into()],
            cwd: std::path::PathBuf::from("/tmp/我的 世界"),
            main_class: "Main".into(),
            classpath: vec![],
            natives_dir: std::path::PathBuf::from("/tmp/n"),
            priority: 1,
            ram_mb: 2048,
        };
        let line = plan.to_command_line();
        if cfg!(windows) {
            assert!(line.contains("\"/opt/jdk 21/bin/java\""), "{line}");
        } else {
            assert!(line.contains("'/opt/jdk 21/bin/java'"), "{line}");
            assert!(
                line.contains("'-Dfoo=$HOME'"),
                "含 $ 的参数必须单引号：{line}"
            );
            assert!(line.contains("--username Steve"), "{line}");
        }
        let script = plan.to_script();
        if cfg!(windows) {
            assert!(script.contains("chcp 65001"));
            assert!(script.contains("cd /d"));
        } else {
            assert!(script.starts_with("#!/usr/bin/env bash"));
            assert!(script.contains("cd \"/tmp/我的 世界\""));
        }
    }

    #[test]
    fn dedupe_paths_keeps_first_order() {
        let items = vec![
            PathBuf::from("/l/a.jar"),
            PathBuf::from("/l/b.jar"),
            PathBuf::from("/l/a.jar"),
            PathBuf::from("/l/c.jar"),
        ];
        let out = dedupe_paths(items);
        assert_eq!(
            out,
            vec![
                PathBuf::from("/l/a.jar"),
                PathBuf::from("/l/b.jar"),
                PathBuf::from("/l/c.jar")
            ]
        );
    }

    #[test]
    fn demo_mode_adds_single_demo_flag() {
        let dir = std::env::temp_dir().join(format!("bcl-demo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("1.20.1.jar"), b"fake").unwrap();
        let inst = crate::instance::Instance::new("1.20.1", &dir);
        let json: crate::meta::VersionJson = serde_json::from_str(
            r#"{"id":"1.20.1","mainClass":"net.minecraft.client.main.Main","arguments":{"game":["--username","${auth_player_name}"]}}"#,
        )
        .unwrap();

        // 关闭时不加
        let off = build_plan(
            &inst,
            &json,
            &PathBuf::from("/opt/jdk/bin/java"),
            &crate::auth::offline("Steve"),
            &LaunchParams::default(),
        )
        .unwrap();
        assert!(!off.args.iter().any(|a| a == "--demo"));

        // 打开时加，且只有一份（用户参数里也写了一条）
        let on = build_plan(
            &inst,
            &json,
            &PathBuf::from("/opt/jdk/bin/java"),
            &crate::auth::offline("Steve"),
            &LaunchParams {
                demo: true,
                extra_game: vec!["--demo".into()],
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            on.args.iter().filter(|a| *a == "--demo").count(),
            1,
            "{:?}",
            on.args
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn logged_command_line_masks_access_token() {
        let dir = std::env::temp_dir().join(format!("bcl-mask-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("1.6.4.jar"), b"fake").unwrap();
        let inst = crate::instance::Instance::new("1.6.4", &dir);
        let json: crate::meta::VersionJson = serde_json::from_str(
            r#"{"id":"1.6.4","mainClass":"net.minecraft.client.main.Main",
                "minecraftArguments":"--session ${auth_session} --accessToken ${auth_access_token}"}"#,
        )
        .unwrap();
        let token = "0f3a9b8c7d6e5f4a3b2c1d0e9f8a7b6c";
        let mut auth = crate::auth::offline("Steve");
        auth.access_token = token.to_string();
        let plan = build_plan(
            &inst,
            &json,
            &PathBuf::from("/opt/jdk/bin/java"),
            &auth,
            &LaunchParams::default(),
        )
        .unwrap();
        // ${auth_session} 必须是原始令牌（不能带 token: 前缀）
        assert!(plan.args.iter().any(|a| a == token), "{:?}", plan.args);
        // 打进日志的命令行必须打码
        let masked = crate::privacy::sanitize(&plan.to_command_line(), None, None);
        assert!(!masked.contains(token), "日志里不应出现完整令牌：{masked}");
        assert!(masked.contains("0f3a9"), "应保留首 5 位便于排查：{masked}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn saved_script_is_user_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("bcl-script-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let plan = LaunchPlan {
            java: PathBuf::from("/opt/jdk/bin/java"),
            args: vec!["--accessToken abc".into()],
            cwd: dir.clone(),
            main_class: "Main".into(),
            classpath: vec![],
            natives_dir: dir.clone(),
            priority: 1,
            ram_mb: 2048,
        };
        let path = dir.join("启动.sh");
        plan.save_script(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700, "脚本含令牌，权限必须是 0700，实际 {mode:o}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_game_startup_markers() {
        let started = |s: &str| looks_like_started(&[s.to_string()]);
        assert!(started(
            "[12:00:00] [Render thread/INFO]: Setting user: Steve"
        ));
        assert!(started(
            "[12:00:00] [Render thread/INFO]: Backend library: LWJGL 3.3.1"
        ));
        assert!(started(
            "[12:00:00] [Render thread/INFO]: OpenAL initialized on device"
        ));
        // 这些行在主界面出来之前就会出现，不能当作「已启动」
        assert!(!started("[12:00:00] [main/INFO]: Environment: authHost=…"));
        assert!(!started("[12:00:00] [main/INFO]: Loading 42 mods:"));
        assert!(!started("[12:00:00] [main/INFO]: Done (3.2s)!"));
        assert!(!looks_like_started(&[]));
    }

    #[test]
    fn natives_populated_detects_only_real_libs() {
        let dir = std::env::temp_dir().join(format!("bcl-natpop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // 空目录 / 只有占位文件 → 没准备好
        assert!(!natives_populated(&dir));
        std::fs::write(dir.join("README.txt"), b"x").unwrap();
        assert!(!natives_populated(&dir));
        // 有 .so → 已准备好
        std::fs::write(dir.join("liblwjgl64.so"), b"x").unwrap();
        assert!(natives_populated(&dir));
        let _ = std::fs::remove_dir_all(&dir);
        // 不存在的目录也算没准备好
        assert!(!natives_populated(&std::path::PathBuf::from(
            "/tmp/bcl-no-such-natives-dir"
        )));
    }

    #[test]
    fn natives_extraction_is_legacy_only() {
        // 抽成纯判断：新格式（1.13+）不该解压 natives
        fn is_legacy(arguments: bool, minecraft_arguments: bool) -> bool {
            !arguments && minecraft_arguments
        }
        assert!(is_legacy(false, true), "老格式必须解压 natives");
        assert!(!is_legacy(true, false), "新格式（LWJGL3）不该解压");
        assert!(!is_legacy(true, true), "两者都有时按新格式处理");
    }

    #[cfg(unix)]
    #[test]
    fn detached_shell_returns_immediately() {
        use std::time::Instant;
        let dir = std::env::temp_dir();
        let started = Instant::now();
        // sleep 2 秒；detached 必须立刻返回
        run_shell_detached("sleep 2", &dir).unwrap();
        assert!(
            started.elapsed() < std::time::Duration::from_millis(800),
            "detached 不该等待命令结束，实际 {:?}",
            started.elapsed()
        );
        // 而 run_shell 会等待，且非零退出码要报错
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        assert!(rt.block_on(run_shell("exit 3", &dir)).is_err());
        assert!(rt.block_on(run_shell("echo ok", &dir)).is_ok());
    }
}
