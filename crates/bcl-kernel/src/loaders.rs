//! 模组加载器安装 —— 对应 PCL 的 `DlFabricList*` / `DlForgeList*` / `DlNeoForgeList*` /
//! `DlLiteLoaderList*` 以及 `ModDownloadLib` 里的安装流程。
//!
//! 两条不同的路线：
//!
//! * **Fabric / Quilt**：官方提供"profile JSON"，本质上就是一份带 `inheritsFrom`
//!   的版本 JSON。下载下来改个 id、落盘、再把 `libraries` 拉齐即可。
//! * **Forge / NeoForge**：只能跑官方 installer（`java -jar ... --installClient`），
//!   它会自己生成版本目录、解包、下载依赖。我们负责准备环境并等待它跑完。

use crate::download::Downloader;
use crate::http::HttpClient;
use crate::install::Installer;
use crate::loader::CancelToken;
use crate::loader::Task;
use crate::paths::PATHS;
use crate::util;
use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Stdio;

/// 加载器类型。统一复用 [`crate::instance::LoaderKind`]，避免两套枚举打架。
pub use crate::instance::LoaderKind as LoaderType;

/// 一个可选的加载器版本。
#[derive(Debug, Clone)]
pub struct LoaderVersion {
    /// 加载器自身的版本号，例如 `0.15.7` 或 `47.2.0`。
    pub version: String,
    /// 对应的游戏版本。
    pub mc_version: String,
    /// 是否稳定版。
    pub stable: bool,
}

impl LoaderVersion {
    pub fn display(&self) -> String {
        if self.stable {
            self.version.clone()
        } else {
            format!("{} (beta)", self.version)
        }
    }
}

// ---------------------------------------------------------------------------
// 组合兼容检查（PCL `ModDownloadLib` 的自动兼容检查）
// ---------------------------------------------------------------------------

/// 一个待安装的加载器组合。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Component {
    Fabric,
    Quilt,
    Forge,
    NeoForge,
    FabricApi,
    OptiFine,
    OptiFabric,
    LiteLoader,
}

impl Component {
    pub fn name(self) -> &'static str {
        match self {
            Component::Fabric => "Fabric",
            Component::Quilt => "Quilt",
            Component::Forge => "Forge",
            Component::NeoForge => "NeoForge",
            Component::FabricApi => "Fabric API",
            Component::OptiFine => "OptiFine",
            Component::OptiFabric => "OptiFabric",
            Component::LiteLoader => "LiteLoader",
        }
    }
}

/// 检查一组组件是否互相兼容，返回人类可读的冲突说明（空 vec = 兼容）。
///
/// 规则与 PCL 下载页一致：
/// * Fabric / Quilt / Forge / NeoForge 四者互斥（同属模组加载器）
/// * OptiFabric 需要 Fabric，且不能与 Quilt / Forge 同装
/// * Fabric API 需要 Fabric（或 Quilt 通过兼容层）
/// * OptiFine 与 Fabric / Quilt 本体冲突（需 OptiFabric 才能共存）
/// * LiteLoader 只支持 1.12.2 及以下，且与 Forge 之外的加载器冲突
pub fn check_compatibility(parts: &[Component], mc_version: &str) -> Vec<String> {
    let has = |c: Component| parts.contains(&c);
    let mut errors = Vec::new();
    let loaders: Vec<Component> = parts
        .iter()
        .copied()
        .filter(|c| {
            matches!(
                c,
                Component::Fabric | Component::Quilt | Component::Forge | Component::NeoForge
            )
        })
        .collect();
    if loaders.len() > 1 {
        let names: Vec<&str> = loaders.iter().map(|c| c.name()).collect();
        errors.push(format!("{} 不能同时安装", names.join(" / ")));
    }
    if has(Component::FabricApi) && !(has(Component::Fabric) || has(Component::Quilt)) {
        errors.push("Fabric API 需要 Fabric 或 Quilt".into());
    }
    if has(Component::OptiFabric) && !has(Component::Fabric) {
        errors.push("OptiFabric 需要 Fabric".into());
    }
    if has(Component::OptiFabric)
        && (has(Component::Quilt) || has(Component::Forge) || has(Component::NeoForge))
    {
        errors.push("OptiFabric 不能与 Quilt / Forge / NeoForge 同装".into());
    }
    if has(Component::OptiFine)
        && (has(Component::Fabric) || has(Component::Quilt))
        && !has(Component::OptiFabric)
    {
        errors.push("OptiFine 与 Fabric / Quilt 直接同装会冲突，请加装 OptiFabric".into());
    }
    if has(Component::LiteLoader) {
        let minor = mc_version
            .trim_start_matches("1.")
            .split('.')
            .next()
            .and_then(|s| s.parse::<i32>().ok())
            .unwrap_or(0);
        if minor > 12 {
            errors.push("LiteLoader 只支持 Minecraft 1.12.2 及以下".into());
        }
        if loaders.iter().any(|c| *c != Component::Forge) {
            errors.push("LiteLoader 只能与 Forge 搭配".into());
        }
    }
    errors
}

/// 判断某个组合是否缺少必需前置，返回提示（PCL 的红色「缺失依赖」提示）。
pub fn missing_requirements(parts: &[Component]) -> Vec<&'static str> {
    let has = |c: Component| parts.contains(&c);
    let mut out = Vec::new();
    if has(Component::FabricApi) && !has(Component::Fabric) && !has(Component::Quilt) {
        out.push("缺少 Fabric / Quilt");
    }
    if has(Component::OptiFabric) && !has(Component::Fabric) {
        out.push("缺少 Fabric");
    }
    out
}

#[cfg(test)]
mod compatibility_tests {
    use super::*;

    #[test]
    fn mutually_exclusive_loaders_are_rejected() {
        let e = check_compatibility(&[Component::Fabric, Component::Forge], "1.20.1");
        assert!(e.iter().any(|x| x.contains("不能同时安装")));
    }

    #[test]
    fn optifabric_needs_fabric() {
        assert!(!check_compatibility(&[Component::OptiFabric], "1.20.1").is_empty());
        assert!(
            check_compatibility(&[Component::Fabric, Component::OptiFabric], "1.20.1").is_empty()
        );
    }

