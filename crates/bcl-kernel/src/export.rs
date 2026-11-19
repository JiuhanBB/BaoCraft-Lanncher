//! 整合包导出配置 —— 对应 PCL 的 `PageInstanceExport` / `export_config.txt`。
//!
//! PCL 的导出页可以勾选要打包的目录（mods / resourcepacks / saves / shaderpacks /
//! config / 启动器本身 / Java），保存为 `export_config.txt` 供下次复用，
//! 还有黑名单（Quark 材质包、EuphoriaPatches、PCL2 Skin）与二次分发合规提示。
//! BCL 用 JSON 配置实现同样的能力，并提供规则式文件筛选。

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

/// 导出配置（PCL `export_config.txt` 的等价物）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportConfig {
    /// 整合包名称。
    #[serde(default)]
    pub name: String,
    /// 整合包版本。
    #[serde(default = "default_version")]
    pub version: String,
    /// 作者。
    #[serde(default)]
    pub author: String,
    /// 描述。
    #[serde(default)]
    pub description: String,
    /// 要打包的顶层目录 / 文件规则。
    #[serde(default = "default_rules")]
    pub rules: Vec<String>,
    /// 是否把 Mod 文件内容直接内嵌（否则只写 Modrinth/CurseForge 索引）。
    #[serde(default = "default_true")]
    pub include_mods: bool,
    /// 追加的自定义相对路径。
    #[serde(default)]
    pub extra_paths: Vec<String>,
    /// 排除的路径片段。
    #[serde(default = "default_blacklist")]
    pub blacklist: Vec<String>,
}

fn default_version() -> String {
    "1.0.0".into()
}
fn default_true() -> bool {
    true
}
fn default_rules() -> Vec<String> {
    vec![
        "mods".into(),
        "config".into(),
        "resourcepacks".into(),
        "shaderpacks".into(),
        "options.txt".into(),
    ]
}
fn default_blacklist() -> Vec<String> {
    vec![
        "Quark Programmer Art.zip".into(),
        "+EuphoriaPatches_".into(),
        "PCL2 Skin.zip".into(),
        ".bclpart".into(),
        "bcl-settings.json".into(),
    ]
}

impl Default for ExportConfig {
    fn default() -> Self {
        ExportConfig {
            name: String::new(),
            version: default_version(),
            author: String::new(),
            description: String::new(),
            rules: default_rules(),
            include_mods: true,
            extra_paths: Vec::new(),
            blacklist: default_blacklist(),
        }
    }
}

impl ExportConfig {
    /// 可用的一级规则（供 UI 勾选）。
    pub const AVAILABLE: &[(&str, &str)] = &[
        ("mods", "模组（mods/）"),
        ("config", "配置（config/）"),
        ("resourcepacks", "资源包（resourcepacks/）"),
        ("shaderpacks", "光影（shaderpacks/）"),
        ("saves", "存档（saves/）"),
        ("scripts", "脚本（scripts/）"),
        ("options.txt", "游戏设置（options.txt）"),
        ("servers.dat", "服务器列表（servers.dat）"),
        ("launcher", "启动器本身（BCL）"),
        ("java", "打包 Java 运行时"),
    ];

