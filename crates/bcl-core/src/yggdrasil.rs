//! 第三方登录 —— 对应 PCL 的 `McLoginServer` / `McLoginRequestLogin|Validate|Refresh`
//! （`ModLaunch.vb:611-780`），支持统一通行证（Nide8）与 Authlib-Injector / LittleSkin。
//!
//! Yggdrasil 协议三接口：
//! * `POST {base}/authenticate`：账号密码 → accessToken + selectedProfile
//! * `POST {base}/validate`：校验缓存的 accessToken 是否还有效（204 = 有效）
//! * `POST {base}/refresh`：刷新 accessToken
//!
//! PCL 的登录顺序是 验证缓存 → 刷新缓存 → 重新登录，这里完整照搬。
//! authlib-injector 需要把 `-javaagent:authlib-injector.jar=<url>` 注入 JVM 参数，
//! 并预取认证服务器元数据（`-Dauthlibinjector.yggdrasil.prefetched=`）。

use crate::http::HttpClient;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// 第三方登录类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginKind {
    /// 统一通行证（Nide8）
    Nide,
    /// Authlib-Injector / LittleSkin
    Auth,
}

impl LoginKind {
    /// PCL 的 `Token`，用于拼缓存键与设置名。
    pub fn token(self) -> &'static str {
        match self {
            LoginKind::Nide => "Nide",
            LoginKind::Auth => "Auth",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LoginKind::Nide => "统一通行证",
            LoginKind::Auth => "第三方认证（Authlib-Injector）",
        }
    }
}

/// 一个登录请求（PCL `McLoginServer` 的等价物）。
#[derive(Debug, Clone)]
pub struct LoginRequest {
    pub kind: LoginKind,
    pub username: String,
    pub password: String,
    /// 认证服务器基础地址，例如 `https://littleskin.cn/api/yggdrasil`。
    pub base_url: String,
}

/// 缓存的登录结果（PCL `Cache{Token}*` 六个键）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LoginCache {
    pub access_token: String,
    pub client_token: String,
    pub uuid: String,
    pub name: String,
    pub username: String,
    pub password: String,
}

impl LoginCache {
    pub fn is_complete(&self) -> bool {
        !self.access_token.is_empty()
            && !self.client_token.is_empty()
            && !self.uuid.is_empty()
            && !self.name.is_empty()
    }
}

/// 登录成功后的身份。
#[derive(Debug, Clone)]
pub struct LoginResult {
    pub name: String,
    pub uuid: String,
    pub access_token: String,
    pub client_token: String,
    /// `"Nide"` / `"Auth"`，对应 `userType=mojang`。
    pub kind: LoginKind,
    /// 更新后的缓存（调用方负责落盘）。
    pub cache: LoginCache,
}

/// 尝试用缓存恢复登录：先 validate，失败则 refresh，再失败则重新 authenticate。
///
/// 完全对应 PCL `McLoginServerStart` 的顺序。`cache` 为空时直接走密码登录。
pub async fn login(
    client: &HttpClient,
    req: &LoginRequest,
    cache: LoginCache,
) -> Result<LoginResult> {
    let base = req.base_url.trim_end_matches('/');
    if base.is_empty() {
        anyhow::bail!("认证服务器地址不能为空");
    }

    let same_account = !cache.username.is_empty()
        && cache.username == req.username
        && cache.password == req.password;

    // 1. 缓存完整且是同一账号 → 先 validate
    if same_account && cache.is_complete() {
        if validate(client, base, &cache.access_token, &cache.client_token)
            .await
            .unwrap_or(false)
        {
            return Ok(LoginResult {
                name: cache.name.clone(),
                uuid: cache.uuid.clone(),
                access_token: cache.access_token.clone(),
                client_token: cache.client_token.clone(),
                kind: req.kind,
                cache,
            });
        }
        // 2. validate 失败 → 尝试 refresh
        if let Ok(r) = refresh(client, base, &cache).await {
            return Ok(r.with_kind(req.kind, &req.username, &req.password));
        }
    }

    // 3. 重新用账号密码登录
    authenticate(client, base, req).await
}

async fn post_json(client: &HttpClient, url: &str, body: &Value) -> Result<(u16, String)> {
    let resp = client
        .inner()
        .post(url)
        .header("Content-Type", "application/json; charset=utf-8")
        .header("Accept-Language", "zh-CN")
        .body(serde_json::to_string(body)?)
        .send()
        .await
        .with_context(|| format!("请求认证服务器失败：{url}"))?;
    let status = resp.status().as_u16();
    let text = resp.text().await.context("读取认证响应失败")?;
    Ok((status, text))
}

