//! 整合包解析 / 导入验证。
//!
//! 运行：`cargo run -p bcl-kernel --example modpack -- /tmp/fo.mrpack [--install]`

use bcl_kernel::http::HttpClient;
use bcl_kernel::loader::Task;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let do_install = args.iter().any(|a| a == "--install");
    // 没给路径时自建一个最小 .mrpack 夹具，保证这个例子永远不会因为
    // 「某个 /tmp 文件早就没了」而失败（以前默认值就是 /tmp/fo.mrpack）。
    let path = match args.first() {
        Some(p) => p.clone(),
        None => {
            let p = std::env::temp_dir().join("bcl-modpack-fixture.mrpack");
            let _ = std::fs::remove_file(&p);
            {
                use std::io::Write;
                let f = std::fs::File::create(&p)?;
                let mut w = zip::ZipWriter::new(f);
                let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
                w.start_file("modrinth.index.json", opts)?;
                w.write_all(
                    serde_json::json!({
                        "formatVersion": 1,
                        "game": "minecraft",
                        "versionId": "1.0.0",
                        "name": "夹具整合包",
                        "files": [],
                        "dependencies": {"minecraft": "1.20.1", "fabric-loader": "0.15.7"}
                    })
                    .to_string()
                    .as_bytes(),
                )?;
                w.start_file("overrides/config/test.txt", opts)?;
                w.write_all(b"hello")?;
                w.finish()?;
            }
            println!("未指定整合包，使用自建夹具：{}", p.display());
            p.to_string_lossy().to_string()
        }
    };

    let dir = std::env::temp_dir().join("bcl-install-test");
    std::env::set_var("BCL_GAME_DIR", &dir);
    std::fs::create_dir_all(&dir)?;

    println!("=== 解析 {path} ===");
    let plan = bcl_kernel::modpack::parse(std::path::Path::new(&path))?;
    match &plan.info {
        Some(info) => println!(
            "格式：{}\n名称：{}\n版本：{}\n游戏：{:?}\n加载器：{:?}\n文件：{}\n覆盖目录：{:?}",
            info.format.name(),
            info.name,
            info.version,
            info.mc_version,
            info.loader,
            plan.files.len(),
            plan.overrides
        ),
        None => println!("未能识别格式"),
    }
    for f in plan.files.iter().take(5) {
        println!(
            "  · {} ← {}",
            f.path,
            f.urls.first().cloned().unwrap_or_default()
        );
    }
    let total: u64 = plan.files.iter().map(|f| f.size).sum();
    println!("总计约 {}", bcl_kernel::util::format_bytes(total));

    if do_install {
        println!("\n=== 开始导入 ===");
        let settings = bcl_kernel::config::Settings::load(&dir)?;
        let client = HttpClient::from_settings(&settings)?;
        let java = bcl_kernel::java::detect(vec![]).await.into_iter().next();
        let java_path = java.as_ref().map(|j| j.path.clone());

        let task = Task::new("导入整合包");
        let cancel = task.cancel_token();
        let task_inner = task.clone();
        let started = std::time::Instant::now();
        task.spawn(async move {
            bcl_kernel::modpack::install(
                &client,
                java_path.as_deref(),
                std::path::Path::new("/tmp/fo.mrpack"),
                None,
                &task_inner,
                &cancel,
            )
            .await
            .map(|_| ())
        });

        match task.join().await {
            Ok(()) => {
                println!("=== 导入成功 ===  耗时 {:?}", started.elapsed());
                let mut list = bcl_kernel::instance::Instance::scan_dir(&dir.join("versions"));
                for inst in &mut list {
                    let _ = inst.load();
                }
                for inst in &list {
                    println!(
                        "  · {:<44} {:<10} {:?}",
                        inst.display_name(),
                        inst.loader.name(),
                        inst.state
                    );
                }
            }
            Err(e) => println!("=== 失败 ===\n{}", bcl_kernel::error::display_error(&e)),
        }
    }
    Ok(())
}
