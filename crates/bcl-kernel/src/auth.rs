//! 账号与登录 —— 对应 PCL 的 `ModLaunch.vb` 里 `McLoginMs*` / `McLoginLegacy*` 那一大段。
//!
//! 支持三种账号：
//! * **离线**：`OfflinePlayer:<name>` 的 MD5 当作 UUID（与官方启动器一致）；
//! * **微软**：设备码流程 → XBL → XSTS → Minecraft Services；
//! * **第三方**：authlib-injector 兼容的 Yggdrasil 服务器。

use crate::http::HttpClient;
use crate::loader::CancelToken;
use crate::util;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// 登录方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LoginType {
    /// 离线
    Legacy,
    /// 微软
    Ms,
    /// 第三方（authlib-injector）
    ThirdParty,
}

impl LoginType {
    pub fn parse(s: &str) -> Self {
        match s {
            "Ms" | "ms" => LoginType::Ms,
            "Nide" | "Auth" | "ThirdParty" => LoginType::ThirdParty,
            _ => LoginType::Legacy,
        }
    }

    /// 传给游戏的 `userType`。
    pub fn user_type(self) -> &'static str {
        match self {
            LoginType::Legacy => "legacy",
            LoginType::Ms => "msa",
            LoginType::ThirdParty => "mojang",
        }
    }
}

/// 登录后得到的身份信息。
#[derive(Debug, Clone, Default)]
pub struct AuthInfo {
    /// 玩家名。
    pub name: String,
    /// 无横线的 UUID。
    pub uuid: String,
    /// 访问令牌（离线账号为占位串）。
    pub access_token: String,
    /// `msa` / `legacy` / `mojang`。
    pub user_type: String,
    /// 皮肤地址（可选）。
    pub skin_url: Option<String>,
}

impl AuthInfo {
    /// 带横线的 UUID（32 位 → 8-4-4-4-12）。
    pub fn uuid_dashed(&self) -> String {
        let u = &self.uuid;
        if u.len() != 32 {
            return u.clone();
        }
        format!(
            "{}-{}-{}-{}-{}",
            &u[0..8],
            &u[8..12],
            &u[12..16],
            &u[16..20],
            &u[20..32]
        )
    }
}

/// 由用户名生成离线 UUID（无横线、小写）。
pub fn offline_uuid(name: &str) -> String {
    util::md5_bytes(format!("OfflinePlayer:{name}").as_bytes())
}

/// 离线皮肤模式（PCL `LaunchSkinType`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OfflineSkin {
    /// 随机（按 UUID 默认决定 Steve/Alex）
    #[default]
    Random,
    /// 强制 Steve（宽手臂）
    Steve,
    /// 强制 Alex（细手臂）
    Alex,
    /// 用某个正版玩家名的皮肤（PCL `LaunchSkinType=3`）
    Premium,
}

impl OfflineSkin {
    pub fn from_i64(v: i64) -> Self {
        match v {
            1 => OfflineSkin::Steve,
            2 => OfflineSkin::Alex,
            3 => OfflineSkin::Premium,
            _ => OfflineSkin::Random,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            OfflineSkin::Random => "默认",
            OfflineSkin::Steve => "Steve",
            OfflineSkin::Alex => "Alex",
            OfflineSkin::Premium => "正版皮肤",
        }
    }
}

/// 判断 UUID 对应的皮肤模型（PCL `McSkinSex`，`ModMinecraft.vb:1473`）。
/// 取第 7/15/23/31 位十六进制数字异或，奇数 = Alex，偶数 = Steve。
pub fn skin_model(uuid: &str) -> &'static str {
    if uuid.len() != 32 {
        return "Steve";
    }
    let hex = |c: u8| -> Option<i32> {
        match c {
            b'0'..=b'9' => Some((c - b'0') as i32),
            b'a'..=b'f' => Some((c - b'a' + 10) as i32),
            b'A'..=b'F' => Some((c - b'A' + 10) as i32),
            _ => None,
        }
    };
    let bytes = uuid.as_bytes();
    let (Some(a), Some(b), Some(c), Some(d)) = (
        hex(bytes[7]),
        hex(bytes[15]),
        hex(bytes[23]),
        hex(bytes[31]),
    ) else {
        return "Steve";
    };
    if (a ^ b ^ c ^ d) % 2 == 1 {
        "Alex"
    } else {
        "Steve"
    }
}

