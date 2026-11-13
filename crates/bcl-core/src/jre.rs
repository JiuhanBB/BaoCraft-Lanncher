//! Mojang Java 运行时自动下载 —— 对应 PCL 的 `ModJava.vb::SelectOrDownloadJava`
//! 里"电脑中没有合适的 Java，获取 Mojang 提供的 Java 下载列表"那一整段。
//!
//! PCL 只处理 `windows-x64`（`all.json` 里写死了这个 key），BCL 按当前
//! 平台选 `linux` / `windows-x64` / `mac-os` / `mac-os-arm64` 等，覆盖五端。
//!
//! 流程：
//! 1. 拉 `all.json`（官方 + BMCLAPI 镜像），列出所有 component 及其版本；
//! 2. 按需要的 Java 主版本挑一个 component（优先 Mojang 推荐的
//!    `java-runtime-delta` / `epsilon` 命名，其次取满足要求的最低版本，
//!    和 `select_best` 的"刚好够用"策略一致）；
//! 3. 拉该 component 的 `manifest.json`，把 `files` 展开成
//!    `FileTask`（目录跳过、link 用硬链接/复制还原、可执行文件加权限）；
//! 4. 用现有 `Downloader` 下载（自带并发、分片、SHA1 校验、断点续传）；
//! 5. 下载完成后 `probe` 一次 `bin/java`，确认可用。
//!
//! 装到 `PATHS.appdata/runtime/<component>/`，和 PCL 的
//! `AppData\.minecraft\runtime\<component>\` 对应。

use crate::download::{DownloadOptions, Downloader, FileTask};
use crate::http::HttpClient;
use crate::java::{probe, JavaInstall};
use crate::loader::{CancelToken, Task};
use crate::paths::PATHS;
use anyhow::{Context, Result};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

/// Mojang Java 运行时清单地址（`all.json`）。
const ALL_OFFICIAL: &str = "https://piston-meta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
const ALL_MIRROR: &str = "https://bmclapi2.bangbang93.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";

/// 当前平台在 `all.json` 里的 key。
pub fn platform_key() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64" | "aarch64") if std::env::consts::ARCH == "x86_64" => "windows-x64",
        ("windows", "x86") => "windows-x86",
        ("windows", "aarch64") => "windows-arm64",
        ("macos", "aarch64") => "mac-os-arm64",
        ("macos", _) => "mac-os",
        ("linux", "x86") => "linux-i386",
        _ => "linux",
    }
}

/// 一个可选的 Java 组件。
#[derive(Debug, Clone)]
pub struct JavaComponent {
    pub name: String,
    pub version: String,
    pub major: i32,
    pub released: String,
    pub manifest_url: String,
}

impl JavaComponent {
    pub fn display(&self) -> String {
        format!("{} · Java {} ({})", self.name, self.major, self.version)
    }
}

