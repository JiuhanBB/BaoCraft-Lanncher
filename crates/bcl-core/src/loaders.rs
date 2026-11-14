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

    let mut command = tokio::process::Command::new(java);
    command
        .arg("-jar")
        .arg(&installer_path)
        .arg("--installClient")
        .arg(game_dir)
        .current_dir(game_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // 从 GUI 启动控制台程序时不弹黑窗
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let output = command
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
        other => anyhow::bail!("{} 不支持自动安装", other.name()),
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
        other => anyhow::bail!("{} 不支持自动安装", other.name()),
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
}
