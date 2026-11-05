//! 服务器列表与状态查询 —— 对应 PCL 的 `PageLink`（服务器入口）与实例设置里的「服务器」。
//!
//! PCL 的联机页是基于 EasyTier 的 P2P 组网，那套要打包外部二进制、还要协调网络环境。
//! 这里先做不依赖外部程序的半边：**服务器列表 + Minecraft Server List Ping**。
//!
//! Ping 走的是官方协议（1.7+）：
//!
//! ```text
//! C→S  Handshake(0x00): protocolVarInt, host, port(u16), nextState=1
//! C→S  Status Request(0x00)
//! S→C  Status Response(0x00): JSON { version, players, description, favicon }
//! ```

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// 一条保存的服务器。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServerEntry {
    /// 显示名。
    pub name: String,
    /// 地址（可能是域名或 IP）。
    pub address: String,
    /// 端口，默认 25565。
    #[serde(default = "default_port")]
    pub port: u16,
    /// 是否收藏。
    #[serde(default)]
    pub favorite: bool,
}

fn default_port() -> u16 {
    25565
}

impl ServerEntry {
    pub fn new(name: impl Into<String>, address: impl Into<String>, port: u16) -> Self {
        ServerEntry {
            name: name.into(),
            address: address.into(),
            port,
            favorite: false,
        }
    }

    /// 解析 `host` 或 `host:port` 形式的地址。
    pub fn parse(input: &str, name: Option<String>) -> Result<ServerEntry> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            anyhow::bail!("地址不能为空");
        }
        let (host, port) = match trimmed.rsplit_once(':') {
            // 排除 IPv6（形如 [::1]:25565 已在括号里）
            Some((h, p)) if !h.contains(':') || h.starts_with('[') => {
                (h.to_string(), p.parse::<u16>().unwrap_or(25565))
            }
            _ => (trimmed.to_string(), 25565),
        };
        if host.is_empty() {
            anyhow::bail!("地址不合法");
        }
        Ok(ServerEntry {
            name: name.unwrap_or_else(|| host.clone()),
            address: host,
            port,
            favorite: false,
        })
    }

    /// `host:port` 形式。
    pub fn display_address(&self) -> String {
        format!("{}:{}", self.address, self.port)
    }
}

/// 服务器状态。
#[derive(Debug, Clone, Default)]
pub struct ServerStatus {
    /// 服务器版本名，例如 `Paper 1.20.1`。
    pub version_name: String,
    /// 协议号。
    pub protocol: i32,
    /// 在线人数。
    pub online: i32,
    /// 最大人数。
    pub max: i32,
    /// MOTD（已把 JSON 组件拍平成纯文本）。
    pub motd: String,
    /// 图标（base64 之后的部分，已去掉 `data:image/png;base64,` 前缀）。
    pub favicon: Option<String>,
    /// 往返延迟（毫秒）。
    pub latency_ms: u64,
}

impl ServerStatus {
    /// 人数显示，例如 `3/20`。
    pub fn players_text(&self) -> String {
        format!("{}/{}", self.online, self.max)
    }
}

// ---------------------------------------------------------------------------
// Ping
// ---------------------------------------------------------------------------

/// 查询服务器状态。
pub async fn ping(address: &str, port: u16, timeout: Duration) -> Result<ServerStatus> {
    let started = Instant::now();
    let addr = format!("{address}:{port}");

    let stream = tokio::time::timeout(timeout, TcpStream::connect(&addr))
        .await
        .with_context(|| format!("连接超时：{addr}"))?
        .with_context(|| format!("连接失败：{addr}"))?;
    stream.set_nodelay(true).ok();
    let mut stream = stream;

    // ---- Handshake ----
    let mut payload = Vec::new();
    write_varint(&mut payload, 0x00); // packet id
    write_varint(&mut payload, -1); // protocol version：-1 表示"我不在乎"
    write_string(&mut payload, address);
    payload.extend_from_slice(&port.to_be_bytes());
    write_varint(&mut payload, 1); // next state = status

    let mut packet = Vec::new();
    write_varint(&mut packet, payload.len() as i32);
    packet.extend_from_slice(&payload);
    stream.write_all(&packet).await?;

    // ---- Status Request ----
    stream.write_all(&[0x01, 0x00]).await?;

    // ---- 读响应 ----
    let _len = read_varint(&mut stream).await?;
    let packet_id = read_varint(&mut stream).await?;
    if packet_id != 0x00 {
        anyhow::bail!("服务器返回了意外的包 ID：{packet_id}");
    }
    let json_text = read_string(&mut stream).await?;
    let latency_ms = started.elapsed().as_millis() as u64;

    let value: serde_json::Value =
        serde_json::from_str(&json_text).context("解析服务器状态 JSON 失败")?;

    let version_name = value
        .pointer("/version/name")
        .and_then(|v| v.as_str())
        .unwrap_or("未知")
        .to_string();
    let protocol = value
        .pointer("/version/protocol")
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as i32;
    let online = value
        .pointer("/players/online")
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as i32;
    let max = value
        .pointer("/players/max")
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as i32;

    let motd = strip_color_codes(
        &value
            .get("description")
            .map(flatten_chat)
            .unwrap_or_default(),
    )
    .trim()
    .to_string();

    let favicon = value
        .get("favicon")
        .and_then(|v| v.as_str())
        .map(|s| s.trim_start_matches("data:image/png;base64,").to_string());

    Ok(ServerStatus {
        version_name,
        protocol,
        online,
        max,
        motd,
        favicon,
        latency_ms,
    })
}

