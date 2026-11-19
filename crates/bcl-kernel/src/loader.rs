//! 加载器框架 —— 对应 PCL 的 `ModLoader`（`LoaderBase` / `LoaderTask` / `LoaderCombo`）。
//!
//! PCL 用 `Thread` + `Thread.Interrupt()` + `SyncLock` 手写状态机，这里换成
//! tokio 任务 + 原子状态 + 取消令牌。对外暴露的语义保持一致：
//!
//! * 有 `Waiting / Loading / Finished / Failed / Canceled` 五态；
//! * 有 0..1 的进度；
//! * 可以随时取消，取消后返回 [`Canceled`] 错误；
//! * 可以把多个任务串成一个 `TaskGroup`，按权重汇总进度。
//!
//! 这样 UI 只要订阅 [`Task::state`] 和 [`Task::progress`] 就能画出和 PCL 一样的
//! 转圈 / 进度条 / 报错。

use crate::error::{canceled, Canceled};
use anyhow::Result;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

/// 加载器状态。数值顺序与 PCL 的 `LoadState` 一致，便于直接比较大小。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LoadState {
    Waiting = 0,
    Loading = 1,
    Finished = 2,
    Failed = 3,
    Canceled = 4,
}

impl LoadState {
    pub fn is_done(self) -> bool {
        matches!(
            self,
            LoadState::Finished | LoadState::Failed | LoadState::Canceled
        )
    }
}

impl fmt::Display for LoadState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            LoadState::Waiting => "等待中",
            LoadState::Loading => "加载中",
            LoadState::Finished => "已完成",
            LoadState::Failed => "失败",
            LoadState::Canceled => "已取消",
        };
        f.write_str(s)
    }
}

// ---------------------------------------------------------------------------
// 取消令牌
// ---------------------------------------------------------------------------

/// 可克隆的取消令牌，等价于 PCL 的 `CancellationTokenSource`。
#[derive(Clone, Default)]
pub struct CancelToken {
    inner: Arc<CancelInner>,
}

#[derive(Default)]
struct CancelInner {
    flag: AtomicBool,
    notify: Notify,
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_canceled(&self) -> bool {
        self.inner.flag.load(Ordering::SeqCst)
    }

    pub fn cancel(&self) {
        if !self.inner.flag.swap(true, Ordering::SeqCst) {
            self.inner.notify.notify_waiters();
        }
    }

    /// 已取消则返回错误，否则 `Ok(())`。
    pub fn check(&self) -> Result<()> {
        if self.is_canceled() {
            Err(canceled())
        } else {
            Ok(())
        }
    }

    /// 等待直到被取消。
    pub async fn canceled(&self) {
        if self.is_canceled() {
            return;
        }
        self.inner.notify.notified().await;
    }
}

impl fmt::Debug for CancelToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CancelToken({})", self.is_canceled())
    }
}

// ---------------------------------------------------------------------------
// 进度
// ---------------------------------------------------------------------------

/// 进度句柄，可在多线程间共享。
#[derive(Clone, Default)]
pub struct Progress {
    /// 以 `f64::to_bits` 存储，避免 AtomicF64 依赖。
    value: Arc<AtomicU64>,
}

impl Progress {
    pub fn new() -> Self {
        Self::default()
    }

    /// 0.0 ~ 1.0。
    pub fn get(&self) -> f64 {
        f64::from_bits(self.value.load(Ordering::Relaxed)).clamp(0.0, 1.0)
    }

    pub fn set(&self, v: f64) {
        let v = if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.value.store(v.to_bits(), Ordering::Relaxed);
    }

    /// 按 `done / total` 设置进度；`total` 为 0 时忽略。
    pub fn set_ratio(&self, done: u64, total: u64) {
        if total > 0 {
            self.set(done as f64 / total as f64);
        }
    }

    /// 在已有进度区间 `[from, to]` 内映射子进度。
    pub fn map(&self, sub: f64, from: f64, to: f64) {
        self.set(from + sub.clamp(0.0, 1.0) * (to - from));
    }
}

// ---------------------------------------------------------------------------
// 任务
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct TaskSnapshot {
    pub id: u64,
    pub name: String,
    pub state: LoadState,
    pub progress: f64,
    pub message: String,
    pub error: Option<String>,
    pub weight: f64,
}

