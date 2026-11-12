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
    let key = match std::env::var("CURSEFORGE_API_KEY") {
        Ok(k) if !k.trim().is_empty() => k,
        _ => {
            log::debug!("未设置 CURSEFORGE_API_KEY，跳过 CurseForge 搜索");
            return Ok(Vec::new());
        }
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
}
