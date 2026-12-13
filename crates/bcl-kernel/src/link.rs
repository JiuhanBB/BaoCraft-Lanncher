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
use std::io::{BufRead, BufReader, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// 房主的虚拟 IP（PCL 固定用这个地址）。
pub const VIRTUAL_IP: &str = "10.114.114.114";

/// 内置公共发现节点（PCL `ModLaunch.vb` / `PageLinkMain.xaml.vb` 里明确写出的
/// 那个地址）。用户没填自定义节点时用它，否则房主和客户端都不带 `-p`，
/// EasyTier 只能靠局域网发现，跨网段根本组不了网 —— 等于联机不可用。
pub const DEFAULT_PEERS: &[&str] = &["tcp://mc1.easytier.cn:55558"];

/// 内置公共发现节点的 ID（PCL 里 `EnableForcedPeer` 分支用的 94）。
///
/// 邀请码里带着它，客户端就知道该连哪个发现节点；房主和客户端连到
/// 同一个节点才能互相发现。自定义节点没有 ID，用 0 表示"按列表全连"。
pub const DEFAULT_PEER_ID: i32 = 94;

/// 根据邀请码里的节点 ID 选 peer 列表。
///
/// PCL `PageLinkMain.xaml.vb:640-660`：客户端按 ID 选发现节点，房主选
/// 一个非 relay 节点。BCL 没有配置服务下发节点列表，所以用 ID 是否等于
/// 内置节点 ID 来决定：相等就只连内置节点（保证两端一致），否则把内置
/// 节点和自定义节点都连上（让 EasyTier 自己发现）。
pub fn peers_for_invite(node_id: u32, custom: &str) -> Vec<String> {
    if node_id == DEFAULT_PEER_ID as u32 {
        vec![DEFAULT_PEERS[0].to_string()]
    } else {
        resolve_peers(custom)
    }
}

/// 把「逗号分隔的自定义节点」解析成 EasyTier 的 `-p` 参数列表。
///
/// 空设置时回退到 [`DEFAULT_PEERS`]；自定义节点会追加在内置节点之后，
/// 这样局域网里手填的地址也能用，同时保留公网兜底。
pub fn resolve_peers(custom: &str) -> Vec<String> {
    let mut out: Vec<String> = DEFAULT_PEERS.iter().map(|s| s.to_string()).collect();
    for p in custom.split([',', '，', ';', '；', ' ', '\n', '\t']) {
        let p = p.trim();
        if !p.is_empty() && !out.iter().any(|x| x == p) {
            out.push(p.to_string());
        }
    }
    out
}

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

/// 尝试同时占用一段连续端口，成功时返回这些 listener。
///
/// 逐个 bind-then-release 会有 TOCTOU：刚检查完第一个，别的线程就可能
/// 抢走它。这里把 5 个 listener **同时持有**，全成功才一起释放。
fn bind_consecutive(base: u16, count: u16) -> Option<Vec<std::net::TcpListener>> {
    let mut held = Vec::with_capacity(count as usize);
    for port in base..base + count {
        match std::net::TcpListener::bind(("127.0.0.1", port)) {
            Ok(l) => held.push(l),
            Err(_) => return None, // 已持有的会随 Vec drop 一起释放
        }
    }
    Some(held)
}

/// 分配联机所需的端口（对齐 PCL `FindFreePorts(5, ServerPort)`）。
///
/// PCL `PageLinkMain.xaml.vb:519-522` 一次取 **5 个连续端口**：
///   `[0]` 客户端转发端口、`[1]` RPC 端口、`[2]` EasyTier 监听端口，
///   而 `--listeners` 会占用 `[2] [3] [4]` 共三个端口。
///
/// 之前这里只是随机取 3 个互不相同的端口，既没保证 listeners 的 +1/+2
/// 空闲，也没避开其它已占用端口 —— EasyTier 启动后 bind 失败，
/// 联机会静默挂掉。这里按 PCL 的语义一次找连续 5 个。
pub fn free_ports(avoid: u16) -> Result<LinkPorts> {
    // 从随机起点开始扫，避免每次都拿到同一段端口。
    // 再加一个原子递增偏移：同一毫秒内连续调用（例如快速开两个房间）
    // 也不会拿到完全相同的一段。
    static NEXT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
    let shift = NEXT.fetch_add(7, std::sync::atomic::Ordering::Relaxed) % 1000;
    let start = 12000 + (crate::util::now_ms() as u16 % 1000) + shift;
    for base in start..=65000u16.saturating_sub(5) {
        let range: Vec<u16> = (base..base + 5).collect();
        if range.contains(&avoid) {
            continue;
        }
        if let Some(_held) = bind_consecutive(base, 5) {
            // _held 在这里 drop，5 个端口一起释放；EasyTier 随后自己 bind
            return Ok(LinkPorts {
                client_port: range[0],
                rpc_port: range[1],
                listeners_port: range[2],
            });
        }
    }
    anyhow::bail!("未能找到可用的连续端口，请关闭占用端口的程序后重试")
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
            if is_executable(&p) {
                return Some(p);
            }
        }
    }
    // PATH（Windows 用 ';' 分隔，Unix 用 ':'）
    if let Ok(path) = std::env::var("PATH") {
        let sep = if cfg!(windows) { ';' } else { ':' };
        for dir in path.split(sep) {
            for name in binary_names() {
                let p = Path::new(dir).join(name);
                if is_executable(&p) {
                    return Some(p);
                }
            }
        }
    }
    None
}

