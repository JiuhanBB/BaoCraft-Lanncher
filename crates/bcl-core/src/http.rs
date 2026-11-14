//! HTTP 客户端与下载源改写 —— 对应 PCL 的 `ModNet.vb` 与 `ModDownload.vb` 里的
//! `DlSourceOrder` / `DlSourceAssetsGet` / `DlSourceLibraryGet` / `DlSourceLoader`。
//!
//! 两个核心能力：
//! 1. **源改写**：把 Mojang 官方 URL 映射到镜像（默认 BMCLAPI），并决定尝试顺序。
//! 2. **多源竞速**：多个源错峰启动，谁先成功用谁 —— 这正是 PCL 里
//!    `DlSourceLoader` 那段"错峰 + 超时切换"的逻辑。

use crate::loader::CancelToken;
use crate::util;
use anyhow::{Context, Result};
use futures::stream::{FuturesUnordered, StreamExt};
use serde::de::DeserializeOwned;
use std::time::Duration;

/// 下载源偏好。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourcePreference {
    /// 自动：官方与镜像交错，谁快用谁。
    Auto,
    /// 仅官方。
    Official,
    /// 仅镜像。
    Mirror,
}

impl SourcePreference {
    pub fn parse(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "official" => SourcePreference::Official,
            "mirror" => SourcePreference::Mirror,
            _ => SourcePreference::Auto,
        }
    }
}

/// 已知镜像源。
pub const MIRROR_BMCLAPI: &str = "https://bmclapi2.bangbang93.com";
pub const OFFICIAL_VERSION_MANIFEST: &str =
    "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
pub const OFFICIAL_RESOURCES: &str = "https://resources.download.minecraft.net";

/// 下载源配置。
#[derive(Debug, Clone)]
pub struct Sources {
    pub preference: SourcePreference,
    /// 镜像根地址，末尾不带 `/`。
    pub mirror: String,
    /// 版本清单专用的源偏好（PCL 的 `ToolDownloadVersion` 与
    /// `ToolDownloadSource` 分开，因为镜像常缺刚发布的版本）。
    pub manifest_preference: SourcePreference,
    /// 是否严格验证 TLS 证书（PCL `ToolDownloadCert`）。
    pub verify_tls: bool,
}

impl Default for Sources {
    fn default() -> Self {
        Sources {
            preference: SourcePreference::Auto,
            mirror: MIRROR_BMCLAPI.to_string(),
            manifest_preference: SourcePreference::Auto,
            verify_tls: false,
        }
    }
}

impl Sources {
    pub fn from_settings(settings: &crate::config::Settings) -> Self {
        let preference = SourcePreference::parse(&settings.get_string("DownloadSource"));
        let mirror = match settings.get_string("DownloadSourceMirror").as_str() {
            "bmclapi" | "" => MIRROR_BMCLAPI.to_string(),
            other => other.trim_end_matches('/').to_string(),
        };
        // 0 镜像优先 / 1 官方优先（自动竞速）/ 2 仅官方
        let manifest_preference = match settings.get_i64("ToolDownloadVersion") {
            0 => SourcePreference::Mirror,
            2 => SourcePreference::Official,
            _ => SourcePreference::Auto,
        };
        Sources {
            preference,
            mirror,
            manifest_preference,
            verify_tls: settings.get_bool("ToolDownloadCert"),
        }
    }

    /// 按偏好把官方源与镜像源排成一个尝试序列。
    ///
    /// `mirror_first` 决定「自动」时的优先方向：文件下载走镜像（实测比官方快一倍，
    /// 失败再回退官方），版本 JSON 仍官方优先（镜像可能缺刚发布的版本）。
    fn order(&self, official: Vec<String>, mirror: Vec<String>, mirror_first: bool) -> Vec<String> {
        match self.preference {
            SourcePreference::Official => official,
            SourcePreference::Mirror => mirror,
            SourcePreference::Auto => {
                let (first, second) = if mirror_first {
                    (mirror, official)
                } else {
                    (official, mirror)
                };
                // 交错排列：首选 → 备用 → 首选备用 → …
                let mut out = Vec::new();
                let mut a = first.into_iter();
                let mut b = second.into_iter();
                loop {
                    let mut pushed = false;
                    if let Some(x) = a.next() {
                        out.push(x);
                        pushed = true;
                    }
                    if let Some(x) = b.next() {
                        out.push(x);
                        pushed = true;
                    }
                    if !pushed {
                        break;
                    }
                }
                out
            }
        }
    }

