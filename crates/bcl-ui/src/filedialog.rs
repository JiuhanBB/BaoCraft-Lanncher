//! 系统文件选择框（Windows `GetOpenFileNameW`）。
//!
//! 只用来挑一张皮肤 PNG，为此引入 rfd / native-dialog 这类依赖不划算，
//! 直接调 comdlg32 的通用对话框即可，零额外依赖。

use std::path::{Path, PathBuf};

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

#[cfg(not(windows))]
pub fn pick_png(_initial_dir: Option<&Path>) -> Option<PathBuf> {
    None
}
