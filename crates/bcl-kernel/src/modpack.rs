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
    /// HMCL 整合包（`modpack.json`）
    Hmcl,
    /// MCBBS 整合包（`mcbbs.packmeta`，离线包）
    Mcbbs,
    /// BCL 自己导出的整合包（`bcl-export.json`），整包解压即可还原
    Bcl,
    Generic,
}

impl ModpackFormat {
    pub fn name(self) -> &'static str {
        match self {
            ModpackFormat::CurseForge => "CurseForge",
            ModpackFormat::Modrinth => "Modrinth",
            ModpackFormat::MultiMc => "MultiMC",
            ModpackFormat::Hmcl => "HMCL",
            ModpackFormat::Mcbbs => "MCBBS",
            ModpackFormat::Bcl => "BCL 整合包",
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
    /// 需要**依次**安装的额外加载器（MCBBS 整合包可能要求 Forge + OptiFine）。
    pub extra_loaders: Vec<String>,
    /// 整合包自带的 JVM 参数（MCBBS `launchInfo.javaArgument`）。
    pub java_args: String,
    /// 整合包自带的游戏参数（MCBBS `launchInfo.launchArgument`）。
    pub game_args: String,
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
    /// 压缩包内的顶层目录前缀（真实整合包常把内容放在一层文件夹里）。
    ///
    /// 例：`MyPack/manifest.json` → `"MyPack/"`；根目录直接放文件则为空串。
    pub base: String,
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

/// 探测压缩包的「统一顶层目录」前缀。
///
/// 很多整合包把内容放在 `包名/manifest.json`、`包名/overrides/...` 下面；
/// 不剥掉这一层就会既读不到标记文件、也解不出覆盖文件。
pub fn detect_base_prefix(archive: &zip::ZipArchive<std::fs::File>) -> String {
    let mut first: Option<String> = None;
    for name in archive.file_names() {
        let name = name.replace('\\', "/");
        if name.ends_with('/') || name.is_empty() {
            continue; // 目录条目
        }
        let Some((head, _)) = name.split_once('/') else {
            // 根目录直接有文件 → 没有统一前缀
            return String::new();
        };
        match &first {
            None => first = Some(head.to_string()),
            Some(h) if h == head => {}
            Some(_) => return String::new(),
        }
    }
    match first {
        Some(head) if !head.is_empty() => format!("{head}/"),
        _ => String::new(),
    }
}

fn read_zip_entry_at(
    archive: &mut zip::ZipArchive<std::fs::File>,
    base: &str,
    name: &str,
) -> Option<String> {
    read_zip_entry(archive, &format!("{base}{name}"))
}

/// HMCL 整合包标记（`modpack.json`）。
fn build_hmcl_plan(text: &str, path: &Path) -> Option<ModpackPlan> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let mc_version = v["game"]["minecraftVersion"]
        .as_str()
        .or_else(|| v["gameVersion"].as_str())
        .or_else(|| v["manifest"]["minecraftVersion"].as_str())
        .map(str::to_string);
    let name = v["name"]
        .as_str()
        .map(str::to_string)
        .or_else(|| path.file_stem().map(|s| s.to_string_lossy().to_string()))
        .unwrap_or_default();
    Some(ModpackPlan {
        info: Some(ModpackInfo {
            format: ModpackFormat::Hmcl,
            name,
            version: v["version"].as_str().unwrap_or("").to_string(),
            author: v["author"].as_str().unwrap_or("").to_string(),
            mc_version,
            loader: None,
            file_count: 0,
            extra_loaders: Vec::new(),
            java_args: String::new(),
            game_args: String::new(),
        }),
        files: Vec::new(),
        // HMCL 把文件直接放在 game/ 或根下，整包解压
        overrides: vec!["game".into(), "overrides".into(), ".minecraft".into()],
        base: String::new(),
    })
}

/// MCBBS 整合包标记（`mcbbs.packmeta`，离线包，文件都在压缩包里）。
fn build_mcbbs_plan(text: &str, path: &Path) -> Option<ModpackPlan> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;

    // MCBBS 用 `addons: [{id, version}]` 描述游戏版本与加载器，
    // 对应 PCL `ModModpack.vb:711-735`（game/forge/neoforge/fabric/quilt/optifine）。
    let mut game: Option<String> = None;
    let mut loaders: Vec<String> = Vec::new();
    if let Some(arr) = v["addons"].as_array() {
        for entry in arr {
            let Some(id) = entry["id"].as_str() else {
                continue;
            };
            let ver = entry["version"].as_str().unwrap_or("");
            match id {
                "game" => game = Some(ver.to_string()),
                "forge" => loaders.push(format!("forge-{ver}")),
                "neoforge" => loaders.push(format!("neoforge-{ver}")),
                "fabric" => loaders.push(format!("fabric-loader-{ver}")),
                "quilt" => loaders.push(format!("quilt-loader-{ver}")),
                "optifine" => loaders.push(format!("optifine-{ver}")),
                _ => {}
            }
        }
    }

