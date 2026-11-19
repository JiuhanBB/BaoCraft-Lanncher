//! 本地皮肤服务 —— 让离线账号在游戏内也能显示导入的皮肤。
//!
//! 离线账号（`userType=legacy`）在游戏里拿不到任何皮肤信息，只能显示
//! Steve / Alex。做法和 PCL 一样：启动器在本机起一个最小 Yggdrasil 服务，
//! 再用 `-javaagent:authlib-injector.jar=<本机地址>` 把游戏的会话服务器
//! 指过来，游戏就会从这里取皮肤。
//!
//! 只需要实现 authlib-injector 取皮肤用的几个接口：
//! * `GET /` —— API 元数据（`skinDomains` 必须包含 `127.0.0.1`，否则皮肤会被拒绝）
//! * `GET /sessionserver/session/minecraft/profile/{uuid}` —— 带 textures 属性的档案
//! * `GET /textures/{hash}` —— 皮肤 PNG 本体
//! * `POST /sessionserver/session/minecraft/join` —— 联机前客户端会先请求，返回 204
//!
//! textures 属性不做 RSA 签名：元数据里不提供 `signaturePublickey` 时，
//! 签名只在 `unsigned=false` 时才是必须的（本服务忽略该参数）。

use crate::http::HttpClient;
use crate::loader::CancelToken;
use crate::paths::PATHS;
use crate::util;
use anyhow::{Context, Result};
use once_cell::sync::{Lazy, OnceCell};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// 当前要提供给游戏的皮肤。
#[derive(Default, Clone)]
struct SkinData {
    name: String,
    /// 32 位无横线 UUID。
    uuid: String,
    /// Alex（纤细）模型。
    slim: bool,
    png: Vec<u8>,
    hash: String,
}

static SKIN: Lazy<Mutex<SkinData>> = Lazy::new(|| Mutex::new(SkinData::default()));
static BASE_URL: OnceCell<String> = OnceCell::new();

/// authlib-injector.jar 的存放位置（第三方登录也读这里）。
pub fn injector_path() -> PathBuf {
    PATHS.appdata.join("authlib-injector.jar")
}

/// 设置要提供给游戏的皮肤，返回本地 API 地址（`http://127.0.0.1:端口`）。
/// 校验 PNG 是不是 Minecraft 皮肤（64×64 老格式 / 128×128 新格式）。
///
/// 只解 IHDR 头，不引入图像库：任意 PNG 前 24 字节里
/// `\x89PNG\r\n\x1a\n` + 长度 13 + `IHDR` + 宽高各 4 字节大端。
pub fn is_minecraft_skin_png(png: &[u8]) -> bool {
    if png.len() < 24 || !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return false;
    }
    if &png[12..16] != b"IHDR" {
        return false;
    }
    let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
    let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
    w == h && (w == 64 || w == 128)
}

pub fn set_skin(png: Vec<u8>, name: &str, uuid: &str, slim: bool) -> Result<String> {
    if !is_minecraft_skin_png(&png) {
        anyhow::bail!("不是有效的 Minecraft 皮肤 PNG（需要 64×64 或 128×128）");
    }
    let base = ensure_server()?;
    let hash = util::sha1_bytes(&png);
    *SKIN.lock().unwrap() = SkinData {
        name: name.to_string(),
        uuid: uuid.replace('-', ""),
        slim,
        png,
        hash,
    };
    Ok(base)
}

/// 注入 JVM 的参数（必须放在主类之前）。
pub fn launch_args(jar: &Path, api: &str) -> Vec<String> {
    vec![
        format!("-javaagent:{}={api}", jar.display()),
        "-Dauthlibinjector.side=client".to_string(),
    ]
}

/// 本地皮肤服务是否已经可以工作（jar 已下载）。
pub fn injector_ready() -> bool {
    std::fs::metadata(injector_path())
        .map(|m| m.len() > 64 * 1024)
        .unwrap_or(false)
}

