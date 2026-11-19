//! 设置系统 —— 对应 PCL 的 `Pages/PageSetup/Settings.vb`。
//!
//! PCL 的 192 个设置项分三种存储源（`Sources.Normal` 写 ini、`Sources.Registry` 写注册表、
//! `Sources.Instance` 按版本独立存），敏感项用 DES 加密。
//!
//! 这里保留"三种作用域"的语义，但存储统一换成 JSON 文件：
//! * `Normal` / `User` → `appdata/settings.json`
//! * `Instance` → 写进对应实例目录的 `bcl-settings.json`
//!
//! 注册表在 Linux/macOS 上根本不存在，这是 PCL 无法跨平台的原因之一。

use anyhow::Result;
use once_cell::sync::Lazy;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// 设置项的作用域。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingSource {
    /// 普通设置，写在全局配置文件里。
    Normal,
    /// 用户级设置（原 PCL 写注册表），同样写全局配置文件。
    User,
    /// 按实例独立保存。
    Instance,
}

/// 设置项定义。
pub struct SettingDef {
    pub key: &'static str,
    pub default: fn() -> Value,
    pub source: SettingSource,
    /// 是否属于敏感信息（令牌、密码）。BCL 不再加密落盘，
    /// 但会在日志与 UI 中打码。
    pub sensitive: bool,
    pub label: &'static str,
}

macro_rules! def {
    ($key:literal, $default:expr, $source:expr, $sensitive:expr, $label:literal) => {
        SettingDef {
            key: $key,
            default: || $default,
            source: $source,
            sensitive: $sensitive,
            label: $label,
        }
    };
}

use SettingSource::{Instance, Normal, User};

