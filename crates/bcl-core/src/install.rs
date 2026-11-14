//! 版本安装与补全 —— 对应 PCL 的 `ModDownload.vb`（`DlClientFix` / `DlClientListMain`）
//! 以及 `install` 相关逻辑。
//!
//! 一次完整安装要拉四类东西：
//! 1. 版本 JSON 与客户端 jar；
//! 2. 依赖库（`libraries/`）；
//! 3. natives 包（解压到 `versions/<id>/natives/`）；
//! 4. 资源文件（`assets/objects/` + 索引）。

use crate::download::{DownloadOptions, Downloader, FileTask};
use crate::http::HttpClient;
use crate::instance::Instance;
use crate::loader::CancelToken;
use crate::loader::Task;
use crate::meta::{self, AssetIndex, VersionEntry, VersionJson, VersionManifest};
use crate::paths::PATHS;
use crate::util;
use anyhow::{Context, Result};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// 资源索引文件结构。
#[derive(Debug, Deserialize)]
struct AssetIndexFile {
    #[serde(default)]
    objects: HashMap<String, AssetObject>,
    /// 1.6.x：资源要按原名铺到 `assets/virtual/legacy/`（PCL 同款标记）。
    #[serde(rename = "virtual", default)]
    virtual_: bool,
    /// 1.5.2 及更早：资源要铺到实例目录的 `resources/`。
    #[serde(default)]
    map_to_resources: bool,
}

#[derive(Debug, Deserialize)]
struct AssetObject {
    hash: String,
    #[serde(default)]
    size: u64,
    /// 资源在索引里的逻辑路径（`objects` 的 key），virtual 模式要用它落盘。
    #[serde(skip)]
    name: String,
}

/// 安装器。
pub struct Installer {
    pub client: HttpClient,
    pub options: DownloadOptions,
}

impl Installer {
    pub fn new(client: HttpClient, options: DownloadOptions) -> Self {
        Installer { client, options }
    }

    /// 拉取版本清单。
    pub async fn fetch_manifest(&self, cancel: &CancelToken) -> Result<VersionManifest> {
        let urls = self.client.sources.version_manifest();
        let text = self
            .client
            .race_text(&urls, std::time::Duration::from_millis(600), cancel)
            .await
            .context("获取版本清单失败")?;
        serde_json::from_str(&text).context("解析版本清单失败")
    }

