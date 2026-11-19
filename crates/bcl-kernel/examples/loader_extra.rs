//! 验证 OptiFine / LiteLoader 列表（真实网络）。
use bcl_kernel::http::HttpClient;
use bcl_kernel::loader::CancelToken;
use bcl_kernel::loaders::{self, LoaderType};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = HttpClient::new(Default::default(), 25, 2, None)?;
    let cancel = CancelToken::new();
    for (loader, mc) in [
        (LoaderType::OptiFine, "1.12.2"),
        (LoaderType::LiteLoader, "1.12.2"),
        (LoaderType::OptiFine, "1.20.1"),
    ] {
        match loaders::list_versions(&client, loader, mc, &cancel).await {
            Ok(list) => {
                println!("{} {} → {} 个版本", loader.name(), mc, list.len());
                for v in list.iter().take(3) {
                    println!("   {}", v.display());
                }
            }
            Err(e) => println!("{} {} → 失败：{e}", loader.name(), mc),
        }
    }
    println!(
        "1.20.1 需要安装器？{}",
        loaders::optifine_needs_installer("1.20.1")
    );
    println!(
        "1.12.2 需要安装器？{}",
        loaders::optifine_needs_installer("1.12.2")
    );
    Ok(())
}
