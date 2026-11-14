//! 皮肤与头像 —— 对应 PCL 的 `MySkin` / `McSkinDownload` / `McSkinSelect`。
//!
//! PCL 会在启动页显示玩家皮肤，并能上传换肤。这里把"取头像"这条链路做通：
//!
//! 1. 有正版 UUID → 走官方 `sessionserver` 拿签名纹理，再取皮肤原图；
//! 2. 拿不到（离线账号 / 接口抽风）→ 退到第三方头像服务（mc-heads、Crafatar）；
//! 3. 都失败 → 由 UI 用默认皮肤兜底。

use crate::http::HttpClient;
use crate::loader::CancelToken;
use anyhow::{Context, Result};

/// 官方会话服务器（需要 `unsigned=false` 才有签名纹理）。
const SESSION_SERVER: &str = "https://sessionserver.mojang.com/session/minecraft/profile";

/// 头像服务候选。
///
/// 顺序是实测出来的：`mc-heads` 对非浏览器 UA 直接 403，`minotar` 最稳，
/// `crafatar` 偶尔 500 但会返回占位图。
fn avatar_candidates(uuid: &str) -> Vec<String> {
    let uuid = uuid.replace('-', "");
    vec![
        format!("https://minotar.net/avatar/{uuid}/64"),
        format!("https://crafatar.com/avatars/{uuid}?size=64&overlay"),
        format!("https://mc-heads.net/avatar/{uuid}/64"),
    ]
}

/// 皮肤原图候选。
fn skin_candidates(uuid: &str) -> Vec<String> {
    let uuid = uuid.replace('-', "");
    vec![
        format!("https://minotar.net/skin/{uuid}"),
        format!("https://crafatar.com/skins/{uuid}"),
        format!("https://mc-heads.net/skin/{uuid}"),
    ]
}

/// 头像地址（第一个候选，便于 UI 直接展示）。
pub fn avatar_url(uuid: &str) -> String {
    avatar_candidates(uuid).remove(0)
}

/// 皮肤原图地址（第一个候选）。
pub fn skin_url(uuid: &str) -> String {
    skin_candidates(uuid).remove(0)
}

/// 拉取 64×64 的头像 PNG 字节。
pub async fn fetch_avatar(
    client: &HttpClient,
    uuid: &str,
    cancel: &CancelToken,
) -> Result<Vec<u8>> {
    let clean = uuid.replace('-', "");
    if clean.len() != 32 {
        anyhow::bail!("UUID 不合法：{uuid}");
    }

    let mut last_err: Option<anyhow::Error> = None;
    for url in avatar_candidates(&clean) {
        cancel.check()?;
        match fetch_bytes(client, &url, cancel).await {
            Ok(bytes) if !bytes.is_empty() => return Ok(bytes),
            Ok(_) => {}
            Err(e) => {
                log::debug!("头像源失败 {url}：{e}");
                last_err = Some(e);
            }
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("所有头像源都失败了")))
}

/// 拉取正版账号在 Mojang 上的皮肤原图。
///
/// 头像/皮肤缓存站（minotar 等）经常滞后，正版账号改用官方纹理地址，
/// 才能保证启动器里看到的就是游戏里用到的那张。
pub async fn fetch_official_skin(
    client: &HttpClient,
    uuid: &str,
    cancel: &CancelToken,
) -> Result<Vec<u8>> {
    let url = official_skin_url(client, uuid, cancel).await?;
    fetch_bytes(client, &url, cancel).await
}

/// 拉取第三方认证服务器上的皮肤原图。
///
/// 第三方皮肤站的皮肤只存在于它自己的 Yggdrasil 里，公共缓存站按 UUID
/// 根本查不到，所以必须直接问认证服务器的会话接口。
pub async fn fetch_server_skin(
    client: &HttpClient,
    base_url: &str,
    uuid: &str,
    cancel: &CancelToken,
) -> Result<Vec<u8>> {
    let clean = uuid.replace('-', "");
    let base = base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        anyhow::bail!("认证服务器地址为空");
    }
    let profile = format!("{base}/sessionserver/session/minecraft/profile/{clean}?unsigned=false");
    let url = skin_url_from_profile(client, &profile, cancel).await?;
    fetch_bytes(client, &url, cancel).await
}

