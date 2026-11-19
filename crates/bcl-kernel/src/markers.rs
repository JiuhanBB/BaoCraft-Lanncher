//! 替换标记系统 —— 对应 PCL 的 `ArgumentReplace`（`ModLaunch.vb`）。
//!
//! PCL 的 JVM 参数、游戏参数、窗口标题、自定义信息、启动命令、联网主页 URL
//! 全都支持 30+ 个 `{...}` 标记，还能用 `{setup:KEY}` 读任意设置、
//! `{variable:NAME:default}` 读自定义变量。BCL 的 `launch::Substitution` 只处理
//! 版本 JSON 里的 `${...}`，这里补上 PCL 那套 `{...}` 标记层。
//!
//! 设计要点：
//! * **不做 XML/HTML 转义**：PCL 按上下文转义（XAML 主页 / URL / 命令行），
//!   BCL 只把这些标记用在命令行与标题里，由调用方决定是否需要转义。
//! * **短路径**：PCL 在 Windows 上把含空格/中文的路径转 8.3 短路径。
//!   BCL 用「加引号」达到同样目的（跨平台且不需要 Win32 API）。
//! * `{setup:KEY}` 只暴露非敏感项，令牌/密码一律返回空串。

use crate::config::Settings;
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

/// 构造标记所需的上下文。
#[derive(Debug, Clone, Default)]
pub struct MarkerContext {
    /// 启动器版本（BCL/0.1.0）。
    pub launcher_version: String,
    /// 分支标识（开源版固定 `OpenSource`）。
    pub branch: String,
    /// 玩家名。
    pub user_name: String,
    /// 玩家 UUID（带横线）。
    pub uuid: String,
    /// 登录方式（legacy / msa）。
    pub login_type: String,
    /// 当前版本 id。
    pub version_id: String,
    /// 版本显示名。
    pub version_name: String,
    /// 加载器名（Fabric / Forge…）。
    pub loader: String,
    /// 游戏根目录。
    pub game_dir: String,
    /// 版本目录。
    pub version_dir: String,
    /// 程序目录。
    pub app_dir: String,
    /// 临时目录。
    pub temp_dir: String,
    /// java 可执行文件路径。
    pub java_path: String,
    /// 自定义变量（`{variable:NAME:default}`）。
    pub variables: HashMap<String, String>,
}

/// 可用的替换标记（供 UI 帮助页列出）。
pub const MARKERS: &[(&str, &str)] = &[
    ("{pcl_version}", "启动器版本号"),
    ("{pcl_version_code}", "版本码"),
    ("{pcl_version_branch}", "版本分支"),
    ("{pcl_build_type}", "构建类型"),
    ("{pcl_branch}", "分支名"),
    ("{path}", "程序目录"),
    ("{path_temp}", "临时目录"),
    ("{date}", "当前日期 YYYY-MM-DD"),
    ("{time}", "当前时间 HH:MM:SS"),
    ("{java}", "Java 可执行文件路径"),
    ("{minecraft}", "游戏根目录"),
    ("{version_path} / {verpath}", "版本目录"),
    ("{version_indie} / {verindie}", "版本隔离目录"),
    ("{name}", "玩家名"),
    ("{version}", "版本 id"),
    ("{user}", "玩家名（同 name）"),
    ("{uuid}", "玩家 UUID"),
    ("{login}", "登录方式"),
    (
        "{forge} / {fabric} / {neoforge} / {liteloader}",
        "加载器版本",
    ),
    ("{setup:KEY}", "读取设置项（敏感项返回空）"),
    ("{variable:NAME:default} / {varible:...}", "读取自定义变量"),
];

