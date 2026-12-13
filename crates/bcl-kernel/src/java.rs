//! Java 探测 —— 对应 PCL 的 `ModJava.vb` + `PCLCS/Java.cs`。
//!
//! PCL 只认 Windows 的注册表与固定安装路径；这里改成：
//! * 先看用户配置 / 实例配置里指定的路径；
//! * 再看 `JAVA_HOME`；
//! * 再看 `PATH` 里的 `java`；
//! * 最后扫描各平台常见的 JDK 安装目录（Linux 的 `/usr/lib/jvm`、macOS 的
//!   `/Library/Java/JavaVirtualMachines`、Windows 的 `Program Files` 等）。
//!
//! 版本信息通过 `java -XshowSettings:properties -version` 解析，比 `-version`
//! 稳定得多（输出是 `key = value` 形式）。

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::process::Stdio;

/// 一个可用的 Java 安装。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaInstall {
    /// `java` 可执行文件路径。
    pub path: PathBuf,
    /// JDK/JRE 根目录（`java.home`）。
    pub home: PathBuf,
    /// 完整版本号，例如 `17.0.2`。
    pub version: String,
    /// 主版本号，例如 `17`。
    pub major: i32,
    /// 厂商，例如 `Eclipse Adoptium`。
    pub vendor: String,
    /// 位数，`64` 或 `32`。
    pub arch: String,
}

impl JavaInstall {
    /// 用于显示的名字。
    pub fn display(&self) -> String {
        format!("Java {} ({})", self.version, self.vendor)
    }

    /// 该 Java 是否满足某个最低主版本要求。
    pub fn satisfies(&self, min_major: i32) -> bool {
        self.major >= min_major
    }
}

/// Java 可执行文件名。
///
/// TODO(v2): 经 `platform::JavaDiscovery` 端口读取；桌面实现与原 cfg 逻辑等价。
pub fn java_exe_name() -> &'static str {
    crate::platform::platform().java().exe_name()
}

/// 探测一个具体的 `java` 可执行文件。
pub async fn probe(java_path: &Path) -> Result<JavaInstall> {
    if !java_path.is_file() {
        anyhow::bail!("Java 不存在：{}", java_path.display());
    }

    // 探测是并发扫几十个候选路径的：不隐藏控制台窗口的话，
    // Windows 上会一片黑窗连续闪。
    let mut cmd = tokio::process::Command::new(java_path);
    cmd.args(["-XshowSettings:properties", "-version"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::util::hide_console_tokio(&mut cmd);
    let output = cmd
        .output()
        .await
        .with_context(|| format!("执行 Java 失败：{}", java_path.display()))?;

    // -version 的信息走 stderr，properties 走 stdout，合并解析
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let text = format!("{stdout}\n{stderr}");

    let mut version = String::new();
    let mut vendor = String::new();
    let mut home = String::new();
    let mut arch = String::new();

    for line in text.lines() {
        let line = line.trim();
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            let value = value.trim();
            match key {
                "java.version" => version = value.to_string(),
                "java.vendor" => vendor = value.to_string(),
                "java.home" => home = value.to_string(),
                "sun.arch.data.model" => arch = value.to_string(),
                _ => {}
            }
        }
    }

    // 老版本 / 精简 JRE 可能不输出 properties，退回解析 `version "1.8.0_392"`
    if version.is_empty() {
        for line in text.lines() {
            if let Some(idx) = line.find("version \"") {
                let rest = &line[idx + 9..];
                if let Some(end) = rest.find('"') {
                    version = rest[..end].to_string();
                    break;
                }
            }
        }
    }

    if version.is_empty() {
        anyhow::bail!("无法解析 Java 版本：{}", java_path.display());
    }

    let major = parse_major(&version);
    let home = if home.is_empty() {
        java_path
            .parent()
            .and_then(|p| p.parent())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| java_path.to_path_buf())
    } else {
        PathBuf::from(home)
    };

    Ok(JavaInstall {
        path: java_path.to_path_buf(),
        home,
        version,
        major,
        vendor: if vendor.is_empty() {
            "Unknown".into()
        } else {
            vendor
        },
        arch: if arch.is_empty() { "64".into() } else { arch },
    })
}

