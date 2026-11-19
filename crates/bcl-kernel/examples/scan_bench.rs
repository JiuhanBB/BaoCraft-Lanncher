//! 测实例扫描耗时（决定是否需要缓存）。
use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    let game = PathBuf::from("/tmp/bcl-scan-bench");
    let _ = std::fs::remove_dir_all(&game);
    let versions = game.join("versions");
    std::fs::create_dir_all(&versions)?;
    // 一个真实的父版本
    let parent = versions.join("1.16.5");
    std::fs::create_dir_all(&parent)?;
    std::fs::write(
        parent.join("1.16.5.json"),
        r#"{"id":"1.16.5","type":"release","mainClass":"net.minecraft.client.main.Main",
            "releaseTime":"2021-01-15T00:00:00+08:00","libraries":[],"assetIndex":{"id":"1.16","url":""}}"#,
    )?;
    // 5MB 的假 jar（带一点内容，避免全零压缩后过小）
    let mut jar = vec![0u8; 5 * 1024 * 1024];
    for (i, b) in jar.iter_mut().enumerate() {
        *b = (i % 251) as u8;
    }
    std::fs::write(parent.join("1.16.5.jar"), &jar)?;
    // 40 个继承版本
    for i in 0..40 {
        let id = format!("1.16.5-fabric-{i}");
        let dir = versions.join(&id);
        std::fs::create_dir_all(&dir)?;
        std::fs::write(
            dir.join(format!("{id}.json")),
            format!(
                r#"{{"id":"{id}","inheritsFrom":"1.16.5","type":"release",
                    "mainClass":"net.fabricmc.loader.impl.launch.knot.KnotClient","libraries":[]}}"#
            ),
        )?;
        std::fs::create_dir_all(dir.join("mods"))?;
        std::fs::write(dir.join("mods/dummy.jar"), &jar[..1024 * 1024])?;
    }
    std::env::set_var("BCL_GAME_DIR", &game);
    println!("游戏目录：{}", bcl_kernel::paths::PATHS.game.display());

    let t0 = std::time::Instant::now();
    let mut list = bcl_kernel::instance::Instance::scan_all();
    let t_scan = t0.elapsed();
    let t1 = std::time::Instant::now();
    for inst in &mut list {
        inst.load()?;
    }
    let t_load = t1.elapsed();
    println!(
        "{} 个版本：扫描 {:?}，逐个 load {:?}",
        list.len(),
        t_scan,
        t_load
    );
    Ok(())
}