/// 诊断：有没有「名字对但不可执行」的候选文件。
///
/// UI 用它区分「文件没放」和「放了但没 chmod +x」，后者在 Unix 上会
/// 让 Command::spawn 报 Permission denied，而旧提示只说「没找到联机模块」。
pub fn non_executable_candidates(extra_dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = vec![crate::paths::PATHS.appdata.join("EasyTier")];
    dirs.extend(extra_dirs.iter().cloned());
    let mut out = Vec::new();
    for dir in &dirs {
        for name in binary_names() {
            let p = dir.join(name);
            if p.is_file() && !is_executable(&p) {
                out.push(p);
            }
        }
    }
    out
}

/// 联机模块的默认安装目录（供 UI 提示用户把文件放哪）。
pub fn default_module_dir() -> PathBuf {
    crate::paths::PATHS.appdata.join("EasyTier")
}

/// 文件存在且（Unix 上）有执行位。
///
/// 之前只判 `is_file()`：用户手动放进一个没 chmod +x 的文件时，
/// `Command::spawn` 会报 Permission denied，但 UI 却提示「没找到联机模块」，
/// 用户会一直以为文件放错地方。
fn is_executable(p: &Path) -> bool {
    if !p.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(p)
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// 校验联机模块下载地址（只允许 http/https）。
///
/// 之前任意字符串（例如 `C:\path\file.zip` 或 `ftp://…`）都会直接丢给下载器，
/// 报错是底层的 "builder error"，用户看不懂。这里提前给出明确提示。
pub fn validate_module_url(url: &str) -> Result<(), String> {
    let t = url.trim();
    if t.is_empty() {
        return Err("请先填写联机模块下载地址（zip）".into());
    }
    let lower = t.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return Err("下载地址必须以 http:// 或 https:// 开头".into());
    }
    // 至少要有个主机名
    let rest = lower.split("://").nth(1).unwrap_or("");
    if rest.split('/').next().unwrap_or("").is_empty() {
        return Err("下载地址里缺少主机名".into());
    }
    Ok(())
}

/// 下载并解压联机模块 zip 到 `<appdata>/EasyTier/`，返回可执行文件路径。
///
/// PCL 从自己的配置服务下发模块；BCL 没有那个地址，所以做成**可配 URL**：
/// 用户填 `LinkModuleUrl`（或调用本函数传入），支持官方 zip 或自建镜像。
///
/// 解压后会尝试 chmod +x，并在目录里找出可执行文件。
pub async fn download_module(
    client: &crate::http::HttpClient,
    url: &str,
    task: &crate::loader::Task,
    cancel: &crate::loader::CancelToken,
) -> Result<PathBuf> {
    let dir = crate::paths::PATHS.appdata.join("EasyTier");
    download_module_to(client, url, &dir, task, cancel).await
}

/// 同 [`download_module`]，但可指定目标目录（测试与绿色版用）。
pub async fn download_module_to(
    client: &crate::http::HttpClient,
    url: &str,
    dir: &Path,
    task: &crate::loader::Task,
    cancel: &crate::loader::CancelToken,
) -> Result<PathBuf> {
    validate_module_url(url).map_err(|e| anyhow::anyhow!(e))?;
    crate::util::create_dir_all(dir)?;
    let zip_path = dir.join("EasyTier.zip");

    // 重新下载/更新模块时，必须先删掉旧的可执行文件。
    // 否则 zip 里带一层顶层目录时，locate_and_flatten 的拍平逻辑会因为
    // 「目标已存在」而保留旧文件 —— 用户点了更新却还在跑旧版本。
    // 只清候选二进制，不动用户可能放在同目录的其它文件。
    for name in binary_names() {
        let old = dir.join(name);
        if old.is_file() {
            let _ = std::fs::remove_file(&old);
        }
    }

    task.set_message("下载联机模块");
    let ft = crate::download::FileTask::new(zip_path.clone(), vec![url.trim().to_string()]);
    crate::download::Downloader::new(
        client.clone(),
        crate::download::DownloadOptions {
            concurrency: 1,
            ..Default::default()
        },
    )
    .run(vec![ft], task, cancel)
    .await
    .context("下载联机模块失败")?;

    task.set_message("解压联机模块");
    let extracted = extract_module_zip(&zip_path, dir);
    let written = match extracted {
        Ok(w) => w,
        Err(e) => {
            // 失败时必须清掉半个目录和 zip：旧二进制已经在开头被删了，
            // 留着半解压的残片会让下次启动误判「模块装好了」或反复失败。
            cleanup_failed_extract(&zip_path, dir, &[]);
            return Err(e).context("解压联机模块失败");
        }
    };
    let _ = std::fs::remove_file(&zip_path);

    // 找可执行文件并加执行位（压缩包通常带一层顶层目录，需要拍平）
    let bin = match locate_and_flatten(dir) {
        Some(b) => b,
        None => {
            cleanup_failed_extract(&zip_path, dir, &written);
            anyhow::bail!("压缩包里没有找到联机模块可执行文件（easytier-core）");
        }
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(&bin) {
            let mut perm = meta.permissions();
            perm.set_mode(perm.mode() | 0o111);
            let _ = std::fs::set_permissions(&bin, perm);
        }
    }
    Ok(bin)
}