    #[test]
    fn optifine_needs_optifabric_with_fabric() {
        assert!(
            !check_compatibility(&[Component::Fabric, Component::OptiFine], "1.20.1").is_empty()
        );
        assert!(check_compatibility(
            &[
                Component::Fabric,
                Component::OptiFine,
                Component::OptiFabric
            ],
            "1.20.1"
        )
        .is_empty());
    }

    #[test]
    fn liteloader_only_old_mc_with_forge() {
        assert!(
            !check_compatibility(&[Component::LiteLoader, Component::Forge], "1.20.1").is_empty()
        );
        assert!(
            check_compatibility(&[Component::LiteLoader, Component::Forge], "1.12.2").is_empty()
        );
    }

    #[test]
    fn missing_requirements_reports_fabric_api() {
        assert_eq!(
            missing_requirements(&[Component::FabricApi]),
            vec!["缺少 Fabric / Quilt"]
        );
        assert!(missing_requirements(&[Component::Fabric, Component::FabricApi]).is_empty());
    }
}

// ---------------------------------------------------------------------------
// Fabric / Quilt
// ---------------------------------------------------------------------------

const FABRIC_META: &str = "https://meta.fabricmc.net";
const QUILT_META: &str = "https://meta.quiltmc.org";

#[derive(Debug, Deserialize)]
struct FabricLoaderEntry {
    loader: FabricLoaderInfo,
}

#[derive(Debug, Deserialize)]
struct FabricLoaderInfo {
    version: String,
    #[serde(default)]
    stable: bool,
}

/// 列出某个游戏版本可用的 Fabric 加载器版本。
pub async fn list_fabric(
    client: &HttpClient,
    mc_version: &str,
    cancel: &CancelToken,
) -> Result<Vec<LoaderVersion>> {
    let url = format!("{FABRIC_META}/v2/versions/loader/{mc_version}");
    // Fabric 对不支持的版本返回 400，这里当作"没有可用版本"而不是报错
    let Some(text) = fetch_optional(client, &url, cancel).await? else {
        return Ok(Vec::new());
    };
    let entries: Vec<FabricLoaderEntry> =
        serde_json::from_str(&text).context("解析 Fabric 版本列表失败")?;

    Ok(entries
        .into_iter()
        .map(|e| LoaderVersion {
            version: e.loader.version,
            mc_version: mc_version.to_string(),
            stable: e.loader.stable,
        })
        .collect())
}

/// 列出某个游戏版本可用的 Quilt 加载器版本。
pub async fn list_quilt(
    client: &HttpClient,
    mc_version: &str,
    cancel: &CancelToken,
) -> Result<Vec<LoaderVersion>> {
    let url = format!("{QUILT_META}/v3/versions/loader/{mc_version}");
    let Some(text) = fetch_optional(client, &url, cancel).await? else {
        return Ok(Vec::new());
    };
    let entries: Vec<FabricLoaderEntry> =
        serde_json::from_str(&text).context("解析 Quilt 版本列表失败")?;

    Ok(entries
        .into_iter()
        .map(|e| LoaderVersion {
            version: e.loader.version,
            mc_version: mc_version.to_string(),
            stable: e.loader.stable,
        })
        .collect())
}

/// 请求一个可选资源：4xx 视为"不存在"，返回 `Ok(None)`。
async fn fetch_optional(
    client: &HttpClient,
    url: &str,
    cancel: &CancelToken,
) -> Result<Option<String>> {
    cancel.check()?;
    let resp = client
        .inner()
        .get(url)
        .send()
        .await
        .with_context(|| format!("请求失败：{url}"))?;
    if resp.status().is_client_error() {
        log::info!("{url} 返回 {}，视为该版本不可用", resp.status());
        return Ok(None);
    }
    if !resp.status().is_success() {
        anyhow::bail!("HTTP {}：{url}", resp.status());
    }
    Ok(Some(resp.text().await.context("读取响应失败")?))
}

/// 安装 Fabric（或 Quilt）。返回新建的实例 id。
pub async fn install_fabric_like(
    client: &HttpClient,
    loader: LoaderType,
    mc_version: &str,
    loader_version: &str,
    task: &Task,
    cancel: &CancelToken,
) -> Result<String> {
    let (meta, name) = match loader {
        LoaderType::Fabric => (FABRIC_META, "Fabric"),
        LoaderType::Quilt => (QUILT_META, "Quilt"),
        _ => anyhow::bail!("{} 不走 profile 安装流程", loader.name()),
    };

    // 1. 取 profile JSON
    task.set_message(format!("获取 {name} profile"));
    let url = if loader == LoaderType::Fabric {
        format!("{meta}/v2/versions/loader/{mc_version}/{loader_version}/profile/json")
    } else {
        format!("{meta}/v3/versions/loader/{mc_version}/{loader_version}/profile/json")
    };
    let text = client
        .get_text(&[url], cancel)
        .await
        .with_context(|| format!("获取 {name} profile 失败"))?;

    let mut profile: serde_json::Value =
        serde_json::from_str(&text).context("解析 profile JSON 失败")?;

    // 2. 改 id 为目录名，保证 inheritsFrom 能被本项目的目录规则解析
    let instance_id = format!("{mc_version}-{}-{loader_version}", loader.slug());
    profile["id"] = serde_json::Value::String(instance_id.clone());

    // 3. 落盘
    let dir = PATHS.version_dir(&instance_id);
    util::create_dir_all(&dir)?;
    util::write_atomic(
        &dir.join(format!("{instance_id}.json")),
        serde_json::to_string_pretty(&profile)?.as_bytes(),
    )?;
    task.set_message(format!("已写入 {instance_id}.json"));

    // 4. 拉依赖库
    let installer = Installer::new(client.clone(), Default::default());
    installer
        .install_profile(&instance_id, task, cancel)
        .await?;

    task.set_progress(1.0);
    Ok(instance_id)
}

// ---------------------------------------------------------------------------
// Forge / NeoForge
// ---------------------------------------------------------------------------