/// 按皮肤模式微调离线 UUID（PCL `McLoginLegacyUuidWithCustomSkin`）。
///
/// PCL 会从 UUID 末 5 位不断 +1，直到 `McSkinSex` 命中想要的模型，
/// 这样同一个玩家名在多人游戏里会表现为指定模型。
pub fn skin_adjusted_uuid(name: &str, skin: OfflineSkin) -> String {
    let mut uuid = offline_uuid(name);
    let want = match skin {
        // Premium 由调用方先查正版 UUID，这里退回默认
        OfflineSkin::Random | OfflineSkin::Premium => return uuid,
        OfflineSkin::Steve => "Steve",
        OfflineSkin::Alex => "Alex",
    };
    let prefix_len = uuid.len() - 5;
    let mut counter: u32 = match u32::from_str_radix(&uuid[prefix_len..], 16) {
        Ok(v) => v,
        Err(_) => return uuid,
    };
    for _ in 0..0xF_FFFF {
        if skin_model(&uuid) == want {
            return uuid;
        }
        counter = if counter >= 0xF_FFFF { 0 } else { counter + 1 };
        let tail = format!("{counter:05X}");
        uuid.replace_range(prefix_len.., &tail);
    }
    uuid
}

/// 构造一个离线账号（可指定皮肤模型）。
pub fn offline_with_skin(name: &str, skin: OfflineSkin) -> AuthInfo {
    AuthInfo {
        name: name.to_string(),
        uuid: skin_adjusted_uuid(name, skin),
        // 离线模式用全 0 令牌，和 PCL 一致
        access_token: "00000000000000000000000000000000".to_string(),
        user_type: "legacy".to_string(),
        skin_url: None,
    }
}

/// 多微软账号缓存（PCL `LoginMsJson`：`{用户名: refresh_token}`）。
#[derive(Debug, Clone, Default)]
pub struct MsAccounts {
    pub map: std::collections::BTreeMap<String, String>,
}

impl MsAccounts {
    /// 从设置里的 JSON 字符串解析（容错：非法 JSON 视为空）。
    pub fn from_json(text: &str) -> MsAccounts {
        let map = serde_json::from_str::<std::collections::BTreeMap<String, String>>(text)
            .unwrap_or_default();
        MsAccounts { map }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(&self.map).unwrap_or_else(|_| "{}".into())
    }

    /// 记下（或更新）一个账号的 refresh token。
    pub fn upsert(&mut self, name: &str, refresh_token: &str) {
        if name.trim().is_empty() || refresh_token.trim().is_empty() {
            return;
        }
        self.map.insert(name.to_string(), refresh_token.to_string());
    }

    pub fn remove(&mut self, name: &str) {
        self.map.remove(name);
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.map.get(name).map(String::as_str)
    }

