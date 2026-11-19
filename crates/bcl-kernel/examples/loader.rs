//! 加载器安装验证：列出并安装 Fabric / Quilt / Forge / NeoForge。
//!
//! 运行：`cargo run -p bcl-kernel --example loader -- 1.12.2 fabric`

use bcl_kernel::http::HttpClient;
use bcl_kernel::loader::{CancelToken, Task};
use bcl_kernel::loaders::{self, LoaderType};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let mc = args.next().unwrap_or_else(|| "1.12.2".into());
    let loader_name = args.next().unwrap_or_else(|| "fabric".into());

    let dir = std::env::temp_dir().join("bcl-install-test");
    std::fs::create_dir_all(&dir)?;
    std::env::set_var("BCL_GAME_DIR", &dir);

    let loader = match loader_name.to_lowercase().as_str() {
        "fabric" => LoaderType::Fabric,
        "quilt" => LoaderType::Quilt,
        "forge" => LoaderType::Forge,
        "neoforge" => LoaderType::NeoForge,
        other => anyhow::bail!("未知加载器：{other}"),
    };

    let settings = bcl_kernel::config::Settings::load(&dir)?;
    let client = HttpClient::from_settings(&settings)?;
    let cancel = CancelToken::new();

    println!("=== {} @ {} ===", loader.name(), mc);

    // 1. 列版本
    let versions = loaders::list_versions(&client, loader, &mc, &cancel).await?;
    println!("可用版本 {} 个：", versions.len());
    for v in versions.iter().take(5) {
        println!("  · {}", v.display());
    }

    let Some(pick) = versions
        .iter()
        .find(|v| v.stable)
        .or_else(|| versions.first())
    else {
        println!(
            "\n{} 不支持 {}（该游戏版本没有对应的加载器）",
            loader.name(),
            mc
        );
        return Ok(());
    };
    println!("\n选择：{}\n", pick.display());

    // 2. 安装
    let task = Task::new(format!("安装 {}", loader.name()));
    let cancel = task.cancel_token();
    let task_inner = task.clone();
    let client2 = client.clone();
    let pick_version = pick.version.clone();
    let mc2 = mc.clone();

    let java = bcl_kernel::java::detect(vec![]).await.into_iter().next();
    let java_path = java.as_ref().map(|j| j.path.clone());

    let started = std::time::Instant::now();
    task.spawn(async move {
        loaders::install(
            &client2,
            java_path.as_deref(),
            loader,
            &mc2,
            &pick_version,
            &task_inner,
            &cancel,
        )
        .await
        .map(|_| ())
    });
    let result = task.join().await;
    let elapsed = started.elapsed();

    match result {
        Ok(()) => {
            println!("=== 安装成功 ===  耗时 {elapsed:?}");

            // 3. 检查实例
            let mut list = bcl_kernel::instance::Instance::scan_dir(&dir.join("versions"));
            for inst in &mut list {
                let _ = inst.load();
            }
            for inst in &list {
                println!(
                    "  · {:<40} {:<10} {:?}",
                    inst.display_name(),
                    inst.loader.name(),
                    inst.state
                );
            }

            // 4. 验证能解析出完整 JSON
            if let Some(inst) = list.iter().find(|i| i.loader == loader) {
                let json = inst.resolve_json()?;
                println!(
                    "\n解析后的版本：mainClass={:?}，libraries={} 个，id={}",
                    json.main_class,
                    json.libraries.len(),
                    json.id
                );
                if let Some(java) = &java {
                    let auth = bcl_kernel::auth::offline("Steve");
                    let params = bcl_kernel::launch::LaunchParams {
                        ram_mb: 2048,
                        ..Default::default()
                    };
                    let plan =
                        bcl_kernel::launch::build_plan(inst, &json, &java.path, &auth, &params)?;
                    println!(
                        "classpath {} 项，主类 {}",
                        plan.classpath.len(),
                        plan.main_class
                    );
                }
            }
        }
        Err(e) => {
            println!("=== 安装失败 ===\n{}", bcl_kernel::error::display_error(&e));
            std::process::exit(1);
        }
    }
    Ok(())
}
