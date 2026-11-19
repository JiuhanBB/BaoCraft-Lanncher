//! 用真实 Mojang 索引验证 1.6.4（virtual）与 1.5.2（map_to_resources）的资源落盘模式。
use bcl_kernel::http::HttpClient;
use bcl_kernel::install::{asset_local_path, asset_mode, AssetMode};
use bcl_kernel::loader::CancelToken;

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

    for want in ["1.6.4", "1.5.2", "1.20.1"] {
        let url = v["versions"]
            .as_array()
            .and_then(|a| a.iter().find(|e| e["id"] == want))
            .and_then(|e| e["url"].as_str())
            .map(str::to_string);
        let Some(url) = url else {
            println!("{want}: 清单里没有");
            continue;
        };
        let text = client.get_text(&[url], &cancel).await?;
        let ver: serde_json::Value = serde_json::from_str(&text)?;
        let Some(index_url) = ver["assetIndex"]["url"].as_str() else {
            println!("{want}: 没有 assetIndex");
            continue;
        };
        let index = client.get_text(&[index_url.to_string()], &cancel).await?;
        let mode = asset_mode(&index);
        let sample = serde_json::from_str::<serde_json::Value>(&index)
            .ok()
            .and_then(|v| {
                v["objects"]
                    .as_object()
                    .and_then(|m| m.keys().find(|k| k.contains("lang")).cloned())
            })
            .unwrap_or_else(|| "minecraft/lang/zh_cn.json".into());
        let hash = "0123456789abcdef";
        let path = asset_local_path(mode, &sample, hash, std::path::Path::new("/实例目录"));
        println!(
            "{want}: 模式 {:?}，样例 {} → {}",
            mode,
            sample,
            path.display()
        );
        if want == "1.6.4" {
            assert_eq!(mode, AssetMode::Virtual, "1.6.4 应当是 virtual");
        }
        if want == "1.5.2" {
            assert_eq!(mode, AssetMode::Resources, "1.5.2 应当是 map_to_resources");
        }
        if want == "1.20.1" {
            assert_eq!(mode, AssetMode::Objects, "1.20.1 应当是普通 objects");
        }
    }
    println!("✓ 三种映射模式与真实 Mojang 数据一致");
    Ok(())
}