    /// 在清单里找某个版本。
    pub fn find_version<'a>(manifest: &'a VersionManifest, id: &str) -> Option<&'a VersionEntry> {
        manifest.versions.iter().find(|v| v.id == id)
    }

    /// 下载并保存某个版本的 JSON。
    pub async fn fetch_version_json(
        &self,
        entry: &VersionEntry,
        cancel: &CancelToken,
    ) -> Result<VersionJson> {
        let urls = self
            .client
            .sources
            .version_json(&entry.id, Some(&entry.url));
        let text = self
            .client
            .race_text(&urls, std::time::Duration::from_millis(600), cancel)
            .await
            .with_context(|| format!("获取 {} 的版本 JSON 失败", entry.id))?;

        let json: VersionJson = serde_json::from_str(&text)
            .with_context(|| format!("解析 {} 的版本 JSON 失败", entry.id))?;

        // 落盘
        let dir = PATHS.version_dir(&entry.id);
        util::create_dir_all(&dir)?;
        util::write_atomic(&dir.join(format!("{}.json", entry.id)), text.as_bytes())?;

        Ok(json)
    }

    /// 安装一个原版版本。
    pub async fn install_version(
        &self,
        version_id: &str,
        task: &Task,
        cancel: &CancelToken,
    ) -> Result<()> {
        crate::debug::debug_delay("安装开始").await;
        task.set_message("获取版本清单");
        let manifest = self.fetch_manifest(cancel).await?;

        let entry = Self::find_version(&manifest, version_id)
            .with_context(|| format!("版本清单里没有 {version_id}"))?
            .clone();

        task.set_message(format!("下载 {version_id} 的元数据"));
        let json = self.fetch_version_json(&entry, cancel).await?;

        task.set_message("解析文件列表");
        let files = self.build_file_tasks(&entry, &json, cancel).await?;
        let total: u64 = files.iter().filter_map(|f| f.size).sum();
        log::info!(
            "{} 需要 {} 个文件，共 {}",
            version_id,
            files.len(),
            util::format_bytes(total)
        );

        let downloader = Downloader::new(self.client.clone(), self.options.clone());
        let stats = downloader.run(files, task, cancel).await?;
        log::info!(
            "下载完成：{} 个下载，{} 个复用，{}，耗时 {:.1}s",
            stats.downloaded,
            stats.skipped,
            util::format_bytes(stats.bytes),
            stats.elapsed.as_secs_f64()
        );

        // 解压 natives
        task.set_message("解压 natives");
        let instance = Instance::new(version_id, &PATHS.version_dir(version_id));
        let mut instance = instance;
        instance.json = Some(json.clone());
        let natives_dir = instance.dir.join("natives");
        extract_natives(&json, &natives_dir)?;

        task.set_progress(1.0);
        Ok(())
    }

    /// 为一个已存在的实例补全缺失文件。
    pub async fn repair_instance(
        &self,
        instance: &Instance,
        task: &Task,
        cancel: &CancelToken,
    ) -> Result<()> {
        let json = instance.resolve_json()?;
        let entry = VersionEntry {
            id: instance.id.clone(),
            version_type: json
                .version_type
                .clone()
                .unwrap_or_else(|| "release".into()),
            url: String::new(),
            sha1: String::new(),
            release_time: String::new(),
            time: String::new(),
        };
        let files = self.build_file_tasks(&entry, &json, cancel).await?;
        let downloader = Downloader::new(self.client.clone(), self.options.clone());
        downloader.run(files, task, cancel).await?;

        let natives_dir = instance.dir.join("natives");
        extract_natives(&json, &natives_dir)?;
        task.set_progress(1.0);
        Ok(())
    }

    /// 安装一个"profile 型"版本（Fabric / Quilt 这类只有 libraries、靠 inheritsFrom 继承的版本）。
    pub async fn install_profile(
        &self,
        instance_id: &str,
        task: &Task,
        cancel: &CancelToken,
    ) -> Result<()> {
        let path = PATHS
            .version_dir(instance_id)
            .join(format!("{instance_id}.json"));
        let json = meta::load_from_file(&path)?;

        let entry = VersionEntry {
            id: instance_id.to_string(),
            version_type: "release".into(),
            url: String::new(),
            sha1: String::new(),
            release_time: String::new(),
            time: String::new(),
        };

        let files = self.build_file_tasks(&entry, &json, cancel).await?;
        let downloader = Downloader::new(self.client.clone(), self.options.clone());
        downloader.run(files, task, cancel).await?;
        task.set_progress(1.0);
        Ok(())
    }

    /// 只生成下载清单，不真正下载 —— 用于预估大小、检查规则求值。
    pub async fn plan_files(
        &self,
        version_id: &str,
        cancel: &CancelToken,
    ) -> Result<Vec<FileTask>> {
        let manifest = self.fetch_manifest(cancel).await?;
        let entry = Self::find_version(&manifest, version_id)
            .with_context(|| format!("版本清单里没有 {version_id}"))?
            .clone();
        let json = self.fetch_version_json(&entry, cancel).await?;
        self.build_file_tasks(&entry, &json, cancel).await
    }

    /// 构造下载清单。
    async fn build_file_tasks(
        &self,
        entry: &VersionEntry,
        json: &VersionJson,
        cancel: &CancelToken,
    ) -> Result<Vec<FileTask>> {
        let mut files: Vec<FileTask> = Vec::new();

        // 1. 客户端 jar
        if let Some(dl) = &json.downloads {
            if let Some(client) = &dl.client {
                if !client.url.is_empty() {
                    let path = PATHS
                        .version_dir(&entry.id)
                        .join(format!("{}.jar", entry.id));
                    files.push(
                        FileTask::new(path, self.client.sources.client_jar(&entry.id, &client.url))
                            .with_size(client.size)
                            .with_sha1(client.sha1.clone()),
                    );
                }
            }
        }

        // 2. 依赖库
        for lib in &json.libraries {
            if !lib.allowed() {
                continue;
            }
            if let Some(art) = lib.artifact() {
                let local = PATHS.libraries().join(&art.path);
                let urls = if art.url.is_empty() {
                    self.client
                        .sources
                        .library(&art.path, &default_library_url(&art.path))
                } else {
                    vec![art.url.clone()]
                };
                files.push(
                    FileTask::new(local, urls)
                        .with_size(art.size)
                        .with_sha1(art.sha1.clone()),
                );
            }
            if let Some(natives) = lib.natives_artifact() {
                let local = PATHS.libraries().join(&natives.path);
                let urls = if natives.url.is_empty() {
                    self.client
                        .sources
                        .library(&natives.path, &default_library_url(&natives.path))
                } else {
                    vec![natives.url.clone()]
                };
                files.push(
                    FileTask::new(local, urls)
                        .with_size(natives.size)
                        .with_sha1(natives.sha1.clone()),
                );
            }
        }

        // 3. 资源索引 + 资源对象
        if let Some(index) = &json.asset_index {
            let index_path = PATHS
                .assets()
                .join("indexes")
                .join(format!("{}.json", index.id));
            if !index.url.is_empty() {
                files.push(
                    FileTask::new(
                        index_path.clone(),
                        self.client.sources.asset_index(&index.id, &index.url),
                    )
                    .with_size(index.size)
                    .with_sha1(index.sha1.clone()),
                );
            }

            // 索引已经在本地就直接读，否则等下载完再读
            let objects = if index_path.is_file() {
                read_asset_index(&index_path)?
            } else {
                let text = self
                    .client
                    .get_text(
                        &self.client.sources.asset_index(&index.id, &index.url),
                        cancel,
                    )
                    .await?;
                util::write_atomic(&index_path, text.as_bytes())?;
                parse_asset_objects(&text)?
            };

            // 1.6 / 1.5.2 的资源要按原名铺到 virtual/legacy 或 <实例>/resources，
            // 否则游戏找不到语言文件与音效（表现为「无声音、界面全英文」）。
            let mode = asset_mode(&std::fs::read_to_string(&index_path).unwrap_or_default());
            let instance_dir = PATHS.version_dir(&entry.id);
            for obj in objects {
                let local = asset_local_path(mode, &obj.name, &obj.hash, &instance_dir);
                if local.is_file() {
                    continue;
                }
                files.push(
                    FileTask::new(local, self.client.sources.asset(&obj.hash, None))
                        .with_size(obj.size)
                        .with_sha1(obj.hash.clone()),
                );
            }
        }

        Ok(files)
    }
}

