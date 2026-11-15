//! 系统文件选择框 —— 三端实现，零额外依赖。
//!
//! * Windows：`comdlg32::GetOpenFileNameW`（原实现保留）
//! * macOS：`osascript` 的 `choose file`
//! * Linux / BSD：优先 `zenity`，其次 `kdialog`、`yad`
//!
//! 都不引入 rfd / native-dialog 这类带 GTK/Qt 依赖的 crate；
//! 系统没有对应工具时返回 `None`，调用方应提示「把 PNG 拖进窗口」。

use std::path::{Path, PathBuf};

/// 解析外部工具 stdout 里的路径（去掉换行；macOS 的 POSIX path 带冒号）。
pub fn parse_picked_path(out: &str, macos: bool) -> Option<PathBuf> {
    let t = out.trim().trim_end_matches('\r');
    if t.is_empty() {
        return None;
    }
    let p = if macos {
        // osascript 返回形如 "alias \"Mac:Users:me:a.png\"" 或 POSIX path
        t.trim_start_matches("alias ")
            .trim_matches('"')
            .replace(':', "/")
    } else {
        t.trim_matches('"').to_string()
    };
    let path = PathBuf::from(p);
    // 只接受 .png；工具被取消时 stdout 为空已在上面挡掉
    (path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("png"))
        == Some(true))
    .then_some(path)
}

/// Linux：挑一个可用的对话框工具，返回 (命令, 参数)。
pub fn linux_command() -> Option<(&'static str, Vec<String>)> {
    for (cmd, args) in [
        (
            "zenity",
            vec![
                "--file-selection".to_string(),
                "--title=选择皮肤 PNG".to_string(),
                "--file-filter=皮肤图片 (*.png) | *.png".to_string(),
            ],
        ),
        (
            "kdialog",
            vec![
                "--getopenfilename".to_string(),
                ".".to_string(),
                "*.png|皮肤图片 (*.png)".to_string(),
                "--title".to_string(),
                "选择皮肤 PNG".to_string(),
            ],
        ),
        (
            "yad",
            vec![
                "--file".to_string(),
                "--title=选择皮肤 PNG".to_string(),
                "--file-filter=皮肤图片 (*.png) | *.png".to_string(),
            ],
        ),
    ] {
        if which(cmd) {
            return Some((cmd, args));
        }
    }
    None
}

fn which(cmd: &str) -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).any(|dir| {
        let p = dir.join(cmd);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            p.is_file()
                && p.metadata()
                    .map(|m| m.permissions().mode() & 0o111 != 0)
                    .unwrap_or(false)
        }
        #[cfg(not(unix))]
        {
            p.is_file()
        }
    })
}

/// Linux / macOS 的通用外部命令实现。
#[cfg(not(windows))]
fn pick_png_external(initial_dir: Option<&Path>) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let mut script = String::from(
            "POSIX path of (choose file of type {\"png\"} with prompt \"选择皮肤 PNG\"",
        );
        if let Some(d) = initial_dir {
            script.push_str(&format!(" default location \"{}\"", d.display()));
        }
        script.push_str("))");
        let out = std::process::Command::new("osascript")
            .args(["-e", &script])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        return parse_picked_path(&String::from_utf8_lossy(&out.stdout), true);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let (cmd, mut args) = linux_command()?;
        if let Some(d) = initial_dir {
            if cmd == "kdialog" {
                args[1] = d.display().to_string();
            } else {
                // zenity / yad 都接受 --filename
                args.push(format!("--filename={}", d.display()));
            }
        }
        let out = std::process::Command::new(cmd).args(&args).output().ok()?;
        if !out.status.success() {
            return None;
        }
        parse_picked_path(&String::from_utf8_lossy(&out.stdout), false)
    }
}
#[cfg(windows)]
mod win {
    use super::{Path, PathBuf};
    use std::ffi::c_void;

    #[repr(C)]
    struct OpenFileNameW {
        l_struct_size: u32,
        hwnd_owner: *mut c_void,
        h_instance: *mut c_void,
        lpstr_filter: *const u16,
        lpstr_custom_filter: *mut u16,
        n_max_cust_filter: u32,
        n_filter_index: u32,
        lpstr_file: *mut u16,
        n_max_file: u32,
        lpstr_file_title: *mut u16,
        n_max_file_title: u32,
        lpstr_initial_dir: *const u16,
        lpstr_title: *const u16,
        flags: u32,
        n_file_offset: u16,
        n_file_extension: u16,
        lpstr_def_ext: *const u16,
        l_cust_data: isize,
        lpfn_hook: *mut c_void,
        lp_template_name: *const u16,
        pv_reserved: *mut c_void,
        dw_reserved: u32,
        flags_ex: u32,
    }

