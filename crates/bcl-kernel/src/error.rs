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

/// 能力在当前平台/构建中尚未实现。
///
/// 和 [`Canceled`] 一样是零大小语义标记（此处携带静态描述字段），让上层 UI 能把
/// “这里故意没做”与“真的失败了”区分开。`capability` / `platform` / `reason`
/// 全部是静态字符串，便于断言与展示；不要在 reason 中拼接动态文本。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unsupported {
    pub capability: &'static str,
    pub platform: &'static str,
    pub reason: &'static str,
}

impl Unsupported {
    #[must_use]
    pub const fn new(
        capability: &'static str,
        platform: &'static str,
        reason: &'static str,
    ) -> Self {
        Self {
            capability,
            platform,
            reason,
        }
    }
}

impl fmt::Display for Unsupported {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: 该平台暂不支持 {}（{}）",
            self.platform, self.capability, self.reason
        )
    }
}

impl std::error::Error for Unsupported {}

/// 平台能力调用结果。
pub type PlatformResult<T> = Result<T, Unsupported>;

/// 判断一个错误链里是否包含“能力未实现”的标记。
pub fn is_unsupported(err: &anyhow::Error) -> bool {
    err.chain().any(|e| e.is::<Unsupported>())
}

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

    #[test]
    fn unsupported_is_a_typed_error() {
        let e = Unsupported::new("java_discovery", "android", "no JVM");
        assert_eq!(e.capability, "java_discovery");
        assert_eq!(e.platform, "android");
        assert_eq!(e.reason, "no JVM");
        assert!(e.to_string().contains("android"));
        assert!(is_unsupported(&anyhow::Error::new(e)));
        assert!(!is_unsupported(&anyhow::anyhow!("boom")));
    }
}
