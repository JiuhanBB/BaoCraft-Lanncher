//! 帮助系统 —— 对应 PCL 的 `PageOtherHelp` / `HelpEntry` / `ModBase.Search`。
//!
//! PCL 的帮助来自内置 zip + 用户 `PCL\Help\*.json`，按分类生成可折叠卡片，
//! 「指南」分类置顶，支持加权模糊搜索和 `.helpignore` 正则忽略。
//! BCL 用纯 Rust 实现等价能力：内置条目 + 用户 JSON 扩展 + 分类 + 加权搜索。

use crate::util;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// 一条帮助条目（PCL `HelpEntry`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HelpEntry {
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub categories: Vec<String>,
    /// 正文（纯文本 / 简易 Markdown）。
    #[serde(default)]
    pub content: String,
    /// 是否只在正式版显示。
    #[serde(default = "default_true")]
    pub show_public: bool,
    /// 是否只在快照版显示。
    #[serde(default = "default_true")]
    pub show_snapshot: bool,
}

fn default_true() -> bool {
    true
}

impl HelpEntry {
    fn new(title: &str, desc: &str, cat: &str, content: &str, kw: &[&str]) -> Self {
        HelpEntry {
            title: title.into(),
            description: desc.into(),
            keywords: kw.iter().map(|s| s.to_string()).collect(),
            categories: vec![cat.into()],
            content: content.into(),
            show_public: true,
            show_snapshot: true,
        }
    }

    /// PCL `ModBase.Search` 式加权：标题权重最高，其次关键词、描述。
    pub fn match_score(&self, query: &str) -> f64 {
        if query.trim().is_empty() {
            return 1.0;
        }
        let q = query.trim();
        let mut best = util::similarity(&self.title, q) * 1.0;
        for kw in &self.keywords {
            best = best.max(util::similarity(kw, q) * 0.85);
        }
        best = best.max(util::similarity(&self.description, q) * 0.6);
        best.max(util::similarity(&self.content, q) * 0.35)
    }
}