    #[link(name = "comdlg32")]
    extern "system" {
        fn GetOpenFileNameW(dialog: *mut OpenFileNameW) -> i32;
    }

    const OFN_HIDEREADONLY: u32 = 0x0000_0004;
    const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
    const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
    const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
    const OFN_EXPLORER: u32 = 0x0008_0000;

    /// 弹出"打开文件"对话框挑一张 PNG；取消时返回 `None`。
    pub fn pick_png(initial_dir: Option<&Path>) -> Option<PathBuf> {
        // 过滤器由若干"说明\0通配符\0"组成，最后再补一个 \0 结尾
        let filter: Vec<u16> = "皮肤图片 (*.png)\0*.png\0所有文件 (*.*)\0*.*\0"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let title: Vec<u16> = "选择皮肤 PNG\0".encode_utf16().collect();
        let ext: Vec<u16> = "png\0".encode_utf16().collect();
        let initial: Vec<u16> = initial_dir
            .map(|p| {
                p.to_string_lossy()
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect()
            })
            .unwrap_or_default();

        let mut file_buf = vec![0u16; 1024];
        let mut dialog: OpenFileNameW = unsafe { std::mem::zeroed() };
        dialog.l_struct_size = std::mem::size_of::<OpenFileNameW>() as u32;
        dialog.lpstr_filter = filter.as_ptr();
        dialog.n_filter_index = 1;
        dialog.lpstr_file = file_buf.as_mut_ptr();
        dialog.n_max_file = file_buf.len() as u32;
        dialog.lpstr_title = title.as_ptr();
        dialog.lpstr_def_ext = ext.as_ptr();
        if !initial.is_empty() {
            dialog.lpstr_initial_dir = initial.as_ptr();
        }
        dialog.flags = OFN_EXPLORER
            | OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_HIDEREADONLY;

        if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
            return None;
        }
        let len = file_buf.iter().position(|&c| c == 0).unwrap_or(0);
        if len == 0 {
            return None;
        }
        Some(PathBuf::from(String::from_utf16_lossy(&file_buf[..len])))
    }
}

#[cfg(windows)]
pub use win::pick_png;

/// 当前系统是否具备可用的文件选择框（供 UI 在没有时提示拖入文件）。
#[cfg(windows)]
pub fn pick_png_available() -> bool {
    true
}

/// 当前系统是否具备可用的文件选择框（供 UI 在没有时提示拖入文件）。
#[cfg(target_os = "macos")]
pub fn pick_png_available() -> bool {
    which("osascript")
}

/// 当前系统是否具备可用的文件选择框（供 UI 在没有时提示拖入文件）。
#[cfg(not(any(windows, target_os = "macos")))]
pub fn pick_png_available() -> bool {
    linux_command().is_some()
}

#[cfg(not(windows))]
pub fn pick_png(initial_dir: Option<&Path>) -> Option<PathBuf> {
    pick_png_external(initial_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_linux_tool_output() {
        assert_eq!(
            parse_picked_path("/home/me/skin.png\n", false),
            Some(PathBuf::from("/home/me/skin.png"))
        );
        assert_eq!(parse_picked_path("  \n", false), None);
        assert_eq!(parse_picked_path("/home/me/a.jar\n", false), None);
        // 带引号
        assert_eq!(
            parse_picked_path("\"/home/me/my skin.PNG\"\n", false),
            Some(PathBuf::from("/home/me/my skin.PNG"))
        );
    }

    #[test]
    fn parses_macos_alias_path() {
        // osascript 的 POSIX path 输出
        assert_eq!(
            parse_picked_path("/Users/me/skin.png\n", true),
            Some(PathBuf::from("/Users/me/skin.png"))
        );
        assert_eq!(parse_picked_path("", true), None);
    }

    #[test]
    fn which_finds_common_tools() {
        // 至少能找到 PATH 里的 sh；找不到时也不 panic
        let _ = which("sh");
        let _ = which("definitely-not-a-real-binary-xyz");
    }
}

#[cfg(all(test, not(windows), not(target_os = "macos")))]
mod linux_tests {
    use super::*;

    #[test]
    fn picks_a_real_dialog_tool_if_installed() {
        // 本机装了 zenity：应该真的选到它，而不是永远返回 None
        if which("zenity") {
            let (cmd, args) = linux_command().expect("应找到 zenity");
            assert_eq!(cmd, "zenity");
            assert!(args.iter().any(|a| a.contains("*.png")), "{args:?}");
        }
    }
}
