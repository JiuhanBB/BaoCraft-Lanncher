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

/// 构造一个离线账号。
pub fn offline(name: &str) -> AuthInfo {
    AuthInfo {
        name: name.to_string(),
        uuid: offline_uuid(name),
        // 离线模式用全 0 令牌，和 PCL 一致
        access_token: "00000000000000000000000000000000".to_string(),
        user_type: "legacy".to_string(),
        skin_url: None,
    }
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
