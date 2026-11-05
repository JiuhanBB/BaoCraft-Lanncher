//! 实例（版本）模型 —— 对应 PCL 的 `McInstance` 类。
//!
//! 一个"实例"就是 `versions/<id>/` 目录下的一个版本。它可能：
//! * 是纯净的原版；
//! * 通过 `inheritsFrom` 继承自另一个版本（Fabric / Forge / NeoForge 都这么做）；
//! * 缺文件、JSON 损坏、或者还没下载完。

use crate::config::InstanceSettings;
use crate::meta::{self, VersionJson};
use crate::paths::PATHS;
use crate::util;
use anyhow::Result;
use std::path::{Path, PathBuf};

/// 实例状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceState {
    /// 可以启动。
    Ready,
    /// 缺少必要文件，需要补全。
    NeedDownload,
    /// JSON 损坏或目录不完整。
    Error,
}

/// 模组加载器类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoaderKind {
    Vanilla,
    Fabric,
    Forge,
    NeoForge,
    Quilt,
    OptiFine,
    LiteLoader,
}

impl LoaderKind {
    pub fn name(self) -> &'static str {
        match self {
            LoaderKind::Vanilla => "原版",
            LoaderKind::Fabric => "Fabric",
            LoaderKind::Forge => "Forge",
            LoaderKind::NeoForge => "NeoForge",
            LoaderKind::Quilt => "Quilt",
            LoaderKind::OptiFine => "OptiFine",
            LoaderKind::LiteLoader => "LiteLoader",
        }
    }

    /// 是否支持装 Mod。
    pub fn modable(self) -> bool {
        !matches!(self, LoaderKind::Vanilla | LoaderKind::OptiFine)
    }
}

/// 一个 Minecraft 实例。
#[derive(Debug, Clone)]
pub struct Instance {
    /// 目录名，也是版本的唯一标识。
    pub id: String,
    /// 实例目录。
    pub dir: PathBuf,
    /// 版本 JSON 路径。
    pub json_path: PathBuf,
    /// 解析后的 JSON（可能是合并后的）。
    pub json: Option<VersionJson>,
    /// 状态。
    pub state: InstanceState,
    /// 出错信息 / 状态说明。
    pub info: String,
    /// 加载器类型。
    pub loader: LoaderKind,
    /// 加载器版本，例如 `0.15.7`。
    pub loader_version: String,
    /// 对应的原版版本号，例如 `1.20.1`。
    pub mc_version: String,
    /// 需要的 Java 主版本。
    pub java_major: i32,
    /// 目录占用大小（字节）。
    pub size: u64,
}

impl Instance {
    /// 扫描 `versions/` 下的全部实例。
    pub fn scan_all() -> Vec<Instance> {
        Self::scan_dir(&PATHS.versions())
    }

    pub fn scan_dir(versions_dir: &Path) -> Vec<Instance> {
        let mut list = Vec::new();
        for dir in util::list_dirs(versions_dir) {
            let Some(name) = dir.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            list.push(Instance::new(name, &dir));
        }
        list.sort_by_key(|i| i.id.to_lowercase());
        list
    }

    pub fn new(id: &str, dir: &Path) -> Instance {
        let json_path = dir.join(format!("{id}.json"));
        Instance {
            id: id.to_string(),
            dir: dir.to_path_buf(),
            json_path,
            json: None,
            state: InstanceState::NeedDownload,
            info: String::new(),
            loader: LoaderKind::Vanilla,
            loader_version: String::new(),
            mc_version: id.to_string(),
            java_major: crate::java::required_major_for(id),
            size: 0,
        }
    }

    /// 从磁盘加载并解析。
    pub fn load(&mut self) -> Result<()> {
        self.size = util::dir_size(&self.dir);
        self.state = InstanceState::Ready;
        self.info.clear();

        if !self.json_path.is_file() {
            self.state = InstanceState::NeedDownload;
            self.info = "缺少版本 JSON".into();
            return Ok(());
        }

        match self.resolve_json() {
            Ok(json) => {
                self.detect_loader(&json);
                self.mc_version = self
                    .json
                    .as_ref()
                    .map(|j| j.id.clone())
                    .unwrap_or_else(|| self.id.clone());
                self.java_major = json
                    .java_version
                    .as_ref()
                    .map(|j| j.major_version)
                    .filter(|v| *v > 0)
                    .unwrap_or_else(|| crate::java::required_major_for(&self.mc_version));

                // 检查 jar 是否存在
                let jar = self.jar_path();
                if !jar.is_file() {
                    self.state = InstanceState::NeedDownload;
                    self.info = "缺少客户端 jar".into();
                }
                self.json = Some(json);
            }
            Err(e) => {
                self.state = InstanceState::Error;
                self.info = crate::error::display_error(&e);
            }
        }
        Ok(())
    }

    /// 解析完整 JSON（递归处理 `inheritsFrom`）。
    pub fn resolve_json(&self) -> Result<VersionJson> {
        self.resolve_json_recursive(0)
    }

