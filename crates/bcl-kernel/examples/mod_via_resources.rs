use bcl_kernel::http::HttpClient;
use bcl_kernel::loader::{CancelToken, Task};
use bcl_kernel::resources::{self, ResourceKind, ResourceSource};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = HttpClient::new(Default::default(), 30, 3, None)?;
    let cancel = CancelToken::new();
    let game = std::env::temp_dir().join("bcl-mod-via-resources");
    let _ = std::fs::remove_dir_all(&game);
    std::fs::create_dir_all(&game)?;
    let task = Task::new("装 mod");
    match resources::install(
        &client,
        ResourceKind::Mod,
        ResourceSource::Modrinth,
        "AANobbMI",
        "1.16.5",
        Some("fabric"),
        &game,
        &task,
        &cancel,
    )
    .await
    {
        Ok(f) => println!("✓ 装好 {} 个：{}", f.len(), f.join(", ")),
        Err(e) => println!("✗ {e}"),
    }
    // CurseForge 无 key 时应给出明确提示
    match resources::install(
        &client,
        ResourceKind::Mod,
        ResourceSource::CurseForge,
        "238222",
        "1.16.5",
        Some("fabric"),
        &game,
        &task,
        &cancel,
    )
    .await
    {
        Ok(_) => println!("CurseForge 意外成功"),
        Err(e) => println!("CurseForge（预期无 key 报错）：{e}"),
    }
    Ok(())
}
