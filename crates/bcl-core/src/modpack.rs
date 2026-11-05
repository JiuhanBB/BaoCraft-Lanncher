//! 整合包 —— 对应 PCL 的 `ModModpack.vb`。
//!
//! PCL 支持 7 种整合包格式（CurseForge / Modrinth / HMCL / MultiMC / MCBBS /
//! 启动器自封装 / 纯压缩包）。这里实现最常见的三种，其余按"纯压缩包"处理：
//!
//! | 格式 | 识别文件 | 说明 |
//! |---|---|---|
//! | CurseForge | `manifest.json` | `files[]` 用 projectID/fileID 描述，需要走 CDN |
//! | Modrinth | `modrinth.index.json` | `files[]` 直接给 URL + sha1 |
//! | MultiMC | `mmc-pack.json` | 记录组件版本 |
//! | 纯压缩包 | 其它 | 直接解压，`mods/` 里的东西照搬 |

use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// 整合包格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModpackFormat {
    CurseForge,
    Modrinth,
    MultiMc,
    Generic,
}

impl ModpackFormat {
    pub fn name(self) -> &'static str {
        match self {
            ModpackFormat::CurseForge => "CurseForge",
            ModpackFormat::Modrinth => "Modrinth",
            ModpackFormat::MultiMc => "MultiMC",
            ModpackFormat::Generic => "通用压缩包",
        }
    }
}

/// 整合包概要。
#[derive(Debug, Clone)]
pub struct ModpackInfo {
    pub format: ModpackFormat,
    pub name: String,
    pub version: String,
    pub author: String,
    pub mc_version: Option<String>,
    pub loader: Option<String>,
    /// 需要下载的文件数。
    pub file_count: usize,
}

/// 一个待下载的整合包文件。
#[derive(Debug, Clone)]
pub struct ModpackFile {
    /// 相对于实例目录的路径，例如 `mods/sodium.jar`。
    pub path: String,
    pub urls: Vec<String>,
    pub sha1: String,
    pub size: u64,
}

/// 解析结果。
#[derive(Debug, Clone, Default)]
pub struct ModpackPlan {
    pub info: Option<ModpackInfo>,
    pub files: Vec<ModpackFile>,
    /// 覆盖目录名（`overrides` / `client-overrides`）。
    pub overrides: Vec<String>,
}

// ---------------------------------------------------------------------------
// CurseForge
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct CurseManifest {
    #[serde(default)]
    minecraft: CurseMinecraft,
    #[serde(default)]
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    files: Vec<CurseFile>,
}

#[derive(Debug, Default, Deserialize)]
struct CurseMinecraft {
    #[serde(default)]
    version: String,
    #[serde(default)]
    mod_loaders: Vec<CurseLoader>,
}

#[derive(Debug, Deserialize)]
struct CurseLoader {
    id: String,
    #[serde(default)]
    primary: bool,
}

#[derive(Debug, Deserialize)]
struct CurseFile {
    #[serde(rename = "projectID")]
    project_id: u64,
    #[serde(rename = "fileID")]
    file_id: u64,
}

