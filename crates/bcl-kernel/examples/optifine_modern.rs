//! 验证 1.14+ OptiFine 的静默安装（optifine.Installer 无界面入口）。
use bcl_kernel::http::HttpClient;
use bcl_kernel::loader::{CancelToken, Task};
use std::path::PathBuf;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let game = PathBuf::from("/tmp/bcl-optifine-modern");
    let _ = std::fs::remove_dir_all(&game);
    std::env::set_var("BCL_GAME_DIR", &game);

    // 复用已完整安装的 1.20.1 作为夹具（避免 --all 反复下载触发限流）。
    // Installer 只需要原版的 json + jar + libraries。
    let fixture = PathBuf::from("/tmp/bcl-launch-fabric");
    let src_v = fixture.join("versions/1.20.1");
    if !src_v.join("1.20.1.jar").is_file() {
        println!("跳过：没有 1.20.1 夹具（先跑 launch_fabric 生成）");
        return Ok(());
    }
    println!("=== 复用 1.20.1 夹具 ===");
    let dst_v = game.join("versions/1.20.1");
    std::fs::create_dir_all(&dst_v)?;
    for f in ["1.20.1.json", "1.20.1.jar"] {
        std::fs::copy(src_v.join(f), dst_v.join(f))?;
    }
    let client = HttpClient::new(Default::default(), 60, 2, None)?;
    let cancel = CancelToken::new();

    let java = bcl_kernel::java::detect(vec![])
        .await
        .into_iter()
        .find(|j| j.major >= 17);
    let Some(java) = java else {
        println!("跳过：没有 Java 17+");
        return Ok(());
    };

    let list = bcl_kernel::loaders::list_optifine(&client, "1.20.1", &cancel).await?;
    let Some(entry) = list.iter().find(|e| !e.patch.contains("pre")) else {
        println!("跳过：没有稳定版 OptiFine");
        return Ok(());
    };
    println!(
        "选用：{} / {} / {}",
        entry.mcversion, entry.kind, entry.patch
    );

    let task = Task::new("装 OptiFine");
    let res = bcl_kernel::loaders::install(
        &client,
        Some(&java.path),
        bcl_kernel::instance::LoaderKind::OptiFine,
        "1.20.1",
        &entry.version(),
        &task,
        &cancel,
    )
    .await;

    match res {
        Ok(id) => {
            println!("静默安装成功：{id}");
            let dir = bcl_kernel::paths::PATHS.version_dir(&id);
            let json = std::fs::read_to_string(dir.join(format!("{id}.json")))?;
            anyhow::ensure!(
                json.to_lowercase().contains("optifine"),
                "JSON 应含 optifine"
            );
            let mut inst = bcl_kernel::instance::Instance::new(&id, &dir);
            inst.load()?;
            println!("实例状态：{:?}，加载器 {:?}", inst.state, inst.loader);
            println!("✓ 1.14+ OptiFine 静默安装可用");
        }
        Err(e) => {
            let msg = format!("{e:#}");
            // 外部源不稳定时允许跳过，但不静默当作成功
            if msg.contains("429")
                || msg.contains("522")
                || msg.contains("TLS")
                || msg.contains("请求失败")
                || msg.contains("安装器已下载")
            {
                println!("跳过：外部源/安装器状态（{msg}）");
                return Ok(());
            }
            anyhow::bail!("静默安装意外失败：{msg}");
        }
    }
    Ok(())
}
