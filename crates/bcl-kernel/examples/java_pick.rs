//! 验证从真实扫描结果里能为需要 Java 25 的实例选中刚下载的运行时。
#[tokio::main]
async fn main() {
    let list = bcl_kernel::java::detect(Vec::new()).await;
    for need in [8, 17, 21, 25, 26] {
        match bcl_kernel::java::select_best(&list, need) {
            Some(j) => println!(
                "需要 Java {need} → 选中 Java {} ({})",
                j.major,
                j.path.display()
            ),
            None => println!("需要 Java {need} → 没有满足的 Java（正确拦截）"),
        }
    }
}
