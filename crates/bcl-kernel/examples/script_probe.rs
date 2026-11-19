//! 真跑一遍导出的启动脚本：验证参数转义（空格 / $ / 中文路径）在 shell 里成立。
use bcl_kernel::launch::{build_plan, LaunchParams};
use std::path::PathBuf;
use std::process::Command;

const JAVAC: &str = "/home/jiuhanbb/.local/opt/jdk-21/bin/javac";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let java = PathBuf::from("/home/jiuhanbb/.local/opt/jdk-21/bin/java");
    if !java.is_file() {
        println!("跳过：没有 Java 21");
        return Ok(());
    }
    // 故意用带空格和中文的目录
    let root = PathBuf::from("/tmp/bcl script 脚本测试");
    let _ = std::fs::remove_dir_all(&root);
    let vdir = root.join("versions/with space");
    std::fs::create_dir_all(&vdir)?;
    std::env::set_var("BCL_GAME_DIR", &root);

    std::fs::write(
        vdir.join("S.java"),
        r#"
public class S {
    public static void main(String[] a) {
        System.out.println("SCRIPT-START");
        System.out.println("FOO=" + System.getProperty("bcl.foo"));
        System.out.println("SCRIPT-END");
        System.exit(0);
    }
}
"#,
    )?;
    anyhow::ensure!(
        Command::new(JAVAC)
            .arg("-d")
            .arg(&vdir)
            .arg(vdir.join("S.java"))
            .status()?
            .success(),
        "javac 失败"
    );
    // 打成 jar
    {
        use std::io::Write;
        let jar = vdir.join("with space.jar");
        let f = std::fs::File::create(&jar)?;
        let mut w = zip::ZipWriter::new(f);
        let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
        w.start_file("S.class", opts)?;
        w.write_all(&std::fs::read(vdir.join("S.class"))?)?;
        w.finish()?;
    }

    let json: bcl_kernel::meta::VersionJson = serde_json::from_str(
        r#"{"id":"with space","type":"release","mainClass":"S","arguments":{"game":[]}}"#,
    )?;
    let inst = bcl_kernel::instance::Instance::new("with space", &vdir);
    let params = LaunchParams {
        // 带 $ 的参数：如果引号写错，shell 会把它展开成空
        extra_jvm: vec!["-Dbcl.foo=$HOME 的值".into()],
        ..Default::default()
    };
    let plan = build_plan(
        &inst,
        &json,
        &java,
        &bcl_kernel::auth::offline("Steve"),
        &params,
    )?;
    let script = root.join("启动 脚本.sh");
    plan.save_script(&script)?;
    println!("脚本：{}", script.display());
    println!("命令行：{}", plan.to_command_line());

    let out = Command::new("bash").arg(&script).output()?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    for l in stdout.lines().take(6) {
        println!("  {l}");
    }
    if !out.status.success() {
        println!("stderr: {}", String::from_utf8_lossy(&out.stderr));
    }
    let ok = out.status.success() && stdout.contains("SCRIPT-END");
    // $HOME 没有被展开 → FOO 里应保留字面量 $HOME
    let literal = stdout.contains("$HOME");
    println!(
        "{}",
        if ok && literal {
            "✓ 导出的脚本可执行，且 $ 未被展开（转义正确）"
        } else {
            "✗ 脚本执行或转义有问题"
        }
    );
    Ok(())
}