struct TaskInner {
    id: u64,
    name: String,
    state: Mutex<LoadState>,
    progress: Progress,
    message: Mutex<String>,
    error: Mutex<Option<String>>,
    /// 权重以 f64 位模式存储，便于在 `&self` 上修改。
    weight: AtomicU64,
    cancel: CancelToken,
    done: Notify,
    started_at: Instant,
    finished_at: Mutex<Option<Instant>>,
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// 一个可观察、可取消的异步任务。
#[derive(Clone)]
pub struct Task {
    inner: Arc<TaskInner>,
}

impl Task {
    pub fn new(name: impl Into<String>) -> Task {
        Task {
            inner: Arc::new(TaskInner {
                id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
                name: name.into(),
                state: Mutex::new(LoadState::Waiting),
                progress: Progress::new(),
                message: Mutex::new(String::new()),
                error: Mutex::new(None),
                weight: AtomicU64::new(1.0f64.to_bits()),
                cancel: CancelToken::new(),
                done: Notify::new(),
                started_at: Instant::now(),
                finished_at: Mutex::new(None),
            }),
        }
    }

    /// 设置权重（预计耗时，秒）。用于 `TaskGroup` 汇总进度。
    pub fn with_weight(self, weight: f64) -> Task {
        self.set_weight(weight);
        self
    }

    /// 修改权重，可在任务已开始后调用。
    pub fn set_weight(&self, weight: f64) {
        self.inner
            .weight
            .store(weight.max(0.001).to_bits(), Ordering::Relaxed);
    }

    pub fn id(&self) -> u64 {
        self.inner.id
    }

    pub fn name(&self) -> &str {
        &self.inner.name
    }

    pub fn weight(&self) -> f64 {
        f64::from_bits(self.inner.weight.load(Ordering::Relaxed))
    }

    pub fn state(&self) -> LoadState {
        *self.inner.state.lock().unwrap()
    }

    pub fn progress(&self) -> f64 {
        match self.state() {
            LoadState::Waiting => 0.0,
            LoadState::Loading => self.inner.progress.get(),
            _ => 1.0,
        }
    }

    pub fn message(&self) -> String {
        self.inner.message.lock().unwrap().clone()
    }

    pub fn error(&self) -> Option<String> {
        self.inner.error.lock().unwrap().clone()
    }

    pub fn cancel_token(&self) -> CancelToken {
        self.inner.cancel.clone()
    }

    pub fn is_canceled(&self) -> bool {
        self.inner.cancel.is_canceled()
    }

    pub fn elapsed(&self) -> Duration {
        let finished = *self.inner.finished_at.lock().unwrap();
        finished
            .unwrap_or_else(Instant::now)
            .saturating_duration_since(self.inner.started_at)
    }

    pub fn snapshot(&self) -> TaskSnapshot {
        TaskSnapshot {
            id: self.inner.id,
            name: self.inner.name.clone(),
            state: self.state(),
            progress: self.progress(),
            message: self.message(),
            error: self.error(),
            weight: self.weight(),
        }
    }

    /// 设置进度（0..1）。
    pub fn set_progress(&self, v: f64) {
        self.inner.progress.set(v);
    }

    /// 设置一行状态文本，例如"正在下载 3/12"。
    pub fn set_message(&self, msg: impl Into<String>) {
        *self.inner.message.lock().unwrap() = msg.into();
    }

    /// 请求取消。
    pub fn cancel(&self) {
        self.inner.cancel.cancel();
        let mut st = self.inner.state.lock().unwrap();
        if *st == LoadState::Loading || *st == LoadState::Waiting {
            *st = LoadState::Canceled;
            *self.inner.finished_at.lock().unwrap() = Some(Instant::now());
            drop(st);
            self.inner.done.notify_waiters();
        }
    }

    /// 标记开始。
    pub fn mark_loading(&self) {
        let mut st = self.inner.state.lock().unwrap();
        if *st == LoadState::Waiting {
            *st = LoadState::Loading;
        }
    }

    fn finish(&self, result: &Result<()>) {
        let mut st = self.inner.state.lock().unwrap();
        if st.is_done() {
            return; // 已被取消
        }
        match result {
            Ok(()) => *st = LoadState::Finished,
            Err(e) if e.is::<Canceled>() => *st = LoadState::Canceled,
            Err(e) => {
                *st = LoadState::Failed;
                *self.inner.error.lock().unwrap() = Some(crate::error::display_error(e));
            }
        }
        *self.inner.finished_at.lock().unwrap() = Some(Instant::now());
        drop(st);
        self.inner.done.notify_waiters();
    }

    /// 在 tokio 运行时里执行一个 future，自动维护状态机。
    ///
    /// 返回的 handle 用于等待完成。
    pub fn spawn<F>(&self, fut: F) -> tokio::task::JoinHandle<Result<()>>
    where
        F: std::future::Future<Output = Result<()>> + Send + 'static,
    {
        let task = self.clone();
        task.mark_loading();
        let token = task.cancel_token();
        tokio::spawn(async move {
            let result = tokio::select! {
                r = fut => r,
                _ = token.canceled() => Err(canceled()),
            };
            task.finish(&result);
            result
        })
    }

