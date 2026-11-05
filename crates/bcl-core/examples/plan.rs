//! 安装计划预览：解析若干版本的元数据，打印需要下载的文件统计（不实际下载）。
//!
//! 运行：`cargo run -p bcl-core --example plan`

use bcl_core::download::DownloadOptions;
use bcl_core::http::HttpClient;
use bcl_core::install::Installer;
use bcl_core::loader::CancelToken;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let tmp = std::env::temp_dir().join("bcl-plan");
    std::fs::create_dir_all(&tmp)?;
    std::env::set_var("BCL_GAME_DIR", &tmp);

    let settings = bcl_core::config::Settings::load(&tmp)?;
    let client = HttpClient::from_settings(&settings)?;
    let cancel = CancelToken::new();
    let installer = Installer::new(client, DownloadOptions::default());

    println!(
        "平台：{} / {}\n",
        bcl_core::paths::os_name(),
        bcl_core::paths::os_arch()
    );

    for id in ["1.21.4", "1.20.1", "1.16.5", "1.12.2"] {
        match installer.plan_files(id, &cancel).await {
            Ok(files) => {
                let total: u64 = files.iter().filter_map(|f| f.size).sum();
                let with_sha1 = files.iter().filter(|f| !f.sha1.is_empty()).count();
                println!(
                    "{id:<10} 文件 {:>5} 个，共 {:>8}，带校验 {:>5} 个",
                    files.len(),
                    bcl_core::util::format_bytes(total),
                    with_sha1
                );
                // 抽样打印前几个
                for f in files.iter().take(2) {
                    println!("           · {}", f.local.display());
                }
            }
            Err(e) => println!("{id:<10} 失败：{}", bcl_core::error::display_error(&e)),
        }
    }

    println!("\n=== 计划生成完毕 ===");
    Ok(())
}
