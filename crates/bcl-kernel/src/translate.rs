//! 资源译名 —— 对应 PCL 的 `ToolDownloadTranslateV2`（文件名用译名）与
//! Mod 管理页的「译名优先」显示。
//!
//! PCL 查 MC 百科 / MCIM 的译名表。BCL 的运行环境里 MCIM
//! (`api.mcim.mcnext.net`) 解析到代理 fake-IP、实际不可达，所以这里做成**离线优先**：
//!
//! 1. 用户覆盖：`<appdata>/translate.json`（`{"sodium": "钠"}`），可自由扩充；
//! 2. 内置词表：常见 Mod / 光影 / 资源包的中文名（随二进制分发，无需联网）；
//! 3. 可选远程：用户在设置里填了译名源 URL 才去拉，拉不到就静默跳过。
//!
//! 所有查询都做归一化（小写、去扩展名、去版本号后缀），因此
//! `sodium-fabric-0.5.8.jar`、`Sodium`、`sodium` 都能命中同一条。

use once_cell::sync::Lazy;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

/// 内置译名表（key 必须小写）。
///
/// 只收录名字稳定、社区译名统一的条目；用户可用 `translate.json` 覆盖或补充。
pub const BUILTIN: &[(&str, &str)] = &[
    // 性能 / 优化
    ("sodium", "钠"),
    ("lithium", "锂"),
    ("phosphor", "磷"),
    ("iris", "鸢尾花"),
    ("optifine", "高清修复"),
    ("optifabric", "OptiFabric"),
    ("starlight", "星光"),
    ("ferritecore", "铁氧体内核"),
    ("krypton", "氪"),
    ("c2me", "C2ME"),
    ("memoryleakfix", "内存泄漏修复"),
    ("modernfix", "现代修复"),
    ("embeddium", "Embeddium"),
    ("rubidium", "铷"),
    ("oculus", "眼"),
    // 通用 / 前置
    ("fabric-api", "Fabric API"),
    ("fabric api", "Fabric API"),
    ("cloth-config", "Cloth Config"),
    ("architectury-api", "Architectury API"),
    ("geckolib", "GeckoLib"),
    ("patchouli", "帕秋莉手册"),
    ("balm", "Balm"),
    ("bookshelf", "书架"),
    ("configured", "Configured"),
    ("modmenu", "模组菜单"),
    ("yet-another-config-lib", "YACL"),
    // 内容类
    ("jei", "物品管理器"),
    ("rei", "REI 物品管理器"),
    ("emi", "EMI"),
    ("create", "机械动力"),
    ("botania", "植物魔法"),
    ("ae2", "应用能源2"),
    ("appliedenergistics2", "应用能源2"),
    ("twilightforest", "暮色森林"),
    ("tconstruct", "匠魂"),
    ("thermal-expansion", "热力膨胀"),
    ("mekanism", "通用机械"),
    ("immersiveengineering", "沉浸工程"),
    ("forestry", "林业"),
    ("ic2", "工业时代2"),
    ("railcraft", "铁路"),
    ("extrautils2", "实用设备2"),
    ("projecte", "等价交换"),
    ("ars-nouveau", "新生魔艺"),
    ("farmers-delight", "农夫乐事"),
    ("terrablender", "TerraBlender"),
    ("byg", "BYG"),
    ("oh-the-biomes-youll-go", "你将去的生物群系"),
    // 界面 / 信息
    ("xaeros-minimap", "Xaero 小地图"),
    ("xaeros-world-map", "Xaero 世界地图"),
    ("journeymap", "旅行地图"),
    ("wthit", "WTHIT"),
    ("jade", "Jade"),
    ("appleskin", "苹果皮"),
    ("inventory-profiles-next", "物品栏配置"),
    ("controlling", "Controlling"),
    ("mouse-tweaks", "鼠标微调"),
    // 光影 / 资源包
    ("complementary", "Complementary 光影"),
    ("bsl", "BSL 光影"),
    ("seus", "SEUS 光影"),
    ("kappa", "Kappa 光影"),
    ("sildurs", "Sildur 光影"),
    ("faithful", "Faithful 材质"),
    ("stay-true", "Stay True 材质"),
    ("fresh-animations", "Fresh Animations"),
    ("sodiumtranslations", "钠 汉化包"),
    ("reshaded", "ReShaded"),
];

fn builtin_map() -> &'static HashMap<&'static str, &'static str> {
    static MAP: Lazy<HashMap<&'static str, &'static str>> =
        Lazy::new(|| BUILTIN.iter().copied().collect());
    &MAP
}

/// 用户覆盖表缓存（按 appdata 里的 translate.json）。
static USER_CACHE: Lazy<Mutex<Option<HashMap<String, String>>>> = Lazy::new(|| Mutex::new(None));

/// 用户覆盖文件路径。
pub fn user_file() -> PathBuf {
    crate::paths::PATHS.appdata.join("translate.json")
}

/// 清掉用户覆盖缓存（编辑 translate.json 后调用）。
pub fn invalidate() {
    *USER_CACHE.lock().unwrap() = None;
}

fn user_map() -> std::sync::MutexGuard<'static, Option<HashMap<String, String>>> {
    let mut guard = USER_CACHE.lock().unwrap();
    if guard.is_none() {
        let map = std::fs::read_to_string(user_file())
            .ok()
            .and_then(|t| serde_json::from_str::<HashMap<String, String>>(&t).ok())
            .unwrap_or_default();
        *guard = Some(map);
    }
    guard
}