    /// 账号名列表（按名字排序，便于稳定展示）。
    pub fn names(&self) -> Vec<String> {
        self.map.keys().cloned().collect()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

/// 查正版玩家名的 UUID（无横线小写）。用于「用正版皮肤」模式。
///
/// 走 Mojang 公开接口；查不到返回 `None`（例如该名字未注册）。
pub async fn mojang_uuid(client: &HttpClient, name: &str, cancel: &CancelToken) -> Option<String> {
    let url = format!(
        "https://api.mojang.com/users/profiles/minecraft/{}",
        name.trim()
    );
    let text = client.get_text(&[url], cancel).await.ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let id = v["id"].as_str()?.to_string();
    (id.len() == 32).then_some(id)
}

/// 用正版玩家名的皮肤构造离线身份（PCL `LaunchSkinType=3`）。
///
/// 拿不到正版 UUID 时退回普通离线身份，并记录一条 warning。
pub fn offline_with_premium_skin(name: &str, premium: &str, uuid: Option<String>) -> AuthInfo {
    let uuid = uuid.unwrap_or_else(|| {
        log::warn!("查不到正版玩家 {premium} 的 UUID，退回普通离线皮肤");
        offline_uuid(name)
    });
    AuthInfo {
        name: name.to_string(),
        uuid,
        access_token: "00000000000000000000000000000000".to_string(),
        user_type: "legacy".to_string(),
        skin_url: None,
    }
}

/// 构造一个离线账号。
pub fn offline(name: &str) -> AuthInfo {
    offline_with_skin(name, OfflineSkin::Random)
}

// ---------------------------------------------------------------------------
// 微软登录
// ---------------------------------------------------------------------------

/// 设备码流程第一步返回的信息（要展示给用户）。
#[derive(Debug, Clone, Deserialize)]
pub struct DeviceCodeInfo {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
    pub message: String,
}

#[derive(Debug, Deserialize)]
struct MsTokenResponse {
    #[serde(default)]
    access_token: String,
    #[serde(default)]
    refresh_token: String,
    #[serde(default)]
    error: String,
    #[serde(default)]
    error_description: String,
}

const MS_DEVICE_CODE_URL: &str =
    "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode";
const MS_TOKEN_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
const XBL_URL: &str = "https://user.auth.xboxlive.com/user/authenticate";
const XSTS_URL: &str = "https://xsts.auth.xboxlive.com/xsts/authorize";
const MC_LOGIN_URL: &str = "https://api.minecraftservices.com/authentication/login_with_xbox";
const MC_PROFILE_URL: &str = "https://api.minecraftservices.com/minecraft/profile";

const MS_SCOPE: &str = "XboxLive.signin offline_access";

/// 微软登录器。
pub struct MsLogin {
    client: HttpClient,
    pub client_id: String,
}

impl MsLogin {
    pub fn new(client: HttpClient, client_id: impl Into<String>) -> Self {
        MsLogin {
            client,
            client_id: client_id.into(),
        }
    }

    /// 申请设备码。
    pub async fn request_device_code(&self) -> Result<DeviceCodeInfo> {
        if self.client_id.trim().is_empty() {
            anyhow::bail!(
                "未配置微软登录的 Client ID。\
                 请设置环境变量 BCL_MS_CLIENT_ID，或在设置里填入你自己的 Azure 应用 ID。"
            );
        }
        let resp = self
            .client
            .inner()
            .post(MS_DEVICE_CODE_URL)
            .form(&[("client_id", self.client_id.as_str()), ("scope", MS_SCOPE)])
            .send()
            .await
            .context("申请设备码失败")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            anyhow::bail!(
                "申请设备码失败（HTTP {status}）：{}",
                util::truncate(&text, 300)
            );
        }

        resp.json::<DeviceCodeInfo>()
            .await
            .context("解析设备码响应失败")
    }

    /// 轮询令牌，直到用户完成授权或超时。
    pub async fn poll_token(
        &self,
        device: &DeviceCodeInfo,
        cancel: &CancelToken,
    ) -> Result<(String, String)> {
        let deadline = std::time::Instant::now() + Duration::from_secs(device.expires_in);
        let interval = Duration::from_secs(device.interval.max(1));

        loop {
            cancel.check()?;
            if std::time::Instant::now() > deadline {
                anyhow::bail!("设备码已过期，请重新登录");
            }

            let resp = self
                .client
                .inner()
                .post(MS_TOKEN_URL)
                .form(&[
                    ("client_id", self.client_id.as_str()),
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                    ("device_code", device.device_code.as_str()),
                ])
                .send()
                .await
                .context("轮询令牌失败")?;

            let token: MsTokenResponse = resp.json().await.context("解析令牌响应失败")?;
            if !token.access_token.is_empty() {
                return Ok((token.access_token, token.refresh_token));
            }

            match token.error.as_str() {
                "authorization_pending" => {}
                "slow_down" => tokio::time::sleep(interval * 2).await,
                "expired_token" => anyhow::bail!("设备码已过期，请重新登录"),
                "authorization_declined" => anyhow::bail!("用户拒绝了授权"),
                other if !other.is_empty() => {
                    anyhow::bail!("微软登录失败：{other}（{}）", token.error_description)
                }
                _ => {}
            }

            tokio::time::sleep(interval).await;
        }
    }

    /// 用 refresh token 换新的 access token。
    pub async fn refresh(&self, refresh_token: &str) -> Result<(String, String)> {
        let resp = self
            .client
            .inner()
            .post(MS_TOKEN_URL)
            .form(&[
                ("client_id", self.client_id.as_str()),
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token),
                ("scope", MS_SCOPE),
            ])
            .send()
            .await
            .context("刷新令牌失败")?;

        let token: MsTokenResponse = resp.json().await.context("解析刷新响应失败")?;
        if token.access_token.is_empty() {
            anyhow::bail!("刷新令牌失败：{}", token.error_description);
        }
        Ok((token.access_token, token.refresh_token))
    }

