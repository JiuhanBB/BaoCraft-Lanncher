//! 端到端验证本地皮肤服务：起服务 → 取元数据 / 档案 / 纹理。
use std::io::{Read, Write};
use std::net::TcpStream;

/// 返回原始字节（纹理是二进制 PNG，不能按 UTF-8 读）。
fn get(base: &str, path: &str) -> Vec<u8> {
    let addr = base.trim_start_matches("http://");
    let mut s = TcpStream::connect(addr).expect("连接本地皮肤服务失败");
    let req = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    s.write_all(req.as_bytes()).unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).unwrap();
    buf
}

fn text(base: &str, path: &str) -> String {
    String::from_utf8_lossy(&get(base, path)).to_string()
}

fn main() -> anyhow::Result<()> {
    // 64×64 PNG 的合法 IHDR（内容不必是真实图像，服务只按 hash 回原字节）
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend_from_slice(&13u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&64u32.to_be_bytes());
    png.extend_from_slice(&64u32.to_be_bytes());
    png.extend_from_slice(&[0u8; 10]);
    anyhow::ensure!(bcl_kernel::skin_server::is_minecraft_skin_png(&png));

    let base = bcl_kernel::skin_server::set_skin(
        png.clone(),
        "TestPlayer",
        "0123456789abcdef0123456789abcdef",
        false,
    )?;
    println!("本地皮肤服务：{base}");

    let meta = text(&base, "/");
    anyhow::ensure!(meta.contains("skinDomains"), "元数据缺 skinDomains：{meta}");
    anyhow::ensure!(meta.contains("127.0.0.1"), "元数据缺 127.0.0.1");

    let profile = text(
        &base,
        "/sessionserver/session/minecraft/profile/0123456789abcdef0123456789abcdef",
    );
    anyhow::ensure!(profile.contains("TestPlayer"), "档案缺玩家名：{profile}");
    anyhow::ensure!(
        profile.contains("textures"),
        "档案缺 textures 属性：{profile}"
    );

    let hash = bcl_kernel::util::sha1_bytes(&png);
    let tex = get(&base, &format!("/textures/{hash}.png"));
    let head = String::from_utf8_lossy(&tex);
    anyhow::ensure!(head.contains("200 OK"), "纹理响应不是 200：{head}");
    anyhow::ensure!(tex.ends_with(&png), "返回的纹理字节不一致");

    println!("✓ 元数据 / 档案 / 纹理三个接口全部可用");
    Ok(())
}
