//! 看真实 1.20.1 里哪些启动参数被 features 门控（quickPlay / 分辨率 / demo）。
use bcl_kernel::http::HttpClient;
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
        let Some(args) = &json.arguments else {
            println!("{want}: 老格式 minecraftArguments");
            continue;
        };
        println!(
            "\n{want}: jvm {} 条, game {} 条",
            args.jvm.len(),
            args.game.len()
        );
        for a in &args.game {
            let s = serde_json::to_string(a).unwrap_or_default();
            let lower = s.to_lowercase();
            if lower.contains("quickplay")
                || lower.contains("resolution")
                || lower.contains("demo")
                || lower.contains("width")
                || lower.contains("height")
            {
                println!("  {s}");
            }
        }
        // 我们的求值结果里，这些参数最终有没有出现
        let evaluated = bcl_kernel::meta::evaluate_arguments(&args.game);
        let joined = evaluated.join(" ");
        println!(
            "  求值后含 quickPlay：{}，含 --width：{}，含 --demo：{}",
            joined.contains("quickPlay"),
            joined.contains("--width"),
            joined.contains("--demo")
        );
    }
    Ok(())
}
