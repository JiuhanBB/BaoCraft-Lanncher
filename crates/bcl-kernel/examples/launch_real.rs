//! 真机启动：把装好的实例真的跑起来，等日志出现「已进入游戏」的标志再退出。
//!
//! 运行：`cargo run -p bcl-kernel --example launch_real -- 1.12.2`
//!
//! 需要图形环境（X11/Wayland + OpenGL）。没有显示服务时会明确跳过。

use std::time::{Duration, Instant};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let version = std::env::args().nth(1).unwrap_or_else(|| "1.12.2".into());
    // 第二个参数可以指定游戏目录（默认用 install 例子的目录），
    // 这样也能验证整合包装出来的实例。
    let dir = std::env::args()
        .nth(2)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("bcl-install-test"));
    std::env::set_var("BCL_GAME_DIR", &dir);

    let has_display = std::env::var("DISPLAY").is_ok() || std::env::var("WAYLAND_DISPLAY").is_ok();
    let mut list = bcl_kernel::instance::Instance::scan_dir(&dir.join("versions"));
    for inst in &mut list {
        inst.load()?;
    }
    let Some(inst) = list.iter().find(|i| i.id == version) else {
        println!("跳过：没有实例 {version}（先跑 `cargo run -p bcl-kernel --example install -- {version}`）");
        return Ok(());
    };
    if !has_display {
        println!("跳过：当前环境没有图形服务（DISPLAY / WAYLAND_DISPLAY 都没有）");
        return Ok(());
    }
    if !inst.launchable() {
        println!("跳过：实例状态 {:?}（{}）", inst.state, inst.info);
        return Ok(());
    }

    // 选 Java：用产品里的同一套逻辑（最低要求 + 已装版本里挑最低够用的）
    let need = bcl_kernel::java::required_major_for(&inst.mc_version);
    let all = bcl_kernel::java::detect(vec![]).await;
    let majors: Vec<i32> = all.iter().map(|j| j.major).collect();
    let picked = match bcl_kernel::java::pick_major(&majors, need, None) {
        Ok(Some(m)) => m,
        Ok(None) => {
            println!("跳过：没有满足 ≥{need} 的 Java（需求来自 {version}）");
            return Ok(());
        }
        Err(e) => {
            println!("跳过：{e}（需求来自 {version}，需要 ≥{need}）");
            return Ok(());
        }
    };
    let Some(java) = all.iter().find(|j| j.major == picked) else {
        println!("跳过：选出的 Java {picked} 不在扫描结果里");
        return Ok(());
    };
    println!(
        "启动 {}，Java {}（{}），状态 {:?}",
        inst.display_name(),
        java.major,
        java.path.display(),
        inst.state
    );

    let json = inst.resolve_json()?;
    let auth = bcl_kernel::auth::offline("TestPlayer");
    let params = bcl_kernel::launch::LaunchParams {
        ram_mb: 2048,
        window_width: 854,
        window_height: 480,
        ..Default::default()
    };
    let plan = bcl_kernel::launch::build_plan(inst, &json, &java.path, &auth, &params)?;

    let mut proc = bcl_kernel::launch::launch(&plan).await?;
    println!("已启动，PID {:?}", proc.pid());

    let deadline = Instant::now() + Duration::from_secs(120);
    let mut started = false;
    let mut tail: Vec<String> = Vec::new();
    while Instant::now() < deadline {
        if let Some(code) = proc.try_wait()? {
            println!("游戏提前退出，退出码 {code:?}");
            break;
        }
        let lines = proc.drain_log();
        for line in &lines {
            if bcl_kernel::launch::looks_like_started(std::slice::from_ref(line)) {
                started = true;
                println!("✓ 检测到启动标志：{}", line.trim());
            }
        }
        tail.extend(lines);
        if started {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    // 等一会儿让主界面渲染出来（如果真的起来了）
    if started {
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
    let alive = proc.try_wait()?.is_none();
    println!("进程仍在运行：{alive}");
    // tokio 的 kill 是异步的：不 await 就请求不到信号（进程会残留）。
    // 这条路径就是 UI「结束游戏」用的路径，所以必须验证进程真的没了。
    let pid = proc.pid();
    proc.kill().await?;
    match tokio::time::timeout(Duration::from_secs(15), proc.child.wait()).await {
        Ok(Ok(status)) => println!("已结束游戏进程，退出状态：{status:?}"),
        Ok(Err(e)) => println!("等待退出失败：{e}"),
        Err(_) => anyhow::bail!("kill 之后 15 秒进程仍未退出"),
    }
    if let Some(pid) = pid {
        let gone = !std::path::Path::new(&format!("/proc/{pid}")).exists();
        anyhow::ensure!(gone, "进程 {pid} 仍然存在");
        println!("✓ 进程 {pid} 已消失（结束游戏路径有效）");
    }

    if !started {
        println!("\n最后 15 行输出：");
        for l in tail.iter().rev().take(15).collect::<Vec<_>>().iter().rev() {
            println!("  {}", l.trim());
        }
    }
    anyhow::ensure!(started, "没有等到启动标志");
    println!("✓ 真实启动成功（实例 {}，Java {}）", inst.id, java.major);
    Ok(())
}
