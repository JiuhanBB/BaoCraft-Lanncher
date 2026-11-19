//! 端到端：MCBBS 整合包 addons 里的 OptiFine 能否一路装上去（1.12.2 走方式 B）。
use bcl_kernel::http::HttpClient;
use bcl_kernel::loader::{CancelToken, Task};
use std::path::PathBuf;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let game = PathBuf::from("/tmp/bcl-mp-optifine");
    let _ = std::fs::remove_dir_all(&game);
    let vdir = game.join("versions/1.12.2");
    std::fs::create_dir_all(&vdir)?;
    std::fs::write(
        vdir.join("1.12.2.json"),
        r#"{"id":"1.12.2","type":"release","mainClass":"net.minecraft.client.main.Main",
            "releaseTime":"2017-09-18T08:39:46+08:00","libraries":[],
            "minecraftArguments":"--username ${auth_player_name}"}"#,
    )?;
    std::fs::write(vdir.join("1.12.2.jar"), b"fake")?;
    std::env::set_var("BCL_GAME_DIR", &game);

    // MCBBS 包：只要求 OptiFine，没有 Forge（避免依赖 Java 8）
    let pack = game.join("of.zip");
    {
        use std::io::Write;
        let f = std::fs::File::create(&pack)?;
        let mut w = zip::ZipWriter::new(f);
        let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
        w.start_file("mcbbs.packmeta", opts)?;
        w.write_all(
            r#"{"manifest":{"type":"mcbbs.packmeta","name":"OptiFine包","version":"1"},
                "addons":[{"id":"game","version":"1.12.2"},
                          {"id":"optifine","version":"HD_U_C5"}],
                "launchInfo":{"javaArgument":["-Xmx2G"]}}"#
                .as_bytes(),
        )?;
        w.finish()?;
    }

    let plan = bcl_kernel::modpack::parse(&pack)?;
    let info = plan.info.clone().unwrap();
    println!(
        "解析：mc={:?} loader={:?} extra={:?} java_args={:?}",
        info.mc_version, info.loader, info.extra_loaders, info.java_args
    );

    let client = HttpClient::new(Default::default(), 30, 2, None)?;
    let task = Task::new("装整合包");
    let cancel = CancelToken::new();
    let res =
        bcl_kernel::modpack::install(&client, None, &pack, Some("OptiFine测试"), &task, &cancel)
            .await;
    match &res {
        Ok(r) => println!("安装成功：实例 {}，文件 {}", r.instance_id, r.mod_count),
        Err(e) => println!("安装失败：{e:#}"),
    }
    let inst_dir = game.join("versions/OptiFine测试");
    let json = std::fs::read_to_string(inst_dir.join("OptiFine测试.json")).unwrap_or_default();
    println!("版本 JSON 含 tweakClass：{}", json.contains("--tweakClass"));
    let of_jar = game.join("libraries/optifine/OptiFine/HD_U_C5/OptiFine-HD_U_C5.jar");
    println!(
        "OptiFine 库存在：{}（{} 字节）",
        of_jar.is_file(),
        std::fs::metadata(&of_jar).map(|m| m.len()).unwrap_or(0)
    );
    let settings = std::fs::read_to_string(inst_dir.join("bcl-settings.json")).unwrap_or_default();
    println!("版本设置：{settings}");
    // 只打印不算验证：这里必须让失败真的失败，否则 --all 会给出假绿灯
    anyhow::ensure!(res.is_ok(), "整合包安装失败：{:?}", res.err());
    anyhow::ensure!(of_jar.is_file(), "OptiFine 库缺失：{}", of_jar.display());
    anyhow::ensure!(
        std::fs::metadata(&of_jar).map(|m| m.len()).unwrap_or(0) > 1024,
        "OptiFine 库文件过小，可能没下全"
    );
    anyhow::ensure!(json.contains("--tweakClass"), "版本 JSON 缺少 tweakClass");
    anyhow::ensure!(
        json.contains("optifine.OptiFineTweaker"),
        "tweakClass 不是 OptiFine"
    );
    println!("✓ MCBBS addons → OptiFine 链路打通");
    Ok(())
}