/// 内置帮助条目（覆盖 BCL 实际功能，替代 PCL 的 zip 内置条目）。
pub fn builtin_entries() -> Vec<HelpEntry> {
    vec![
        HelpEntry::new(
            "微软登录需要配置 client_id",
            "为什么点了微软登录没反应 / 提示需要 client_id？",
            "账号",
            "正版登录走微软 OAuth，需要一个 Azure 应用的 client_id（PCL 内置了自己的，\
             BCL 不内置，避免盗用他人的应用身份）。\n\
             \n\
             步骤：\n\
             1. 打开 https://portal.azure.com →「应用注册」→ 新注册；\n\
             2. 受支持的账户类型选「任何组织目录中的账户和个人 Microsoft 账户」；\n\
             3. 平台选「移动和桌面应用」，重定向 URI 填 http://localhost；\n\
             4. 复制「应用程序(客户端) ID」，粘贴到「设置 → 启动 → 微软登录」。\n\
             \n\
             也可以用环境变量 BCL_MS_CLIENT_ID 指定，它的优先级更高。",
            &["微软", "登录", "client_id", "正版", "oauth", "账户"],
        ),
        HelpEntry::new(
            "下载页搜不到 CurseForge 的模组",
            "为什么只看到 Modrinth 结果 / 提示需要 API Key？",
            "下载",
            "CurseForge 的 API 要求每个应用自带 API Key，PCL 开源版也是让用户\
             自行申请（它没有内置）。BCL 同样不内置他人的凭据。\n\
             \n\
             步骤：\n\
             1. 打开 https://console.curseforge.com/ 注册并申请 API Key；\n\
             2. 粘贴到「设置 → 启动 → CurseForge 搜索」的输入框；\n\
             3. 也可以用环境变量 CURSEFORGE_API_KEY 指定，优先级更高。\n\
             \n\
             留空时只是跳过 CurseForge 结果，Modrinth 搜索与下载完全不受影响。",
            &["CurseForge", "API", "key", "搜索", "下载", "模组"],
        ),
        HelpEntry::new(
            "如何开始",
            "从零安装并启动第一个 Minecraft 版本",
            "指南",
            "1. 打开「下载 → 游戏版本」，选择正式版或快照版，点安装。\n\
             2. 等待下载完成（可在底部面板看进度与实时速度）。\n\
             3. 回到「启动」页，选好版本和玩家名，点「启动 Minecraft」。\n\
             4. 缺 Java 时启动器会拦下并自动下载 Mojang 官方运行时。",
            &["入门", "新手", "安装", "启动", "开始"],
        ),
        HelpEntry::new(
            "安装模组加载器",
            "给原版加装 Fabric / Quilt / Forge / NeoForge",
            "指南",
            "在「下载 → 模组加载器」里选一个已装好的原版版本作为父版本，\n\
             选加载器类型和版本，点安装。装完的版本会继承父版本的 jar。\n\
             之后可在「下载 → 社区资源」或「下载 → 模组」里装 Mod。",
            &["Fabric", "Forge", "Quilt", "NeoForge", "加载器", "模组"],
        ),
        HelpEntry::new(
            "Java 版本不匹配",
            "UnsupportedClassVersionError 的成因与解决",
            "故障排查",
            "日志里出现 `class file version 69.0` 表示游戏需要 Java 25，\n\
             而当前 Java 21 只认到 65.0。BCL 会在启动前读取版本 JSON 的\n\
             javaVersion 和 jar 内的 class 版本，取较高者校验，不满足时\n\
             直接拦下并弹出「自动下载 Java」。也可以到「设置 → 启动」手动指定。",
            &[
                "Java",
                "UnsupportedClassVersionError",
                "class file version",
                "崩溃",
            ],
        ),
        HelpEntry::new(
            "游戏崩溃了怎么办",
            "自动崩溃分析、日志与常见原因",
            "故障排查",
            "游戏异常退出时 BCL 会自动分析 crash-reports / latest.log，\n\
             按 9 类规则给出中文建议（内存不足、Java 版本、缺前置、Mixin、\n\
             显卡驱动等）。也可以把 .log / 崩溃报告直接拖进窗口分析，\n\
             或在启动页点「分析日志」。报告可复制或保存为文件。",
            &["崩溃", "crash", "日志", "分析", "闪退"],
        ),
        HelpEntry::new(
            "下载太慢或失败",
            "下载源、并发、限速与镜像",
            "下载",
            "「设置 → 下载」里可以：切换官方/镜像/自动源、单独设置版本列表源、\n\
             调整并发文件数与分片数、开启跨目录复用、设置全局限速。\n\
             镜像站常缺刚发布的版本，装不上时把版本列表源改成「仅官方」。\n\
             失败会自动换源重试，支持断点续传。",
            &["下载", "慢", "失败", "镜像", "限速", "BMCLAPI"],
        ),
        HelpEntry::new(
            "版本独立设置",
            "只对单个版本生效的选项",
            "版本管理",
            "「版本 → 概览 → 版本独立设置」里可设置内存、指定 Java、\n\
             Java 版本区间（如 [21.0, )）、额外 JVM/游戏参数、GC 策略、\n\
             启动前命令、窗口标题、自动进服、版本隔离。\n\
             版本命令会在全局命令之后执行，不会覆盖它。",
            &["版本", "独立", "隔离", "设置", "Java", "内存"],
        ),
        HelpEntry::new(
            "第三方登录",
            "统一通行证与 Authlib-Injector / LittleSkin",
            "账号",
            "「设置 → 启动 → 第三方登录」填认证服务器地址、账号密码，\n\
             点「登录并切换账号」。也可以把\n\
             `authlib-injector:yggdrasil-server:<URL>` 文本拖进窗口自动配置。\n\
             BCL 会按 validate → refresh → authenticate 顺序恢复登录态。",
            &[
                "登录",
                "LittleSkin",
                "外置登录",
                "统一通行证",
                "Nide8",
                "Authlib",
            ],
        ),
        HelpEntry::new(
            "服务器与联机",
            "添加服务器、查看状态、一键进服",
            "联机",
            "「服务器」页可添加 IP:端口，自动用 Server List Ping 查询在线人数、\n\
             延迟、版本与 MOTD。点「加入」会带上 --server 启动游戏。\n\
             注意目前不解析 DNS SRV 记录，某些域名需手填真实地址。",
            &["服务器", "联机", "ping", "MOTD", "Hypixel", "IP"],
        ),
        HelpEntry::new(
            "整合包导入导出",
            "四种格式导入与版本导出",
            "版本管理",
            "把 .zip / .mrpack 整合包拖进窗口即可导入，支持 CurseForge、\n\
             Modrinth、MultiMC 与通用压缩包；会自动装原版、加载器、Mod 与 overrides。\n\
             「版本 → 导出」可打包成 zip，「启动脚本」可导出 bat/sh。",
            &["整合包", "modpack", "导入", "导出", "CurseForge", "mrpack"],
        ),
        HelpEntry::new(
            "主题与个性化",
            "动态色板、深浅色、背景与功能隐藏",
            "界面",
            "「设置 → 界面」里可切换深浅色、6 组 Material You 种子色、\n\
             标题栏样式、功能隐藏。「设置 → 启动」里可设窗口模式、\n\
             启动器可见性、进程优先级。按 F12 可临时恢复被隐藏的页面。",
            &["主题", "深色", "颜色", "背景", "隐藏", "界面"],
        ),
    ]
}

