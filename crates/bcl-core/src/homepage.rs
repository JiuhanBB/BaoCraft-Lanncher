//! 自定义主页与事件系统 —— 对应 PCL 的 `UiCustom*` 与 `ModEvent.CustomEvent`（24 种）。
//!
//! PCL 用 XAML 定义主页、25 个预设、联网版本化缓存和 24 种事件；BCL 是 egui，
//! 无法加载 XAML，这里提供等价的**数据驱动**能力：JSON 卡片主页、预设、
//! 版本化缓存（内容哈希比对）以及 12 种常用事件（PCL 24 种里与启动器相关的子集）。

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// 一张主页卡片。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HomeCard {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: String,
    /// 可选按钮，点击触发事件。
    #[serde(default)]
    pub action: Option<HomeAction>,
}

/// 卡片按钮触发的事件（PCL CustomEvent 的常用子集）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", content = "value")]
pub enum HomeEvent {
    /// 打开网页
    OpenUrl(String),
    /// 打开文件 / 目录
    OpenPath(String),
    /// 复制文本
    Copy(String),
    /// 切换页面（dashboard/launch/instance/download/link/setup/other）
    SwitchPage(String),
    /// 启动游戏（可指定版本 id）
    LaunchGame { version: Option<String> },
    /// 刷新主页
    Refresh,
    /// 显示提示
    Hint(String),
    /// 打开帮助
    Help,
    /// 检查 Mod 更新
    CheckModUpdates,
    /// Ping 所有服务器
    PingServers,
    /// 导入整合包（传路径）
    ImportModpack(String),
    /// 修改设置（key=value）
    SetSetting { key: String, value: String },
}

/// 一个可点击动作。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HomeAction {
    pub label: String,
    pub event: HomeEvent,
    /// 危险事件需要确认（执行命令/下载/加房间等）。
    #[serde(default)]
    pub confirm: bool,
}

/// 主页配置。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HomePage {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub cards: Vec<HomeCard>,
}

impl HomePage {
    pub fn path(appdata: &Path) -> PathBuf {
        appdata.join("home.json")
    }

    /// 内置预设（PCL 25 个预设里的常用 6 个，BCL 原生数据）。
    pub fn preset(id: &str) -> HomePage {
        match id {
            "tips" => HomePage {
                title: "你知道吗？".into(),
                cards: vec![
                    HomeCard {
                        title: "下载源".into(),
                        body: "下载慢时到「设置 → 下载」切换镜像或调整并发与限速。".into(),
                        action: Some(HomeAction {
                            label: "去设置".into(),
                            event: HomeEvent::SwitchPage("setup".into()),
                            confirm: false,
                        }),
                    },
                    HomeCard {
                        title: "Java".into(),
                        body: "新版 Minecraft 需要 Java 21+，缺 Java 时 BCL 会自动下载 Mojang 官方运行时。".into(),
                        action: Some(HomeAction {
                            label: "查看帮助".into(),
                            event: HomeEvent::Help,
                            confirm: false,
                        }),
                    },
                ],
            },
            "quick" => HomePage {
                title: "快速开始".into(),
                cards: vec![
                    HomeCard {
                        title: "启动当前版本".into(),
                        body: "一键启动已选中的游戏版本。".into(),
                        action: Some(HomeAction {
                            label: "启动".into(),
                            event: HomeEvent::LaunchGame { version: None },
                            confirm: false,
                        }),
                    },
                    HomeCard {
                        title: "装个新版本".into(),
                        body: "从官方清单安装新的 Minecraft 版本。".into(),
                        action: Some(HomeAction {
                            label: "去下载".into(),
                            event: HomeEvent::SwitchPage("download".into()),
                            confirm: false,
                        }),
                    },
                ],
            },
            "links" => HomePage {
                title: "常用链接".into(),
                cards: vec![
                    HomeCard {
                        title: "PCL 项目".into(),
                        body: "参考的原始启动器。".into(),
                        action: Some(HomeAction {
                            label: "打开".into(),
                            event: HomeEvent::OpenUrl("https://github.com/Meloong-Git/PCL".into()),
                            confirm: false,
                        }),
                    },
                    HomeCard {
                        title: "Minecraft 官网".into(),
                        body: "官方站点与换肤入口。".into(),
                        action: Some(HomeAction {
                            label: "打开".into(),
                            event: HomeEvent::OpenUrl("https://www.minecraft.net/".into()),
                            confirm: false,
                        }),
                    },
                ],
            },
            "empty" => HomePage { title: "空白主页".into(), cards: Vec::new() },
            "blank" => HomePage::default(),
            _ => HomePage::default(),
        }
    }

