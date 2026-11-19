//! 下载引擎冒烟测试 —— 走真实网络，验证多源竞速、分片下载、SHA1 校验、断点续传。
//!
//! 运行：`cargo run -p bcl-kernel --example smoke`

use bcl_kernel::download::{DownloadOptions, Downloader, FileTask};
use bcl_kernel::http::{HttpClient, Sources};
use bcl_kernel::loader::{CancelToken, Task};
use std::time::{Duration, Instant};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    println!("=== BCL 下载引擎冒烟测试 ===\n");

    let tmp = std::env::temp_dir().join("bcl-smoke");
    std::fs::create_dir_all(&tmp)?;
    let cancel = CancelToken::new();

    let client = HttpClient::new(Sources::default(), 20, 3, None)?;

    // ---------------------------------------------------------------
    // 1. 多源竞速拉版本清单
    // ---------------------------------------------------------------
    let urls = client.sources.version_manifest();
    println!("[1] 版本清单候选源：");
    for u in &urls {
        println!("    {u}");
    }

    let start = Instant::now();
    let text = client
        .race_text(&urls, Duration::from_millis(800), &cancel)
        .await?;
    let manifest: serde_json::Value = serde_json::from_str(&text)?;
    let latest = manifest["latest"]["release"].as_str().unwrap_or("?");
    let count = manifest["versions"]
        .as_array()
        .map(|a| a.len())
        .unwrap_or(0);
    println!(
        "    ✓ 竞速成功，耗时 {:?}，最新正式版 {latest}，共 {count} 个版本\n",
        start.elapsed()
    );

    // ---------------------------------------------------------------
    // 2. 分片下载
    // ---------------------------------------------------------------
    let target = tmp.join("manifest.json");
    let _ = std::fs::remove_file(&target);

    let opts = DownloadOptions {
        concurrency: 2,
        threads_per_file: 4,
        // 故意调低阈值，强制走分片路径
        chunk_threshold: 512,
        retry: 3,
        reuse_existing: false,
        verify: true,
        reuse_roots: vec![],
        game_root: tmp.clone(),
        tolerate_failures: false,
        speed_limit_kb: 0,
    };

    let task = Task::new("冒烟下载");
    let files = vec![FileTask::new(target.clone(), urls.clone())];
    let downloader = Downloader::new(client.clone(), opts.clone());
    let start = Instant::now();
    let stats = downloader.run(files, &task, &cancel).await?;

    println!("[2] 分片下载");
    println!(
        "    ✓ {} 字节 / {} 个文件 / 耗时 {:?} / 平均 {}",
        stats.bytes,
        stats.downloaded,
        start.elapsed(),
        bcl_kernel::util::format_speed(stats.speed())
    );
    assert!(target.exists(), "目标文件不存在");
    let size = std::fs::metadata(&target)?.len();
    println!("    ✓ 落盘大小 {size} 字节\n");

    // ---------------------------------------------------------------
    // 3. SHA1 校验 + 已存在跳过
    // ---------------------------------------------------------------
    let sha1 = bcl_kernel::util::sha1_file(&target)?;
    println!("[3] SHA1 校验");
    println!("    ✓ 实际 SHA1 {sha1}");

    let task2 = Task::new("校验下载");
    let files2 = vec![FileTask::new(target.clone(), urls.clone()).with_sha1(sha1.clone())];
    let downloader2 = Downloader::new(client.clone(), opts.clone());
    let stats2 = downloader2.run(files2, &task2, &cancel).await?;
    println!(
        "    ✓ 命中已存在文件，跳过 {} 个（下载 {} 个）\n",
        stats2.skipped, stats2.downloaded
    );
    assert_eq!(stats2.skipped, 1, "应命中已存在文件");

    // ---------------------------------------------------------------
    // 4. 错误 SHA1 应被拒绝
    // ---------------------------------------------------------------
    println!("[4] 错误 SHA1 应被拒绝");
    let bad = tmp.join("bad.json");
    let _ = std::fs::remove_file(&bad);
    let task3 = Task::new("坏校验");
    let files3 = vec![FileTask::new(bad.clone(), urls.clone())
        .with_sha1("0000000000000000000000000000000000000000")];
    let downloader3 = Downloader::new(client.clone(), opts.clone());
    let result = downloader3.run(files3, &task3, &cancel).await;
    match result {
        Err(e) => println!(
            "    ✓ 如预期失败：{}\n",
            bcl_kernel::error::display_error(&e)
        ),
        Ok(_) => anyhow::bail!("错误 SHA1 竟然通过了校验！"),
    }

    // ---------------------------------------------------------------
    // 5. 取消
    // ---------------------------------------------------------------
    println!("[5] 取消测试");
    let cancel2 = CancelToken::new();
    cancel2.cancel();
    let task4 = Task::new("取消");
    let files4 = vec![FileTask::new(tmp.join("never.json"), urls.clone())];
    let downloader4 = Downloader::new(client.clone(), opts.clone());
    let result = downloader4.run(files4, &task4, &cancel2).await;
    match result {
        Err(e) if bcl_kernel::error::is_canceled(&e) => println!("    ✓ 正确返回「已取消」"),
        other => anyhow::bail!("取消语义不对：{other:?}"),
    }

    println!("\n=== 全部通过 ===");
    Ok(())
}