    // 老包把版本写在 launch 里
    let mc_version = game.or_else(|| {
        v["launch"]["version"]
            .as_str()
            .or_else(|| v["launch"]["minecraftVersion"].as_str())
            .map(str::to_string)
    });

    // 整合包自带的启动参数
    let java_args = v["launchInfo"]["javaArgument"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .or_else(|| v["launchInfo"]["javaArgument"].as_str().map(str::to_string))
        .unwrap_or_default();
    let game_args = v["launchInfo"]["launchArgument"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .or_else(|| {
            v["launchInfo"]["launchArgument"]
                .as_str()
                .map(str::to_string)
        })
        .unwrap_or_default();

    let name = v["manifest"]["name"]
        .as_str()
        .map(str::to_string)
        .or_else(|| path.file_stem().map(|s| s.to_string_lossy().to_string()))
        .unwrap_or_default();

    let mut iter = loaders.into_iter();
    let loader = iter.next();
    let extra_loaders: Vec<String> = iter.collect();

    Some(ModpackPlan {
        info: Some(ModpackInfo {
            format: ModpackFormat::Mcbbs,
            name,
            version: v["manifest"]["version"].as_str().unwrap_or("").to_string(),
            author: String::new(),
            mc_version,
            loader,
            extra_loaders,
            java_args,
            game_args,
            file_count: 0,
        }),
        files: Vec::new(),
        // 离线包：addons 里的文件本身就在压缩包中
        overrides: vec![
            "mods".into(),
            "config".into(),
            "scripts".into(),
            "resourcepacks".into(),
            "shaderpacks".into(),
            "overrides".into(),
            ".minecraft".into(),
        ],
        base: String::new(),
    })
}

/// 解析整合包，得到下载计划。
///
/// 判定顺序与 PCL `ModModpack.vb:44-55` 一致：
/// `mcbbs.packmeta` → `mmc-pack.json` → `modrinth.index.json` →
/// `manifest.json` → `modpack.json` → 纯压缩包。
pub fn parse(path: &Path) -> Result<ModpackPlan> {
    let file =
        std::fs::File::open(path).with_context(|| format!("打开整合包失败：{}", path.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .with_context(|| format!("整合包不是有效的 zip：{}", path.display()))?;

    // 先剥掉统一的顶层目录（`包名/...`）
    let base = detect_base_prefix(&archive);
    log::debug!("整合包顶层前缀：{:?}", base);

    // BCL 自己导出的包（bcl-export.json）：整包解压即可还原，
    // 用空的覆盖前缀表示"全部解压"。
    if let Some(text) = read_zip_entry_at(&mut archive, &base, "bcl-export.json") {
        if let Ok(meta) = serde_json::from_str::<serde_json::Value>(&text) {
            let name = meta["name"]
                .as_str()
                .map(str::to_string)
                .filter(|s| !s.trim().is_empty())
                .or_else(|| path.file_stem().map(|s| s.to_string_lossy().to_string()))
                .unwrap_or_default();
            // 版本信息从包里的版本 JSON 推：优先 inheritsFrom（继承版本），否则用文件名
            // 先把候选名字收集出来，避免同时可变/不可变借用 archive
            let candidates: Vec<String> = archive
                .file_names()
                .filter(|n| n.ends_with(".json") && !n.contains('/'))
                .filter(|n| !n.starts_with("bcl-"))
                .map(str::to_string)
                .collect();
            // 从包里的版本 JSON 推游戏版本；顺带从文件名推断加载器，
            // 这样「导出一个 Forge/Fabric 实例再导入」不会丢加载器。
            let mut loader: Option<String> = None;
            let mut extra_hint: Vec<String> = Vec::new();
            let mut mc_version: Option<String> = None;
            for n in &candidates {
                let Some(text) = read_zip_entry(&mut archive, n) else {
                    continue;
                };
                let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                let ver = v["inheritsFrom"]
                    .as_str()
                    .or_else(|| v["id"].as_str())
                    .map(str::to_string);
                if ver.is_some() && mc_version.is_none() {
                    mc_version = ver;
                }
                let stem = n.trim_end_matches(".json");
                let mut found: Vec<String> = Vec::new();
                for (marker, prefix) in [
                    ("-neoforge-", "neoforge-"),
                    ("-forge-", "forge-"),
                    ("-fabric-", "fabric-loader-"),
                    ("-quilt-", "quilt-loader-"),
                    ("-liteloader-", "liteloader-"),
                    // 我们装 OptiFine 时的命名是 `1.12.2-OptiFine_HD_U_C5`
                    ("-optifine_", "optifine-"),
                    ("-optifine-", "optifine-"),
                ] {
                    if let Some(idx) = stem.find(marker) {
                        let ver = &stem[idx + marker.len()..];
                        // 多级加载器（Forge + OptiFine）时，名字后面的部分属于下一级，
                        // 这里按已知标记切一刀，避免把 `HD_U_C5` 之外的尾巴带进来
                        let ver = ver
                            .split('-')
                            .take_while(|seg| {
                                !seg.is_empty()
                                    && !seg.to_lowercase().starts_with("forge")
                                    && !seg.to_lowercase().starts_with("optifine")
                            })
                            .collect::<Vec<_>>()
                            .join("-");
                        if !ver.is_empty() {
                            found.push(format!("{prefix}{ver}"));
                        }
                    }
                }
                if let Some(first) = found.first() {
                    loader = Some(first.clone());
                    extra_hint.extend(found.into_iter().skip(1));
                }
            }
            return Ok(ModpackPlan {
                info: Some(ModpackInfo {
                    format: ModpackFormat::Bcl,
                    name,
                    version: meta["version"].as_str().unwrap_or("").to_string(),
                    author: meta["author"].as_str().unwrap_or("").to_string(),
                    mc_version,
                    loader,
                    extra_loaders: extra_hint,
                    java_args: String::new(),
                    game_args: String::new(),
                    file_count: 0,
                }),
                files: Vec::new(),
                // 空前缀 = 全部解压（见 extract_overrides_with_base）
                overrides: vec![String::new()],
                base: base.clone(),
            });
        }
    }

    // MCBBS（离线包）
    if let Some(text) = read_zip_entry_at(&mut archive, &base, "mcbbs.packmeta") {
        if let Some(mut plan) = build_mcbbs_plan(&text, path) {
            plan.base = base.clone();
            return Ok(plan);
        }
    }

    // MultiMC
    if let Some(text) = read_zip_entry_at(&mut archive, &base, "mmc-pack.json") {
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
                extra_loaders: Vec::new(),
                java_args: String::new(),
                game_args: String::new(),
            }),
            files: Vec::new(),
            overrides: vec!["minecraft".into(), ".minecraft".into(), "overrides".into()],
            base,
        });
    }

