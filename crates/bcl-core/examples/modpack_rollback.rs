//! 端到端验证整合包安装失败后的回滚（独立进程，避免污染测试进程的 PATHS）。
use bcl_core::http::HttpClient;
use bcl_core::loader::{CancelToken, Task};
use std::path::PathBuf;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let game = PathBuf::from("/tmp/bcl-mp-rollback");
    let _ = std::fs::remove_dir_all(&game);
    // 预置一个「已安装的原版」，让流程直接进入加载器阶段
    let vdir = game.join("versions/1.16.5");
    std::fs::create_dir_all(&vdir)?;
    std::fs::write(
        vdir.join("1.16.5.json"),
        r#"{"id":"1.16.5","type":"release","mainClass":"net.minecraft.client.main.Main",
            "releaseTime":"2021-01-15T00:00:00+08:00","libraries":[]}"#,
    )?;
    std::fs::write(vdir.join("1.16.5.jar"), b"fake")?;
    std::env::set_var("BCL_GAME_DIR", &game);
    println!("游戏目录：{}", bcl_core::paths::PATHS.game.display());

    // 造一个要求不存在加载器版本的 mrpack
    let pack = game.join("bad.mrpack");
    {
        use std::io::Write;
        let f = std::fs::File::create(&pack)?;
        let mut w = zip::ZipWriter::new(f);
        let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
        w.start_file("modrinth.index.json", opts)?;
        w.write_all(
            r#"{"formatVersion":1,"game":"minecraft","versionId":"1","name":"bad",
                 "files":[],"dependencies":{"minecraft":"1.16.5","forge":"0.0.0-nonexistent"}}"#
                .as_bytes(),
        )?;
        w.finish()?;
    }

    let client = HttpClient::new(Default::default(), 20, 1, None)?;
    let task = Task::new("装整合包");
    let cancel = CancelToken::new();
    let res =
        bcl_core::modpack::install(&client, None, &pack, Some("回滚测试包"), &task, &cancel).await;
    println!(
        "安装结果：{}",
        if res.is_ok() {
            "成功（意外）"
        } else {
            "失败（预期）"
        }
    );

    // 检查是否留下半成品
    let mut left: Vec<String> = Vec::new();
    for e in std::fs::read_dir(game.join("versions"))?.flatten() {
        if let Some(n) = e.file_name().to_str() {
            if n != "1.16.5" {
                left.push(n.to_string());
            }
        }
    }
    left.sort();
    println!("残留版本目录：{left:?}");
    println!(
        "{}",
        if left.is_empty() {
            "✓ 回滚干净"
        } else {
            "✗ 有残留"
        }
    );

    // 成功路径：无加载器、无文件的 mrpack 应装出实例，且不能被误删
    let ok = game.join("ok.mrpack");
    {
        use std::io::Write;
        let f = std::fs::File::create(&ok)?;
        let mut w = zip::ZipWriter::new(f);
        let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
        w.start_file("modrinth.index.json", opts)?;
        w.write_all(
            r#"{"formatVersion":1,"game":"minecraft","versionId":"1","name":"good",
                 "files":[],"dependencies":{"minecraft":"1.16.5"}}"#
                .as_bytes(),
        )?;
        w.finish()?;
    }
    let task2 = Task::new("装整合包");
    let res2 =
        bcl_core::modpack::install(&client, None, &ok, Some("成功测试包"), &task2, &cancel).await;
    match &res2 {
        Ok(r) => println!(
            "成功路径 → 实例 {}，覆盖文件 {}",
            r.instance_id, r.override_count
        ),
        Err(e) => println!("成功路径失败：{e:#}"),
    }
    let made = game.join("versions/成功测试包");
    println!("实例目录存在：{}", made.is_dir());
    println!(
        "{}",
        if res2.is_ok() && made.is_dir() {
            "✓ 成功路径未被误删"
        } else {
            "✗ 成功路径异常"
        }
    );

    // 整合包实例必须开版本隔离，否则覆盖文件与 Mod 落在版本目录里却读不到
    let settings_path = made.join("bcl-settings.json");
    let settings = std::fs::read_to_string(&settings_path).unwrap_or_default();
    let indie = serde_json::from_str::<serde_json::Value>(&settings)
        .ok()
        .and_then(|v| v["VersionArgumentIndieV2"].as_bool())
        .unwrap_or(false);
    println!("版本隔离已开启：{indie}");
    println!(
        "{}",
        if indie {
            "✓ 整合包实例已强制隔离"
        } else {
            "✗ 未写入隔离设置"
        }
    );
    Ok(())
}
