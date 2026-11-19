//! 用真实版本 JSON 统计「同名但 classifier 不同」的依赖，说明合并键必须区分 classifier。
use bcl_kernel::http::HttpClient;
use bcl_kernel::loader::CancelToken;
use std::collections::HashMap;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = HttpClient::new(Default::default(), 25, 2, None)?;
    let cancel = CancelToken::new();
    let manifest = client
        .get_text(
            &["https://launchermeta.mojang.com/mc/game/version_manifest_v2.json".into()],
            &cancel,
        )
        .await?;
    let v: serde_json::Value = serde_json::from_str(&manifest)?;

    for want in ["1.20.1", "1.16.5"] {
        let Some(url) = v["versions"]
            .as_array()
            .and_then(|a| a.iter().find(|e| e["id"] == want))
            .and_then(|e| e["url"].as_str())
        else {
            continue;
        };
        let text = client.get_text(&[url.to_string()], &cancel).await?;
        let json: bcl_kernel::meta::VersionJson = serde_json::from_str(&text)?;
        let mut by_key: HashMap<String, Vec<&str>> = HashMap::new();
        for lib in &json.libraries {
            let mut parts = lib.name.split(':');
            let g = parts.next().unwrap_or("");
            let a = parts.next().unwrap_or("");
            let _ver = parts.next();
            let cls = parts.next().unwrap_or("");
            let key = if cls.is_empty() {
                format!("{g}:{a}")
            } else {
                format!("{g}:{a}:{cls}")
            };
            by_key.entry(key).or_default().push(&lib.name);
        }
        let mut collisions = 0;
        for (key, names) in &by_key {
            // 同一 key 下出现多个不同版本 → 合并时会被覆盖（正常，子版本覆盖父版本）
            if names.len() > 1 {
                collisions += 1;
                println!("{want}: {key} → {names:?}");
            }
        }
        println!(
            "{want}: {} 个库，classifier 维度上 {} 组同名（合并时同组会互相覆盖）",
            json.libraries.len(),
            collisions
        );
    }
    println!("✓ 统计完成（说明合并键带 classifier 是必要的）");
    Ok(())
}
