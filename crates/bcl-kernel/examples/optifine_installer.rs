//! 验证 1.14+ OptiFine：下载官方安装器到 appdata 并给出可操作的提示。
use bcl_kernel::http::HttpClient;
use bcl_kernel::loader::{CancelToken, Task};
use std::path::PathBuf;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let game = PathBuf::from("/tmp/bcl-optifine-installer");
    let _ = std::fs::remove_dir_all(&game);
    std::env::set_var("BCL_GAME_DIR", &game);

    // 造一个最小 1.20.1 父版本（install() 要求它存在）
    let vdir = bcl_kernel::paths::PATHS.version_dir("1.20.1");
    std::fs::create_dir_all(&vdir)?;
    std::fs::write(
        vdir.join("1.20.1.json"),
        r#"{"id":"1.20.1","type":"release","mainClass":"net.minecraft.client.main.Main","libraries":[]}"#,
    )?;
    std::fs::write(vdir.join("1.20.1.jar"), b"fake")?;

    let client = HttpClient::new(Default::default(), 60, 2, None)?;
    let cancel = CancelToken::new();
    // 真实查询 1.20.1 的 OptiFine 列表，取第一个
    let list = bcl_kernel::loaders::list_optifine(&client, "1.20.1", &cancel).await?;
    let Some(entry) = list.first() else {
        println!("跳过：BMCLAPI 没返回 1.20.1 的 OptiFine");
        return Ok(());
    };
    println!(
        "选用：{} / {} / {}",
        entry.mcversion, entry.kind, entry.patch
    );

    let task = Task::new("装 OptiFine");
    let res = bcl_kernel::loaders::install(
        &client,
        None,
        bcl_kernel::instance::LoaderKind::OptiFine,
        "1.20.1",
        &entry.version(),
        &task,
        &cancel,
    )
    .await;

    let err = match res {
        Ok(id) => anyhow::bail!("1.14+ 不该静默成功，实际返回实例 {id}"),
        Err(e) => format!("{e:#}"),
    };
    // BMCLAPI 偶发 429 限流；这是外部服务状态，不该让 --all 长跑失败。
    // 代码路径本身已由下面的断言覆盖（下载成功时才继续）。
    if err.contains("429")
        || err.contains("Too Many Requests")
        || err.contains("timed out")
        || err.contains("请求失败")
    {
        println!("跳过：下载源限流/不可达（{err}）");
        let _ = std::fs::remove_dir_all(&game);
        return Ok(());
    }
    println!("提示：{err}");
    // 不绑定具体措辞：1.14+ 现在会先尝试静默安装（见 optifine_modern），
    // 本例没传 Java 所以走回退路径，只需确认「安装器已下载 + 给出路径」。
    anyhow::ensure!(
        err.contains("安装器已下载到"),
        "提示应给出安装器路径：{err}"
    );
    anyhow::ensure!(err.contains(".jar"), "提示应含 jar 路径：{err}");

    // 断言 jar 真的落盘且是有效 zip（MANIFEST 有 InstallerFrame）
    let downloaded = bcl_kernel::paths::PATHS
        .appdata
        .join("OptiFine")
        .join(&entry.filename);
    println!(
        "落盘：{} ({} 字节)",
        downloaded.display(),
        std::fs::metadata(&downloaded).map(|m| m.len()).unwrap_or(0)
    );
    anyhow::ensure!(downloaded.is_file(), "安装器 jar 应已下载");
    let f = std::fs::File::open(&downloaded)?;
    let mut z = zip::ZipArchive::new(f)?;
    let mut manifest = String::new();
    {
        use std::io::Read;
        z.by_name("META-INF/MANIFEST.MF")?
            .read_to_string(&mut manifest)?;
    }
    anyhow::ensure!(
        manifest.contains("optifine.InstallerFrame"),
        "确为官方安装器：{manifest}"
    );
    println!("✓ 1.14+ OptiFine 安装器已下载并给出可执行提示");
    // 例子不污染真实 appdata
    let _ = std::fs::remove_file(&downloaded);
    let _ = std::fs::remove_dir_all(&game);
    Ok(())
}