    /// 从文件读配置（文本格式兼容 PCL 的 `key=value` 行，也支持纯 JSON）。
    pub fn load(path: &Path) -> ExportConfig {
        let Ok(text) = std::fs::read_to_string(path) else {
            return ExportConfig::default();
        };
        if let Ok(cfg) = serde_json::from_str::<ExportConfig>(&text) {
            return cfg;
        }
        // PCL 风格 `key=value` 兜底
        let mut cfg = ExportConfig::default();
        let mut rules = Vec::new();
        for line in text.lines() {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = t.split_once('=') {
                let v = v.trim().trim_matches('"');
                match k.trim() {
                    "name" | "Name" => cfg.name = v.into(),
                    "version" | "Version" => cfg.version = v.into(),
                    "author" | "Author" => cfg.author = v.into(),
                    "description" => cfg.description = v.into(),
                    "rule" | "include" => rules.push(v.into()),
                    _ => {}
                }
            }
        }
        if !rules.is_empty() {
            cfg.rules = rules;
        }
        cfg
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            crate::util::create_dir_all(parent)?;
        }
        crate::util::write_atomic(path, serde_json::to_string_pretty(self)?)
            .with_context(|| format!("写入导出配置失败：{}", path.display()))
    }

    /// 某相对路径是否应该打包。
    pub fn should_include(&self, rel: &str) -> bool {
        let normalized = rel.replace('\\', "/");
        if self.blacklist.iter().any(|b| normalized.contains(b)) {
            return false;
        }
        if !self.include_mods && normalized.starts_with("mods/") {
            return false;
        }
        let first = normalized.split('/').next().unwrap_or("");
        let matches_rule = self.rules.iter().any(|r| {
            let r = r.trim_end_matches('/');
            r == first || r == normalized || normalized.starts_with(&format!("{r}/"))
        });
        let matches_extra = self.extra_paths.iter().any(|p| {
            let p = p.trim_start_matches('/').replace('\\', "/");
            normalized == p || normalized.starts_with(&format!("{p}/"))
        });
        matches_rule || matches_extra
    }
}

/// 按配置导出到 zip，返回打包文件数。
pub fn export_with_config(
    instance_dir: &Path,
    target: &Path,
    config: &ExportConfig,
) -> Result<u64> {
    if !instance_dir.is_dir() {
        anyhow::bail!("版本目录不存在：{}", instance_dir.display());
    }
    if let Some(parent) = target.parent() {
        crate::util::create_dir_all(parent)?;
    }
    let file = std::fs::File::create(target)?;
    let mut zip = zip::ZipWriter::new(file);
    let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut count = 0u64;

    // 元数据
    let manifest = serde_json::json!({
        "name": config.name,
        "version": config.version,
        "author": config.author,
        "description": config.description,
        "generator": "BCL",
        "rules": config.rules,
    });
    zip.start_file("bcl-export.json", opts)?;
    zip.write_all(serde_json::to_string_pretty(&manifest)?.as_bytes())?;
    count += 1;

    // 实例内文件
    let mut stack = vec![instance_dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        for entry in std::fs::read_dir(&current)?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let Ok(rel) = path.strip_prefix(instance_dir) else {
                continue;
            };
            let name = rel.to_string_lossy().replace('\\', "/");
            // 客户端 jar 不打包：它是游戏本体（几十 MB），导入时会重新下载，
            // 放进去只会让整合包体积翻倍（PCL 的整合包同样不含本体）。
            if let Some(id) = instance_dir.file_name().and_then(|s| s.to_str()) {
                if name == format!("{id}.jar") {
                    continue;
                }
            }
            // 版本目录里本来就存着导出配置（bcl-export.json），
            // 而压缩包根目录的同名文件是"元数据清单"。两者重名会导致
            // zip 里出现重复条目、导入时读到的可能是配置而不是清单。
            if name == "bcl-export.json" {
                continue;
            }
            if !config.should_include(&name) {
                continue;
            }
            zip.start_file(name.clone(), opts)?;
            zip.write_all(&std::fs::read(&path)?)?;
            count += 1;
        }
    }
    zip.finish()?;
    Ok(count)
}

/// 扫描实例目录下的可勾选一级条目（PCL 动态扫描子文件夹生成选项）。
pub fn scan_rules(instance_dir: &Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(instance_dir) else {
        return Vec::new();
    };
    let mut out: Vec<String> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let is_eligible = e.path().is_dir()
                || matches!(
                    name.as_str(),
                    "options.txt" | "servers.dat" | "usercache.json"
                );
            is_eligible.then_some(name)
        })
        .collect();
    out.sort();
    out
}

