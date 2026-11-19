//! 端到端：真实安装 1.12.2 + Forge + OptiFine，并把游戏真的跑起来。
//!
//! 与 `launch_real`（原版）不同，这条路径要过 launchwrapper、FMLTweaker、
//! OptiFineTweaker 两级 tweakClass，是"整合包能不能玩"的最终证据。
//!
//! 运行：`cargo run -p bcl-kernel --example launch_forge`
//! 需要图形环境 + 能联网（下载原版/Forge 安装器/OptiFine）。
//! 没有显示服务时明确跳过，而不是假装通过。

use bcl_kernel::http::HttpClient;
use bcl_kernel::loader::{CancelToken, Task};
use bcl_kernel::loaders::{self, LoaderType};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const MC: &str = "1.12.2";
const FORGE: &str = "14.23.5.2859";
const OPTIFINE: &str = "HD_U_C5";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let game = PathBuf::from("/tmp/bcl-launch-forge");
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

    // 1) 真实完整安装原版 1.12.2（jar + 库 + natives + 资源）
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
    // 关键：绝不重复 bcl_pack_chain 的"4 字节假 jar"错误
    anyhow::ensure!(jar_size > 1_000_000, "原版 jar 不完整（{jar_size} 字节）");

    // 2) 装 Forge（需要 Java 8 跑官方安装器）
    let java = bcl_kernel::java::detect(vec![])
        .await
        .into_iter()
        .find(|j| j.major == 8);
    let Some(java) = java else {
        println!("跳过：没有 Java 8，无法运行 Forge 安装器");
        return Ok(());
    };
    let forge_id = format!("{MC}-forge-{FORGE}");
    let chain_id = format!("{forge_id}-OptiFine_{OPTIFINE}");
    let chain_json = bcl_kernel::paths::PATHS
        .version_dir(&chain_id)
        .join(format!("{chain_id}.json"));
    let of_jar = game
        .join("libraries/optifine/OptiFine")
        .join(OPTIFINE)
        .join(format!("OptiFine-{OPTIFINE}.jar"));
    // 分级复用，避免每次 --all 都重跑脆弱的 Forge installer：
    //   · 链式实例已完整 → 两步都跳过
    //   · Forge 版本已装好 → 只补 OptiFine（不再跑 installer 下老库）
    //   · 都没有 → 完整安装
    // 这个例子验证的是「Forge+OptiFine 能不能真启动」，不是
    // 「Forge installer 能不能下载 scala-compiler」。
    let forge_json = bcl_kernel::paths::PATHS
        .version_dir(&forge_id)
        .join(format!("{forge_id}.json"));
    if chain_json.is_file() && of_jar.is_file() {
        println!("复用已装好的链式实例：{chain_id}");
    } else {
        if !forge_json.is_file() {
            println!("=== 装 Forge {FORGE}（Java {}）===", java.major);
            let task = Task::new("装 Forge");
            let got = loaders::install(
                &client,
                Some(&java.path),
                LoaderType::Forge,
                MC,
                FORGE,
                &task,
                &cancel,
            )
            .await?;
            anyhow::ensure!(got == forge_id, "Forge 实例 id 不符：{got}");
            println!("Forge 实例：{got}");
        } else {
            println!("复用已装好的 Forge 实例：{forge_id}");
        }

        // 3) 在 Forge 之上叠 OptiFine（这是 Round 39 修的多级链）
        println!("=== 装 OptiFine {OPTIFINE} ===");
        let task = Task::new("装 OptiFine");
        let got = loaders::install(
            &client,
            Some(&java.path),
            LoaderType::OptiFine,
            &forge_id,
            OPTIFINE,
            &task,
            &cancel,
        )
        .await?;
        anyhow::ensure!(got == chain_id, "链式实例 id 不符：{got}");
    }
    println!("链式实例：{chain_id}");

    let chain_dir = bcl_kernel::paths::PATHS.version_dir(&chain_id);
    let mut inst = bcl_kernel::instance::Instance::new(&chain_id, &chain_dir);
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
        "链式实例不可启动：{:?} {}",
        inst.state,
        inst.info
    );

    let json = inst.resolve_json()?;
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
    let tweaks: Vec<&str> = plan
        .args
        .iter()
        .filter(|a| a.contains("Tweaker"))
        .map(String::as_str)
        .collect();
    println!("tweakClass：{tweaks:?}");
    anyhow::ensure!(tweaks.len() >= 2, "应同时有 Forge 与 OptiFine 的 Tweaker");
    // classpath 每一项都必须真实存在（假 jar 会在这里或运行时暴露）
    let missing: Vec<String> = plan
        .classpath
        .iter()
        .filter(|p| !p.is_file())
        .map(|p| p.display().to_string())
        .collect();
    anyhow::ensure!(missing.is_empty(), "classpath 缺失：{missing:?}");
    println!("classpath {} 项全部存在", plan.classpath.len());

    // 4) 真的启动
    println!("=== 启动链式实例 ===");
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
        anyhow::bail!("没有等到启动标志（Forge 链式启动失败）");
    }
    println!("✓ Forge + OptiFine 链式实例真实启动成功（Java 8）");
    Ok(())
}