/// 列出某个游戏版本可用的 Forge 版本。
///
/// 官方 maven 的 `maven-metadata.xml` 里有全部 `1.20.1-47.2.0` 形式的版本号。
pub async fn list_forge(
    client: &HttpClient,
    mc_version: &str,
    cancel: &CancelToken,
) -> Result<Vec<LoaderVersion>> {
    let url = "https://maven.minecraftforge.net/net/minecraftforge/forge/maven-metadata.xml";
    let text = client.get_text(&[url.to_string()], cancel).await?;

    let mut versions: Vec<LoaderVersion> = Vec::new();
    for cap in regex::Regex::new(r"<version>([^<]+)</version>")?.captures_iter(&text) {
        let full = &cap[1];
        // 形如 1.20.1-47.2.0 或 1.20.1-47.2.0-beta
        let Some((mc, loader)) = full.split_once('-') else {
            continue;
        };
        if mc != mc_version {
            continue;
        }
        versions.push(LoaderVersion {
            version: loader.to_string(),
            mc_version: mc_version.to_string(),
            stable: !loader.contains("beta"),
        });
    }

    // 新的在前
    versions.reverse();
    if versions.is_empty() {
        anyhow::bail!("Forge 没有 {mc_version} 的版本");
    }
    Ok(versions)
}

/// 列出某个游戏版本可用的 NeoForge 版本。
///
/// NeoForge 从 1.20.2 起把版本号改成了 `20.2.86` 这种形式（去掉前导 `1.`）。
pub async fn list_neoforge(
    client: &HttpClient,
    mc_version: &str,
    cancel: &CancelToken,
) -> Result<Vec<LoaderVersion>> {
    let url = "https://maven.neoforged.net/releases/net/neoforged/neoforge/maven-metadata.xml";
    let text = client.get_text(&[url.to_string()], cancel).await?;

    // 1.20.2 -> 20.2 ; 1.21.1 -> 21.1
    let prefix = mc_version
        .strip_prefix("1.")
        .unwrap_or(mc_version)
        .to_string();

    let mut versions: Vec<LoaderVersion> = Vec::new();
    for cap in regex::Regex::new(r"<version>([^<]+)</version>")?.captures_iter(&text) {
        let full = &cap[1];
        if full.contains("beta") {
            continue;
        }
        // 20.2.86 / 21.1.77
        let parts: Vec<&str> = full.split('.').collect();
        if parts.len() < 3 {
            continue;
        }
        let version_prefix = format!("{}.{}", parts[0], parts[1]);
        if version_prefix != prefix {
            continue;
        }
        versions.push(LoaderVersion {
            version: full.to_string(),
            mc_version: mc_version.to_string(),
            stable: true,
        });
    }

    versions.reverse();
    if versions.is_empty() {
        anyhow::bail!("NeoForge 没有 {mc_version} 的版本");
    }
    Ok(versions)
}

