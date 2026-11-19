//! 验证真实 DNS SRV 解析（Minecraft 域名）。
fn main() {
    for host in [
        "2b2t.org",
        "hypixel.net",
        "play.cubecraft.net",
        "example.com",
    ] {
        match bcl_kernel::server::resolve_srv(host) {
            Some(t) => println!(
                "{host} -> {}:{} (priority {} weight {})",
                t.host, t.port, t.priority, t.weight
            ),
            None => println!("{host} -> 无 SRV 记录"),
        }
    }
}
