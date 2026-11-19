//! 并发下载引擎 —— 对应 PCL 的 `NetFile` / `NetThread` / `NetManagerClass` / `LoaderDownload`。
//!
//! PCL 的下载器是它最复杂的一块：多文件并发、单文件分片、断点续传、
//! 多源回退、已存在文件复用、动态加减线程。这里把这套能力重写一遍：
//!
//! * **多文件并发**：`Semaphore` 控制同时在下的文件数；
//! * **单文件分片**：大于阈值的文件按 `Range` 切成 N 段并行拉取；
//! * **断点续传**：分片进度记录在 `<文件>.bclpart.json` 里，中断后接着下；
//! * **多源回退**：一个源失败自动换下一个；
//! * **复用已有文件**：从其它 `.minecraft` 目录按相对路径 + SHA1 找同款文件直接复制；
//! * **完整性校验**：下载完统一校验 SHA1。

use crate::http::HttpClient;
use crate::loader::CancelToken;
use crate::loader::Task;
use crate::util;
use anyhow::{Context, Result};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::AsyncWriteExt;
use tokio::sync::Semaphore;

/// 全局共享限速器（虚拟时钟算法）。
///
/// 对应 PCL 的 `NetTaskSpeedLimitLeft`：64 个并发流**共享一个总额度**，
/// 而不是每流各限一份。做法是维护一条"虚拟发送时间线"：
/// 每来 n 字节就把时间线往后推 `n / rate` 秒，然后让该流睡到那个时刻。
/// 用 `Instant` 而非系统时钟，避免时间回拨；Mutex 只在计算时短暂持有，
/// 不跨 await，所以不会阻塞其它流。
#[derive(Clone)]
pub struct RateLimiter {
    inner: Option<Arc<LimiterInner>>,
}

struct LimiterInner {
    /// 每秒允许的字节数。
    bytes_per_sec: u64,
    /// 虚拟时间线（自 `start` 起的纳秒数）。
    cursor_ns: Mutex<u64>,
    start: std::time::Instant,
}

impl RateLimiter {
    pub fn new(speed_limit_kb: u64) -> Self {
        if speed_limit_kb == 0 {
            return RateLimiter { inner: None };
        }
        RateLimiter {
            inner: Some(Arc::new(LimiterInner {
                bytes_per_sec: (speed_limit_kb.saturating_mul(1024)).max(1),
                cursor_ns: Mutex::new(0),
                start: std::time::Instant::now(),
            })),
        }
    }

    /// 声明收到了 `bytes` 字节，必要时异步等待以守住总额度。
    async fn wait(&self, bytes: usize) {
        let Some(inner) = &self.inner else {
            return;
        };
        let bytes = bytes as u64;
        // 单个流一次最多让时间线推进 250ms，避免大 chunk 把其它流饿死
        let delay_ns = bytes.saturating_mul(1_000_000_000) / inner.bytes_per_sec;
        let cap_ns = 250_000_000u64;
        let target_ns = {
            let mut cursor = inner.cursor_ns.lock().unwrap();
            let elapsed = inner.start.elapsed().as_nanos() as u64;
            let now = (*cursor).max(elapsed);
            // 限速很慢时允许一次睡长一点，但不要无限累积
            *cursor = now.saturating_add(delay_ns.min(cap_ns * 4));
            now.saturating_add(delay_ns)
        };
        let elapsed = inner.start.elapsed().as_nanos() as u64;
        if target_ns > elapsed {
            let sleep = (target_ns - elapsed).min(cap_ns * 4);
            tokio::time::sleep(std::time::Duration::from_nanos(sleep)).await;
        }
    }
}

/// 一个待下载文件。
#[derive(Debug, Clone)]
pub struct FileTask {
    /// 目标路径（绝对路径）。
    pub local: PathBuf,
    /// 候选下载地址，按优先级排列。
    pub urls: Vec<String>,
    /// 期望大小，未知为 `None`。
    pub size: Option<u64>,
    /// 期望 SHA1，空串表示不校验。
    pub sha1: String,
}

impl FileTask {
    pub fn new(local: impl Into<PathBuf>, urls: Vec<String>) -> Self {
        FileTask {
            local: local.into(),
            urls,
            size: None,
            sha1: String::new(),
        }
    }

    pub fn with_size(mut self, size: u64) -> Self {
        self.size = Some(size);
        self
    }

    pub fn with_sha1(mut self, sha1: impl Into<String>) -> Self {
        self.sha1 = sha1.into();
        self
    }
}

