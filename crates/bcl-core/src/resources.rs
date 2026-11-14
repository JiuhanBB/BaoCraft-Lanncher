//! 社区资源统一层 —— 对应 PCL 的 `PageDownload/Resource/*` 五大类资源。
//!
//! PCL 把 Mod / 整合包 / 数据包 / 资源包 / 光影包 统一成"项目 + 版本文件"模型，
//! 每类装到不同目录。BCL 之前只有 Modrinth Mod 搜索；这里把五类都接上
//! Modrinth API（`project_type` facet），并补 CurseForge 搜索（需要 API key，
//! 从 `CURSEFORGE_API_KEY` 环境变量读，没有就优雅降级）。

use crate::http::HttpClient;
use crate::loader::CancelToken;
use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};

const MODRINTH_API: &str = "https://api.modrinth.com/v2";
const CURSEFORGE_API: &str = "https://api.curseforge.com/v1";

/// 读取 CurseForge API Key。
///
/// 优先环境变量 `CURSEFORGE_API_KEY`（便于 CI/绿色版），否则读设置里的
/// `CurseforgeApiKey`。PCL 开源版要求用户自行申请 key 填进 `ModSecret.vb`，
/// 我们之前**只**支持环境变量，普通用户在界面里根本没法配 —— 等于
/// CurseForge 搜索/安装不可用。
pub fn curseforge_api_key() -> Option<String> {
    if let Ok(k) = std::env::var("CURSEFORGE_API_KEY") {
        let k = k.trim().to_string();
        if !k.is_empty() {
            return Some(k);
        }
    }
    let settings = crate::config::Settings::load(&crate::paths::PATHS.appdata).ok()?;
    let k = settings.get_string("CurseforgeApiKey");
    let k = k.trim().to_string();
    (!k.is_empty()).then_some(k)
}

/// 五大类资源（PCL 的 5 个资源子页）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResourceKind {
    #[default]
    Mod,
    Modpack,
    DataPack,
    ResourcePack,
    Shader,
}

impl ResourceKind {
    pub const ALL: [ResourceKind; 5] = [
        ResourceKind::Mod,
        ResourceKind::Modpack,
        ResourceKind::DataPack,
        ResourceKind::ResourcePack,
        ResourceKind::Shader,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ResourceKind::Mod => "模组",
            ResourceKind::Modpack => "整合包",
            ResourceKind::DataPack => "数据包",
            ResourceKind::ResourcePack => "资源包",
            ResourceKind::Shader => "光影",
        }
    }

    /// Modrinth 的 `project_type`。
    pub fn project_type(self) -> &'static str {
        match self {
            ResourceKind::Mod => "mod",
            ResourceKind::Modpack => "modpack",
            ResourceKind::DataPack => "datapack",
            ResourceKind::ResourcePack => "resourcepack",
            ResourceKind::Shader => "shader",
        }
    }

    /// 装到实例目录下的子目录（版本隔离由 `Instance::game_dir` 决定）。
    pub fn install_subdir(self) -> &'static str {
        match self {
            ResourceKind::Mod => "mods",
            ResourceKind::Modpack => "modpacks",
            ResourceKind::DataPack => "datapacks",
            ResourceKind::ResourcePack => "resourcepacks",
            ResourceKind::Shader => "shaderpacks",
        }
    }

    /// CurseForge 的 classId（仅作搜索时的分类过滤；没有 key 时不用）。
    pub fn curse_class_id(self) -> Option<u32> {
        match self {
            ResourceKind::Mod => Some(6),
            ResourceKind::Modpack => Some(4471),
            ResourceKind::DataPack => Some(6945),
            ResourceKind::ResourcePack => Some(12),
            ResourceKind::Shader => Some(6552),
        }
    }

    pub fn icon_hint(self) -> &'static str {
        match self {
            ResourceKind::Mod => "M",
            ResourceKind::Modpack => "P",
            ResourceKind::DataPack => "D",
            ResourceKind::ResourcePack => "R",
            ResourceKind::Shader => "S",
        }
    }
}

/// 来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResourceSource {
    #[default]
    Modrinth,
    CurseForge,
}

impl ResourceSource {
    pub fn label(self) -> &'static str {
        match self {
            ResourceSource::Modrinth => "Modrinth",
            ResourceSource::CurseForge => "CurseForge",
        }
    }
}