fn default_library_url(maven_path: &str) -> String {
    format!("https://libraries.minecraft.net/{maven_path}")
}

fn read_asset_index(path: &Path) -> Result<Vec<AssetObject>> {
    let text = std::fs::read_to_string(path)?;
    parse_asset_objects(&text)
}

fn parse_asset_objects(text: &str) -> Result<Vec<AssetObject>> {
    let file: AssetIndexFile = serde_json::from_str(text).context("解析资源索引失败")?;
    Ok(file
        .objects
        .into_iter()
        .map(|(name, mut obj)| {
            obj.name = name;
            obj
        })
        .collect())
}

/// 资源索引的落盘模式（PCL `McAssetsListGet` 的三分支）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AssetMode {
    /// 现代版本：`assets/objects/<2>/<hash>`
    #[default]
    Objects,
    /// 1.6.x：`assets/virtual/legacy/<原名>`
    Virtual,
    /// 1.5.2 及更早：`<实例>/resources/<原名>`
    Resources,
}

/// 读取索引里的模式标记（用反序列化结构，避免再解析一遍 JSON）。
pub fn asset_mode(text: &str) -> AssetMode {
    match serde_json::from_str::<AssetIndexFile>(text) {
        Ok(f) if f.map_to_resources => AssetMode::Resources,
        Ok(f) if f.virtual_ => AssetMode::Virtual,
        _ => AssetMode::Objects,
    }
}

/// 某个资源在实际游戏目录里的落盘路径。
pub fn asset_local_path(mode: AssetMode, name: &str, hash: &str, instance_dir: &Path) -> PathBuf {
    match mode {
        AssetMode::Objects => PATHS
            .assets()
            .join("objects")
            .join(&hash[..2.min(hash.len())])
            .join(hash),
        AssetMode::Virtual => PATHS.assets().join("virtual/legacy").join(name),
        AssetMode::Resources => instance_dir.join("resources").join(name),
    }
}

/// 把 `extract.exclude` 里的正则编译出来（官方语义：整串匹配）。
///
/// 非法正则会静默跳过——宁可多解压几个文件，也不要因为一条坏规则整包失败。
pub fn compile_excludes(patterns: &[String]) -> Vec<regex::Regex> {
    patterns
        .iter()
        .filter_map(|pat| regex::Regex::new(&format!("^(?:{pat})$")).ok())
        .collect()
}

/// 某个 zip 条目是否命中排除规则。
pub fn is_excluded(excludes: &[regex::Regex], name: &str) -> bool {
    excludes.iter().any(|re| re.is_match(name))
}

