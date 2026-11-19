//! 看真实版本 JSON 里 natives 是怎么声明的，并核对本机应选哪一条。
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
    println!(
        "本机平台：os={} arch={}",
        bcl_kernel::paths::os_name(),
        bcl_kernel::paths::os_arch()
    );
    for want in ["1.16.5", "1.20.1"] {
        let Some(url) = v["versions"]
            .as_array()
            .and_then(|a| a.iter().find(|e| e["id"] == want))
            .and_then(|e| e["url"].as_str())
        else {
            continue;
        };
        let text = client.get_text(&[url.to_string()], &cancel).await?;
        let json: bcl_kernel::meta::VersionJson = serde_json::from_str(&text)?;
        let with_natives: Vec<&bcl_kernel::meta::Library> = json
            .libraries
            .iter()
            .filter(|l| l.natives.is_some())
            .collect();
        println!(
            "\n{want}: {} 个库，其中带 natives 映射的 {} 个",
            json.libraries.len(),
            with_natives.len()
        );
        for lib in with_natives.iter().take(4) {
            println!(
                "  {} → 本机 classifier {:?}",
                lib.name,
                lib.natives_classifier()
            );
        }
        // 检查是否有 ${arch} 占位
        let arch_placeholders = json
            .libraries
            .iter()
            .filter(|l| {
                l.natives
                    .as_ref()
                    .map(|n| n.values().any(|v| v.contains("${arch}")))
                    .unwrap_or(false)
            })
            .count();
        println!("  含 ${{arch}} 占位的库：{arch_placeholders} 个");

        // 现代版本把 natives 作为普通库 + rules(os.arch) 声明，
        // 这里验证 rules 过滤后本机应保留哪些
        let allowed_natives: Vec<&str> = json
            .libraries
            .iter()
            .filter(|l| l.allowed() && l.name.contains("natives"))
            .map(|l| l.name.as_str())
            .collect();
        println!("  rules 过滤后的 natives 库：{} 个", allowed_natives.len());
        for n in allowed_natives.iter().take(6) {
            println!("    {n}");
        }
        // 关键断言：不能同时保留 x86_64 与 arm64 的 natives
        let has_arm = allowed_natives.iter().any(|n| n.contains("arm64"));
        let has_x86 = allowed_natives.iter().any(|n| n.contains("natives-linux"));
        println!("  含 arm64：{has_arm}；含 x86_64 natives-linux：{has_x86}");
        if want == "1.20.1" && std::env::consts::ARCH == "x86_64" {
            anyhow::ensure!(!has_arm, "x86_64 上不应保留 arm64 的 natives");
            anyhow::ensure!(has_x86, "x86_64 上应保留 natives-linux");
        }
    }
    Ok(())
}
