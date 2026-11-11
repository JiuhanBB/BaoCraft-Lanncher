//! 真实验证 Mojang Java 运行时自动下载（对应 PCL 的 SelectOrDownloadJava）。
//!
//! 用法：`cargo run --release -p bcl-core --example jre -- [主版本号]`
//! 不带参数则只列清单，不下载（下载约 100MB）。

use bcl_core::http::HttpClient;
use bcl_core::loader::{CancelToken, Task};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = HttpClient::new(Default::default(), 20, 3, None)?;
    let cancel = CancelToken::new();

    let args: Vec<String> = std::env::args().collect();
    let required: i32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(21);

    println!("=== 平台：{} ===", bcl_core::jre::platform_key());
    let list = bcl_core::jre::list_components(&client, &cancel).await?;
    for c in &list {
        println!("  {}", c.display());
    }

    let chosen = bcl_core::jre::choose_component(&list, required)
        .ok_or_else(|| anyhow::anyhow!("没有 Java {required} 可用"))?;
    println!("\n=== 选择：{} ===", chosen.display());

    if args.get(2).map(|s| s.as_str()) != Some("install") {
        println!("（加参数 install 才会真正下载）");
        return Ok(());
    }

    let opts = bcl_core::download::DownloadOptions::default();
    let task = Task::new("下载 Java");
    let t = task.clone();
    let handle = task.spawn(async move {
        let c = CancelToken::new();
        let j = bcl_core::jre::install_component(&client, &chosen, opts, &t, &c).await?;
        println!("\n=== 完成：{} @ {} ===", j.display(), j.path.display());
        Ok(())
    });
    let _ = handle.await;
    task.join().await?;
    Ok(())
}
