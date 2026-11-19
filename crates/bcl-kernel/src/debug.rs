//! 调试辅助 —— 对应 PCL `SystemDebugMode` / `SystemDebugDelay`。
//!
//! PCL 在 7 个加载/网络/启动阶段用 `Thread.Sleep(RandomInteger(100, 2000))`
//! 模拟慢环境，用来复现"只有加载慢时才出现"的时序 bug。BCL 保留同样的
//! 能力，但收敛到一个函数，避免散落各处。

use std::time::Duration;

/// 是否启用模拟延迟。
fn enabled() -> bool {
    let Ok(s) = crate::config::Settings::load(&crate::paths::PATHS.appdata) else {
        return false;
    };
    // PCL 里 SystemDebugMode 是总开关；SystemDebugDelay 控制加载阶段延迟
    s.get_bool("SystemDebugMode") && s.get_bool("SystemDebugDelay")
}

/// 伪随机 100~2000ms（调试用途，不需要引入随机依赖）。
fn delay_ms() -> u64 {
    let seed = crate::util::now_ms() as u64;
    let tid = std::thread::current().id();
    let mix = format!("{tid:?}").len() as u64;
    100 + (seed ^ (mix.wrapping_mul(2654435761))) % 1901
}

/// 在关键异步阶段插入模拟延迟。
///
/// 未开启调试开关时是零成本的（只读一次设置文件）。
pub async fn debug_delay(stage: &str) {
    if !enabled() {
        return;
    }
    let ms = delay_ms();
    log::debug!("调试延迟：{stage} +{ms}ms");
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delay_is_bounded() {
        for _ in 0..100 {
            let ms = delay_ms();
            assert!((100..=2000).contains(&ms), "延迟 {ms}ms 超出范围");
        }
    }

    #[tokio::test]
    async fn disabled_delay_returns_immediately() {
        // 未开启调试开关时（默认设置）应立即返回，不真的 sleep
        let started = std::time::Instant::now();
        debug_delay("测试").await;
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "默认不该插入延迟：{:?}",
            started.elapsed()
        );
    }
}