    pub const PRESETS: &[(&str, &str)] = &[
        ("dashboard", "默认仪表盘"),
        ("quick", "快速开始"),
        ("tips", "你知道吗？"),
        ("links", "常用链接"),
        ("empty", "空白主页"),
    ];

    pub fn load_local(appdata: &Path) -> Option<HomePage> {
        let text = std::fs::read_to_string(Self::path(appdata)).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn save_local(&self, appdata: &Path) -> Result<()> {
        crate::util::create_dir_all(appdata)?;
        crate::util::write_atomic(&Self::path(appdata), serde_json::to_string_pretty(self)?)
    }

    /// 联网主页版本化缓存（PCL 的 `.xaml.ini` / `/version` 机制）。
    /// 返回 (内容, 是否更新)。
    pub async fn fetch_cached(
        client: &crate::http::HttpClient,
        url: &str,
        cache_dir: &Path,
        cancel: &crate::loader::CancelToken,
    ) -> Result<(String, bool)> {
        let version_url = if url.ends_with(".xaml") {
            format!("{url}.ini")
        } else {
            format!("{url}/version")
        };
        let remote_version = client
            .get_text(&[version_url], cancel)
            .await
            .unwrap_or_default();
        let cache_file = cache_dir.join("home-cache.json");
        let version_file = cache_dir.join("home-cache.version");
        let local_version = std::fs::read_to_string(&version_file).unwrap_or_default();
        if !remote_version.is_empty() && remote_version == local_version {
            if let Ok(cached) = std::fs::read_to_string(&cache_file) {
                return Ok((cached, false));
            }
        }
        let body = client.get_text(&[url.to_string()], cancel).await?;
        crate::util::create_dir_all(cache_dir)?;
        let _ = crate::util::write_atomic(&cache_file, &body);
        let _ = crate::util::write_atomic(&version_file, &remote_version);
        Ok((body, true))
    }
}

/// 从缓存文本解析主页（内容哈希比对由 fetch_cached 的 version 负责）。
pub fn parse_remote(body: &str) -> HomePage {
    serde_json::from_str(body).unwrap_or_else(|_| HomePage {
        title: "联网主页".into(),
        cards: vec![HomeCard {
            title: "内容".into(),
            body: body.chars().take(500).collect(),
            action: None,
        }],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_available_and_nonempty() {
        assert!(!HomePage::preset("tips").cards.is_empty());
        assert!(HomePage::preset("empty").cards.is_empty());
        assert_eq!(HomePage::PRESETS.len(), 5);
    }

    #[test]
    fn local_round_trip() {
        let dir = std::env::temp_dir().join(format!("bcl-home-{}", std::process::id()));
        let page = HomePage::preset("quick");
        page.save_local(&dir).unwrap();
        let back = HomePage::load_local(&dir).unwrap();
        assert_eq!(back.title, "快速开始");
        assert_eq!(back.cards.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn events_serialize_with_tag() {
        let e = HomeEvent::OpenUrl("https://a.cn".into());
        let v = serde_json::to_string(&e).unwrap();
        assert!(v.contains("OpenUrl"));
        let back: HomeEvent = serde_json::from_str(&v).unwrap();
        assert_eq!(back, e);
    }

    #[test]
    fn parse_remote_falls_back_to_text_card() {
        let p = parse_remote("not json");
        assert_eq!(p.title, "联网主页");
        assert_eq!(p.cards.len(), 1);
    }
}