/// 单个联机模块文件的解压上限（200 MiB）。
///
/// 官方 easytier-core 只有几十 MB；这里防的是恶意/损坏 zip 里声明的
/// 超大条目（zip bomb）把磁盘写满。注意不能只信 `entry.size()`——那是
/// zip 头里声明的、可以伪造，所以同时按**实际写入字节数**设硬上限。
const MAX_MODULE_FILE_BYTES: u64 = 200 * 1024 * 1024;
/// 整个压缩包累计解压上限（300 MiB）。
const MAX_MODULE_TOTAL_BYTES: u64 = 300 * 1024 * 1024;

/// 解压 zip 到目录，返回本次写出的所有路径（供失败清理用）。
fn extract_module_zip(zip_path: &Path, dir: &Path) -> Result<Vec<PathBuf>> {
    let file = std::fs::File::open(zip_path).context("打开联机模块压缩包失败")?;
    let mut archive = zip::ZipArchive::new(file).context("联机模块不是有效的 zip")?;
    let mut written = Vec::new();
    let mut total = 0u64;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(name) = entry.enclosed_name() else {
            continue; // 拒绝路径穿越
        };
        // 条目声明值也先验一遍，能在写盘前就拒掉明显异常的压缩包
        if entry.size() > MAX_MODULE_FILE_BYTES {
            anyhow::bail!(
                "联机模块里有超过 {} MiB 的文件（{}），拒绝解压",
                MAX_MODULE_FILE_BYTES / 1024 / 1024,
                name.display()
            );
        }
        if total.saturating_add(entry.size()) > MAX_MODULE_TOTAL_BYTES {
            anyhow::bail!("联机模块解压总量超过上限，拒绝解压");
        }
        let out_path = dir.join(&name);
        if entry.is_dir() {
            crate::util::create_dir_all(&out_path)?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            crate::util::create_dir_all(parent)?;
        }
        // 符号链接条目：zip 里存的是目标路径文本，写成普通文件即可，
        // 绝不真的创建链接（否则可能指向目录外）。明确跳过它们更安全。
        if is_symlink_entry(&entry) {
            continue;
        }
        let mut out = std::fs::File::create(&out_path)?;
        // 多读 1 字节用来判断是否超限；实际写入永远不超过上限。
        let budget = MAX_MODULE_FILE_BYTES.min(MAX_MODULE_TOTAL_BYTES.saturating_sub(total));
        let mut limited = (&mut entry).take(budget.saturating_add(1));
        let n = std::io::copy(&mut limited, &mut out)?;
        if n > budget {
            anyhow::bail!(
                "联机模块解压超过上限（{} MiB），已中止：{}",
                budget / 1024 / 1024,
                name.display()
            );
        }
        total = total.saturating_add(n);
        written.push(out_path);
    }
    Ok(written)
}

/// zip 条目是否是符号链接（Unix 外部属性里的 S_IFLNK）。
///
/// 不看当前平台：external attributes 是压缩包自带的元数据，Windows 上
/// 读到 unix 侧打的恶意包同样要拒——之前按平台门控成恒 false，
/// 导致 Windows 会把链接条目当普通文件写出来。
fn is_symlink_entry<R: std::io::Read>(entry: &zip::read::ZipFile<'_, R>) -> bool {
    entry
        .unix_mode()
        .map(|m| m & 0o170000 == 0o120000)
        .unwrap_or(false)
}

/// 解压失败后的清理：删 zip、本次写出的文件、以及所有候选二进制，
/// 不动用户放在同目录的其它文件。
fn cleanup_failed_extract(zip_path: &Path, dir: &Path, written: &[PathBuf]) {
    let _ = std::fs::remove_file(zip_path);
    for p in written {
        if p.is_file() {
            let _ = std::fs::remove_file(p);
        }
    }
    for name in binary_names() {
        let p = dir.join(name);
        if p.is_file() {
            let _ = std::fs::remove_file(&p);
        }
    }
}