/// 下载行为配置。
#[derive(Debug, Clone)]
pub struct DownloadOptions {
    /// 同时下载的文件数。
    pub concurrency: usize,
    /// 单文件分片数。
    pub threads_per_file: usize,
    /// 超过这个大小才分片。
    pub chunk_threshold: u64,
    /// 单文件失败重试次数。
    pub retry: usize,
    /// 是否尝试从其它目录复用已有文件。
    pub reuse_existing: bool,
    /// 下载完成后是否校验 SHA1。
    pub verify: bool,
    /// 用于复用的其它游戏根目录。
    pub reuse_roots: Vec<PathBuf>,
    /// 本游戏根目录（用于计算相对路径）。
    pub game_root: PathBuf,
    /// 是否容忍单个文件失败（整合包里常有已失效的链接）。
    pub tolerate_failures: bool,
    /// 全局限速（KB/s，0 = 不限）。对应 PCL 的 `ToolDownloadSpeed`。
    ///
    /// 这是**所有并发流共享**的总额度：用一个进程级令牌桶分配，
    /// 不是每流各限一份，否则 64 线程就等于没限速。
    pub speed_limit_kb: u64,
}

impl Default for DownloadOptions {
    fn default() -> Self {
        DownloadOptions {
            concurrency: 8,
            threads_per_file: 4,
            chunk_threshold: 1024 * 1024,
            retry: 3,
            reuse_existing: true,
            verify: true,
            reuse_roots: Vec::new(),
            game_root: PathBuf::new(),
            tolerate_failures: false,
            speed_limit_kb: 0,
        }
    }
}

impl DownloadOptions {
    pub fn from_settings(settings: &crate::config::Settings) -> Self {
        DownloadOptions {
            concurrency: settings.get_i64("DownloadThread").clamp(1, 256) as usize,
            threads_per_file: settings.get_i64("DownloadThreadPerFile").clamp(1, 32) as usize,
            chunk_threshold: 1024 * 1024,
            retry: settings.get_i64("DownloadRetry").clamp(1, 10) as usize,
            reuse_existing: settings.get_bool("DownloadReuseFiles"),
            verify: settings.get_bool("DownloadCheckFile"),
            // PCL 的 LaunchFolders：把其它 .minecraft 目录作为复用根，
            // 按相对路径 + SHA1 命中就直接复制，省掉重复下载。
            reuse_roots: settings
                .get("LaunchFolders")
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str())
                        .map(PathBuf::from)
                        .filter(|p| p.is_dir())
                        .collect()
                })
                .unwrap_or_default(),
            game_root: crate::paths::PATHS.game.clone(),
            tolerate_failures: false,
            // PCL 的 ToolDownloadSpeed：0 为不限，单位 KB/s
            speed_limit_kb: settings.get_i64("DownloadSpeedLimit").max(0) as u64,
        }
    }
}

/// 下载结果统计。
#[derive(Debug, Default, Clone)]
pub struct DownloadStats {
    /// 实际从网络下载的文件数。
    pub downloaded: usize,
    /// 复用/已存在而跳过的文件数。
    pub skipped: usize,
    /// 失败的文件数（仅在 `tolerate_failures` 下可能非 0）。
    pub failed: usize,
    /// 总字节数。
    pub bytes: u64,
    /// 耗时。
    pub elapsed: std::time::Duration,
}

impl DownloadStats {
    pub fn speed(&self) -> f64 {
        let secs = self.elapsed.as_secs_f64();
        if secs > 0.0 {
            self.bytes as f64 / secs
        } else {
            0.0
        }
    }
}

// ---------------------------------------------------------------------------
// 断点续传元数据
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Serialize, Deserialize)]
struct PartMeta {
    size: u64,
    sha1: String,
    /// 已完成的分片下标。
    done: Vec<usize>,
}

/// 把 `.part` 提交成目标文件。
///
/// `std::fs::rename` 本身在各平台都会**替换**已存在的目标
/// （Windows 上走 `MoveFileExW`），但有两种现实情况会失败：
///
/// * `from` 与 `to` 在不同文件系统（临时目录与游戏目录分属不同挂载点）；
/// * 目标被别的进程占用（杀毒软件/上一个实例未退出）。
///
/// 所以先尽力删掉目标再 rename，失败则退回复制（复制后删掉临时文件）。
fn commit_part(part: &Path, target: &Path) -> Result<()> {
    if target.exists() {
        let _ = std::fs::remove_file(target);
    }
    if std::fs::rename(part, target).is_ok() {
        return Ok(());
    }
    std::fs::copy(part, target).with_context(|| format!("写入失败：{}", target.display()))?;
    let _ = std::fs::remove_file(part);
    Ok(())
}

