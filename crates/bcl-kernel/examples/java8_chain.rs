//! 完整链路：老版本 + OptiFine 的 Java 需求 → 选中自动下载的 Java 8 → 真实跑起来。
use bcl_kernel::launch::{build_plan, launch, LaunchParams};
use std::path::PathBuf;
use std::process::Command;

const JAVAC: &str = "/home/jiuhanbb/.local/opt/jdk-21/bin/javac";

fn build_probe(dir: &PathBuf, name: &str) -> anyhow::Result<PathBuf> {
    let src = dir.join("Probe8.java");
    std::fs::write(
        &src,
        r#"
public class Probe8 {
    public static void main(String[] a) {
        System.out.println("PROBE8-START");
        System.out.println("JAVA=" + System.getProperty("java.version"));
        System.out.println("PROBE8-END");
        System.exit(0);
    }
}
"#,
    )?;
    // 关键：按 Java 8 的 class 版本编译，才能真正在老 JRE 上跑
    anyhow::ensure!(
        Command::new(JAVAC)
            .args(["--release", "8", "-d"])
            .arg(dir)
            .arg(&src)
            .status()?
            .success(),
        "javac --release 8 失败"
    );
    let jar = dir.join(name);
    let f = std::fs::File::create(&jar)?;
    let mut w = zip::ZipWriter::new(f);
    let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
    use std::io::Write;
    w.start_file("Probe8.class", opts)?;
    w.write_all(&std::fs::read(dir.join("Probe8.class"))?)?;
    w.finish()?;
    Ok(jar)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // 1) 扫描本机 Java（应当同时看到自动下载的 8 与系统 21）
    let list = bcl_kernel::java::detect(Vec::new()).await;
    let majors: Vec<i32> = list.iter().map(|j| j.major).collect();
    println!("检测到 Java：{majors:?}");
    for j in &list {
        println!("  Java {} → {}", j.major, j.path.display());
    }

    // 2) 1.12.2 + OptiFine 的需求区间
    let (min, upper) = bcl_kernel::java::bounds_for_release(
        "1.12.2",
        Some("2017-09-18T08:39:46+08:00"),
        true,
        None,
    );
    println!("1.12.2 + OptiFine 需要 Java [{min}..{upper:?})");

    // 3) 在候选里挑
    let picked =
        bcl_kernel::java::pick_major(&majors, min, upper).map_err(|e| anyhow::anyhow!(e))?;
    println!("选中主版本：{picked:?}");
    anyhow::ensure!(picked == Some(8), "应当选中 Java 8");
    // 现代版本仍应选 21，而不是被"最低版本"规则带偏到 8
    let (m21, u21) = bcl_kernel::java::bounds_for_release("1.20.6", None, false, None);
    let p21 = bcl_kernel::java::pick_major(&majors, m21, u21).map_err(|e| anyhow::anyhow!(e))?;
    println!("1.20.6 需要 Java [{m21}..{u21:?}) → 选中 {p21:?}");
    anyhow::ensure!(p21 == Some(21), "1.20.6 应当选中 Java 21");
    // 1.8.9 + OptiFine 必须恰好 8
    let (m8, u8) = bcl_kernel::java::bounds_for_release("1.8.9", None, true, None);
    let p8 = bcl_kernel::java::pick_major(&majors, m8, u8).map_err(|e| anyhow::anyhow!(e))?;
    println!("1.8.9 + OptiFine 需要 Java [{m8}..{u8:?}) → 选中 {p8:?}");
    anyhow::ensure!(p8 == Some(8), "1.8.9 + OptiFine 应当选中 Java 8");

    let java8 = list.iter().find(|j| j.major == 8).ok_or_else(|| {
        anyhow::anyhow!("没有 Java 8，先运行 `cargo run --example jre -- 8 install`")
    })?;
    println!("使用：{}", java8.path.display());

    // 4) 真的用它跑一个 Java 8 字节码程序
    let root = PathBuf::from("/tmp/bcl-java8-chain");
    let _ = std::fs::remove_dir_all(&root);
    let vdir = root.join("versions/j8");
    std::fs::create_dir_all(&vdir)?;
    std::env::set_var("BCL_GAME_DIR", &root);
    build_probe(&vdir, "j8.jar")?;
    let json: bcl_kernel::meta::VersionJson = serde_json::from_str(
        r#"{"id":"j8","type":"release","mainClass":"Probe8","arguments":{"game":[]}}"#,
    )?;
    let inst = bcl_kernel::instance::Instance::new("j8", &vdir);
    let plan = build_plan(
        &inst,
        &json,
        &java8.path,
        &bcl_kernel::auth::offline("Steve"),
        &LaunchParams::default(),
    )?;
    let mut proc = launch(&plan).await?;
    let status = proc.child.wait().await?;
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    let log: Vec<String> = proc.log.lock().unwrap().iter().cloned().collect();
    for l in &log {
        println!("  {l}");
    }
    let ok = status.success() && log.iter().any(|l| l.contains("PROBE8-END"));
    println!(
        "{}",
        if ok {
            "✓ Java 8 链路打通（需求判定 → 选中 → 真实运行）"
        } else {
            "✗ Java 8 链路失败"
        }
    );
    Ok(())
}