/// 拉取皮肤原图（64×64 或 64×32 的 PNG）。
pub async fn fetch_skin(client: &HttpClient, uuid: &str, cancel: &CancelToken) -> Result<Vec<u8>> {
    let clean = uuid.replace('-', "");
    if clean.len() != 32 {
        anyhow::bail!("UUID 不合法：{uuid}");
    }

    let mut last_err: Option<anyhow::Error> = None;
    for url in skin_candidates(&clean) {
        cancel.check()?;
        match fetch_bytes(client, &url, cancel).await {
            Ok(bytes) if !bytes.is_empty() => return Ok(bytes),
            Ok(_) => {}
            Err(e) => {
                log::debug!("皮肤源失败 {url}：{e}");
                last_err = Some(e);
            }
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("所有皮肤源都失败了")))
}

/// 从官方会话服务器拿纹理地址（正版账号才有效）。
pub async fn official_skin_url(
    client: &HttpClient,
    uuid: &str,
    cancel: &CancelToken,
) -> Result<String> {
    let clean = uuid.replace('-', "");
    let url = format!("{SESSION_SERVER}/{clean}?unsigned=false");
    skin_url_from_profile(client, &url, cancel).await
}

/// 从任意 `profile` 响应里解析出 SKIN 的原图地址。
async fn skin_url_from_profile(
    client: &HttpClient,
    url: &str,
    cancel: &CancelToken,
) -> Result<String> {
    let text = client.get_text(&[url.to_string()], cancel).await?;
    let value: serde_json::Value = serde_json::from_str(&text).context("解析会话响应失败")?;

    let textures = value
        .get("properties")
        .and_then(|p| p.as_array())
        .and_then(|arr| {
            arr.iter()
                .find(|p| p.get("name").and_then(|n| n.as_str()) == Some("textures"))
        })
        .and_then(|p| p.get("value"))
        .and_then(|v| v.as_str())
        .context("档案里没有 textures 属性")?;

    // value 是 Base64 的 JSON
    use base64::Engine;
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(textures)
        .context("textures 不是合法 Base64")?;
    let json: serde_json::Value =
        serde_json::from_slice(&decoded).context("textures 不是合法 JSON")?;

    json.pointer("/textures/SKIN/url")
        .and_then(|u| u.as_str())
        .map(str::to_string)
        .context("textures 里没有 SKIN 地址")
}

async fn fetch_bytes(client: &HttpClient, url: &str, cancel: &CancelToken) -> Result<Vec<u8>> {
    cancel.check()?;
    let resp = client
        .inner()
        .get(url)
        .send()
        .await
        .with_context(|| format!("请求失败：{url}"))?;
    if !resp.status().is_success() {
        anyhow::bail!("HTTP {}：{url}", resp.status());
    }
    let bytes = resp.bytes().await.context("读取图片失败")?;
    // 简单校验：PNG 头
    if bytes.len() >= 8 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" {
        Ok(bytes.to_vec())
    } else {
        anyhow::bail!("返回的不是 PNG")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_use_clean_uuid() {
        let uuid = "5627dd98-e6be-bc21-f8a8-e92344183641";
        let url = avatar_url(uuid);
        assert!(url.contains("5627dd98e6bebc21f8a8e92344183641"));
        assert!(!url.contains('-'));
    }

    #[test]
    fn minotar_comes_first() {
        let list = avatar_candidates("abc");
        assert!(list.len() >= 2);
        assert!(list[0].contains("minotar"), "minotar 最稳，应排第一");
        assert!(list.iter().any(|u| u.contains("crafatar")));
    }

    #[test]
    fn skin_sources_exist() {
        assert!(skin_url("abc").contains("minotar"));
    }
}