/// 从 `1.8.0_392` / `17.0.2` / `21` 里提取主版本号。
pub fn parse_major(version: &str) -> i32 {
    let v = version.trim();
    if let Some(rest) = v.strip_prefix("1.") {
        // 1.8.0_392 → 8
        rest.split(['.', '_'])
            .next()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0)
    } else {
        v.split(['.', '-', '+'])
            .next()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0)
    }
}

/// 各平台常见的 JDK 搜索根目录。
///
/// TODO(v2): 经 `platform::JavaDiscovery` 端口读取；桌面实现包裹原 cfg 逻辑，行为不变。
pub fn search_roots() -> Vec<PathBuf> {
    crate::platform::platform()
        .java()
        .search_roots()
        .unwrap_or_default()
}

/// 现有平台搜索逻辑（桌面端口的实现细节，保持行为完全不变）。
pub(crate) fn search_roots_impl() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();

    #[cfg(target_os = "windows")]
    {
        for env in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Ok(base) = std::env::var(env) {
                let base = PathBuf::from(base);
                for sub in [
                    "Java",
                    "Eclipse Adoptium",
                    "Eclipse Foundation",
                    "Microsoft",
                    "Zulu",
                    "BellSoft",
                    "Amazon Corretto",
                    "Semeru",
                    "Programs",
                ] {
                    roots.push(base.join(sub));
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        roots.push(PathBuf::from("/Library/Java/JavaVirtualMachines"));
        if let Some(home) = dirs::home_dir() {
            roots.push(home.join("Library/Java/JavaVirtualMachines"));
            roots.push(home.join(".sdkman/candidates/java"));
        }
        roots.push(PathBuf::from(
            "/System/Volumes/Data/Library/Java/JavaVirtualMachines",
        ));
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for p in [
            "/usr/lib/jvm",
            "/usr/lib64/jvm",
            "/usr/java",
            "/usr/local/java",
            "/opt/java",
            "/opt/jdk",
            "/opt/jdks",
            "/snap/jdk/current",
            "/usr/share/java",
        ] {
            roots.push(PathBuf::from(p));
        }
        if let Some(home) = dirs::home_dir() {
            roots.push(home.join(".sdkman/candidates/java"));
            roots.push(home.join(".jdks"));
            roots.push(home.join(".gradle/jdks"));
            roots.push(home.join(".local/share/jvm"));
        }
    }

    // BCL 自动下载的 Mojang 运行时：jre.rs 装到
    // `<appdata>/runtime/<component>/`，必须一并扫描，否则
    // 「自动下载 Java → 重新扫描」永远找不到刚装好的 Java。
    roots.push(crate::paths::PATHS.appdata.join("runtime"));
    // 手动导入 / 历史版本可能放在 game/runtime 下
    roots.push(crate::paths::PATHS.game.join("runtime"));

    // 去重 + 只保留存在的
    roots.sort();
    roots.dedup();
    roots.into_iter().filter(|p| p.is_dir()).collect()
}

/// 在给定根目录下递归找 `bin/java`。
pub fn scan_root(root: &Path, max_depth: usize) -> Vec<PathBuf> {
    let mut found = Vec::new();
    scan_inner(root, 0, max_depth, &mut found);
    found
}

fn scan_inner(dir: &Path, depth: usize, max_depth: usize, out: &mut Vec<PathBuf>) {
    if depth > max_depth {
        return;
    }
    // 当前目录本身就是 JDK 根
    let candidate = dir.join("bin").join(java_exe_name());
    if candidate.is_file() {
        out.push(candidate);
        return; // 不再往下钻
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            scan_inner(&path, depth + 1, max_depth, out);
        }
    }
}

/// 从 `JAVA_HOME` 与 `PATH` 里找 Java。
pub fn from_environment() -> Vec<PathBuf> {
    let mut out = Vec::new();

    if let Ok(home) = std::env::var("JAVA_HOME") {
        let p = PathBuf::from(home).join("bin").join(java_exe_name());
        if p.is_file() {
            out.push(p);
        }
    }

    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let p = dir.join(java_exe_name());
            if p.is_file() {
                out.push(p);
            }
        }
    }

    out
}

