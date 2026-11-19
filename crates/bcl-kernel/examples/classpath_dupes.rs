//! 检查真实版本 JSON 在按 rules 过滤后，classpath 里是否还有同 artifact 多版本。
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

    for want in ["1.16.5", "1.20.1", "1.12.2"] {
        let Some(url) = v["versions"]
            .as_array()
            .and_then(|a| a.iter().find(|e| e["id"] == want))
            .and_then(|e| e["url"].as_str())
        else {
            continue;
        };
        let text = client.get_text(&[url.to_string()], &cancel).await?;
        let json: bcl_kernel::meta::VersionJson = serde_json::from_str(&text)?;
        let allowed: Vec<&bcl_kernel::meta::Library> =
            json.libraries.iter().filter(|l| l.allowed()).collect();
        let mut seen: HashMap<String, Vec<String>> = HashMap::new();
        for lib in &allowed {
            let mut parts = lib.name.split(':');
            let g = parts.next().unwrap_or("");
            let a = parts.next().unwrap_or("");
            let ver = parts.next().unwrap_or("");
            let cls = parts.next().unwrap_or("");
            let key = if cls.is_empty() {
                format!("{g}:{a}")
            } else {
                format!("{g}:{a}:{cls}")
            };
            seen.entry(key).or_default().push(ver.to_string());
        }
        let dupes: Vec<_> = seen.iter().filter(|(_, v)| v.len() > 1).collect();
        println!(
            "{want}: 总库 {}，rules 过滤后 {}，同 artifact 多版本 {} 组",
            json.libraries.len(),
            allowed.len(),
            dupes.len()
        );
        for (k, vs) in dupes.iter().take(5) {
            println!("   {k} → {vs:?}");
        }
    }
    // 用真实 1.16.5 的库列表造出空文件，走 build_classpath，验证去重生效
    let want = "1.16.5";
    let root = std::path::PathBuf::from("/tmp/bcl-cp-dupes");
    let _ = std::fs::remove_dir_all(&root);
    std::env::set_var("BCL_GAME_DIR", &root);
    let url = v["versions"]
        .as_array()
        .and_then(|a| a.iter().find(|e| e["id"] == want))
        .and_then(|e| e["url"].as_str())
        .unwrap()
        .to_string();
    let text = client.get_text(&[url], &cancel).await?;
    let json: bcl_kernel::meta::VersionJson = serde_json::from_str(&text)?;
    let mut made = 0;
    for lib in &json.libraries {
        if let Some(art) = lib.artifact() {
            let path = bcl_kernel::paths::PATHS.libraries().join(&art.path);
            if let Some(p) = path.parent() {
                std::fs::create_dir_all(p)?;
            }
            std::fs::write(&path, b"x")?;
            made += 1;
        }
    }
    let vdir = bcl_kernel::paths::PATHS.version_dir(want);
    std::fs::create_dir_all(&vdir)?;
    std::fs::write(vdir.join(format!("{want}.json")), &text)?;
    std::fs::write(vdir.join(format!("{want}.jar")), b"x")?;
    let inst = bcl_kernel::instance::Instance::new(want, &vdir);
    let cp = bcl_kernel::launch::build_classpath(&json, &inst);
    let mut uniq: Vec<&std::path::PathBuf> = cp.iter().collect();
    uniq.sort();
    uniq.dedup();
    println!(
        "{want}: 造了 {made} 个库文件，classpath {} 项，去重后 {} 项",
        cp.len(),
        uniq.len()
    );
    anyhow::ensure!(cp.len() == uniq.len(), "classpath 仍有重复项");
    println!("✓ classpath 已按路径去重");
    println!("—— 检查完成");
    Ok(())
}