/// 判断错误是不是「服务端不支持 Range 请求」（应当退化成单流下载）。
fn supports_range(err: &anyhow::Error) -> bool {
    let text = format!("{err:#}");
    // 分片请求拿到 200（而不是 206）说明服务端忽略了 Range；416 也是同样意思
    !(text.contains("分片请求失败（HTTP 200") || text.contains("分片请求失败（HTTP 416"))
}

fn part_path(local: &Path) -> PathBuf {
    let mut s = local.as_os_str().to_os_string();
    s.push(".bclpart");
    PathBuf::from(s)
}

fn part_meta_path(local: &Path) -> PathBuf {
    let mut s = local.as_os_str().to_os_string();
    s.push(".bclpart.json");
    PathBuf::from(s)
}

// ---------------------------------------------------------------------------
// 定位写入
// ---------------------------------------------------------------------------

#[cfg(unix)]
pub(crate) fn write_at(file: &std::fs::File, buf: &[u8], offset: u64) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    file.write_all_at(buf, offset)
}

#[cfg(windows)]
pub(crate) fn write_at(file: &std::fs::File, buf: &[u8], offset: u64) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    let mut written = 0usize;
    while written < buf.len() {
        let n = file.seek_write(&buf[written..], offset + written as u64)?;
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "写入返回 0 字节",
            ));
        }
        written += n;
    }
    Ok(())
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn write_at(file: &std::fs::File, buf: &[u8], offset: u64) -> std::io::Result<()> {
    use std::io::{Seek, SeekFrom, Write};
    let mut f = file;
    f.seek(SeekFrom::Start(offset))?;
    f.write_all(buf)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Downloaded,
    Skipped,
}

// ---------------------------------------------------------------------------
// 下载器
// ---------------------------------------------------------------------------

pub struct Downloader {
    pub client: HttpClient,
    pub options: DownloadOptions,
    limiter: RateLimiter,
}

impl Downloader {
    pub fn new(client: HttpClient, options: DownloadOptions) -> Self {
        let limiter = RateLimiter::new(options.speed_limit_kb);
        Downloader {
            client,
            options,
            limiter,
        }
    }