/// 把 natives 包解压到目标目录。
pub fn extract_natives(json: &VersionJson, dest: &Path) -> Result<()> {
    // 1.13+（新格式 arguments）用 LWJGL3：原生库在 classpath 的 natives jar
    // 里，由 LWJGL 自行加载。启动器解压一份到 -Djava.library.path 反而可能
    // 让旧库优先于 jar 里的库被加载。PCL 的 McLaunchNatives 也只对老格式做。
    // 老格式（minecraftArguments）才需要解压，给 -Djava.library.path 用。
    if json.arguments.is_some() && json.minecraft_arguments.is_none() {
        return Ok(());
    }
    util::create_dir_all(dest)?;

    // 解压前先清空：切换加载器 / Java 位数后，旧的 .so/.dll 可能与新库冲突
    // （典型症状是 UnsatisfiedLinkError）。natives 目录本来就是一次性产物。
    if let Ok(rd) = std::fs::read_dir(dest) {
        for entry in rd.flatten() {
            let path = entry.path();
            if path.is_file() {
                let _ = std::fs::remove_file(&path);
            }
        }
    }

    for lib in &json.libraries {
        if !lib.allowed() {
            continue;
        }
        let Some(natives) = lib.natives_artifact() else {
            continue;
        };
        let jar = PATHS.libraries().join(&natives.path);
        if !jar.is_file() {
            log::warn!("natives 包缺失，跳过：{}", jar.display());
            continue;
        }
        let file = std::fs::File::open(&jar)
            .with_context(|| format!("打开 natives 失败：{}", jar.display()))?;
        let mut archive = match zip::ZipArchive::new(file) {
            Ok(a) => a,
            Err(e) => {
                log::warn!("natives 包不是有效 zip（{}）：{e}", jar.display());
                continue;
            }
        };

        // 官方规范里 `extract.exclude` 是**正则**（如 `META-INF/.*`），
        // 而且匹配语义是整串匹配（等价 Java 的 `String.matches`）。
        // 之前用 `starts_with`，导致 `META-INF/.*` 这类规则永远匹配不上。
        let excludes: Vec<regex::Regex> = lib
            .extract
            .as_ref()
            .map(|e| compile_excludes(&e.exclude))
            .unwrap_or_default();

        for i in 0..archive.len() {
            let mut entry = match archive.by_index(i) {
                Ok(e) => e,
                Err(_) => continue,
            };
            let Some(name) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
                continue; // 防 zip slip
            };
            let name_str = name.to_string_lossy().to_string();

            // 跳过 META-INF 与排除项
            if name_str.starts_with("META-INF/") {
                continue;
            }
            if excludes.iter().any(|re| re.is_match(&name_str)) {
                continue;
            }
            if entry.is_dir() {
                continue;
            }

            let target = dest.join(&name);
            if let Some(parent) = target.parent() {
                util::create_dir_all(parent)?;
            }
            if let Ok(mut out) = std::fs::File::create(&target) {
                let _ = std::io::copy(&mut entry, &mut out);
            }
        }
    }

    Ok(())
}

/// 资源索引路径辅助。
pub fn asset_index_path(index: &AssetIndex) -> PathBuf {
    PATHS
        .assets()
        .join("indexes")
        .join(format!("{}.json", index.id))
}

/// 统计某个版本还需要下载多少字节（用于 UI 预估）。
pub fn estimate_install_size(json: &VersionJson) -> u64 {
    let mut total = 0u64;
    if let Some(dl) = &json.downloads {
        if let Some(client) = &dl.client {
            total += client.size;
        }
    }
    for lib in &json.libraries {
        if let Some(art) = lib.artifact() {
            total += art.size;
        }
    }
    if let Some(index) = &json.asset_index {
        total += index.total_size;
    }
    total
}