/// 确保 authlib-injector.jar 存在（缺失时下载），返回 jar 路径。
pub async fn ensure_injector(client: &HttpClient, cancel: &CancelToken) -> Result<PathBuf> {
    let path = injector_path();
    if injector_ready() {
        return Ok(path);
    }

    // 官方地址优先，BMCLAPI 镜像兜底
    const SOURCES: [&str; 2] = [
        "https://authlib-injector.yushi.moe/artifact/latest.json",
        "https://bmclapi2.bangbang93.com/mirrors/authlib-injector/artifact/latest.json",
    ];

    let mut last: Option<anyhow::Error> = None;
    for source in SOURCES {
        cancel.check()?;
        match download_injector(client, source, cancel).await {
            Ok(bytes) => {
                util::write_atomic(&path, bytes)?;
                return Ok(path);
            }
            Err(e) => {
                log::debug!("下载 authlib-injector 失败（{source}）：{e}");
                last = Some(e);
            }
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("没有可用的下载源")))
}

async fn download_injector(
    client: &HttpClient,
    latest_url: &str,
    cancel: &CancelToken,
) -> Result<Vec<u8>> {
    let text = client.get_text(&[latest_url.to_string()], cancel).await?;
    let value: serde_json::Value =
        serde_json::from_str(&text).context("解析 authlib-injector latest.json 失败")?;
    let url = value["download_url"]
        .as_str()
        .context("latest.json 缺少 download_url")?;

    let mut urls = vec![url.to_string()];
    if url.contains("://authlib-injector.yushi.moe/") {
        urls.push(url.replace(
            "://authlib-injector.yushi.moe/",
            "://bmclapi2.bangbang93.com/mirrors/authlib-injector/",
        ));
    }

    let mut last: Option<anyhow::Error> = None;
    for url in urls {
        cancel.check()?;
        match fetch_jar(client, &url).await {
            Ok(bytes) => return Ok(bytes),
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("下载 authlib-injector 失败")))
}

async fn fetch_jar(client: &HttpClient, url: &str) -> Result<Vec<u8>> {
    let resp = client
        .inner()
        .get(url)
        .send()
        .await
        .with_context(|| format!("请求失败：{url}"))?;
    if !resp.status().is_success() {
        anyhow::bail!("HTTP {}：{url}", resp.status());
    }
    let bytes = resp.bytes().await.context("读取文件失败")?.to_vec();
    // jar 就是 zip，用魔数做一次基本校验，避免把错误页面写进缓存
    if bytes.len() > 64 * 1024 && bytes.starts_with(b"PK") {
        Ok(bytes)
    } else {
        anyhow::bail!("下载到的不是 jar 文件：{url}")
    }
}

// ---------------------------------------------------------------------------
// HTTP 服务
// ---------------------------------------------------------------------------

fn ensure_server() -> Result<String> {
    if let Some(base) = BASE_URL.get() {
        return Ok(base.clone());
    }
    let listener = TcpListener::bind(("127.0.0.1", 0)).context("无法监听本地皮肤端口")?;
    let port = listener.local_addr()?.port();
    std::thread::Builder::new()
        .name("bcl-skin-server".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || {
                    let _ = handle(stream);
                });
            }
        })
        .context("创建本地皮肤服务线程失败")?;
    let base = format!("http://127.0.0.1:{port}");
    let _ = BASE_URL.set(base.clone());
    Ok(base)
}

fn handle(mut stream: TcpStream) -> Result<()> {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    loop {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 32 * 1024 {
            break;
        }
    }
    let text = String::from_utf8_lossy(&buf);
    let mut parts = text.lines().next().unwrap_or("").split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("/");
    let path = target.split('?').next().unwrap_or("/");

    match (method, path) {
        ("GET", "/") => respond_json(&mut stream, metadata()),
        ("GET", p) if p.starts_with("/sessionserver/session/minecraft/profile/") => match profile()
        {
            Some(body) => respond_json(&mut stream, body),
            None => respond(
                &mut stream,
                "404 Not Found",
                "application/json; charset=utf-8",
                r#"{"error":"NotFound","errorMessage":"没有可用的皮肤"}"#.as_bytes(),
            ),
        },
        ("POST", "/sessionserver/session/minecraft/join") => {
            stream.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")?;
            stream.flush()?;
            Ok(())
        }
        ("GET", p) if p.starts_with("/textures/") => {
            let want = p.trim_start_matches("/textures/").trim_end_matches(".png");
            let data = SKIN.lock().unwrap();
            if !data.png.is_empty() && data.hash == want {
                respond(&mut stream, "200 OK", "image/png", &data.png)
            } else {
                respond(
                    &mut stream,
                    "404 Not Found",
                    "text/plain; charset=utf-8",
                    b"not found",
                )
            }
        }
        _ => respond(
            &mut stream,
            "404 Not Found",
            "text/plain; charset=utf-8",
            b"not found",
        ),
    }
}