/// 全部设置项。顺序即 UI 里的显示顺序。
pub static DEFS: Lazy<Vec<SettingDef>> = Lazy::new(|| {
    vec![
        // ---- 界面 ----
        def!("WindowWidth", json!(1000), User, false, "窗口宽度"),
        def!("WindowHeight", json!(620), User, false, "窗口高度"),
        def!("UiDarkMode", json!(false), Normal, false, "深色模式"),
        def!("UiThemeColor", json!("blue"), Normal, false, "主题色"),
        def!(
            "UiLauncherLogo",
            json!(true),
            Normal,
            false,
            "启动时显示 Logo"
        ),
        def!("UiMusic", json!(true), Normal, false, "背景音乐"),
        def!("UiMusicVolume", json!(500), Normal, false, "背景音乐音量（0~1000）"),
        def!("UiMusicRandom", json!(true), Normal, false, "随机播放"),
        def!("UiMusicAuto", json!(true), Normal, false, "启动器打开即自动播放"),
        def!("UiMusicStart", json!(false), Normal, false, "游戏启动后自动播放、退出后暂停"),
        def!("UiMusicStop", json!(false), Normal, false, "游戏启动后暂停、退出后播放"),
        def!("UiAnimation", json!(true), Normal, false, "界面动画"),
        def!("UiBlur", json!(true), Normal, false, "背景模糊"),
        def!("UiFontSize", json!(14), Normal, false, "界面字号"),
        def!("UiLanguage", json!("zh_CN"), Normal, false, "界面语言"),
        def!("UiLogoType", json!(1), Normal, false, "标题栏样式（0 无 / 1 默认 / 2 文本 / 3 图片）"),
        def!("UiLogoText", json!(""), Normal, false, "标题栏自定义文本"),
        def!("UiLogoLeft", json!(false), Normal, false, "标题栏居左"),
        def!("UiLauncherTransparent", json!(1000), Normal, false, "窗口不透明度（400~1000）"),
        def!("UiBackgroundColorful", json!(true), Normal, false, "彩色渐变背景"),
        def!("UiBackgroundOpacity", json!(300), Normal, false, "背景图不透明度（0~1000）"),
        def!("UiBackgroundSuit", json!(0), Normal, false, "背景图自适应方式"),
        def!("UiHiddenPageDownload", json!(false), Normal, false, "隐藏下载页"),
        def!("UiHiddenPageLink", json!(false), Normal, false, "隐藏服务器页"),
        def!("UiHiddenPageSetup", json!(false), Normal, false, "隐藏设置页"),
        def!("UiHiddenPageOther", json!(false), Normal, false, "隐藏更多页"),
        def!("UiHiddenFunctionSelect", json!(false), Normal, false, "隐藏版本选择入口"),
        def!("UiLastPage", json!("Launch"), User, false, "上次停留的页面"),
        def!("UiCustomType", json!(0), Normal, false, "主页类型（0 仪表盘 / 1 本地 home.json / 2 联网）"),
        def!("UiCustomPreset", json!(0), Normal, false, "主页预设 ID"),
        def!("UiCustomNet", json!(""), Normal, false, "联网主页 URL"),
        def!("HintCustomCommand", json!(false), Normal, false, "危险主页事件免确认"),
        def!("UiWindowMaximized", json!(false), User, false, "窗口最大化"),
        // ---- 启动 ----
        def!(
            "LaunchRamType",
            json!(0),
            Normal,
            false,
            "内存分配（0 自动四阶段 / 1 自定义档位 / 2 固定 MB）"
        ),
        def!(
            "LaunchRamCustom",
            json!(15),
            Normal,
            false,
            "自定义内存档位（PCL 非线性 0~40）"
        ),
        def!("VersionRam", json!(4096), Instance, false, "内存分配（MB）"),
        def!(
            "LaunchArgumentJava",
            json!(""),
            Normal,
            false,
            "全局 Java 路径"
        ),
        def!(
            "LaunchArgumentJavaSelect",
            json!(""),
            Instance,
            false,
            "实例指定的 Java"
        ),
        def!(
            "LaunchArgumentWindowType",
            json!(1),
            Normal,
            false,
            "窗口模式（0 全屏 / 1 默认 / 2 与启动器一致 / 3 自定义尺寸 / 4 最大化）"
        ),
        def!(
            "LaunchArgumentVisible",
            json!(5),
            Normal,
            false,
            "启动后启动器行为（0 立即关闭 / 2 隐藏退出后关闭 / 3 隐藏退出后重开 / 4 最小化 / 5 保持不变）"
        ),
        def!(
            "LaunchArgumentPriority",
            json!(1),
            Normal,
            false,
            "游戏进程优先级（0 高 / 1 中 / 2 低）"
        ),
        def!(
            "LaunchArgumentIndieV2",
            json!(4),
            Normal,
            false,
            "默认版本隔离（0 关闭 / 1 仅可装 Mod / 2 仅非正式版 / 3 两者 / 4 全部）"
        ),
        def!("LaunchAdvanceDisableJLW", json!(false), Normal, false, "禁用 Java Launch Wrapper"),
        def!("LaunchAdvanceDisableLUA", json!(false), Normal, false, "禁用 LWJGL Unsafe Agent"),
        def!("LaunchAdvanceGraphicCard", json!(true), Normal, false, "自动设置高性能 GPU"),
        def!(
            "ToolDownloadTranslateV2",
            json!(1),
            Normal,
            false,
            "资源文件名格式（0 【译名】原名 / 1 [译名] 原名 / 2 译名-原名 / 3 原名-译名 / 4 仅原名）"
        ),
        def!("ToolModLocalNameStyle", json!(0), Normal, false, "Mod 显示样式（0 译名优先 / 1 文件名优先）"),
        def!(
            "LaunchArgumentInfo",
            json!(""),
            Normal,
            false,
            "游戏主界面自定义信息"
        ),
        def!(
            "ToolHelpChinese",
            json!(true),
            Normal,
            false,
            "启动游戏时自动把游戏语言设为中文"
        ),
        def!(
            "VersionServerEnter",
            json!(""),
            Instance,
            false,
            "启动后自动进入服务器 IP:端口"
        ),
        def!(
            "LaunchArgumentWindowWidth",
            json!(854),
            Normal,
            false,
            "窗口宽度（游戏）"
        ),
        def!(
            "LaunchArgumentWindowHeight",
            json!(480),
            Normal,
            false,
            "窗口高度（游戏）"
        ),
        def!("LaunchArgumentTitle", json!(""), Normal, false, "窗口标题"),
        def!(
            "LaunchArgumentAdvanced",
            json!(false),
            Normal,
            false,
            "高级启动参数"
        ),
        def!(
            "LaunchArgumentJvm",
            json!(""),
            Normal,
            false,
            "自定义 JVM 参数"
        ),
        def!(
            "LaunchArgumentGame",
            json!(""),
            Normal,
            false,
            "自定义游戏参数"
        ),
        def!(
            "LaunchArgumentEnableGC",
            json!(true),
            Normal,
            false,
            "启用 GC 参数"
        ),
        def!(
            "LaunchAdvanceGC",
            json!(4),
            Normal,
            false,
            "GC 策略（0 ZGC / 1 分代 ZGC / 2 G1 / 3 不指定 / 4 调优 G1）"
        ),
        def!(
            "LaunchArgumentRunCommand",
            json!(""),
            Normal,
            false,
            "启动前命令"
        ),
        def!(
            "LaunchArgumentRunCommandAfter",
            json!(""),
            Normal,
            false,
            "启动后命令"
        ),
        def!(
            "LaunchAdvanceRunWait",
            json!(true),
            Normal,
            false,
            "全局启动前命令是否等待执行完毕"
        ),
        def!(
            "VersionAdvanceRunWait",
            json!(true),
            Instance,
            false,
            "版本启动前命令是否等待执行完毕"
        ),
        def!(
            "LaunchAdvanceJvm",
            json!(
                "-XX:-OmitStackTraceInFastThrow -Djdk.lang.Process.allowAmbiguousCommands=True \
                 -Dfml.ignoreInvalidMinecraftCertificates=True -Dfml.ignorePatchDiscrepancies=True"
            ),
            Normal,
            false,
            "JVM 参数（原样，默认值与 PCL 一致）"
        ),
        def!(
            "LaunchAdvanceGame",
            json!(""),
            Normal,
            false,
            "游戏参数（原样）"
        ),
        def!(
            "LaunchAutoClose",
            json!(false),
            Normal,
            false,
            "游戏启动后关闭启动器"
        ),
        def!("LaunchRamOptimize", json!(0), Instance, false, "内存优化"),
        def!("LaunchSkinType", json!(0), Normal, false, "皮肤类型"),
        def!("LaunchSkinName", json!(""), Normal, false, "皮肤名称"),
        // ---- 登录 ----
        def!("LoginType", json!("Legacy"), User, false, "登录方式"),
        def!("LoginLegacyName", json!(""), User, false, "离线用户名"),
        def!("LoginLegacyHistory", json!([]), User, false, "离线账号历史"),
        def!("LoginMsJson", json!("{}"), User, true, "微软账号缓存"),
        def!("LoginMsRefresh", json!(""), User, true, "微软 RefreshToken"),
        def!("LoginMsAccess", json!(""), User, true, "微软 AccessToken"),
        def!("LoginMsUuid", json!(""), User, true, "微软 UUID"),
        def!("LoginMsName", json!(""), User, true, "微软用户名"),
        def!("LoginMsExpires", json!(0), User, true, "微软令牌过期时间"),
        def!("LoginNideEmail", json!(""), User, true, "第三方账号"),
        def!("LoginNidePass", json!(""), User, true, "第三方密码"),
        def!("LoginNideServer", json!(""), User, true, "第三方验证服务器"),
        def!("LoginAuthServer", json!(""), User, true, "Authlib 服务器"),
        def!(
            "LoginMsClientId",
            json!(""),
            User,
            false,
            "微软登录 Client ID"
        ),
        // ---- 第三方登录（Nide8 / Authlib-Injector）----
        def!("LaunchLocalSkin", json!(""), User, false, "离线账号导入的本地皮肤 PNG 路径"),
        def!("LoginThirdKind", json!(""), User, false, "第三方登录方式（Nide / Auth）"),
        def!("LoginThirdServer", json!(""), User, false, "第三方认证服务器地址"),
        def!("LoginThirdName", json!(""), User, true, "第三方登录账号"),
        def!("LoginThirdPass", json!(""), User, true, "第三方登录密码"),
        def!("LoginThirdCache", json!({}), User, true, "第三方登录令牌缓存"),
        def!("VersionServerNide", json!(""), Instance, false, "统一通行证服务器 ID"),
        def!("VersionServerAuthServer", json!(""), Instance, false, "第三方认证服务器完整地址"),
        def!(
            "VersionArgumentJavaV2",
            json!(0),
            Instance,
            false,
            "Java 选择模式（0 自动 / 1 版本区间 / 2 版本文件夹内 Java / 3 指定路径）"
        ),
        def!(
            "VersionServerLogin",
            json!(0),
            Instance,
            false,
            "该版本登录方式（0 正版或离线 / 1 仅正版 / 2 仅离线 / 3 统一通行证 / 4 第三方）"
        ),
        // ---- 下载 ----
        def!("DownloadThread", json!(64), Normal, false, "最大下载线程"),
        def!(
            "DownloadThreadPerFile",
            json!(8),
            Normal,
            false,
            "单文件并发线程"
        ),
        def!(
            "DownloadSource",
            json!("auto"),
            Normal,
            false,
            "下载源（auto/official/mirror）"
        ),
        def!(
            "DownloadSourceMirror",
            json!("bmclapi"),
            Normal,
            false,
            "镜像源"
        ),
        def!(
            "DownloadCheckFile",
            json!(true),
            Normal,
            false,
            "校验文件完整性"
        ),
        def!(
            "DownloadReuseFiles",
            json!(true),
            Normal,
            false,
            "复用已有文件"
        ),
        def!(
            "DownloadSpeedLimit",
            json!(0),
            Normal,
            false,
            "限速（KB/s，0 为不限）"
        ),
        def!("DownloadRetry", json!(3), Normal, false, "失败重试次数"),
        def!(
            "DownloadTimeout",
            json!(15),
            Normal,
            false,
            "连接超时（秒）"
        ),
        // ---- 实例 ----
        def!("VersionSelect", json!(""), User, false, "当前选中的版本"),
        def!("VersionFavorites", json!([]), User, false, "收藏的版本"),
        def!("VersionHidden", json!([]), User, false, "隐藏的版本（F11 显示）"),
        def!("VersionDescription", json!({}), User, false, "版本描述（id → 文本）"),
        def!("VersionSort", json!("name"), Normal, false, "版本排序方式"),
        def!("VersionFilter", json!("all"), Normal, false, "版本筛选"),
        // ---- 系统 ----
        def!("SystemDebugMode", json!(false), Normal, false, "调试模式"),
        def!(
            "SystemDebugDelay",
            json!(false),
            Normal,
            false,
            "模拟加载延迟"
        ),
        def!("SystemTelemetry", json!(false), Normal, false, "匿名统计"),
        def!("SystemUpdateCheck", json!(true), Normal, false, "检查更新"),
        def!(
            "SystemJavaAutoSearch",
            json!(true),
            Normal,
            false,
            "自动搜索 Java"
        ),
        def!(
            "SystemJavaList",
            json!([]),
            User,
            false,
            "已发现的 Java 列表"
        ),
        def!(
            "SystemJavaRemoved",
            json!([]),
            User,
            false,
            "已移除的 Java 列表"
        ),
        def!("SystemCount", json!(0), User, false, "启动次数"),
        def!(
            "SystemLastVersion",
            json!(""),
            User,
            false,
            "上次运行的版本"
        ),
        def!(
            "SystemCloseToTray",
            json!(false),
            Normal,
            false,
            "关闭到托盘"
        ),
        def!("SystemProxy", json!(""), Normal, false, "代理地址"),
        // ---- 联机（EasyTier）----
        def!(
            "VersionLaunchDemo",
            json!(false),
            Instance,
            false,
            "以试玩模式启动（--demo）"
        ),
        def!("CurseforgeApiKey", json!(""), Normal, true, "CurseForge API Key（留空则跳过 CF 搜索）"),
        def!("LinkServerPort", json!(25565), Normal, false, "联机时房主监听的端口"),
        def!("LinkCustomPeer", json!(""), Normal, false, "自定义联机节点（逗号分隔）"),
        def!("LinkLatencyMode", json!(0), Normal, false, "联机连接模式（0 优先直连 / 1 优先低延迟）"),
        def!("LinkEasyTierPath", json!(""), Normal, false, "联机模块目录（留空则自动查找）"),
        def!("LinkModuleUrl", json!(""), Normal, false, "联机模块下载地址（zip，留空则不自动下载）"),
        def!(
            "ToolDownloadCert",
            json!(false),
            Normal,
            false,
            "正版登录时验证 SSL 证书（默认关闭，规避国内网络环境问题）"
        ),
        // ---- 多游戏目录（PCL 的 LaunchFolders / LaunchFolderSelect）----
        def!(
            "LaunchFolders",
            json!([]),
            User,
            false,
            "额外的 .minecraft 目录列表"
        ),
        def!(
            "LaunchFolderSelect",
            json!(""),
            User,
            false,
            "当前选中的 .minecraft 目录"
        ),
        def!(
            "ToolDownloadVersion",
            json!(1),
            Normal,
            false,
            "版本列表源（0 镜像优先 / 1 官方优先 / 2 仅官方）"
        ),
    ]
});