    /// 完整链路：MSA → XBL → XSTS → Minecraft。
    pub async fn authenticate(&self, ms_access_token: &str) -> Result<AuthInfo> {
        // 1. Xbox Live
        let xbl = self.xbl_authenticate(ms_access_token).await?;
        // 2. XSTS
        let (xsts, uhs) = self.xsts_authorize(&xbl).await?;
        // 3. Minecraft
        let mc_token = self.minecraft_login(&xsts, &uhs).await?;
        // 4. Profile
        let (uuid, name) = self.minecraft_profile(&mc_token).await?;

        Ok(AuthInfo {
            name,
            uuid,
            access_token: mc_token,
            user_type: "msa".to_string(),
            skin_url: None,
        })
    }

    async fn xbl_authenticate(&self, ms_access_token: &str) -> Result<String> {
        let body = serde_json::json!({
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("d={ms_access_token}")
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT"
        });

        let resp = self
            .client
            .inner()
            .post(XBL_URL)
            .json(&body)
            .send()
            .await
            .context("Xbox Live 认证失败")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            anyhow::bail!(
                "Xbox Live 认证失败（HTTP {status}）：{}",
                util::truncate(&text, 300)
            );
        }

        let value: serde_json::Value = resp.json().await?;
        value["Token"]
            .as_str()
            .map(|s| s.to_string())
            .context("Xbox Live 响应缺少 Token")
    }

    async fn xsts_authorize(&self, xbl_token: &str) -> Result<(String, String)> {
        let body = serde_json::json!({
            "Properties": { "SandboxId": "RETAIL", "UserTokens": [xbl_token] },
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT"
        });

        let resp = self
            .client
            .inner()
            .post(XSTS_URL)
            .json(&body)
            .send()
            .await
            .context("XSTS 授权失败")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            // 常见错误：账号没有 Xbox 档案 / 未成年限制
            anyhow::bail!(
                "XSTS 授权失败（HTTP {status}）。请确认该微软账号已创建 Xbox 档案且年龄满足要求。{}",
                util::truncate(&text, 300)
            );
        }

        let value: serde_json::Value = resp.json().await?;
        let token = value["Token"]
            .as_str()
            .context("XSTS 响应缺少 Token")?
            .to_string();
        let uhs = value["DisplayClaims"]["xui"][0]["uhs"]
            .as_str()
            .context("XSTS 响应缺少 uhs")?
            .to_string();
        Ok((token, uhs))
    }

    async fn minecraft_login(&self, xsts_token: &str, uhs: &str) -> Result<String> {
        let body = serde_json::json!({
            "identityToken": format!("XBL3.0 x={uhs};{xsts_token}")
        });

        let resp = self
            .client
            .inner()
            .post(MC_LOGIN_URL)
            .json(&body)
            .send()
            .await
            .context("Minecraft 登录失败")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            anyhow::bail!(
                "Minecraft 登录失败（HTTP {status}）。该账号可能未购买 Minecraft。{}",
                util::truncate(&text, 300)
            );
        }

        let value: serde_json::Value = resp.json().await?;
        value["access_token"]
            .as_str()
            .map(|s| s.to_string())
            .context("Minecraft 登录响应缺少 access_token")
    }

    async fn minecraft_profile(&self, mc_token: &str) -> Result<(String, String)> {
        let resp = self
            .client
            .inner()
            .get(MC_PROFILE_URL)
            .bearer_auth(mc_token)
            .send()
            .await
            .context("获取 Minecraft 档案失败")?;

        if !resp.status().is_success() {
            anyhow::bail!("获取 Minecraft 档案失败（HTTP {}）", resp.status());
        }

        let value: serde_json::Value = resp.json().await?;
        let id = value["id"].as_str().context("档案缺少 id")?.to_string();
        let name = value["name"].as_str().context("档案缺少 name")?.to_string();
        Ok((id, name))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn ms_accounts_round_trip_and_upsert() {
        let mut acc = MsAccounts::default();
        acc.upsert("Alice", "rt-a");
        acc.upsert("Bob", "rt-b");
        acc.upsert("Alice", "rt-a2"); // 覆盖
        assert_eq!(acc.len(), 2);
        assert_eq!(acc.get("Alice"), Some("rt-a2"));
        let json = acc.to_json();
        let back = MsAccounts::from_json(&json);
        assert_eq!(back.names(), vec!["Alice", "Bob"]);
        // 非法 JSON 容错
        assert!(MsAccounts::from_json("not json").is_empty());
        // 空值不入库
        let mut e = MsAccounts::default();
        e.upsert("", "x");
        e.upsert("x", "");
        assert!(e.is_empty());
    }

    #[test]
    fn premium_skin_uses_given_uuid_and_falls_back() {
        let a = offline_with_premium_skin(
            "Steve",
            "Notch",
            Some("069a79f444e94726a5befca90e38aaf5".into()),
        );
        assert_eq!(a.name, "Steve");
        assert_eq!(a.uuid, "069a79f444e94726a5befca90e38aaf5");
        assert_eq!(a.user_type, "legacy");
        // 查不到正版 UUID 时退回自身离线 UUID
        let b = offline_with_premium_skin("Alex", "no-such-player", None);
        assert_eq!(b.uuid, offline_uuid("Alex"));
        assert_eq!(OfflineSkin::from_i64(3), OfflineSkin::Premium);
    }

    #[test]
    fn skin_model_matches_pcl_xor_rule() {
        // 4 个位置全 0 → 偶数 → Steve
        assert_eq!(skin_model("00000000000000000000000000000000"), "Steve");
        // 让第 7 位为 1 → 奇数 → Alex
        assert_eq!(skin_model("00000001000000000000000000000000"), "Alex");
        assert_eq!(skin_model("short"), "Steve");
    }

    #[test]
    fn forced_skin_adjusts_uuid_without_changing_name() {
        let name = "StevePlayer";
        let base = offline_uuid(name);
        let steve = skin_adjusted_uuid(name, OfflineSkin::Steve);
        let alex = skin_adjusted_uuid(name, OfflineSkin::Alex);
        assert_eq!(skin_adjusted_uuid(name, OfflineSkin::Random), base);
        assert_eq!(skin_model(&steve), "Steve");
        assert_eq!(skin_model(&alex), "Alex");
        assert_eq!(steve[..27], base[..27]); // PCL 只改末 5 位
        assert_eq!(alex[..27], base[..27]);
        let a = offline_with_skin(name, OfflineSkin::Alex);
        assert_eq!(a.name, name);
        assert_eq!(a.uuid, alex);
    }

    use super::*;

    #[test]
    fn offline_uuid_is_stable_and_correct() {
        // 与官方启动器一致：md5("OfflinePlayer:Notch")
        let uuid = offline_uuid("Notch");
        assert_eq!(uuid.len(), 32);
        assert_eq!(uuid, offline_uuid("Notch"));
        assert_ne!(uuid, offline_uuid("Herobrine"));
    }

    #[test]
    fn offline_auth_has_placeholder_token() {
        let a = offline("Steve");
        assert_eq!(a.name, "Steve");
        assert_eq!(a.user_type, "legacy");
        assert_eq!(a.access_token.len(), 32);
    }

    #[test]
    fn uuid_is_dashed() {
        let a = AuthInfo {
            uuid: "0123456789abcdef0123456789abcdef".into(),
            ..Default::default()
        };
        assert_eq!(a.uuid_dashed(), "01234567-89ab-cdef-0123-456789abcdef");
    }

    #[test]
    fn login_type_parses() {
        assert_eq!(LoginType::parse("Ms"), LoginType::Ms);
        assert_eq!(LoginType::parse("Legacy"), LoginType::Legacy);
        assert_eq!(LoginType::parse("Nide"), LoginType::ThirdParty);
        assert_eq!(LoginType::Ms.user_type(), "msa");
    }
}