/// 展开一段文本里的全部 PCL 标记。
///
/// `settings` 为 `None` 时 `{setup:KEY}` 返回空串；`quote_paths` 为 true 时
/// 路径类标记会被引号包住（用于命令行参数），false 用于标题/显示文本。
pub fn replace(
    text: &str,
    ctx: &MarkerContext,
    settings: Option<&Arc<Settings>>,
    variables: &HashMap<String, String>,
    quote_paths: bool,
) -> String {
    let now = chrono::Local::now();
    let mut out = text.to_string();

    let q = |p: &str| -> String {
        if quote_paths && (p.contains(' ') || p.contains('"')) {
            format!("\"{}\"", p.replace('"', "\\\""))
        } else {
            p.to_string()
        }
    };

    let pairs: Vec<(&str, String)> = vec![
        ("{pcl_version}", ctx.launcher_version.clone()),
        ("{pcl_version_code}", version_code(&ctx.launcher_version)),
        ("{pcl_version_branch}", ctx.branch.clone()),
        ("{pcl_build_type}", "Release".into()),
        ("{pcl_branch}", ctx.branch.clone()),
        ("{identify}", "0000-0000-0000-0000".into()),
        ("{path}", q(&ctx.app_dir)),
        ("{path_with_name}", q(&ctx.app_dir)),
        ("{path_temp}", q(&ctx.temp_dir)),
        ("{date}", now.format("%Y-%m-%d").to_string()),
        ("{time}", now.format("%H:%M:%S").to_string()),
        ("{java}", q(&ctx.java_path)),
        ("{minecraft}", q(&ctx.game_dir)),
        ("{version_path}", q(&ctx.version_dir)),
        ("{verpath}", q(&ctx.version_dir)),
        ("{version_indie}", q(&ctx.version_dir)),
        ("{verindie}", q(&ctx.version_dir)),
        ("{name}", ctx.user_name.clone()),
        ("{user}", ctx.user_name.clone()),
        ("{version}", ctx.version_id.clone()),
        ("{uuid}", ctx.uuid.clone()),
        ("{login}", ctx.login_type.clone()),
        ("{forge}", ctx.loader.clone()),
        ("{fabric}", ctx.loader.clone()),
        ("{neoforge}", ctx.loader.clone()),
        ("{liteloader}", ctx.loader.clone()),
        ("{pcl_md5}", String::new()),
        ("{pcl_sha1}", String::new()),
        ("{cave}", String::new()),
        ("{hint}", String::new()),
    ];
    for (k, v) in pairs {
        if out.contains(k) {
            out = out.replace(k, &v);
        }
    }

    // {setup:KEY} —— 只放行非敏感项
    out = replace_setup(&out, settings);
    // {variable:NAME:default} / {varible:NAME:default}
    out = replace_variables(&out, variables);
    out = replace_variables(&out, &ctx.variables);
    out
}

fn version_code(v: &str) -> String {
    let parts: Vec<u32> = v.split('.').map(|s| s.parse().unwrap_or(0)).collect();
    let a = parts.first().copied().unwrap_or(0);
    let b = parts.get(1).copied().unwrap_or(0);
    let c = parts.get(2).copied().unwrap_or(0);
    format!("{}", a * 10000 + b * 100 + c)
}