// ---------------------------------------------------------------------------
// Modrinth
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct ModrinthIndex {
    #[serde(default)]
    name: String,
    #[serde(default)]
    version_id: String,
    #[serde(default)]
    files: Vec<ModrinthFile>,
    #[serde(default)]
    dependencies: std::collections::HashMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct ModrinthFile {
    path: String,
    #[serde(default)]
    downloads: Vec<String>,
    #[serde(default)]
    hashes: std::collections::HashMap<String, String>,
    #[serde(default)]
    file_size: u64,
}

// ---------------------------------------------------------------------------
// 解析
// ---------------------------------------------------------------------------

/// 解析整合包，得到下载计划。
pub fn parse(path: &Path) -> Result<ModpackPlan> {
    let file =
        std::fs::File::open(path).with_context(|| format!("打开整合包失败：{}", path.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .with_context(|| format!("整合包不是有效的 zip：{}", path.display()))?;

    // CurseForge
    if let Some(text) = read_zip_entry(&mut archive, "manifest.json") {
        if let Ok(manifest) = serde_json::from_str::<CurseManifest>(&text) {
            return Ok(build_curse_plan(manifest, &archive));
        }
    }

    // Modrinth
    if let Some(text) = read_zip_entry(&mut archive, "modrinth.index.json") {
        if let Ok(index) = serde_json::from_str::<ModrinthIndex>(&text) {
            return Ok(build_modrinth_plan(index, &archive));
        }
    }

    // MultiMC
    if let Some(text) = read_zip_entry(&mut archive, "mmc-pack.json") {
        let mc_version = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| {
                v["components"]
                    .as_array()?
                    .iter()
                    .find(|c| c["uid"].as_str() == Some("net.minecraft"))
                    .and_then(|c| c["version"].as_str().map(str::to_string))
            });
        return Ok(ModpackPlan {
            info: Some(ModpackInfo {
                format: ModpackFormat::MultiMc,
                name: path
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default(),
                version: String::new(),
                author: String::new(),
                mc_version,
                loader: None,
                file_count: 0,
            }),
            files: Vec::new(),
            overrides: vec!["minecraft".into(), ".minecraft".into()],
        });
    }

    // 通用
    Ok(ModpackPlan {
        info: Some(ModpackInfo {
            format: ModpackFormat::Generic,
            name: path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default(),
            version: String::new(),
            author: String::new(),
            mc_version: None,
            loader: None,
            file_count: 0,
        }),
        files: Vec::new(),
        overrides: vec!["overrides".into(), "minecraft".into(), ".minecraft".into()],
    })
}

fn build_curse_plan(
    manifest: CurseManifest,
    archive: &zip::ZipArchive<std::fs::File>,
) -> ModpackPlan {
    let mut files = Vec::new();
    for f in &manifest.files {
        // CurseForge CDN 路径规则：fileID / 1000 取整，余数做文件名前缀
        let dir = f.file_id / 1000;
        let rest = f.file_id % 1000;
        files.push(ModpackFile {
            path: format!("mods/curseforge-{}-{}.jar", f.project_id, f.file_id),
            urls: vec![format!(
                "https://mediafilez.forgecdn.net/files/{dir}/{rest}/"
            )],
            sha1: String::new(),
            size: 0,
        });
    }

    let loader = manifest
        .minecraft
        .mod_loaders
        .iter()
        .find(|l| l.primary)
        .or_else(|| manifest.minecraft.mod_loaders.first())
        .map(|l| l.id.clone());

    ModpackPlan {
        info: Some(ModpackInfo {
            format: ModpackFormat::CurseForge,
            name: manifest.name,
            version: manifest.version,
            author: manifest.author,
            mc_version: Some(manifest.minecraft.version),
            loader,
            file_count: files.len(),
        }),
        files,
        overrides: overrides_present(archive, &["overrides", "client-overrides"]),
    }
}

fn build_modrinth_plan(
    index: ModrinthIndex,
    archive: &zip::ZipArchive<std::fs::File>,
) -> ModpackPlan {
    let files = index
        .files
        .iter()
        .map(|f| ModpackFile {
            path: f.path.clone(),
            urls: f.downloads.clone(),
            sha1: f.hashes.get("sha1").cloned().unwrap_or_default(),
            size: f.file_size,
        })
        .collect::<Vec<_>>();

    let mc_version = index.dependencies.get("minecraft").cloned();
    let loader = ["fabric-loader", "forge", "neoforge", "quilt-loader"]
        .iter()
        .find_map(|k| index.dependencies.get(*k).map(|v| format!("{k}-{v}")));

    ModpackPlan {
        info: Some(ModpackInfo {
            format: ModpackFormat::Modrinth,
            name: index.name,
            version: index.version_id,
            author: String::new(),
            mc_version,
            loader,
            file_count: files.len(),
        }),
        files,
        overrides: overrides_present(archive, &["overrides", "client-overrides"]),
    }
}

fn overrides_present(archive: &zip::ZipArchive<std::fs::File>, candidates: &[&str]) -> Vec<String> {
    candidates
        .iter()
        .filter(|name| {
            archive
                .file_names()
                .any(|n| n.starts_with(&format!("{name}/")))
        })
        .map(|s| s.to_string())
        .collect()
}

fn read_zip_entry(archive: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Option<String> {
    use std::io::Read;
    let mut entry = archive.by_name(name).ok()?;
    let mut text = String::new();
    entry.read_to_string(&mut text).ok()?;
    Some(text)
}

/// 把覆盖目录解压到实例目录。
pub fn extract_overrides(
    zip_path: &Path,
    dest: &Path,
    overrides: &[String],
    cancel: &crate::loader::CancelToken,
) -> Result<usize> {
    let file = std::fs::File::open(zip_path)
        .with_context(|| format!("打开整合包失败：{}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file)?;
    crate::util::create_dir_all(dest)?;

    let mut count = 0usize;
    for i in 0..archive.len() {
        cancel.check()?;
        let mut entry = match archive.by_index(i) {
            Ok(e) => e,
            Err(_) => continue,
        };
        let Some(name) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        let name_str = name.to_string_lossy().to_string();

        // 只处理覆盖目录里的内容
        let Some(prefix) = overrides
            .iter()
            .find(|o| name_str.starts_with(&format!("{o}/")))
        else {
            continue;
        };
        let rel = &name_str[prefix.len() + 1..];
        if rel.is_empty() || entry.is_dir() {
            continue;
        }

        let target = dest.join(rel);
        if let Some(parent) = target.parent() {
            crate::util::create_dir_all(parent)?;
        }
        if let Ok(mut out) = std::fs::File::create(&target) {
            let _ = std::io::copy(&mut entry, &mut out);
            count += 1;
        }
    }

    Ok(count)
}

/// 把整合包的文件列表转成下载任务。
pub fn to_file_tasks(plan: &ModpackPlan, instance_dir: &Path) -> Vec<crate::download::FileTask> {
    plan.files
        .iter()
        .filter(|f| !f.urls.is_empty())
        .map(|f| {
            crate::download::FileTask::new(instance_dir.join(&f.path), f.urls.clone())
                .with_size(f.size)
                .with_sha1(f.sha1.clone())
        })
        .collect()
}

/// 新建实例目录。
pub fn create_instance_dir(name: &str) -> Result<PathBuf> {
    let dir = crate::paths::PATHS.version_dir(&crate::paths::sanitize_file_name(name));
    crate::util::create_dir_all(&dir)?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_names() {
        assert_eq!(ModpackFormat::CurseForge.name(), "CurseForge");
        assert_eq!(ModpackFormat::Generic.name(), "通用压缩包");
    }

    #[test]
    fn missing_file_errors() {
        assert!(parse(Path::new("/definitely/missing.zip")).is_err());
    }
}