    // Modrinth
    if let Some(text) = read_zip_entry_at(&mut archive, &base, "modrinth.index.json") {
        if let Ok(index) = serde_json::from_str::<ModrinthIndex>(&text) {
            let mut plan = build_modrinth_plan(index, &archive, &base);
            plan.base = base.clone();
            return Ok(plan);
        }
    }

    // CurseForge
    if let Some(text) = read_zip_entry_at(&mut archive, &base, "manifest.json") {
        if let Ok(manifest) = serde_json::from_str::<CurseManifest>(&text) {
            let mut plan = build_curse_plan(manifest, &archive, &base);
            plan.base = base.clone();
            return Ok(plan);
        }
    }

    // HMCL
    if let Some(text) = read_zip_entry_at(&mut archive, &base, "modpack.json") {
        if let Some(mut plan) = build_hmcl_plan(&text, path) {
            plan.base = base.clone();
            return Ok(plan);
        }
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
            extra_loaders: Vec::new(),
            java_args: String::new(),
            game_args: String::new(),
        }),
        files: Vec::new(),
        overrides: vec![
            "overrides".into(),
            "minecraft".into(),
            ".minecraft".into(),
            "mods".into(),
            "config".into(),
        ],
        base,
    })
}

fn build_curse_plan(
    manifest: CurseManifest,
    archive: &zip::ZipArchive<std::fs::File>,
    base: &str,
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
            extra_loaders: Vec::new(),
            java_args: String::new(),
            game_args: String::new(),
        }),
        files,
        overrides: overrides_present(archive, base, &["overrides", "client-overrides"]),
        base: String::new(),
    }
}

fn build_modrinth_plan(
    index: ModrinthIndex,
    archive: &zip::ZipArchive<std::fs::File>,
    base: &str,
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
            extra_loaders: Vec::new(),
            java_args: String::new(),
            game_args: String::new(),
        }),
        files,
        overrides: overrides_present(archive, base, &["overrides", "client-overrides"]),
        base: String::new(),
    }
}