    /// 批量下载。`task` 用于上报进度与状态文本。
    pub async fn run(
        &self,
        files: Vec<FileTask>,
        task: &Task,
        cancel: &CancelToken,
    ) -> Result<DownloadStats> {
        crate::debug::debug_delay("下载开始").await;
        let started = std::time::Instant::now();

        // 去重（同一目标路径只下一次）
        let mut seen = std::collections::HashSet::new();
        let files: Vec<FileTask> = files
            .into_iter()
            .filter(|f| seen.insert(f.local.clone()))
            .collect();

        let total_bytes: u64 = files.iter().filter_map(|f| f.size).sum();
        let downloaded_bytes = Arc::new(AtomicU64::new(0));
        let done_files = Arc::new(AtomicU64::new(0));
        let skipped = Arc::new(AtomicU64::new(0));
        let file_count = files.len();

        task.set_message(format!("共 {file_count} 个文件"));

        let semaphore = Arc::new(Semaphore::new(self.options.concurrency.max(1)));
        let mut join_set = tokio::task::JoinSet::new();

        for file in files {
            cancel.check()?;
            let permit = semaphore.clone().acquire_owned().await?;
            let this = self.clone_for_chunk();
            let task_inner = task.clone();
            let cancel_inner = cancel.clone();
            let counter = downloaded_bytes.clone();
            let done_files = done_files.clone();
            let skipped_counter = skipped.clone();
            let reuse = self.reuse_candidates(&file);
            let verify = self.options.verify;
            let retry = self.options.retry;
            let threads = self.options.threads_per_file.max(1);
            let threshold = self.options.chunk_threshold;
            let failed_copy = file.clone();

            join_set.spawn(async move {
                let _permit = permit;
                let result = download_one(
                    &this,
                    &file,
                    reuse,
                    verify,
                    retry,
                    threads,
                    threshold,
                    &task_inner,
                    &cancel_inner,
                    &counter,
                )
                .await;
                if matches!(result, Ok(Outcome::Skipped)) {
                    skipped_counter.fetch_add(1, Ordering::Relaxed);
                }
                crate::stats::DOWNLOAD.add_file();
                let done = done_files.fetch_add(1, Ordering::Relaxed) + 1;
                task_inner.set_message(format!("已完成 {done}/{file_count}"));
                if total_bytes > 0 {
                    task_inner
                        .set_progress(counter.load(Ordering::Relaxed) as f64 / total_bytes as f64);
                } else {
                    task_inner.set_progress(done as f64 / file_count.max(1) as f64);
                }
                (failed_copy, result)
            });
        }

        // 收集结果
        let mut first_err: Option<anyhow::Error> = None;
        let mut failed_files: Vec<FileTask> = Vec::new();
        let mut failed = 0usize;
        let tolerate = self.options.tolerate_failures;
        while let Some(joined) = join_set.join_next().await {
            match joined {
                Ok((_, Ok(_))) => {}
                Ok((file, Err(e))) => {
                    if tolerate {
                        log::warn!("跳过失败的文件：{}", crate::error::display_error(&e));
                        failed += 1;
                    } else {
                        failed_files.push(file);
                        if first_err.is_none() {
                            first_err = Some(e);
                        }
                    }
                }
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(anyhow::Error::new(e).context("下载任务崩溃"));
                    }
                }
            }
        }

        // 失败文件单线程重试：主流程是并发 + 每文件多分片，慢网/限流下
        // 容易连接堆叠导致个别文件超时。这里把失败的文件单独、串行地
        // 再下一遍，避免一次网络抖动让整个安装失败（来自 ui-redesign 分支）。
        if !failed_files.is_empty() && first_err.is_some() {
            task.set_message(format!("重试 {} 个失败文件", failed_files.len()));
            log::warn!("{} 个文件下载失败，改用单线程重试", failed_files.len());
            let fetcher = self.clone_for_chunk();
            let mut still_failed: Option<anyhow::Error> = None;
            for file in &failed_files {
                cancel.check()?;
                let reuse = self.reuse_candidates(file);
                let result = download_one(
                    &fetcher,
                    file,
                    reuse,
                    self.options.verify,
                    self.options.retry.max(3),
                    1, // 单线程
                    u64::MAX,
                    task,
                    cancel,
                    &downloaded_bytes,
                )
                .await;
                match result {
                    Ok(Outcome::Skipped) => {
                        skipped.fetch_add(1, Ordering::Relaxed);
                    }
                    Ok(Outcome::Downloaded) => {}
                    Err(e) => {
                        log::warn!("重试仍失败：{}", crate::error::display_error(&e));
                        if still_failed.is_none() {
                            still_failed = Some(e);
                        }
                    }
                }
            }
            first_err = still_failed;
        }

        if let Some(e) = first_err {
            return Err(e);
        }
        cancel.check()?;

        let bytes = downloaded_bytes.load(Ordering::Relaxed);
        Ok(DownloadStats {
            downloaded: file_count - skipped.load(Ordering::Relaxed) as usize - failed,
            skipped: skipped.load(Ordering::Relaxed) as usize,
            failed,
            bytes,
            elapsed: started.elapsed(),
        })
    }

    /// 按相对路径在其它游戏目录里找同款文件。
    fn reuse_candidates(&self, file: &FileTask) -> Vec<PathBuf> {
        if !self.options.reuse_existing || file.sha1.is_empty() {
            return Vec::new();
        }
        if self.options.game_root.as_os_str().is_empty() {
            return Vec::new();
        }
        let Ok(rel) = file.local.strip_prefix(&self.options.game_root) else {
            return Vec::new();
        };
        self.options
            .reuse_roots
            .iter()
            .map(|root| root.join(rel))
            .filter(|p| p.is_file())
            .collect()
    }

    fn clone_for_chunk(&self) -> ChunkFetcher {
        ChunkFetcher {
            client: self.client.clone(),
            limiter: self.limiter.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// 单文件下载
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
async fn download_one(
    fetcher: &ChunkFetcher,
    file: &FileTask,
    reuse: Vec<PathBuf>,
    verify: bool,
    retry: usize,
    threads: usize,
    threshold: u64,
    task: &Task,
    cancel: &CancelToken,
    counter: &Arc<AtomicU64>,
) -> Result<Outcome> {
    cancel.check()?;

    // 1. 目标已存在且校验通过 → 跳过
    if file.local.exists()
        && (file.sha1.is_empty() || !verify || util::verify_sha1(&file.local, &file.sha1))
    {
        counter.fetch_add(file.size.unwrap_or(0), Ordering::Relaxed);
        return Ok(Outcome::Skipped);
    }

    // 2. 从其它游戏目录复用
    if !file.sha1.is_empty() {
        for source in &reuse {
            if util::verify_sha1(source, &file.sha1) {
                if let Some(parent) = file.local.parent() {
                    util::create_dir_all(parent)?;
                }
                if std::fs::copy(source, &file.local).is_ok() {
                    log::debug!(
                        "复用已有文件：{} → {}",
                        source.display(),
                        file.local.display()
                    );
                    counter.fetch_add(file.size.unwrap_or(0), Ordering::Relaxed);
                    return Ok(Outcome::Skipped);
                }
            }
        }
    }

    if let Some(parent) = file.local.parent() {
        util::create_dir_all(parent)?;
    }

    // 3. 决定分片数
    let size = match file.size {
        Some(s) => s,
        None => fetcher.probe_size(&file.urls).await.unwrap_or(0),
    };
    let threads = if size >= threshold { threads } else { 1 };

    task.set_message(format!(
        "下载 {}（{}）",
        file.local
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("文件"),
        if size > 0 {
            util::format_bytes(size)
        } else {
            "未知大小".into()
        }
    ));

    // 4. 执行下载
    if threads <= 1 {
        fetcher
            .download_single(file, size, retry, cancel, counter)
            .await
            .with_context(|| format!("下载失败：{}", file.local.display()))?;
    } else {
        // 分片失败且原因是「服务端不支持 Range」时，退化成单流再试一次。
        // 不少镜像（含 BMCLAPI 的 OptiFine 端点）会忽略 Range 直接回 200，
        // 不退化会把本来能下的文件判成失败。
        match fetcher
            .download_chunked(file, size, threads, retry, cancel, counter)
            .await
        {
            Ok(()) => {}
            Err(e) if !supports_range(&e) => {
                log::warn!("{} 不支持分片（{e}），改用单线程下载", file.local.display());
                let _ = std::fs::remove_file(part_path(&file.local));
                let _ = std::fs::remove_file(part_meta_path(&file.local));
                counter.store(0, Ordering::Relaxed);
                fetcher
                    .download_single(file, size, retry, cancel, counter)
                    .await
                    .with_context(|| format!("下载失败：{}", file.local.display()))?;
            }
            Err(e) => return Err(e).with_context(|| format!("下载失败：{}", file.local.display())),
        }
    }

    // 5. 校验
    if verify && !file.sha1.is_empty() && !util::verify_sha1(&file.local, &file.sha1) {
        let _ = std::fs::remove_file(&file.local);
        // 镜像同步滞后时会给出错内容：换下一个源重下，而不是直接让
        // 整个安装失败（来自 ui-redesign 分支）。
        if file.urls.len() > 1 {
            log::warn!("文件校验失败，换源重试：{}", file.local.display());
            let mut next = file.clone();
            next.urls = file.urls[1..].to_vec();
            return Box::pin(download_one(
                fetcher, &next, reuse, verify, retry, threads, threshold, task, cancel, counter,
            ))
            .await;
        }
        anyhow::bail!(
            "文件校验失败：{}（期望 SHA1 {}）",
            file.local.display(),
            file.sha1
        );
    }

    Ok(Outcome::Downloaded)
}

// ---------------------------------------------------------------------------
// 分片拉取器
// ---------------------------------------------------------------------------

struct ChunkFetcher {
    client: HttpClient,
    limiter: RateLimiter,
}

impl ChunkFetcher {
    async fn probe_size(&self, urls: &[String]) -> Option<u64> {
        for url in urls {
            if let Some(size) = self.client.head_size(url).await {
                return Some(size);
            }
        }
        None
    }

    /// 单流下载（支持简单续传）。
    async fn download_single(
        &self,
        file: &FileTask,
        size: u64,
        retry: usize,
        cancel: &CancelToken,
        counter: &Arc<AtomicU64>,
    ) -> Result<()> {
        let part = part_path(&file.local);
        let _ = std::fs::remove_file(part_meta_path(&file.local));

        let mut offset = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        // 分片下载失败后会留下预分配到完整长度的临时文件，长度恰好等于
        // size 时也不能当成「已下完」，否则续传会从末尾开始直接 416。
        if size > 0 && offset >= size {
            let _ = std::fs::remove_file(&part);
            offset = 0;
        }

        let mut last_err: Option<anyhow::Error> = None;
        for attempt in 0..retry {
            cancel.check()?;
            for url in &file.urls {
                cancel.check()?;
                match self
                    .stream_to_file(url, &part, offset, size, cancel, counter)
                    .await
                {
                    Ok(()) => {
                        commit_part(&part, &file.local)?;
                        return Ok(());
                    }
                    Err(e) => {
                        if crate::error::is_canceled(&e) {
                            return Err(e);
                        }
                        log::debug!("下载失败 {url}（第 {} 次）：{e}", attempt + 1);
                        offset = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
                        last_err = Some(e);
                    }
                }
            }
            let rate_limited = last_err.as_ref().map(is_rate_limited).unwrap_or(false);
            let wait_ms = if rate_limited {
                1000u64 << attempt.min(4)
            } else {
                400 * (attempt as u64 + 1)
            };
            tokio::time::sleep(std::time::Duration::from_millis(wait_ms)).await;
        }
        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("下载失败：{}", file.local.display())))
    }

    async fn stream_to_file(
        &self,
        url: &str,
        part: &Path,
        offset: u64,
        size: u64,
        cancel: &CancelToken,
        counter: &Arc<AtomicU64>,
    ) -> Result<()> {
        let mut req = self.client.inner().get(url);
        if offset > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={offset}-"));
        }
        let resp = req.send().await.context("发起请求失败")?;
        let status = resp.status();
        if !status.is_success() && status != reqwest::StatusCode::PARTIAL_CONTENT {
            anyhow::bail!("HTTP {status}：{url}");
        }

        let append = offset > 0 && status == reqwest::StatusCode::PARTIAL_CONTENT;
        let mut file = if append {
            tokio::fs::OpenOptions::new()
                .append(true)
                .open(part)
                .await?
        } else {
            tokio::fs::File::create(part).await?
        };

        let mut stream = resp.bytes_stream();
        loop {
            cancel.check()?;
            match stream.next().await {
                Some(Ok(chunk)) => {
                    self.limiter.wait(chunk.len()).await;
                    cancel.check()?;
                    file.write_all(&chunk).await?;
                    counter.fetch_add(chunk.len() as u64, Ordering::Relaxed);
                    crate::stats::DOWNLOAD.add_bytes(chunk.len() as u64);
                }
                Some(Err(e)) => return Err(anyhow::Error::new(e).context("读取数据流失败")),
                None => break,
            }
        }
        file.flush().await?;
        // 连接被提前关闭时流会正常结束，这里核对长度，避免把截断文件当成功
        if size > 0 {
            let written = file.metadata().await?.len();
            if written != size {
                anyhow::bail!("下载不完整：{url}（{written}/{size} 字节）");
            }
        }
        Ok(())
    }

    /// 分片下载（支持断点续传）。
    async fn download_chunked(
        &self,
        file: &FileTask,
        size: u64,
        threads: usize,
        retry: usize,
        cancel: &CancelToken,
        counter: &Arc<AtomicU64>,
    ) -> Result<()> {
        let part = part_path(&file.local);
        let meta_path = part_meta_path(&file.local);

        // 读取或初始化断点信息
        let mut meta = if meta_path.exists() {
            std::fs::read_to_string(&meta_path)
                .ok()
                .and_then(|t| serde_json::from_str::<PartMeta>(&t).ok())
                .filter(|m| m.size == size && m.sha1 == file.sha1)
                .unwrap_or_default()
        } else {
            PartMeta::default()
        };
        if meta.size != size {
            let _ = std::fs::remove_file(&part);
            meta = PartMeta {
                size,
                sha1: file.sha1.clone(),
                done: Vec::new(),
            };
        }

        // 预分配文件
        {
            let f = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .open(&part)
                .with_context(|| format!("创建临时文件失败：{}", part.display()))?;
            f.set_len(size)?;
        }

        // B4：动态加减线程（工作窃取）。
        // 切成 3 倍于并发数的分片放进共享队列，只启动 `threads` 个 worker；
        // 快的 worker 会多取几片，慢的与失败重试的不会拖住整体 —— 等价于
        // PCL 的 NetThread 动态加线程，但用更简单的 work-stealing 实现。
        let n_chunks = (threads as u64 * 3).clamp(3, 64);
        let chunk_size = size.div_ceil(n_chunks).max(1);
        let ranges: Vec<(usize, u64, u64)> = (0..n_chunks as usize)
            .map(|i| {
                let start = i as u64 * chunk_size;
                let end = ((i as u64 + 1) * chunk_size).min(size);
                (i, start, end)
            })
            .filter(|(_, s, e)| e > s)
            .collect();

        // 已完成的分片直接计入
        for &(i, s, e) in &ranges {
            if meta.done.contains(&i) {
                counter.fetch_add(e - s, Ordering::Relaxed);
            }
        }

        // 共享队列：还没完成的分片
        let queue: Arc<Mutex<Vec<(usize, u64, u64)>>> = Arc::new(Mutex::new(
            ranges
                .into_iter()
                .filter(|(i, _, _)| !meta.done.contains(i))
                .collect(),
        ));
        let results: Arc<Mutex<Vec<Result<usize, anyhow::Error>>>> =
            Arc::new(Mutex::new(Vec::new()));

        let mut join_set = tokio::task::JoinSet::new();
        for _ in 0..threads {
            let client = self.client.clone();
            let part = part.clone();
            let cancel = cancel.clone();
            let counter = counter.clone();
            let urls = file.urls.clone();
            let limiter = self.limiter.clone();
            let queue = queue.clone();
            let results = results.clone();
            join_set.spawn(async move {
                loop {
                    let (index, start, end) = {
                        let mut q = queue.lock().unwrap();
                        match q.pop() {
                            Some(r) => r,
                            None => break,
                        }
                    };
                    let r = fetch_range(
                        &client, retry, &urls, &part, start, end, &cancel, &counter, &limiter,
                    )
                    .await
                    .map(|_| index);
                    let failed = r.is_err();
                    results.lock().unwrap().push(r);
                    if failed {
                        break; // 某一片彻底失败就停手，交给上层重试
                    }
                }
            });
        }
        while join_set.join_next().await.is_some() {}

        let mut first_err: Option<anyhow::Error> = None;
        for r in results.lock().unwrap().drain(..) {
            match r {
                Ok(index) => {
                    meta.done.push(index);
                    if let Ok(text) = serde_json::to_string(&meta) {
                        let _ = std::fs::write(&meta_path, text);
                    }
                }
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            }
        }

        if let Some(e) = first_err {
            return Err(e);
        }

        commit_part(&part, &file.local)?;
        let _ = std::fs::remove_file(&meta_path);
        Ok(())
    }
}

