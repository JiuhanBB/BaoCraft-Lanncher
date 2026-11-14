//! 检查「Forge + OptiFine」链式实例的启动计划是否正确（jar / 主类 / classpath / tweakClass）。
use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    let root = PathBuf::from("/tmp/bcl-pack-chain");
    std::env::set_var("BCL_GAME_DIR", &root);
    let dir = root.join("versions/链式测试");
    if !dir.join("链式测试.json").is_file() {
        println!("跳过：先运行 bcl_pack_chain 生成实例");
        return Ok(());
    }
    let mut inst = bcl_core::instance::Instance::new("链式测试", &dir);
    inst.load()?;
    println!(
        "状态：{:?}，mc={}，loader={:?}",
        inst.state, inst.mc_version, inst.loader
    );

    let json = inst.resolve_json()?;
    println!("主类：{:?}", json.main_class);
    println!("jar：{}", inst.jar_path().display());

    let java = PathBuf::from("/home/jiuhanbb/.local/share/BCL/runtime/jre-legacy/bin/java");
    let plan = bcl_core::launch::build_plan(
        &inst,
        &json,
        &java,
        &bcl_core::auth::offline("Steve"),
        &bcl_core::launch::LaunchParams::default(),
    )?;
    let joined = plan.args.join(" ");
    let tweaks: Vec<&String> = plan
        .args
        .iter()
        .enumerate()
        .filter(|(i, a)| *a == "--tweakClass" && i + 1 < plan.args.len())
        .map(|(i, _)| &plan.args[i + 1])
        .collect();
    println!("tweakClass：{tweaks:?}");
    println!("classpath 项数：{}", plan.classpath.len());
    let has_forge = plan
        .classpath
        .iter()
        .any(|p| p.to_string_lossy().contains("minecraftforge"));
    let has_optifine = plan
        .classpath
        .iter()
        .any(|p| p.to_string_lossy().contains("optifine"));
    println!("classpath 含 forge：{has_forge}，含 optifine：{has_optifine}");
    println!("参数里残留 ${{}}：{}", joined.contains("${"));

    anyhow::ensure!(
        json.main_class.as_deref() == Some("net.minecraft.launchwrapper.Launch"),
        "主类应是 launchwrapper"
    );
    anyhow::ensure!(
        tweaks.iter().any(|t| t.contains("FMLTweaker")),
        "缺少 Forge 的 tweakClass：{tweaks:?}"
    );
    anyhow::ensure!(
        tweaks.iter().any(|t| t.contains("OptiFineTweaker")),
        "缺少 OptiFine 的 tweakClass：{tweaks:?}"
    );
    anyhow::ensure!(
        inst.loader == bcl_core::instance::LoaderKind::Forge,
        "加载器应识别为 Forge，实际 {:?}",
        inst.loader
    );
    anyhow::ensure!(inst.modable(), "Forge 实例应当可以装 Mod");
    anyhow::ensure!(has_forge, "classpath 缺少 Forge 的库");
    anyhow::ensure!(has_optifine, "classpath 缺少 OptiFine");
    anyhow::ensure!(!joined.contains("${"), "还有未替换的占位符");
    println!("✓ 链式实例的启动计划正确（jar/主类/classpath/双 tweakClass）");
    Ok(())
}
