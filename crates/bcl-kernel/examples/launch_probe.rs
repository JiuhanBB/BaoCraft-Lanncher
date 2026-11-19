//! 用一个自己编译的 Java 探针类当「游戏」，跑通整条启动链路（不需要图形界面）。
use bcl_kernel::launch::{build_plan, launch, LaunchParams};
use std::path::PathBuf;
use std::process::Command;

fn build_probe_jar(dir: &PathBuf) -> anyhow::Result<PathBuf> {
    let src = dir.join("Probe.java");
    std::fs::write(
        &src,
        r#"
public class Probe {
    public static void main(String[] a) throws Exception {
        System.out.println("PROBE-START");
        System.out.println("ARGS=" + a.length);
        for (String s : a) System.out.println("ARG:" + s);
        System.out.println("ENC=" + System.getProperty("file.encoding"));
        System.out.println("LIBPATH=" + System.getProperty("java.library.path"));
        System.out.println("CP=" + System.getProperty("java.class.path"));
        System.out.println("NICE-OK");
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
    let javac = "/home/jiuhanbb/.local/opt/jdk-21/bin/javac";
    let status = Command::new(javac).arg("-d").arg(dir).arg(&src).status()?;
    anyhow::ensure!(status.success(), "javac 失败");
    // 打包成 jar
    let jar = dir.join("probe.jar");
    let f = std::fs::File::create(&jar)?;
    let mut w = zip::ZipWriter::new(f);
    let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
    use std::io::Write;
    w.start_file("Probe.class", opts)?;
    w.write_all(&std::fs::read(dir.join("Probe.class"))?)?;
    w.finish()?;
    Ok(jar)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let java = PathBuf::from("/home/jiuhanbb/.local/opt/jdk-21/bin/java");
    if !java.is_file() {
        println!("跳过：没有 Java 21");
        return Ok(());
    }
    let root = PathBuf::from("/tmp/bcl-launch-probe");
    let _ = std::fs::remove_dir_all(&root);
    let vdir = root.join("versions/probe");
    std::fs::create_dir_all(&vdir)?;
    std::env::set_var("BCL_GAME_DIR", &root);

    let jar = build_probe_jar(&vdir)?;
    // 版本 JSON：把主类指向探针，带上典型的现代参数
    let json: bcl_kernel::meta::VersionJson = serde_json::from_str(
        r#"{"id":"probe","type":"release","mainClass":"Probe",
            "arguments":{"game":["--username","${auth_player_name}",
                                 "--version","${version_name}",
                                 "--gameDir","${game_directory}"]}}"#,
    )?;
    // build_probe_jar 已经把 jar 写成 vdir/probe.jar，这里不能再 copy 到自身（会把文件截断）
    anyhow::ensure!(
        jar.is_file() && std::fs::metadata(&jar)?.len() > 0,
        "探针 jar 为空"
    );
    let inst = bcl_kernel::instance::Instance::new("probe", &vdir);

    let plan = build_plan(
        &inst,
        &json,
        &java,
        &bcl_kernel::auth::offline("Steve"),
        &LaunchParams::default(),
    )?;
    println!("计划参数：{} 个", plan.args.len());
    println!("命令行：{}", plan.to_command_line());

    let mut proc = launch(&plan).await?;
    let status = proc.child.wait().await?;
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    let log: Vec<String> = proc.log.lock().unwrap().iter().cloned().collect();

    println!("退出码：{status}");
    println!("--- 完整日志（{} 行）---", log.len());
    for l in &log {
        println!("{l}");
    }
    let started = log.iter().any(|l| l.contains("PROBE-START"));
    let ended = log.iter().any(|l| l.contains("PROBE-END"));
    let user = log.iter().any(|l| l.contains("ARG:Steve"));
    println!(
        "{}",
        if status.success() && started && ended && user {
            "✓ 启动链路打通（进程起来、参数正确、日志可读、正常退出）"
        } else {
            "✗ 启动链路异常"
        }
    );
    Ok(())
}