fn def_map() -> &'static HashMap<&'static str, usize> {
    static MAP: Lazy<HashMap<&'static str, usize>> =
        Lazy::new(|| DEFS.iter().enumerate().map(|(i, d)| (d.key, i)).collect());
    &MAP
}

/// 设置项的默认值。
pub fn default_value(key: &str) -> Value {
    def_map()
        .get(key)
        .map(|&i| (DEFS[i].default)())
        .unwrap_or(Value::Null)
}

/// 设置项定义。
pub fn definition(key: &str) -> Option<&'static SettingDef> {
    def_map().get(key).map(|&i| &DEFS[i])
}

/// 全局设置容器。
pub struct Settings {
    values: RwLock<HashMap<String, Value>>,
    path: PathBuf,
}

impl Settings {
    /// 从配置目录加载。
    pub fn load(appdata: &Path) -> Result<Settings> {
        let path = appdata.join("settings.json");
        let mut map: HashMap<String, Value> = HashMap::new();

        if path.exists() {
            match std::fs::read_to_string(&path) {
                Ok(text) => match serde_json::from_str::<HashMap<String, Value>>(&text) {
                    Ok(parsed) => map = parsed,
                    Err(e) => log::warn!("设置文件解析失败，将使用默认值：{e}"),
                },
                Err(e) => log::warn!("读取设置文件失败：{e}"),
            }
        }

        Ok(Settings {
            values: RwLock::new(map),
            path,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 写回磁盘。
    pub fn save(&self) -> Result<()> {
        let values = self.values.read().unwrap();
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(&*values)?;
        // 先写临时文件再改名，避免写到一半崩溃损坏配置。
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }

    fn get_raw(&self, key: &str) -> Value {
        let values = self.values.read().unwrap();
        values
            .get(key)
            .cloned()
            .unwrap_or_else(|| default_value(key))
    }

    pub fn get(&self, key: &str) -> Value {
        self.get_raw(key)
    }

    pub fn get_string(&self, key: &str) -> String {
        match self.get_raw(key) {
            Value::String(s) => s,
            Value::Null => String::new(),
            other => other.to_string(),
        }
    }

    pub fn get_bool(&self, key: &str) -> bool {
        match self.get_raw(key) {
            Value::Bool(b) => b,
            Value::Number(n) => n.as_i64().map(|v| v != 0).unwrap_or(false),
            Value::String(s) => s == "true" || s == "1",
            _ => false,
        }
    }

    pub fn get_i64(&self, key: &str) -> i64 {
        match self.get_raw(key) {
            Value::Number(n) => n.as_i64().unwrap_or(0),
            Value::Bool(b) => i64::from(b),
            Value::String(s) => s.parse().unwrap_or(0),
            _ => 0,
        }
    }

    pub fn get_f64(&self, key: &str) -> f64 {
        match self.get_raw(key) {
            Value::Number(n) => n.as_f64().unwrap_or(0.0),
            Value::String(s) => s.parse().unwrap_or(0.0),
            _ => 0.0,
        }
    }

    pub fn set(&self, key: &str, value: impl Into<Value>) {
        let mut values = self.values.write().unwrap();
        values.insert(key.to_string(), value.into());
    }

    /// 设置为定义里的默认值。
    pub fn reset(&self, key: &str) {
        let mut values = self.values.write().unwrap();
        values.remove(key);
    }

    /// 清空全部设置。
    pub fn reset_all(&self) {
        self.values.write().unwrap().clear();
    }

    /// 导出为 JSON（用于"导出配置"功能）。
    pub fn export(&self) -> Value {
        let values = self.values.read().unwrap();
        serde_json::to_value(&*values).unwrap_or(Value::Null)
    }

    /// 从 JSON 导入。
    pub fn import(&self, value: &Value) -> Result<()> {
        let parsed: HashMap<String, Value> = serde_json::from_value(value.clone())?;
        let mut values = self.values.write().unwrap();
        values.extend(parsed);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// 实例级设置
// ---------------------------------------------------------------------------

/// 某个实例独立的设置（内存、Java、备注等），存 `实例目录/bcl-settings.json`。
#[derive(Debug, Clone, Default)]
pub struct InstanceSettings {
    values: HashMap<String, Value>,
}

impl InstanceSettings {
    pub fn load(version_dir: &Path) -> InstanceSettings {
        let path = version_dir.join("bcl-settings.json");
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Ok(map) = serde_json::from_str::<HashMap<String, Value>>(&text) {
                return InstanceSettings { values: map };
            }
        }
        InstanceSettings::default()
    }

    pub fn save(&self, version_dir: &Path) -> Result<()> {
        std::fs::create_dir_all(version_dir)?;
        let text = serde_json::to_string_pretty(&self.values)?;
        // 原子写：写到一半崩溃/断电时，旧文件仍然完好。
        // 直接 fs::write 会把文件截断成半截 JSON，下次加载解析失败 →
        // 该版本的所有设置（内存、隔离、Java）静默回退默认值。
        crate::util::write_atomic(&version_dir.join("bcl-settings.json"), text)
    }

    /// 该实例是否显式保存过某个键（用于区分"未设置"与"设为了默认值"）。
    pub fn has(&self, key: &str) -> bool {
        self.values.contains_key(key)
    }

    pub fn get_i64(&self, key: &str, fallback: i64) -> i64 {
        self.values
            .get(key)
            .and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
            .unwrap_or(fallback)
    }

    pub fn get_string(&self, key: &str) -> String {
        self.values
            .get(key)
            .map(|v| match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            })
            .unwrap_or_default()
    }

    pub fn get_bool(&self, key: &str, fallback: bool) -> bool {
        self.values
            .get(key)
            .and_then(|v| v.as_bool())
            .unwrap_or(fallback)
    }

    pub fn set(&mut self, key: &str, value: impl Into<Value>) {
        self.values.insert(key.to_string(), value.into());
    }

    /// 删掉一个键（恢复为"跟随全局"）。
    pub fn remove(&mut self, key: &str) {
        self.values.remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_available_without_file() {
        assert_eq!(default_value("WindowWidth"), json!(1000));
        assert_eq!(default_value("UiThemeColor"), json!("blue"));
        assert_eq!(default_value("不存在的键"), Value::Null);
    }

    #[test]
    fn set_and_get_roundtrip() {
        let dir = std::env::temp_dir().join("bcl-settings-test");
        let _ = std::fs::create_dir_all(&dir);
        let s = Settings::load(&dir).unwrap();
        s.set("WindowWidth", json!(1234));
        assert_eq!(s.get_i64("WindowWidth"), 1234);
        assert!(!s.get_bool("UiDarkMode"));
        s.set("UiDarkMode", json!(true));
        assert!(s.get_bool("UiDarkMode"));
        s.reset("WindowWidth");
        assert_eq!(s.get_i64("WindowWidth"), 1000);
    }

    #[test]
    fn every_def_has_unique_key() {
        let mut seen = std::collections::HashSet::new();
        for d in DEFS.iter() {
            assert!(seen.insert(d.key), "重复的设置键：{}", d.key);
        }
    }

    #[test]
    fn instance_settings_save_is_atomic_and_round_trips() {
        let dir = std::env::temp_dir().join(format!("bcl-instset-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = InstanceSettings::default();
        s.set("VersionRam", 4096i64);
        s.set("VersionArgumentIndieV2", true);
        s.save(&dir).unwrap();

        // 文件内容必须是完整 JSON（原子写留下的临时文件不能存在）
        let text = std::fs::read_to_string(dir.join("bcl-settings.json")).unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["VersionRam"], 4096);
        let leftovers: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .filter(|n| n.contains("bcltmp"))
            .collect();
        assert!(leftovers.is_empty(), "不应残留临时文件：{leftovers:?}");

        let back = InstanceSettings::load(&dir);
        assert_eq!(back.get_i64("VersionRam", 0), 4096);
        assert!(back.get_bool("VersionArgumentIndieV2", false));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupted_instance_settings_fall_back_to_default() {
        let dir = std::env::temp_dir().join(format!("bcl-instbad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // 模拟"写到一半"的半截 JSON
        std::fs::write(dir.join("bcl-settings.json"), "{\"VersionRam\": 40").unwrap();
        let s = InstanceSettings::load(&dir);
        assert_eq!(s.get_i64("VersionRam", 1234), 1234, "坏文件应当回退默认值");
        assert!(!s.has("VersionRam"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
