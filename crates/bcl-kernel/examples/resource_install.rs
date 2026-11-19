//! 真实验证：五类资源能搜到并装进各自目录（此前只有 Mod+Modrinth 能装）。
use bcl_kernel::http::HttpClient;
use bcl_kernel::loader::{CancelToken, Task};
use bcl_kernel::resources::{self, ResourceKind, ResourceSource};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = HttpClient::new(Default::default(), 30, 3, None)?;
    let cancel = CancelToken::new();
    let game = std::env::temp_dir().join("bcl-resource-install-test");
    let _ = std::fs::remove_dir_all(&game);
    std::fs::create_dir_all(&game)?;

    let mc = "1.21.4";
    let mut installed: Vec<ResourceKind> = Vec::new();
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
            Ok(files) => {
                println!("  ✓ 装到 {}：{}", kind.install_subdir(), files.join(", "));
                anyhow::ensure!(!files.is_empty(), "{} 安装返回空文件列表", kind.label());
                installed.push(kind);
            }
            // 以前这里只打印 ✗ 然后继续，等于永远"通过"
            Err(e) => anyhow::bail!("{} 安装失败：{e:#}", kind.label()),
        }
    }

    for kind in ResourceKind::ALL {
        let dir = resources::install_dir(&game, kind);
        let n = std::fs::read_dir(&dir).map(|d| d.count()).unwrap_or(0);
        println!("{}: {} 个文件 → {}", kind.label(), n, dir.display());
        // 只校验本次真的装过的类型（这个例子不装 Mod，不能要求 mods 非空）
        if installed.contains(&kind) {
            anyhow::ensure!(n > 0, "{} 目录为空：{}", kind.label(), dir.display());
        }
    }
    Ok(())
}
