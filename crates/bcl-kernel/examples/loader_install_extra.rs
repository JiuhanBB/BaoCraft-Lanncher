//! 端到端：在临时游戏目录里造一个最小原版 1.12.2，再装 OptiFine / LiteLoader。
use bcl_kernel::http::HttpClient;
use bcl_kernel::loader::{CancelToken, Task};
use bcl_kernel::loaders::{self, LoaderType};
use std::path::PathBuf;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let game = PathBuf::from("/tmp/bcl-extra-loader");
    let _ = std::fs::remove_dir_all(&game);
    // 造最小原版版本（老格式 minecraftArguments，走方式 B 的旧 JSON 分支）
    let vdir = game.join("versions/1.12.2");
    std::fs::create_dir_all(&vdir)?;
    std::fs::write(
        vdir.join("1.12.2.json"),
        r#"{
          "id":"1.12.2","type":"release","mainClass":"net.minecraft.client.main.Main",
          "releaseTime":"2017-09-18T08:39:46+08:00",
          "minecraftArguments":"--username ${auth_player_name} --version ${version_name}",
          "libraries":[]
        }"#,
    )?;
    std::env::set_var("BCL_GAME_DIR", &game);
    println!("游戏目录：{}", bcl_kernel::paths::PATHS.game.display());

    let client = HttpClient::new(Default::default(), 30, 2, None)?;
    let cancel = CancelToken::new();
    for (loader, ver) in [
        (LoaderType::OptiFine, "HD_U_C5"),
        (LoaderType::LiteLoader, "1.12.2-SNAPSHOT"),
    ] {
        let task = Task::new("装加载器");
        match loaders::install(&client, None, loader, "1.12.2", ver, &task, &cancel).await {
            Ok(id) => {
                let json = game.join("versions").join(&id).join(format!("{id}.json"));
                let text = std::fs::read_to_string(&json).unwrap_or_default();
                println!("✓ {} → {id}", loader.name());
                // 打印之外必须有断言：否则装出来的版本坏了也照样"通过"
                anyhow::ensure!(
                    json.is_file(),
                    "{} 的 json 不存在：{}",
                    loader.name(),
                    json.display()
                );
                anyhow::ensure!(
                    text.contains("--tweakClass"),
                    "{} 的 json 缺少 tweakClass",
                    loader.name()
                );
                anyhow::ensure!(
                    text.contains("1.12.2"),
                    "{} 的 json 没有指向 1.12.2",
                    loader.name()
                );
            }
            Err(e) => anyhow::bail!("{} 安装失败：{e:#}", loader.name()),
        }
    }
    // 库文件
    for p in [
        "libraries/optifine/OptiFine/HD_U_C5/OptiFine-HD_U_C5.jar",
        "libraries/com/mumfrey/liteloader/1.12.2-SNAPSHOT/liteloader-1.12.2-SNAPSHOT.jar",
    ] {
        let path = game.join(p);
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        println!("{p} → {} 字节", size);
        anyhow::ensure!(size > 1024, "{p} 缺失或过小（{size} 字节）");
    }
    println!("✓ 两个额外加载器都装好且产物正确");
    Ok(())
}
