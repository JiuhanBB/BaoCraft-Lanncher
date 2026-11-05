//! 统一错误类型。
//!
//! PCL 里用 `ex.IsCanceled` 区分"用户取消"和"真正出错"，Rust 这边用一个
//! 零大小的标记类型 [`Canceled`] 塞进 `anyhow::Error` 里，用 [`is_canceled`] 判断。

use std::fmt;

/// 用户主动取消 / 加载器被中断时使用的标记错误。
///
/// 它不带任何上下文，只用于让上层把"取消"和"失败"区分开——和 PCL 的
/// `OperationCanceledException` 语义一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Canceled;

impl fmt::Display for Canceled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("操作已取消")
    }
}

impl std::error::Error for Canceled {}

/// 判断一个错误链里是否包含"取消"标记。
pub fn is_canceled(err: &anyhow::Error) -> bool {
    err.chain().any(|e| e.is::<Canceled>())
}

/// 若已取消则直接返回 [`Canceled`] 错误。
pub fn check_canceled(canceled: bool) -> anyhow::Result<()> {
    if canceled {
        Err(anyhow::Error::new(Canceled))
    } else {
        Ok(())
    }
}

/// 生成一个 [`Canceled`] 错误。
pub fn canceled() -> anyhow::Error {
    anyhow::Error::new(Canceled)
}

/// 把错误信息格式化成"用户可读"的样子，尽量保留最内层的原始信息。
///
/// 对应 PCL 的 `Exception.GetDisplay()`。
pub fn display_error(err: &anyhow::Error) -> String {
    let mut parts: Vec<String> = Vec::new();
    for (i, cause) in err.chain().enumerate() {
        let text = cause.to_string();
        if text.is_empty() || parts.last().map(|p| p == &text).unwrap_or(false) {
            continue;
        }
        if i == 0 {
            parts.push(text);
        } else {
            parts.push(format!(" → {text}"));
        }
    }
    if parts.is_empty() {
        "未知错误".to_string()
    } else {
        parts.join("")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_canceled() {
        let e = anyhow::Error::new(Canceled).context("下载已中断");
        assert!(is_canceled(&e));
    }

    #[test]
    fn plain_error_is_not_canceled() {
        let e = anyhow::anyhow!("boom");
        assert!(!is_canceled(&e));
    }
}
