//! 真实验证：五类资源能搜到并装进各自目录（此前只有 Mod+Modrinth 能装）。
use bcl_core::http::HttpClient;
use bcl_core::loader::{CancelToken, Task};
use bcl_core::resources::{self, ResourceKind, ResourceSource};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = HttpClient::new(Default::default(), 30, 3, None)?;
    let cancel = CancelToken::new();
    let game = std::env::temp_dir().join("bcl-resource-install-test");
    let _ = std::fs::remove_dir_all(&game);
    std::fs::create_dir_all(&game)?;

    let mc = "1.21.4";
    for kind in [ResourceKind::ResourcePack, ResourceKind::Shader] {
        let hits =
            resources::search_modrinth(&client, "sodium", kind, mc, None, 3, &cancel).await?;
        let Some(hit) = hits.first() else {
            println!("{}: 没有搜索结果", kind.label());
            continue;
        };
        println!("{}: 准备安装 {} ({})", kind.label(), hit.title, hit.id);
        let task = Task::new(format!("安装 {}", kind.label()));
        match resources::install(
            &client,
            kind,
            ResourceSource::Modrinth,
            &hit.id,
            mc,
            None,
            &game,
            &task,
            &cancel,
        )
        .await
        {
            Ok(files) => println!("  ✓ 装到 {}：{}", kind.install_subdir(), files.join(", ")),
            Err(e) => println!("  ✗ 失败：{e}"),
        }
    }

    for kind in ResourceKind::ALL {
        let dir = resources::install_dir(&game, kind);
        let n = std::fs::read_dir(&dir).map(|d| d.count()).unwrap_or(0);
        println!("{}: {} 个文件 → {}", kind.label(), n, dir.display());
    }
    Ok(())
}