/// 把文件名归一化成可查表的 key：小写、去扩展名、空格转连字符。
///
/// `Sodium.jar` → `sodium`；`sodium-fabric-0.5.8.jar` → `sodium-fabric-0-5-8`。
pub fn normalize(name: &str) -> String {
    let base = name
        .rsplit('/')
        .next()
        .unwrap_or(name)
        .trim()
        .to_lowercase();
    let base = base
        .trim_end_matches(".jar")
        .trim_end_matches(".zip")
        .trim_end_matches(".disabled");
    base.split(['-', '_', ' ', '.'])
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// 生成按优先级排列的候选 key（长→短）。
///
/// 版本号通常跟在名字后面，所以逐段回退即可命中：
/// `sodium-fabric-0-5-8` → `sodium-fabric` → `sodium`。
/// 同时补上「末段去掉数字」的变体，照顾 `appliedenergistics2` 这类名字。
fn candidates(name: &str) -> Vec<String> {
    let full = normalize(name);
    if full.is_empty() {
        return Vec::new();
    }
    let mut out = vec![full.clone()];
    // 末段去数字变体
    let strip_tail_digits = |s: &str| -> Option<String> {
        let (head, tail) = s.rsplit_once('-')?;
        let cleaned = tail.trim_end_matches(|c: char| c.is_ascii_digit());
        if cleaned.is_empty() || cleaned == tail {
            None
        } else {
            Some(format!("{head}-{cleaned}"))
        }
    };
    if let Some(v) = strip_tail_digits(&full) {
        out.push(v);
    }
    let mut cur = full.clone();
    while let Some(i) = cur.rfind('-') {
        cur.truncate(i);
        if cur.is_empty() {
            break;
        }
        out.push(cur.clone());
        if let Some(v) = strip_tail_digits(&cur) {
            out.push(v);
        }
    }
    out.dedup();
    out
}

/// 查译名：用户覆盖 → 内置词表。
pub fn lookup(name: &str) -> Option<String> {
    let keys = candidates(name);
    if keys.is_empty() {
        return None;
    }
    let guard = user_map();
    if let Some(map) = guard.as_ref() {
        for k in &keys {
            if let Some(v) = map.get(k) {
                return Some(v.clone());
            }
        }
        if let Some(v) = map.get(name) {
            return Some(v.clone());
        }
    }
    for k in &keys {
        if let Some(v) = builtin_map().get(k.as_str()) {
            return Some((*v).to_string());
        }
    }
    None
}

/// 可选远程译名源（设置里填了 URL 才用）。
///
/// 返回拉到的映射表；网络不可用时返回 `Err`，调用方应静默跳过。
pub async fn fetch_remote(
    client: &crate::http::HttpClient,
    url: &str,
    cancel: &crate::loader::CancelToken,
) -> anyhow::Result<HashMap<String, String>> {
    let text = client.get_text(&[url.to_string()], cancel).await?;
    let map: HashMap<String, String> =
        serde_json::from_str(&text).map_err(|e| anyhow::anyhow!("译名源格式错误：{e}"))?;
    if map.is_empty() {
        anyhow::bail!("译名源为空");
    }
    Ok(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 本模块的测试共用全局 USER_CACHE，必须串行，否则互相污染。
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn with_clean_cache<F: FnOnce()>(f: F) {
        let _g = LOCK.lock().unwrap();
        *USER_CACHE.lock().unwrap() = Some(HashMap::new());
        f();
        *USER_CACHE.lock().unwrap() = None;
    }

    #[test]
    fn normalizes_filenames() {
        assert_eq!(normalize("Sodium"), "sodium");
        assert_eq!(normalize("SodiumTranslations.zip"), "sodiumtranslations");
        assert_eq!(normalize("sodium-fabric-0.5.8.jar"), "sodium-fabric-0-5-8");
        assert_eq!(
            normalize("fabric-api-0.92.2+1.20.1.jar"),
            "fabric-api-0-92-2+1-20-1"
        );
    }

    #[test]
    fn looks_up_builtin_names() {
        with_clean_cache(|| {
            assert_eq!(lookup("sodium").unwrap(), "钠");
            assert_eq!(lookup("sodium-fabric-0.5.8.jar").unwrap(), "钠");
            assert_eq!(lookup("Sodium.jar").unwrap(), "钠");
            assert_eq!(lookup("jei").unwrap(), "物品管理器");
            assert_eq!(lookup("SodiumTranslations.zip").unwrap(), "钠 汉化包");
            assert_eq!(lookup("appliedenergistics2").unwrap(), "应用能源2");
        });
    }

    #[test]
    fn unknown_names_return_none() {
        with_clean_cache(|| {
            assert!(lookup("totally-unknown-mod-xyz").is_none());
            assert!(lookup("").is_none());
        });
    }

    #[test]
    fn long_prefix_wins() {
        with_clean_cache(|| {
            assert_eq!(lookup("fabric-api").unwrap(), "Fabric API");
            assert!(lookup("thermal-expansion").is_some());
        });
    }

    #[test]
    fn user_override_beats_builtin() {
        let _g = LOCK.lock().unwrap();
        *USER_CACHE.lock().unwrap() = Some(
            [
                ("sodium".to_string(), "我的钠".to_string()),
                ("my-own-mod".to_string(), "自制模组".to_string()),
            ]
            .into_iter()
            .collect(),
        );
        assert_eq!(lookup("sodium").unwrap(), "我的钠");
        assert_eq!(lookup("my-own-mod-1.0.jar").unwrap(), "自制模组");
        // 未覆盖的仍然走内置
        assert_eq!(lookup("jei").unwrap(), "物品管理器");
        *USER_CACHE.lock().unwrap() = None;
    }
}
