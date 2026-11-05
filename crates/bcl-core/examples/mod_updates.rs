//! Mod 更新检查验证。
//!
//! 运行：`cargo run -p bcl-core --example mod_updates -- "Fabulously Optimized"`

use bcl_core::http::HttpClient;
use bcl_core::loader::CancelToken;
use std::collections::HashMap;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join("bcl-install-test");
    std::env::set_var("BCL_GAME_DIR", &dir);

    let name = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "Fabulously Optimized".into());

    let mut list = bcl_core::instance::Instance::scan_dir(&dir.join("versions"));
    for inst in &mut list {
        inst.load()?;
    }
    let Some(inst) = list.iter().find(|i| i.id == name) else {
        anyhow::bail!("找不到实例 {name}");
    };
    println!(
        "实例：{}，加载器 {:?}，游戏 {}",
        inst.id, inst.loader, inst.mc_version
    );

    let mods_dir = inst.mods_dir();
    let files = bcl_core::util::list_files(&mods_dir);
    println!("本地 Mod 文件：{} 个", files.len());

    let mut names: HashMap<String, String> = HashMap::new();
    let mut hashes = Vec::new();
    for file in &files {
        let fname = file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        if !fname.to_lowercase().ends_with(".jar") {
            continue;
        }
        let sha1 = bcl_core::util::sha1_file(file)?;
        names.insert(sha1.clone(), fname);
        hashes.push(sha1);
    }
    println!("计算了 {} 个 SHA1", hashes.len());

    let settings = bcl_core::config::Settings::load(&dir)?;
    let client = HttpClient::from_settings(&settings)?;
    let cancel = CancelToken::new();

    let started = std::time::Instant::now();
    let mut updates =
        bcl_core::modrinth::check_updates(&client, &hashes, &inst.mc_version, inst.loader, &cancel)
            .await?;
    for u in &mut updates {
        if let Some(n) = names.get(&u.old_sha1) {
            u.old_file = n.clone();
        }
    }
    updates.retain(|u| !u.old_file.is_empty());
    println!("检查耗时 {:?}", started.elapsed());
    println!("=== {} 个 Mod 有更新 ===", updates.len());
    for u in updates.iter().take(10) {
        println!("  · {:<48} → {}", u.old_file, u.new_version);
    }
    Ok(())
}
