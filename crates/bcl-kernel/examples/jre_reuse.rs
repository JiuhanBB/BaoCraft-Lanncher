//! 验证「已装好的 Java 会被复用」而不是每次重新下载。
use std::path::PathBuf;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // runtime/ 下已装：jre-legacy(8) 与 java-runtime-epsilon(25)
    for major in [8, 25, 17] {
        match bcl_kernel::jre::installed_matching(major).await {
            Some(j) => println!(
                "Java {major} → 命中已有：{} ({})",
                j.path.display(),
                j.version
            ),
            None => println!("Java {major} → 没有装过，需要下载"),
        }
    }
    // 断言：8 与 25 必然命中（前面的轮次真的装过）
    let j8 = bcl_kernel::jre::installed_matching(8).await;
    assert!(j8.is_some(), "Java 8 应命中（jre-legacy 已装）");
    let j8 = j8.unwrap();
    assert_eq!(j8.major, 8);
    assert!(j8.path.to_string_lossy().contains("runtime"));
    println!("路径：{}", j8.path.display());
    // 17 没装过（本机只有 21/25/8）
    assert!(bcl_kernel::jre::installed_matching(17).await.is_none());
    println!("✓ 已装的 Java 会被复用，未装的不误判");

    // 顺便确认 runtime 下的目录
    let root =
        PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/share/BCL/runtime");
    if let Ok(rd) = std::fs::read_dir(&root) {
        let mut names: Vec<String> = rd
            .flatten()
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .collect();
        names.sort();
        println!("runtime/ 下：{names:?}");
    }
    Ok(())
}