/// 列出 Mojang 为当前平台提供的所有 Java 组件（按主版本升序）。
pub async fn list_components(
    client: &HttpClient,
    cancel: &CancelToken,
) -> Result<Vec<JavaComponent>> {
    let urls = vec![ALL_OFFICIAL.to_string(), ALL_MIRROR.to_string()];
    let text = client.get_text(&urls, cancel).await?;
    let raw: Value = serde_json::from_str(&text).context("解析 Java 运行时清单失败")?;

    let key = platform_key();
    let obj = raw
        .as_object()
        .and_then(|m| {
            m.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .and_then(|(_, v)| v.as_object())
        })
        .ok_or_else(|| anyhow::anyhow!("Mojang 清单里没有当前平台的 Java（{key}）"))?;

    let mut out: Vec<JavaComponent> = Vec::new();
    for (name, value) in obj {
        if name == "minecraft-java-exe" {
            continue; // 只有 exe，不是完整 Java
        }
        // 每个 component 是数组，取第一个可用条目
        let Some(item) = value.as_array().and_then(|a| a.first()) else {
            continue;
        };
        let version = item
            .pointer("/version/name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let released = item
            .pointer("/version/released")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let manifest_url = item
            .pointer("/manifest/url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let Some(major) = parse_java_major(&version) else {
            continue;
        };
        if version.is_empty() || manifest_url.is_empty() {
            continue;
        }
        out.push(JavaComponent {
            name: name.clone(),
            version,
            major,
            released,
            manifest_url,
        });
    }
    out.sort_by(|a, b| a.major.cmp(&b.major).then(a.version.cmp(&b.version)));
    Ok(out)
}

/// 从 `21.0.7` / `8u202` / `17.0.1.12.1` 解析 Java 主版本。
fn parse_java_major(name: &str) -> Option<i32> {
    let s = name.trim();
    if s.starts_with("8u") || s.starts_with("1.8") {
        return Some(8);
    }
    let first = s.split(['.', '_', '-', '+']).next().unwrap_or("");
    let major: i32 = first.parse().ok()?;
    (major >= 8).then_some(major)
}

/// 为所需 Java 主版本挑一个组件。
///
/// 策略：优先"刚好够用"的最低主版本（避免给 1.16 装 Java 25）；
/// 同主版本里优先 Mojang 官方推荐的全量运行时（`java-runtime-*`），
/// 其次按发布时间取新的。
pub fn choose_component(
    components: &[JavaComponent],
    required_major: i32,
) -> Option<JavaComponent> {
    components
        .iter()
        .filter(|c| c.major >= required_major)
        .min_by(|a, b| {
            a.major
                .cmp(&b.major)
                // 官方运行时优先于 jre-legacy / gamma-snapshot
                .then(preferred_rank(b).cmp(&preferred_rank(a)))
                .then(b.released.cmp(&a.released))
        })
        .cloned()
}

fn preferred_rank(c: &JavaComponent) -> i32 {
    if c.name.starts_with("java-runtime-") && !c.name.ends_with("-snapshot") {
        3
    } else if c.name == "jre-legacy" {
        2
    } else {
        1
    }
}

/// 一个 JRE 文件清单项。
#[derive(Debug, Clone)]
struct FileEntry {
    path: String,
    kind: EntryKind,
    executable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum EntryKind {
    File,
    Directory,
    Link(String),
}

/// 下载并安装一个 Java 组件。返回探测后的 `JavaInstall`。
/// 在 `<appdata>/runtime/` 里找**已经装好且能跑**的指定主版本 Java。
///
/// 对应 PCL `SelectOrDownloadJava` 的"先选后下"：本机已有满足要求的运行时
/// 就直接复用，不要重复下载几十 MB。
pub async fn installed_matching(major: i32) -> Option<JavaInstall> {
    let root = crate::paths::PATHS.appdata.join("runtime");
    let rd = std::fs::read_dir(&root).ok()?;
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    for entry in rd.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let exe = dir.join("bin").join(crate::java::java_exe_name());
        if exe.is_file() {
            candidates.push(exe);
        }
    }
    // 按目录名排序，保证结果稳定（gamma 与 delta 之间选谁不看运气）
    candidates.sort();
    let list = crate::java::probe_paths(candidates).await;
    list.into_iter()
        .filter(|j| j.major == major)
        .min_by(|a, b| a.path.cmp(&b.path))
}

pub async fn install_component(
    client: &HttpClient,
    component: &JavaComponent,
    options: DownloadOptions,
    task: &Task,
    cancel: &CancelToken,
) -> Result<JavaInstall> {
    let root = PATHS.appdata.join("runtime").join(&component.name);
    // 记录是不是本次新建的：安装失败时只清理自己建的空壳，
    // 绝不删掉用户原本就有的运行时。
    let created_here = !root.exists();
    crate::util::create_dir_all(&root)?;
    let result = install_component_inner(client, component, options, task, cancel, &root).await;
    if result.is_err() && created_here {
        log::warn!("Java 安装失败，清理半成品目录：{}", root.display());
        let _ = std::fs::remove_dir_all(&root);
    }
    result
}

async fn install_component_inner(
    client: &HttpClient,
    component: &JavaComponent,
    options: DownloadOptions,
    task: &Task,
    cancel: &CancelToken,
    root: &std::path::Path,
) -> Result<JavaInstall> {
    // 1. 拉文件清单（官方 + 镜像）
    let mirror_url = component
        .manifest_url
        .replace("piston-meta.mojang.com", "bmclapi2.bangbang93.com");
    let text = client
        .get_text(&[component.manifest_url.clone(), mirror_url], cancel)
        .await
        .context("下载 Java 文件清单失败")?;
    let raw: Value = serde_json::from_str(&text).context("解析 Java 文件清单失败")?;

    // 2. 展开成下载任务 + 后处理指令
    let files_obj = raw
        .pointer("/files")
        .and_then(Value::as_object)
        .ok_or_else(|| anyhow::anyhow!("Java 文件清单缺少 files"))?;

    let mut tasks = Vec::new();
    let mut entries = Vec::new();
    let mut seen_dirs: HashSet<PathBuf> = HashSet::new();
    // 这三个 sha1 是 PCL #3827 提到的重复大文件，跳过
    const SKIP_SHA1: &[&str] = &[
        "12976a6c2b227cbac58969c1455444596c894656",
        "c80e4bab46e34d02826eab226a4441d0970f2aba",
        "84d2102ad171863db04e7ee22a259d1f6c5de4a5",
    ];

    for (rel, value) in files_obj {
        if !safe_relative(rel) {
            continue; // 拒绝越界路径
        }
        let dest = root.join(rel);
        let kind = match value.pointer("/type").and_then(Value::as_str) {
            Some("directory") => EntryKind::Directory,
            Some("link") => EntryKind::Link(
                value
                    .pointer("/target")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            ),
            _ => EntryKind::File,
        };
        let executable = value
            .pointer("/executable")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        match kind {
            EntryKind::Directory => {
                if seen_dirs.insert(dest.clone()) {
                    crate::util::create_dir_all(&dest)?;
                }
            }
            EntryKind::Link(ref target) => {
                entries.push(FileEntry {
                    path: rel.clone(),
                    kind: EntryKind::Link(target.clone()),
                    executable: false,
                });
            }
            EntryKind::File => {
                let Some(raw_info) = value.pointer("/downloads/raw") else {
                    continue;
                };
                let url = raw_info
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let sha1 = raw_info
                    .get("sha1")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let size = raw_info.get("size").and_then(Value::as_u64).unwrap_or(0);
                if url.is_empty() || SKIP_SHA1.contains(&sha1.as_str()) {
                    continue;
                }
                if let Some(parent) = dest.parent() {
                    if seen_dirs.insert(parent.to_path_buf()) {
                        crate::util::create_dir_all(parent)?;
                    }
                }
                let mirror = url.replace("piston-data.mojang.com", "bmclapi2.bangbang93.com");
                let mut ft = FileTask::new(dest.clone(), vec![url, mirror]).with_size(size);
                if !sha1.is_empty() {
                    ft = ft.with_sha1(sha1.clone());
                }
                tasks.push(ft);
                entries.push(FileEntry {
                    path: rel.clone(),
                    kind: EntryKind::File,
                    executable,
                });
            }
        }
    }

    task.set_message(format!("下载 {} 个 Java 文件", tasks.len()));
    let downloader = Downloader::new(client.clone(), options);
    downloader.run(tasks, task, cancel).await?;
    cancel.check()?;

    // 3. 还原 link、设置可执行位
    for entry in &entries {
        if let EntryKind::Link(target) = &entry.kind {
            let dest = root.join(&entry.path);
            let target_path = resolve_link(&dest, target);
            if !safe_inside(root, &target_path) {
                continue;
            }
            if let Some(parent) = dest.parent() {
                let _ = crate::util::create_dir_all(parent);
            }
            let _ = std::fs::remove_file(&dest);
            #[cfg(unix)]
            {
                let _ = std::os::unix::fs::symlink(&target_path, &dest);
            }
            #[cfg(windows)]
            {
                // Windows 无符号链接权限时退回复制
                let _ = std::fs::copy(&target_path, &dest);
            }
        }
        if entry.executable {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let path = root.join(&entry.path);
                if let Ok(meta) = std::fs::metadata(&path) {
                    let mut perm = meta.permissions();
                    perm.set_mode(perm.mode() | 0o111);
                    let _ = std::fs::set_permissions(&path, perm);
                }
            }
        }
    }

    // 4. 验证装出来的 java 能用
    let java = root.join("bin").join(crate::java::java_exe_name());
    let install = probe(&java)
        .await
        .with_context(|| format!("Java 下载完成但无法运行：{}", java.display()))?;
    if install.major < component.major {
        anyhow::bail!(
            "下载的 Java 版本异常（需要 {}，实际 {}）",
            component.major,
            install.major
        );
    }
    Ok(install)
}