    /// 版本清单（`version_manifest_v2.json`），用独立的源偏好。
    pub fn version_manifest(&self) -> Vec<String> {
        let official = vec![OFFICIAL_VERSION_MANIFEST.to_string()];
        let mirror = vec![format!("{}/mc/game/version_manifest_v2.json", self.mirror)];
        match self.manifest_preference {
            SourcePreference::Official => official,
            SourcePreference::Mirror => mirror,
            SourcePreference::Auto => {
                // 官方优先的竞速顺序（镜像可能缺刚更新版本）
                let mut out = official;
                out.extend(mirror);
                out
            }
        }
    }

    /// 某个版本的 JSON。
    pub fn version_json(&self, id: &str, official_url: Option<&str>) -> Vec<String> {
        let official = official_url.map(|u| u.to_string()).unwrap_or_else(|| {
            format!("https://launchermeta.mojang.com/v1/packages/{id}/{id}.json")
        });
        // 版本 JSON 官方优先：镜像可能还没同步刚发布的版本
        self.order(
            vec![official],
            vec![format!("{}/version/{id}/json", self.mirror)],
            false,
        )
    }

    /// 客户端 jar。
    pub fn client_jar(&self, id: &str, official_url: &str) -> Vec<String> {
        self.order(
            vec![official_url.to_string()],
            vec![format!("{}/version/{id}/client", self.mirror)],
            true,
        )
    }

    /// 依赖库（Maven 路径，例如 `org/lwjgl/lwjgl/3.3.1/lwjgl-3.3.1.jar`）。
    pub fn library(&self, maven_path: &str, official_url: &str) -> Vec<String> {
        self.order(
            vec![official_url.to_string()],
            vec![format!("{}/maven/{maven_path}", self.mirror)],
            true,
        )
    }

    /// 资源文件（按 hash 前两位分桶）。
    pub fn asset(&self, hash: &str, official_url: Option<&str>) -> Vec<String> {
        let prefix = &hash[..2.min(hash.len())];
        let official = official_url
            .map(|u| u.to_string())
            .unwrap_or_else(|| format!("{OFFICIAL_RESOURCES}/{prefix}/{hash}"));
        self.order(
            vec![official],
            vec![format!("{}/assets/{prefix}/{hash}", self.mirror)],
            true,
        )
    }

    /// 资源索引文件。
    pub fn asset_index(&self, id: &str, official_url: &str) -> Vec<String> {
        // 镜像按官方路径原样代理（`/v1/packages/<sha1>/<id>.json`）。
        // 旧写法 `/assets/indexes/{id}.json` 在 BMCLAPI 上会 404，别再用。
        let mirror = match url_path(official_url) {
            Some(path) => format!("{}{}", self.mirror, path),
            None => format!("{}/v1/packages/{id}", self.mirror),
        };
        self.order(vec![official_url.to_string()], vec![mirror], true)
    }
}

/// 取 URL 里以 `/` 开头的路径部分（不含协议与主机）。
fn url_path(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let idx = rest.find('/')?;
    Some(&rest[idx..])
}

/// 给下载地址补充可用镜像变体。
///
/// CurseForge 的 `edge.forgecdn.net` 已经下线（返回 404），真实内容在
/// `mediafilez.forgecdn.net` 上。Modrinth 的整合包里大量使用前者，所以这里做一次改写。
pub fn mirror_variants(url: &str) -> Vec<String> {
    let mut out = vec![url.to_string()];
    if url.contains("//edge.forgecdn.net/") {
        out.push(url.replace("//edge.forgecdn.net/", "//mediafilez.forgecdn.net/"));
    }
    out
}