/// 安装 Forge / NeoForge（跑官方 installer）。
pub async fn install_installer_based(
    client: &HttpClient,
    java: &Path,
    loader: LoaderType,
    mc_version: &str,
    loader_version: &str,
    task: &Task,
    cancel: &CancelToken,
) -> Result<String> {
    let game_dir = &PATHS.game;
    util::create_dir_all(game_dir)?;

    // 1. installer 需要 launcher_profiles.json 存在
    ensure_launcher_profiles(game_dir)?;

    // 2. 拼下载地址
    let (file_name, url) = match loader {
        LoaderType::Forge => {
            let file = format!("forge-{mc_version}-{loader_version}-installer.jar");
            let url = format!(
                "https://maven.minecraftforge.net/net/minecraftforge/forge/{mc_version}-{loader_version}/{file}"
            );
            (file, url)
        }
        LoaderType::NeoForge => {
            let file = format!("neoforge-{loader_version}-installer.jar");
            let url = format!(
                "https://maven.neoforged.net/releases/net/neoforged/neoforge/{loader_version}/{file}"
            );
            (file, url)
        }
        _ => anyhow::bail!("{} 不需要 installer", loader.name()),
    };

    let installer_path = PATHS.temp.join(&file_name);
    util::create_dir_all(&PATHS.temp)?;

    // 3. 下载 installer
    task.set_message(format!("下载 {} installer", loader.name()));
    let files = vec![crate::download::FileTask::new(
        installer_path.clone(),
        vec![url],
    )];
    let downloader = Downloader::new(client.clone(), Default::default());
    downloader.run(files, task, cancel).await?;

    // 4. 跑 installer
    task.set_message(format!("运行 {} installer", loader.name()));
    log::info!(
        "运行 installer：{} -jar {} --installClient {}",
        java.display(),
        installer_path.display(),
        game_dir.display()
    );

    // installer 是控制台程序，隐藏窗口；输出仍然走管道记日志
    let mut cmd = tokio::process::Command::new(java);
    cmd.arg("-jar")
        .arg(&installer_path)
        .arg("--installClient")
        .arg(game_dir)
        .current_dir(game_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::util::hide_console_tokio(&mut cmd);
    let output = cmd
        .output()
        .await
        .with_context(|| format!("运行 {} installer 失败", loader.name()))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    log::debug!("installer stdout:\n{stdout}");
    log::debug!("installer stderr:\n{stderr}");

    if !output.status.success() {
        let tail: String = stdout
            .lines()
            .chain(stderr.lines())
            .rev()
            .take(12)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        anyhow::bail!(
            "{} installer 退出码 {}：\n{}",
            loader.name(),
            output.status.code().unwrap_or(-1),
            tail
        );
    }

    // 5. 找到它生成的版本目录
    task.set_message("检查安装结果");
    let expected = format!("{mc_version}-{}-{loader_version}", loader.slug());
    let dir = PATHS.version_dir(&expected);
    if dir.join(format!("{expected}.json")).is_file() {
        return Ok(expected);
    }

    // installer 可能用了别的命名（例如 1.20.1-forge-47.2.0 之外的写法），扫一遍
    for candidate in util::list_dirs(&PATHS.versions()) {
        let Some(name) = candidate.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if name.contains(loader.slug())
            && name.contains(mc_version)
            && candidate.join(format!("{name}.json")).is_file()
        {
            log::info!("installer 生成的版本目录是 {name}");
            return Ok(name.to_string());
        }
    }

    anyhow::bail!("{} installer 跑完了，但没找到生成的版本目录", loader.name())
}

/// 确保 `launcher_profiles.json` 存在（installer 会检查它）。
pub fn ensure_launcher_profiles(game_dir: &Path) -> Result<()> {
    let path = game_dir.join("launcher_profiles.json");
    if path.is_file() {
        return Ok(());
    }
    let content = serde_json::json!({
        "profiles": {},
        "settings": { "enableSnapshots": false },
        "version": 3
    });
    util::write_atomic(&path, serde_json::to_string_pretty(&content)?.as_bytes())
}

// ---------------------------------------------------------------------------
// 统一入口
// ---------------------------------------------------------------------------

/// 列出某个加载器在指定游戏版本下的可用版本。
pub async fn list_versions(
    client: &HttpClient,
    loader: LoaderType,
    mc_version: &str,
    cancel: &CancelToken,
) -> Result<Vec<LoaderVersion>> {
    match loader {
        LoaderType::Fabric => list_fabric(client, mc_version, cancel).await,
        LoaderType::Quilt => list_quilt(client, mc_version, cancel).await,
        LoaderType::Forge => list_forge(client, mc_version, cancel).await,
        LoaderType::NeoForge => list_neoforge(client, mc_version, cancel).await,
        LoaderType::OptiFine => Ok(list_optifine(client, mc_version, cancel)
            .await?
            .into_iter()
            .map(|e| LoaderVersion {
                version: e.version(),
                mc_version: e.mcversion.clone(),
                stable: true,
            })
            .collect()),
        LoaderType::LiteLoader => Ok(list_liteloader(client, mc_version, cancel)
            .await?
            .into_iter()
            .map(|e| LoaderVersion {
                version: e.version(),
                mc_version: e.mcversion.clone(),
                stable: !e.version().contains("SNAPSHOT"),
            })
            .collect()),
        LoaderType::Vanilla => anyhow::bail!("原版不需要安装加载器"),
    }
}

// ---------------------------------------------------------------------------
// OptiFine（PCL `McDownloadOptiFineLoader` 的方式 B）
// ---------------------------------------------------------------------------

/// BMCLAPI 的 OptiFine 条目。
#[derive(Debug, Clone, Deserialize)]
pub struct OptiFineEntry {
    #[serde(default)]
    pub mcversion: String,
    /// `HD_U` / `HD_D` 等
    #[serde(rename = "type", default)]
    pub kind: String,
    /// `C5` / `G8` / `preview_OptiFine_1.12.2_HD_U_G5_pre1`
    #[serde(default)]
    pub patch: String,
    #[serde(default)]
    pub filename: String,
}

impl OptiFineEntry {
    /// 版本串，例如 `HD_U_C5`（PCL 用它当 `optifine:OptiFine:` 的版本号）。
    pub fn version(&self) -> String {
        format!("{}_{}", self.kind, self.patch)
    }
    pub fn display(&self) -> String {
        format!("OptiFine {} {}", self.mcversion, self.version())
    }
}

/// 列出某版本可用的 OptiFine（走 BMCLAPI 镜像）。
pub async fn list_optifine(
    client: &HttpClient,
    mc_version: &str,
    cancel: &CancelToken,
) -> Result<Vec<OptiFineEntry>> {
    // BMCLAPI 对 1.8 / 1.9 要求写成 1.8.0 / 1.9.0
    let query = match mc_version {
        "1.8" => "1.8.0",
        "1.9" => "1.9.0",
        other => other,
    };
    let urls = vec![
        format!("https://bmclapi2.bangbang93.com/optifine/{query}"),
        format!("https://bmclapi2.bangbang93.com/optifine/{mc_version}"),
    ];
    let text = client.get_text(&urls, cancel).await?;
    let mut list: Vec<OptiFineEntry> =
        serde_json::from_str(&text).context("解析 OptiFine 列表失败")?;
    list.retain(|e| !e.filename.is_empty());
    list.sort_by_key(|e| e.version());
    Ok(list)
}

/// OptiFine 是否需要用官方安装器（1.14+ 的 jar 只是安装器，方式 B 不适用）。
pub fn optifine_needs_installer(mc_version: &str) -> bool {
    let mut parts = mc_version.split('.');
    let major: i32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(1);
    let minor: i32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    major > 1 || (major == 1 && minor >= 14)
}

/// 校验 OptiFine 安装器 jar 完整性。
///
/// 损坏的 jar（curl 中途断开等）会让 `Patcher.process` 抛 ZipException
/// 并留下空版本目录，所以静默安装前必须验。
pub fn optifine_installer_jar_valid(jar: &Path) -> bool {
    let Ok(f) = std::fs::File::open(jar) else {
        return false;
    };
    let Ok(mut z) = zip::ZipArchive::new(f) else {
        return false;
    };
    // 至少有 MANIFEST 与 Installer 入口类（InstallerFrame 的 jar 也有）
    z.by_name("META-INF/MANIFEST.MF").is_ok() && z.by_name("optifine/Installer.class").is_ok()
}

/// 尝试用安装器自带的 `optifine.Installer` 静默安装 1.14+ OptiFine（仅 Unix）。
///
/// 返回 `Ok(Some(id))` = 成功且产物已验证；`Ok(None)` = 未成功（调用方
/// 回退到手动提示）。所有失败路径都会清理临时目录与半成品版本，
/// 不留垃圾。
///
/// Windows 侧没有 junction，走 [`try_headless_optifine`] 的 `not(unix)` 版本。
#[cfg(unix)]
fn try_headless_optifine(
    java: Option<&Path>,
    jar: &Path,
    root_mc: &str,
    version: &str,
    task: &Task,
    _cancel: &CancelToken,
) -> Result<Option<String>> {
    let Some(java) = java else {
        log::info!("未指定 Java，跳过 OptiFine 静默安装");
        return Ok(None);
    };
    let expected_id = format!("{root_mc}-OptiFine_{version}");

    // Installer 用 `user.home + "/.minecraft"` 定位游戏目录。
    // 造一个临时 home，把它的 .minecraft 指到 BCL 的游戏目录。
    let home = crate::paths::PATHS
        .temp
        .join(format!("bcl-of-home-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    crate::util::create_dir_all(&home)?;
    let link = home.join(".minecraft");
    if std::os::unix::fs::symlink(crate::paths::PATHS.game.as_path(), &link).is_err() {
        let _ = std::fs::remove_dir_all(&home);
        return Ok(None);
    }

    task.set_message("运行 OptiFine 安装器");
    // 官方 Installer 在极少数环境里会尝试弹 Swing 并永久等待，
    // 不能让启动器/验证脚本被它挂死：60 秒后 kill 并回退到手动提示。
    let mut child = match std::process::Command::new(java)
        .arg(format!("-Duser.home={}", home.display()))
        .args(["-cp", &jar.to_string_lossy(), "optifine.Installer"])
        .current_dir(crate::paths::PATHS.game.as_path())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            log::warn!("运行 OptiFine 安装器失败：{e}");
            let _ = std::fs::remove_dir_all(&home);
            return Ok(None);
        }
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    log::warn!("OptiFine 安装器超时，已终止；回退到手动安装");
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(e) => {
                log::warn!("等待 OptiFine 安装器失败：{e}");
                let _ = child.kill();
                break None;
            }
        }
    };
    let _ = std::fs::remove_dir_all(&home);
    let Some(status) = status else {
        return Ok(None);
    };
    if !status.success() {
        log::warn!("OptiFine 安装器退出码 {:?}", status.code());
        return Ok(None);
    }
    // 产物验证：版本 JSON 必须存在且引用了 optifine 库
    let dir = PATHS.version_dir(&expected_id);
    let json_path = dir.join(format!("{expected_id}.json"));
    let ok = std::fs::read_to_string(&json_path)
        .map(|t| t.contains("optifine") || t.contains("OptiFine"))
        .unwrap_or(false);
    if !ok {
        log::warn!(
            "OptiFine 安装器未生成有效版本，清理半成品：{}",
            dir.display()
        );
        let _ = std::fs::remove_dir_all(&dir);
        return Ok(None);
    }
    log::info!("OptiFine 静默安装成功：{expected_id}");
    Ok(Some(expected_id))
}

