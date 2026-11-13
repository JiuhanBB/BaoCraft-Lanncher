//! 联机组网 —— 对应 PCL 的 `PageLinkMain`（EasyTier）那套进程编排。
//!
//! PCL 的联机 = 打包 EasyTier 二进制 + 用它建一个私有虚拟局域网，
//! 房主监听 MC 端口、客户端把本地端口转发到房主的虚拟 IP，然后游戏连
//! `localhost:<client_port>`。这里把**编排逻辑**完整重写：
//!
//! * 生成邀请码（见 [`crate::invite`]）；
//! * 分配空闲端口（客户端转发端口 / RPC 端口 / 监听端口）；
//! * 按房主/客户端拼 EasyTier 命令行（与 PCL 参数逐项对应）；
//! * 启动子进程、解析日志里的 peer 连接事件；
//! * 退出时清理。
//!
//! **二进制来源**：PCL 从自己的配置服务下发，开源仓库里没有该地址。
//! BCL 因此支持三种来源：`<appdata>/EasyTier/` 下已有的二进制、
//! PATH 里的 `easytier-core`、或用户在设置里填的下载 URL（可选）。
//! 找不到二进制时给出明确提示，不假装成功。

use anyhow::{Context, Result};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// 房主的虚拟 IP（PCL 固定用这个地址）。
pub const VIRTUAL_IP: &str = "10.114.114.114";

/// 联机角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Host,
    Client,
}

/// 一次联机的参数。
#[derive(Debug, Clone)]
pub struct LinkConfig {
    /// 房主监听的 MC 端口（1024~65535）。
    pub server_port: u16,
    /// 网络名（邀请码里那 5 位）。
    pub network_name: String,
    /// 网络密码（邀请码里那 5 位）。
    pub network_secret: String,
    pub role: Role,
    /// 额外要连的节点（`-p`）。
    pub peers: Vec<String>,
    /// 优先低延迟（PCL `LinkLatencyMode=1`）。
    pub latency_first: bool,
    /// 用于生成 hostname 的标识（默认取机器标识的稳定哈希）。
    pub identify: String,
}

/// 分配到的端口。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkPorts {
    /// 客户端本地转发端口（游戏连这个）。
    pub client_port: u16,
    /// EasyTier RPC 端口。
    pub rpc_port: u16,
    /// EasyTier 监听端口（它会占用 listeners..listeners+2）。
    pub listeners_port: u16,
}

impl LinkConfig {
    /// 房主 hostname：`Server-xxxxxx`；客户端 `Client-xxxxxx`。
    pub fn hostname(&self) -> String {
        let prefix = if self.role == Role::Host {
            "Server-"
        } else {
            "Client-"
        };
        let hash = crate::util::md5_bytes(self.identify.as_bytes());
        format!("{prefix}{}", &hash[..6])
    }

    /// 拼 EasyTier 命令行（与 PCL `PageLinkMain.xaml.vb:525-541` 对应）。
    pub fn build_args(&self, ports: &LinkPorts) -> Vec<String> {
        let mut args = vec![
            format!("--network-name={}", self.network_name),
            format!("--network-secret={}", self.network_secret),
            "--listeners".into(),
            ports.listeners_port.to_string(),
            "--rpc-portal".into(),
            ports.rpc_port.to_string(),
            "--private-mode".into(),
            "true".into(),
            format!("--hostname={}", self.hostname()),
        ];

        match self.role {
            Role::Host => {
                args.extend(["-i".into(), VIRTUAL_IP.into()]);
                args.push(format!("--tcp-whitelist={}", self.server_port));
                args.push(format!("--udp-whitelist={}", self.server_port));
            }
            Role::Client => {
                args.push("-d".into());
                args.extend(["--tcp-whitelist".into(), "0".into()]);
                args.extend(["--udp-whitelist".into(), "0".into()]);
                // 把本地 client_port 转发到房主虚拟 IP 的 MC 端口
                for proto in ["tcp", "udp"] {
                    args.push("--port-forward".into());
                    args.push(format!(
                        "{proto}://127.0.0.1:{}/{}:{}",
                        ports.client_port, VIRTUAL_IP, self.server_port
                    ));
                }
            }
        }

        for peer in &self.peers {
            args.push(format!("-p={peer}"));
        }
        if self.latency_first {
            args.push("--latency-first".into());
        }
        args
    }

