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
    /// 若通过 DNS SRV 解析到真实地址，记录 `host:port`。
    pub srv_target: Option<String>,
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
        srv_target: None,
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

// ---------------------------------------------------------------------------
// DNS SRV（`_minecraft._tcp.<host>`）
// ---------------------------------------------------------------------------

/// SRV 解析结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SrvTarget {
    pub host: String,
    pub port: u16,
    pub priority: u16,
    pub weight: u16,
}

/// 解析 `_minecraft._tcp.<host>` 的 SRV 记录（纯 UDP DNS，无第三方依赖）。
///
/// Minecraft Java 版用 SRV 让 `example.com` 指向 `mc.example.com:25570`，
/// 2b2t.org / Hypixel 等域名都依赖它。查询失败或无记录时返回 `None`，
/// 调用方应退回原始地址直连。
pub fn resolve_srv(host: &str) -> Option<SrvTarget> {
    if host.contains(':') || host.parse::<std::net::IpAddr>().is_ok() {
        return None; // IPv6 / 纯 IP 不走 SRV
    }
    let qname = format!("_minecraft._tcp.{host}");
    let mut query = Vec::new();
    query.extend_from_slice(&0x1234u16.to_be_bytes()); // ID
    query.extend_from_slice(&0x0100u16.to_be_bytes()); // RD
    query.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT
    query.extend_from_slice(&[0, 0, 0, 0, 0, 0]); // ANCOUNT / NSCOUNT / ARCOUNT（各 2 字节）
    for label in qname.split('.') {
        if label.is_empty() {
            continue;
        }
        if label.len() > 63 {
            return None;
        }
        query.push(label.len() as u8);
        query.extend_from_slice(label.as_bytes());
    }
    query.push(0);
    query.extend_from_slice(&33u16.to_be_bytes()); // SRV
    query.extend_from_slice(&1u16.to_be_bytes()); // IN

    let servers = dns_servers();
    for server in servers {
        let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
        socket.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
        socket
            .set_write_timeout(Some(Duration::from_secs(2)))
            .ok()?;
        if socket.send_to(&query, server).is_err() {
            continue;
        }
        let mut buf = [0u8; 2048];
        let Ok((len, _)) = socket.recv_from(&mut buf) else {
            continue;
        };
        if let Some(t) = parse_srv_response(&buf[..len], &query) {
            return Some(t);
        }
    }
    None
}

/// 系统 DNS 服务器：Linux 读 /etc/resolv.conf，其它平台用公共 DNS。
fn dns_servers() -> Vec<std::net::SocketAddr> {
    let mut out = Vec::new();
    #[cfg(target_os = "linux")]
    if let Ok(text) = std::fs::read_to_string("/etc/resolv.conf") {
        for line in text.lines() {
            let t = line.trim();
            if let Some(ip) = t.strip_prefix("nameserver ") {
                if let Ok(addr) = ip.trim().parse::<std::net::IpAddr>() {
                    out.push(std::net::SocketAddr::new(addr, 53));
                }
            }
        }
    }
    if out.is_empty() {
        for ip in ["1.1.1.1:53", "8.8.8.8:53", "223.5.5.5:53"] {
            if let Ok(a) = ip.parse() {
                out.push(a);
            }
        }
    }
    out
}

/// 解析 DNS 应答，取优先级最高（同优先级取权重最大）的 SRV。
fn parse_srv_response(resp: &[u8], query: &[u8]) -> Option<SrvTarget> {
    if resp.len() < 12 || resp[0..2] != query[0..2] {
        return None;
    }
    let flags = u16::from_be_bytes([resp[2], resp[3]]);
    if flags & 0x000F != 0 {
        return None; // rcode != 0
    }
    let qd = u16::from_be_bytes([resp[4], resp[5]]) as usize;
    let an = u16::from_be_bytes([resp[6], resp[7]]) as usize;
    let mut pos = 12usize;
    for _ in 0..qd {
        skip_name(resp, &mut pos)?;
        pos += 4; // qtype + qclass
    }
    let mut best: Option<SrvTarget> = None;
    for _ in 0..an {
        skip_name(resp, &mut pos)?;
        if pos + 10 > resp.len() {
            break;
        }
        let rtype = u16::from_be_bytes([resp[pos], resp[pos + 1]]);
        let _class = u16::from_be_bytes([resp[pos + 2], resp[pos + 3]]);
        let _ttl = u32::from_be_bytes([resp[pos + 4], resp[pos + 5], resp[pos + 6], resp[pos + 7]]);
        let rdlen = u16::from_be_bytes([resp[pos + 8], resp[pos + 9]]) as usize;
        pos += 10;
        if pos + rdlen > resp.len() {
            break;
        }
        if rtype == 33 && rdlen >= 6 {
            let priority = u16::from_be_bytes([resp[pos], resp[pos + 1]]);
            let weight = u16::from_be_bytes([resp[pos + 2], resp[pos + 3]]);
            let port = u16::from_be_bytes([resp[pos + 4], resp[pos + 5]]);
            let mut npos = pos + 6;
            if let Some(name) = read_name(resp, &mut npos) {
                let host = name.trim_end_matches('.').to_string();
                let better = best
                    .as_ref()
                    .map(|b| priority < b.priority || (priority == b.priority && weight > b.weight))
                    .unwrap_or(true);
                if better {
                    best = Some(SrvTarget {
                        host,
                        port,
                        priority,
                        weight,
                    });
                }
            }
        }
        pos += rdlen;
    }
    best
}

