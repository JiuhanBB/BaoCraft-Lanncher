//! 版本元数据 —— 对应 PCL 的 `ModMinecraft.vb`（`McLibEntry` / `McJsonRuleCheck` /
//! `McLibListGetWithJson`）以及 `PCLCS/Minecraft/McVersion.cs`。
//!
//! 负责解析 Mojang 的版本 JSON、求值 `rules`、推导依赖库路径、合并 `inheritsFrom`。

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

/// `version_manifest_v2.json`。
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct VersionManifest {
    pub latest: LatestVersions,
    pub versions: Vec<VersionEntry>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LatestVersions {
    pub release: String,
    pub snapshot: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct VersionEntry {
    pub id: String,
    #[serde(rename = "type")]
    pub version_type: String,
    pub url: String,
    #[serde(default)]
    pub sha1: String,
    #[serde(rename = "releaseTime", default)]
    pub release_time: String,
    #[serde(default)]
    pub time: String,
}

/// 单个版本的完整 JSON。
#[derive(Debug, Clone, Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct VersionJson {
    pub id: String,
    #[serde(default)]
    pub inherits_from: Option<String>,
    /// 显式指定使用哪个版本的客户端 jar（官方规范字段 `jar`）。
    ///
    /// Forge / OptiFine 这类"继承版本"有时会写 `"jar": "1.12.2"`，
    /// 表示客户端 jar 用原版那个，而不是自己的 id。
    #[serde(default)]
    pub jar: Option<String>,
    #[serde(default)]
    pub main_class: Option<String>,
    #[serde(default)]
    pub assets: Option<String>,
    #[serde(default)]
    pub asset_index: Option<AssetIndex>,
    #[serde(default)]
    pub downloads: Option<Downloads>,
    #[serde(default)]
    pub libraries: Vec<Library>,
    #[serde(default)]
    pub arguments: Option<Arguments>,
    #[serde(default)]
    pub minecraft_arguments: Option<String>,
    #[serde(default)]
    pub java_version: Option<JavaVersion>,
    #[serde(rename = "type", default)]
    pub version_type: Option<String>,
    #[serde(default)]
    pub release_time: Option<String>,
    #[serde(default)]
    pub minimum_launcher_version: Option<i32>,
    /// 原样保留未知字段，便于写回。
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AssetIndex {
    pub id: String,
    #[serde(default)]
    pub sha1: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub total_size: u64,
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct Downloads {
    #[serde(default)]
    pub client: Option<DownloadArtifact>,
    #[serde(default)]
    pub server: Option<DownloadArtifact>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct DownloadArtifact {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub sha1: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct JavaVersion {
    #[serde(default)]
    pub component: String,
    /// 游戏要求的 Java 主版本（JSON 里的 `majorVersion`）。
    ///
    /// 这个字段曾经漏了 `camelCase`，导致 `majorVersion` 从来没被读进来，
    /// 结果一律退回 `required_major_for` 的粗粒度猜测 —— 1.21.x 全部猜成 21，
    /// 而新版游戏要 25，启动就是 `UnsupportedClassVersionError`。
    #[serde(default)]
    pub major_version: i32,
}

/// 依赖库条目。
#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct Library {
    /// Maven 坐标，例如 `org.lwjgl:lwjgl:3.3.1`。
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub downloads: Option<LibraryDownloads>,
    /// natives 映射，例如 `{"linux": "natives-linux"}`。
    #[serde(default)]
    pub natives: Option<HashMap<String, String>>,
    #[serde(default)]
    pub rules: Option<Vec<Rule>>,
    #[serde(default)]
    pub extract: Option<Extract>,
    /// 老版本 JSON 里偶尔直接给 `url`（Maven 仓库根）。
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct LibraryDownloads {
    #[serde(default)]
    pub artifact: Option<DownloadArtifact>,
    #[serde(default)]
    pub classifiers: Option<HashMap<String, DownloadArtifact>>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct Extract {
    #[serde(default)]
    pub exclude: Vec<String>,
}

/// `rules` 求值规则。
#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct Rule {
    pub action: String,
    #[serde(default)]
    pub os: Option<OsRule>,
    #[serde(default)]
    pub features: Option<HashMap<String, bool>>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct OsRule {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub arch: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
}

/// `arguments` 结构。
#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct Arguments {
    #[serde(default)]
    pub game: Vec<Value>,
    #[serde(default)]
    pub jvm: Vec<Value>,
}

// ---------------------------------------------------------------------------
// rules 求值
// ---------------------------------------------------------------------------

/// 当前平台是否被这组 `rules` 允许。
///
/// 语义与官方启动器一致：没有 `rules` 视为允许；否则取**最后一条匹配**的规则，
/// 它的 `action` 决定结果。
pub fn rules_allow(rules: Option<&Vec<Rule>>) -> bool {
    let Some(rules) = rules else { return true };
    if rules.is_empty() {
        return true;
    }
    let mut allowed = false;
    for rule in rules {
        if rule_matches(rule) {
            allowed = rule.action == "allow";
        }
    }
    allowed
}

fn rule_matches(rule: &Rule) -> bool {
    if let Some(os) = &rule.os {
        if let Some(name) = &os.name {
            if !name.eq_ignore_ascii_case(crate::paths::os_name()) {
                return false;
            }
        }
        if let Some(arch) = &os.arch {
            if !arch.eq_ignore_ascii_case(crate::paths::os_arch()) {
                return false;
            }
        }
        if let Some(version) = &os.version {
            // 形如 `^10\.` 的正则；解析失败时视为不匹配
            match regex::Regex::new(version) {
                Ok(re) => {
                    let os_ver = os_version_string();
                    if !re.is_match(&os_ver) {
                        return false;
                    }
                }
                Err(_) => return false,
            }
        }
    }
    if let Some(features) = &rule.features {
        // BCL 不实现 demo / custom resolution 之类的特性开关，一律按 false 处理
        for (key, want) in features {
            let actual = match key.as_str() {
                "is_demo_user" => false,
                "has_custom_resolution" => false,
                "has_quick_plays_support" => false,
                "is_quick_play_singleplayer" => false,
                "is_quick_play_multiplayer" => false,
                "is_quick_play_realms" => false,
                _ => false,
            };
            if actual != *want {
                return false;
            }
        }
    }
    true
}

pub(crate) fn os_version_string() -> String {
    #[cfg(target_os = "linux")]
    {
        if let Some(v) = read_os_release() {
            v
        } else {
            std::env::consts::OS.to_string()
        }
    }
    #[cfg(target_os = "windows")]
    {
        use std::sync::OnceLock;
        static CACHE: OnceLock<String> = OnceLock::new();
        // `ver` 只跑一次并缓存：rules 求值很频繁，不能每次都起进程
        CACHE
            .get_or_init(|| {
                // 这是一次性探测：不隐藏的话会在首次求值 rules 时闪一个黑窗
                let mut cmd = std::process::Command::new("cmd");
                cmd.args(["/c", "ver"]);
                crate::util::hide_console(&mut cmd);
                cmd.output()
                    .ok()
                    .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
                    .and_then(|s| parse_windows_ver(&s))
                    .unwrap_or_else(|| "windows".to_string())
            })
            .clone()
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        std::env::consts::OS.to_string()
    }
}

/// 从 `Microsoft Windows [Version 10.0.19045.4046]` 里取出 `10.0.19045.4046`。
///
/// 之前 Windows 上直接返回字面量 `"windows"`，于是所有 `os.version` 规则
/// （形如 `^10\.`）永远匹配不上——虽然用得少，但会静默丢掉依赖或参数。
pub fn parse_windows_ver(text: &str) -> Option<String> {
    // 英文系统是 `[Version 10.0.19045.4046]`，中文系统是 `[版本 10.0.19045.4046]`，
    // 所以别硬编码 `Version` 这个词，直接取方括号里最后一段像版本号的内容。
    let start = text.rfind('[')? + 1;
    let rest = &text[start..];
    let end = rest.find(']')?;
    let inner = &rest[..end];
    inner
        .split_whitespace()
        .rev()
        .find(|t| t.chars().next().is_some_and(|c| c.is_ascii_digit()) && t.contains('.'))
        .map(|t| {
            t.trim_matches(|c: char| !c.is_ascii_digit() && c != '.')
                .to_string()
        })
        .filter(|s| !s.is_empty())
}

#[cfg(target_os = "linux")]
fn read_os_release() -> Option<String> {
    let text = std::fs::read_to_string("/proc/sys/kernel/osrelease").ok()?;
    Some(text.trim().to_string())
}

// ---------------------------------------------------------------------------
// 依赖库
// ---------------------------------------------------------------------------

impl Library {
    /// 当前平台是否需要这个库。
    pub fn allowed(&self) -> bool {
        rules_allow(self.rules.as_ref())
    }

    /// 主产物（jar）的相对路径与下载信息。
    ///
    /// 注意：有些库（例如 `net.java.jinput:jinput-platform`）**只有** natives 分类器，
    /// 没有主产物。此时 `downloads` 段存在但 `artifact` 为空，不能按 Maven 坐标去猜，
    /// 否则会请求一个不存在的 404 路径。
    pub fn artifact(&self) -> Option<DownloadArtifact> {
        if let Some(dl) = &self.downloads {
            return dl.artifact.clone().filter(|a| !a.path.is_empty());
        }
        // 老版本 JSON 只给 name，需要自己推导
        let path = crate::paths::maven_to_path(&self.name)?;
        let base = self
            .url
            .clone()
            .unwrap_or_else(|| "https://libraries.minecraft.net/".to_string());
        Some(DownloadArtifact {
            url: format!("{}/{}", base.trim_end_matches('/'), path),
            path,
            sha1: String::new(),
            size: 0,
        })
    }

    /// natives 分类器（例如 `natives-linux`）。
    pub fn natives_classifier(&self) -> Option<String> {
        let natives = self.natives.as_ref()?;
        let key = crate::paths::os_name();
        let template = natives.get(key)?;
        Some(template.replace("${arch}", arch_bits()))
    }

    /// natives 包的下载信息。
    pub fn natives_artifact(&self) -> Option<DownloadArtifact> {
        let classifier = self.natives_classifier()?;
        if let Some(dl) = &self.downloads {
            if let Some(classifiers) = &dl.classifiers {
                if let Some(art) = classifiers.get(&classifier) {
                    if !art.path.is_empty() {
                        return Some(art.clone());
                    }
                }
            }
        }
        // 老格式：name + ":" + classifier
        let path = crate::paths::maven_to_path(&format!("{}:{}", self.name, classifier))?;
        Some(DownloadArtifact {
            path,
            sha1: String::new(),
            size: 0,
            url: String::new(),
        })
    }
}

fn arch_bits() -> &'static str {
    if cfg!(target_pointer_width = "64") {
        "64"
    } else {
        "32"
    }
}

// ---------------------------------------------------------------------------
// 参数求值
// ---------------------------------------------------------------------------

/// 把 `arguments` 里的一组条目按当前平台展开成字符串列表。
pub fn evaluate_arguments(args: &[Value]) -> Vec<String> {
    let mut out = Vec::new();
    for arg in args {
        match arg {
            Value::String(s) => out.push(s.clone()),
            Value::Object(map) => {
                let rules: Option<Vec<Rule>> = map
                    .get("rules")
                    .and_then(|r| serde_json::from_value(r.clone()).ok());
                if !rules_allow(rules.as_ref()) {
                    continue;
                }
                match map.get("value") {
                    Some(Value::String(s)) => out.push(s.clone()),
                    Some(Value::Array(items)) => {
                        for item in items {
                            if let Some(s) = item.as_str() {
                                out.push(s.to_string());
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 版本合并（inheritsFrom）
// ---------------------------------------------------------------------------

/// 把子版本合并到父版本上（子版本优先）。
///
/// 规则与官方启动器一致：`libraries` 取并集、`arguments` 追加、
/// 其余标量字段子版本有值则覆盖。
pub fn merge(parent: &VersionJson, child: &VersionJson) -> VersionJson {
    let mut merged = parent.clone();

    merged.id = child.id.clone();
    if child.main_class.is_some() {
        merged.main_class = child.main_class.clone();
    }
    if child.assets.is_some() {
        merged.assets = child.assets.clone();
    }
    if child.asset_index.is_some() {
        merged.asset_index = child.asset_index.clone();
    }
    if child.downloads.is_some() {
        merged.downloads = child.downloads.clone();
    }
    if child.java_version.is_some() {
        merged.java_version = child.java_version.clone();
    }
    if child.version_type.is_some() {
        merged.version_type = child.version_type.clone();
    }
    if child.release_time.is_some() {
        merged.release_time = child.release_time.clone();
    }
    if child.minecraft_arguments.is_some() {
        merged.minecraft_arguments = child.minecraft_arguments.clone();
    }
    if child.jar.is_some() {
        merged.jar = child.jar.clone();
    }

    // 依赖库：父在前，子在后；同一 key 以子为准。
    //
    // 注意要**整组替换**：真实版本 JSON 里同一个 `group:artifact` 可能有多条
    // （例如 1.16.5 的 `org.lwjgl:lwjgl` 有 3.2.1/3.2.2 × 平台 共 4 条，
    // 靠 rules 选一条）。只替换第一条会留下新旧版本混在一起的半吊子状态。
    let mut libs: Vec<Library> = parent.libraries.clone();
    for lib in &child.libraries {
        let key = lib_key(&lib.name);
        libs.retain(|l| lib_key(&l.name) != key);
        libs.push(lib.clone());
    }
    merged.libraries = libs;

    // 参数：父在前，子追加
    match (&parent.arguments, &child.arguments) {
        (Some(p), Some(c)) => {
            let mut game = p.game.clone();
            game.extend(c.game.clone());
            let mut jvm = p.jvm.clone();
            jvm.extend(c.jvm.clone());
            merged.arguments = Some(Arguments { game, jvm });
        }
        (None, Some(c)) => merged.arguments = Some(c.clone()),
        (Some(p), None) => merged.arguments = Some(p.clone()),
        (None, None) => merged.arguments = None,
    }

    merged.inherits_from = None;
    merged
}

/// 依赖库的合并键。
///
/// 只取 `group:artifact`（忽略版本，子版本应当覆盖父版本），但**保留 classifier**：
/// `org.lwjgl:lwjgl:3.3.1:natives-linux` 和 `org.lwjgl:lwjgl:3.3.1` 是两个不同的
/// 文件，合并掉会把主 jar 或平台 natives 之一弄丢。
fn lib_key(name: &str) -> String {
    let mut parts = name.split(':');
    let group = parts.next().unwrap_or("");
    let artifact = parts.next().unwrap_or("");
    let _version = parts.next();
    match parts.next() {
        Some(classifier) if !classifier.is_empty() => {
            format!("{group}:{artifact}:{classifier}")
        }
        _ => format!("{group}:{artifact}"),
    }
}

/// 从版本目录读取 JSON 文件。
pub fn load_from_file(path: &std::path::Path) -> Result<VersionJson> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("读取版本 JSON 失败：{}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("解析版本 JSON 失败：{}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_java_version_camel_case() {
        // 真实版本 JSON 里的字段名是 camelCase，漏了 rename_all 就永远读不到
        let json = r#"{
            "id": "1.21.4",
            "javaVersion": { "component": "java-runtime-delta", "majorVersion": 21 }
        }"#;
        let v: VersionJson = serde_json::from_str(json).unwrap();
        assert_eq!(v.java_version.unwrap().major_version, 21);
    }

    #[test]
    fn merge_prefers_child_java_version() {
        let parent: VersionJson = serde_json::from_str(
            r#"{"id":"1.21.4","javaVersion":{"component":"delta","majorVersion":21}}"#,
        )
        .unwrap();
        let child: VersionJson = serde_json::from_str(
            r#"{"id":"fabric-1.21.4","inheritsFrom":"1.21.4",
                "javaVersion":{"component":"delta","majorVersion":25}}"#,
        )
        .unwrap();
        let merged = merge(&parent, &child);
        assert_eq!(merged.java_version.unwrap().major_version, 25);
    }

    #[test]
    fn empty_rules_allow_everything() {
        assert!(rules_allow(None));
        assert!(rules_allow(Some(&vec![])));
    }

    #[test]
    fn last_matching_rule_wins() {
        let rules = vec![
            Rule {
                action: "allow".into(),
                ..Default::default()
            },
            Rule {
                action: "disallow".into(),
                os: Some(OsRule {
                    name: Some(crate::paths::os_name().to_string()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        ];
        assert!(!rules_allow(Some(&rules)));
    }

    #[test]
    fn rule_that_matches_nothing_disallows() {
        // 只允许"另一个系统" → 当前系统不匹配 → 该库被排除
        let other = if cfg!(windows) { "linux" } else { "windows" };
        let rules = vec![Rule {
            action: "allow".into(),
            os: Some(OsRule {
                name: Some(other.into()),
                ..Default::default()
            }),
            ..Default::default()
        }];
        assert!(!rules_allow(Some(&rules)));
    }

    #[test]
    fn catch_all_allow_then_disallow_one_os() {
        // 常见写法：先 allow 全部，再针对某个系统 disallow
        let rules = vec![
            Rule {
                action: "allow".into(),
                ..Default::default()
            },
            Rule {
                action: "disallow".into(),
                os: Some(OsRule {
                    name: Some("osx".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        ];
        if cfg!(target_os = "macos") {
            assert!(!rules_allow(Some(&rules)));
        } else {
            assert!(rules_allow(Some(&rules)));
        }
    }

    #[test]
    fn arguments_expand_and_filter() {
        let args: Vec<Value> = serde_json::from_str(
            r#"[
                "-Xmx2G",
                {"rules":[{"action":"disallow","os":{"name":"linux"}}],"value":"-Dwin=1"},
                {"rules":[{"action":"allow"}],"value":["--a","--b"]}
            ]"#,
        )
        .unwrap();
        let out = evaluate_arguments(&args);
        assert!(out.contains(&"-Xmx2G".to_string()));
        assert!(out.contains(&"--a".to_string()));
        if cfg!(target_os = "linux") {
            assert!(!out.contains(&"-Dwin=1".to_string()));
        }
    }

    #[test]
    fn library_with_only_classifiers_has_no_artifact() {
        // 真实案例：1.12.2 的 jinput-platform 只有 natives 分类器，没有主 jar
        let json = r#"{
            "name": "net.java.jinput:jinput-platform:2.0.5",
            "downloads": {
                "classifiers": {
                    "natives-linux": {
                        "path": "net/java/jinput/jinput-platform/2.0.5/jinput-platform-2.0.5-natives-linux.jar",
                        "sha1": "abc", "size": 10, "url": "https://example/x.jar"
                    }
                }
            },
            "natives": { "linux": "natives-linux", "windows": "natives-windows" }
        }"#;
        let lib: Library = serde_json::from_str(json).unwrap();
        assert!(lib.artifact().is_none(), "不应凭空推导主产物");
        assert!(lib.natives_artifact().is_some(), "应能取到 natives");
    }

    #[test]
    fn maven_library_path_is_derived() {
        let lib = Library {
            name: "org.lwjgl:lwjgl:3.3.1".into(),
            ..Default::default()
        };
        let art = lib.artifact().unwrap();
        assert_eq!(art.path, "org/lwjgl/lwjgl/3.3.1/lwjgl-3.3.1.jar");
    }

    #[test]
    fn merge_appends_libraries_and_overrides_main_class() {
        let parent = VersionJson {
            id: "parent".into(),
            main_class: Some("net.minecraft.client.main.Main".into()),
            libraries: vec![Library {
                name: "a:b:1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let child = VersionJson {
            id: "child".into(),
            main_class: Some("net.minecraftforge.Main".into()),
            libraries: vec![
                Library {
                    name: "a:b:2".into(),
                    ..Default::default()
                },
                Library {
                    name: "c:d:1".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let merged = merge(&parent, &child);
        assert_eq!(merged.id, "child");
        assert_eq!(
            merged.main_class.as_deref(),
            Some("net.minecraftforge.Main")
        );
        assert_eq!(merged.libraries.len(), 2);
        assert!(merged.libraries.iter().any(|l| l.name == "a:b:2"));
        assert!(merged.libraries.iter().any(|l| l.name == "c:d:1"));
    }

    #[test]
    fn merge_keeps_classifier_variants_apart() {
        let parent: VersionJson = serde_json::from_str(
            r#"{"id":"p","libraries":[{"name":"org.lwjgl:lwjgl:3.3.1"},
                                      {"name":"org.lwjgl:lwjgl:3.3.1:natives-linux"}]}"#,
        )
        .unwrap();
        let child: VersionJson = serde_json::from_str(
            r#"{"id":"c","inheritsFrom":"p","libraries":[{"name":"org.lwjgl:lwjgl:3.3.2"}]}"#,
        )
        .unwrap();
        let merged = merge(&parent, &child);
        // 子版本覆盖了主 jar 的版本，但 natives（带 classifier）必须还在
        assert_eq!(
            merged.libraries.len(),
            2,
            "{:?}",
            merged.libraries.iter().map(|l| &l.name).collect::<Vec<_>>()
        );
        assert!(merged
            .libraries
            .iter()
            .any(|l| l.name == "org.lwjgl:lwjgl:3.3.2"));
        assert!(merged
            .libraries
            .iter()
            .any(|l| l.name == "org.lwjgl:lwjgl:3.3.1:natives-linux"));
    }

    #[test]
    fn merge_replaces_same_artifact_regardless_of_version() {
        let parent: VersionJson =
            serde_json::from_str(r#"{"id":"p","libraries":[{"name":"g:a:1.0"}]}"#).unwrap();
        let child: VersionJson = serde_json::from_str(
            r#"{"id":"c","inheritsFrom":"p","libraries":[{"name":"g:a:2.0"}]}"#,
        )
        .unwrap();
        let merged = merge(&parent, &child);
        assert_eq!(merged.libraries.len(), 1);
        assert_eq!(merged.libraries[0].name, "g:a:2.0");
    }

    #[test]
    fn merge_replaces_whole_key_group() {
        // 父版本里同一个 artifact 有多条（真实 1.16.5 就是这种结构）
        let parent: VersionJson = serde_json::from_str(
            r#"{"id":"p","libraries":[
                {"name":"org.lwjgl:lwjgl:3.2.1"},
                {"name":"org.lwjgl:lwjgl:3.2.1:natives-linux"},
                {"name":"org.lwjgl:lwjgl:3.2.2"},
                {"name":"org.lwjgl:lwjgl:3.2.2:natives-linux"}]}"#,
        )
        .unwrap();
        let child: VersionJson = serde_json::from_str(
            r#"{"id":"c","inheritsFrom":"p","libraries":[{"name":"org.lwjgl:lwjgl:3.3.1"}]}"#,
        )
        .unwrap();
        let merged = merge(&parent, &child);
        // 主 jar 那组（无 classifier）被整组替换成子版本的 3.3.1
        let main: Vec<&String> = merged
            .libraries
            .iter()
            .map(|l| &l.name)
            .filter(|n| n.starts_with("org.lwjgl:lwjgl:") && !n.contains("natives"))
            .collect();
        assert_eq!(main, vec!["org.lwjgl:lwjgl:3.3.1"], "{main:?}");
        // natives 那组不受影响（不同 key）
        assert_eq!(
            merged
                .libraries
                .iter()
                .filter(|l| l.name.contains("natives-linux"))
                .count(),
            2
        );
    }

    #[test]
    fn parses_windows_version_from_ver_output() {
        assert_eq!(
            parse_windows_ver("Microsoft Windows [Version 10.0.19045.4046]\r\n"),
            Some("10.0.19045.4046".to_string())
        );
        assert!(parse_windows_ver("Microsoft Windows [版本 10.0.22631.3155]").is_some());
        assert_eq!(parse_windows_ver("no version here"), None);
        assert_eq!(parse_windows_ver(""), None);
        // 真实规则里的 ^10\. 能匹配上
        let re = regex::Regex::new("^10\\.").unwrap();
        assert!(
            re.is_match(&parse_windows_ver("Microsoft Windows [Version 10.0.19045.4046]").unwrap())
        );
    }

    #[test]
    fn rules_filter_by_arch_and_os() {
        // 本机是什么架构，就用"另一种"架构的规则来验证会被拒绝
        let other_arch = if cfg!(target_arch = "aarch64") {
            "x86_64"
        } else {
            "arm64"
        };
        let rule: Rule = serde_json::from_str(&format!(
            r#"{{"action":"allow","os":{{"name":"{}","arch":"{other_arch}"}}}}"#,
            crate::paths::os_name()
        ))
        .unwrap();
        assert!(!rule_matches(&rule), "其它架构的规则不应命中");

        // 同架构 + 同系统 → 命中
        let same: Rule = serde_json::from_str(&format!(
            r#"{{"action":"allow","os":{{"name":"{}","arch":"{}"}}}}"#,
            crate::paths::os_name(),
            crate::paths::os_arch()
        ))
        .unwrap();
        assert!(rule_matches(&same));
        assert!(rules_allow(Some(&vec![same])));

        // disallow 覆盖 allow（后者优先）
        let allow: Rule = serde_json::from_str(r#"{"action":"allow"}"#).unwrap();
        let deny: Rule = serde_json::from_str(r#"{"action":"disallow"}"#).unwrap();
        assert!(!rules_allow(Some(&vec![allow, deny])));
        assert!(rules_allow(None));
    }
}
