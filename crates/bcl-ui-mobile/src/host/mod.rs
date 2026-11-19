//! Android / iOS 宿主入口（全部为规划中的桩）。

use crate::{Result, Unsupported};

/// TODO(android): Android 宿主（`android_main` / NativeActivity + eframe surface + NDK glue）。
#[derive(Debug, Default)]
pub struct AndroidHost;

impl AndroidHost {
    /// TODO(android): 启动 Android 宿主。尚未接入（需 NDK 验证）。
    pub fn start(&self) -> Result<()> {
        Err(Unsupported::new(
            "android_host",
            "android",
            "Android 宿主尚未接入",
        ))
    }
}

/// TODO(ios): iOS 宿主（UIViewController / SwiftUI 桥接，`#[no_mangle]` 入口）。
/// 仅 scaffolding；App Store 政策与 sideload 路径未决。
#[derive(Debug, Default)]
pub struct IosHost;

impl IosHost {
    /// TODO(ios): 启动 iOS 宿主。仅脚手架，尚未接入。
    pub fn start(&self) -> Result<()> {
        Err(Unsupported::new("ios_host", "ios", "iOS 宿主尚未接入"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_stubs_are_unsupported() {
        assert_eq!(AndroidHost.start().unwrap_err().platform, "android");
        assert_eq!(IosHost.start().unwrap_err().platform, "ios");
    }
}