    /// 等待任务结束；失败则返回错误，取消则返回 [`Canceled`]。
    pub async fn join(&self) -> Result<()> {
        loop {
            let st = self.state();
            if st.is_done() {
                return match st {
                    LoadState::Finished => Ok(()),
                    LoadState::Canceled => Err(canceled()),
                    _ => Err(anyhow::anyhow!(self
                        .error()
                        .unwrap_or_else(|| "未知错误".into()))),
                };
            }
            // 用 10ms 轮询兜底，避免 Notify 丢唤醒（PCL 同样是 10ms 轮询）。
            tokio::select! {
                _ = self.inner.done.notified() => {}
                _ = tokio::time::sleep(Duration::from_millis(10)) => {}
            }
        }
    }

    /// 同步等待（会阻塞当前线程），供 UI 线程之外的场景使用。
    pub fn wait_blocking(&self) -> Result<()> {
        loop {
            let st = self.state();
            if st.is_done() {
                return match st {
                    LoadState::Finished => Ok(()),
                    LoadState::Canceled => Err(canceled()),
                    _ => Err(anyhow::anyhow!(self
                        .error()
                        .unwrap_or_else(|| "未知错误".into()))),
                };
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl fmt::Debug for Task {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Task#{}({})", self.inner.id, self.inner.name)
    }
}

// ---------------------------------------------------------------------------
// 任务组
// ---------------------------------------------------------------------------

/// 串联多个任务，按权重汇总进度 —— 对应 PCL 的 `LoaderCombo`。
pub struct TaskGroup {
    name: String,
    tasks: Vec<Task>,
}

impl TaskGroup {
    pub fn new(name: impl Into<String>, tasks: Vec<Task>) -> Self {
        TaskGroup {
            name: name.into(),
            tasks,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn tasks(&self) -> &[Task] {
        &self.tasks
    }

    pub fn progress(&self) -> f64 {
        let total: f64 = self.tasks.iter().map(|t| t.weight()).sum();
        if total <= 0.0 {
            return 0.0;
        }
        let done: f64 = self
            .tasks
            .iter()
            .map(|t| {
                t.weight()
                    * if t.state() == LoadState::Finished {
                        1.0
                    } else {
                        t.progress()
                    }
            })
            .sum();
        (done / total).clamp(0.0, 1.0)
    }

    /// 当前正在执行的任务名。
    pub fn current(&self) -> Option<&Task> {
        self.tasks.iter().find(|t| t.state() == LoadState::Loading)
    }

    pub fn cancel_all(&self) {
        for t in &self.tasks {
            t.cancel();
        }
    }

    pub fn is_finished(&self) -> bool {
        self.tasks.iter().all(|t| t.state().is_done())
    }

    pub fn failed(&self) -> Option<String> {
        self.tasks
            .iter()
            .find(|t| t.state() == LoadState::Failed)
            .and_then(|t| t.error())
    }
}

impl fmt::Debug for TaskGroup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TaskGroup({}, {} 个任务)", self.name, self.tasks.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn task_runs_to_finished() {
        let t = Task::new("测试");
        t.spawn(async {
            tokio::time::sleep(Duration::from_millis(20)).await;
            Ok(())
        });
        t.join().await.unwrap();
        assert_eq!(t.state(), LoadState::Finished);
        assert_eq!(t.progress(), 1.0);
    }

    #[tokio::test]
    async fn task_can_be_canceled() {
        let t = Task::new("测试");
        t.spawn(async {
            tokio::time::sleep(Duration::from_secs(30)).await;
            Ok(())
        });
        tokio::time::sleep(Duration::from_millis(30)).await;
        t.cancel();
        let err = t.join().await.unwrap_err();
        assert!(crate::error::is_canceled(&err));
    }

    #[tokio::test]
    async fn failure_is_recorded() {
        let t = Task::new("测试");
        t.spawn(async { Err(anyhow::anyhow!("炸了")) });
        assert!(t.join().await.is_err());
        assert_eq!(t.state(), LoadState::Failed);
        assert_eq!(t.error().unwrap(), "炸了");
    }

    #[test]
    fn group_progress_is_weighted() {
        let a = Task::new("a").with_weight(1.0);
        let b = Task::new("b").with_weight(3.0);
        a.mark_loading();
        b.mark_loading();
        a.set_progress(1.0);
        b.set_progress(0.5);
        let g = TaskGroup::new("g", vec![a, b]);
        let p = g.progress();
        // (1.0 * 1 + 3.0 * 0.5) / 4 = 0.625
        assert!((p - 0.625).abs() < 1e-6, "加权进度应约为 0.625，实际 {p}");
    }
}
