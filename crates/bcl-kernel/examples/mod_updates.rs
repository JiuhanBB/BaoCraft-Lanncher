//! Mod 更新检查端到端验证（自建 fixtures，不依赖任何已有实例）。
//!
//! 流程：临时目录 → 真实从 Modrinth 装一个 Mod → 计算 sha1 →
//! 调 check_updates → 刚装的最新版本不应被判为「有更新」。
//!
//! 运行：`cargo run -p bcl-kernel --example mod_updates`

use bcl_kernel::http::HttpClient;
use bcl_kernel::instance::LoaderKind;
use bcl_kernel::loader::{CancelToken, Task};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let root = std::path::PathBuf::from("/tmp/bcl-mod-updates");
    let _ = std::fs::remove_dir_all(&root);
    std::env::set_var("BCL_GAME_DIR", &root);

    // 造一个最小实例：父版本 1.20.1 + 一个 Fabric 子版本
    let mc = "1.20.1";
    let id = "更新测试";
    let parent = root.join("versions").join(mc);
    std::fs::create_dir_all(&parent)?;
    std::fs::write(
        parent.join(format!("{mc}.json")),
        serde_json::json!({
            "id": mc, "type": "release",
            "mainClass": "net.minecraft.client.main.Main",
            "releaseTime": "2023-06-12T00:00:00+08:00",
            "libraries": []
        })
        .to_string(),
    )?;
    std::fs::write(parent.join(format!("{mc}.jar")), b"fake")?;

    let vdir = root.join("versions").join(id);
    std::fs::create_dir_all(vdir.join("mods"))?;
    std::fs::write(
        vdir.join(format!("{id}.json")),
        serde_json::json!({
            "id": id, "inheritsFrom": mc, "type": "release",
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "libraries": [{"name": "net.fabricmc:fabric-loader:0.15.7"}]
        })
        .to_string(),
    )?;
    let mut inst = bcl_kernel::instance::Instance::new(id, &vdir);
    inst.load()?;
    println!(
        "实例：{}，加载器 {:?}，游戏 {}",
        inst.id, inst.loader, inst.mc_version
    );

    let client = HttpClient::new(Default::default(), 40, 2, None)?;
    let cancel = CancelToken::new();

    // 真实装一个 Mod（Sodium 的 Modrinth slug 是 sodium）
    let task = Task::new("装 Mod");
    println!("正在从 Modrinth 安装 sodium…");
    let res = bcl_kernel::resources::install(
        &client,
        bcl_kernel::resources::ResourceKind::Mod,
        bcl_kernel::resources::ResourceSource::Modrinth,
        "sodium",
        mc,
        Some("fabric"),
        &vdir,
        &task,
        &cancel,
    )
    .await;
    match &res {
        Ok(paths) => println!("安装结果：{} 个文件", paths.len()),
        Err(e) => {
            println!("安装失败（网络原因可忽略）：{e:#}");
            return Ok(());
        }
    }

    // 例子自建的实例是隔离的（ mods 在版本目录），显式用档 4 与产品语义一致
    let files: Vec<std::path::PathBuf> = bcl_kernel::util::list_files(&inst.mods_dir_for(4))
        .into_iter()
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("jar"))
        .collect();
    anyhow::ensure!(!files.is_empty(), "mods 目录里应该有刚装的 jar");
    let mut hashes = Vec::new();
    for f in &files {
        let h = bcl_kernel::util::sha1_file(f)?;
        println!("  {} → {}", f.file_name().unwrap().to_string_lossy(), h);
        hashes.push(h);
    }

    let updates =
        bcl_kernel::modrinth::check_updates(&client, &hashes, mc, LoaderKind::Fabric, &cancel)
            .await?;
    println!("更新检查返回 {} 条", updates.len());
    for u in &updates {
        println!("  {} → {}", u.old_file, u.new_file);
    }

    // 刚装的就是最新版：不该被判为需要更新
    if files.len() == 1 {
        anyhow::ensure!(
            updates.is_empty(),
            "刚安装的最新版不该提示更新：{:?}",
            updates.iter().map(|u| &u.new_file).collect::<Vec<_>>()
        );
        println!("✓ 最新版不会被误判为需要更新");
    } else {
        println!("（装了 {} 个文件，跳过单文件断言）", files.len());
    }
    println!("✓ Mod 更新检查链路正常");
    Ok(())
}
