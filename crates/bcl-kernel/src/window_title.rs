//! 改游戏窗口标题 —— 对应 PCL `ModWatcher.vb:102-104` 的 `SetWindowText`。
//!
//! PCL 只在 Windows 上用 `user32.dll` 实现。BCL 要跨平台：
//! * Windows：EnumWindows + GetWindowThreadProcessId + SetWindowTextW
//! * Linux/X11：xwininfo 按 `_NET_WM_PID` 找窗口，xprop 写 `_NET_WM_NAME`
//! * 其它/无工具：返回 Unsupported（不影响启动）
//!
//! 注意：**不能**把 `--title` 传给游戏（vanilla 没有这个参数，会触发
//! UnrecognizedOptionException），只能在窗口出现后从外部改。

// X11 分支才跑外部命令；Windows 走 user32，用不到它。
#[cfg(all(unix, not(target_os = "macos")))]
use std::process::Command;

/// 设置结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleResult {
    Applied,
    /// 没找到该 PID 的窗口（可能还没创建，稍后可重试）
    WindowNotFound,
    /// 当前平台/环境不支持
    Unsupported,
    Failed,
}

/// 尝试把 `pid` 对应的顶层窗口标题改成 `title`。
///
/// TODO(v2): OS 相关实现已由 `platform::WindowEnvironment` 端口包裹；旧调用点保留原实现
/// 以确保行为不变，新代码应走端口。
pub fn set_window_title(pid: u32, title: &str) -> TitleResult {
    if pid == 0 || title.trim().is_empty() {
        return TitleResult::Unsupported;
    }
    #[cfg(windows)]
    {
        set_title_windows(pid, title)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if std::env::var("DISPLAY").is_ok() || std::env::var("WAYLAND_DISPLAY").is_ok() {
            set_title_x11(pid, title)
        } else {
            TitleResult::Unsupported
        }
    }
    #[cfg(not(any(windows, all(unix, not(target_os = "macos")))))]
    {
        let _ = (pid, title);
        TitleResult::Unsupported
    }
}

/// X11：用 xwininfo 枚举窗口 id，xprop 读 `_NET_WM_PID` 匹配，
/// 再写 `_NET_WM_NAME` / `WM_NAME`。
#[cfg(all(unix, not(target_os = "macos")))]
fn set_title_x11(pid: u32, title: &str) -> TitleResult {
    let tree = match Command::new("xwininfo").args(["-root", "-tree"]).output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).to_string(),
        _ => return TitleResult::Unsupported,
    };
    let mut found = false;
    for line in tree.lines() {
        let Some(hex) = line.split_whitespace().find(|t| t.starts_with("0x")) else {
            continue;
        };
        let win = hex.trim_end_matches(',');
        let prop = match Command::new("xprop")
            .args(["-id", win, "_NET_WM_PID"])
            .output()
        {
            Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).to_string(),
            _ => continue,
        };
        // 形如 `_NET_WM_PID(CARDINAL) = 12345`
        let win_pid = prop
            .rsplit('=')
            .next()
            .unwrap_or("")
            .trim()
            .parse::<u32>()
            .ok();
        if win_pid != Some(pid) {
            continue;
        }
        found = true;
        // 同时设置 UTF-8 的 _NET_WM_NAME 与传统 WM_NAME
        for prop_name in ["_NET_WM_NAME", "WM_NAME"] {
            let _ = Command::new("xprop")
                .args(["-id", win, "-f", prop_name, "8s", "-set", prop_name, title])
                .output();
        }
    }
    if found {
        TitleResult::Applied
    } else {
        TitleResult::WindowNotFound
    }
}

/// Windows：枚举顶层窗口，按 PID 匹配后 SetWindowTextW。
#[cfg(windows)]
fn set_title_windows(pid: u32, title: &str) -> TitleResult {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = std::ffi::OsStr::new(title)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumWindows(cb: Option<unsafe extern "system" fn(isize, isize) -> i32>, p: isize)
            -> i32;
        fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
        fn SetWindowTextW(hwnd: isize, text: *const u16) -> i32;
    }

    // EnumWindows 的回调不能捕获，用静态目标 PID / 标题指针传参
    struct Ctx {
        pid: u32,
        text: *const u16,
        found: bool,
    }
    unsafe extern "system" fn cb(hwnd: isize, lp: isize) -> i32 {
        let ctx = &mut *(lp as *mut Ctx);
        let mut p: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut p);
        if p == ctx.pid {
            ctx.found = SetWindowTextW(hwnd, ctx.text) != 0 || ctx.found;
        }
        1 // 继续枚举（可能有多个窗口）
    }

    let mut ctx = Ctx {
        pid,
        text: wide.as_ptr(),
        found: false,
    };
    unsafe {
        EnumWindows(Some(cb), &mut ctx as *mut Ctx as isize);
    }
    if ctx.found {
        TitleResult::Applied
    } else {
        TitleResult::WindowNotFound
    }
}

/// 供 UI 记日志用的简短描述。
pub fn describe(r: TitleResult) -> &'static str {
    match r {
        TitleResult::Applied => "已修改游戏窗口标题",
        TitleResult::WindowNotFound => "游戏窗口尚未找到，标题将在下次检测时重试",
        TitleResult::Unsupported => "当前平台不支持修改窗口标题",
        TitleResult::Failed => "修改窗口标题失败",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_title_or_pid_is_noop() {
        assert_eq!(set_window_title(0, "x"), TitleResult::Unsupported);
        assert_eq!(set_window_title(123, "  "), TitleResult::Unsupported);
    }

    #[test]
    fn describe_covers_every_result() {
        for r in [
            TitleResult::Applied,
            TitleResult::WindowNotFound,
            TitleResult::Unsupported,
            TitleResult::Failed,
        ] {
            assert!(!describe(r).is_empty());
        }
    }
}