/// 扫描并替换 `{setup:KEY}`，一次遍历避免递归替换。
fn replace_setup(text: &str, settings: Option<&Arc<Settings>>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{setup:") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 7..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let key = &after[..end];
        let value = settings
            .filter(|_| !is_sensitive(key))
            .map(|s| match s.get(key) {
                Value::String(v) => v,
                Value::Null => String::new(),
                other => other.to_string(),
            })
            .unwrap_or_default();
        out.push_str(&value);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// 扫描并替换 `{variable:NAME:default}` / 拼写错误的 `{varible:...}`。
fn replace_variables(text: &str, vars: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let a = rest.find("{variable:");
        let b = rest.find("{varible:");
        let start = match (a, b) {
            (Some(x), Some(y)) => x.min(y),
            (Some(x), None) => x,
            (None, Some(y)) => y,
            (None, None) => break,
        };
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        let colon = after.find(':').unwrap_or(0);
        let Some(end) = after.find('}') else {
            out.push_str(after);
            return out;
        };
        let body = &after[colon + 1..end];
        let (name, default) = match body.split_once(':') {
            Some((n, d)) => (n, d),
            None => (body, ""),
        };
        out.push_str(vars.get(name).map(String::as_str).unwrap_or(default));
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

fn is_sensitive(key: &str) -> bool {
    key.contains("Pass")
        || key.contains("Token")
        || key.contains("Access")
        || key.contains("Refresh")
        || key.contains("Uuid")
        || key.contains("Json")
        || key.contains("Email")
}

/// 把一段可能带标记的路径转成命令行安全形式。
pub fn quote_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    if s.contains(' ') || s.contains('"') {
        format!("\"{}\"", s.replace('"', "\\\""))
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> MarkerContext {
        MarkerContext {
            launcher_version: "0.1.0".into(),
            branch: "OpenSource".into(),
            user_name: "Steve".into(),
            uuid: "aabb-ccdd".into(),
            version_id: "1.21.4".into(),
            version_name: "1.21.4".into(),
            game_dir: "/home/用户/我的 游戏".into(),
            version_dir: "/home/用户/我的 游戏/versions/1.21.4".into(),
            java_path: "/opt/jdk/bin/java".into(),
            ..Default::default()
        }
    }

    #[test]
    fn replaces_launcher_and_user_markers() {
        let s = replace(
            "{pcl_version}::{pcl_version_code}::{name}::{uuid}::{version}::{login}",
            &ctx(),
            None,
            &HashMap::new(),
            false,
        );
        assert_eq!(s, "0.1.0::100::Steve::aabb-ccdd::1.21.4::");
    }

    #[test]
    fn quotes_paths_for_command_line() {
        let s = replace("{minecraft} {verpath}", &ctx(), None, &HashMap::new(), true);
        assert!(s.starts_with("\"/home/用户/我的 游戏\""));
        assert!(s.contains("versions/1.21.4\""));
    }

    #[test]
    fn variables_and_defaults() {
        let mut vars = HashMap::new();
        vars.insert("weather".to_string(), "晴".to_string());
        let s = replace(
            "{variable:weather:阴} / {variable:missing:默认} / {varible:weather:X}",
            &ctx(),
            None,
            &vars,
            false,
        );
        assert_eq!(s, "晴 / 默认 / 晴");
    }

    #[test]
    fn setup_marker_reads_non_sensitive_values() {
        let settings = Arc::new(Settings::load(&std::env::temp_dir()).unwrap());
        settings.set("UiDarkMode", true);
        settings.set("LoginMsAccess", "secret-token");
        let s = replace(
            "{setup:UiDarkMode}|{setup:LoginMsAccess}|{setup:NotExist}",
            &ctx(),
            Some(&settings),
            &HashMap::new(),
            false,
        );
        assert_eq!(s, "true||");
    }

    #[test]
    fn no_markers_is_identity() {
        assert_eq!(
            replace("plain text", &ctx(), None, &HashMap::new(), false),
            "plain text"
        );
    }

    #[test]
    fn does_not_touch_minecraft_dollar_variables() {
        // 版本 JSON 用的是 ${...}，标记层用的是 {...}，两者不能互相干扰
        let c = ctx();
        let input = "--username ${auth_player_name} --gameDir ${game_directory} \
                     --assetsIndex ${assets_index_name} --uuid ${auth_uuid}";
        let vars = std::collections::HashMap::new();
        let out = replace(input, &c, None, &vars, false);
        assert_eq!(out, input, "${{}} 变量不应被标记层改动：{out}");
        // 但 {version} 这类标记必须生效
        assert_eq!(replace("{version}", &c, None, &vars, false), c.version_name);
    }

    #[test]
    fn setup_marker_never_leaks_credentials() {
        let dir = std::env::temp_dir().join(format!("bcl-setupmask-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let settings = Arc::new(Settings::load(&dir).unwrap());
        settings.set("LaunchArgumentWindowWidth", 1280i64);
        settings.set("LoginMsAccess", "SECRET-TOKEN-VALUE");
        settings.set("LoginNidePass", "hunter2");
        settings.set("LoginMsJson", "{\"token\":1}");
        settings.set("LoginMsUuid", "0000-1111");
        settings.set("LoginNideEmail", "a@b.c");

        let vars = HashMap::new();
        let ctx = ctx();
        // 普通键正常展开
        assert_eq!(
            replace(
                "{setup:LaunchArgumentWindowWidth}",
                &ctx,
                Some(&settings),
                &vars,
                false
            ),
            "1280"
        );
        // 令牌类一律空串
        for key in [
            "LoginMsAccess",
            "LoginNidePass",
            "LoginMsJson",
            "LoginMsUuid",
            "LoginNideEmail",
        ] {
            let input = format!("{{setup:{key}}}");
            let got = replace(&input, &ctx, Some(&settings), &vars, false);
            assert!(got.is_empty(), "{input} 必须展开成空串，实际：{got:?}");
        }
        // 敏感值绝不能出现在展开结果里
        let all = replace(
            "{setup:LoginMsAccess}{setup:LoginNidePass}",
            &ctx,
            Some(&settings),
            &vars,
            false,
        );
        assert!(all.is_empty(), "{all}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