/// `POST /authenticate`。
async fn authenticate(client: &HttpClient, base: &str, req: &LoginRequest) -> Result<LoginResult> {
    let body = json!({
        "agent": { "name": "Minecraft", "version": 1 },
        "username": req.username,
        "password": req.password,
        "requestUser": true,
    });
    let (status, text) = post_json(client, &format!("{base}/authenticate"), &body).await?;
    if !(200..300).contains(&status) {
        let msg = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v["errorMessage"].as_str().map(str::to_string))
            .unwrap_or_else(|| format!("HTTP {status}"));
        anyhow::bail!("登录失败：{msg}");
    }
    let v: Value = serde_json::from_str(&text).context("解析登录响应失败")?;
    let profiles = v["availableProfiles"].as_array();
    let selected = &v["selectedProfile"];
    if selected.is_null() {
        // PCL：没有角色时给明确提示
        if profiles.map(|p| p.is_empty()).unwrap_or(false) {
            anyhow::bail!("你还没有创建角色，请在认证服务器创建角色后再试！");
        }
        anyhow::bail!("登录成功但没有可用角色，请在认证服务器创建角色");
    }
    let name = selected["name"].as_str().unwrap_or("").to_string();
    let uuid = selected["id"].as_str().unwrap_or("").to_string();
    let access_token = v["accessToken"].as_str().unwrap_or("").to_string();
    let client_token = v["clientToken"].as_str().unwrap_or("").to_string();
    if name.is_empty() || uuid.is_empty() || access_token.is_empty() {
        anyhow::bail!("认证服务器返回的登录信息不完整");
    }
    let cache = LoginCache {
        access_token: access_token.clone(),
        client_token: client_token.clone(),
        uuid: uuid.clone(),
        name: name.clone(),
        username: req.username.clone(),
        password: req.password.clone(),
    };
    Ok(LoginResult {
        name,
        uuid,
        access_token,
        client_token,
        kind: req.kind,
        cache,
    })
}

/// `POST /validate`：204 = token 仍有效（PCL 认为没有返回值即成功）。
async fn validate(
    client: &HttpClient,
    base: &str,
    access_token: &str,
    client_token: &str,
) -> Result<bool> {
    let body = json!({
        "accessToken": access_token,
        "clientToken": client_token,
        "requestUser": true,
    });
    let (status, _) = post_json(client, &format!("{base}/validate"), &body).await?;
    Ok((200..300).contains(&status))
}

/// `POST /refresh`。
async fn refresh(client: &HttpClient, base: &str, cache: &LoginCache) -> Result<LoginResult> {
    let body = json!({
        "selectedProfile": { "name": cache.name, "id": cache.uuid },
        "accessToken": cache.access_token,
        "requestUser": true,
    });
    let (status, text) = post_json(client, &format!("{base}/refresh"), &body).await?;
    if !(200..300).contains(&status) {
        anyhow::bail!("刷新登录失败（HTTP {status}）");
    }
    let v: Value = serde_json::from_str(&text).context("解析刷新响应失败")?;
    if v["selectedProfile"].is_null() {
        anyhow::bail!("选择的角色 {} 无效", cache.name);
    }
    let name = v["selectedProfile"]["name"]
        .as_str()
        .unwrap_or(&cache.name)
        .to_string();
    let uuid = v["selectedProfile"]["id"]
        .as_str()
        .unwrap_or(&cache.uuid)
        .to_string();
    let access_token = v["accessToken"].as_str().unwrap_or("").to_string();
    let client_token = v["clientToken"]
        .as_str()
        .unwrap_or(&cache.client_token)
        .to_string();
    if access_token.is_empty() {
        anyhow::bail!("刷新响应缺少 accessToken");
    }
    Ok(LoginResult {
        name: name.clone(),
        uuid: uuid.clone(),
        access_token: access_token.clone(),
        client_token: client_token.clone(),
        kind: LoginKind::Auth,
        cache: LoginCache {
            access_token,
            client_token,
            uuid,
            name,
            username: cache.username.clone(),
            password: cache.password.clone(),
        },
    })
}

impl LoginResult {
    fn with_kind(mut self, kind: LoginKind, username: &str, password: &str) -> Self {
        self.kind = kind;
        self.cache.username = username.to_string();
        self.cache.password = password.to_string();
        self
    }
}

