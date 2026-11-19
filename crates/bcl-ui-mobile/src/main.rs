//! BCL 移动端入口（骨架）。
//!
//! 当前只打印一条说明：移动端 UI 尚在规划中。所有能力通过空壳/桩暴露，
//! 不会 panic。

fn main() {
    // TODO(v2): 接入 Android/iOS 宿主后，这里按 target_os 分派到
    // host::AndroidHost::start() / host::IosHost::start()。当前两个宿主都返回
    // typed Unsupported，直接调用只会得到同样的“尚未接入”提示，因此先不调用。
    eprintln!("BCL 移动端 UI 为规划中的骨架（Android / iOS 尚未接入）。");
}
