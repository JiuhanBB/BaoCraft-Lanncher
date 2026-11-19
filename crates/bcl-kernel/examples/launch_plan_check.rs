//! 用真实 Mojang 版本 JSON 构建启动计划，检查参数完整性与占位符。
use bcl_kernel::http::HttpClient;
use bcl_kernel::launch::{build_plan, LaunchParams};
use bcl_kernel::loader::CancelToken;
use std::path::PathBuf;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let game = PathBuf::from("/tmp/bcl-plan-check");
    let _ = std::fs::remove_dir_all(&game);
    std::env::set_var("BCL_GAME_DIR", &game);

    let client = HttpClient::new(Default::default(), 25, 2, None)?;
    let cancel = CancelToken::new();
    let manifest = client
        .get_text(
            &["https://launchermeta.mojang.com/mc/game/version_manifest_v2.json".into()],
            &cancel,
        )
        .await?;
    let v: serde_json::Value = serde_json::from_str(&manifest)?;

    let mut bad = 0;
    for want in ["1.20.1", "1.6.4"] {
        let Some(url) = v["versions"]
            .as_array()
            .and_then(|a| a.iter().find(|e| e["id"] == want))
            .and_then(|e| e["url"].as_str())
            .map(str::to_string)
        else {
            println!("{want}: 清单里没有");
            continue;
        };
        let text = client.get_text(&[url], &cancel).await?;
        let json: bcl_kernel::meta::VersionJson = serde_json::from_str(&text)?;

        // 造一个「已安装」的实例（只为让 classpath 非空）
        let dir = game.join("versions").join(want);
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join(format!("{want}.jar")), b"fake")?;
        let inst = bcl_kernel::instance::Instance::new(want, &dir);

        let params = LaunchParams {
            ram_mb: 2048,
            window_width: 1280,
            window_height: 720,
            server: Some("mc.example.com:25565".into()),
            ..Default::default()
        };
        let plan = build_plan(
            &inst,
            &json,
            &PathBuf::from("/usr/bin/java"),
            &bcl_kernel::auth::offline("Steve"),
            &params,
        )?;

        let leftovers: Vec<&String> = plan.args.iter().filter(|a| a.contains("${")).collect();
        println!(
            "{want}: 参数 {} 个，主类 {}，残留占位符 {} 个",
            plan.args.len(),
            plan.main_class,
            leftovers.len()
        );
        if !leftovers.is_empty() {
            bad += 1;
            println!("  残留：{leftovers:?}");
        }
        // 基本断言
        assert!(plan.args.iter().any(|a| a == "-cp"));
        assert!(plan.args.iter().any(|a| a == "--username"));
        assert!(plan.args.iter().any(|a| a == "Steve"));
        let has_quick = plan.args.iter().any(|a| a == "--quickPlayMultiplayer");
        let has_server = plan.args.iter().any(|a| a == "--server");
        println!(
            "  进服方式：{}",
            if has_quick {
                "--quickPlayMultiplayer"
            } else if has_server {
                "--server/--port"
            } else {
                "无"
            }
        );
        println!(
            "  窗口：--width {} --height {}",
            plan.args
                .iter()
                .position(|a| a == "--width")
                .and_then(|i| plan.args.get(i + 1))
                .cloned()
                .unwrap_or_default(),
            plan.args
                .iter()
                .position(|a| a == "--height")
                .and_then(|i| plan.args.get(i + 1))
                .cloned()
                .unwrap_or_default(),
        );
    }
    println!(
        "{}",
        if bad == 0 {
            "✓ 真实版本 JSON 下无残留占位符"
        } else {
            "✗ 存在未替换的占位符"
        }
    );
    Ok(())
}