/// 拒绝 `..` / 绝对路径 / Windows 盘符等越界路径。
fn safe_relative(rel: &str) -> bool {
    let p = Path::new(rel);
    !p.is_absolute()
        && p.components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        && !rel.contains('\\')
        && !rel.contains(':')
}

fn safe_inside(root: &Path, target: &Path) -> bool {
    target.starts_with(root)
}

fn resolve_link(dest: &Path, target: &str) -> PathBuf {
    let t = Path::new(target);
    if t.is_absolute() {
        return t.to_path_buf();
    }
    let base = dest.parent().unwrap_or(Path::new("."));
    crate::paths::normalize(&base.join(t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_java_component_versions() {
        assert_eq!(parse_java_major("21.0.7"), Some(21));
        assert_eq!(parse_java_major("8u202"), Some(8));
        assert_eq!(parse_java_major("8u51-cacert462b08"), Some(8));
        assert_eq!(parse_java_major("17.0.1.12.1"), Some(17));
        assert_eq!(parse_java_major("25.0.1"), Some(25));
        assert_eq!(parse_java_major("16.0.1.9.1"), Some(16));
        assert_eq!(parse_java_major("garbage"), None);
    }

    #[test]
    fn rejects_unsafe_relative_paths() {
        assert!(safe_relative("bin/java"));
        assert!(safe_relative("lib/security/cacerts"));
        assert!(!safe_relative("../escape"));
        assert!(!safe_relative("/etc/passwd"));
        assert!(!safe_relative("C:\\Windows"));
        assert!(!safe_relative("a\\b"));
    }

    #[test]
    fn chooses_lowest_sufficient_component() {
        let mk = |name: &str, major: i32| JavaComponent {
            name: name.into(),
            version: format!("{major}.0.1"),
            major,
            released: String::new(),
            manifest_url: String::new(),
        };
        let cs = vec![
            mk("java-runtime-beta", 17),
            mk("java-runtime-delta", 21),
            mk("java-runtime-epsilon", 25),
            mk("jre-legacy", 8),
        ];
        assert_eq!(
            choose_component(&cs, 21).unwrap().name,
            "java-runtime-delta"
        );
        assert_eq!(choose_component(&cs, 17).unwrap().name, "java-runtime-beta");
        assert_eq!(choose_component(&cs, 8).unwrap().name, "jre-legacy");
        assert!(choose_component(&cs, 26).is_none());
    }

    #[test]
    fn platform_key_is_supported() {
        assert!(!platform_key().is_empty());
    }
}
