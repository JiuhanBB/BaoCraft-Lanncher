//! 模组管理 —— 对应 PCL 的 `PageInstanceMod` / `MyLocalModItem` 里的本地 Mod 扫描逻辑。
//!
//! 从 jar 里读元数据：
//! * Fabric：`fabric.mod.json`
//! * Quilt：`quilt.mod.json`
//! * Forge / NeoForge：`META-INF/mods.toml` 或 `META-INF/neoforge.mods.toml`
//!
//! 启用/禁用用改扩展名的方式（`.jar` ↔ `.jar.disabled`），和 PCL 一致。

use anyhow::{Context, Result};
use std::io::Read;
use std::path::{Path, PathBuf};

/// 一条本地 Mod 信息。
#[derive(Debug, Clone)]
pub struct ModInfo {
    /// 完整路径。
    pub path: PathBuf,
    /// 文件名。
    pub file_name: String,
    /// 是否启用。
    pub enabled: bool,
    /// 显示名。
    pub name: String,
    /// Mod ID。
    pub mod_id: String,
    /// 版本。
    pub version: String,
    /// 描述。
    pub description: String,
    /// 作者。
    pub authors: Vec<String>,
    /// 元数据来源，例如 `fabric` / `forge` / `unknown`。
    pub source: String,
    /// 文件大小。
    pub size: u64,
}

impl ModInfo {
    /// 用于模糊搜索的文本。
    pub fn search_text(&self) -> String {
        format!("{} {} {}", self.name, self.mod_id, self.version)
    }
}

/// 扫描模组目录。
pub fn scan(mods_dir: &Path) -> Vec<ModInfo> {
    let mut mods = Vec::new();
    let Ok(entries) = std::fs::read_dir(mods_dir) else {
        return mods;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };

        let (is_mod, enabled) = classify(file_name);
        if !is_mod {
            continue;
        }

        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        let mut info = read_metadata(&path).unwrap_or_else(|| ModInfo {
            path: path.clone(),
            file_name: file_name.to_string(),
            enabled,
            name: file_name.trim_end_matches(".disabled").to_string(),
            mod_id: String::new(),
            version: String::new(),
            description: String::new(),
            authors: Vec::new(),
            source: "unknown".into(),
            size,
        });
        info.enabled = enabled;
        info.size = size;
        mods.push(info);
    }

    mods.sort_by_key(|m| m.name.to_lowercase());
    mods
}

/// 判断是不是 Mod 文件，以及是否启用。
fn classify(file_name: &str) -> (bool, bool) {
    let lower = file_name.to_lowercase();
    if lower.ends_with(".jar.disabled") {
        (true, false)
    } else if lower.ends_with(".jar") {
        (true, true)
    } else {
        (false, false)
    }
}