    /// 游戏应该连的地址。
    pub fn game_address(&self, ports: &LinkPorts) -> String {
        match self.role {
            Role::Host => format!("127.0.0.1:{}", self.server_port),
            // 客户端连 EasyTier 的本地转发端口
            Role::Client => format!("127.0.0.1:{}", ports.client_port),
        }
    }
}

/// 找一个空闲端口（绑定 0 让系统分配）。
pub fn free_port() -> Option<u16> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
    listener.local_addr().ok().map(|a| a.port())
}

/// 分配 3 个互不相同的空闲端口（并避开 `avoid`）。
pub fn free_ports(avoid: u16) -> Result<LinkPorts> {
    let mut picked: Vec<u16> = Vec::new();
    for _ in 0..64 {
        let Some(p) = free_port() else { continue };
        if p == avoid || picked.contains(&p) {
            continue;
        }
        picked.push(p);
        if picked.len() == 3 {
            return Ok(LinkPorts {
                client_port: picked[0],
                rpc_port: picked[1],
                listeners_port: picked[2],
            });
        }
    }
    anyhow::bail!("找不到足够的空闲端口，请关闭占用端口的程序后重试")
}

/// EasyTier 二进制候选文件名（PCL 会把它们改名为「联机模块」）。
fn binary_names() -> &'static [&'static str] {
    if cfg!(windows) {
        &[
            "easytier-core.exe",
            "联机模块.exe",
            "easytier-core-windows-x86_64.exe",
        ]
    } else {
        &["easytier-core", "联机模块", "easytier-core-linux-x86_64"]
    }
}

