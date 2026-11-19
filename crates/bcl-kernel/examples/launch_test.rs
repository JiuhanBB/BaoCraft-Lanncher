//! 真机启动验证：启动游戏，等它打出启动标志，再结束进程。
//!
//! 运行：`cargo run -p bcl-kernel --example launch_test -- 1.21.4`

use std::time::Duration;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let version = std::env::args().nth(1).unwrap_or_else(|| "1.21.4".into());
    let dir = std::env::temp_dir().join("bcl-install-test");
    std::env::set_var("BCL_GAME_DIR", &dir);

    let mut list = bcl_kernel::instance::Instance::scan_dir(&dir.join("versions"));
    for inst in &mut list {
        inst.load()?;
    }
    let Some(inst) = list.iter().find(|i| i.id == version) else {
        // 真机启动需要真实装好的实例；没有就明确跳过，而不是让整个例子失败。
        println!("跳过：没有实例 {version}");
        println!(
            "用法：先装好该版本，再 `cargo run -p bcl-kernel --example launch_test -- {version}`"
        );
        return Ok(());
    };
    println!(
        "实例 {}，状态 {:?}，loader {}",
        inst.id,
        inst.state,
        inst.loader.name()
    );

    let java = bcl_kernel::java::detect(vec![])
        .await
        .into_iter()
        .next()
        .ok_or_else(|| anyhow::anyhow!("没找到 Java"))?;
    println!("Java：{} ({})", java.display(), java.path.display());

    let auth = bcl_kernel::auth::offline("BCLTester");
    let json = inst.resolve_json()?;
    let params = bcl_kernel::launch::LaunchParams {
        ram_mb: 2048,
        window_width: 854,
        window_height: 480,
        ..Default::default()
    };
    let plan = bcl_kernel::launch::build_plan(inst, &json, &java.path, &auth, &params)?;
    println!(
        "主类 {}，classpath {} 项",
        plan.main_class,
        plan.classpath.len()
    );

    println!("\n=== 启动 ===");
    let mut process = bcl_kernel::launch::launch(&plan).await?;
    println!("PID {:?}", process.pid());

    let deadline = std::time::Instant::now() + Duration::from_secs(120);
    let mut seen_start = false;
    let mut all_lines: Vec<String> = Vec::new();

    while std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let lines = process.drain_log();
        for line in &lines {
            all_lines.push(line.clone());
            // 打印关键行
            if line.contains("Setting user")
                || line.contains("Backend library")
                || line.contains("LWJGL")
                || line.contains("OpenAL")
                || line.contains("Narrator")
                || line.contains("Created:")
                || line.contains("Reloading ResourceManager")
            {
                println!("  {line}");
            }
            if line.contains("Setting user") || line.contains("Backend library") {
                seen_start = true;
            }
        }
        if let Some(status) = process.child.try_wait()? {
            println!("\n进程已退出：{status}");
            println!("共捕获 {} 行日志", all_lines.len());
            if !seen_start {
                println!("\n=== 末 30 行 ===");
                for line in all_lines.iter().rev().take(30).rev() {
                    println!("  {line}");
                }
            }
            return Ok(());
        }
        if seen_start && all_lines.len() > 20 {
            // 已经确认启动成功，再等两秒让它建窗口
            tokio::time::sleep(Duration::from_secs(3)).await;
            for line in process.drain_log() {
                all_lines.push(line);
            }
            break;
        }
    }

    println!("\n=== 结束进程 ===");
    process.kill().await?;
    tokio::time::sleep(Duration::from_millis(500)).await;

    let started = all_lines.iter().any(|l| {
        l.contains("Setting user")
            || l.contains("Backend library")
            || l.contains("LWJGL")
            || l.contains("OpenAL")
    });
    println!("捕获日志 {} 行", all_lines.len());
    if started {
        println!("=== 启动验证通过：游戏已进入初始化阶段 ===");
        println!("\n关键日志：");
        for line in all_lines
            .iter()
            .filter(|l| {
                l.contains("Setting user")
                    || l.contains("Backend library")
                    || l.contains("LWJGL")
                    || l.contains("OpenAL")
                    || l.contains("Narrator")
            })
            .take(8)
        {
            println!("  {line}");
        }
    } else {
        println!("=== 未检测到启动标志，末 40 行 ===");
        for line in all_lines.iter().rev().take(40).rev() {
            println!("  {line}");
        }
    }
    Ok(())
}
