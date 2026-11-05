//! 版本复制 / 重命名 / 导出验证。
//!
//! 运行：`cargo run -p bcl-core --example instance_ops -- 1.16.5`

fn main() -> anyhow::Result<()> {
    let src = std::env::args().nth(1).unwrap_or_else(|| "1.16.5".into());
    let dir = std::env::temp_dir().join("bcl-install-test");
    std::env::set_var("BCL_GAME_DIR", &dir);

    let copy_id = format!("{src}-copy");
    let rename_id = format!("{src}-renamed");
    let _ = std::fs::remove_dir_all(bcl_core::paths::PATHS.version_dir(&copy_id));
    let _ = std::fs::remove_dir_all(bcl_core::paths::PATHS.version_dir(&rename_id));
    let zip = std::env::temp_dir().join(format!("{src}-export.zip"));
    let _ = std::fs::remove_file(&zip);

    println!("=== 复制 {src} → {copy_id} ===");
    bcl_core::instance::clone_instance(&src, &copy_id)?;
    let mut inst =
        bcl_core::instance::Instance::new(&copy_id, &bcl_core::paths::PATHS.version_dir(&copy_id));
    inst.load()?;
    println!(
        "  状态 {:?}，jar 存在 {}",
        inst.state,
        inst.jar_path().is_file()
    );
    println!("  JSON id = {:?}", inst.resolve_json()?.id);

    println!("=== 重命名 {copy_id} → {rename_id} ===");
    bcl_core::instance::rename_instance(&copy_id, &rename_id)?;
    let mut renamed = bcl_core::instance::Instance::new(
        &rename_id,
        &bcl_core::paths::PATHS.version_dir(&rename_id),
    );
    renamed.load()?;
    println!(
        "  状态 {:?}，jar 存在 {}",
        renamed.state,
        renamed.jar_path().is_file()
    );
    println!("  JSON id = {:?}", renamed.resolve_json()?.id);
    println!(
        "  旧目录还在吗：{}",
        bcl_core::paths::PATHS.version_dir(&copy_id).exists()
    );

    println!("=== 导出 {rename_id} → {} ===", zip.display());
    let count = bcl_core::instance::export_to_zip(&rename_id, &zip)?;
    let size = std::fs::metadata(&zip).map(|m| m.len()).unwrap_or(0);
    println!("  {count} 个文件，{}", bcl_core::util::format_bytes(size));

    // 校验 zip 可读
    let f = std::fs::File::open(&zip)?;
    let archive = zip::ZipArchive::new(f)?;
    println!("  zip 内条目数：{}", archive.len());
    for name in archive.file_names().take(3) {
        println!("    · {name}");
    }

    // 清理
    let _ = std::fs::remove_dir_all(bcl_core::paths::PATHS.version_dir(&rename_id));
    let _ = std::fs::remove_file(&zip);
    println!("=== 清理完成 ===");
    Ok(())
}