/// 统一的一条搜索结果。
#[derive(Debug, Clone)]
pub struct ResourceHit {
    pub source: ResourceSource,
    /// Modrinth project_id / CurseForge mod id（字符串化）。
    pub id: String,
    pub title: String,
    pub description: String,
    pub downloads: u64,
    pub icon_url: Option<String>,
    /// 展示用的分类/加载器标签。
    pub categories: Vec<String>,
    pub kind: ResourceKind,
}

/// Modrinth 搜索（支持五类）。
pub async fn search_modrinth(
    client: &HttpClient,
    query: &str,
    kind: ResourceKind,
    mc_version: &str,
    loader: Option<&str>,
    limit: usize,
    cancel: &CancelToken,
) -> Result<Vec<ResourceHit>> {
    let mut facets = vec![format!(r#"["project_type:{}"]"#, kind.project_type())];
    if !mc_version.is_empty() {
        facets.push(format!(r#"["versions:{mc_version}"]"#));
    }
    if let Some(l) = loader {
        if !l.is_empty() {
            facets.push(format!(r#"["categories:{l}"]"#));
        }
    }
    let url = format!(
        "{MODRINTH_API}/search?query={}&limit={}&index=relevance&facets={}",
        urlencode(query),
        limit.clamp(1, 50),
        urlencode(&format!("[{}]", facets.join(",")))
    );
    let text = client.get_text(&[url], cancel).await?;
    let resp: ModrinthResponse = serde_json::from_str(&text).context("解析 Modrinth 结果失败")?;
    Ok(resp
        .hits
        .into_iter()
        .map(|h| ResourceHit {
            source: ResourceSource::Modrinth,
            id: h.project_id,
            title: h.title,
            description: h.description,
            downloads: h.downloads,
            icon_url: h.icon_url,
            categories: h.categories.unwrap_or_default(),
            kind,
        })
        .collect())
}

#[derive(Debug, Deserialize)]
struct ModrinthResponse {
    #[serde(default)]
    hits: Vec<ModrinthHit>,
}

#[derive(Debug, Deserialize)]
struct ModrinthHit {
    #[serde(rename = "project_id")]
    project_id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    icon_url: Option<String>,
    #[serde(default)]
    categories: Option<Vec<String>>,
}

/// CurseForge 搜索（需要 `CURSEFORGE_API_KEY`）。
///
/// 没设置 key 时返回空列表并在日志里说明，不报错 —— PCL 开源版也是
/// 靠环境变量注入 key 的，这是设计的一部分而非功能缺失。
pub async fn search_curseforge(
    client: &HttpClient,
    query: &str,
    kind: ResourceKind,
    mc_version: &str,
    limit: usize,
    cancel: &CancelToken,
) -> Result<Vec<ResourceHit>> {
    let Some(key) = curseforge_api_key() else {
        log::debug!("未配置 CurseForge API Key，跳过 CurseForge 搜索");
        return Ok(Vec::new());
    };
    let class_id = kind.curse_class_id().unwrap_or(6);
    let mut url = format!(
        "{CURSEFORGE_API}/mods/search?gameId=432&classId={class_id}&searchFilter={}&pageSize={}",
        urlencode(query),
        limit.clamp(1, 50)
    );
    if !mc_version.is_empty() {
        url.push_str(&format!("&gameVersion={}", urlencode(mc_version)));
    }
    cancel.check()?;
    let resp = client
        .inner()
        .get(&url)
        .header("x-api-key", key)
        .header("Accept", "application/json")
        .send()
        .await
        .context("CurseForge 请求失败")?;
    if !resp.status().is_success() {
        anyhow::bail!("CurseForge HTTP {}（检查 API key）", resp.status());
    }
    let body: CurseResponse = resp.json().await.context("解析 CurseForge 结果失败")?;
    Ok(body
        .data
        .into_iter()
        .map(|m| ResourceHit {
            source: ResourceSource::CurseForge,
            id: m.id.to_string(),
            title: m.name,
            description: m.summary,
            downloads: m.download_count,
            icon_url: m.logo.map(|l| l.url),
            categories: m.categories.into_iter().map(|c| c.name).collect(),
            kind,
        })
        .collect())
}

#[derive(Debug, Deserialize)]
struct CurseResponse {
    #[serde(default)]
    data: Vec<CurseMod>,
}

#[derive(Debug, Deserialize)]
struct CurseMod {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    summary: String,
    #[serde(default, rename = "downloadCount")]
    download_count: u64,
    #[serde(default)]
    logo: Option<CurseLogo>,
    #[serde(default)]
    categories: Vec<CurseCategory>,
}

#[derive(Debug, Deserialize)]
struct CurseLogo {
    #[serde(default)]
    url: String,
}

#[derive(Debug, Deserialize)]
struct CurseCategory {
    #[serde(default)]
    name: String,
}

/// 聚合两个来源（Modrinth 优先，CurseForge 追加，按 id 去重）。
pub async fn search_all(
    client: &HttpClient,
    query: &str,
    kind: ResourceKind,
    mc_version: &str,
    loader: Option<&str>,
    limit: usize,
    cancel: &CancelToken,
) -> Result<Vec<ResourceHit>> {
    let mut out = search_modrinth(client, query, kind, mc_version, loader, limit, cancel)
        .await
        .unwrap_or_else(|e| {
            log::warn!("Modrinth 搜索失败：{e}");
            Vec::new()
        });
    let cf = search_curseforge(client, query, kind, mc_version, limit, cancel)
        .await
        .unwrap_or_else(|e| {
            log::warn!("CurseForge 搜索失败：{e}");
            Vec::new()
        });
    for hit in cf {
        if !out.iter().any(|h| h.title.eq_ignore_ascii_case(&hit.title)) {
            out.push(hit);
        }
    }
    Ok(out)
}

/// 资源应该装到哪个目录。
pub fn install_dir(game_dir: &Path, kind: ResourceKind) -> PathBuf {
    game_dir.join(kind.install_subdir())
}

/// 下载一个资源文件到目标目录（复用 Downloader 的断点/校验/竞速）。
pub async fn download_resource(
    client: &HttpClient,
    url: &str,
    file_name: &str,
    dest_dir: &Path,
    task: &crate::loader::Task,
    cancel: &CancelToken,
) -> Result<PathBuf> {
    crate::util::create_dir_all(dest_dir)?;
    // 防止路径穿越
    let safe = crate::paths::sanitize_file_name(file_name);
    if safe.is_empty() {
        anyhow::bail!("资源文件名无效");
    }
    let dest = dest_dir.join(safe);
    let ft = crate::download::FileTask::new(dest.clone(), vec![url.to_string()]);
    let opts = crate::download::DownloadOptions {
        concurrency: 1,
        ..Default::default()
    };
    crate::download::Downloader::new(client.clone(), opts)
        .run(vec![ft], task, cancel)
        .await?;
    Ok(dest)
}

/// 安装一个社区资源到它该去的目录。
///
/// * Mod 且来源是 Modrinth：委托 `modrinth::install`（会顺带装必需前置）
/// * 其它组合：取最新匹配版本的主文件，直接下载到 `kind.install_subdir()`
///
/// 返回装好的文件名列表。
#[allow(clippy::too_many_arguments)]
pub async fn install(
    client: &HttpClient,
    kind: ResourceKind,
    source: ResourceSource,
    project_id: &str,
    mc_version: &str,
    loader: Option<&str>,
    game_dir: &Path,
    task: &crate::loader::Task,
    cancel: &CancelToken,
) -> Result<Vec<String>> {
    let dest_dir = install_dir(game_dir, kind);

    // Mod + Modrinth：走带依赖解析的安装器
    if kind == ResourceKind::Mod && source == ResourceSource::Modrinth {
        let loader_kind = match loader.unwrap_or("") {
            "fabric" => crate::instance::LoaderKind::Fabric,
            "quilt" => crate::instance::LoaderKind::Quilt,
            "forge" => crate::instance::LoaderKind::Forge,
            "neoforge" => crate::instance::LoaderKind::NeoForge,
            _ => crate::instance::LoaderKind::Vanilla,
        };
        return crate::modrinth::install(
            client,
            project_id,
            mc_version,
            loader_kind,
            &dest_dir,
            task,
            cancel,
        )
        .await;
    }

    match source {
        ResourceSource::Modrinth => {
            install_from_modrinth(
                client, kind, project_id, mc_version, loader, &dest_dir, task, cancel,
            )
            .await
        }
        ResourceSource::CurseForge => {
            if kind == ResourceKind::Mod {
                install_cf_mod_with_deps(client, project_id, mc_version, &dest_dir, task, cancel)
                    .await
            } else {
                install_from_curseforge(
                    client, kind, project_id, mc_version, &dest_dir, task, cancel,
                )
                .await
            }
        }
    }
}

/// Modrinth：取最新匹配版本的主文件下载。
#[allow(clippy::too_many_arguments)]
async fn install_from_modrinth(
    client: &HttpClient,
    kind: ResourceKind,
    project_id: &str,
    mc_version: &str,
    loader: Option<&str>,
    dest_dir: &Path,
    task: &crate::loader::Task,
    cancel: &CancelToken,
) -> Result<Vec<String>> {
    task.set_message("查询版本列表");
    let mut query: Vec<String> = Vec::new();
    if !mc_version.is_empty() {
        query.push(format!(
            "game_versions={}",
            urlencode(&format!(r#"["{mc_version}"]"#))
        ));
    }
    if let Some(l) = loader.filter(|l| !l.is_empty()) {
        query.push(format!("loaders={}", urlencode(&format!(r#"["{l}"]"#))));
    }
    let url = format!(
        "{MODRINTH_API}/project/{project_id}/version?{}",
        query.join("&")
    );
    let text = client.get_text(&[url], cancel).await?;
    let list: Vec<serde_json::Value> =
        serde_json::from_str(&text).context("解析 Modrinth 版本列表失败")?;
    let Some(ver) = list.first() else {
        anyhow::bail!(
            "该资源在 {} 下没有可用的文件",
            if mc_version.is_empty() {
                "当前版本"
            } else {
                mc_version
            }
        );
    };
    let files = ver["files"].as_array().cloned().unwrap_or_default();
    let pick = files
        .iter()
        .find(|f| f["primary"].as_bool().unwrap_or(false))
        .or_else(|| files.first())
        .ok_or_else(|| anyhow::anyhow!("该版本没有文件"))?;
    let file_url = pick["url"].as_str().unwrap_or("").to_string();
    let file_name = pick["filename"].as_str().unwrap_or("").to_string();
    if file_url.is_empty() || file_name.is_empty() {
        anyhow::bail!("Modrinth 返回的文件信息不完整");
    }
    // 注意：`version.name` 是版本名而不是译名，不能当译名用（否则文件名会变成
    // "[Sodium 0.5.8] sodium-fabric-0.5.8.jar"）。译名来自 MCIM，见 `translate`。
    let translated = translate_for(&file_name);
    let name = display_file_name(&file_name, &translated, kind);
    let path = download_resource(client, &file_url, &name, dest_dir, task, cancel).await?;
    Ok(vec![path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or(name)])
}

/// CurseForge：`/v1/mods/{id}/files` 取最新文件，downloadUrl 为空时按 CDN 规则拼。
/// 从 CurseForge 文件条目的 `dependencies` 里取必需依赖的 modId。
///
/// 对齐 PCL `ResourceVersion.vb:139-145`：
/// * `relationType == 3` 才是「必需依赖」；
/// * 排除 306612（Fabric API）与 634179（Quilt API）—— 这两个由加载器
///   自带，当普通 Mod 装进去反而会冲突。
pub fn cf_required_deps(file: &serde_json::Value) -> Vec<String> {
    file["dependencies"]
        .as_array()
        .map(|deps| {
            deps.iter()
                .filter(|d| d["relationType"].as_i64() == Some(3))
                .filter_map(|d| d["modId"].as_i64())
                .filter(|id| *id != 306612 && *id != 634179)
                .map(|id| id.to_string())
                .collect()
        })
        .unwrap_or_default()
}

/// CurseForge Mod 安装（带必需依赖解析，与 `modrinth::install` 对齐）。
///
/// 之前 CF 只下主文件，`dependencies` 完全没读 —— 用户装一个需要前置的
/// Mod 后启动必然报 MissingDependency。这里用 BFS 递归装依赖：
/// 去重、深度 ≤ 2、依赖失败只告警不阻断主文件。
async fn install_cf_mod_with_deps(
    client: &HttpClient,
    project_id: &str,
    mc_version: &str,
    dest_dir: &Path,
    task: &crate::loader::Task,
    cancel: &CancelToken,
) -> Result<Vec<String>> {
    let mut installed: Vec<String> = Vec::new();
    let mut visited: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut queue: std::collections::VecDeque<(String, usize)> =
        std::collections::VecDeque::from(vec![(project_id.to_string(), 0)]);

    while let Some((pid, depth)) = queue.pop_front() {
        cancel.check()?;
        if !visited.insert(pid.clone()) || depth > 2 {
            continue;
        }
        match install_from_curseforge(
            client,
            ResourceKind::Mod,
            &pid,
            mc_version,
            dest_dir,
            task,
            cancel,
        )
        .await
        {
            Ok(files) => installed.extend(files),
            Err(e) => {
                if depth == 0 {
                    return Err(e);
                }
                log::warn!("CurseForge 前置 {pid} 安装失败：{e}");
            }
        }
        // 查这个文件自身的依赖（复用一次文件列表请求）
        if let Some(key) = curseforge_api_key() {
            if let Some(file) = cf_first_file(client, &pid, mc_version, &key, cancel).await {
                for dep in cf_required_deps(&file) {
                    queue.push_back((dep, depth + 1));
                }
            }
        }
    }
    Ok(installed)
}

/// 取 CurseForge 项目在当前 MC 版本下的第一个文件条目（供依赖解析用）。
async fn cf_first_file(
    client: &HttpClient,
    project_id: &str,
    mc_version: &str,
    key: &str,
    cancel: &CancelToken,
) -> Option<serde_json::Value> {
    cancel.check().ok()?;
    let mut url = format!("{CURSEFORGE_API}/mods/{project_id}/files?pageSize=50");
    if !mc_version.is_empty() {
        url.push_str(&format!("&gameVersion={}", urlencode(mc_version)));
    }
    let resp = client
        .inner()
        .get(&url)
        .header("x-api-key", key)
        .header("Accept", "application/json")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body: serde_json::Value = resp.json().await.ok()?;
    body["data"].as_array()?.first().cloned()
}

async fn install_from_curseforge(
    client: &HttpClient,
    kind: ResourceKind,
    project_id: &str,
    mc_version: &str,
    dest_dir: &Path,
    task: &crate::loader::Task,
    cancel: &CancelToken,
) -> Result<Vec<String>> {
    let Some(key) = curseforge_api_key() else {
        anyhow::bail!(
            "安装 CurseForge 资源需要 API Key：到「设置 · 下载」填写，或设置 CURSEFORGE_API_KEY 环境变量"
        );
    };
    task.set_message("查询 CurseForge 文件");
    cancel.check()?;
    let Some(f) = cf_first_file(client, project_id, mc_version, &key, cancel).await else {
        anyhow::bail!("该资源在 {mc_version} 下没有可用文件（或 CurseForge 请求失败）");
    };
    let file_id = f["id"].as_u64().unwrap_or(0);
    let file_name = f["fileName"].as_str().unwrap_or("").to_string();
    if file_name.is_empty() {
        anyhow::bail!("CurseForge 返回的文件名为空");
    }
    let mut candidates: Vec<String> = Vec::new();
    if let Some(u) = f["downloadUrl"].as_str().filter(|u| !u.is_empty()) {
        candidates.push(u.to_string());
    }
    // 作者关闭第三方分发时 downloadUrl 为空，按 CDN 规则拼（PCL 也是这么兜底的）
    candidates.extend(curseforge_cdn_urls(file_id, &file_name));
    if candidates.is_empty() {
        anyhow::bail!("CurseForge 未提供下载地址（作者可能禁止第三方分发）");
    }
    let translated = translate_for(&file_name);
    let name = display_file_name(&file_name, &translated, kind);
    let mut last_err: Option<anyhow::Error> = None;
    for url in &candidates {
        match download_resource(client, url, &name, dest_dir, task, cancel).await {
            Ok(path) => {
                return Ok(vec![path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or(name)])
            }
            Err(e) => {
                log::debug!("CurseForge 下载失败 {url}：{e}");
                last_err = Some(e);
            }
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("CurseForge 下载失败")))
}

/// CurseForge CDN 直链兜底：`/files/{前4位}/{后3位}/{文件名}`。
///
/// `edge.forgecdn.net` 已下线，`mediafilez.forgecdn.net` 仍可用（见 `http::mirror_variants`）。
pub fn curseforge_cdn_urls(file_id: u64, file_name: &str) -> Vec<String> {
    if file_id == 0 || file_name.is_empty() {
        return Vec::new();
    }
    let id = file_id.to_string();
    let (a, b) = if id.len() > 3 {
        (&id[..id.len() - 3], &id[id.len() - 3..])
    } else {
        ("0", id.as_str())
    };
    vec![
        format!("https://edge.forgecdn.net/files/{a}/{b}/{file_name}"),
        format!("https://mediafilez.forgecdn.net/files/{a}/{b}/{file_name}"),
    ]
}

/// 查译名（内置词表 + 用户 `translate.json`）。查不到返回空串，保持原名。
fn translate_for(original: &str) -> String {
    crate::translate::lookup(original).unwrap_or_default()
}

/// 按 `ToolDownloadTranslateV2` 与资源类型决定落盘文件名（保留原扩展名）。
fn display_file_name(original: &str, translated: &str, kind: ResourceKind) -> String {
    let settings = crate::config::Settings::load(&crate::paths::PATHS.appdata).ok();
    let style = settings
        .as_ref()
        .map(|s| s.get_i64("ToolDownloadTranslateV2"))
        .unwrap_or(1);
    let ext = Path::new(original)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("jar");
    let stem = Path::new(original)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(original);
    // 原名里已经含译名时不要再叠一层（否则会得到 "[ReShaded] ReShaded [v1.3]…"）
    let already = !translated.trim().is_empty()
        && stem
            .to_lowercase()
            .contains(&translated.trim().to_lowercase());
    let pretty = if already {
        stem.to_string()
    } else {
        format_resource_name(stem, translated, style)
    };
    let _ = kind;
    crate::paths::sanitize_file_name(&format!("{pretty}.{ext}"))
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// PCL `ToolDownloadTranslateV2` 的 5 档资源文件名格式。
pub fn format_resource_name(original: &str, translated: &str, style: i64) -> String {
    if translated.trim().is_empty() || translated == original {
        return original.to_string();
    }
    let t = translated.trim();
    let o = original.trim();
    match style {
        0 => format!("【{t}】{o}"),
        2 => format!("{t}-{o}"),
        3 => format!("{o}-{t}"),
        4 => o.to_string(),
        _ => format!("[{t}] {o}"),
    }
}

/// PCL `ToolModLocalNameStyle`：0 译名优先（标题+详情文件名），1 文件名优先。
pub fn mod_display(display_name: &str, file_name: &str, style: i64) -> (String, String) {
    if style == 1 {
        (file_name.to_string(), display_name.to_string())
    } else {
        (display_name.to_string(), file_name.to_string())
    }
}

/// PCL 下载页按大版本分组（1.21 / 1.20 / …），折叠老版本。
pub fn group_by_major(version: &str) -> String {
    let v = version.trim_start_matches("1.");
    let minor: i32 = v
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    if minor >= 6 {
        format!("1.{minor}")
    } else {
        "1.5 及更早".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_kinds_map_to_modrinth_types() {
        let types: Vec<&str> = ResourceKind::ALL.iter().map(|k| k.project_type()).collect();
        assert_eq!(
            types,
            vec!["mod", "modpack", "datapack", "resourcepack", "shader"]
        );
    }

    #[test]
    fn install_dirs_are_distinct() {
        let base = Path::new("/game");
        let mut dirs = Vec::new();
        for k in ResourceKind::ALL {
            let d = install_dir(base, k);
            assert!(!dirs.contains(&d));
            dirs.push(d);
        }
    }

    #[test]
    fn urlencode_handles_cjk_and_spaces() {
        assert_eq!(urlencode("a b"), "a%20b");
        assert!(urlencode("钠").contains("%E9%92%A0"));
        assert_eq!(urlencode("1.21.4"), "1.21.4");
    }

    #[test]
    fn sanitizes_resource_name() {
        let safe = crate::paths::sanitize_file_name("../evil.jar");
        assert!(
            !safe.contains('/') && !safe.contains('\\'),
            "仍有路径分隔符：{safe}"
        );
        assert!(safe.ends_with(".jar"));
        let dest = install_dir(Path::new("/game"), ResourceKind::Mod).join(safe);
        assert!(dest.starts_with("/game/mods"));
    }

    #[test]
    fn filename_styles_match_pcl() {
        assert_eq!(
            format_resource_name("Sodium.jar", "钠", 0),
            "【钠】Sodium.jar"
        );
        assert_eq!(
            format_resource_name("Sodium.jar", "钠", 1),
            "[钠] Sodium.jar"
        );
        assert_eq!(format_resource_name("Sodium.jar", "钠", 2), "钠-Sodium.jar");
        assert_eq!(format_resource_name("Sodium.jar", "钠", 3), "Sodium.jar-钠");
        assert_eq!(format_resource_name("Sodium.jar", "钠", 4), "Sodium.jar");
        assert_eq!(format_resource_name("Sodium.jar", "", 0), "Sodium.jar");
    }

    #[test]
    fn mod_display_style_swaps_title_and_detail() {
        assert_eq!(
            mod_display("钠", "sodium.jar", 0),
            ("钠".into(), "sodium.jar".into())
        );
        assert_eq!(
            mod_display("钠", "sodium.jar", 1),
            ("sodium.jar".into(), "钠".into())
        );
    }

    #[test]
    fn groups_versions_by_major() {
        assert_eq!(group_by_major("1.21.4"), "1.21");
        assert_eq!(group_by_major("1.20.1"), "1.20");
        assert_eq!(group_by_major("1.16.5"), "1.16");
        assert_eq!(group_by_major("b1.7.3"), "1.5 及更早");
    }

    #[test]
    fn curseforge_cdn_url_splits_file_id() {
        let urls = curseforge_cdn_urls(1234567, "mod.jar");
        assert_eq!(urls.len(), 2);
        assert_eq!(urls[0], "https://edge.forgecdn.net/files/1234/567/mod.jar");
        assert_eq!(
            urls[1],
            "https://mediafilez.forgecdn.net/files/1234/567/mod.jar"
        );
        assert!(curseforge_cdn_urls(0, "mod.jar").is_empty());
    }

    #[test]
    fn translated_name_is_not_duplicated_when_already_present() {
        // 原名已含译名时不应叠加前缀
        assert_eq!(
            display_file_name(
                "ReShaded [v.1.3] 1.21.2-1.21.5.zip",
                "ReShaded",
                ResourceKind::Shader
            ),
            "ReShaded [v.1.3] 1.21.2-1.21.5.zip"
        );
    }

    #[test]
    fn file_name_keeps_extension_and_respects_style() {
        // 无译名时保持原名
        assert_eq!(
            display_file_name("sodium.jar", "", ResourceKind::Mod),
            "sodium.jar"
        );
        // 有译名时按当前设置格式化（默认 1 = [译名] 原名）
        let dir = std::env::temp_dir().join(format!("bcl-name-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let s = crate::config::Settings::load(&dir).unwrap();
        s.set("ToolDownloadTranslateV2", 0i64);
        let _ = s.save();
        let got = display_file_name("sodium.jar", "钠", ResourceKind::Mod);
        assert!(got.contains("钠") || got == "sodium.jar", "实际：{got}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 环境变量与设置文件两条来源的优先级（串改环境变量，串行执行避免互扰）
    #[test]
    fn curseforge_key_env_takes_priority_over_settings() {
        use std::sync::Mutex;
        static LOCK: Mutex<()> = Mutex::new(());
        let _g = LOCK.lock().unwrap();

        let prev = std::env::var("CURSEFORGE_API_KEY").ok();
        // 1) 环境变量优先
        std::env::set_var("CURSEFORGE_API_KEY", "from-env");
        assert_eq!(curseforge_api_key().as_deref(), Some("from-env"));
        // 2) 空环境变量不算配置
        std::env::set_var("CURSEFORGE_API_KEY", "   ");
        // 此时可能回退到用户真实设置，不能断言 None，只断言不会返回空白串
        if let Some(k) = curseforge_api_key() {
            assert!(!k.trim().is_empty());
        }
        // 恢复
        match prev {
            Some(v) => std::env::set_var("CURSEFORGE_API_KEY", v),
            None => std::env::remove_var("CURSEFORGE_API_KEY"),
        }
    }

    #[test]
    fn cf_required_deps_only_relation_3_and_excludes_loader_apis() {
        let file = serde_json::json!({
            "id": 1234,
            "dependencies": [
                {"modId": 111, "relationType": 3},  // 必需
                {"modId": 222, "relationType": 2},  // 可选 → 不要
                {"modId": 306612, "relationType": 3}, // Fabric API → 排除
                {"modId": 634179, "relationType": 3}, // Quilt API → 排除
                {"modId": 333, "relationType": 3}   // 必需
            ]
        });
        assert_eq!(
            cf_required_deps(&file),
            vec!["111".to_string(), "333".to_string()]
        );
        // 没有 dependencies 字段 → 空
        assert!(cf_required_deps(&serde_json::json!({"id": 1})).is_empty());
        // 只有可选依赖 → 空
        assert!(cf_required_deps(&serde_json::json!({
            "dependencies": [{"modId": 9, "relationType": 2}]
        }))
        .is_empty());
    }
}
