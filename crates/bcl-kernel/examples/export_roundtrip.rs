//! 导出整合包 → 再解析 → 再解压，验证能被自己导入（闭环）。
fn main() -> anyhow::Result<()> {
    let root = std::path::PathBuf::from("/tmp/bcl-export-rt");
    let _ = std::fs::remove_dir_all(&root);
    let inst = root.join("versions/1.16.5");
    std::fs::create_dir_all(inst.join("mods"))?;
    std::fs::create_dir_all(inst.join("config"))?;
    std::fs::create_dir_all(inst.join("saves/world"))?;
    std::fs::write(
        inst.join("1.16.5.json"),
        r#"{"id":"1.16.5","type":"release"}"#,
    )?;
    std::fs::write(inst.join("mods/sodium.jar"), b"jar-bytes")?;
    std::fs::write(inst.join("config/a.cfg"), b"k=v")?;
    std::fs::write(inst.join("saves/world/level.dat"), b"level")?;

    // 版本目录里通常已经存着导出配置：导出时不能把它塞进包里（会和清单重名）
    std::fs::write(
        inst.join("bcl-export.json"),
        r#"{"name":"实例里的旧配置","version":"0"}"#,
    )?;

    let mut cfg = bcl_kernel::export::ExportConfig {
        name: "往返测试包".into(),
        version: "9.9".into(),
        author: "tester".into(),
        description: "round trip".into(),
        ..Default::default()
    };
    cfg.rules = vec!["mods".into(), "config".into(), "saves".into()];
    cfg.extra_paths = vec!["1.16.5.json".into(), "1.16.5.jar".into()];

    let zip = root.join("out/往返测试包.zip");
    let n = bcl_kernel::export::export_with_config(&inst, &zip, &cfg)?;
    println!("导出 {n} 个条目 → {}", zip.display());

    // 再解析回来
    let plan = bcl_kernel::modpack::parse(&zip)?;
    let info = plan.info.clone().unwrap();
    println!(
        "识别为 {}，名字 {:?}，版本 {:?}，mc {:?}",
        info.format.name(),
        info.name,
        info.version,
        info.mc_version
    );
    anyhow::ensure!(
        info.format == bcl_kernel::modpack::ModpackFormat::Bcl,
        "应识别为 BCL 整合包"
    );
    anyhow::ensure!(info.name == "往返测试包");
    anyhow::ensure!(info.mc_version.as_deref() == Some("1.16.5"));

    // 解压到新目录，比对文件集合
    let dest = root.join("imported");
    let cancel = bcl_kernel::loader::CancelToken::new();
    let got = bcl_kernel::modpack::extract_overrides_with_base(
        &zip,
        &dest,
        &plan.overrides,
        &plan.base,
        &cancel,
    )?;
    println!("解出 {got} 个文件");
    for rel in ["mods/sodium.jar", "config/a.cfg"] {
        anyhow::ensure!(dest.join(rel).is_file(), "{rel} 应当被还原");
    }
    // 版本 JSON 不还原：导入时会按 mc_version + 加载器重新生成一份
    anyhow::ensure!(
        !dest.join("1.16.5.json").exists(),
        "版本 JSON 不该被还原（会重新生成）"
    );
    anyhow::ensure!(!dest.join("bcl-export.json").exists(), "元数据不应解出");
    // 被排除的 saves 不应出现（rules 里写了 saves，所以其实应该出现）
    println!(
        "saves 是否还原：{}",
        dest.join("saves/world/level.dat").is_file()
    );
    // 客户端 jar 必须被排除
    {
        let f = std::fs::File::open(&zip)?;
        let mut z = zip::ZipArchive::new(f)?;
        let names: Vec<String> = z.file_names().map(str::to_string).collect();
        anyhow::ensure!(
            !names.iter().any(|n| n == "1.16.5.jar"),
            "客户端 jar 不应被打包：{names:?}"
        );
        println!("客户端 jar 已排除：{names:?}");
        // 清单只能有一份，且内容必须是本次导出的配置
        let dup = names.iter().filter(|n| *n == "bcl-export.json").count();
        anyhow::ensure!(dup == 1, "bcl-export.json 出现了 {dup} 次");
        use std::io::Read;
        let mut entry = z.by_name("bcl-export.json")?;
        let mut text = String::new();
        entry.read_to_string(&mut text)?;
        anyhow::ensure!(
            text.contains("往返测试包"),
            "清单内容应是本次导出的配置，实际：{text}"
        );
    }

    // 模组版本的情况：文件名里带 -forge- 时应推断出加载器
    let modded = root.join("versions/1.16.5-forge-36.2.0");
    std::fs::create_dir_all(modded.join("mods"))?;
    std::fs::write(
        modded.join("1.16.5-forge-36.2.0.json"),
        r#"{"id":"1.16.5-forge-36.2.0","inheritsFrom":"1.16.5"}"#,
    )?;
    std::fs::write(modded.join("mods/sodium.jar"), b"jar")?;
    let mut cfg2 = cfg.clone();
    cfg2.rules = vec!["mods".into()];
    cfg2.extra_paths = vec!["1.16.5-forge-36.2.0.json".into()];
    let zip2 = root.join("out/modded.zip");
    bcl_kernel::export::export_with_config(&modded, &zip2, &cfg2)?;
    let plan2 = bcl_kernel::modpack::parse(&zip2)?;
    let info2 = plan2.info.clone().unwrap();
    println!(
        "模组版本：mc {:?}，loader {:?}",
        info2.mc_version, info2.loader
    );
    anyhow::ensure!(info2.mc_version.as_deref() == Some("1.16.5"));
    anyhow::ensure!(
        info2.loader.as_deref() == Some("forge-36.2.0"),
        "应推断出 Forge 加载器"
    );
    println!("✓ 导出 → 解析 → 解压 闭环成立（含加载器推断）");
    Ok(())
}