/// 跳过（可能压缩的）域名。
fn skip_name(data: &[u8], pos: &mut usize) -> Option<()> {
    loop {
        if *pos >= data.len() {
            return None;
        }
        let len = data[*pos];
        if len & 0xC0 == 0xC0 {
            *pos += 2;
            return Some(());
        }
        *pos += 1;
        if len == 0 {
            return Some(());
        }
        if len & 0xC0 != 0 {
            return None;
        }
        *pos += len as usize;
        if *pos > data.len() {
            return None;
        }
    }
}

/// 读取（可能压缩的）域名。
fn read_name(data: &[u8], pos: &mut usize) -> Option<String> {
    let mut out = String::new();
    let mut jumps = 0;
    let mut next: Option<usize> = None;
    loop {
        if *pos >= data.len() {
            return None;
        }
        let len = data[*pos];
        if len & 0xC0 == 0xC0 {
            if *pos + 1 >= data.len() {
                return None;
            }
            let ptr = (((len & 0x3F) as usize) << 8) | data[*pos + 1] as usize;
            *pos += 2;
            if next.is_none() {
                next = Some(*pos);
            }
            jumps += 1;
            if jumps > 10 || ptr >= data.len() {
                return None;
            }
            *pos = ptr;
            continue;
        }
        *pos += 1;
        if len == 0 {
            break;
        }
        if *pos + len as usize > data.len() {
            return None;
        }
        if !out.is_empty() {
            out.push('.');
        }
        out.push_str(&String::from_utf8_lossy(&data[*pos..*pos + len as usize]));
        *pos += len as usize;
    }
    if let Some(p) = next {
        *pos = p;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srv_response_parses_compressed_name() {
        // 手搓一个 DNS 应答：1 个问题 + 1 个 SRV 回答，目标名用压缩指针指回问题
        let mut resp = vec![
            0x12, 0x34, // ID（和 query 一致）
            0x81, 0x80, // flags: response + RD + RA
            0, 1, 0, 1, 0, 0, 0, 0,
        ];
        // 问题：_minecraft._tcp.example.com
        for label in ["_minecraft", "_tcp", "example", "com"] {
            resp.push(label.len() as u8);
            resp.extend_from_slice(label.as_bytes());
        }
        resp.push(0);
        resp.extend_from_slice(&33u16.to_be_bytes());
        resp.extend_from_slice(&1u16.to_be_bytes());
        // 回答：名字压缩指针 -> offset 12
        resp.extend_from_slice(&0xC00Cu16.to_be_bytes());
        resp.extend_from_slice(&33u16.to_be_bytes()); // SRV
        resp.extend_from_slice(&1u16.to_be_bytes()); // IN
        resp.extend_from_slice(&60u32.to_be_bytes()); // TTL
        let mut rdata = vec![0, 5, 0, 10]; // priority=5, weight=10
        rdata.extend_from_slice(&25570u16.to_be_bytes());
        // target = mc.example.com（不压缩，简单编码）
        for label in ["mc", "example", "com"] {
            rdata.push(label.len() as u8);
            rdata.extend_from_slice(label.as_bytes());
        }
        rdata.push(0);
        resp.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
        resp.extend_from_slice(&rdata);
        let query = vec![0x12, 0x34];
        let got = parse_srv_response(&resp, &query).unwrap();
        assert_eq!(got.host, "mc.example.com");
        assert_eq!(got.port, 25570);
        assert_eq!(got.priority, 5);
    }

    #[test]
    fn srv_skips_ip_and_ipv6() {
        assert!(resolve_srv("192.168.1.1").is_none());
        assert!(resolve_srv("::1").is_none());
    }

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