/// 默认配置路径。
pub fn config_path(instance_dir: &Path) -> PathBuf {
    instance_dir.join("bcl-export.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_includes_mods_but_blacklists_pcl_skin() {
        let c = ExportConfig::default();
        assert!(c.should_include("mods/sodium.jar"));
        assert!(c.should_include("config/options.json"));
        assert!(!c.should_include("resourcepacks/PCL2 Skin.zip"));
        assert!(!c.should_include("mods/a.jar.bclpart"));
        assert!(!c.should_include("other/notes.txt"));
    }

    #[test]
    fn disabling_mods_excludes_mods_dir() {
        let c = ExportConfig {
            include_mods: false,
            ..Default::default()
        };
        assert!(!c.should_include("mods/sodium.jar"));
        assert!(c.should_include("config/x.json"));
    }

    #[test]
    fn pcl_style_key_value_config_loads() {
        let dir = std::env::temp_dir().join(format!("bcl-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("export_config.txt");
        std::fs::write(
            &p,
            "name=My Pack\nversion=2.0\nrule=mods\nrule=config\n# comment\n",
        )
        .unwrap();
        let c = ExportConfig::load(&p);
        assert_eq!(c.name, "My Pack");
        assert_eq!(c.version, "2.0");
        assert_eq!(c.rules, vec!["mods", "config"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_with_config_writes_manifest_and_selected_files() {
        let dir = std::env::temp_dir().join(format!("bcl-exportzip-{}", std::process::id()));
        let inst = dir.join("instance");
        std::fs::create_dir_all(inst.join("mods")).unwrap();
        std::fs::create_dir_all(inst.join("saves")).unwrap();
        std::fs::write(inst.join("mods/a.jar"), b"mod").unwrap();
        std::fs::write(inst.join("saves/level.dat"), b"save").unwrap();
        std::fs::write(inst.join("options.txt"), b"lang:zh_cn").unwrap();
        let out = dir.join("pack.zip");
        let c = ExportConfig {
            name: "Test".into(),
            ..Default::default()
        };
        let n = export_with_config(&inst, &out, &c).unwrap();
        assert!(n >= 3);
        let f = std::fs::File::open(&out).unwrap();
        let mut z = zip::ZipArchive::new(f).unwrap();
        let names: Vec<String> = (0..z.len())
            .map(|i| z.by_index(i).unwrap().name().to_string())
            .collect();
        assert!(names.contains(&"bcl-export.json".to_string()));
        assert!(names.contains(&"mods/a.jar".to_string()));
        assert!(names.contains(&"options.txt".to_string()));
        assert!(!names.contains(&"saves/level.dat".to_string())); // 默认不含 saves
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_skips_client_jar_and_existing_config() {
        let root = std::env::temp_dir().join(format!("bcl-exp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let inst = root.join("1.16.5");
        for (p, b) in [
            ("1.16.5.json", b"{}".as_slice()),
            ("1.16.5.jar", b"client".as_slice()),
            ("bcl-export.json", br#"{"name":"old"}"#.as_slice()),
            ("mods/a.jar", b"m".as_slice()),
        ] {
            let path = inst.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b).unwrap();
        }
        let cfg = ExportConfig {
            rules: vec!["mods".into()],
            extra_paths: vec!["1.16.5.json".into(), "1.16.5.jar".into()],
            ..Default::default()
        };
        let zip = root.join("out.zip");
        export_with_config(&inst, &zip, &cfg).unwrap();
        let f = std::fs::File::open(&zip).unwrap();
        let mut z = zip::ZipArchive::new(f).unwrap();
        let names: Vec<String> = z.file_names().map(str::to_string).collect();
        assert!(!names.iter().any(|n| n == "1.16.5.jar"), "{names:?}");
        assert_eq!(names.iter().filter(|n| *n == "bcl-export.json").count(), 1);
        use std::io::Read;
        let mut e = z.by_name("bcl-export.json").unwrap();
        let mut text = String::new();
        e.read_to_string(&mut text).unwrap();
        assert!(!text.contains("old"), "不应读到实例里的旧配置：{text}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
