//! 整合包里带的 bcl-settings.json 不能把「版本隔离」标记冲掉。
use bcl_kernel::http::HttpClient;
use bcl_kernel::loader::{CancelToken, Task};
use std::path::PathBuf;

fn write_zip(path: &std::path::Path, entries: &[(&str, &str)]) -> anyhow::Result<()> {
    use std::io::Write;
    let f = std::fs::File::create(path)?;
    let mut w = zip::ZipWriter::new(f);
    let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
    for (name, body) in entries {
        w.start_file(*name, opts)?;
        w.write_all(body.as_bytes())?;
    }
    w.finish()?;
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let root = PathBuf::from("/tmp/bcl-mp-settings");
    let _ = std::fs::remove_dir_all(&root);
    let vdir = root.join("versions/1.16.5");
    std::fs::create_dir_all(&vdir)?;
    std::fs::write(
        vdir.join("1.16.5.json"),
        r#"{"id":"1.16.5","type":"release","mainClass":"net.minecraft.client.main.Main",
            "releaseTime":"2021-01-15T00:00:00+08:00","libraries":[]}"#,
    )?;
    std::fs::write(vdir.join("1.16.5.jar"), b"fake")?;
    std::env::set_var("BCL_GAME_DIR", &root);

    // 一个自封装包，里面带着「没有隔离标记」的实例设置
    let pack = root.join("pack.zip");
    write_zip(
        &pack,
        &[
            (
                "bcl-export.json",
                r#"{"name":"设置覆盖测试","version":"1"}"#,
            ),
            ("1.16.5.json", r#"{"id":"1.16.5","type":"release"}"#),
            ("bcl-settings.json", r#"{"VersionRam":4096}"#),
            ("mods/local.jar", "mod"),
        ],
    )?;

    let client = HttpClient::new(Default::default(), 20, 1, None)?;
    let task = Task::new("装包");
    let cancel = CancelToken::new();
    let res =
        bcl_kernel::modpack::install(&client, None, &pack, Some("设置覆盖测试"), &task, &cancel)
            .await;
    match &res {
        Ok(r) => println!("安装成功：{}", r.instance_id),
        Err(e) => println!("安装失败：{e:#}"),
    }
    let inst = root.join("versions/设置覆盖测试");
    let settings = std::fs::read_to_string(inst.join("bcl-settings.json")).unwrap_or_default();
    println!("最终设置：{settings}");
    let v: serde_json::Value = serde_json::from_str(&settings).unwrap_or_default();
    let indie = v["VersionArgumentIndieV2"].as_bool().unwrap_or(false);
    let ram = v["VersionRam"].as_i64().unwrap_or(0);
    println!("隔离标记：{indie}，包里的 VersionRam 是否保留：{ram}");
    anyhow::ensure!(res.is_ok(), "安装应成功");
    anyhow::ensure!(indie, "包里的设置不能把隔离标记冲掉");
    anyhow::ensure!(ram == 4096, "包里其它设置应保留（被覆盖说明写回丢了内容）");
    println!("✓ 整合包设置不会破坏版本隔离");
    Ok(())
}
