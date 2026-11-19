//! 移动端 UI 侧平台适配器（全部为规划中的桩）。
//!
//! 每个适配器是零大小类型，未实现能力返回 `bcl_kernel::Unsupported`。

use crate::{Result, Unsupported};

/// TODO(mobile): 文件选择器适配器（Android SAF / iOS 文件共享）。
#[derive(Debug, Default)]
pub struct FilePicker;

impl FilePicker {
    /// TODO(android): 打开文件选择器（modpack 导入）。尚未接入。
    pub fn pick_file(&self) -> Result<std::path::PathBuf> {
        Err(Unsupported::new(
            "file_picker",
            "mobile",
            "文件选择器尚未接入",
        ))
    }
}

/// TODO(mobile): CJK 字体适配器（系统字体在 Android 不保证，需内置字体）。
#[derive(Debug, Default)]
pub struct CjkFontProvider;

impl CjkFontProvider {
    /// TODO(mobile): 返回内置 CJK 字体路径。尚未接入。
    pub fn font_path(&self) -> Result<std::path::PathBuf> {
        Err(Unsupported::new(
            "cjk_font",
            "mobile",
            "内置 CJK 字体尚未接入",
        ))
    }
}

/// TODO(mobile): 触控输入适配器（48dp Android / 44pt iOS 目标，长按 / 滑动手势）。
#[derive(Debug, Default)]
pub struct TouchInput;

impl TouchInput {
    /// TODO(mobile): 识别手势。尚未接入；所有手势须有按钮替代（无障碍）。
    pub fn recognize_gesture(&self) -> Result<()> {
        Err(Unsupported::new(
            "touch_input",
            "mobile",
            "触控手势尚未接入",
        ))
    }
}

/// TODO(android): 生命周期适配器（resume/pause、返回键、进程死亡恢复）。
#[derive(Debug, Default)]
pub struct LifecycleAdapter;

impl LifecycleAdapter {
    /// TODO(android): 处理系统返回键。尚未接入。
    pub fn on_back_requested(&self) -> Result<()> {
        Err(Unsupported::new(
            "lifecycle",
            "mobile",
            "返回键处理尚未接入",
        ))
    }
}

/// TODO(mobile): 通知 / 后台保活适配器（前台服务、进度通知）。
#[derive(Debug, Default)]
pub struct NotificationAdapter;

impl NotificationAdapter {
    /// TODO(android): 发布进度通知。尚未接入。
    pub fn post_progress(&self, _title: &str, _percent: Option<u8>) -> Result<()> {
        Err(Unsupported::new(
            "notification",
            "mobile",
            "移动端通知尚未接入",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobile_platform_adapters_are_unsupported() {
        assert_eq!(
            FilePicker.pick_file().unwrap_err().capability,
            "file_picker"
        );
        assert_eq!(
            CjkFontProvider.font_path().unwrap_err().capability,
            "cjk_font"
        );
        assert_eq!(
            TouchInput.recognize_gesture().unwrap_err().capability,
            "touch_input"
        );
        assert_eq!(
            LifecycleAdapter.on_back_requested().unwrap_err().capability,
            "lifecycle"
        );
        assert_eq!(
            NotificationAdapter
                .post_progress("x", None)
                .unwrap_err()
                .capability,
            "notification"
        );
    }
}