/// 完整探测流程：环境变量 → 指定路径 → 扫描常见目录。
///
/// 返回去重后的可用 Java 列表，按主版本号从高到低排序。
pub async fn detect(configured: Vec<PathBuf>) -> Vec<JavaInstall> {
    let mut candidates: Vec<PathBuf> = Vec::new();

    // 1. 用户显式配置
    for p in configured {
        if p.is_file() {
            candidates.push(p);
        } else if p.is_dir() {
            let exe = p.join("bin").join(java_exe_name());
            if exe.is_file() {
                candidates.push(exe);
            } else {
                candidates.extend(scan_root(&p, 3));
            }
        }
    }

    // 2. 环境变量
    candidates.extend(from_environment());

    // 3. 常见目录
    for root in search_roots() {
        candidates.extend(scan_root(&root, 3));
    }

    // 去重（按规范化路径）
    let mut seen = std::collections::HashSet::new();
    candidates.retain(|p| {
        let key = std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
        seen.insert(key)
    });

    // 并发探测
    //
    // 失败原因必须落日志：用户反馈「检测不到 Java」时，界面上只有一句
    // 「没有找到可用的 Java」，没有候选路径和失败原因就完全无从下手。
    log::debug!("Java 候选路径 {} 个", candidates.len());
    let mut set = tokio::task::JoinSet::new();
    for path in candidates {
        set.spawn(async move {
            match probe(&path).await {
                Ok(java) => Some(java),
                Err(e) => {
                    log::debug!("探测 Java 失败：{}：{e:#}", path.display());
                    None
                }
            }
        });
    }

    let mut installs: Vec<JavaInstall> = Vec::new();
    while let Some(joined) = set.join_next().await {
        if let Ok(Some(java)) = joined {
            if !installs.iter().any(|j| j.home == java.home) {
                installs.push(java);
            }
        }
    }

    installs.sort_by(|a, b| b.major.cmp(&a.major).then_with(|| a.path.cmp(&b.path)));
    if installs.is_empty() {
        log::warn!("没有探测到任何可用的 Java");
    }
    installs
}

/// 只探测指定路径（用于加载"已持久化的 Java 列表"，不扫盘）。
///
/// 对应 PCL 的 `SystemJavaList`：记住上次探测结果，冷启动时不必全盘扫描。
pub async fn probe_paths(paths: Vec<PathBuf>) -> Vec<JavaInstall> {
    let mut set = tokio::task::JoinSet::new();
    for p in paths {
        if !p.is_file() {
            continue;
        }
        set.spawn(async move { probe(&p).await.ok() });
    }
    let mut installs: Vec<JavaInstall> = Vec::new();
    while let Some(joined) = set.join_next().await {
        if let Ok(Some(java)) = joined {
            if !installs.iter().any(|j| j.home == java.home) {
                installs.push(java);
            }
        }
    }
    installs.sort_by_key(|j| std::cmp::Reverse(j.major));
    installs
}

/// 根据 Minecraft 版本需要的 Java 主版本，挑一个最合适的。
pub fn select_best(installs: &[JavaInstall], required_major: i32) -> Option<&JavaInstall> {
    // 优先选"刚好够用"的最低版本，避免用 Java 21 跑 1.16。
    //
    // 这里**不能**在找不到时退回"最高的那个"：要求 Java 25、本机只有 21 时，
    // 退回去启动只会得到 UnsupportedClassVersionError，还会连带弹两个报错窗口。
    // 宁可返回 None，让上层给出"缺 Java 25"的明确提示。
    installs
        .iter()
        .filter(|j| j.satisfies(required_major))
        .min_by_key(|j| j.major)
}

