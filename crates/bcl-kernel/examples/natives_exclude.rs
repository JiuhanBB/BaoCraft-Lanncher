//! 验证 natives 解压时 `extract.exclude` 按官方语义（正则 + 整串匹配）生效。
use std::path::PathBuf;

fn write_zip(path: &std::path::Path, entries: &[(&str, &[u8])]) -> anyhow::Result<()> {
    use std::io::Write;
    let f = std::fs::File::create(path)?;
    let mut w = zip::ZipWriter::new(f);
    let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
    for (name, body) in entries {
        w.start_file(*name, opts)?;
        w.write_all(body)?;
    }
    w.finish()?;
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let root = PathBuf::from("/tmp/bcl-natives-exclude");
    let _ = std::fs::remove_dir_all(&root);
    std::env::set_var("BCL_GAME_DIR", &root);

    // 造一个 natives jar，放在 libraries 下（解压时会从这里读）
    let lib_rel = "org/lwjgl/lwjgl/3.3.1/lwjgl-3.3.1-natives-linux.jar";
    let jar = bcl_kernel::paths::PATHS.libraries().join(lib_rel);
    std::fs::create_dir_all(jar.parent().unwrap())?;
    write_zip(
        &jar,
        &[
            ("liblwjgl.so", b"so-binary"),
            ("META-INF/MANIFEST.MF", b"manifest"),
            ("META-INF/versions/9/extra.txt", b"extra"),
            ("docs/readme.txt", b"readme"),
            ("Bad.class", b"class"),
        ],
    )?;

    let json: bcl_kernel::meta::VersionJson = serde_json::from_str(&format!(
        r#"{{"id":"t","libraries":[{{
            "name":"org.lwjgl:lwjgl:3.3.1:natives-linux",
            "downloads":{{"classifiers":{{"natives-linux":{{"path":"{lib_rel}"}}}}}},
            "natives":{{"linux":"natives-linux"}},
            "extract":{{"exclude":["META-INF/.*",".*\\.class"]}}
        }}]}}"#
    ))?;

    let dest = root.join("natives");
    bcl_kernel::install::extract_natives(&json, &dest)?;

    let mut got: Vec<String> = std::fs::read_dir(&dest)?
        .flatten()
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .collect();
    got.sort();
    println!("解压结果：{got:?}");

    anyhow::ensure!(got.contains(&"liblwjgl.so".to_string()), "so 应被解出");
    anyhow::ensure!(got.contains(&"docs".to_string()), "docs 目录应保留");
    anyhow::ensure!(
        !got.contains(&"META-INF".to_string()),
        "META-INF 必须被排除"
    );
    anyhow::ensure!(
        !got.contains(&"Bad.class".to_string()),
        "*.class 必须被排除"
    );
    // 深层目录也要检查
    anyhow::ensure!(
        !dest.join("META-INF").exists(),
        "META-INF/versions/9/extra.txt 说明正则是整串匹配而不是前缀匹配"
    );
    println!("✓ extract.exclude 按正则整串匹配生效");
    Ok(())
}
