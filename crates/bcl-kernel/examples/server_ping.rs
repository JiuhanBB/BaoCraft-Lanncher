//! 服务器列表 Ping 验证。
//!
//! 运行：`cargo run -p bcl-kernel --example server_ping -- mc.hypixel.net`

use std::time::Duration;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let target = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "mc.hypixel.net".into());

    let entry = bcl_kernel::server::ServerEntry::parse(&target, None)?;
    println!("查询 {} （{}）", entry.name, entry.display_address());

    let started = std::time::Instant::now();
    match bcl_kernel::server::ping(&entry.address, entry.port, Duration::from_secs(8)).await {
        Ok(status) => {
            println!("=== 在线 ===");
            println!(
                "版本：{} (protocol {})",
                status.version_name, status.protocol
            );
            println!("人数：{}", status.players_text());
            println!(
                "延迟：{} ms（总耗时 {:?}）",
                status.latency_ms,
                started.elapsed()
            );
            println!("MOTD：{}", status.motd.replace('\n', " / "));
            println!(
                "图标：{}",
                if status.favicon.is_some() {
                    "有"
                } else {
                    "无"
                }
            );
        }
        Err(e) => println!("=== 失败 ===\n{}", bcl_kernel::error::display_error(&e)),
    }
    Ok(())
}
