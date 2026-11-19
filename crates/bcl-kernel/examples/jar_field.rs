//! 验证版本 JSON 的 `jar` 字段优先级（独立进程，避免污染测试进程的 PATHS）。
use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    let root = PathBuf::from("/tmp/bcl-jarfield-demo");
    let _ = std::fs::remove_dir_all(&root);
    let versions = root.join("versions");
    std::env::set_var("BCL_GAME_DIR", &root);

    // 原版
    let base = versions.join("1.16.5");
    std::fs::create_dir_all(&base)?;
    std::fs::write(base.join("1.16.5.json"), r#"{"id":"1.16.5"}"#)?;
    std::fs::write(base.join("1.16.5.jar"), b"base-jar")?;

    // 继承版本：自己目录里也有 jar，但 json 明确写 "jar": "1.16.5"
    let child = versions.join("1.16.5-forge-36.2.0");
    std::fs::create_dir_all(&child)?;
    std::fs::write(
        child.join("1.16.5-forge-36.2.0.json"),
        r#"{"id":"1.16.5-forge-36.2.0","inheritsFrom":"1.16.5","jar":"1.16.5"}"#,
    )?;
    std::fs::write(child.join("1.16.5-forge-36.2.0.jar"), b"own-jar")?;

    let inst = bcl_kernel::instance::Instance::new("1.16.5-forge-36.2.0", &child);
    let got = inst.jar_path();
    println!("jar_path → {}", got.display());
    let json = inst.resolve_json()?;
    println!("合并后的 jar 字段：{:?}", json.jar);

    anyhow::ensure!(
        got == base.join("1.16.5.jar"),
        "应当使用 jar 字段指向的 1.16.5.jar"
    );
    anyhow::ensure!(json.jar.as_deref() == Some("1.16.5"));
    println!("✓ jar 字段优先于同名 jar 与继承链");

    // 没有 jar 字段时退回自己的 jar
    let plain = versions.join("plain");
    std::fs::create_dir_all(&plain)?;
    std::fs::write(plain.join("plain.json"), r#"{"id":"plain"}"#)?;
    std::fs::write(plain.join("plain.jar"), b"x")?;
    let p = bcl_kernel::instance::Instance::new("plain", &plain);
    anyhow::ensure!(p.jar_path() == plain.join("plain.jar"));
    println!("✓ 无 jar 字段时用自己的 jar");
    Ok(())
}
