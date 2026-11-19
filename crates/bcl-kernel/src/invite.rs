//! 联机邀请码 —— 对应 PCL 的 `PageLinkMain.ValidateCodeFormat` / `FixCodeFormat`
//! / `GetInviteCode`（`PageLinkMain.xaml.vb:157-205, 365`）。
//!
//! EasyTier 二进制的下载与进程管理属于外部程序编排，本模块只做纯逻辑部分：
//! 邀请码生成、容错解析、版本校验、HMCL/PCL CE 邀请码识别。

use crate::util;

/// 当前邀请码版本（PCL `INVITE_CODE_VERSION = 2`）。
pub const INVITE_CODE_VERSION: u32 = 2;

/// 生成邀请码：`P{端口十六进制}-{5位随机码}-{5位密码}-{节点ID}-{版本}{节点十六进制}`。
///
/// 与 PCL 一致，端口用 4 位十六进制，节点 ID 用 3 位十六进制。
pub fn make_invite_code(port: u16, random: &str, secret: &str, node_id: i32) -> String {
    let p = format!("P{port:04X}");
    let r = sanitize_token(random, 5);
    let s = sanitize_token(secret, 5);
    let n = if node_id < 0 { 0 } else { node_id as u32 };
    format!("{p}-{r}-{s}-{n:03X}-{INVITE_CODE_VERSION:02}{n:03X}")
}

fn sanitize_token(s: &str, len: usize) -> String {
    let cleaned: String = s
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .take(len)
        .collect();
    if cleaned.len() >= len {
        cleaned
    } else {
        format!("{cleaned}{}", "0".repeat(len - cleaned.len()))
    }
}

/// 解析结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteCode {
    pub raw: String,
    pub port: u16,
    pub network_name: String,
    pub network_secret: String,
    pub node_id: u32,
    pub version: u32,
}

/// 从完整消息里提取并纠正邀请码（PCL `FixCodeFormat`）。
///
/// * 从 `【…】` / `[...]` 里提取
/// * O→0、I→1 纠错，转大写
/// * v1 邀请码（17 位）自动补 `-0105E`
/// * 识别并友好拒绝 HMCL（`U/`）与 PCL CE（10 位）邀请码
pub fn parse(text: &str) -> Result<InviteCode, String> {
    let t = text.trim();
    if t.is_empty() {
        return Err("邀请码为空！".into());
    }
    // 提取【】/[] 之间的内容
    let mut code = util::between(t, "【", "】")
        .or_else(|| util::between(t, "[", "]"))
        .unwrap_or(t)
        .to_uppercase()
        .replace('O', "0")
        .replace('I', "1");

    // v1 兼容
    if code.len() >= 17 && (code.len() < 23 || code.as_bytes().get(17) != Some(&b'-')) {
        code = format!("{}-0105E", &code[..17.min(code.len())]);
    }

    if !(code.len() >= 14
        && code.starts_with('P')
        && code.as_bytes().get(5) == Some(&b'-')
        && code.as_bytes().get(11) == Some(&b'-'))
    {
        if code.starts_with("U/") {
            return Err("请让房主使用 BCL 创建房间！".into());
        }
        if code.len() == 10 {
            return Err("请让房主使用非社区版创建房间！".into());
        }
        return Err("邀请码有误，请让房主使用 BCL 创建房间！".into());
    }

    let port = u16::from_str_radix(code.get(1..5).unwrap_or(""), 16)
        .map_err(|_| "邀请码里的端口无效".to_string())?;
    let parts: Vec<&str> = code.split('-').collect();
    let network_name = parts.get(1).unwrap_or(&"").to_string();
    let network_secret = parts.get(2).unwrap_or(&"").to_string();
    // 版本在最后一段的前 2 位
    let tail = parts.last().copied().unwrap_or("");
    let version = tail.get(..2).and_then(|s| s.parse().ok()).unwrap_or(1);
    if version > INVITE_CODE_VERSION {
        return Err("你的 BCL 版本太老了，请更新之后再联机！".into());
    }
    let node_id = parts
        .get(3)
        .and_then(|s| u32::from_str_radix(s, 16).ok())
        .unwrap_or(0);

    Ok(InviteCode {
        raw: code,
        port,
        network_name,
        network_secret,
        node_id,
        version,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_code_round_trips() {
        let code = make_invite_code(25565, "ab12c", "xy98z", -1);
        let parsed = parse(&code).unwrap();
        assert_eq!(parsed.port, 25565);
        assert_eq!(parsed.network_name, "AB12C");
        assert_eq!(parsed.network_secret, "XY98Z");
        assert_eq!(parsed.version, INVITE_CODE_VERSION);
    }

    #[test]
    fn extracts_from_full_message_and_fixes_confusing_chars() {
        let code = make_invite_code(25565, "ab12c", "xy98z", 1);
        let msg = format!("在 BCL 启动器中输入邀请码【{code}】，即可加入联机房间！");
        assert_eq!(parse(&msg).unwrap().port, 25565);
        // O / I 容错
        let fixed = parse(&code.replace('0', "O").replace('1', "I")).unwrap();
        assert_eq!(fixed.port, 25565);
    }

    #[test]
    fn rejects_hmcl_and_pcl_ce_codes() {
        assert!(parse("U/abcdefgh").unwrap_err().contains("BCL"));
        assert!(parse("1234567890").unwrap_err().contains("非社区版"));
        assert!(parse("").unwrap_err().contains("为空"));
    }

    #[test]
    fn rejects_future_version_and_bad_port() {
        let code = make_invite_code(25565, "ab12c", "xy98z", 1).replace("-02", "-99");
        assert!(parse(&code).unwrap_err().contains("版本太老"));
        assert!(parse("PZZZZ-ab12c-xy98z-001-02001").is_err());
    }

    #[test]
    fn v1_code_is_upgraded() {
        // 17 位 v1 邀请码
        let v1 = "P63DD-AB12C-XY98Z";
        let parsed = parse(v1).unwrap();
        assert_eq!(parsed.port, 0x63DD);
        assert_eq!(parsed.raw.len(), 23);
    }
}