/// 加载用户自定义帮助：`<appdata>/Help/*.json`，单个 JSON 或数组均可。
/// `.helpignore` 里的每行是大小写不敏感的标题子串，命中即忽略。
pub fn load_user_entries(root: &Path) -> Vec<HelpEntry> {
    let dir = root.join("Help");
    let mut ignore: Vec<String> = Vec::new();
    if let Ok(text) = std::fs::read_to_string(dir.join(".helpignore")) {
        ignore = text
            .lines()
            .map(|l| l.trim().to_lowercase())
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect();
    }
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return out;
    };
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let parsed: Result<Vec<HelpEntry>, _> = serde_json::from_str(&text)
            .or_else(|_| serde_json::from_str::<HelpEntry>(&text).map(|e| vec![e]));
        if let Ok(mut list) = parsed {
            list.retain(|h| !ignore.iter().any(|i| h.title.to_lowercase().contains(i)));
            out.extend(list);
        } else {
            log::warn!("跳过无法解析的帮助文件：{}", path.display());
        }
    }
    out
}

/// 全部帮助条目（内置 + 用户扩展），按构建类型过滤。
pub fn all_entries(root: &Path, is_public: bool) -> Vec<HelpEntry> {
    let mut out = builtin_entries();
    out.extend(load_user_entries(root));
    out.retain(|e| {
        if is_public {
            e.show_public
        } else {
            e.show_snapshot
        }
    });
    out
}

/// 分类列表，「指南」置顶（PCL 同款）。
pub fn categories(entries: &[HelpEntry]) -> Vec<String> {
    let mut cats: Vec<String> = Vec::new();
    for e in entries {
        for c in &e.categories {
            if !cats.contains(c) {
                cats.push(c.clone());
            }
        }
    }
    if let Some(i) = cats.iter().position(|c| c == "指南") {
        let guide = cats.remove(i);
        cats.insert(0, guide);
    }
    cats
}

/// 加权模糊搜索（PCL 阈值 0.08、最多 5 个模糊结果；
/// 完全匹配优先，其余按分数降序）。
pub fn search<'a>(
    entries: &'a [HelpEntry],
    query: &str,
    min: f64,
    max: usize,
) -> Vec<&'a HelpEntry> {
    if query.trim().is_empty() {
        return entries.iter().collect();
    }
    let mut scored: Vec<(f64, &HelpEntry)> = entries
        .iter()
        .map(|e| (e.match_score(query), e))
        .filter(|(s, _)| *s >= min)
        .collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    scored.into_iter().take(max).map(|(_, e)| e).collect()
}

/// 帮助文件目录（供「打开文件夹」按钮用）。
pub fn help_dir(root: &Path) -> PathBuf {
    root.join("Help")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_guide_is_first_category() {
        let cats = categories(&builtin_entries());
        assert_eq!(cats.first().map(String::as_str), Some("指南"));
        assert!(cats.contains(&"故障排查".to_string()));
    }

    #[test]
    fn weighted_search_finds_java_by_keyword() {
        let entries = builtin_entries();
        let hits = search(&entries, "UnsupportedClassVersionError", 0.08, 5);
        assert!(hits.iter().any(|e| e.title.contains("Java")));
    }

    #[test]
    fn fuzzy_search_handles_chinese() {
        let entries = builtin_entries();
        let hits = search(&entries, "下载太慢", 0.08, 5);
        assert!(!hits.is_empty());
        assert!(hits.iter().any(|e| e.title.contains("下载")));
    }

    #[test]
    fn empty_query_returns_all() {
        let entries = builtin_entries();
        // PCL 行为：空查询显示全部（分类卡片），不受 max 限制
        assert_eq!(search(&entries, "", 0.08, 5).len(), entries.len());
        assert_eq!(search(&entries, "  ", 0.08, 100).len(), entries.len());
    }

    #[test]
    fn title_outweighs_content() {
        let entry = HelpEntry::new("内存分配", "描述", "指南", "正文里提到 Java", &[]);
        assert!(entry.match_score("内存") > entry.match_score("Java"));
    }
}