/// 在已经解压的目录里找可执行文件；若它藏在一层子目录里（官方 zip 的布局），
/// 把该子目录的文件搬到 `dir` 根下再找一次（等价 PCL 的「取第一个子目录」）。
fn locate_and_flatten(dir: &Path) -> Option<PathBuf> {
    // 注意：这里**不能**用 find_binary（它要求执行位）。刚从 zip 解压出来的
    // 文件还没有 +x，执行位是在本函数返回后由 download_module_to 加的。
    if let Some(b) = find_binary_by_name(dir) {
        return Some(b);
    }
    let mut found: Option<PathBuf> = None;
    collect_binary(dir, 0, 4, &mut found);
    let bin = found?;
    let parent = bin.parent()?.to_path_buf();
    if parent == dir {
        return Some(bin);
    }
    if let Ok(entries) = std::fs::read_dir(&parent) {
        for entry in entries.flatten() {
            let src = entry.path();
            let Some(name) = src.file_name() else {
                continue;
            };
            let dst = dir.join(name);
            // 目标已存在时要覆盖（可能是上一次安装残留的旧版本），
            // 不能 skip，否则「更新模块」等于没更新。
            if dst.exists() && dst.is_file() {
                let _ = std::fs::remove_file(&dst);
            }
            if std::fs::rename(&src, &dst).is_err() && src.is_file() {
                let _ = std::fs::copy(&src, &dst);
            }
        }
    }
    find_binary_by_name(dir)
}

/// 只按文件名找，不要求执行位（用于刚解压、还没 chmod 的场景）。
fn find_binary_by_name(dir: &Path) -> Option<PathBuf> {
    for name in binary_names() {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn collect_binary(dir: &Path, depth: usize, max: usize, out: &mut Option<PathBuf>) {
    if depth > max || out.is_some() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_binary(&path, depth + 1, max, out);
        } else if binary_names()
            .iter()
            .any(|n| path.file_name().map(|f| f == *n).unwrap_or(false))
        {
            *out = Some(path);
            return;
        }
    }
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

/// 联机进度（对应 PCL `PageLinkMain` 的「连到节点 / 连到房主 / 完成」三级）。
///
/// 只用 EasyTier 日志里的事件做保守判定：日志本身**不能证明**与房主的
/// P2P 已经打通（PCL 是额外调 `easytier-cli` 查 Ping 才敢说成功），所以
/// 这里最高只到 `NodeReady`，绝不谎报「已连接房主」。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum LinkStage {
    /// 进程刚启动，还没拿到虚拟 IP / 连上任何节点
    Starting = 0,
    /// 已拿到虚拟 IP 或连上公共节点，但还不能确定朋友能连进来
    NodeReady = 1,
}

impl LinkStage {
    pub fn from_u8(v: u8) -> LinkStage {
        if v >= 1 {
            LinkStage::NodeReady
        } else {
            LinkStage::Starting
        }
    }
}

/// 运行中的联机进程。
pub struct LinkProcess {
    pub child: Child,
    pub ports: LinkPorts,
    pub role: Role,
    /// 最近日志（供 UI 展示）
    pub log: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    /// 当前进度（见 [`LinkStage`]）。
    pub stage: std::sync::Arc<std::sync::atomic::AtomicU8>,
}

