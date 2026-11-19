//! Modrinth 搜索与安装验证。
//!
//! 运行：`cargo run -p bcl-kernel --example modrinth -- 1.16.5 fabric sodium`

use bcl_kernel::http::HttpClient;
use bcl_kernel::instance::LoaderKind;
use bcl_kernel::loader::{CancelToken, Task};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let mc = args.next().unwrap_or_else(|| "1.16.5".into());
    let loader_name = args.next().unwrap_or_else(|| "fabric".into());
    let query = args.next().unwrap_or_else(|| "sodium".into());

    let dir = std::env::temp_dir().join("bcl-install-test");
    std::env::set_var("BCL_GAME_DIR", &dir);

    let loader = match loader_name.as_str() {
        "fabric" => LoaderKind::Fabric,
        "forge" => LoaderKind::Forge,
        "quilt" => LoaderKind::Quilt,
        "neoforge" => LoaderKind::NeoForge,
        _ => LoaderKind::Vanilla,
    };

    let settings = bcl_kernel::config::Settings::load(&dir)?;
    let client = HttpClient::from_settings(&settings)?;
    let cancel = CancelToken::new();

    println!("=== 搜索「{query}」 @ {mc} / {} ===", loader.name());
    let hits = bcl_kernel::modrinth::search(&client, &query, &mc, loader, 5, &cancel).await?;
    for h in &hits {
        println!(
            "  · {:<24} {:<10} {:>10} 下载  {}",
            h.title,
            h.project_id,
            h.downloads,
            bcl_kernel::util::truncate(&h.description, 50)
        );
    }

    let Some(first) = hits.first() else {
        println!("没有结果");
        return Ok(());
    };

    println!("\n=== 版本 ===");
    let versions =
        bcl_kernel::modrinth::versions(&client, &first.project_id, &mc, loader, &cancel).await?;
    for v in versions.iter().take(3) {
        println!(
            "  · {}  {}  前置 {:?}",
            v.version_number,
            v.primary_file().map(|f| f.filename.as_str()).unwrap_or("-"),
            v.required_projects()
        );
    }

    println!("\n=== 安装 ===");
    let mods_dir = dir.join("mods-test");
    let task = Task::new("安装 Mod");
    let cancel = task.cancel_token();
    let task_inner = task.clone();
    let client2 = client.clone();
    let project = first.project_id.clone();
    let mods = mods_dir.clone();
    let mc2 = mc.clone();

    let started = std::time::Instant::now();
    task.spawn(async move {
        bcl_kernel::modrinth::install(
            &client2,
            &project,
            &mc2,
            loader,
            &mods,
            &task_inner,
            &cancel,
        )
        .await
        .map(|_| ())
    });

    match task.join().await {
        Ok(()) => {
            println!("=== 安装成功 ===  耗时 {:?}", started.elapsed());
            for f in bcl_kernel::util::list_files(&mods_dir) {
                println!(
                    "  · {} ({})",
                    f.file_name().unwrap_or_default().to_string_lossy(),
                    bcl_kernel::util::format_bytes(
                        std::fs::metadata(&f).map(|m| m.len()).unwrap_or(0)
                    )
                );
            }
        }
        Err(e) => println!("=== 失败 ===\n{}", bcl_kernel::error::display_error(&e)),
    }
    Ok(())
}