fn metadata() -> serde_json::Value {
    serde_json::json!({
        "meta": {
            "serverName": "BCL 本地皮肤",
            "implementationName": "BaoCraft Launcher",
            "implementationVersion": crate::VERSION,
        },
        "skinDomains": ["127.0.0.1", "localhost"],
    })
}

fn profile() -> Option<serde_json::Value> {
    let data = SKIN.lock().unwrap().clone();
    if data.png.is_empty() || data.uuid.len() != 32 {
        return None;
    }
    let base = BASE_URL.get()?;
    let mut skin = serde_json::json!({ "url": format!("{base}/textures/{}", data.hash) });
    if data.slim {
        skin["metadata"] = serde_json::json!({ "model": "slim" });
    }
    let textures = serde_json::json!({
        "timestamp": util::now_ms(),
        "profileId": data.uuid,
        "profileName": data.name,
        "textures": { "SKIN": skin },
    });

    use base64::Engine;
    let value = base64::engine::general_purpose::STANDARD.encode(textures.to_string());
    Some(serde_json::json!({
        "id": data.uuid,
        "name": data.name,
        "properties": [{ "name": "textures", "value": value }],
    }))
}

fn respond_json(stream: &mut TcpStream, body: serde_json::Value) -> Result<()> {
    respond(
        stream,
        "200 OK",
        "application/json; charset=utf-8",
        body.to_string().as_bytes(),
    )
}

fn respond(stream: &mut TcpStream, status: &str, content_type: &str, body: &[u8]) -> Result<()> {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_has_skin_domains() {
        let meta = metadata();
        let domains = meta["skinDomains"].as_array().unwrap();
        assert!(domains.iter().any(|d| d == "127.0.0.1"));
        // 不提供公钥 => 客户端不校验 textures 签名
        assert!(meta.get("signaturePublickey").is_none());
    }

    #[test]
    fn profile_encodes_textures() {
        use base64::Engine;
        let base = "http://127.0.0.1:1234";
        let _ = BASE_URL.set(base.to_string());
        *SKIN.lock().unwrap() = SkinData {
            name: "Steve".into(),
            uuid: "0123456789abcdef0123456789abcdef".into(),
            slim: true,
            png: vec![1, 2, 3],
            hash: "abc".into(),
        };
        let p = profile().unwrap();
        assert_eq!(p["name"], "Steve");
        let value = p["properties"][0]["value"].as_str().unwrap();
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(value)
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&decoded).unwrap();
        assert_eq!(
            json["textures"]["SKIN"]["url"],
            format!("{base}/textures/abc")
        );
        assert_eq!(json["textures"]["SKIN"]["metadata"]["model"], "slim");
    }

    fn fake_png(w: u32, h: u32) -> Vec<u8> {
        let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
        v.extend_from_slice(&13u32.to_be_bytes());
        v.extend_from_slice(b"IHDR");
        v.extend_from_slice(&w.to_be_bytes());
        v.extend_from_slice(&h.to_be_bytes());
        v.extend_from_slice(&[0; 10]);
        v
    }

    #[test]
    fn only_minecraft_skin_dimensions_are_accepted() {
        assert!(is_minecraft_skin_png(&fake_png(64, 64)));
        assert!(is_minecraft_skin_png(&fake_png(128, 128)));
        assert!(!is_minecraft_skin_png(&fake_png(64, 32)));
        assert!(!is_minecraft_skin_png(&fake_png(32, 32)));
        assert!(!is_minecraft_skin_png(b"not a png"));
        assert!(!is_minecraft_skin_png(&fake_png(64, 64)[..20]));
    }
}