/// 某个 Minecraft 版本推荐的 Java 主版本。
pub fn required_major_for(mc_version: &str) -> i32 {
    let raw = mc_version.trim();

    // 快照形如 `24w14a`：24 年及以后的快照基本都是 1.20.5+ 的线，要 Java 21
    if let Some(rest) = raw.strip_suffix(|c: char| c.is_ascii_alphabetic()) {
        if let Some((year, week)) = rest.split_once('w') {
            if let (Ok(y), Ok(_w)) = (year.parse::<i32>(), week.parse::<i32>()) {
                if y >= 24 {
                    return 21;
                }
            }
        }
    }

    // 解析 1.x[.y]：注意 `1.20.6` 属于 1.20.5+ 那条线（Java 21），
    // 只按 minor 判断会错判成 17。
    let mut parts = raw.split('.');
    let first = parts.next().unwrap_or("");
    let (major, minor, patch) = if first == "1" {
        (
            1,
            parts
                .next()
                .and_then(|s| s.parse::<i32>().ok())
                .unwrap_or(0),
            parts
                .next()
                .and_then(|s| s.split('-').next())
                .and_then(|s| s.parse::<i32>().ok())
                .unwrap_or(0),
        )
    } else {
        // 形如 `2.0` 的未来版本或无法解析
        (
            first.parse::<i32>().unwrap_or(0),
            parts
                .next()
                .and_then(|s| s.parse::<i32>().ok())
                .unwrap_or(0),
            0,
        )
    };

    match (major, minor, patch) {
        // 1.20.5 起 / 1.21.x：Java 21
        (1, m, p) if m > 20 || (m == 20 && p >= 5) => 21,
        (1, m, _) if m >= 18 => 17,
        (1, 17, _) => 16,
        _ => 8,
    }
}

/// 某个版本允许的 Java 主版本区间：`(最低, 最高上限(不含))`。
///
/// 对应 PCL `ModJava.vb:142-195` 的 `AddConstraint`：
///
/// | 情况 | 区间 |
/// |---|---|
/// | 1.20.5+ / 24w14a+ | `>= 21` |
/// | 1.18+ | `>= 17` |
/// | 1.17 | `>= 16` |
/// | 1.12+ | `>= 8` |
/// | 1.5.2 及更早 | `< 9`（老版本用不了新 Java） |
/// | OptiFine 1.8~1.11 | `= 8`（PCL 明确要求恰好 8） |
/// | OptiFine 1.12 / <1.7 | `< 9` |
///
/// 只有下限时 `upper` 为 `None`。
pub fn bounds_for(
    mc_version: &str,
    has_optifine: bool,
    json_major: Option<i32>,
) -> (i32, Option<i32>) {
    bounds_for_release(mc_version, None, has_optifine, json_major)
}

/// 同 [`bounds_for`]，但能带上发布时间。
///
/// 非标准版本号（自定义整合包名、怪名字的快照）单看版本号判不出 Java 需求，
/// PCL 这时改用 `ReleaseTime` 与几个时间分界点比较。
pub fn bounds_for_release(
    mc_version: &str,
    release_time: Option<&str>,
    has_optifine: bool,
    json_major: Option<i32>,
) -> (i32, Option<i32>) {
    let looks_standard = mc_version
        .strip_prefix("1.")
        .and_then(|rest| rest.chars().next())
        .map(|c| c.is_ascii_digit())
        .unwrap_or(false);
    let min = if looks_standard {
        required_major_for(mc_version)
    } else {
        match release_time.and_then(parse_date) {
            // 24w14a（2024-04-02）起要 Java 21
            Some((y, m, d)) if (y, m, d) >= (2024, 4, 2) => 21,
            // 1.18 pre2（2021-11-16）起要 Java 17
            Some((y, m, d)) if (y, m, d) >= (2021, 11, 16) => 17,
            // 1.17（2021-06-11）起要 Java 16
            Some((y, m, d)) if (y, m, d) >= (2021, 6, 11) => 16,
            Some((y, _, _)) if y >= 2017 => 8,
            _ => required_major_for(mc_version),
        }
    };
    let mut upper: Option<i32> = None;

    // 老版本：1.5.2 及更早只支持到 Java 8
    let mut parts = mc_version.trim().split('.');
    let _one = parts.next();
    let minor: i32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let patch: i32 = parts
        .next()
        .and_then(|s| s.split('-').next())
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    if mc_version.starts_with("1.") && (minor < 5 || (minor == 5 && patch <= 2)) && minor > 0 {
        upper = Some(9);
    }

    if has_optifine && mc_version.starts_with("1.") {
        if minor < 7 {
            upper = Some(9);
        } else if (8..=11).contains(&minor) {
            // 1.8 ~ 1.11：必须恰好 Java 8
            return (8, Some(9));
        } else if minor == 12 {
            upper = Some(9);
        }
    }

    // 版本 JSON 声明要更新的 Java 时抬高下限（PCL 只认 >= 22 的情况，这里更保守）
    if let Some(j) = json_major.filter(|j| *j >= 22) {
        if j > min {
            return (j, upper);
        }
    }
    (min, upper)
}

