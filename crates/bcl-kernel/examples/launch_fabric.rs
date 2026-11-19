//! 端到端：真实安装 1.20.1 + Fabric，并把游戏真的跑起来。
//!
//! 与 launch_real（原版）、launch_forge（launchwrapper + TweakClass）不同，
//! 这条路径走 net.fabricmc.loader.impl.launch.knot.KnotClient，是第三条
//! 加载器启动链路。
//!
//! 运行：`cargo run -p bcl-kernel --example launch_fabric`
//! 需要图形环境 + 联网。没有显示服务时明确跳过。

use bcl_kernel::http::HttpClient;
use bcl_kernel::loader::{CancelToken, Task};
use bcl_kernel::loaders::{self, LoaderType};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const MC: &str = "1.20.1";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let game = PathBuf::from("/tmp/bcl-launch-fabric");
    // 不删目录：让 install_version 复用已下载且校验通过的文件。
    // --all 会反复跑这个例子，每次全量重下几百 MB 极易触发镜像限流，
    // 而"命中缓存"本身就是产品要验证的行为之一。
    std::fs::create_dir_all(&game)?;
    std::env::set_var("BCL_GAME_DIR", &game);

    let has_display = std::env::var("DISPLAY").is_ok() || std::env::var("WAYLAND_DISPLAY").is_ok();
    if !has_display {
        println!("跳过：当前环境没有图形服务（DISPLAY / WAYLAND_DISPLAY 都没有）");
        return Ok(());
    }

    let client = HttpClient::new(Default::default(), 60, 4, None)?;
    let cancel = CancelToken::new();

    // 1) 真实完整安装原版 1.20.1
    println!("=== 安装原版 {MC} ===");
    let settings = bcl_kernel::config::Settings::load(&game)?;
    let mut opts = bcl_kernel::download::DownloadOptions::from_settings(&settings);
    opts.concurrency = 16;
    opts.threads_per_file = 8;
    let installer = bcl_kernel::install::Installer::new(client.clone(), opts);
    let task = Task::new(format!("安装 {MC}"));
    let cancel_inner = task.cancel_token();
    let task_inner = task.clone();
    task.spawn(async move {
        installer
            .install_version(MC, &task_inner, &cancel_inner)
            .await
    });
    task.join().await?;
    let jar = bcl_kernel::paths::PATHS
        .version_dir(MC)
        .join(format!("{MC}.jar"));
    let jar_size = std::fs::metadata(&jar).map(|m| m.len()).unwrap_or(0);
    println!("原版 jar：{jar_size} 字节");
    anyhow::ensure!(jar_size > 1_000_000, "原版 jar 不完整（{jar_size} 字节）");

    // 2) 取一个稳定的 Fabric loader 版本并安装
    println!("=== 查询 Fabric loader ===");
    let versions = loaders::list_fabric(&client, MC, &cancel).await?;
    let stable = versions
        .iter()
        .find(|v| v.stable)
        .or_else(|| versions.first())
        .ok_or_else(|| anyhow::anyhow!("Fabric 没有可用版本"))?;
    println!("选用 Fabric loader {}", stable.version);
    let task = Task::new("装 Fabric");
    let fabric_id = loaders::install(
        &client,
        None,
        LoaderType::Fabric,
        MC,
        &stable.version,
        &task,
        &cancel,
    )
    .await?;
    println!("Fabric 实例：{fabric_id}");

    let dir = bcl_kernel::paths::PATHS.version_dir(&fabric_id);
    let mut inst = bcl_kernel::instance::Instance::new(&fabric_id, &dir);
    inst.load()?;
    println!(
        "实例：{}，状态 {:?}，加载器 {:?}，游戏 {}",
        inst.display_name(),
        inst.state,
        inst.loader,
        inst.mc_version
    );
    anyhow::ensure!(
        inst.launchable(),
        "Fabric 实例不可启动：{:?} {}",
        inst.state,
        inst.info
    );
    anyhow::ensure!(
        inst.loader == bcl_kernel::instance::LoaderKind::Fabric,
        "应识别为 Fabric，实际 {:?}",
        inst.loader
    );
    anyhow::ensure!(inst.mc_version == MC, "游戏版本应为 {MC}");

    let json = inst.resolve_json()?;
    println!("主类：{:?}", json.main_class);
    anyhow::ensure!(
        json.main_class
            .as_deref()
            .unwrap_or("")
            .contains("KnotClient"),
        "Fabric 主类应为 KnotClient：{:?}",
        json.main_class
    );

    // Java：按产品逻辑挑最低够用的
    let need = bcl_kernel::java::required_major_for(&inst.mc_version);
    let all = bcl_kernel::java::detect(vec![]).await;
    let majors: Vec<i32> = all.iter().map(|j| j.major).collect();
    let picked = match bcl_kernel::java::pick_major(&majors, need, None) {
        Ok(Some(m)) => m,
        Ok(None) => {
            println!("跳过：没有满足 ≥{need} 的 Java");
            return Ok(());
        }
        Err(e) => {
            println!("跳过：{e}");
            return Ok(());
        }
    };
    let java = all.iter().find(|j| j.major == picked).unwrap();
    println!("Java {}（{}）", java.major, java.path.display());

    let natives_before = std::fs::read_dir(dir.join("natives"))
        .map(|rd| rd.count())
        .unwrap_or(0);
    println!("build_plan 前 natives 目录文件数：{natives_before}");
    let plan = bcl_kernel::launch::build_plan(
        &inst,
        &json,
        &java.path,
        &bcl_kernel::auth::offline("TestPlayer"),
        &bcl_kernel::launch::LaunchParams {
            ram_mb: 2048,
            ..Default::default()
        },
    )?;
    let missing: Vec<String> = plan
        .classpath
        .iter()
        .filter(|p| !p.is_file())
        .map(|p| p.display().to_string())
        .collect();
    anyhow::ensure!(missing.is_empty(), "classpath 缺失：{missing:?}");
    anyhow::ensure!(
        plan.classpath
            .iter()
            .any(|p| p.to_string_lossy().contains("fabric-loader")),
        "classpath 里没有 fabric-loader"
    );
    let joined = plan.args.join(" ");
    anyhow::ensure!(!joined.contains("${"), "参数里仍有未替换占位符");
    println!(
        "classpath {} 项全部存在，含 fabric-loader",
        plan.classpath.len()
    );
    let natives_after = std::fs::read_dir(dir.join("natives"))
        .map(|rd| rd.count())
        .unwrap_or(0);
    println!("build_plan 后 natives 目录文件数：{natives_after}");
    anyhow::ensure!(
        natives_after == natives_before,
        "新格式不该解压 natives（{natives_before} → {natives_after}）"
    );

    // 3) 真的启动
    println!("=== 启动 Fabric 实例 ===");
    let mut proc = bcl_kernel::launch::launch(&plan).await?;
    println!("已启动，PID {:?}", proc.pid());
    let deadline = Instant::now() + Duration::from_secs(180);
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
    if started {
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
    let pid = proc.pid();
    proc.kill().await?;
    let _ = tokio::time::timeout(Duration::from_secs(15), proc.child.wait()).await;
    if let Some(pid) = pid {
        anyhow::ensure!(
            !std::path::Path::new(&format!("/proc/{pid}")).exists(),
            "进程 {pid} 仍然存在"
        );
    }
    if !started {
        println!("\n最后 20 行输出：");
        for l in tail.iter().rev().take(20).collect::<Vec<_>>().iter().rev() {
            println!("  {}", l.trim());
        }
        anyhow::bail!("没有等到启动标志（Fabric 启动失败）");
    }
    println!(
        "✓ Fabric 实例真实启动成功（KnotClient，Java {}）",
        java.major
    );
    Ok(())
}