/// Windows 上暂时没有 junction，安装器无法把 `user.home/.minecraft`
/// 指到 BCL 的游戏目录，直接回退到手动安装提示。
///
/// 之前是在 Unix 实现里提前 `return Ok(None)`，导致后面整段变成
/// 不可达代码（同时压住了一堆"未使用变量"警告）。
#[cfg(not(unix))]
fn try_headless_optifine(
    java: Option<&Path>,
    jar: &Path,
    root_mc: &str,
    version: &str,
    task: &Task,
    _cancel: &CancelToken,
) -> Result<Option<String>> {
    let _ = (java, jar, root_mc, version, task);
    log::info!("当前平台未实现 OptiFine 静默安装，回退手动安装");
    Ok(None)
}

/// 安装 OptiFine（方式 B：生成 launchwrapper + tweakClass 的版本 JSON）。
///
/// 1.14 起 OptiFine 只提供图形安装器，无法在无界面环境里静默安装，
/// 这里会返回明确错误而不是假装成功。
async fn install_optifine(
    client: &HttpClient,
    java: Option<&Path>,
    mc_version: &str,
    root_mc: &str,
    entry: &OptiFineEntry,
    task: &Task,
    cancel: &CancelToken,
) -> Result<String> {
    if optifine_needs_installer(root_mc) {
        // 1.14 起 OptiFine 的 jar 是 `Main-Class: optifine.InstallerFrame` 的
        // 图形安装器（已实测 1.20.1 jar 的 MANIFEST），无法静默安装。
        // 但直接 bail 会让用户自己去官网找安装包 —— 这里把官方安装器
        // 下载到本地，并给出可直接双击运行的绝对路径。
        let dir = crate::paths::PATHS.appdata.join("OptiFine");
        crate::util::create_dir_all(&dir)?;
        let target = dir.join(&entry.filename);
        if !target.is_file() {
            task.set_message("下载 OptiFine 官方安装器");
            let mc_q = match root_mc {
                "1.8" => "1.8.0",
                "1.9" => "1.9.0",
                other => other,
            };
            let mut urls = vec![format!(
                "https://bmclapi2.bangbang93.com/optifine/{}/{}/{}",
                mc_q, entry.kind, entry.patch
            )];
            // BMCLAPI 偶发 429 限流时，用 OptiFine 官网的 adloadx →
            // downloadx 直链兜底（与老版本安装路径里的官方源处理一致）。
            if let Ok(page) = client
                .get_text(
                    &[format!("https://optifine.net/adloadx?f={}", entry.filename)],
                    cancel,
                )
                .await
            {
                if let Some(idx) = page.find("downloadx?f=") {
                    let rest = &page[idx..];
                    let end = rest.find(['\'', '"']).unwrap_or(rest.len());
                    urls.push(format!("https://optifine.net/{}", &rest[..end]));
                }
            }
            let ft = crate::download::FileTask::new(target.clone(), urls);
            crate::download::Downloader::new(
                client.clone(),
                crate::download::DownloadOptions {
                    concurrency: 1,
                    ..Default::default()
                },
            )
            .run(vec![ft], task, cancel)
            .await
            .with_context(|| {
                format!(
                    "下载 OptiFine 官方安装器失败（镜像可能限流）；\
                     可稍后重试，或到 https://optifine.net/downloads 手动下载 {}",
                    entry.filename
                )
            })?;
        }
        // 安装器 jar 里其实有独立的 optifine.Installer（main 忽略参数、
        // 直接 doInstall，纯文件操作无 GUI）。先校验 jar 完整性，再尝试
        // 静默安装并验证产物；任一环节失败都回退到「给用户路径手动运行」，
        // 绝不留下半成品版本。
        if optifine_installer_jar_valid(&target) {
            if let Some(id) =
                try_headless_optifine(java, &target, root_mc, &entry.version(), task, cancel)?
            {
                return Ok(id);
            }
        } else {
            log::warn!(
                "OptiFine 安装器 jar 不完整，跳过静默安装：{}",
                target.display()
            );
        }
        anyhow::bail!(
            "OptiFine {} 无法自动安装。\
             安装器已下载到 {}，请双击运行（选择游戏目录后点 Install）；\
             也可改用同类 Mod（如 Iris + Sodium）",
            root_mc,
            target.display()
        );
    }
    let parent_dir = PATHS.version_dir(mc_version);
    let parent_json_path = parent_dir.join(format!("{mc_version}.json"));
    if !parent_json_path.is_file() {
        anyhow::bail!("请先安装原版 {mc_version}，再装 OptiFine");
    }
    let parent_json: crate::meta::VersionJson =
        serde_json::from_str(&std::fs::read_to_string(&parent_json_path)?)?;

    let version = entry.version();
    let id = format!("{mc_version}-OptiFine_{version}");
    let dir = PATHS.version_dir(&id);
    util::create_dir_all(&dir)?;

    // OptiFine jar 放到 libraries/optifine/OptiFine/<ver>/OptiFine-<ver>.jar
    task.set_message("下载 OptiFine");
    let lib_rel = format!("optifine/OptiFine/{version}/OptiFine-{version}.jar");
    let lib_path = PATHS.game.join("libraries").join(&lib_rel);
    if let Some(parent) = lib_path.parent() {
        util::create_dir_all(parent)?;
    }
    if !lib_path.is_file() {
        // BMCLAPI 的路径是 /optifine/{mc}/{type}/{patch}（不带文件名），
        // 预览版的 type 形如 HD_U_I5、patch 形如 pre4。
        let mc_q = match mc_version {
            "1.8" => "1.8.0",
            "1.9" => "1.9.0",
            other => other,
        };
        let mut urls = vec![format!(
            "https://bmclapi2.bangbang93.com/optifine/{mc_q}/{}/{}",
            entry.kind, entry.patch
        )];
        // 官方源兜底：adloadx 页面里带 downloadx 链接
        if let Ok(page) = client
            .get_text(
                &[format!("https://optifine.net/adloadx?f={}", entry.filename)],
                cancel,
            )
            .await
        {
            if let Some(idx) = page.find("downloadx?f=") {
                let rest = &page[idx..];
                let end = rest.find(['"', '\'']).unwrap_or(rest.len());
                urls.push(format!("https://optifine.net/{}", &rest[..end]));
            }
        }
        let ft = crate::download::FileTask::new(lib_path.clone(), urls);
        crate::download::Downloader::new(
            client.clone(),
            crate::download::DownloadOptions {
                concurrency: 1,
                ..Default::default()
            },
        )
        .run(vec![ft], task, cancel)
        .await
        .context("下载 OptiFine 失败")?;
    }

    // 生成版本 JSON（等价 PCL 方式 B）
    task.set_message("写入版本信息");
    let mut json = serde_json::json!({
        "id": id,
        "inheritsFrom": mc_version,
        "type": "release",
        "time": parent_json.release_time.clone().unwrap_or_default(),
        "releaseTime": parent_json.release_time.clone().unwrap_or_default(),
        "mainClass": "net.minecraft.launchwrapper.Launch",
        "libraries": [
            {"name": format!("optifine:OptiFine:{version}")},
            {"name": "net.minecraft:launchwrapper:1.12"}
        ]
    });
    // PCL ModLaunch.vb:1452-1465：Forge / LiteLoader 之上装 OptiFine 时，
    // `OptiFineTweaker` 是错的，必须用 `OptiFineForgeTweaker`。
    let parent_args = parent_json.minecraft_arguments.clone().unwrap_or_default();
    let tweak = optifine_tweak_class(&parent_args);
    if parent_json.minecraft_arguments.is_some() {
        json["minimumLauncherVersion"] = serde_json::json!(18);
        json["minecraftArguments"] = serde_json::json!(format!(
            "{}  --tweakClass {tweak}",
            parent_json.minecraft_arguments.clone().unwrap_or_default()
        ));
    } else {
        json["minimumLauncherVersion"] = serde_json::json!("21");
        json["arguments"] = serde_json::json!({
            "game": ["--tweakClass", tweak]
        });
    }
    util::write_atomic(
        &dir.join(format!("{id}.json")),
        serde_json::to_string_pretty(&json)?,
    )?;
    Ok(id)
}