/// 从 jar 里读元数据。
fn read_metadata(path: &Path) -> Option<ModInfo> {
    let file = std::fs::File::open(path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;

    let file_name = path.file_name()?.to_string_lossy().to_string();
    let enabled = !file_name.to_lowercase().ends_with(".disabled");

    // Fabric
    if let Some(text) = read_entry(&mut archive, "fabric.mod.json") {
        if let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) {
            let name = json["name"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| file_name.clone());
            let mod_id = json["id"].as_str().unwrap_or_default().to_string();
            let version = json["version"].as_str().unwrap_or_default().to_string();
            let description = json["description"].as_str().unwrap_or_default().to_string();
            let authors = json["authors"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|a| {
                            a.as_str()
                                .map(str::to_string)
                                .or_else(|| a["name"].as_str().map(str::to_string))
                        })
                        .collect()
                })
                .unwrap_or_default();
            return Some(ModInfo {
                path: path.to_path_buf(),
                file_name,
                enabled,
                name,
                mod_id,
                version,
                description,
                authors,
                source: "fabric".into(),
                size: 0,
            });
        }
    }

    // Quilt
    if let Some(text) = read_entry(&mut archive, "quilt.mod.json") {
        if let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) {
            let loader = &json["quilt_loader"];
            let meta = &loader["metadata"];
            let name = meta["name"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| file_name.clone());
            return Some(ModInfo {
                path: path.to_path_buf(),
                file_name,
                enabled,
                name,
                mod_id: loader["id"].as_str().unwrap_or_default().to_string(),
                version: loader["version"].as_str().unwrap_or_default().to_string(),
                description: meta["description"].as_str().unwrap_or_default().to_string(),
                authors: Vec::new(),
                source: "quilt".into(),
                size: 0,
            });
        }
    }

    // Forge / NeoForge
    for entry_name in ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"] {
        if let Some(text) = read_entry(&mut archive, entry_name) {
            let (name, version, description) = parse_toml_mod_info(&text);
            return Some(ModInfo {
                path: path.to_path_buf(),
                file_name: file_name.clone(),
                enabled,
                name: name.unwrap_or_else(|| file_name.clone()),
                mod_id: String::new(),
                version: version.unwrap_or_default(),
                description: description.unwrap_or_default(),
                authors: Vec::new(),
                source: "forge".into(),
                size: 0,
            });
        }
    }

    None
}

fn read_entry(archive: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Option<String> {
    let mut entry = archive.by_name(name).ok()?;
    let mut text = String::new();
    entry.read_to_string(&mut text).ok()?;
    Some(text)
}

/// 从 mods.toml 里粗略提取字段（不引入 TOML 依赖，够用即可）。
fn parse_toml_mod_info(text: &str) -> (Option<String>, Option<String>, Option<String>) {
    let mut name = None;
    let mut version = None;
    let mut description = None;

    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            let value = value.trim().trim_matches('"');
            match key {
                "displayName" if name.is_none() => name = Some(value.to_string()),
                "version" if version.is_none() => version = Some(value.to_string()),
                "description" if description.is_none() => description = Some(value.to_string()),
                _ => {}
            }
        }
    }

    (name, version, description)
}

/// 启用/禁用某个 Mod。
pub fn set_enabled(mod_info: &ModInfo, enabled: bool) -> Result<PathBuf> {
    let current = &mod_info.path;
    let target = if enabled {
        // 去掉 .disabled
        let s = current.to_string_lossy().to_string();
        PathBuf::from(s.trim_end_matches(".disabled").to_string())
    } else {
        if mod_info.enabled {
            let mut s = current.as_os_str().to_os_string();
            s.push(".disabled");
            PathBuf::from(s)
        } else {
            return Ok(current.clone());
        }
    };

    if current == &target {
        return Ok(target);
    }
    std::fs::rename(current, &target)
        .with_context(|| format!("重命名失败：{}", current.display()))?;
    Ok(target)
}

/// 删除某个 Mod。
pub fn delete(mod_info: &ModInfo) -> Result<()> {
    std::fs::remove_file(&mod_info.path)
        .with_context(|| format!("删除失败：{}", mod_info.path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_jar_and_disabled() {
        assert_eq!(classify("sodium.jar"), (true, true));
        assert_eq!(classify("sodium.jar.disabled"), (true, false));
        assert_eq!(classify("readme.txt"), (false, false));
        assert_eq!(classify("SODIUM.JAR"), (true, true));
    }

    #[test]
    fn parses_forge_toml() {
        let text = r#"
modLoader="javafml"
loaderVersion="[47,)"
[[mods]]
modId="example"
version="1.2.3"
displayName="Example Mod"
description="A test mod"
"#;
        let (name, version, desc) = parse_toml_mod_info(text);
        assert_eq!(name.as_deref(), Some("Example Mod"));
        assert_eq!(version.as_deref(), Some("1.2.3"));
        assert_eq!(desc.as_deref(), Some("A test mod"));
    }

    #[test]
    fn scan_missing_dir_is_empty() {
        assert!(scan(Path::new("/definitely/not/here")).is_empty());
    }
}
