//! 用真实安装出来的实例验证 Java 需求区间（含 OptiFine 检测与发布时间兜底）。
use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    // 复用 modpack_optifine 例子装出来的实例（1.12.2 + OptiFine）
    let game = PathBuf::from("/tmp/bcl-mp-optifine");
    std::env::set_var("BCL_GAME_DIR", &game);
    let dir = game.join("versions/OptiFine测试");
    if !dir.join("OptiFine测试.json").is_file() {
        println!("跳过：先运行 modpack_optifine 例子生成实例");
        return Ok(());
    }
    let mut inst = bcl_kernel::instance::Instance::new("OptiFine测试", &dir);
    inst.load()?;
    let json = inst.json.as_ref().unwrap();
    // 老格式（1.12-）把 tweakClass 写在 minecraftArguments 里
    let has_optifine = json
        .minecraft_arguments
        .as_deref()
        .map(|s| s.contains("optifine.OptiFineTweaker"))
        .unwrap_or(false)
        || json
            .arguments
            .as_ref()
            .map(|a| {
                a.game.iter().chain(a.jvm.iter()).any(|v| {
                    v.as_str()
                        .map(|s| s.contains("optifine.OptiFineTweaker"))
                        .unwrap_or(false)
                })
            })
            .unwrap_or(false);
    println!(
        "merged minecraftArguments = {:?}",
        json.minecraft_arguments
            .as_deref()
            .map(|s| &s[..s.len().min(120)])
    );
    let release = json.release_time.clone();
    let (min, upper) = bcl_kernel::java::bounds_for_release(
        &inst.mc_version,
        release.as_deref(),
        has_optifine,
        None,
    );
    println!(
        "实例 {}：mc={} optifine={} release={:?} → 需要 Java [{}..{})",
        inst.id,
        inst.mc_version,
        has_optifine,
        release,
        min,
        upper.map(|u| u.to_string()).unwrap_or_else(|| "∞".into())
    );
    // 1.12.2 + OptiFine：最高 Java 8
    assert!(has_optifine, "应当识别出 OptiFine");
    assert_eq!(
        (min, upper),
        (8, Some(9)),
        "1.12.2 + OptiFine 应限制到 Java 8"
    );
    // 只有 Java 21 时必须明确报错，而不是硬启动
    let only21 = bcl_kernel::java::pick_major(&[21], min, upper);
    println!("只有 Java 21 时：{only21:?}");
    assert!(only21.is_err());
    println!("✓ OptiFine 检测与 Java 区间正确");
    Ok(())
}