/// 读取本地已安装版本的 JSON。
pub fn read_local_version(id: &str) -> Result<VersionJson> {
    let path = PATHS.version_dir(id).join(format!("{id}.json"));
    meta::load_from_file(&path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_asset_objects() {
        let text = r#"{"objects":{"a.png":{"hash":"abc123","size":10},"b.png":{"hash":"def456","size":20}}}"#;
        let objs = parse_asset_objects(text).unwrap();
        assert_eq!(objs.len(), 2);
        assert!(objs.iter().any(|o| o.hash == "abc123" && o.size == 10));
    }

    #[test]
    fn estimates_size_from_downloads() {
        let json = VersionJson {
            downloads: Some(meta::Downloads {
                client: Some(meta::DownloadArtifact {
                    size: 1000,
                    ..Default::default()
                }),
                server: None,
            }),
            ..Default::default()
        };
        assert_eq!(estimate_install_size(&json), 1000);
    }

    #[test]
    fn asset_mode_follows_index_flags() {
        assert_eq!(asset_mode(r#"{"objects":{}}"#), AssetMode::Objects);
        assert_eq!(
            asset_mode(r#"{"objects":{},"virtual":true}"#),
            AssetMode::Virtual
        );
        assert_eq!(
            asset_mode(r#"{"objects":{},"map_to_resources":true}"#),
            AssetMode::Resources
        );
        // 非法 JSON 退回默认
        assert_eq!(asset_mode("not json"), AssetMode::Objects);
    }

    #[test]
    fn asset_local_path_maps_by_mode() {
        let inst = Path::new("/tmp/bcl-inst");
        let hash = "abcdef1234567890";
        // 现代版本：objects/<2>/<hash>
        let p = asset_local_path(AssetMode::Objects, "minecraft/lang/zh_cn.json", hash, inst);
        assert!(p.ends_with(format!("objects/ab/{hash}")), "{}", p.display());
        // 1.6：virtual/legacy/<原名>
        let v = asset_local_path(AssetMode::Virtual, "minecraft/lang/zh_cn.json", hash, inst);
        assert!(
            v.ends_with("virtual/legacy/minecraft/lang/zh_cn.json"),
            "{}",
            v.display()
        );
        // 1.5.2：<实例>/resources/<原名>
        let r = asset_local_path(AssetMode::Resources, "lang/zh_CN.lang", hash, inst);
        assert!(r.ends_with("resources/lang/zh_CN.lang"), "{}", r.display());
    }

    #[test]
    fn parse_asset_objects_keeps_names() {
        let objs = parse_asset_objects(
            r#"{"objects":{"minecraft/lang/zh_cn.json":{"hash":"aa11","size":10},
                           "sound/a.ogg":{"hash":"bb22","size":20}}}"#,
        )
        .unwrap();
        assert_eq!(objs.len(), 2);
        assert!(objs.iter().any(|o| o.name == "minecraft/lang/zh_cn.json"));
        assert!(objs.iter().any(|o| o.name == "sound/a.ogg"));
    }

    #[test]
    fn extract_natives_clears_stale_files() {
        let dir = std::env::temp_dir().join(format!("bcl-natives-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // 放一个「上一轮遗留」的旧库
        std::fs::write(dir.join("liblwjgl64.so"), b"stale").unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();

        // 用空 libraries 解压：旧文件应被清掉，目录本身保留
        let json: crate::meta::VersionJson =
            serde_json::from_str(r#"{"id":"x","libraries":[]}"#).unwrap();
        extract_natives(&json, &dir).unwrap();
        assert!(!dir.join("liblwjgl64.so").exists(), "旧的 natives 应被清理");
        assert!(dir.is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn natives_excludes_use_full_match_regex() {
        let pats = vec!["META-INF/.*".to_string(), ".*\\.class".to_string()];
        let ex = compile_excludes(&pats);
        // 整串匹配：META-INF 下的任意层级都排除
        assert!(is_excluded(&ex, "META-INF/MANIFEST.MF"));
        assert!(is_excluded(&ex, "META-INF/versions/9/extra.txt"));
        // 不以 META-INF 开头的同名片段不该被排除
        assert!(!is_excluded(&ex, "docs/META-INF/readme.md"));
        assert!(is_excluded(&ex, "a/B.class"));
        assert!(!is_excluded(&ex, "a.class.txt"));
        // 正常的 natives 文件保留
        assert!(!is_excluded(&ex, "liblwjgl.so"));
        // 非法正则被跳过而不是整包失败
        let bad = compile_excludes(&["[".to_string()]);
        assert!(bad.is_empty());
    }

    #[test]
    fn modern_format_does_not_extract_natives() {
        let dir = std::env::temp_dir().join(format!("bcl-natmodern-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // 放一个「本该由 LWJGL3 从 jar 加载」的库，启动器不该碰它
        std::fs::write(dir.join("libglfw.so"), b"from-jar").unwrap();
        let json: crate::meta::VersionJson = serde_json::from_str(
            r#"{"id":"1.20.1","libraries":[],"arguments":{"game":[],"jvm":[]}}"#,
        )
        .unwrap();
        extract_natives(&json, &dir).unwrap();
        assert!(
            dir.join("libglfw.so").is_file(),
            "新格式不该清空/重解压 natives 目录"
        );
        // 老格式仍会解压（清掉旧文件）
        let legacy: crate::meta::VersionJson = serde_json::from_str(
            r#"{"id":"1.12.2","libraries":[],"minecraftArguments":"--username ${auth_player_name}"}"#,
        )
        .unwrap();
        extract_natives(&legacy, &dir).unwrap();
        assert!(!dir.join("libglfw.so").exists(), "老格式应清空旧 natives");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