/// 拉取 `[start, end)` 区间，带多源回退与重试。
#[allow(clippy::too_many_arguments)]
async fn fetch_range(
    client: &HttpClient,
    retry: usize,
    urls: &[String],
    part: &Path,
    start: u64,
    end: u64,
    cancel: &CancelToken,
    counter: &Arc<AtomicU64>,
    limiter: &RateLimiter,
) -> Result<()> {
    let mut last_err: Option<anyhow::Error> = None;
    for attempt in 0..retry {
        for url in urls {
            cancel.check()?;
            match fetch_range_once(client, url, part, start, end, cancel, counter, limiter).await {
                Ok(()) => return Ok(()),
                Err(e) => {
                    if crate::error::is_canceled(&e) {
                        return Err(e);
                    }
                    last_err = Some(e);
                }
            }
        }
        // 429/限流需要比普通网络抖动更长的退避：固定 300ms 递增
        // 在 BMCLAPI 限流时几乎必然三次全失败（实测），改为指数 1/2/4s。
        let rate_limited = last_err.as_ref().map(is_rate_limited).unwrap_or(false);
        let wait_ms = if rate_limited {
            1000u64 << attempt.min(4)
        } else {
            300 * (attempt as u64 + 1)
        };
        tokio::time::sleep(std::time::Duration::from_millis(wait_ms)).await;
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("分片下载失败")))
}