    fn resolve_json_recursive(&self, depth: usize) -> Result<VersionJson> {
        if depth > 8 {
            anyhow::bail!("版本继承层数过深，可能存在循环引用");
        }
        let child = meta::load_from_file(&self.json_path)?;
        let Some(parent_id) = child.inherits_from.clone() else {
            return Ok(child);
        };

        let parent_dir = PATHS.version_dir(&parent_id);
        let parent = Instance::new(&parent_id, &parent_dir);
        if !parent.json_path.is_file() {
            anyhow::bail!("父版本 {parent_id} 不存在");
        }
        let parent_json = parent.resolve_json_recursive(depth + 1)?;
        Ok(meta::merge(&parent_json, &child))
    }

    /// 客户端 jar 路径。
    ///
    /// Fabric / Forge 这类继承版本通常没有自己的 jar，要落到父版本上。
    pub fn jar_path(&self) -> PathBuf {
        let own = self.dir.join(format!("{}.jar", self.id));
        if own.is_file() {
            return own;
        }
        if let Some(json) = &self.json {
            if let Some(parent) = &json.inherits_from {
                let parent_jar = PATHS.version_dir(parent).join(format!("{parent}.jar"));
                if parent_jar.is_file() {
                    return parent_jar;
                }
            }
        }
        own
    }

    /// 实例独立设置文件路径。
    pub fn settings_path(&self) -> PathBuf {
        self.dir.join("bcl-settings.json")
    }

    pub fn load_settings(&self) -> InstanceSettings {
        InstanceSettings::load(&self.dir)
    }

    pub fn save_settings(&self, settings: &InstanceSettings) -> Result<()> {
        settings.save(&self.dir)
    }

    /// 模组目录。
    pub fn mods_dir(&self) -> PathBuf {
        self.dir.join("mods")
    }

    /// 从 `mainClass` / `id` 里推断加载器。
    fn detect_loader(&mut self, json: &VersionJson) {
        let main = json.main_class.clone().unwrap_or_default().to_lowercase();
        let id = self.id.to_lowercase();
        let hay = format!("{main} {id}");

        self.loader = if hay.contains("neoforge") {
            LoaderKind::NeoForge
        } else if hay.contains("quilt") {
            LoaderKind::Quilt
        } else if hay.contains("fabric") {
            LoaderKind::Fabric
        } else if hay.contains("forge") {
            LoaderKind::Forge
        } else if hay.contains("optifine") {
            LoaderKind::OptiFine
        } else if hay.contains("liteloader") {
            LoaderKind::LiteLoader
        } else {
            LoaderKind::Vanilla
        };

        // 从 id 里抠出版本号，例如 `1.20.1-forge-47.2.0`
        self.loader_version = extract_loader_version(&self.id, self.loader);
    }

    /// 显示名，例如 `1.20.1 · Fabric`。
    pub fn display_name(&self) -> String {
        if self.loader == LoaderKind::Vanilla {
            self.id.clone()
        } else if self.loader_version.is_empty() {
            format!("{} · {}", self.id, self.loader.name())
        } else {
            format!(
                "{} · {} {}",
                self.id,
                self.loader.name(),
                self.loader_version
            )
        }
    }

    /// 是否支持 Mod。
    pub fn modable(&self) -> bool {
        self.loader.modable()
    }

    /// 是否可启动。
    pub fn launchable(&self) -> bool {
        self.state == InstanceState::Ready
    }
}

/// 从版本 id 里提取加载器版本号。
fn extract_loader_version(id: &str, loader: LoaderKind) -> String {
    let lower = id.to_lowercase();
    let key = match loader {
        LoaderKind::Fabric => "fabric",
        LoaderKind::Forge => "forge",
        LoaderKind::NeoForge => "neoforge",
        LoaderKind::Quilt => "quilt",
        LoaderKind::OptiFine => "optifine",
        LoaderKind::LiteLoader => "liteloader",
        LoaderKind::Vanilla => return String::new(),
    };
    if let Some(idx) = lower.find(key) {
        let rest = &id[idx + key.len()..];
        let rest = rest.trim_start_matches(['-', '_', ' ']);
        // 版本号到下一个分隔符为止
        let ver: String = rest
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '_')
            .collect();
        return ver.trim_end_matches('.').to_string();
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_loader_version_from_id() {
        assert_eq!(
            extract_loader_version("1.20.1-fabric-0.15.7", LoaderKind::Fabric),
            "0.15.7"
        );
        assert_eq!(
            extract_loader_version("1.20.1-forge-47.2.0", LoaderKind::Forge),
            "47.2.0"
        );
        assert_eq!(extract_loader_version("1.20.1", LoaderKind::Vanilla), "");
    }

    #[test]
    fn display_name_includes_loader() {
        let mut i = Instance::new("1.20.1-fabric-0.15.7", Path::new("/tmp/x"));
        i.loader = LoaderKind::Fabric;
        i.loader_version = "0.15.7".into();
        assert!(i.display_name().contains("Fabric"));
        assert!(i.modable());
    }
}