// ---------------------------------------------------------------------------
// LiteLoader（PCL `McDownloadLiteLoaderLoader`）
// ---------------------------------------------------------------------------

/// BMCLAPI 的 LiteLoader 条目。
#[derive(Debug, Clone, Deserialize)]
pub struct LiteLoaderEntry {
    #[serde(default)]
    pub mcversion: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub build: LiteLoaderBuild,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct LiteLoaderBuild {
    #[serde(default)]
    pub tweak_class: String,
    #[serde(default)]
    pub libraries: Vec<LiteLoaderLib>,
    #[serde(default)]
    pub file: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LiteLoaderLib {
    #[serde(default)]
    pub name: String,
}

impl LiteLoaderEntry {
    /// 版本串，例如 `1.12.2-SNAPSHOT`。
    pub fn version(&self) -> String {
        if self.version.is_empty() {
            self.mcversion.clone()
        } else {
            self.version.clone()
        }
    }
    pub fn display(&self) -> String {
        format!("LiteLoader {}", self.version())
    }
}

/// 列出某版本可用的 LiteLoader。
pub async fn list_liteloader(
    client: &HttpClient,
    mc_version: &str,
    cancel: &CancelToken,
) -> Result<Vec<LiteLoaderEntry>> {
    let url = "https://bmclapi2.bangbang93.com/liteloader/list".to_string();
    let text = client.get_text(&[url], cancel).await?;
    let all: Vec<LiteLoaderEntry> =
        serde_json::from_str(&text).context("解析 LiteLoader 列表失败")?;
    let mut list: Vec<LiteLoaderEntry> = all
        .into_iter()
        .filter(|e| e.mcversion == mc_version && !e.build.file.is_empty())
        .collect();
    list.sort_by_key(|e| e.version());
    Ok(list)
}

/// 安装 LiteLoader：生成带 tweakClass 的版本 JSON 并下载它自己的库。
async fn install_liteloader(
    client: &HttpClient,
    mc_version: &str,
    root_mc: &str,
    entry: &LiteLoaderEntry,
    task: &Task,
    cancel: &CancelToken,
) -> Result<String> {
    let parent_dir = PATHS.version_dir(mc_version);
    let parent_json_path = parent_dir.join(format!("{mc_version}.json"));
    if !parent_json_path.is_file() {
        anyhow::bail!("请先安装原版 {mc_version}，再装 LiteLoader");
    }
    let parent_json: crate::meta::VersionJson =
        serde_json::from_str(&std::fs::read_to_string(&parent_json_path)?)?;

    let version = entry.version();
    let id = format!("{mc_version}-LiteLoader_{version}");
    let dir = PATHS.version_dir(&id);
    util::create_dir_all(&dir)?;

    // LiteLoader 本体作为库
    task.set_message("下载 LiteLoader");
    let lib_rel = format!("com/mumfrey/liteloader/{version}/liteloader-{version}.jar");
    let lib_path = PATHS.game.join("libraries").join(&lib_rel);
    if let Some(parent) = lib_path.parent() {
        util::create_dir_all(parent)?;
    }
    if !lib_path.is_file() {
        let urls = vec![
            format!(
                "https://bmclapi2.bangbang93.com/liteloader/download?file={}&mcversion={root_mc}",
                entry.build.file
            ),
            format!(
                "https://dl.liteloader.com/versions/com/mumfrey/liteloader/{version}/liteloader-{version}.jar"
            ),
        ];
        let ft = crate::download::FileTask::new(lib_path.clone(), urls);
        crate::download::Downloader::new(
            client.clone(),
            crate::download::DownloadOptions {
                concurrency: 1,
                ..Default::default()
            },
        )
        .run(vec![ft], task, cancel)
        .await
        .context("下载 LiteLoader 失败")?;
    }

    task.set_message("写入版本信息");
    let mut libs: Vec<serde_json::Value> = vec![serde_json::json!({
        "name": format!("com.mumfrey:liteloader:{version}")
    })];
    for l in &entry.build.libraries {
        if !l.name.is_empty() && !libs.iter().any(|v| v["name"] == l.name) {
            libs.push(serde_json::json!({ "name": l.name }));
        }
    }
    let mut json = serde_json::json!({
        "id": id,
        "inheritsFrom": mc_version,
        "type": "release",
        "time": parent_json.release_time.clone().unwrap_or_default(),
        "releaseTime": parent_json.release_time.clone().unwrap_or_default(),
        "mainClass": "net.minecraft.launchwrapper.Launch",
        "libraries": libs
    });
    if parent_json.minecraft_arguments.is_some() {
        json["minimumLauncherVersion"] = serde_json::json!(18);
        json["minecraftArguments"] = serde_json::json!(format!(
            "{}  --tweakClass {}",
            parent_json.minecraft_arguments.clone().unwrap_or_default(),
            entry.build.tweak_class
        ));
    } else {
        json["minimumLauncherVersion"] = serde_json::json!("21");
        json["arguments"] = serde_json::json!({
            "game": ["--tweakClass", entry.build.tweak_class]
        });
    }
    util::write_atomic(
        &dir.join(format!("{id}.json")),
        serde_json::to_string_pretty(&json)?,
    )?;
    Ok(id)
}

/// 沿 `inheritsFrom` 找到最根部的原版版本 id。
///
/// 装第二级加载器（Forge 之上的 OptiFine / LiteLoader）时，查列表与拼下载地址
/// 必须用原版版本号，否则会拿 `1.12.2-forge-x` 去查，永远查不到。
pub fn root_version_of(id: &str) -> String {
    let mut current = id.to_string();
    for _ in 0..8 {
        let path = PATHS.version_dir(&current).join(format!("{current}.json"));
        let Some(parent) = crate::instance::read_raw_inherits_from(&path) else {
            break;
        };
        if parent.is_empty() {
            break;
        }
        current = parent;
    }
    current
}

/// 选 OptiFine 的 TweakClass。
///
/// PCL `ModLaunch.vb:1452-1465`：Forge / LiteLoader 之上叠 OptiFine 时，
/// `OptiFineTweaker`（纯 OptiFine 版）会**自己再追加** `--version` /
/// `--gameDir` / `--assetsDir`，与启动器传进来的重复，joptsimple 直接抛
/// `MultipleArgumentsForOptionException`，游戏在 `Launching wrapped minecraft`
/// 之后立刻退出。必须用 `OptiFineForgeTweaker`（且放在参数末尾）。
///
/// 判定依据：父版本的 `minecraftArguments` 里已经有别的 Tweaker。
pub fn optifine_tweak_class(parent_args: &str) -> &'static str {
    let lower = parent_args.to_lowercase();
    let has_other_tweaker = lower.contains("--tweakclass") && !lower.contains("optifine")
        || lower.contains("liteloader");
    if has_other_tweaker {
        "optifine.OptiFineForgeTweaker"
    } else {
        "optifine.OptiFineTweaker"
    }
}

/// 安装任意加载器。
pub async fn install(
    client: &HttpClient,
    java: Option<&Path>,
    loader: LoaderType,
    mc_version: &str,
    loader_version: &str,
    task: &Task,
    cancel: &CancelToken,
) -> Result<String> {
    // 父版本必须已安装
    let parent_json = PATHS
        .version_dir(mc_version)
        .join(format!("{mc_version}.json"));
    if !parent_json.is_file() {
        anyhow::bail!("请先安装原版 {mc_version}，再装加载器");
    }

    match loader {
        LoaderType::Fabric | LoaderType::Quilt => {
            install_fabric_like(client, loader, mc_version, loader_version, task, cancel).await
        }
        LoaderType::Forge | LoaderType::NeoForge => {
            let java = java.context("安装 Forge/NeoForge 需要指定 Java")?;
            install_installer_based(
                client,
                java,
                loader,
                mc_version,
                loader_version,
                task,
                cancel,
            )
            .await
        }
        LoaderType::OptiFine => {
            // 多级加载器时 mc_version 可能是 `1.12.2-forge-x`：
            // 查列表 / 下文件要用**根版本**（1.12.2），
            // 而 inheritsFrom 仍指向父实例。
            let root = root_version_of(mc_version);
            let list = list_optifine(client, &root, cancel).await?;
            let entry = list
                .iter()
                .find(|e| e.version() == loader_version || e.patch == loader_version)
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "OptiFine {root} 没有版本 {loader_version}（父实例 {mc_version}）"
                    )
                })?;
            install_optifine(client, java, mc_version, &root, entry, task, cancel).await
        }
        LoaderType::LiteLoader => {
            let root = root_version_of(mc_version);
            let list = list_liteloader(client, &root, cancel).await?;
            let entry = list
                .iter()
                .find(|e| e.version() == loader_version)
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "LiteLoader {root} 没有版本 {loader_version}（父实例 {mc_version}）"
                    )
                })?;
            install_liteloader(client, mc_version, &root, entry, task, cancel).await
        }
        LoaderType::Vanilla => anyhow::bail!("原版不需要安装加载器"),
    }
}

