//! 验证 java::detect 能发现 BCL 自动下载的 Mojang 运行时。
#[tokio::main]
async fn main() {
    let list = bcl_kernel::java::detect(Vec::new()).await;
    println!("检测到 {} 个 Java：", list.len());
    for j in &list {
        println!("  Java {} — {}", j.major, j.path.display());
    }
    let runtime = bcl_kernel::paths::PATHS.appdata.join("runtime");
    let found = list.iter().any(|j| j.path.starts_with(&runtime));
    println!("包含自动下载的运行时：{found}");
}