/// 去掉 Minecraft 的 `§x` 颜色/格式码。
pub fn strip_color_codes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next(); // 丢掉后面的格式字符
        } else {
            out.push(c);
        }
    }
    out
}

/// 把聊天组件（字符串或 `{text, extra}` 树）拍平成纯文本。
pub fn flatten_chat(value: &serde_json::Value) -> String {
    fn walk(value: &serde_json::Value, out: &mut String) {
        match value {
            serde_json::Value::String(s) => out.push_str(s),
            serde_json::Value::Array(items) => {
                for item in items {
                    walk(item, out);
                }
            }
            serde_json::Value::Object(map) => {
                if let Some(text) = map.get("text").and_then(|t| t.as_str()) {
                    out.push_str(text);
                }
                if let Some(extra) = map.get("extra") {
                    walk(extra, out);
                }
            }
            _ => {}
        }
    }

    let mut out = String::new();
    walk(value, &mut out);
    out
}

// ---------------------------------------------------------------------------
// 协议编解码
// ---------------------------------------------------------------------------

fn write_varint(buf: &mut Vec<u8>, mut value: i32) {
    loop {
        let mut byte = (value & 0x7F) as u8;
        // 用无符号右移，负数才会在 5 字节内收敛
        value = ((value as u32) >> 7) as i32;
        if value != 0 {
            byte |= 0x80;
        }
        buf.push(byte);
        if value == 0 {
            break;
        }
    }
}

fn write_string(buf: &mut Vec<u8>, text: &str) {
    write_varint(buf, text.len() as i32);
    buf.extend_from_slice(text.as_bytes());
}

async fn read_varint<R: AsyncReadExt + Unpin>(reader: &mut R) -> Result<i32> {
    let mut result: u32 = 0;
    let mut shift = 0;
    loop {
        let byte = reader.read_u8().await.context("读取 VarInt 失败")?;
        result |= ((byte & 0x7F) as u32) << shift;
        if byte & 0x80 == 0 {
            break;
        }
        shift += 7;
        if shift >= 35 {
            anyhow::bail!("VarInt 过长");
        }
    }
    Ok(result as i32)
}

async fn read_string<R: AsyncReadExt + Unpin>(reader: &mut R) -> Result<String> {
    let len = read_varint(reader).await?;
    if !(0..=4 * 1024 * 1024).contains(&len) {
        anyhow::bail!("字符串长度不合法：{len}");
    }
    let mut buf = vec![0u8; len as usize];
    reader
        .read_exact(&mut buf)
        .await
        .context("读取字符串失败")?;
    String::from_utf8(buf).context("字符串不是合法 UTF-8")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varint_roundtrip_small() {
        let mut buf = Vec::new();
        write_varint(&mut buf, 0);
        assert_eq!(buf, vec![0x00]);
        buf.clear();
        write_varint(&mut buf, 127);
        assert_eq!(buf, vec![0x7F]);
        buf.clear();
        write_varint(&mut buf, 128);
        assert_eq!(buf, vec![0x80, 0x01]);
    }

    #[test]
    fn varint_negative_is_five_bytes() {
        let mut buf = Vec::new();
        write_varint(&mut buf, -1);
        assert_eq!(buf.len(), 5, "-1 应编码成 5 字节");
        assert_eq!(buf, vec![0xFF, 0xFF, 0xFF, 0xFF, 0x0F]);
    }

    #[test]
    fn parses_address_with_and_without_port() {
        let a = ServerEntry::parse("play.example.com", None).unwrap();
        assert_eq!(a.address, "play.example.com");
        assert_eq!(a.port, 25565);
        assert_eq!(a.name, "play.example.com");

        let b = ServerEntry::parse("mc.example.com:25566", Some("我的服".into())).unwrap();
        assert_eq!(b.address, "mc.example.com");
        assert_eq!(b.port, 25566);
        assert_eq!(b.name, "我的服");

        assert!(ServerEntry::parse("  ", None).is_err());
    }

    #[test]
    fn flattens_chat_components() {
        let value: serde_json::Value =
            serde_json::from_str(r#"{"text":"Hello ","extra":[{"text":"World"}]}"#).unwrap();
        assert_eq!(flatten_chat(&value), "Hello World");

        let plain = serde_json::Value::String("纯字符串".into());
        assert_eq!(flatten_chat(&plain), "纯字符串");
    }

    #[test]
    fn strips_color_codes() {
        assert_eq!(strip_color_codes("§a欢迎 §7| §f生存服"), "欢迎 | 生存服");
        assert_eq!(strip_color_codes("无颜色"), "无颜色");
        assert_eq!(strip_color_codes("§"), "");
    }

    #[test]
    fn parses_real_status_shape() {
        let json: serde_json::Value = serde_json::from_str(
            r#"{
                "version": {"name": "Paper 1.20.1", "protocol": 763},
                "players": {"online": 3, "max": 20},
                "description": {"text": "§a欢迎 §7| §f生存服"},
                "favicon": "data:image/png;base64,iVBORw0KGgo="
            }"#,
        )
        .unwrap();

        let motd = flatten_chat(&json["description"]);
        assert!(motd.contains("欢迎"));
        assert_eq!(json.pointer("/players/online").unwrap().as_i64(), Some(3));
        let favicon = json["favicon"].as_str().unwrap();
        assert!(favicon.starts_with("data:image/png;base64,"));
    }
}