/// 解析 authlib-injector 拖入链接：`authlib-injector:yggdrasil-server:<URL>`。
/// 返回 LittleSkin 特判后的服务器地址（PCL 会弹确认框，这里只做解析）。
pub fn parse_injector_link(text: &str) -> Option<String> {
    let t = text.trim();
    let url = t
        .strip_prefix("authlib-injector:yggdrasil-server:")
        .or_else(|| t.strip_prefix("authlib-injector:yggdrasil-server="))?
        .trim()
        .trim_matches('"');
    if url.starts_with("https://") || url.starts_with("http://") {
        Some(url.to_string())
    } else {
        None
    }
}

/// 认证服务器元数据预取（PCL 的 `-Dauthlibinjector.yggdrasil.prefetched=`）。
/// 返回 Base64；失败时返回 None，调用方仍可只加 javaagent。
pub async fn prefetch_metadata(client: &HttpClient, base_url: &str) -> Option<String> {
    use base64::Engine;
    let text = client
        .get_text(
            &[base_url.trim_end_matches('/').to_string()],
            &crate::loader::CancelToken::new(),
        )
        .await
        .ok()?;
    Some(base64::engine::general_purpose::STANDARD.encode(text.as_bytes()))
}

/// 生成注入到 JVM 的第三方登录参数（PCL `ModLaunch.vb:1276-1286`）。
///
/// `jar_dir` 是放 authlib-injector.jar / nide8auth.jar 的目录；
/// 找不到 jar 时仍返回参数，由启动器提示用户手动放置。
pub fn launch_args(
    kind: LoginKind,
    base_url: &str,
    jar_dir: &std::path::Path,
    prefetched: Option<&str>,
    java_major: i32,
) -> Vec<String> {
    let mut out = Vec::new();
    match kind {
        LoginKind::Nide => {
            let jar = jar_dir.join("nide8auth.jar");
            out.push(format!("-javaagent:{}={}", jar.display(), base_url));
        }
        LoginKind::Auth => {
            if java_major >= 6 {
                // PCL 仅在 Windows 加 WINDOWS-ROOT，这里按平台判断
                if cfg!(windows) {
                    out.push("-Djavax.net.ssl.trustStoreType=WINDOWS-ROOT".into());
                }
            }
            let jar = jar_dir.join("authlib-injector.jar");
            out.push(format!("-javaagent:{}={}", jar.display(), base_url));
            out.push("-Dauthlibinjector.side=client".into());
            if let Some(data) = prefetched {
                out.push(format!("-Dauthlibinjector.yggdrasil.prefetched={data}"));
            }
        }
    }
    out
}

/// 常用认证服务器预设。
pub const PRESETS: &[(&str, &str)] = &[
    ("LittleSkin", "https://littleskin.cn/api/yggdrasil"),
    ("Blessing Skin（示例）", "https://example.com/api/yggdrasil"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_injector_links() {
        assert_eq!(
            parse_injector_link(
                "authlib-injector:yggdrasil-server:https://littleskin.cn/api/yggdrasil"
            ),
            Some("https://littleskin.cn/api/yggdrasil".into())
        );
        assert_eq!(
            parse_injector_link("  authlib-injector:yggdrasil-server:\"https://a.cn/api\"  "),
            Some("https://a.cn/api".into())
        );
        assert_eq!(parse_injector_link("not-a-link"), None);
        assert_eq!(
            parse_injector_link("authlib-injector:yggdrasil-server:ftp://x"),
            None
        );
    }

    #[test]
    fn auth_launch_args_contain_javaagent_and_prefetch() {
        let args = launch_args(
            LoginKind::Auth,
            "https://littleskin.cn/api/yggdrasil",
            std::path::Path::new("/opt/bcl"),
            Some("BASE64DATA"),
            21,
        );
        assert!(args.iter().any(|a| a.starts_with("-javaagent:")));
        assert!(args.iter().any(|a| a == "-Dauthlibinjector.side=client"));
        assert!(args.iter().any(|a| a.contains("prefetched=BASE64DATA")));
    }

    #[test]
    fn nide_launch_args_use_nide8auth() {
        let args = launch_args(
            LoginKind::Nide,
            "https://auth.example.com/api/yggdrasil",
            std::path::Path::new("/opt/bcl"),
            None,
            8,
        );
        assert_eq!(args.len(), 1);
        assert!(args[0].contains("nide8auth.jar"));
    }

    #[test]
    fn cache_completeness() {
        let c = LoginCache {
            access_token: "a".into(),
            client_token: "c".into(),
            uuid: "u".into(),
            name: "n".into(),
            ..Default::default()
        };
        assert!(c.is_complete());
        assert!(!LoginCache::default().is_complete());
    }
}