/// 批量展开。
pub fn mirror_variants_all(urls: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for url in urls {
        for variant in mirror_variants(url) {
            if !out.contains(&variant) {
                out.push(variant);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// HTTP 客户端
// ---------------------------------------------------------------------------

/// 带重试与多源竞速的 HTTP 客户端。
#[derive(Clone)]
pub struct HttpClient {
    client: reqwest::Client,
    pub sources: Sources,
    pub retry: usize,
}

impl HttpClient {
    pub fn new(
        sources: Sources,
        timeout_secs: u64,
        retry: usize,
        proxy: Option<String>,
    ) -> Result<HttpClient> {
        let mut builder = reqwest::Client::builder()
            .user_agent(crate::user_agent())
            // 只限制"多久没收到数据"，不能用总超时：慢网下一个几 MB 的分片很容易
            // 超过 15 秒，总超时会把还在正常传输的下载误杀（`operation timed out`）。
            .read_timeout(Duration::from_secs(timeout_secs.max(5)))
            .connect_timeout(Duration::from_secs(10))
            .pool_max_idle_per_host(64)
            .tcp_nodelay(true)
            .danger_accept_invalid_certs(!sources.verify_tls);

        if let Some(proxy) = proxy.filter(|p| !p.trim().is_empty()) {
            builder =
                builder.proxy(reqwest::Proxy::all(proxy.trim()).with_context(|| "代理地址无效")?);
        }

        let client = builder.build().context("创建 HTTP 客户端失败")?;
        Ok(HttpClient {
            client,
            sources,
            retry: retry.max(1),
        })
    }

    pub fn from_settings(settings: &crate::config::Settings) -> Result<HttpClient> {
        HttpClient::new(
            Sources::from_settings(settings),
            settings.get_i64("DownloadTimeout").max(5) as u64,
            settings.get_i64("DownloadRetry").max(1) as usize,
            Some(settings.get_string("SystemProxy")),
        )
    }

    pub fn inner(&self) -> &reqwest::Client {
        &self.client
    }

    /// 依次尝试多个 URL，返回第一个成功的响应体文本。
    pub async fn get_text(&self, urls: &[String], cancel: &CancelToken) -> Result<String> {
        let mut last_err: Option<anyhow::Error> = None;
        for url in urls {
            cancel.check()?;
            match self.try_get_text(url, cancel).await {
                Ok(text) => return Ok(text),
                Err(e) => {
                    log::debug!("源失败 {url}：{e}");
                    last_err = Some(e);
                }
            }
        }
        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("没有可用的下载源")))
    }

    async fn try_get_text(&self, url: &str, cancel: &CancelToken) -> Result<String> {
        let mut attempt = 0usize;
        loop {
            cancel.check()?;
            match self.client.get(url).send().await {
                Ok(resp) if resp.status().is_success() => {
                    return resp.text().await.context("读取响应失败");
                }
                Ok(resp) => {
                    let status = resp.status();
                    if attempt + 1 >= self.retry {
                        anyhow::bail!("HTTP {status}：{url}");
                    }
                }
                Err(e) => {
                    if attempt + 1 >= self.retry {
                        return Err(anyhow::Error::new(e)).context(format!("请求失败：{url}"));
                    }
                }
            }
            attempt += 1;
            tokio::time::sleep(Duration::from_millis(300 * attempt as u64)).await;
        }
    }

    /// 取 JSON。
    pub async fn get_json<T: DeserializeOwned>(
        &self,
        urls: &[String],
        cancel: &CancelToken,
    ) -> Result<T> {
        let text = self.get_text(urls, cancel).await?;
        serde_json::from_str(&text).with_context(|| {
            format!(
                "JSON 解析失败（前 200 字符）：{}",
                util::truncate(&text, 200)
            )
        })
    }

    /// 发一个 JSON POST，返回响应体文本。
    pub async fn post_json(
        &self,
        url: &str,
        body: &serde_json::Value,
        cancel: &CancelToken,
    ) -> Result<String> {
        cancel.check()?;
        let resp = self
            .client
            .post(url)
            .json(body)
            .send()
            .await
            .with_context(|| format!("请求失败：{url}"))?;
        let status = resp.status();
        let text = resp.text().await.context("读取响应失败")?;
        if !status.is_success() {
            anyhow::bail!("HTTP {status}：{}", util::truncate(text.trim(), 200));
        }
        Ok(text)
    }

    /// 多源竞速：每个源错开 `stagger` 启动，第一个成功的结果胜出。
    ///
    /// 这是 PCL `DlSourceLoader` 的等价实现 —— 它能让"官方源很慢但没死"的场景
    /// 不至于一直干等。
    pub async fn race_text(
        &self,
        urls: &[String],
        stagger: Duration,
        cancel: &CancelToken,
    ) -> Result<String> {
        if urls.is_empty() {
            anyhow::bail!("没有可用的下载源");
        }
        if urls.len() == 1 {
            return self.try_get_text(&urls[0], cancel).await;
        }

        let mut set = FuturesUnordered::new();
        for (i, url) in urls.iter().cloned().enumerate() {
            let client = self.clone();
            let cancel = cancel.clone();
            set.push(async move {
                if i > 0 {
                    tokio::time::sleep(stagger * i as u32).await;
                }
                cancel.check()?;
                client.try_get_text(&url, &cancel).await
            });
        }

        let mut last_err: Option<anyhow::Error> = None;
        while let Some(result) = set.next().await {
            match result {
                Ok(text) => return Ok(text),
                Err(e) => last_err = Some(e),
            }
        }
        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("所有下载源均失败")))
    }

    /// 探测文件大小（HEAD 请求）。失败返回 `None`。
    pub async fn head_size(&self, url: &str) -> Option<u64> {
        let resp = self.client.head(url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        resp.headers()
            .get(reqwest::header::CONTENT_LENGTH)?
            .to_str()
            .ok()?
            .parse()
            .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_order_interleaves() {
        let s = Sources {
            preference: SourcePreference::Auto,
            mirror: MIRROR_BMCLAPI.into(),
            manifest_preference: SourcePreference::Auto,
            verify_tls: false,
        };
        let urls = s.version_json("1.20.1", Some("https://official/x.json"));
        assert_eq!(urls[0], "https://official/x.json");
        assert!(urls[1].contains("bmclapi"));
    }

    #[test]
    fn auto_prefers_mirror_for_files() {
        let s = Sources::default();
        let urls = s.client_jar("1.20.1", "https://official/client.jar");
        assert!(urls[0].starts_with("https://bmclapi"));
        assert_eq!(urls[1], "https://official/client.jar");
    }

    #[test]
    fn asset_index_mirror_keeps_official_path() {
        let s = Sources::default();
        let official = "https://piston-meta.mojang.com/v1/packages/2b3aa9/5.json";
        let urls = s.asset_index("5", official);
        assert_eq!(
            urls[0],
            "https://bmclapi2.bangbang93.com/v1/packages/2b3aa9/5.json"
        );
        assert_eq!(urls[1], official);
    }

    #[test]
    fn official_only_has_one_url() {
        let s = Sources {
            preference: SourcePreference::Official,
            mirror: MIRROR_BMCLAPI.into(),
            manifest_preference: SourcePreference::Auto,
            verify_tls: false,
        };
        let urls = s.version_json("1.20.1", Some("https://official/x.json"));
        assert_eq!(urls.len(), 1);
    }

    #[test]
    fn mirror_only_has_one_url() {
        let s = Sources {
            preference: SourcePreference::Mirror,
            mirror: MIRROR_BMCLAPI.into(),
            manifest_preference: SourcePreference::Auto,
            verify_tls: false,
        };
        let urls = s.client_jar("1.20.1", "https://official/client.jar");
        assert_eq!(urls.len(), 1);
        assert!(urls[0].starts_with("https://bmclapi"));
    }

    #[test]
    fn rewrites_dead_forgecdn_host() {
        let url = "https://edge.forgecdn.net/files/3641/84/x.jar";
        let variants = mirror_variants(url);
        assert_eq!(variants.len(), 2);
        assert!(variants[1].contains("mediafilez.forgecdn.net"));
    }

    #[test]
    fn leaves_other_hosts_alone() {
        let url = "https://cdn.modrinth.com/data/x/y.jar";
        assert_eq!(mirror_variants(url).len(), 1);
    }

    #[test]
    fn asset_url_buckets_by_hash_prefix() {
        let s = Sources::default();
        let hash = "abcdef0123456789";
        let urls = s.asset(hash, None);
        assert!(urls[0].ends_with("/ab/abcdef0123456789"));
    }
}
