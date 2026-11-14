//! Modrinth 资源站 —— 对应 PCL 的 `ResourceSearcher` / `ResourceProject`（CurseForge 部分）。
//!
//! Modrinth 的 API 不需要 key，比 CurseForge 友好得多，所以先接它：
//!
//! * `GET /v2/search`：按关键词 + 游戏版本 + 加载器筛选；
//! * `GET /v2/project/{id}/version`：拿可用版本与下载地址；
//! * 安装时顺带解析**必需前置**（`dependency_type == "required"`），递归装一两层。

use crate::download::{DownloadOptions, Downloader, FileTask};
use crate::instance::LoaderKind;
use crate::loader::{CancelToken, Task};
use anyhow::{Context, Result};
use serde::Deserialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const API: &str = "https://api.modrinth.com/v2";

/// 一条搜索结果。
#[derive(Debug, Clone, Deserialize)]
pub struct SearchHit {
    #[serde(rename = "project_id")]
    pub project_id: String,
    #[serde(default)]
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub icon_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SearchResponse {
    #[serde(default)]
    hits: Vec<SearchHit>,
}

/// 一个版本条目。
#[derive(Debug, Clone, Deserialize)]
pub struct Version {
    pub id: String,
    #[serde(default)]
    pub version_number: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub files: Vec<VersionFile>,
    #[serde(default)]
    pub dependencies: Vec<Dependency>,
    /// ISO8601 发布时间，用于排序（Modrinth 的 id 是随机串，不能拿来比大小）。
    #[serde(default)]
    pub date_published: String,
    /// 发布类型：release / beta / alpha（Modrinth API 字段）。
    /// 之前没接，导致列表里混着一堆测试版却无法区分，也可能把稳定版挤出前 20 条。
    #[serde(default)]
    pub version_type: String,
}

impl Version {
    /// 是否测试版（PCL `IsPreview`）。
    pub fn is_preview(&self) -> bool {
        !self.version_type.eq_ignore_ascii_case("release")
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct VersionFile {
    #[serde(default)]
    pub filename: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub primary: bool,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub hashes: std::collections::HashMap<String, String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Dependency {
    #[serde(default)]
    pub version_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub dependency_type: String,
}

impl Version {
    /// 主文件（没有标记 primary 时取第一个）。
    pub fn primary_file(&self) -> Option<&VersionFile> {
        self.files
            .iter()
            .find(|f| f.primary)
            .or_else(|| self.files.first())
    }

    pub fn sha1(&self) -> String {
        self.primary_file()
            .and_then(|f| f.hashes.get("sha1").cloned())
            .unwrap_or_default()
    }

    /// 必需前置的 project id。
    pub fn required_projects(&self) -> Vec<String> {
        self.dependencies
            .iter()
            .filter(|d| d.dependency_type == "required")
            .filter_map(|d| d.project_id.clone())
            .collect()
    }
}

/// 把加载器映射成 Modrinth 的分类名。
fn loader_facet(loader: LoaderKind) -> Option<&'static str> {
    match loader {
        LoaderKind::Fabric => Some("fabric"),
        LoaderKind::Quilt => Some("quilt"),
        LoaderKind::Forge => Some("forge"),
        LoaderKind::NeoForge => Some("neoforge"),
        _ => None,
    }
}

/// 搜索 Mod。
pub async fn search(
    client: &crate::http::HttpClient,
    query: &str,
    mc_version: &str,
    loader: LoaderKind,
    limit: usize,
    cancel: &CancelToken,
) -> Result<Vec<SearchHit>> {
    let mut facets = vec![r#"["project_type:mod"]"#.to_string()];
    if !mc_version.is_empty() {
        facets.push(format!(r#"["versions:{mc_version}"]"#));
    }
    if let Some(facet) = loader_facet(loader) {
        facets.push(format!(r#"["categories:{facet}"]"#));
    }

    let url = format!(
        "{API}/search?query={}&limit={}&index=relevance&facets={}",
        urlencode(query),
        limit.clamp(1, 50),
        urlencode(&format!("[{}]", facets.join(",")))
    );

    let text = client.get_text(&[url], cancel).await?;
    let resp: SearchResponse = serde_json::from_str(&text).context("解析 Modrinth 搜索结果失败")?;
    Ok(resp.hits)
}

/// 拿某个项目在指定游戏版本 / 加载器下的可用版本（新到旧）。
pub async fn versions(
    client: &crate::http::HttpClient,
    project_id: &str,
    mc_version: &str,
    loader: LoaderKind,
    cancel: &CancelToken,
) -> Result<Vec<Version>> {
    let mut query = Vec::new();
    if !mc_version.is_empty() {
        query.push(format!(
            "game_versions={}",
            urlencode(&format!(r#"["{mc_version}"]"#))
        ));
    }
    if let Some(facet) = loader_facet(loader) {
        query.push(format!("loaders={}", urlencode(&format!(r#"["{facet}"]"#))));
    }
    let url = format!("{API}/project/{project_id}/version?{}", query.join("&"));

    let text = client.get_text(&[url], cancel).await?;
    let mut list: Vec<Version> = serde_json::from_str(&text).context("解析版本列表失败")?;
    sort_versions(&mut list);
    Ok(list)
}

/// 资源版本排序：正式版优先，其次按发布时间倒序。
///
/// PCL `ModDownloadLib.vb:426` 用 `Versions.OrderBy(Function(v) v.IsPreview)`。
/// 之前只按时间倒序，一个项目连发 20 个 alpha 时用户看不到任何稳定版。
pub fn sort_versions(list: &mut [Version]) {
    list.sort_by(|a, b| {
        a.is_preview()
            .cmp(&b.is_preview())
            .then_with(|| b.date_published.cmp(&a.date_published))
    });
}

/// 安装一个 Mod（含必需前置）。
///
/// 返回装好的文件名列表。
pub async fn install(
    client: &crate::http::HttpClient,
    project_id: &str,
    mc_version: &str,
    loader: LoaderKind,
    mods_dir: &Path,
    task: &Task,
    cancel: &CancelToken,
) -> Result<Vec<String>> {
    crate::util::create_dir_all(mods_dir)?;

    let mut installed: Vec<String> = Vec::new();
    let mut visited: HashSet<String> = HashSet::new();
    let mut queue: Vec<(String, usize)> = vec![(project_id.to_string(), 0)];

    while let Some((pid, depth)) = queue.pop() {
        cancel.check()?;
        if !visited.insert(pid.clone()) {
            continue;
        }
        // 限制递归深度，避免依赖环
        if depth > 2 {
            continue;
        }

        let versions = match versions(client, &pid, mc_version, loader, cancel).await {
            Ok(v) => v,
            Err(e) => {
                if depth == 0 {
                    return Err(e);
                }
                log::warn!("前置 {pid} 获取版本失败：{e}");
                continue;
            }
        };
        let Some(version) = versions.first() else {
            if depth == 0 {
                anyhow::bail!(
                    "Modrinth 上没有适配 {mc_version} / {} 的版本",
                    loader.name()
                );
            }
            continue;
        };
        let Some(file) = version.primary_file() else {
            if depth == 0 {
                anyhow::bail!("该项目没有可下载的文件");
            }
            continue;
        };

        let target = mods_dir.join(&file.filename);
        if target.is_file() {
            log::info!("已存在，跳过：{}", file.filename);
            installed.push(file.filename.clone());
        } else {
            task.set_message(format!("下载 {}", file.filename));
            let tasks = vec![FileTask::new(target, vec![file.url.clone()])
                .with_size(file.size)
                .with_sha1(version.sha1())];
            let downloader = Downloader::new(client.clone(), DownloadOptions::default());
            downloader.run(tasks, task, cancel).await?;
            installed.push(file.filename.clone());
        }

        // 必需前置
        for dep in version.required_projects() {
            queue.push((dep, depth + 1));
        }
    }

    Ok(installed)
}

/// 一条可用的更新。
#[derive(Debug, Clone)]
pub struct ModUpdate {
    /// 本地文件名。
    pub old_file: String,
    /// 本地文件的 SHA1。
    pub old_sha1: String,
    /// 新版本号。
    pub new_version: String,
    /// 新文件名。
    pub new_file: String,
    /// 下载地址。
    pub url: String,
    /// 新文件 SHA1。
    pub new_sha1: String,
    /// 新文件大小。
    pub size: u64,
}

/// 批量检查更新。
///
/// 把本地所有 jar 的 SHA1 一次性 POST 给 Modrinth，它会把"有更新"的那些
/// 映射到新版本。这是 PCL「Mod 更新」功能的等价实现，只是不需要逐个请求。
pub async fn check_updates(
    client: &crate::http::HttpClient,
    hashes: &[String],
    mc_version: &str,
    loader: LoaderKind,
    cancel: &CancelToken,
) -> Result<Vec<ModUpdate>> {
    check_updates_at(API, client, hashes, mc_version, loader, cancel).await
}

/// 单次请求里带的 hash 数量上限。
///
/// Modrinth 的 schema 没写上限，但一个装了几百个 Mod 的实例整包发过去
/// 既慢又容易被网关拒掉；分批后单批失败也不会拖垮全部结果。
pub const HASH_BATCH: usize = 100;

/// 同 [`check_updates`]，但可以指定 API 基地址（测试用本地服务器）。
pub async fn check_updates_at(
    base: &str,
    client: &crate::http::HttpClient,
    hashes: &[String],
    mc_version: &str,
    loader: LoaderKind,
    cancel: &CancelToken,
) -> Result<Vec<ModUpdate>> {
    if hashes.is_empty() {
        return Ok(Vec::new());
    }

    // 接口要求小写十六进制；我们自己的 sha1_file 就是小写，这里再兜一层
    let hashes: Vec<String> = hashes.iter().map(|h| h.to_lowercase()).collect();

    let mut updates = Vec::new();
    for batch in hashes.chunks(HASH_BATCH) {
        let mut body = serde_json::json!({
            "hashes": batch,
            "algorithm": "sha1",
        });
        if let Some(facet) = loader_facet(loader) {
            body["loaders"] = serde_json::json!([facet]);
        }
        if !mc_version.is_empty() {
            body["game_versions"] = serde_json::json!([mc_version]);
        }

        let url = format!("{base}/version_files/update");
        let text = client.post_json(&url, &body, cancel).await?;

        // 返回是 { "<旧 sha1>": { version... } }，Modrinth 不保证顺序
        let map: std::collections::HashMap<String, Version> =
            serde_json::from_str(&text).context("解析更新结果失败")?;

        for (old_sha1, version) in map {
            let Some(file) = version.primary_file() else {
                continue;
            };
            // 接口会把"已经是最新"的也返回回来（就是同一个文件），这里过滤掉
            if file
                .hashes
                .get("sha1")
                .map(|s| s == &old_sha1)
                .unwrap_or(false)
            {
                continue;
            }
            updates.push(ModUpdate {
                old_file: String::new(),
                old_sha1,
                new_version: version.version_number.clone(),
                new_file: file.filename.clone(),
                url: file.url.clone(),
                new_sha1: version.sha1(),
                size: file.size,
            });
        }
    }
    Ok(updates)
}

/// 极简 URL 编码（只处理会出现在查询参数里的字符）。
fn urlencode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// 已安装 Mod 的目录（实例隔离模式）。
pub fn mods_dir(instance_dir: &Path) -> PathBuf {
    instance_dir.join("mods")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_query() {
        assert_eq!(urlencode("sodium"), "sodium");
        assert_eq!(urlencode("a b"), "a%20b");
        assert_eq!(urlencode(r#"["x"]"#), "%5B%22x%22%5D");
    }

    #[test]
    fn parses_search_hit() {
        let json = r#"{
            "project_id": "AANobbMI",
            "slug": "sodium",
            "title": "Sodium",
            "description": "Modern rendering engine",
            "downloads": 123456
        }"#;
        let hit: SearchHit = serde_json::from_str(json).unwrap();
        assert_eq!(hit.project_id, "AANobbMI");
        assert_eq!(hit.title, "Sodium");
    }

    #[test]
    fn picks_primary_file_and_sha1() {
        let json = r#"{
            "id": "v1",
            "version_number": "0.5.8",
            "files": [
                {"filename": "a.jar", "url": "https://x/a.jar", "primary": false,
                 "hashes": {"sha1": "aaa"}},
                {"filename": "b.jar", "url": "https://x/b.jar", "primary": true,
                 "size": 10, "hashes": {"sha1": "bbb"}}
            ],
            "dependencies": [
                {"project_id": "DEP1", "dependency_type": "required"},
                {"project_id": "DEP2", "dependency_type": "optional"}
            ]
        }"#;
        let v: Version = serde_json::from_str(json).unwrap();
        assert_eq!(v.primary_file().unwrap().filename, "b.jar");
        assert_eq!(v.sha1(), "bbb");
        assert_eq!(v.required_projects(), vec!["DEP1".to_string()]);
    }

    #[test]
    fn loader_facets() {
        assert_eq!(loader_facet(LoaderKind::Fabric), Some("fabric"));
        assert_eq!(loader_facet(LoaderKind::NeoForge), Some("neoforge"));
        assert_eq!(loader_facet(LoaderKind::Vanilla), None);
    }

    /// 起一个只处理 `POST /version_files/update` 的极简 HTTP 服务，
    /// 记录收到的批次数，并按请求里的 hashes 回一个"每条都有更新"的响应。
    fn spawn_server(
        requests: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        batch_sizes: std::sync::Arc<std::sync::Mutex<Vec<usize>>>,
    ) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let body_len = loop {
                    let n = stream.read(&mut tmp).unwrap_or(0);
                    if n == 0 {
                        break 0;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..pos]).to_string();
                        let len = head
                            .lines()
                            .find_map(|l| {
                                l.to_lowercase()
                                    .strip_prefix("content-length:")
                                    .and_then(|v| v.trim().parse::<usize>().ok())
                            })
                            .unwrap_or(0);
                        while buf.len() < pos + 4 + len {
                            let n = stream.read(&mut tmp).unwrap_or(0);
                            if n == 0 {
                                break;
                            }
                            buf.extend_from_slice(&tmp[..n]);
                        }
                        break len;
                    }
                };
                let _ = body_len;
                let text = String::from_utf8_lossy(&buf).to_string();
                let body = text.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
                let parsed: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                let hashes = parsed["hashes"].as_array().cloned().unwrap_or_default();
                requests.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                batch_sizes.lock().unwrap().push(hashes.len());

                let mut map = serde_json::Map::new();
                for h in &hashes {
                    let sha = h.as_str().unwrap_or("x");
                    map.insert(
                        sha.to_string(),
                        serde_json::json!({
                            "id": "v", "project_id": "p", "version_number": "2.0",
                            "files": [{
                                "hashes": {"sha1": "newhash"},
                                "url": "https://example.invalid/f.jar",
                                "filename": "f.jar", "size": 10, "primary": true
                            }]
                        }),
                    );
                }
                let payload = serde_json::to_string(&map).unwrap();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    payload.len(),
                    payload
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn mod_updates_are_batched() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Mutex};
        let requests = Arc::new(AtomicUsize::new(0));
        let sizes = Arc::new(Mutex::new(Vec::new()));
        let base = spawn_server(requests.clone(), sizes.clone());

        let client = crate::http::HttpClient::new(Default::default(), 10, 1, None).unwrap();
        let cancel = CancelToken::new();
        // 250 个 hash → 100 / 100 / 50 三批
        let hashes: Vec<String> = (0..250).map(|i| format!("{i:040x}")).collect();
        let updates = check_updates_at(
            &base,
            &client,
            &hashes,
            "1.20.1",
            LoaderKind::Fabric,
            &cancel,
        )
        .await
        .unwrap();

        let mut got = sizes.lock().unwrap().clone();
        got.sort_unstable();
        assert_eq!(got, vec![50, 100, 100], "应分成三批：{got:?}");
        assert_eq!(requests.load(Ordering::SeqCst), 3);
        assert_eq!(updates.len(), 250, "三批结果要合并");
        // 原有的"已是最新"过滤仍然生效（这里 newhash != old，所以都算有更新）
        assert!(updates.iter().all(|u| u.new_file == "f.jar"));
    }

    fn ver(number: &str, kind: &str, date: &str) -> Version {
        Version {
            id: number.into(),
            version_number: number.into(),
            name: String::new(),
            files: Vec::new(),
            dependencies: Vec::new(),
            date_published: date.into(),
            version_type: kind.into(),
        }
    }

    #[test]
    fn release_versions_sort_before_previews() {
        let mut list = vec![
            ver("1.0-alpha", "alpha", "2025-03-01"),
            ver("0.9", "release", "2025-01-01"),
            ver("1.0-beta", "beta", "2025-02-01"),
            ver("1.0", "release", "2025-04-01"),
        ];
        sort_versions(&mut list);
        let ids: Vec<&str> = list.iter().map(|v| v.id.as_str()).collect();
        // 两个 release 在前（新的先），然后预览版之间按时间倒序
        // （alpha 03-01 比 beta 02-01 新，所以 alpha 在前）
        assert_eq!(ids, vec!["1.0", "0.9", "1.0-alpha", "1.0-beta"], "{ids:?}");
        assert!(!list[0].is_preview());
        assert!(list[2].is_preview());
    }

    #[test]
    fn missing_version_type_counts_as_preview() {
        // 老数据/异常响应里没有 version_type 时保守当作测试版
        let v = ver("x", "", "2025-01-01");
        assert!(v.is_preview());
    }
}