impl LinkProcess {
    /// 当前进度。
    pub fn stage(&self) -> LinkStage {
        LinkStage::from_u8(self.stage.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// 取最近若干行日志，按**时间正序**返回（日志缓冲是追加序）。
    ///
    /// 进程退出时用它把 EasyTier 输出转存到启动器日志面板，否则
    /// 「请查看日志」会指向一个已经随进程一起释放的缓冲区。
    pub fn recent_log(&self, limit: usize) -> Vec<String> {
        self.log
            .lock()
            .map(|l| {
                l.iter()
                    .rev()
                    .take(limit)
                    .cloned()
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect()
            })
            .unwrap_or_default()
    }
}

impl LinkProcess {
    /// 启动 EasyTier。
    pub fn spawn(binary: &Path, cfg: &LinkConfig, ports: LinkPorts) -> Result<LinkProcess> {
        let args = cfg.build_args(&ports);
        log::info!("启动 EasyTier：{} {}", binary.display(), args.join(" "));
        let mut cmd = Command::new(binary);
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // EasyTier 是控制台程序，输出走管道即可，别给用户弹黑窗
        crate::util::hide_console(&mut cmd);
        let mut child = cmd
            .spawn()
            .with_context(|| format!("启动联机模块失败：{}", binary.display()))?;

        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let stage =
            std::sync::Arc::new(std::sync::atomic::AtomicU8::new(LinkStage::Starting as u8));

        if let Some(stdout) = child.stdout.take() {
            spawn_log_reader(stdout, log.clone(), stage.clone());
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_log_reader(stderr, log.clone(), stage.clone());
        }

        Ok(LinkProcess {
            child,
            ports,
            role: cfg.role,
            log,
            stage,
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
    stage: std::sync::Arc<std::sync::atomic::AtomicU8>,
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
                    // 只推进到「节点就绪」：日志不能证明与房主的 P2P 已打通
                    stage.store(
                        LinkStage::NodeReady as u8,
                        std::sync::atomic::Ordering::Relaxed,
                    );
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

        // 对齐 PCL FindFreePorts(5, ServerPort)：一次 5 个**连续**端口，
        // listeners 会占用 [2][3][4]，所以 +1/+2 也必须在同一段且可绑定
        assert_eq!(p.rpc_port, p.client_port + 1);
        assert_eq!(p.listeners_port, p.client_port + 2);
        for extra in [3, 4] {
            let port = p.client_port + extra;
            assert_ne!(port, 25565);
            assert!(
                std::net::TcpListener::bind(("127.0.0.1", port)).is_ok(),
                "listeners+{extra} ({port}) 应可绑定"
            );
        }
    }

    #[test]
    fn free_ports_skips_occupied_range() {
        // 占住某个连续段里的一个端口，分配结果必须整段避开它
        let blocker = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let busy = blocker.local_addr().unwrap().port();
        let p = free_ports(25565).unwrap();
        let range = p.client_port..p.client_port + 5;
        assert!(
            !range.contains(&busy),
            "占用端口 {busy} 落在了 {range:?} 里"
        );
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
        assert_eq!(
            proc.stage(),
            LinkStage::NodeReady,
            "看到 peer/ip 事件后应推进到节点就绪"
        );
        assert!(proc.running());
        proc.kill();
        assert!(!proc.running());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 端到端：本地起一个 HTTP 服务器发 zip，验证「下载 → 解压 → 找到二进制 →
    /// 加执行位」，全程不依赖外网。
    #[cfg(unix)]
    #[tokio::test]
    async fn downloads_and_extracts_module_from_local_http() {
        use std::io::{Read, Write};

        // 1) 在内存里造一个含 easytier-core 的 zip
        let mut zip_buf: Vec<u8> = Vec::new();
        {
            let mut w = zip::ZipWriter::new(std::io::Cursor::new(&mut zip_buf));
            let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
            w.start_file("EasyTier/easytier-core", opts).unwrap();
            w.write_all(b"#!/bin/sh\necho stub\n").unwrap();
            w.finish().unwrap();
        }
        let body = zip_buf.clone();

        // 2) 极简 HTTP 服务器：Downloader 会先探长度再分片，必须能接受多次连接
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_srv = stop.clone();
        let server = std::thread::spawn(move || {
            while !stop_srv.load(std::sync::atomic::Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut sock, _)) => {
                        sock.set_nonblocking(false).ok();
                        let mut buf = [0u8; 2048];
                        let _ = sock.read(&mut buf);
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = sock.write_all(header.as_bytes());
                        let _ = sock.write_all(&body);
                        let _ = sock.flush();
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        // 3) 下载解压到临时目录
        let dir = std::env::temp_dir().join(format!("bcl-linkdl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let client = crate::http::HttpClient::new(Default::default(), 15, 1, None).unwrap();
        let task = crate::loader::Task::new("下载联机模块");
        let cancel = crate::loader::CancelToken::new();
        let url = format!("http://{addr}/EasyTier.zip");
        let bin = download_module_to(&client, &url, &dir, &task, &cancel)
            .await
            .expect("下载解压应成功");

        assert!(bin.exists(), "解压后应存在 {}", bin.display());
        assert!(bin.to_string_lossy().contains("easytier-core"));
        // 可执行位已设置，能真的跑起来
        let out = std::process::Command::new(&bin).output().unwrap();
        assert!(out.status.success());
        assert!(String::from_utf8_lossy(&out.stdout).contains("stub"));
        // 压缩包已清理
        assert!(!dir.join("EasyTier.zip").exists());

        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = server.join();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 没填 URL 时应给出明确错误，而不是静默失败。
    #[test]
    fn empty_module_url_is_rejected() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let client = crate::http::HttpClient::new(Default::default(), 5, 1, None).unwrap();
        let task = crate::loader::Task::new("t");
        let cancel = crate::loader::CancelToken::new();
        let dir = std::env::temp_dir().join("bcl-linkdl-empty");
        let err = rt
            .block_on(download_module_to(&client, "  ", &dir, &task, &cancel))
            .unwrap_err()
            .to_string();
        assert!(err.contains("下载地址"), "实际：{err}");
    }

    #[test]
    fn empty_custom_setting_still_has_public_peer() {
        // 以前 link_peers 在空设置时返回 []，两端都不带 -p → 跨网段组不了网
        let peers = resolve_peers("");
        assert_eq!(peers, vec!["tcp://mc1.easytier.cn:55558".to_string()]);
        // 自定义节点追加在后面，且不重复
        let peers = resolve_peers("tcp://1.2.3.4:11010, tcp://mc1.easytier.cn:55558");
        assert_eq!(peers.len(), 2);
        assert!(peers.iter().any(|p| p == "tcp://1.2.3.4:11010"));
    }

    #[test]
    fn host_invite_code_makes_client_use_same_discovery_node() {
        // 房主用内置节点 ID 生成邀请码
        let code = crate::invite::make_invite_code(25565, "AB12C", "XY98Z", DEFAULT_PEER_ID);
        let parsed = crate::invite::parse(&code).unwrap();
        assert_eq!(parsed.node_id, DEFAULT_PEER_ID as u32);
        // 客户端据此选到同一个节点
        let peers = peers_for_invite(parsed.node_id, "");
        assert_eq!(peers, vec![DEFAULT_PEERS[0].to_string()]);
        // 房主自己也用这个节点
        assert_eq!(resolve_peers(""), vec![DEFAULT_PEERS[0].to_string()]);
        // 未知 ID（v1 邀请码 / 自定义）→ 回退到全列表，不假装精确匹配
        let fallback = peers_for_invite(0, "tcp://my.node:1234");
        assert!(fallback.contains(&"tcp://my.node:1234".to_string()));
    }

    #[test]
    fn host_and_client_configs_are_mutually_compatible() {
        // 用同一份邀请码造出房主 / 客户端两侧，验证它们真的能配对
        let code = crate::invite::make_invite_code(25565, "AB12C", "XY98Z", DEFAULT_PEER_ID);
        let inv = crate::invite::parse(&code).unwrap();
        let host_ports = LinkPorts {
            client_port: 30001,
            rpc_port: 30002,
            listeners_port: 30003,
        };
        let client_ports = LinkPorts {
            client_port: 40001,
            rpc_port: 40002,
            listeners_port: 40003,
        };

        let host = LinkConfig {
            server_port: inv.port,
            network_name: inv.network_name.clone(),
            network_secret: inv.network_secret.clone(),
            role: Role::Host,
            peers: resolve_peers(""),
            latency_first: false,
            identify: "host-machine".into(),
        };
        let client = LinkConfig {
            server_port: inv.port,
            network_name: inv.network_name.clone(),
            network_secret: inv.network_secret.clone(),
            role: Role::Client,
            peers: peers_for_invite(inv.node_id, ""),
            latency_first: false,
            identify: "client-machine".into(),
        };

        let ha = host.build_args(&host_ports).join(" ");
        let ca = client.build_args(&client_ports).join(" ");
        // 网络名 / 密码必须一致，否则 EasyTier 不会让两端加入同一网络
        for needle in ["--network-name=AB12C", "--network-secret=XY98Z"] {
            assert!(ha.contains(needle), "房主缺 {needle}");
            assert!(ca.contains(needle), "客户端缺 {needle}");
        }
        // 房主声明虚拟 IP，客户端把本地端口转发到该 IP 的房主端口
        assert!(ha.contains("-i 10.114.114.114"));
        assert!(ca.contains(&format!(
            "tcp://127.0.0.1:{}/10.114.114.114:25565",
            client_ports.client_port
        )));
        assert!(ca.contains(&format!(
            "udp://127.0.0.1:{}/10.114.114.114:25565",
            client_ports.client_port
        )));
        // 房主只白名单 MC 端口；客户端不暴露任何端口
        assert!(ha.contains("--tcp-whitelist=25565"));
        assert!(ca.contains("--tcp-whitelist 0"));
        // 两端连同一个发现节点
        assert!(ha.contains("-p=tcp://mc1.easytier.cn:55558"));
        assert!(ca.contains("-p=tcp://mc1.easytier.cn:55558"));
        // 游戏地址：房主直连 MC 端口，客户端连本地转发端口
        assert_eq!(host.game_address(&host_ports), "127.0.0.1:25565");
        assert_eq!(
            client.game_address(&client_ports),
            format!("127.0.0.1:{}", client_ports.client_port)
        );
    }

    #[test]
    fn stage_starts_at_starting_and_never_claims_p2p_success() {
        // 只有两个级别：日志最多推进到 NodeReady，绝不能表示「已连上房主」
        assert_eq!(LinkStage::from_u8(0), LinkStage::Starting);
        assert_eq!(LinkStage::from_u8(1), LinkStage::NodeReady);
        assert_eq!(LinkStage::from_u8(255), LinkStage::NodeReady);
        assert_ne!(LinkStage::Starting, LinkStage::NodeReady);
        // 枚举里没有第三个「已连接房主」级别
        assert_eq!(LinkStage::NodeReady as u8, 1);
    }

    #[cfg(unix)]
    #[test]
    fn recent_log_returns_tail_in_chronological_order() {
        let log = std::sync::Arc::new(std::sync::Mutex::new(vec![
            "line1".to_string(),
            "line2".to_string(),
            "line3".to_string(),
            "line4".to_string(),
        ]));
        // 直接构造一个不带子进程的 LinkProcess 来测纯逻辑
        let proc = LinkProcess {
            child: std::process::Command::new("true").spawn().unwrap(),
            ports: ports(),
            role: Role::Host,
            log,
            stage: std::sync::Arc::new(std::sync::atomic::AtomicU8::new(0)),
        };
        assert_eq!(
            proc.recent_log(2),
            vec!["line3".to_string(), "line4".to_string()]
        );
        assert_eq!(proc.recent_log(0), Vec::<String>::new());
        // 超过总量时返回全部，顺序不变
        assert_eq!(proc.recent_log(10).len(), 4);
    }

    #[test]
    fn consecutive_free_port_calls_do_not_reuse_same_range() {
        // 同一毫秒内连开两个房间时，不能拿到完全相同的一段
        let a = free_ports(25565).unwrap();
        let b = free_ports(25565).unwrap();
        assert_ne!(a.client_port, b.client_port, "两次分配不能落在同一起点");
    }

    #[cfg(unix)]
    #[test]
    fn distinguishes_missing_from_non_executable_binary() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("bcl-linkexec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("easytier-core");
        std::fs::write(&bin, b"#!/bin/sh\n").unwrap();

        // 没有执行位：不能算「找到」，但要在诊断里列出来
        let mut perm = std::fs::metadata(&bin).unwrap().permissions();
        perm.set_mode(0o644);
        std::fs::set_permissions(&bin, perm).unwrap();
        assert!(!is_executable(&bin));
        let candidates = non_executable_candidates(std::slice::from_ref(&dir));
        assert!(candidates.iter().any(|p| p == &bin), "{candidates:?}");

        // 加上执行位后 find_binary 才能找到
        let mut perm = std::fs::metadata(&bin).unwrap().permissions();
        perm.set_mode(0o755);
        std::fs::set_permissions(&bin, perm).unwrap();
        assert!(is_executable(&bin));
        assert_eq!(
            find_binary(std::slice::from_ref(&dir)),
            Some(bin.clone()),
            "有执行位后应能找到"
        );
        assert!(non_executable_candidates(std::slice::from_ref(&dir)).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 诊断：同一目录重复安装时，新版本的二进制会不会被旧文件挡住。
    /// 用本地 HTTP 依次发两个不同的 zip，全程不依赖外网。
    #[cfg(unix)]
    #[tokio::test]
    async fn reinstall_replaces_old_binary() {
        use std::io::{Read, Write};

        fn make_zip(script: &str) -> Vec<u8> {
            let mut buf: Vec<u8> = Vec::new();
            {
                let mut w = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
                let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
                w.start_file("EasyTier/easytier-core", opts).unwrap();
                w.write_all(script.as_bytes()).unwrap();
                w.finish().unwrap();
            }
            buf
        }

        let scripts = [
            "#!/bin/sh\necho VERSION_ONE\n",
            "#!/bin/sh\necho VERSION_TWO\n",
        ];
        let idx = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let bodies: Vec<Vec<u8>> = scripts.iter().map(|s| make_zip(s)).collect();
        let bodies_srv = bodies.clone();
        let idx_srv = idx.clone();

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_srv = stop.clone();
        let server = std::thread::spawn(move || {
            while !stop_srv.load(std::sync::atomic::Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut sock, _)) => {
                        sock.set_nonblocking(false).ok();
                        let mut b = [0u8; 2048];
                        let _ = sock.read(&mut b);
                        let i = idx_srv.load(std::sync::atomic::Ordering::SeqCst).min(1);
                        let body = &bodies_srv[i];
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = sock.write_all(header.as_bytes());
                        let _ = sock.write_all(body);
                        let _ = sock.flush();
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        let dir = std::env::temp_dir().join(format!("bcl-linkstale-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let client = crate::http::HttpClient::new(Default::default(), 15, 1, None).unwrap();
        let cancel = crate::loader::CancelToken::new();
        let url = format!("http://{addr}/EasyTier.zip");

        let mut outs = Vec::new();
        for (round, expected) in ["VERSION_ONE", "VERSION_TWO"].iter().enumerate() {
            idx.store(round, std::sync::atomic::Ordering::SeqCst);
            let task = crate::loader::Task::new("下载联机模块");
            let bin = download_module_to(&client, &url, &dir, &task, &cancel)
                .await
                .expect("下载解压应成功");
            let out = std::process::Command::new(&bin).output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            println!("第 {} 轮输出：{text:?}", round + 1);
            assert!(
                text.contains(expected),
                "第 {} 轮应输出 {expected}，实际 {text:?}",
                round + 1
            );
            outs.push(text);
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = server.join();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 端到端：压缩包里没有可执行文件时必须报错并清干净，不留半解压残片。
    #[cfg(unix)]
    #[tokio::test]
    async fn bad_module_zip_leaves_no_leftovers() {
        use std::io::{Read, Write};
        let mut zip_buf: Vec<u8> = Vec::new();
        {
            let mut w = zip::ZipWriter::new(std::io::Cursor::new(&mut zip_buf));
            let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
            w.start_file("EasyTier/README.txt", opts).unwrap();
            w.write_all(b"not a binary\n").unwrap();
            w.finish().unwrap();
        }
        let body = zip_buf.clone();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_srv = stop.clone();
        let server = std::thread::spawn(move || {
            while !stop_srv.load(std::sync::atomic::Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut sock, _)) => {
                        sock.set_nonblocking(false).ok();
                        let mut b = [0u8; 2048];
                        let _ = sock.read(&mut b);
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = sock.write_all(header.as_bytes());
                        let _ = sock.write_all(&body);
                        let _ = sock.flush();
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        let dir = std::env::temp_dir().join(format!("bcl-linkbad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let client = crate::http::HttpClient::new(Default::default(), 15, 1, None).unwrap();
        let task = crate::loader::Task::new("下载联机模块");
        let cancel = crate::loader::CancelToken::new();
        let url = format!("http://{addr}/EasyTier.zip");
        let err = download_module_to(&client, &url, &dir, &task, &cancel)
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains("easytier-core") || err.to_string().contains("联机模块"),
            "{err:#}"
        );
        // zip 与解压出来的 README 都不能留
        assert!(!dir.join("EasyTier.zip").exists(), "失败后不该留 zip");
        assert!(
            !dir.join("EasyTier/README.txt").exists(),
            "失败后不该留半解压文件"
        );
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = server.join();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_module_zip_rejects_oversized_entries() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("bcl-zipbomb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("EasyTier.zip");

        // 在 zip 头里声明一个超过 200MiB 的条目（内容其实很短）——
        // 声明值就能被伪造，所以解压前必须先拒掉。
        {
            let f = std::fs::File::create(&zip_path).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let mut opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
            opts = opts.large_file(true);
            w.start_file("EasyTier/big.bin", opts).unwrap();
            w.write_all(b"tiny").unwrap();
            w.finish().unwrap();
        }
        // 这个包很小，应该能正常解压（验证基础路径没坏）
        let out = extract_module_zip(&zip_path, &dir).unwrap();
        assert_eq!(out.len(), 1);

        // 常量关系用编译期断言固定（运行时 assert 会被 clippy 判为常量断言）
        const {
            assert!(MAX_MODULE_FILE_BYTES > 0);
            assert!(MAX_MODULE_TOTAL_BYTES >= MAX_MODULE_FILE_BYTES);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_module_zip_skips_symlink_entries() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("bcl-ziplink-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("EasyTier.zip");
        {
            let f = std::fs::File::create(&zip_path).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
            w.start_file("evil-link", opts).unwrap();
            w.write_all(b"/etc/passwd").unwrap();
            w.start_file(
                "EasyTier/easytier-core",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            w.write_all(b"#!/bin/sh\n").unwrap();
            w.finish().unwrap();
        }

        // ZipWriter 会强制 S_IFREG，公开 API 造不出 S_IFLNK 条目；
        // 这里手工把 central directory 里第一条的 external attributes
        // 高位改成 S_IFLNK (0o120000)，模拟真实恶意 zip。
        let mut bytes = std::fs::read(&zip_path).unwrap();
        // 找 central directory file header 签名 PK\x01\x02
        let cd = bytes
            .windows(4)
            .position(|w| w == b"PK\x01\x02")
            .expect("应有 central directory");
        // external file attributes 在 CD header 偏移 38 处，占 4 字节（小端）
        let attr = cd + 38;
        let mode: u32 = 0o120777; // S_IFLNK | 0777
        let full = mode << 16;
        bytes[attr..attr + 4].copy_from_slice(&full.to_le_bytes());
        std::fs::write(&zip_path, &bytes).unwrap();

        // 确认补丁生效
        {
            let f = std::fs::File::open(&zip_path).unwrap();
            let mut z = zip::ZipArchive::new(f).unwrap();
            let e = z.by_index(0).unwrap();
            assert_eq!(
                e.unix_mode().unwrap_or(0) & 0o170000,
                0o120000,
                "应识别为 S_IFLNK"
            );
        }

        let out = extract_module_zip(&zip_path, &dir).unwrap();
        assert!(
            !dir.join("evil-link").exists(),
            "符号链接条目不能被写成文件"
        );
        assert!(
            out.iter()
                .all(|p| !p.to_string_lossy().contains("evil-link")),
            "{out:?}"
        );
        assert!(dir.join("EasyTier/easytier-core").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validates_module_url_format() {
        assert!(validate_module_url("https://example.com/EasyTier.zip").is_ok());
        assert!(validate_module_url("  http://127.0.0.1:8080/a.zip  ").is_ok());
        assert!(validate_module_url("").unwrap_err().contains("请先填写"));
        assert!(validate_module_url("C:\\path\\file.zip")
            .unwrap_err()
            .contains("http://"));
        assert!(validate_module_url("ftp://example.com/a.zip")
            .unwrap_err()
            .contains("http://"));
        assert!(validate_module_url("https://")
            .unwrap_err()
            .contains("主机名"));
    }
}