/// 安装后返回的实例目录。
pub fn instance_dir(id: &str) -> PathBuf {
    PATHS.version_dir(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loader_slugs_and_flags() {
        assert_eq!(LoaderType::Fabric.slug(), "fabric");
        assert_eq!(LoaderType::NeoForge.slug(), "neoforge");
        assert!(LoaderType::Forge.needs_installer());
        assert!(!LoaderType::Fabric.needs_installer());
    }

    #[test]
    fn parses_forge_maven_metadata() {
        let xml = r#"<metadata>
            <versioning><versions>
                <version>1.20.1-47.1.0</version>
                <version>1.20.1-47.2.0</version>
                <version>1.19.2-43.2.0</version>
            </versions></versioning>
        </metadata>"#;
        let mut versions: Vec<String> = Vec::new();
        for cap in regex::Regex::new(r"<version>([^<]+)</version>")
            .unwrap()
            .captures_iter(xml)
        {
            let full = &cap[1];
            if let Some((mc, loader)) = full.split_once('-') {
                if mc == "1.20.1" {
                    versions.push(loader.to_string());
                }
            }
        }
        assert_eq!(versions, vec!["47.1.0", "47.2.0"]);
    }

    #[test]
    fn neoforge_prefix_matches() {
        // 1.20.2 -> 20.2
        let prefix = "1.20.2".strip_prefix("1.").unwrap();
        assert_eq!(prefix, "20.2");
        let full = "20.2.86";
        let parts: Vec<&str> = full.split('.').collect();
        assert_eq!(format!("{}.{}", parts[0], parts[1]), prefix);
    }

    #[test]
    fn version_display_marks_beta() {
        let v = LoaderVersion {
            version: "47.2.0".into(),
            mc_version: "1.20.1".into(),
            stable: false,
        };
        assert!(v.display().contains("beta"));
    }
    #[test]
    fn optifine_installer_boundary() {
        // 1.13 及以下可以用「方式 B」
        assert!(!optifine_needs_installer("1.12.2"));
        assert!(!optifine_needs_installer("1.13.2"));
        assert!(!optifine_needs_installer("1.7.10"));
        // 1.14 起只有图形安装器
        assert!(optifine_needs_installer("1.14"));
        assert!(optifine_needs_installer("1.14.4"));
        assert!(optifine_needs_installer("1.20.1"));
        assert!(optifine_needs_installer("1.21.4"));
    }

    #[test]
    fn optifine_entry_version_and_display() {
        let e = OptiFineEntry {
            mcversion: "1.12.2".into(),
            kind: "HD_U".into(),
            patch: "C5".into(),
            filename: "OptiFine_1.12.2_HD_U_C5.jar".into(),
        };
        assert_eq!(e.version(), "HD_U_C5");
        assert!(e.display().contains("1.12.2"));
        // 预览版：type 自带 I5，patch 是 pre4
        let p = OptiFineEntry {
            mcversion: "1.20.1".into(),
            kind: "HD_U_I5".into(),
            patch: "pre4".into(),
            filename: "preview_OptiFine_1.20.1_HD_U_I5_pre4.jar".into(),
        };
        assert_eq!(p.version(), "HD_U_I5_pre4");
    }

    #[test]
    fn liteloader_entry_version() {
        let e = LiteLoaderEntry {
            mcversion: "1.12.2".into(),
            version: "1.12.2-SNAPSHOT".into(),
            build: LiteLoaderBuild::default(),
        };
        assert_eq!(e.version(), "1.12.2-SNAPSHOT");
        // version 为空时退回 mcversion
        let empty = LiteLoaderEntry {
            mcversion: "1.12.2".into(),
            version: String::new(),
            build: LiteLoaderBuild::default(),
        };
        assert_eq!(empty.version(), "1.12.2");
    }

    #[test]
    fn optifine_tweak_class_depends_on_parent_loader() {
        // 纯 OptiFine（父版本是原版）→ OptiFineTweaker
        assert_eq!(
            optifine_tweak_class("--username ${auth_player_name} --version ${version_name}"),
            "optifine.OptiFineTweaker"
        );
        // Forge 之上 → 必须用 OptiFineForgeTweaker
        let forge = "--username ${auth_player_name} --tweakClass net.minecraftforge.fml.common.launcher.FMLTweaker --versionType Forge";
        assert_eq!(optifine_tweak_class(forge), "optifine.OptiFineForgeTweaker");
        // LiteLoader 之上同理
        assert_eq!(
            optifine_tweak_class("--tweakClass com.mumfrey.liteloader.launch.LiteLoaderTweaker"),
            "optifine.OptiFineForgeTweaker"
        );
    }

    #[test]
    fn optifine_installer_jar_validation_rejects_broken_files() {
        let dir = std::env::temp_dir().join(format!("bcl-ofjar-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let jar = dir.join("installer.jar");

        // 不存在 / 半截文件 → false
        assert!(!optifine_installer_jar_valid(&jar));
        std::fs::write(&jar, b"not a zip").unwrap();
        assert!(!optifine_installer_jar_valid(&jar));

        // 完整但缺少 Installer 类 → false
        {
            use std::io::Write;
            let f = std::fs::File::create(&jar).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            w.start_file("META-INF/MANIFEST.MF", opts).unwrap();
            w.write_all(b"Manifest-Version: 1.0\n").unwrap();
            w.finish().unwrap();
        }
        assert!(!optifine_installer_jar_valid(&jar));

        // 两个条目齐全 → true
        {
            use std::io::Write;
            let f = std::fs::File::create(&jar).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            w.start_file("META-INF/MANIFEST.MF", opts).unwrap();
            w.write_all(b"Manifest-Version: 1.0\n").unwrap();
            w.start_file("optifine/Installer.class", opts).unwrap();
            w.write_all(b"cafebabe").unwrap();
            w.finish().unwrap();
        }
        assert!(optifine_installer_jar_valid(&jar));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