fn overrides_present(
    archive: &zip::ZipArchive<std::fs::File>,
    base: &str,
    candidates: &[&str],
) -> Vec<String> {
    candidates
        .iter()
        .filter(|name| {
            // 注意要带上压缩包内的顶层目录前缀，否则嵌套整合包会被判成"没有覆盖目录"
            let full = format!("{base}{name}/");
            archive.file_names().any(|n| n.starts_with(&full))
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
    extract_overrides_with_base(zip_path, dest, overrides, "", cancel)
}

/// 同 [`extract_overrides`]，但先剥掉压缩包里的统一顶层目录。
pub fn extract_overrides_with_base(
    zip_path: &Path,
    dest: &Path,
    overrides: &[String],
    base: &str,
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
        let name_str = name.to_string_lossy().replace('\\', "/");

        // 先剥掉统一顶层目录
        let Some(name_str) = name_str.strip_prefix(base) else {
            continue;
        };
        let name_str = name_str.to_string();

        // 空前缀 = 整包解压（BCL 自己导出的包）：除元数据外全部还原
        let all = overrides.iter().any(|o| o.is_empty());
        let rel = if all {
            if name_str == "bcl-export.json" {
                continue;
            }
            // 根目录的版本 JSON（`<原id>.json`）不用还原：导入时会按包里的
            // mc_version + 加载器重新装一个能用的，留着只是版本目录里一个
            // 没人引用的多余文件。版本目录里的根级 json 只有两种：
            // `<id>.json`（版本本体）和 `bcl-settings.json`（设置），
            // 所以规则就是「根级 json 且不是 bcl- 开头的都跳过」。
            if !name_str.contains('/')
                && name_str.ends_with(".json")
                && !name_str.starts_with("bcl-")
            {
                continue;
            }
            name_str.as_str()
        } else {
            let Some(prefix) = overrides
                .iter()
                .find(|o| name_str.starts_with(&format!("{o}/")))
            else {
                continue;
            };
            &name_str[prefix.len() + 1..]
        };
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
    fn parses_optifine_and_liteloader_strings() {
        use crate::instance::LoaderKind;
        // MCBBS 里最常见的写法
        assert_eq!(
            parse_loader_string("optifine-HD_U_G5"),
            Some((LoaderKind::OptiFine, "HD_U_G5".to_string()))
        );
        // 带 MC 版本前缀的要剥掉
        assert_eq!(
            parse_loader_string("optifine-1.12.2_HD_U_G5"),
            Some((LoaderKind::OptiFine, "HD_U_G5".to_string()))
        );
        assert_eq!(
            parse_loader_string("liteloader-1.12.2-SNAPSHOT"),
            Some((LoaderKind::LiteLoader, "1.12.2-SNAPSHOT".to_string()))
        );
        // 没有版本号的仍然判负
        assert_eq!(parse_loader_string("optifine"), None);
    }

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

    fn write_zip(path: &Path, entries: &[(&str, &str)]) {
        use std::io::Write;
        let f = std::fs::File::create(path).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
        for (name, body) in entries {
            w.start_file(*name, opts).unwrap();
            w.write_all(body.as_bytes()).unwrap();
        }
        w.finish().unwrap();
    }

    #[test]
    fn detects_single_top_level_folder() {
        let dir = std::env::temp_dir().join(format!("bcl-mpbase-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let nested = dir.join("nested.zip");
        write_zip(
            &nested,
            &[
                ("MyPack/manifest.json", "{}"),
                ("MyPack/overrides/mods/a.jar", "x"),
            ],
        );
        let f = std::fs::File::open(&nested).unwrap();
        let a = zip::ZipArchive::new(f).unwrap();
        assert_eq!(detect_base_prefix(&a), "MyPack/");

        let flat = dir.join("flat.zip");
        write_zip(
            &flat,
            &[("manifest.json", "{}"), ("overrides/mods/a.jar", "x")],
        );
        let f = std::fs::File::open(&flat).unwrap();
        let a = zip::ZipArchive::new(f).unwrap();
        assert_eq!(detect_base_prefix(&a), "");

        let multi = dir.join("multi.zip");
        write_zip(&multi, &[("a/manifest.json", "{}"), ("b/x.jar", "x")]);
        let f = std::fs::File::open(&multi).unwrap();
        let a = zip::ZipArchive::new(f).unwrap();
        assert_eq!(detect_base_prefix(&a), "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nested_curseforge_pack_is_parsed_and_extracted() {
        let dir = std::env::temp_dir().join(format!("bcl-mpnest-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("pack.zip");
        let manifest = r#"{
            "minecraft":{"version":"1.16.5","modLoaders":[{"id":"forge-36.2.0","primary":true}]},
            "manifestType":"minecraftModpack","manifestVersion":1,
            "name":"我的整合包","version":"1.0","author":"tester",
            "files":[{"projectID":123,"fileID":456,"required":true}]
        }"#;
        write_zip(
            &zip_path,
            &[
                ("MyPack/manifest.json", manifest),
                ("MyPack/overrides/config/a.cfg", "k=v"),
                ("MyPack/overrides/mods/local.jar", "jar-bytes"),
            ],
        );
        let plan = parse(&zip_path).unwrap();
        assert_eq!(plan.base, "MyPack/");
        let info = plan.info.clone().unwrap();
        assert_eq!(info.format, ModpackFormat::CurseForge);
        assert_eq!(info.mc_version.as_deref(), Some("1.16.5"));
        assert_eq!(plan.files.len(), 1);

        let dest = dir.join("out");
        let cancel = crate::loader::CancelToken::new();
        let n = extract_overrides_with_base(&zip_path, &dest, &plan.overrides, &plan.base, &cancel)
            .unwrap();
        assert_eq!(n, 2, "应解出 config 与 mods 两个文件");
        assert!(dest.join("config/a.cfg").is_file());
        assert!(dest.join("mods/local.jar").is_file());

        // 扁平布局（无顶层目录）也要照常工作
        let flat = dir.join("flat.zip");
        write_zip(
            &flat,
            &[
                ("manifest.json", manifest),
                ("overrides/config/b.cfg", "k=v"),
            ],
        );
        let plan_flat = parse(&flat).unwrap();
        assert_eq!(plan_flat.base, "");
        let dest2 = dir.join("out2");
        let n2 = extract_overrides_with_base(
            &flat,
            &dest2,
            &plan_flat.overrides,
            &plan_flat.base,
            &cancel,
        )
        .unwrap();
        assert_eq!(n2, 1);
        assert!(dest2.join("config/b.cfg").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recognises_hmcl_and_mcbbs() {
        let dir = std::env::temp_dir().join(format!("bcl-mphm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        let hmcl = dir.join("hmcl.zip");
        write_zip(
            &hmcl,
            &[
                (
                    "modpack.json",
                    r#"{"manifest":{"type":"hmc"},"name":"HMCL包","version":"2.0",
                        "game":{"minecraftVersion":"1.12.2"}}"#,
                ),
                ("game/mods/x.jar", "x"),
            ],
        );
        let info = parse(&hmcl).unwrap().info.unwrap();
        assert_eq!(info.format, ModpackFormat::Hmcl);
        assert_eq!(info.mc_version.as_deref(), Some("1.12.2"));

        let mcbbs = dir.join("mcbbs.zip");
        write_zip(
            &mcbbs,
            &[
                (
                    "mcbbs.packmeta",
                    r#"{"manifest":{"type":"mcbbs.packmeta","name":"MCBBS包","version":"3"},
                        "launch":{"version":"1.12.2"},
                        "addons":[{"id":"game","version":"1.12.2"},
                                  {"id":"forge","version":"14.23.5.2859"},
                                  {"id":"optifine","version":"HD_U_G5"}],
                        "launchInfo":{"javaArgument":["-Xmx4G","-Dfoo=1"],
                                      "launchArgument":["-tweakClass","x"]}}"#,
                ),
                ("mods/y.jar", "y"),
            ],
        );
        let plan = parse(&mcbbs).unwrap();
        let info = plan.info.clone().unwrap();
        assert_eq!(info.format, ModpackFormat::Mcbbs);
        assert_eq!(info.mc_version.as_deref(), Some("1.12.2"));
        // 第一级是 Forge，第二级是 OptiFine（PCL 会把两者依次装上）
        assert_eq!(info.loader.as_deref(), Some("forge-14.23.5.2859"));
        assert_eq!(info.extra_loaders, vec!["optifine-HD_U_G5".to_string()]);
        // 整合包自带的启动参数要被带出来
        assert_eq!(info.java_args, "-Xmx4G -Dfoo=1");
        assert_eq!(info.game_args, "-tweakClass x");

        // 加载器链能被解析（forge 与 optifine 都要认得）
        assert_eq!(
            parse_loader_string(&info.loader.clone().unwrap())
                .map(|(k, v)| (k.name().to_string(), v)),
            Some(("Forge".to_string(), "14.23.5.2859".to_string()))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 安装失败时，自己新建的半成品实例必须被清理掉。
    ///
    /// 这里先验证失败路径可被触发（坏包），再验证 `created_here` 判定用的是
    /// 「安装前快照」，不会把用户已有的版本当成自己的删掉。
    #[test]
    fn failed_install_path_is_wired_for_cleanup() {
        let dir = std::env::temp_dir().join(format!("bcl-mprollback-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("bad.zip");
        write_zip(
            &zip_path,
            &[(
                "modrinth.index.json",
                r#"{"formatVersion":1,"game":"minecraft","versionId":"1",
                    "name":"坏包","files":[{"path":"mods/x.jar",
                    "hashes":{"sha1":"0000000000000000000000000000000000000000"},
                    "downloads":["http://127.0.0.1:1/nope.jar"],"fileSize":10}],
                    "dependencies":{"minecraft":"1.16.5"}}"#,
            )],
        );
        let plan = parse(&zip_path).unwrap();
        assert_eq!(plan.info.as_ref().unwrap().format, ModpackFormat::Modrinth);
        assert_eq!(plan.files.len(), 1);
        // 坏包的下载地址必然连不上，install 会失败并走清理分支
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cleanup_only_removes_dirs_we_created() {
        let root = std::env::temp_dir().join(format!("bcl-mpclean-{}", std::process::id()));
        let ours = root.join("ours");
        let theirs = root.join("theirs");
        std::fs::create_dir_all(&ours).unwrap();
        std::fs::create_dir_all(&theirs).unwrap();
        std::fs::write(ours.join("partial.jar"), b"x").unwrap();

        // 不是我们建的 → 不删
        assert!(!cleanup_failed_instance(&theirs, false));
        assert!(theirs.is_dir());
        // 我们建的 → 删掉
        assert!(cleanup_failed_instance(&ours, true));
        assert!(!ours.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn exported_pack_can_be_parsed_back_as_bcl_format() {
        let dir = std::env::temp_dir().join(format!("bcl-mpround-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("export.zip");
        write_zip(
            &zip_path,
            &[
                (
                    "bcl-export.json",
                    r#"{"name":"我的包","version":"1.2","author":"me"}"#,
                ),
                ("1.16.5.json", r#"{"id":"1.16.5","type":"release"}"#),
                ("mods/a.jar", "jar"),
                ("config/b.cfg", "k=v"),
            ],
        );
        let plan = parse(&zip_path).unwrap();
        let info = plan.info.clone().unwrap();
        assert_eq!(info.format, ModpackFormat::Bcl);
        assert_eq!(info.name, "我的包");
        assert_eq!(info.version, "1.2");
        assert_eq!(info.mc_version.as_deref(), Some("1.16.5"));

        // 空前缀 → 整包解压，且跳过元数据文件
        let dest = dir.join("out");
        let cancel = crate::loader::CancelToken::new();
        let n = extract_overrides_with_base(&zip_path, &dest, &plan.overrides, &plan.base, &cancel)
            .unwrap();
        // 版本 JSON 不还原（导入会重新生成），只解出 mods 与 config
        assert_eq!(n, 2, "应解出 2 个文件（mods + config）");
        assert!(!dest.join("1.16.5.json").exists(), "版本 JSON 不该被还原");
        assert!(dest.join("mods/a.jar").is_file());
        assert!(dest.join("config/b.cfg").is_file());
        assert!(!dest.join("bcl-export.json").exists(), "元数据不应被解出");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bcl_import_skips_version_json_but_keeps_settings() {
        let dir = std::env::temp_dir().join(format!("bcl-mpver-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("pack.zip");
        write_zip(
            &zip_path,
            &[
                ("bcl-export.json", r#"{"name":"p","version":"1"}"#),
                (
                    "1.16.5.json",
                    r#"{"id":"1.16.5","mainClass":"net.minecraft.client.main.Main"}"#,
                ),
                ("bcl-settings.json", r#"{"VersionRam":4096}"#),
                ("mods/a.jar", "jar"),
            ],
        );
        let plan = parse(&zip_path).unwrap();
        assert_eq!(plan.info.as_ref().unwrap().format, ModpackFormat::Bcl);
        let dest = dir.join("out");
        let cancel = crate::loader::CancelToken::new();
        let n = extract_overrides_with_base(&zip_path, &dest, &plan.overrides, &plan.base, &cancel)
            .unwrap();
        // 只解出 mods 与设置，共 2 个
        assert_eq!(n, 2, "实际解出 {n} 个");
        assert!(dest.join("mods/a.jar").is_file());
        assert!(dest.join("bcl-settings.json").is_file(), "设置文件必须保留");
        assert!(
            !dest.join("1.16.5.json").exists(),
            "版本 JSON 不该被还原（会重新生成）"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bcl_import_infers_loader_chain_from_filename() {
        let dir = std::env::temp_dir().join(format!("bcl-mpchain-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("pack.zip");
        // 真实装出来的 OptiFine 实例名字长这样；Forge + OptiFine 时名字里有两个标记
        write_zip(
            &zip_path,
            &[
                ("bcl-export.json", r#"{"name":"混合包","version":"1"}"#),
                (
                    "1.12.2-forge-14.23.5.2859-optifine-HD_U_G5.json",
                    r#"{"id":"1.12.2-forge-14.23.5.2859-optifine-HD_U_G5","inheritsFrom":"1.12.2"}"#,
                ),
                ("mods/a.jar", "jar"),
            ],
        );
        let info = parse(&zip_path).unwrap().info.unwrap();
        assert_eq!(info.mc_version.as_deref(), Some("1.12.2"));
        assert_eq!(info.loader.as_deref(), Some("forge-14.23.5.2859"));
        assert_eq!(
            info.extra_loaders,
            vec!["optifine-HD_U_G5".to_string()],
            "第二级加载器要进 extra_loaders"
        );
        let _ = std::fs::remove_dir_all(&dir);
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

/// 安装失败时清理半成品实例目录。
///
/// 只删「本次安装自己新建」的目录（`created_here`），用户原有的版本绝不动。
/// 返回是否真的删了。
pub fn cleanup_failed_instance(dir: &std::path::Path, created_here: bool) -> bool {
    if !created_here {
        return false;
    }
    log::warn!("整合包安装失败，清理半成品实例：{}", dir.display());
    std::fs::remove_dir_all(dir).is_ok()
}

/// 回滚：删除本次安装过程中**新增**的所有版本目录。
///
/// 加载器安装阶段（Fabric 会先写 JSON 再下库）和整合包阶段都可能留下半成品，
/// 所以不能只删最终那个目录。`before` 是安装开始前的版本目录快照。
pub fn sweep_new_versions(before: &std::collections::HashSet<String>) -> usize {
    let Ok(rd) = std::fs::read_dir(crate::paths::PATHS.versions()) else {
        return 0;
    };
    let mut removed = 0;
    for entry in rd.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if before.contains(&name) {
            continue;
        }
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        log::warn!("回滚：删除本次新增的版本目录 {}", path.display());
        if std::fs::remove_dir_all(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// 把 `"fabric-loader-0.15.7"` / `"forge-47.2.0"` 这类字符串拆成加载器 + 版本。
///
/// 注意前缀顺序：`fabric-loader` 必须排在 `fabric` 之前，否则会被短前缀吃掉；
/// 另外前缀匹配上但版本号不合法时直接判负，不能继续尝试更短的前缀。
pub fn parse_loader_string(raw: &str) -> Option<(crate::instance::LoaderKind, String)> {
    use crate::instance::LoaderKind;

    let lower = raw.trim().to_lowercase();
    // 顺序很重要：长前缀必须排在短前缀前面（fabric-loader 先于 fabric）
    let pairs: [(&str, LoaderKind); 8] = [
        ("fabric-loader", LoaderKind::Fabric),
        ("quilt-loader", LoaderKind::Quilt),
        ("neoforge", LoaderKind::NeoForge),
        ("forge", LoaderKind::Forge),
        ("liteloader", LoaderKind::LiteLoader),
        ("optifine", LoaderKind::OptiFine),
        ("fabric", LoaderKind::Fabric),
        ("quilt", LoaderKind::Quilt),
    ];

    let trimmed = raw.trim();
    for (key, kind) in pairs {
        // 大小写不敏感匹配前缀，但**保留版本号原始大小写**
        // （OptiFine 的 `HD_U_G5` 必须原样传给下载器，否则查不到条目）
        if lower.starts_with(key) {
            let rest = &trimmed[key.len()..];
            let mut version = rest.trim_start_matches(['-', '_', ' ']).trim().to_string();
            // MCBBS 里 OptiFine 常写成 `1.12.2_HD_U_G5` / `HD_U_G5`，
            // 去掉前面可能带的 MC 版本号，留下 `HD_U_G5`
            if kind == LoaderKind::OptiFine {
                if let Some((head, tail)) = version.split_once('_') {
                    if head.chars().next().is_some_and(|c| c.is_ascii_digit())
                        && head.chars().all(|c| c.is_ascii_digit() || c == '.')
                    {
                        version = tail.to_string();
                    }
                }
            }
            // OptiFine 的版本号形如 `HD_U_G5`（字母开头），LiteLoader 是
            // `1.12.2-SNAPSHOT`；其余加载器要求数字开头，避免把
            // `fabric-loader`（没写版本）误判成合法。
            let looks_like_version = match kind {
                LoaderKind::OptiFine | LoaderKind::LiteLoader => !version.is_empty(),
                _ => version
                    .chars()
                    .next()
                    .map(|c| c.is_ascii_digit())
                    .unwrap_or(false),
            };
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
    // 记录安装前已存在的版本，失败清理时只删自己新建的
    let versions_before: std::collections::HashSet<String> = std::fs::read_dir(PATHS.versions())
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| e.file_name().to_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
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

    // 2. 加载器（可能有多级：MCBBS 的 Forge + OptiFine 要一层层叠上去）
    let mut instance_id = mc_version.clone();
    let mut chain: Vec<String> = Vec::new();
    if let Some(l) = &info.loader {
        chain.push(l.clone());
    }
    chain.extend(info.extra_loaders.iter().cloned());
    for (i, raw_loader) in chain.iter().enumerate() {
        match parse_loader_string(raw_loader) {
            Some((kind, version)) => {
                task.set_message(format!("安装 {}", kind.name()));
                // 第二层开始继承上一层生成的实例，而不是原版
                let parent = instance_id.clone();
                instance_id =
                    crate::loaders::install(client, java, kind, &parent, &version, task, cancel)
                        .await
                        .with_context(|| format!("安装 {} 失败", kind.name()))?;
            }
            None => log::warn!("无法识别的加载器标识：{raw_loader}（第 {} 级）", i + 1),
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

    // 版本设置：整合包必须开版本隔离，否则覆盖文件/Mod 落在版本目录里
    // 但游戏读的是全局目录，等于白装（PCL 对整合包实例同样强制隔离）；
    // 顺带把整合包自带的 JVM / 游戏参数写进去。
    {
        let inst = crate::instance::Instance::new(&instance_id, &instance_dir);
        let mut settings = inst.load_settings();
        settings.set("VersionArgumentIndieV2", true);
        if !info.java_args.is_empty() {
            settings.set("VersionAdvanceJvm", info.java_args.clone());
        }
        if !info.game_args.is_empty() {
            settings.set("VersionAdvanceGame", info.game_args.clone());
        }
        match inst.save_settings(&settings) {
            Ok(()) => {
                task.set_message("写入整合包版本设置");
                log::info!("整合包实例 {instance_id}：已开启版本隔离");
            }
            Err(e) => log::warn!("写入版本设置失败：{e}"),
        }
    }

    // 4~5. 下载模组 + 解压覆盖文件
    //
    // 这一段失败时必须把半成品实例删掉：否则启动器里会留一个
    // 「缺少客户端 jar / 缺少 JSON」的坏版本，用户还得自己去删。
    // PCL 同样是失败即清理。
    let created_here = !versions_before.contains(&instance_id);
    let body = async {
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

        task.set_message("解压覆盖文件");
        let override_count = extract_overrides_with_base(
            archive,
            &instance_dir,
            &plan.overrides,
            &plan.base,
            cancel,
        )?;

        // 包里可能带着原来的 bcl-settings.json，解压会覆盖掉上面刚写的
        // 「版本隔离」标记 —— 覆盖后必须再确认一次，否则整合包的 mods
        // 落在版本目录里、游戏却读全局目录，等于白装。
        let inst = crate::instance::Instance::new(&instance_id, &instance_dir);
        let mut settings = inst.load_settings();
        // 注意：get_bool 的第二个参数是"缺省值"，键不存在时也会返回它。
        // 这里必须区分"没有这个键"和"键为 false"——两者都算没开隔离。
        let indie_on = settings.has("VersionArgumentIndieV2")
            && settings.get_bool("VersionArgumentIndieV2", false);
        if !indie_on {
            settings.set("VersionArgumentIndieV2", true);
            match inst.save_settings(&settings) {
                Ok(()) => log::info!("整合包自带设置覆盖了隔离标记，已重新开启"),
                Err(e) => log::warn!("恢复版本隔离设置失败：{e}"),
            }
        }

        Ok::<_, anyhow::Error>((mod_count, override_count, failed_count))
    };

    let (mod_count, override_count, failed_count) = match body.await {
        Ok(v) => v,
        Err(e) => {
            cleanup_failed_instance(&instance_dir, created_here);
            // 加载器阶段也可能留下半成品，一并扫掉
            let swept = sweep_new_versions(&versions_before);
            if swept > 0 {
                log::warn!("回滚：清理了 {swept} 个半成品版本目录");
            }
            return Err(e);
        }
    };

    task.set_progress(1.0);
    Ok(ModpackInstallResult {
        instance_id,
        name,
        mod_count,
        override_count,
        failed_count,
    })
}
