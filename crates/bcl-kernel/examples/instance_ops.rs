//! 版本复制 / 重命名 / 导出验证（自建 fixtures，不需要任何已有实例）。
//!
//! 运行：`cargo run -p bcl-kernel --example instance_ops`

fn main() -> anyhow::Result<()> {
    let root = std::path::PathBuf::from("/tmp/bcl-instance-ops");
    let _ = std::fs::remove_dir_all(&root);
    std::env::set_var("BCL_GAME_DIR", &root);

    let src = "1.16.5";
    let vdir = root.join("versions").join(src);
    std::fs::create_dir_all(vdir.join("mods"))?;
    std::fs::create_dir_all(vdir.join("saves/世界"))?;
    std::fs::write(
        vdir.join(format!("{src}.json")),
        r#"{"id":"1.16.5","type":"release","mainClass":"net.minecraft.client.main.Main",
            "releaseTime":"2021-01-15T00:00:00+08:00","libraries":[]}"#,
    )?;
    std::fs::write(vdir.join(format!("{src}.jar")), b"fake-jar")?;
    std::fs::write(vdir.join("mods/jei.jar"), b"mod")?;
    std::fs::write(vdir.join("saves/世界/level.dat"), b"level")?;

    let copy_id = format!("{src}-copy");
    let rename_id = format!("{src}-renamed");

    println!("=== 复制 {src} → {copy_id} ===");
    bcl_kernel::instance::clone_instance(src, &copy_id)?;
    let mut inst = bcl_kernel::instance::Instance::new(
        &copy_id,
        &bcl_kernel::paths::PATHS.version_dir(&copy_id),
    );
    inst.load()?;
    println!("  状态 {:?}，jar {}", inst.state, inst.jar_path().display());
    anyhow::ensure!(inst.state == bcl_kernel::instance::InstanceState::Ready);
    anyhow::ensure!(inst.mods_dir().join("jei.jar").is_file(), "模组应被复制");
    anyhow::ensure!(
        inst.dir.join("saves/世界/level.dat").is_file(),
        "存档应被复制（含中文路径）"
    );

    println!("=== 重命名 {copy_id} → {rename_id} ===");
    bcl_kernel::instance::rename_instance(&copy_id, &rename_id)?;
    let renamed = bcl_kernel::paths::PATHS.version_dir(&rename_id);
    anyhow::ensure!(
        !bcl_kernel::paths::PATHS.version_dir(&copy_id).exists(),
        "旧目录应消失"
    );
    let json = std::fs::read_to_string(renamed.join(format!("{rename_id}.json")))?;
    let v: serde_json::Value = serde_json::from_str(&json)?;
    anyhow::ensure!(v["id"] == rename_id, "JSON 里的 id 应被改写：{json}");
    let mut inst = bcl_kernel::instance::Instance::new(&rename_id, &renamed);
    inst.load()?;
    anyhow::ensure!(inst.state == bcl_kernel::instance::InstanceState::Ready);

    println!("=== 导出 {rename_id} ===");
    let zip = root.join("export.zip");
    let mut cfg = bcl_kernel::export::ExportConfig {
        name: "复制测试".into(),
        ..Default::default()
    };
    cfg.rules = vec!["mods".into()];
    let n = bcl_kernel::export::export_with_config(&renamed, &zip, &cfg)?;
    anyhow::ensure!(zip.is_file() && n > 0, "应生成非空压缩包");
    // 导出的包应能被自己识别回来
    let plan = bcl_kernel::modpack::parse(&zip)?;
    let info = plan.info.as_ref().unwrap();
    println!("  导出 {n} 个条目，识别为 {}", info.format.name());
    anyhow::ensure!(info.format == bcl_kernel::modpack::ModpackFormat::Bcl);

    println!("✓ 复制 / 重命名 / 导出 全部通过");
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