/// 在若干目录里找 EasyTier 可执行文件。
pub fn find_binary(extra_dirs: &[PathBuf]) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = vec![crate::paths::PATHS.appdata.join("EasyTier")];
    dirs.extend(extra_dirs.iter().cloned());
    for dir in &dirs {
        for name in binary_names() {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    // PATH
    if let Ok(path) = std::env::var("PATH") {
        for dir in path.split(':') {
            for name in binary_names() {
                let p = Path::new(dir).join(name);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

/// 一条 EasyTier 日志事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkEvent {
    /// 新连接
    PeerAdded(String),
    /// 断开
    PeerRemoved(String),
    /// 拿到虚拟 IP
    VirtualIp(String),
    /// 错误行
    Error(String),
    /// 其它
    Other,
}

/// 解析一行 EasyTier 日志（PCL `ProcessLogLine` 的等价物）。
pub fn parse_event(line: &str) -> LinkEvent {
    let lower = line.to_lowercase();
    let addr = extract_quoted_addr(line);
    if lower.contains("new peer connection added") || lower.contains("peer connection added") {
        return LinkEvent::PeerAdded(addr.unwrap_or_else(|| line.trim().to_string()));
    }
    if lower.contains("peer connection removed") || lower.contains("peer connection closed") {
        return LinkEvent::PeerRemoved(addr.unwrap_or_else(|| line.trim().to_string()));
    }
    // 形如 "ipv4: 10.114.114.114/24" 或 "assign ip 10.114.114.114"
    if let Some(ip) = extract_virtual_ip(line) {
        return LinkEvent::VirtualIp(ip);
    }
    if lower.contains("error") || lower.contains("failed") {
        return LinkEvent::Error(line.trim().to_string());
    }
    LinkEvent::Other
}

fn extract_quoted_addr(line: &str) -> Option<String> {
    // remote_addr="1.2.3.4:11010"
    let idx = line.find("remote_addr")?;
    let rest = &line[idx..];
    let start = rest.find('"')? + 1;
    let after = &rest[start..];
    let end = after.find('"')?;
    let s = &after[..end];
    (!s.is_empty()).then(|| s.to_string())
}

fn extract_virtual_ip(line: &str) -> Option<String> {
    for token in line.split(|c: char| c.is_whitespace() || c == ',' || c == '"') {
        let t = token.trim_end_matches(['/', '.']);
        if let Some((ip, _)) = t.split_once('/') {
            if VIRTUAL_IP.starts_with(ip.split('.').take(3).collect::<Vec<_>>().join(".").as_str())
                && ip.contains('.')
            {
                return Some(ip.to_string());
            }
        }
    }
    None
}

/// 运行中的联机进程。
pub struct LinkProcess {
    pub child: Child,
    pub ports: LinkPorts,
    pub role: Role,
    /// 最近日志（供 UI 展示）
    pub log: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    /// 是否已经看到虚拟 IP / 至少一个 peer
    pub connected: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl LinkProcess {
    /// 启动 EasyTier。
    pub fn spawn(binary: &Path, cfg: &LinkConfig, ports: LinkPorts) -> Result<LinkProcess> {
        let args = cfg.build_args(&ports);
        log::info!("启动 EasyTier：{} {}", binary.display(), args.join(" "));
        let mut child = Command::new(binary)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("启动联机模块失败：{}", binary.display()))?;

        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let connected = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));

        if let Some(stdout) = child.stdout.take() {
            spawn_log_reader(stdout, log.clone(), connected.clone());
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_log_reader(stderr, log.clone(), connected.clone());
        }

        Ok(LinkProcess {
            child,
            ports,
            role: cfg.role,
            log,
            connected,
        })
    }

    /// 进程是否还活着。
    pub fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// 结束进程。
    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for LinkProcess {
    fn drop(&mut self) {
        // 不在这里强杀：调用方用 kill() 显式结束；Drop 只兜底
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn spawn_log_reader<R: std::io::Read + Send + 'static>(
    reader: R,
    log: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    connected: std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    std::thread::spawn(move || {
        let reader = BufReader::new(reader);
        for line in reader.lines().map_while(|l| l.ok()) {
            if line.trim().is_empty() {
                continue;
            }
            log::debug!("EasyTier: {line}");
            match parse_event(&line) {
                LinkEvent::PeerAdded(_) | LinkEvent::VirtualIp(_) => {
                    connected.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                _ => {}
            }
            if let Ok(mut buf) = log.lock() {
                buf.push(line);
                if buf.len() > 200 {
                    let excess = buf.len() - 200;
                    buf.drain(..excess);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(role: Role) -> LinkConfig {
        LinkConfig {
            server_port: 25565,
            network_name: "AB12C".into(),
            network_secret: "XY98Z".into(),
            role,
            peers: vec!["tcp://1.2.3.4:11010".into()],
            latency_first: false,
            identify: "machine-1".into(),
        }
    }

    fn ports() -> LinkPorts {
        LinkPorts {
            client_port: 30001,
            rpc_port: 30002,
            listeners_port: 30003,
        }
    }

    #[test]
    fn host_args_match_pcl_semantics() {
        let args = cfg(Role::Host).build_args(&ports());
        let joined = args.join(" ");
        assert!(joined.contains("--network-name=AB12C"));
        assert!(joined.contains("--network-secret=XY98Z"));
        assert!(joined.contains("--listeners 30003"));
        assert!(joined.contains("--rpc-portal 30002"));
        assert!(joined.contains("--private-mode true"));
        assert!(joined.contains("-i 10.114.114.114"));
        assert!(joined.contains("--tcp-whitelist=25565"));
        assert!(joined.contains("--udp-whitelist=25565"));
        assert!(joined.contains("-p=tcp://1.2.3.4:11010"));
        assert!(!joined.contains("--latency-first"));
        assert!(args.iter().any(|a| a.starts_with("--hostname=Server-")));
    }

    #[test]
    fn client_args_setup_port_forward() {
        let mut c = cfg(Role::Client);
        c.latency_first = true;
        let args = c.build_args(&ports());
        let joined = args.join(" ");
        assert!(joined.contains("-d"));
        assert!(joined.contains("--tcp-whitelist 0"));
        assert!(joined.contains("tcp://127.0.0.1:30001/10.114.114.114:25565"));
        assert!(joined.contains("udp://127.0.0.1:30001/10.114.114.114:25565"));
        assert!(joined.contains("--latency-first"));
        assert!(args.iter().any(|a| a.starts_with("--hostname=Client-")));
        assert_eq!(c.game_address(&ports()), "127.0.0.1:30001");
    }

    #[test]
    fn host_game_address_is_server_port() {
        assert_eq!(cfg(Role::Host).game_address(&ports()), "127.0.0.1:25565");
    }

    #[test]
    fn parses_peer_and_ip_events() {
        assert_eq!(
            parse_event(r#"INFO new peer connection added, remote_addr="1.2.3.4:11010""#),
            LinkEvent::PeerAdded("1.2.3.4:11010".into())
        );
        assert_eq!(
            parse_event("WARN peer connection removed"),
            LinkEvent::PeerRemoved("WARN peer connection removed".into())
        );
        assert_eq!(
            parse_event("ipv4: 10.114.114.114/24"),
            LinkEvent::VirtualIp("10.114.114.114".into())
        );
        assert!(matches!(
            parse_event("ERROR failed to bind"),
            LinkEvent::Error(_)
        ));
        assert_eq!(parse_event("hello"), LinkEvent::Other);
    }

    #[test]
    fn free_ports_are_distinct_and_avoid_server_port() {
        let p = free_ports(25565).unwrap();
        assert_ne!(p.client_port, p.rpc_port);
        assert_ne!(p.rpc_port, p.listeners_port);
        assert_ne!(p.client_port, 25565);
        assert!(p.client_port > 0 && p.rpc_port > 0 && p.listeners_port > 0);
    }

    #[test]
    fn binary_names_are_platform_specific() {
        let names = binary_names();
        if cfg!(windows) {
            assert!(names.iter().any(|n| n.ends_with(".exe")));
        } else {
            assert!(names.iter().all(|n| !n.ends_with(".exe")));
        }
    }

    /// 端到端：用一个桩二进制（打印 EasyTier 风格日志后挂起）验证
    /// 找二进制 → 启动 → 读日志 → 判定已连接 → 结束 的整条链路。
    #[cfg(unix)]
    #[test]
    fn spawns_stub_binary_and_reads_events() {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("bcl-link-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("easytier-core");
        let mut f = std::fs::File::create(&bin).unwrap();
        writeln!(
            f,
            "#!/bin/sh\necho 'ipv4: 10.114.114.114/24'\necho 'INFO new peer connection added, remote_addr=\"1.2.3.4:11010\"'\nsleep 5"
        )
        .unwrap();
        drop(f);
        let mut perm = std::fs::metadata(&bin).unwrap().permissions();
        perm.set_mode(0o755);
        std::fs::set_permissions(&bin, perm).unwrap();

        // find_binary 能在这个额外目录里找到它
        assert_eq!(find_binary(std::slice::from_ref(&dir)), Some(bin.clone()));

        let mut proc = LinkProcess::spawn(&bin, &cfg(Role::Host), ports()).unwrap();
        // 等日志读到 2 行（最多 3 秒）
        let mut lines = 0;
        for _ in 0..60 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            lines = proc.log.lock().unwrap().len();
            if lines >= 2 {
                break;
            }
        }
        assert!(lines >= 2, "没读到桩日志，实际 {lines} 行");
        assert!(
            proc.connected.load(std::sync::atomic::Ordering::Relaxed),
            "看到 peer/ip 事件后应标记已连接"
        );
        assert!(proc.running());
        proc.kill();
        assert!(!proc.running());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
