//! 真实验证社区资源五类搜索（Modrinth API）。

use bcl_kernel::http::HttpClient;
use bcl_kernel::loader::CancelToken;
use bcl_kernel::resources::{self, ResourceKind};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = HttpClient::new(Default::default(), 20, 3, None)?;
    let cancel = CancelToken::new();
    for kind in ResourceKind::ALL {
        let hits =
            resources::search_modrinth(&client, "sodium", kind, "1.21.4", None, 3, &cancel).await?;
        println!(
            "{} ({}): {} 条",
            kind.label(),
            kind.project_type(),
            hits.len()
        );
        for h in hits.iter().take(2) {
            println!(
                "  · {} [{}] {} 次下载",
                h.title,
                h.source.label(),
                h.downloads
            );
        }
    }
    Ok(())
}