/// 错误是否为 HTTP 429 / 限流（需要更长退避）。
pub fn is_rate_limited(err: &anyhow::Error) -> bool {
    let text = format!("{err:#}").to_ascii_lowercase();
    text.contains("429")
        || text.contains("too many requests")
        || text.contains("rate limit")
        // 5xx（含 CDN 的 522/524 超时）也是「稍后重试」类，
        // 固定 300ms 递增几乎必然三次全失败
        || text.contains("http 5")
        || text.contains("522")
        || text.contains("524")
}

#[allow(clippy::too_many_arguments)]
async fn fetch_range_once(
    client: &HttpClient,
    url: &str,
    part: &Path,
    start: u64,
    end: u64,
    cancel: &CancelToken,
    counter: &Arc<AtomicU64>,
    limiter: &RateLimiter,
) -> Result<()> {
    let resp = client
        .inner()
        .get(url)
        .header(reqwest::header::RANGE, format!("bytes={start}-{}", end - 1))
        .send()
        .await
        .context("发起分片请求失败")?;

    if resp.status() != reqwest::StatusCode::PARTIAL_CONTENT {
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            anyhow::bail!("HTTP 404（文件不存在）");
        }
        anyhow::bail!("分片请求失败（HTTP {}）", resp.status());
    }

    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(part)
        .with_context(|| format!("打开临时文件失败：{}", part.display()))?;

    let mut offset = start;
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        cancel.check()?;
        let chunk = chunk.context("读取分片数据失败")?;
        limiter.wait(chunk.len()).await;
        cancel.check()?;
        write_at(&file, &chunk, offset)?;
        offset += chunk.len() as u64;
        counter.fetch_add(chunk.len() as u64, Ordering::Relaxed);
        crate::stats::DOWNLOAD.add_bytes(chunk.len() as u64);
    }
    // 分片流被提前关闭时不会报错，必须核对区间是否拉满
    if offset != end {
        anyhow::bail!("分片不完整：{url}（{}/{end}）", offset.min(end));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_paths_are_derived() {
        let p = Path::new("/tmp/a.jar");
        assert_eq!(part_path(p), PathBuf::from("/tmp/a.jar.bclpart"));
        assert_eq!(part_meta_path(p), PathBuf::from("/tmp/a.jar.bclpart.json"));
    }

    #[test]
    fn default_options_are_sane() {
        let o = DownloadOptions::default();
        assert!(o.concurrency >= 1);
        assert!(o.threads_per_file >= 1);
    }

    #[tokio::test]
    async fn rate_limiter_throttles_total_bytes() {
        // 200 KB/s 下，用 4 个并发流各读 100 KB，总额度约 2 秒（允许调度抖动）
        let limiter = RateLimiter::new(200);
        let started = std::time::Instant::now();
        let mut set = tokio::task::JoinSet::new();
        for _ in 0..4 {
            let l = limiter.clone();
            set.spawn(async move {
                for _ in 0..10 {
                    l.wait(10 * 1024).await;
                }
            });
        }
        while set.join_next().await.is_some() {}
        let elapsed = started.elapsed();
        assert!(
            elapsed >= std::time::Duration::from_millis(1200),
            "限速没有生效，耗时过短：{elapsed:?}"
        );
        assert!(
            elapsed < std::time::Duration::from_secs(12),
            "限速过度饥饿：{elapsed:?}"
        );
    }

    #[test]
    fn zero_limit_disables_throttling() {
        assert!(RateLimiter::new(0).inner.is_none());
        assert!(RateLimiter::new(100).inner.is_some());
    }

    #[test]
    fn stats_speed_is_zero_safe() {
        let s = DownloadStats::default();
        assert_eq!(s.speed(), 0.0);
    }
    #[test]
    fn range_unsupported_errors_are_classified() {
        // 服务端忽略 Range（回 200 / 416）应当退化成单流
        let e200 = anyhow::anyhow!("分片请求失败（HTTP 200 OK）");
        assert!(!supports_range(&e200));
        let e416 = anyhow::anyhow!("分片请求失败（HTTP 416 Range Not Satisfiable）");
        assert!(!supports_range(&e416));
        // 其它错误例如 500 不该退化（重试更有意义）
        let e500 = anyhow::anyhow!("分片请求失败（HTTP 500 Internal Server Error）");
        assert!(supports_range(&e500));
    }

    #[test]
    fn commit_part_overwrites_existing_target() {
        let dir = std::env::temp_dir().join(format!("bcl-commit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("a.jar");
        let part = dir.join("a.jar.part");
        // 目标已存在（损坏的旧文件），part 是新下好的内容
        std::fs::write(&target, b"corrupted").unwrap();
        std::fs::write(&part, b"fresh").unwrap();

        commit_part(&part, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"fresh");
        assert!(!part.exists(), "part 文件应被清理");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 端到端：目标文件已损坏（sha1 不符）时，下载器应当重新下载并覆盖它。
    #[tokio::test]
    async fn corrupt_target_is_redownloaded() {
        use std::io::{Read, Write};
        let body = b"fresh-content".to_vec();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_srv = stop.clone();
        let payload = body.clone();
        let server = std::thread::spawn(move || {
            while !stop_srv.load(std::sync::atomic::Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut sock, _)) => {
                        sock.set_nonblocking(false).ok();
                        let mut buf = [0u8; 1024];
                        let _ = sock.read(&mut buf);
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            payload.len()
                        );
                        let _ = sock.write_all(head.as_bytes());
                        let _ = sock.write_all(&payload);
                        let _ = sock.flush();
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        let dir = std::env::temp_dir().join(format!("bcl-redl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("a.jar");
        std::fs::write(&target, b"corrupted-bytes").unwrap();

        let client = crate::http::HttpClient::new(Default::default(), 10, 1, None).unwrap();
        let task = crate::loader::Task::new("重下");
        let cancel = crate::loader::CancelToken::new();
        let ft = FileTask::new(target.clone(), vec![format!("http://{addr}/a.jar")])
            .with_size(body.len() as u64)
            .with_sha1("ef922311c447def39e1b2c52d1ce471e6225a03d".to_string());
        let opts = DownloadOptions {
            concurrency: 1,
            verify: true,
            ..Default::default()
        };
        Downloader::new(client, opts)
            .run(vec![ft], &task, &cancel)
            .await
            .unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), body, "损坏文件应被替换");

        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = server.join();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_rate_limit_errors() {
        assert!(is_rate_limited(&anyhow::anyhow!(
            "HTTP 429 Too Many Requests"
        )));
        assert!(is_rate_limited(&anyhow::anyhow!("429")));
        assert!(is_rate_limited(&anyhow::anyhow!("rate limit exceeded")));
        assert!(is_rate_limited(&anyhow::anyhow!("HTTP 500")));
        assert!(is_rate_limited(&anyhow::anyhow!(
            "HTTP 522 <unknown status code>"
        )));
        assert!(!is_rate_limited(&anyhow::anyhow!("tls handshake eof")));
    }
}