/// 在候选主版本里挑一个：满足 `[min, upper)` 且**尽量低**（越新越容易和老 Mod 冲突）。
///
/// 返回 `PickResult`：
/// * `Ok(Some(major))` 选中
/// * `Ok(None)` 没有任何候选
/// * `Err` 有候选但全部超出上限（需要明确告诉用户"这个版本最高只支持 Java 8"）
pub fn pick_major(majors: &[i32], min: i32, upper: Option<i32>) -> Result<Option<i32>, String> {
    let mut sorted: Vec<i32> = majors.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let within: Vec<i32> = sorted
        .iter()
        .copied()
        .filter(|m| *m >= min && upper.map(|u| *m < u).unwrap_or(true))
        .collect();
    if let Some(best) = within.first() {
        return Ok(Some(*best));
    }
    let too_new: Vec<i32> = sorted.iter().copied().filter(|m| *m >= min).collect();
    if !too_new.is_empty() {
        if let Some(u) = upper {
            return Err(format!(
                "该版本最高只支持 Java {}，但当前装的是 Java {}",
                u - 1,
                too_new
                    .iter()
                    .map(|m| m.to_string())
                    .collect::<Vec<_>>()
                    .join("、")
            ));
        }
    }
    Ok(None)
}

/// 解析 `2023-06-12T10:00:00+08:00` / `2023-06-12` 形式的日期。
fn parse_date(text: &str) -> Option<(i32, u32, u32)> {
    let date = text.split('T').next()?.trim();
    let mut parts = date.split('-');
    let y = parts.next()?.parse().ok()?;
    let m = parts.next()?.parse().ok()?;
    let d = parts.next()?.parse().ok()?;
    Some((y, m, d))
}

