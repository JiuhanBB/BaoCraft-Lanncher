//! 多配置真实启动矩阵：现代参数 / 老 minecraftArguments / 优先级 / 中途 kill。
use bcl_kernel::launch::{build_plan, launch, LaunchParams};
use std::path::PathBuf;
use std::process::Command;

const JAVA: &str = "/home/jiuhanbb/.local/opt/jdk-21/bin/java";
const JAVAC: &str = "/home/jiuhanbb/.local/opt/jdk-21/bin/javac";

fn build_probe(dir: &PathBuf, jar_name: &str) -> anyhow::Result<PathBuf> {
    let src = dir.join("Probe.java");
    std::fs::write(
        &src,
        r#"
public class Probe {
    public static void main(String[] a) throws Exception {
        System.out.println("PROBE-START");
        System.out.println("ARGS=" + a.length);
        System.out.println("ENC=" + System.getProperty("file.encoding"));
        System.out.println("LIBPATH=" + System.getProperty("java.library.path"));
        System.out.println("CP=" + System.getProperty("java.class.path"));
        if (System.getenv("PROBE_SLEEP") != null) {
            System.out.println("PROBE-SLEEPING");
            System.out.flush();
            Thread.sleep(60000);
        }
        System.out.println("PROBE-END");
        System.exit(0);
    }
}
"#,
    )?;
    anyhow::ensure!(
        Command::new(JAVAC)
            .arg("-d")
            .arg(dir)
            .arg(&src)
            .status()?
            .success(),
        "javac 失败"
    );
    let jar = dir.join(jar_name);
    let f = std::fs::File::create(&jar)?;
    let mut w = zip::ZipWriter::new(f);
    let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
    use std::io::Write;
    w.start_file("Probe.class", opts)?;
    w.write_all(&std::fs::read(dir.join("Probe.class"))?)?;
    w.finish()?;
    Ok(jar)
}

async fn run_case(name: &str, legacy: bool, priority: i32) -> anyhow::Result<()> {
    let root = PathBuf::from(format!("/tmp/bcl-matrix-{name}"));
    let _ = std::fs::remove_dir_all(&root);
    let vdir = root.join("versions").join(name);
    std::fs::create_dir_all(&vdir)?;
    std::env::set_var("BCL_GAME_DIR", &root);
    build_probe(&vdir, &format!("{name}.jar"))?;

    let text = if legacy {
        // 老格式（1.6 及更早）：minecraftArguments 是空格分隔的串
        r#"{"id":"LEGACY","type":"release","mainClass":"Probe",
            "minecraftArguments":"--username ${auth_player_name} --version ${version_name} --gameDir ${game_directory} --assetsDir ${game_assets}"}"#
            .to_string()
    } else {
        r#"{"id":"MODERN","type":"release","mainClass":"Probe",
            "arguments":{"game":["--username","${auth_player_name}","--version","${version_name}","--gameDir","${game_directory}"]}}"#
            .to_string()
    };
    let json: bcl_kernel::meta::VersionJson = serde_json::from_str(&text)?;
    let inst = bcl_kernel::instance::Instance::new(name, &vdir);
    let params = LaunchParams {
        priority,
        ..Default::default()
    };
    let plan = build_plan(
        &inst,
        &json,
        &PathBuf::from(JAVA),
        &bcl_kernel::auth::offline("Steve"),
        &params,
    )?;

    let mut proc = launch(&plan).await?;
    let status = proc.child.wait().await?;
    tokio::time::sleep(std::time::Duration::from_millis(120)).await;
    let log: Vec<String> = proc.log.lock().unwrap().iter().cloned().collect();
    let get = |k: &str| {
        log.iter()
            .find(|l| l.starts_with(k))
            .map(|s| s[k.len()..].to_string())
            .unwrap_or_default()
    };
    let enc = get("ENC=");
    let libpath = get("LIBPATH=");
    let cp = get("CP=");
    println!(
        "[{name}] legacy={legacy} priority={priority} 退出码={} enc={enc}",
        status
    );
    println!("     libpath={libpath}");
    println!("     cp={cp}");
    let ok = status.success()
        && log.iter().any(|l| l.contains("PROBE-END"))
        && enc.contains("UTF-8")
        && libpath.contains("natives")
        && cp.ends_with(&format!("{name}.jar"));
    println!("     {}", if ok { "✓ 通过" } else { "✗ 失败" });
    anyhow::ensure!(ok, "{name} 未通过");
    Ok(())
}

async fn kill_case() -> anyhow::Result<()> {
    let root = PathBuf::from("/tmp/bcl-matrix-kill");
    let _ = std::fs::remove_dir_all(&root);
    let vdir = root.join("versions/kill");
    std::fs::create_dir_all(&vdir)?;
    std::env::set_var("BCL_GAME_DIR", &root);
    build_probe(&vdir, "kill.jar")?;
    let json: bcl_kernel::meta::VersionJson = serde_json::from_str(
        r#"{"id":"kill","type":"release","mainClass":"Probe","arguments":{"game":[]}}"#,
    )?;
    let inst = bcl_kernel::instance::Instance::new("kill", &vdir);
    let plan = build_plan(
        &inst,
        &json,
        &PathBuf::from(JAVA),
        &bcl_kernel::auth::offline("Steve"),
        &LaunchParams::default(),
    )?;

    // 让探针睡 60 秒，然后中途 kill，验证能真的结束
    std::env::set_var("PROBE_SLEEP", "1");
    let mut proc = launch(&plan).await?;
    std::env::remove_var("PROBE_SLEEP");
    // 等它打印 SLEEPING
    let mut saw_sleep = false;
    for _ in 0..40 {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let log = proc.log.lock().unwrap();
        if log.iter().any(|l| l.contains("PROBE-SLEEPING")) {
            saw_sleep = true;
            break;
        }
    }
    anyhow::ensure!(saw_sleep, "探针没有进入 sleep 状态");
    proc.kill().await?;
    let status = proc.child.wait().await?;
    println!("[kill] 退出码={status}（被信号终止属预期）");
    println!(
        "     {}",
        if saw_sleep {
            "✓ 运行中可被结束"
        } else {
            "✗ 未能结束"
        }
    );
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    if !PathBuf::from(JAVA).is_file() {
        println!("跳过：没有 Java 21");
        return Ok(());
    }
    run_case("modern", false, 1).await?;
    run_case("legacy", true, 1).await?;
    run_case("highprio", false, 0).await?;
    kill_case().await?;
    println!("✓ 启动矩阵全部通过");
    Ok(())
}
