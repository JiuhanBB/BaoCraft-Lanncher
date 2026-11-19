//! 完整安装验证：真实下载一个版本的全部文件（jar / 依赖库 / natives / 资源）。
//!
//! 运行：`cargo run -p bcl-kernel --example install -- 1.12.2`

use bcl_kernel::download::DownloadOptions;
use bcl_kernel::http::HttpClient;
use bcl_kernel::install::Installer;
use bcl_kernel::loader::{LoadState, Task};
use bcl_kernel::util;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let version = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "1.12.2".to_string());
    let dir = std::env::temp_dir().join("bcl-install-test");
    std::fs::create_dir_all(&dir)?;
    std::env::set_var("BCL_GAME_DIR", &dir);

    println!("安装 {} 到 {}\n", version, dir.display());

    let settings = bcl_kernel::config::Settings::load(&dir)?;
    let client = HttpClient::from_settings(&settings)?;
    let mut opts = DownloadOptions::from_settings(&settings);
    opts.concurrency = 16;
    opts.threads_per_file = 8;

    let installer = Installer::new(client, opts);
    let task = Task::new(format!("安装 {version}"));
    let cancel = task.cancel_token();
    let task_inner = task.clone();
    let version_for_task = version.clone();

    let started = std::time::Instant::now();
    task.spawn(async move {
        installer
            .install_version(&version_for_task, &task_inner, &cancel)
            .await
    });
    let result = task.join().await;
    let elapsed = started.elapsed();

    match result {
        Ok(()) => {
            println!("\n=== 安装成功 ===");
            println!("耗时：{elapsed:?}");
            println!("状态：{:?}", task.state());

            let version_dir = dir.join("versions").join(&version);
            let jar = version_dir.join(format!("{version}.jar"));
            println!(
                "客户端 jar：{} ({})",
                jar.exists(),
                if jar.exists() {
                    util::format_bytes(std::fs::metadata(&jar).map(|m| m.len()).unwrap_or(0))
                } else {
                    "-".into()
                }
            );

            let natives = version_dir.join("natives");
            let native_count = util::list_files(&natives).len();
            println!("natives 文件：{native_count} 个");

            let libs = count_files_recursive(&dir.join("libraries"));
            println!("依赖库文件：{libs} 个");

            let objects_dir = dir.join("assets").join("objects");
            let asset_count = util::dir_size(&objects_dir);
            println!("资源对象：{}", util::format_bytes(asset_count));

            println!("总占用：{}", util::format_bytes(util::dir_size(&dir)));

            if !jar.exists() {
                anyhow::bail!("客户端 jar 未生成");
            }
            if native_count == 0 {
                // 1.19 起 Mojang 不再单独发 natives 包，LWJGL natives 直接进 classpath
                println!("（注意：该版本没有独立 natives 包，属正常）");
            }
            if libs == 0 {
                anyhow::bail!("依赖库为空");
            }
            anyhow::ensure!(libs >= 20, "依赖库只有 {libs} 个，明显没下全");
            let jar_size = std::fs::metadata(version_dir.join(format!("{version}.jar")))
                .map(|m| m.len())
                .unwrap_or(0);
            anyhow::ensure!(jar_size > 1_000_000, "客户端 jar 只有 {jar_size} 字节");
            let objects = count_files_recursive(&objects_dir);
            anyhow::ensure!(objects >= 100, "资源对象只有 {objects} 个，资源没下全");

            // 顺手验证一下启动参数能不能拼出来（不真正启动）
            println!("\n=== 启动参数预览 ===");
            let mut inst = bcl_kernel::instance::Instance::new(&version, &version_dir);
            inst.load()?;
            println!("状态：{:?}，加载器：{}", inst.state, inst.loader.name());

            let java = bcl_kernel::java::detect(vec![]).await.into_iter().next();
            match java {
                Some(java) => {
                    let auth = bcl_kernel::auth::offline("Steve");
                    let json = inst.resolve_json()?;
                    let params = bcl_kernel::launch::LaunchParams {
                        ram_mb: 2048,
                        ..Default::default()
                    };
                    let plan =
                        bcl_kernel::launch::build_plan(&inst, &json, &java.path, &auth, &params)?;
                    println!("Java：{}", java.display());
                    println!("主类：{}", plan.main_class);
                    println!("classpath：{} 项", plan.classpath.len());
                    let cmd = plan.to_command_line();
                    println!("命令：{}…", &cmd[..cmd.len().min(300)]);

                    // 真正能启动的前提：classpath 里每一项都存在，
                    // 且参数里没有残留的 ${...} 占位符。
                    anyhow::ensure!(!plan.classpath.is_empty(), "classpath 为空");
                    let missing: Vec<String> = plan
                        .classpath
                        .iter()
                        .filter(|p| !p.is_file())
                        .map(|p| p.display().to_string())
                        .collect();
                    anyhow::ensure!(
                        missing.is_empty(),
                        "classpath 里有不存在的文件：{missing:?}"
                    );
                    anyhow::ensure!(
                        !cmd.contains("${"),
                        "启动参数里仍有未替换的占位符：{}",
                        &cmd[..cmd.len().min(300)]
                    );
                    anyhow::ensure!(
                        plan.classpath.iter().any(|p| p == &jar),
                        "classpath 里没有客户端 jar"
                    );
                    println!(
                        "✓ classpath {} 项全部存在，参数已完全替换",
                        plan.classpath.len()
                    );
                }
                None => println!("未找到 Java，跳过参数预览"),
            }
        }
        Err(e) => {
            println!("\n=== 安装失败（{:?}）===", task.state());
            println!("{}", bcl_kernel::error::display_error(&e));
            if task.state() != LoadState::Failed {
                println!("（注意：状态不是 Failed）");
            }
            std::process::exit(1);
        }
    }
    Ok(())
}

fn count_files_recursive(dir: &std::path::Path) -> usize {
    let mut count = 0;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                count += count_files_recursive(&path);
            } else {
                count += 1;
            }
        }
    }
    count
}
