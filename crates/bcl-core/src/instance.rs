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
use anyhow::{Context, Result};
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

    /// 用于拼版本目录名的片段。
    pub fn slug(self) -> &'static str {
        match self {
            LoaderKind::Vanilla => "vanilla",
            LoaderKind::Fabric => "fabric",
            LoaderKind::Forge => "forge",
            LoaderKind::NeoForge => "neoforge",
            LoaderKind::Quilt => "quilt",
            LoaderKind::OptiFine => "optifine",
            LoaderKind::LiteLoader => "liteloader",
        }
    }

    /// 是否需要跑外部 installer（Forge 系）。
    pub fn needs_installer(self) -> bool {
        matches!(self, LoaderKind::Forge | LoaderKind::NeoForge)
    }

    /// 可以由 BCL 自动安装的加载器。
    pub const INSTALLABLE: [LoaderKind; 6] = [
        LoaderKind::Fabric,
        LoaderKind::Quilt,
        LoaderKind::Forge,
        LoaderKind::NeoForge,
        LoaderKind::OptiFine,
        LoaderKind::LiteLoader,
    ];
}

/// 选出默认应该选中的实例下标。
///
/// 顺序：上次运行过的版本 → 第一个「就绪」的版本 → `None`（列表为空）。
/// 上次选中的版本被删掉时，启动器不该把用户丢在一个缺文件的坏版本上。
pub fn choose_default_index(instances: &[Instance], last_id: &str) -> Option<usize> {
    if !last_id.is_empty() {
        if let Some(i) = instances.iter().position(|x| x.id == last_id) {
            return Some(i);
        }
    }
    if let Some(i) = instances
        .iter()
        .position(|x| x.state == InstanceState::Ready)
    {
        return Some(i);
    }
    None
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
    /// 原始 JSON 里的 `inheritsFrom`（合并后会被清空，所以单独存一份）。
    pub inherits_from: Option<String>,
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
            inherits_from: None,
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

        self.inherits_from = read_raw_inherits_from(&self.json_path);

        match self.resolve_json() {
            Ok(json) => {
                self.detect_loader(&json);
                // 游戏版本号取继承链的最根部（Fabric 版要显示成 1.16.5 而不是 fabric 的 id）
                self.mc_version = self.root_version_id();
                // Java 需求：JSON 里的 javaVersion 为准，但 jar 的 class 版本更高时以 jar 为准
                // （只信 JSON 会漏掉"JSON 写 21、jar 实际是 25"的情况，启动必崩）
                let from_json = json
                    .java_version
                    .as_ref()
                    .map(|j| j.major_version)
                    .filter(|v| *v > 0);
                let from_jar = self.jar_path();
                let from_jar = from_jar
                    .is_file()
                    .then(|| crate::java::jar_java_major(&from_jar))
                    .flatten();
                let heuristic = crate::java::required_major_for(&self.mc_version);
                self.java_major = from_json
                    .into_iter()
                    .chain(from_jar)
                    .chain(std::iter::once(heuristic))
                    .max()
                    .unwrap_or(heuristic);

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
                // 解析失败（最常见：父版本被删了）时仍然尽量把信息显示对，
                // 否则界面上会看到「Vanilla / 游戏版本 = 实例 id」这种误导。
                if let Some(parent) = self.inherits_from.clone() {
                    self.mc_version = parent;
                }
                if let Ok(text) = std::fs::read_to_string(&self.json_path) {
                    if let Ok(child) = serde_json::from_str::<VersionJson>(&text) {
                        self.detect_loader(&child);
                    }
                }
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
    /// Fabric / Forge 这类继承版本通常没有自己的 jar，要沿着 `inheritsFrom` 链往上找。
    pub fn jar_path(&self) -> PathBuf {
        let own = self.dir.join(format!("{}.jar", self.id));
        // 官方规范里的 `jar` 字段最权威：它显式说明"用哪个版本的客户端 jar"，
        // 优先于自己目录里的同名 jar（PCL 的 JarPath 也是这么取的）。
        if let Some(want) = read_raw_jar_field(&self.json_path) {
            let path = PATHS.version_dir(&want).join(format!("{want}.jar"));
            if path.is_file() {
                return path;
            }
        }
        if own.is_file() {
            return own;
        }
        let mut current = self.inherits_from.clone();
        for _ in 0..8 {
            let Some(parent) = current else { break };
            let jar = PATHS.version_dir(&parent).join(format!("{parent}.jar"));
            if jar.is_file() {
                return jar;
            }
            let parent_json = PATHS.version_dir(&parent).join(format!("{parent}.json"));
            current = read_raw_inherits_from(&parent_json);
        }
        own
    }

    /// 继承链最根部的版本 id（也就是真正的游戏版本号）。
    pub fn root_version_id(&self) -> String {
        let mut id = self.id.clone();
        let mut current = self.inherits_from.clone();
        for _ in 0..8 {
            let Some(parent) = current else { break };
            let parent_json = PATHS.version_dir(&parent).join(format!("{parent}.json"));
            if !parent_json.is_file() {
                break;
            }
            id = parent.clone();
            current = read_raw_inherits_from(&parent_json);
        }
        id
    }

    /// PCL `PathIndie`：决定存档 / Mod / 资源包放在版本目录还是共享 .minecraft 根目录。
    ///
    /// 全局 5 档（`LaunchArgumentIndieV2`）：0 关闭 / 1 仅可装 Mod /
    /// 2 仅非正式版 / 3 两者 / 4 全部；版本独立设置 `VersionArgumentIndieV2`
    /// 为 true/false 时优先，未设置时按全局档位判断，并且版本目录里只要
    /// 已经有 mods/saves 就自动视为隔离（PCL 的迁移兼容逻辑）。
    pub fn game_dir(&self, global_mode: i64) -> PathBuf {
        let settings = self.load_settings();
        if settings.has("VersionArgumentIndieV2") {
            return if settings.get_bool("VersionArgumentIndieV2", true) {
                self.dir.clone()
            } else {
                crate::paths::PATHS.game.clone()
            };
        }
        // 目录里已有 mods / saves → 自动隔离
        let has_mods = self.dir.join("mods").is_dir()
            && std::fs::read_dir(self.dir.join("mods"))
                .map(|mut it| it.next().is_some())
                .unwrap_or(false);
        let has_saves = self.dir.join("saves").is_dir()
            && std::fs::read_dir(self.dir.join("saves"))
                .map(|mut it| it.next().is_some())
                .unwrap_or(false);
        let modable = self.modable();
        let is_release = self
            .json
            .as_ref()
            .and_then(|j| j.version_type.as_deref())
            .map(|t| t == "release")
            .unwrap_or(true);
        let isolate = match global_mode {
            0 => false,
            1 => modable,
            2 => !is_release,
            3 => !is_release || modable,
            _ => true,
        };
        if isolate || has_mods || has_saves {
            self.dir.clone()
        } else {
            crate::paths::PATHS.game.clone()
        }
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

    /// 模组目录（版本目录下；供导出等内部用途使用）。
    ///
    /// 注意：游戏实际读哪个 mods 取决于版本隔离档位，见
    /// [`Instance::mods_dir_for`]。UI 里"装/读 Mod"必须用后者。
    pub fn mods_dir(&self) -> PathBuf {
        self.dir.join("mods")
    }

    /// 游戏实际读取的模组目录 = `PathIndie/mods`（对齐 PCL
    /// `Instance.PathIndie & "mods\"` 的所有 Mod 操作）。
    ///
    /// 之前 `mods_dir()` 永远返回版本目录下的 mods，而 `game_dir()` 在
    /// 「关闭隔离」档返回共享 `.minecraft` —— 于是 Mod 被装到游戏根本
    /// 不读的地方，装完看不见。
    pub fn mods_dir_for(&self, global_mode: i64) -> PathBuf {
        self.game_dir(global_mode).join("mods")
    }

    /// 从 `mainClass` / `id` 里推断加载器。
    fn detect_loader(&mut self, json: &VersionJson) {
        let main = json.main_class.clone().unwrap_or_default().to_lowercase();
        let id = self.id.to_lowercase();
        // 只看 mainClass + id 不够：整合包装出来的实例会被改成
        // `链式测试` 这种名字，主类也变成 launchwrapper，于是被误判成原版
        // （接着连「装 Mod」都会被拦住）。所以把库名和启动参数也纳入判断。
        let libs = json
            .libraries
            .iter()
            .map(|l| l.name.to_lowercase())
            .collect::<Vec<_>>()
            .join(" ");
        let args_text = {
            let mut t = String::new();
            if let Some(a) = &json.arguments {
                for v in a.game.iter().chain(a.jvm.iter()) {
                    if let Some(s) = v.as_str() {
                        t.push(' ');
                        t.push_str(&s.to_lowercase());
                    }
                }
            }
            if let Some(m) = &json.minecraft_arguments {
                t.push(' ');
                t.push_str(&m.to_lowercase());
            }
            t
        };
        let hay = format!("{main} {id} {libs} {args_text}");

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

/// 实例锁（对齐 PCL `McInstanceLock.IsLocked`）。
///
/// 某个版本正在被安装/补全/装加载器时，禁止启动、删除、重命名它，
/// 否则会一边删 jar 一边读 jar，启动到半成品。
#[derive(Debug, Default)]
pub struct InstanceLock {
    locked: Option<String>,
    active: bool,
}

impl InstanceLock {
    /// 开始一个会修改 `id` 的任务。
    pub fn begin(&mut self, id: &str) {
        self.locked = Some(id.to_string());
        self.active = true;
    }

    /// 开始一个与实例无关的任务（不锁任何版本）。
    pub fn begin_unscoped(&mut self) {
        self.locked = None;
        self.active = true;
    }

    /// 任务结束（成功或失败都要调）。
    pub fn clear(&mut self) {
        self.locked = None;
        self.active = false;
    }

    /// `id` 当前是否正被修改。
    pub fn is_locked(&self, id: &str) -> bool {
        self.active && self.locked.as_deref() == Some(id)
    }
}

/// 把实例复制成一个新 id（对应 PCL 的「复制版本」）。
///
/// 会一并重命名 `{id}.json` 与 `{id}.jar`，并改写 JSON 里的 `id` 字段，
/// 保证新实例能被正常识别。
pub fn clone_instance(from_id: &str, to_id: &str) -> Result<()> {
    use anyhow::Context;

    let from = PATHS.version_dir(from_id);
    let to = PATHS.version_dir(to_id);

    if !from.is_dir() {
        anyhow::bail!("源版本不存在：{from_id}");
    }
    if to.exists() {
        anyhow::bail!("目标版本已存在：{to_id}");
    }

    util::copy_dir_all(&from, &to).with_context(|| format!("复制 {from_id} → {to_id} 失败"))?;

    // 重命名 JSON 并改写 id
    let from_json = to.join(format!("{from_id}.json"));
    if from_json.is_file() {
        let text = std::fs::read_to_string(&from_json)?;
        let mut value: serde_json::Value =
            serde_json::from_str(&text).context("源版本 JSON 解析失败")?;
        value["id"] = serde_json::Value::String(to_id.to_string());
        util::write_atomic(
            &to.join(format!("{to_id}.json")),
            serde_json::to_string_pretty(&value)?.as_bytes(),
        )?;
        let _ = std::fs::remove_file(&from_json);
    }

    // 重命名 jar（如果有）
    let from_jar = to.join(format!("{from_id}.jar"));
    if from_jar.is_file() {
        std::fs::rename(&from_jar, to.join(format!("{to_id}.jar")))?;
    }

    Ok(())
}

/// 重命名一个实例（目录、json、jar 一起改）。
pub fn rename_instance(old_id: &str, new_id: &str) -> Result<()> {
    let old_dir = PATHS.version_dir(old_id);
    let new_dir = PATHS.version_dir(new_id);

    if old_id == new_id {
        return Ok(());
    }
    if !old_dir.is_dir() {
        anyhow::bail!("版本不存在：{old_id}");
    }
    if new_dir.exists() {
        anyhow::bail!("目标版本已存在：{new_id}");
    }

    // 先改目录名
    std::fs::rename(&old_dir, &new_dir)?;

    // 再改 json / jar 文件名
    let old_json = new_dir.join(format!("{old_id}.json"));
    if old_json.is_file() {
        let text = std::fs::read_to_string(&old_json)?;
        let mut value: serde_json::Value =
            serde_json::from_str(&text).context("版本 JSON 解析失败")?;
        value["id"] = serde_json::Value::String(new_id.to_string());
        util::write_atomic(
            &new_dir.join(format!("{new_id}.json")),
            serde_json::to_string_pretty(&value)?.as_bytes(),
        )?;
        let _ = std::fs::remove_file(&old_json);
    }

    let old_jar = new_dir.join(format!("{old_id}.jar"));
    if old_jar.is_file() {
        std::fs::rename(&old_jar, new_dir.join(format!("{new_id}.jar")))?;
    }

    Ok(())
}

/// 把实例目录打包成 zip（用于「导出为压缩包」）。
pub fn export_to_zip(id: &str, target: &Path) -> Result<u64> {
    use std::io::Write;

    let dir = PATHS.version_dir(id);
    if !dir.is_dir() {
        anyhow::bail!("版本不存在：{id}");
    }
    if let Some(parent) = target.parent() {
        util::create_dir_all(parent)?;
    }

    let file = std::fs::File::create(target)
        .with_context(|| format!("创建压缩包失败：{}", target.display()))?;
    let mut zip = zip::ZipWriter::new(file);
    let options: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    let mut count = 0u64;
    let mut stack = vec![dir.clone()];
    while let Some(current) = stack.pop() {
        for entry in std::fs::read_dir(&current)?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let Ok(rel) = path.strip_prefix(&dir) else {
                continue;
            };
            let name = rel.to_string_lossy().replace('\\', "/");
            zip.start_file(name, options)?;
            let data = std::fs::read(&path)?;
            zip.write_all(&data)?;
            count += 1;
        }
    }
    zip.finish()?;
    Ok(count)
}

/// 只读原始 JSON 里的 `inheritsFrom`，不做合并。
/// 读取版本 JSON 里的 `jar` 字段（用哪个版本的客户端 jar）。
fn read_raw_jar_field(json_path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(json_path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    value
        .get("jar")?
        .as_str()
        .map(str::to_string)
        .filter(|s| !s.trim().is_empty())
}

pub fn read_raw_inherits_from(json_path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(json_path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    value.get("inheritsFrom")?.as_str().map(str::to_string)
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
    fn reads_raw_inherits_from() {
        let dir = std::env::temp_dir().join("bcl-inherits-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("x.json");

        std::fs::write(&path, r#"{"id":"x","inheritsFrom":"1.16.5"}"#).unwrap();
        assert_eq!(read_raw_inherits_from(&path).as_deref(), Some("1.16.5"));

        std::fs::write(&path, r#"{"id":"y"}"#).unwrap();
        assert_eq!(read_raw_inherits_from(&path), None);
    }

    #[test]
    fn loader_slugs() {
        assert_eq!(LoaderKind::Fabric.slug(), "fabric");
        assert_eq!(LoaderKind::NeoForge.slug(), "neoforge");
        assert!(LoaderKind::Forge.needs_installer());
        assert!(!LoaderKind::Fabric.needs_installer());
    }

    #[test]
    fn display_name_includes_loader() {
        let mut i = Instance::new("1.20.1-fabric-0.15.7", Path::new("/tmp/x"));
        i.loader = LoaderKind::Fabric;
        i.loader_version = "0.15.7".into();
        assert!(i.display_name().contains("Fabric"));
        assert!(i.modable());
    }

    #[test]
    fn default_selection_prefers_last_then_ready() {
        let mut a = Instance::new("1.20.1", Path::new("/tmp/x/1.20.1"));
        a.state = InstanceState::NeedDownload; // 坏版本
        let mut b = Instance::new("1.16.5", Path::new("/tmp/x/1.16.5"));
        b.state = InstanceState::Ready;
        let list = vec![a, b];

        // 上次运行的是就绪版本 → 直接选它
        assert_eq!(choose_default_index(&list, "1.16.5"), Some(1));
        // 上次运行的是坏版本 → 仍按 id 命中（用户自己选的，尊重）
        assert_eq!(choose_default_index(&list, "1.20.1"), Some(0));
        // 上次运行的版本已被删除 → 退到第一个就绪版本，而不是第 0 个坏版本
        assert_eq!(choose_default_index(&list, "9.9.9"), Some(1));
        // 没有 last、列表里只有坏版本 → 不给选择（调用方保持原下标）
        let only_bad = vec![Instance::new("bad", Path::new("/tmp/x/bad"))];
        assert_eq!(choose_default_index(&only_bad, ""), None);
        // 空列表
        assert_eq!(choose_default_index(&[], "1.20.1"), None);
    }

    #[test]
    fn reads_jar_field_from_json() {
        let dir = std::env::temp_dir().join(format!("bcl-jarfield-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("v.json");
        std::fs::write(&p, r#"{"id":"x","jar":"1.16.5"}"#).unwrap();
        assert_eq!(read_raw_jar_field(&p), Some("1.16.5".to_string()));
        // 没有 jar 字段 / 空串 → None
        std::fs::write(&p, r#"{"id":"x"}"#).unwrap();
        assert_eq!(read_raw_jar_field(&p), None);
        std::fs::write(&p, r#"{"id":"x","jar":"  "}"#).unwrap();
        assert_eq!(read_raw_jar_field(&p), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_loader_from_libraries_and_arguments() {
        // 整合包装出来的实例：id 被改过、主类是 launchwrapper，
        // 只能靠库名/参数判断加载器
        let mut inst = Instance::new("我的整合包", Path::new("/tmp/x/我的整合包"));
        let json: VersionJson = serde_json::from_str(
            r#"{"id":"我的整合包","mainClass":"net.minecraft.launchwrapper.Launch",
                "minecraftArguments":"--tweakClass net.minecraftforge.fml.common.launcher.FMLTweaker --tweakClass optifine.OptiFineTweaker",
                "libraries":[{"name":"net.minecraftforge:forge:1.12.2-14.23.5.2859"}]}"#,
        )
        .unwrap();
        inst.detect_loader(&json);
        assert_eq!(inst.loader, LoaderKind::Forge, "应识别为 Forge");
        assert!(inst.modable(), "Forge 实例必须能装 Mod");

        // Fabric
        let mut fab = Instance::new("整合包A", Path::new("/tmp/x/a"));
        let json: VersionJson = serde_json::from_str(
            r#"{"id":"整合包A","mainClass":"net.fabricmc.loader.impl.launch.knot.KnotClient",
                "libraries":[{"name":"net.fabricmc:fabric-loader:0.15.7"}]}"#,
        )
        .unwrap();
        fab.detect_loader(&json);
        assert_eq!(fab.loader, LoaderKind::Fabric);

        // 纯 OptiFine（launchwrapper + OptiFineTweaker + optifine 库）
        let mut opt = Instance::new("OF包", Path::new("/tmp/x/of"));
        let json: VersionJson = serde_json::from_str(
            r#"{"id":"OF包","mainClass":"net.minecraft.launchwrapper.Launch",
                "minecraftArguments":"--tweakClass optifine.OptiFineTweaker",
                "libraries":[{"name":"optifine:OptiFine:HD_U_C5"}]}"#,
        )
        .unwrap();
        opt.detect_loader(&json);
        assert_eq!(opt.loader, LoaderKind::OptiFine);
        assert!(!opt.modable(), "纯 OptiFine 不算可装 Mod 的加载器");

        // 真原版
        let mut van = Instance::new("1.20.1", Path::new("/tmp/x/1.20.1"));
        let json: VersionJson = serde_json::from_str(
            r#"{"id":"1.20.1","mainClass":"net.minecraft.client.main.Main","libraries":[]}"#,
        )
        .unwrap();
        van.detect_loader(&json);
        assert_eq!(van.loader, LoaderKind::Vanilla);
    }

    #[test]
    fn broken_instance_still_shows_version_and_loader() {
        let dir = std::env::temp_dir().join(format!("bcl-broken-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let vdir = dir.join("versions/我的整合包");
        std::fs::create_dir_all(&vdir).unwrap();
        // 只有子版本 JSON，父版本 1.20.1 不在（被删了）
        std::fs::write(
            vdir.join("我的整合包.json"),
            r#"{"id":"我的整合包","inheritsFrom":"1.20.1",
                "mainClass":"net.fabricmc.loader.impl.launch.knot.KnotClient",
                "libraries":[{"name":"net.fabricmc:fabric-loader:0.15.7"}]}"#,
        )
        .unwrap();
        let mut inst = Instance::new("我的整合包", &vdir);
        inst.load().unwrap();
        assert_eq!(inst.state, InstanceState::Error, "父版本缺失应报错");
        assert_eq!(inst.mc_version, "1.20.1", "游戏版本应取 inheritsFrom");
        assert_eq!(inst.loader, LoaderKind::Fabric, "加载器仍应识别");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn instance_lock_only_blocks_the_affected_version() {
        let mut lock = InstanceLock::default();
        assert!(!lock.is_locked("1.20.1"));
        lock.begin("1.20.1");
        assert!(lock.is_locked("1.20.1"), "被修改的版本应被锁住");
        assert!(!lock.is_locked("1.12.2"), "其它版本不应被误锁");
        // 与实例无关的任务不锁任何版本
        lock.begin_unscoped();
        assert!(!lock.is_locked("1.20.1"));
        // 重新锁并清除
        lock.begin("1.12.2");
        assert!(lock.is_locked("1.12.2"));
        lock.clear();
        assert!(!lock.is_locked("1.12.2"));
        assert!(!lock.is_locked("1.20.1"));
    }

    #[test]
    fn mods_dir_follows_isolation_mode() {
        let dir = std::env::temp_dir().join(format!("bcl-modsfollow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let vdir = dir.join("versions/1.20.1");
        std::fs::create_dir_all(&vdir).unwrap();
        let inst = Instance::new("1.20.1", &vdir);

        // 全局模式 0（关闭隔离）→ Mod 目录在共享游戏根下
        let shared = inst.mods_dir_for(0);
        assert!(
            shared.starts_with(crate::paths::PATHS.game.as_path()),
            "关闭隔离时应指向共享目录，实际 {}",
            shared.display()
        );
        // 全局模式 4（全部隔离）→ 版本目录下
        let isolated = inst.mods_dir_for(4);
        assert_eq!(isolated, vdir.join("mods"));

        // 版本级显式开启隔离时，即使全局关闭也走版本目录
        let mut settings = inst.load_settings();
        settings.set("VersionArgumentIndieV2", true);
        inst.save_settings(&settings).unwrap();
        assert_eq!(inst.mods_dir_for(0), vdir.join("mods"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
