//! 端到端：BCL 自封装包（Forge + OptiFine 两级加载器）能否真的装上。
use bcl_kernel::http::HttpClient;
use bcl_kernel::loader::{CancelToken, Task};
use std::path::PathBuf;

fn write_zip(path: &std::path::Path, entries: &[(&str, &str)]) -> anyhow::Result<()> {
    use std::io::Write;
    let f = std::fs::File::create(path)?;
    let mut w = zip::ZipWriter::new(f);
    let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
    for (name, body) in entries {
        w.start_file(*name, opts)?;
        w.write_all(body.as_bytes())?;
    }
    w.finish()?;
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let root = PathBuf::from("/tmp/bcl-pack-chain");
    let _ = std::fs::remove_dir_all(&root);
    let vdir = root.join("versions/1.12.2");
    std::fs::create_dir_all(&vdir)?;
    std::fs::write(
        vdir.join("1.12.2.json"),
        r#"{"id":"1.12.2","type":"release","mainClass":"net.minecraft.client.main.Main",
            "releaseTime":"2017-09-18T08:39:46+08:00","libraries":[],
            "minecraftArguments":"--username ${auth_player_name}"}"#,
    )?;
    std::fs::write(vdir.join("1.12.2.jar"), b"fake")?;
    std::env::set_var("BCL_GAME_DIR", &root);

    // 找一个 Java 8（Forge 1.12.2 安装器要 Java 8）
    let list = bcl_kernel::java::detect(Vec::new()).await;
    let Some(java8) = list.iter().find(|j| j.major == 8) else {
        println!("跳过：没有 Java 8（先跑 `cargo run --example jre -- 8 install`）");
        return Ok(());
    };
    println!("使用 Java：{}", java8.path.display());

    let pack = root.join("chain.zip");
    write_zip(
        &pack,
        &[
            (
                "bcl-export.json",
                r#"{"name":"链式测试","version":"1","author":"me"}"#,
            ),
            (
                "1.12.2-forge-14.23.5.2859-optifine-HD_U_C5.json",
                r#"{"id":"1.12.2-forge-14.23.5.2859-optifine-HD_U_C5","inheritsFrom":"1.12.2",
                    "minecraftArguments":"--username ${auth_player_name} --tweakClass optifine.OptiFineTweaker"}"#,
            ),
            ("mods/local.jar", "local-mod"),
        ],
    )?;

    let plan = bcl_kernel::modpack::parse(&pack)?;
    let info = plan.info.clone().unwrap();
    println!(
        "解析：format={} mc={:?} loader={:?} extra={:?}",
        info.format.name(),
        info.mc_version,
        info.loader,
        info.extra_loaders
    );
    anyhow::ensure!(info.loader.as_deref() == Some("forge-14.23.5.2859"));
    anyhow::ensure!(info.extra_loaders == vec!["optifine-HD_U_C5".to_string()]);

    let client = HttpClient::new(Default::default(), 60, 2, None)?;
    let task = Task::new("装链式整合包");
    let cancel = CancelToken::new();
    let res = bcl_kernel::modpack::install(
        &client,
        Some(&java8.path),
        &pack,
        Some("链式测试"),
        &task,
        &cancel,
    )
    .await;
    match &res {
        Ok(r) => println!("安装成功：实例 {}，模组 {} 个", r.instance_id, r.mod_count),
        Err(e) => println!("安装失败：{e:#}"),
    }
    // 检查最终实例
    let inst = root.join("versions/链式测试");
    let files: Vec<String> = std::fs::read_dir(&inst)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| e.file_name().to_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    println!("实例目录内容：{files:?}");
    let optifine_lib = root.join("libraries/optifine/OptiFine/HD_U_C5/OptiFine-HD_U_C5.jar");
    println!(
        "OptiFine 库存在：{}，本地 mod 存在：{}",
        optifine_lib.is_file(),
        inst.join("mods/local.jar").is_file()
    );
    println!(
        "{}",
        if res.is_ok() && inst.join("mods/local.jar").is_file() {
            "✓ 两级加载器 + 整包解压都成立"
        } else {
            "✗ 链式安装未完成"
        }
    );
    Ok(())
}