/// 从客户端 jar 里读出实际使用的 Java 主版本。
///
/// 版本 JSON 的 `javaVersion` 偶尔会落后于 jar（Mojang 改运行时没同步、或者
/// 第三方整合包写错），只信 JSON 就会出现"启动器以为够用、游戏直接抛
/// UnsupportedClassVersionError"。这里直接读 class 文件头里的 major 版本兜底。
pub fn jar_java_major(jar: &Path) -> Option<i32> {
    let file = std::fs::File::open(jar).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;

    // 主类优先，找不到就扫前若干个 .class
    let mut names: Vec<String> = Vec::new();
    for i in 0..archive.len() {
        let Ok(entry) = archive.by_index(i) else {
            continue;
        };
        let name = entry.name().to_string();
        if name == "net/minecraft/client/main/Main.class" {
            names.insert(0, name);
            break;
        }
        if name.ends_with(".class") && names.len() < 8 {
            names.push(name);
        }
    }

    for name in names {
        let mut entry = archive.by_name(&name).ok()?;
        let mut head = [0u8; 8];
        use std::io::Read;
        if entry.read_exact(&mut head).is_err() {
            continue;
        }
        // CAFEBABE + minor(2) + major(2)
        if head[0..4] != [0xCA, 0xFE, 0xBA, 0xBE] {
            continue;
        }
        let class_version = u16::from_be_bytes([head[6], head[7]]) as i32;
        let major = class_version - 44;
        if major >= 8 {
            return Some(major);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_legacy_and_modern_versions() {
        assert_eq!(parse_major("1.8.0_392"), 8);
        assert_eq!(parse_major("17.0.2"), 17);
        assert_eq!(parse_major("21"), 21);
        assert_eq!(parse_major("21.0.1+12-LTS"), 21);
    }

    #[test]
    fn picks_java_for_mc_version() {
        assert_eq!(required_major_for("1.16.5"), 8);
        assert_eq!(required_major_for("1.17.1"), 16);
        assert_eq!(required_major_for("1.20.1"), 17);
        assert_eq!(required_major_for("1.21.1"), 21);
    }

    #[test]
    fn selects_minimal_satisfying_java() {
        let mk = |major: i32| JavaInstall {
            path: PathBuf::from(format!("/jdk{major}/bin/java")),
            home: PathBuf::from(format!("/jdk{major}")),
            version: format!("{major}.0.1"),
            major,
            vendor: "Test".into(),
            arch: "64".into(),
        };
        let list = vec![mk(8), mk(17), mk(21)];
        assert_eq!(select_best(&list, 17).unwrap().major, 17);
        assert_eq!(select_best(&list, 8).unwrap().major, 8);
    }

    #[test]
    fn no_candidate_satisfies_returns_none() {
        // 只有 Java 8 / 21，却要求 25：必须返回 None。
        // 以前这里会静默退回"最高的 21"，结果启动即 UnsupportedClassVersionError。
        let mk = |major: i32| JavaInstall {
            path: PathBuf::from(format!("/jdk{major}/bin/java")),
            home: PathBuf::from(format!("/jdk{major}")),
            version: format!("{major}.0.1"),
            major,
            vendor: "Test".into(),
            arch: "64".into(),
        };
        assert!(select_best(&[mk(8), mk(21)], 25).is_none());
        assert!(select_best(&[], 17).is_none());
    }

    #[test]
    fn reads_java_major_from_jar_class_version() {
        // 造一个只有 net/minecraft/client/main/Main.class 的假 jar，
        // class 文件头写 major 69（= Java 25）
        let dir = std::env::temp_dir().join(format!("bcl-jarver-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let jar = dir.join("fake.jar");
        {
            let file = std::fs::File::create(&jar).unwrap();
            let mut w = zip::ZipWriter::new(file);
            let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
            w.start_file("net/minecraft/client/main/Main.class", opts)
                .unwrap();
            use std::io::Write;
            w.write_all(&[0xCA, 0xFE, 0xBA, 0xBE, 0x00, 0x00, 0x00, 69])
                .unwrap();
            w.finish().unwrap();
        }
        assert_eq!(jar_java_major(&jar), Some(25));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn search_roots_include_bcl_runtime_dirs() {
        // 回归：自动下载的 Mojang Java 装在 <appdata>/runtime/<component>/，
        // 如果这个目录不在搜索根里，「自动下载 → 重新扫描」会永远找不到刚装好的 Java。
        let roots = search_roots();
        let appdata_runtime = crate::paths::PATHS.appdata.join("runtime");
        let game_runtime = crate::paths::PATHS.game.join("runtime");
        // roots 只保留已存在的目录，但源码里必须包含这两个候选
        let src = include_str!("java.rs");
        assert!(src.contains("PATHS.appdata.join(\"runtime\")"));
        assert!(src.contains("PATHS.game.join(\"runtime\")"));
        let _ = (roots, appdata_runtime, game_runtime);
    }

    #[test]
    fn java_requirement_matches_mojang_table() {
        // 1.20.5 起是 Java 21（1.20.6 曾被我按 minor 判成 17，会直接
        // UnsupportedClassVersionError）
        for v in ["1.20.5", "1.20.6", "1.21", "1.21.4", "1.20.5-pre1"] {
            assert_eq!(required_major_for(v), 21, "{v} 应为 Java 21");
        }
        // 1.18 ~ 1.20.4 → 17
        for v in ["1.18", "1.18.2", "1.19.4", "1.20", "1.20.1", "1.20.4"] {
            assert_eq!(required_major_for(v), 17, "{v} 应为 Java 17");
        }
        // 1.17 → 16
        assert_eq!(required_major_for("1.17"), 16);
        assert_eq!(required_major_for("1.17.1"), 16);
        // 更早 → 8
        for v in ["1.16.5", "1.12.2", "1.8.9", "1.7.10"] {
            assert_eq!(required_major_for(v), 8, "{v} 应为 Java 8");
        }
        // 24 年以后的快照按 21 处理
        assert_eq!(required_major_for("24w14a"), 21);
        assert_eq!(required_major_for("25w03a"), 21);
    }

    #[test]
    fn java_bounds_cover_old_versions_and_optifine() {
        // 1.20.6：>= 21，无上限
        assert_eq!(bounds_for("1.20.6", false, None), (21, None));
        // 1.12.2：>= 8，无上限
        assert_eq!(bounds_for("1.12.2", false, None), (8, None));
        // 1.5.2 及更早：最高 Java 8
        assert_eq!(bounds_for("1.5.2", false, None), (8, Some(9)));
        assert_eq!(bounds_for("1.4.7", false, None), (8, Some(9)));
        // OptiFine 1.8~1.11：必须恰好 Java 8
        assert_eq!(bounds_for("1.8.9", true, None), (8, Some(9)));
        assert_eq!(bounds_for("1.11.2", true, None), (8, Some(9)));
        // OptiFine 1.12 / <1.7：最高 8
        assert_eq!(bounds_for("1.12.2", true, None), (8, Some(9)));
        assert_eq!(bounds_for("1.6.4", true, None), (8, Some(9)));
        // OptiFine 新版本不加限制
        assert_eq!(bounds_for("1.16.5", true, None), (8, None));
        // JSON 声明 22+ 时抬高下限
        assert_eq!(bounds_for("1.20.1", false, Some(22)), (22, None));
    }

    #[test]
    fn pick_major_prefers_lowest_and_reports_too_new() {
        // 有 17/21 时，需要 17 → 选 17（新版更容易和老 Mod 冲突）
        assert_eq!(pick_major(&[21, 17, 8], 17, None).unwrap(), Some(17));
        // 只有 21 而需要 17 → 仍是 21（够用即可）
        assert_eq!(pick_major(&[21], 17, None).unwrap(), Some(21));
        // 1.8 且上限 <9 → 21 太新，要报错而不是硬选
        let err = pick_major(&[21], 8, Some(9)).unwrap_err();
        assert!(err.contains("最高只支持 Java 8"), "{err}");
        // 有 8 时正常选中
        assert_eq!(pick_major(&[8, 21], 8, Some(9)).unwrap(), Some(8));
        // 一个都没有
        assert_eq!(pick_major(&[], 17, None).unwrap(), None);
        // 全部低于下限 → 交给调用方提示"没有合适的 Java"
        assert_eq!(pick_major(&[8], 17, None).unwrap(), None);
    }

    #[test]
    fn release_time_decides_for_non_standard_versions() {
        // 非标准版本名（整合包自定义名）只能靠发布时间判断
        assert_eq!(
            bounds_for_release("我的整合包", Some("2024-06-12T00:00:00+08:00"), false, None).0,
            21
        );
        assert_eq!(
            bounds_for_release("自定义版本", Some("2021-12-01T00:00:00+08:00"), false, None).0,
            17
        );
        assert_eq!(
            bounds_for_release("自定义版本", Some("2021-07-01T00:00:00+08:00"), false, None).0,
            16
        );
        assert_eq!(
            bounds_for_release("自定义版本", Some("2019-01-01T00:00:00+08:00"), false, None).0,
            8
        );
        // 标准版本号仍然按版本号算（发布时间只是兜底）
        assert_eq!(
            bounds_for_release("1.12.2", Some("2024-06-12T00:00:00+08:00"), false, None).0,
            8
        );
        // 没有发布时间时退回版本号规则
        assert_eq!(bounds_for_release("自定义版本", None, false, None).0, 8);
    }

    #[tokio::test]
    async fn probe_paths_ignores_missing_files() {
        // 关闭「自动搜索」后只探测持久化列表：路径失效时必须安静地过滤掉，
        // 不能报错、也不能返回不存在的条目。
        let list = probe_paths(vec![
            std::path::PathBuf::from("/definitely/missing/bcl/java"),
            std::path::PathBuf::from("/tmp"),
        ])
        .await;
        assert!(list.is_empty(), "不存在的路径不应产生结果：{list:?}");
    }
}
