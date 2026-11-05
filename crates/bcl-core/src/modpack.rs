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
#[serde(rename_all = "camelCase")]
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
#[serde(rename_all = "camelCase")]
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
        // CDN 直链需要文件名，而文件名只能通过 CurseForge API（要 key）拿到。
        // 这里改用官方 download 端点，它会 302 到真实 CDN 地址，不需要 key。
        files.push(ModpackFile {
            path: format!("mods/{}-{}.jar", f.project_id, f.file_id),
            urls: vec![format!(
                "https://www.curseforge.com/api/v1/mods/{}/files/{}/download",
                f.project_id, f.file_id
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
            urls: crate::http::mirror_variants_all(&f.downloads),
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
    fn parses_loader_strings() {
        use crate::instance::LoaderKind;
        assert_eq!(
            parse_loader_string("fabric-loader-0.15.7"),
            Some((LoaderKind::Fabric, "0.15.7".to_string()))
        );
        assert_eq!(
            parse_loader_string("quilt-loader-0.23.1"),
            Some((LoaderKind::Quilt, "0.23.1".to_string()))
        );
        assert_eq!(
            parse_loader_string("forge-47.2.0"),
            Some((LoaderKind::Forge, "47.2.0".to_string()))
        );
        assert_eq!(
            parse_loader_string("neoforge-20.4.237"),
            Some((LoaderKind::NeoForge, "20.4.237".to_string()))
        );
        assert_eq!(parse_loader_string("vanilla"), None);
        assert_eq!(parse_loader_string("fabric-loader-"), None);
    }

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

// ---------------------------------------------------------------------------
// 安装编排
// ---------------------------------------------------------------------------

use crate::http::HttpClient;
use crate::loader::CancelToken;
use crate::loader::Task;
use crate::paths::PATHS;

/// 安装结果。
#[derive(Debug, Clone)]
pub struct ModpackInstallResult {
    /// 新建的实例 id。
    pub instance_id: String,
    /// 整合包名字。
    pub name: String,
    /// 导入的模组数。
    pub mod_count: usize,
    /// 解压的覆盖文件数。
    pub override_count: usize,
    /// 下载失败的文件数。
    pub failed_count: usize,
}

/// 把 `"fabric-loader-0.15.7"` / `"forge-47.2.0"` 这类字符串拆成加载器 + 版本。
///
/// 注意前缀顺序：`fabric-loader` 必须排在 `fabric` 之前，否则会被短前缀吃掉；
/// 另外前缀匹配上但版本号不合法时直接判负，不能继续尝试更短的前缀。
pub fn parse_loader_string(raw: &str) -> Option<(crate::instance::LoaderKind, String)> {
    use crate::instance::LoaderKind;

    let lower = raw.trim().to_lowercase();
    let pairs: [(&str, LoaderKind); 6] = [
        ("fabric-loader", LoaderKind::Fabric),
        ("quilt-loader", LoaderKind::Quilt),
        ("neoforge", LoaderKind::NeoForge),
        ("forge", LoaderKind::Forge),
        ("fabric", LoaderKind::Fabric),
        ("quilt", LoaderKind::Quilt),
    ];

    for (key, kind) in pairs {
        if let Some(rest) = lower.strip_prefix(key) {
            let version = rest.trim_start_matches(['-', '_', ' ']).trim().to_string();
            let looks_like_version = version
                .chars()
                .next()
                .map(|c| c.is_ascii_digit())
                .unwrap_or(false);
            return if looks_like_version {
                Some((kind, version))
            } else {
                None
            };
        }
    }
    None
}

/// 完整导入一个整合包。
///
/// 流程与 PCL 的 `ModModpack` 一致：
/// 1. 解析清单，拿到游戏版本与加载器；
/// 2. 缺原版就装原版；
/// 3. 有加载器就装加载器；
/// 4. 按需要把实例复制成整合包名字；
/// 5. 下载清单里的模组；
/// 6. 解压 `overrides/`。
pub async fn install(
    client: &HttpClient,
    java: Option<&std::path::Path>,
    archive: &std::path::Path,
    preferred_name: Option<&str>,
    task: &Task,
    cancel: &CancelToken,
) -> anyhow::Result<ModpackInstallResult> {
    use crate::download::{DownloadOptions, Downloader};
    use crate::install::Installer;

    cancel.check()?;
    task.set_message("解析整合包");
    let plan = parse(archive)?;

    let info = plan
        .info
        .clone()
        .ok_or_else(|| anyhow::anyhow!("无法识别这个整合包的格式"))?;

    log::info!(
        "整合包：{}（{}），游戏版本 {:?}，加载器 {:?}，文件 {} 个",
        info.name,
        info.format.name(),
        info.mc_version,
        info.loader,
        plan.files.len()
    );

    // 1. 原版
    let mc_version = info
        .mc_version
        .clone()
        .ok_or_else(|| anyhow::anyhow!("整合包没有写明游戏版本，无法自动安装"))?;

    let vanilla_json = PATHS
        .version_dir(&mc_version)
        .join(format!("{mc_version}.json"));
    if !vanilla_json.is_file() {
        task.set_message(format!("安装原版 {mc_version}"));
        let installer = Installer::new(client.clone(), DownloadOptions::default());
        installer
            .install_version(&mc_version, task, cancel)
            .await
            .map_err(|e| {
                anyhow::anyhow!(
                    "安装原版 {mc_version} 失败：{}",
                    crate::error::display_error(&e)
                )
            })?;
    }

    // 2. 加载器
    let mut instance_id = mc_version.clone();
    if let Some(raw_loader) = &info.loader {
        if let Some((kind, version)) = parse_loader_string(raw_loader) {
            task.set_message(format!("安装 {}", kind.name()));
            instance_id =
                crate::loaders::install(client, java, kind, &mc_version, &version, task, cancel)
                    .await?;
        } else {
            log::warn!("无法识别的加载器标识：{raw_loader}");
        }
    }

    // 3. 复制成整合包名字
    let name = preferred_name
        .map(str::to_string)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| info.name.clone());
    let target_id = crate::paths::sanitize_file_name(&name);

    if target_id != instance_id {
        let mut candidate = target_id.clone();
        let mut suffix = 2;
        while PATHS.version_dir(&candidate).exists() {
            candidate = format!("{target_id}-{suffix}");
            suffix += 1;
        }
        task.set_message(format!("创建实例 {candidate}"));
        crate::instance::clone_instance(&instance_id, &candidate)?;
        instance_id = candidate;
    }

    let instance_dir = PATHS.version_dir(&instance_id);
    crate::util::create_dir_all(&instance_dir)?;

    // 4. 下载模组
    let tasks = to_file_tasks(&plan, &instance_dir);
    let mod_count = tasks.len();
    let mut failed_count = 0usize;
    if !tasks.is_empty() {
        task.set_message(format!("下载 {mod_count} 个文件"));
        // 整合包里常有已失效的下载链接，容忍单文件失败
        let options = DownloadOptions {
            tolerate_failures: true,
            ..Default::default()
        };
        let downloader = Downloader::new(client.clone(), options);
        let stats = downloader.run(tasks, task, cancel).await?;
        failed_count = stats.failed;
        if failed_count > 0 {
            log::warn!("有 {failed_count} 个文件下载失败，整合包可能不完整");
        }
    }

    // 5. 覆盖目录
    task.set_message("解压覆盖文件");
    let override_count = extract_overrides(archive, &instance_dir, &plan.overrides, cancel)?;

    task.set_progress(1.0);
    Ok(ModpackInstallResult {
        instance_id,
        name,
        mod_count,
        override_count,
        failed_count,
    })
}
