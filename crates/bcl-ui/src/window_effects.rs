//! 窗口级效果：自绘阴影与系统阴影的取舍。
//!
//! 启动器用 `decorations(false)` + `transparent(true)` 自绘圆角，各平台对
//! 「无边框透明窗口」的原生处理并不一致：
//!
//! * Windows 10：DWM 会给矩形窗口投一圈**方形**阴影，圆角外侧露出的桌面
//!   却是圆的，看起来像"圆角贴在方形窗口上"；
//! * Windows 11：DWM 会按 8px 自动圆角并投跟随阴影，直接裁掉我们 24px 的角；
//! * macOS：NSWindow 的阴影跟随内容透明度，天然是圆角，保留即可；
//! * Linux（X11 / Wayland）：无边框窗口没有系统阴影。
//!
//! 因此这里统一改成"窗口四周留 [`SHADOW_MARGIN`] 透明边距 + egui 自绘阴影"，
//! Windows 上关掉 DWM 的矩形阴影和系统圆角（见 [`disable_system_shadow`]），
//! 保证三端看到的阴影形状一致。
//!
//! 边框去掉之后，系统不再提供标题栏拖动和边缘缩放：
//!
//! * Windows：子类化的窗口过程补回来 —— `WM_NCHITTEST` 按 UI 每帧发布的
//!   [`set_hit_regions`] 返回 `HTCAPTION` / `HTLEFT` 等命中码，交回
//!   `DefWindowProc` 走系统原生的移动与缩放循环（因此 Aero Snap、
//!   双击最大化、边缘缩放光标都还在）；
//! * macOS / Linux：由 `App::edge_resize_zones` 在阴影留白里铺隐形热区，
//!   拖动发 `ViewportCommand::StartDrag`、缩放发 `BeginResize`
//!   （macOS 不支持后者，改为自己改窗口位置与尺寸）。

/// 窗口四周留给自绘阴影的透明边距（逻辑像素）。
pub const SHADOW_MARGIN: f32 = 12.0;

/// 取窗口的原生句柄（Windows 上的 HWND）。其他平台返回 0。
#[cfg(windows)]
pub fn native_handle(cc: &eframe::CreationContext<'_>) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    match cc.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(win32)) => win32.hwnd.get(),
        _ => 0,
    }
}

#[cfg(not(windows))]
pub fn native_handle(_cc: &eframe::CreationContext<'_>) -> isize {
    0
}

/// 关闭 Windows 系统给窗口投的矩形阴影（以及 Win11 的自动圆角）。
///
/// * `DWMWA_NCRENDERING_POLICY = DWMNCRP_DISABLED`：不再绘制非客户区，
///   方形阴影随之消失；
/// * `DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_DONOTROUND`：Win11 上不做
///   8px 系统圆角，避免把自绘的 24px 圆角裁掉（Win10 不支持，调用失败可忽略）。
///
/// 注意不要动 `DWMWA_TRANSITIONS_FORCEDISABLED`：关掉它会让窗口在任务栏
/// 激活 / 还原时失去淡入淡出，看起来非常生硬。
///
/// 其他平台是空实现：macOS 的阴影本来就跟随内容形状，Linux 没有系统阴影。
#[cfg(windows)]
pub fn disable_system_shadow(cc: &eframe::CreationContext<'_>) {
    const DWMWA_NCRENDERING_POLICY: u32 = 2;
    const DWMNCRP_DISABLED: i32 = 1;
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWCP_DONOTROUND: i32 = 1;

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: isize,
            attribute: u32,
            value: *const core::ffi::c_void,
            size: u32,
        ) -> i32;
    }

    let hwnd = native_handle(cc);
    if hwnd == 0 {
        log::warn!("取不到原生窗口句柄，系统阴影保持原样");
        return;
    }
    let size = std::mem::size_of::<i32>() as u32;

    unsafe {
        let policy = DWMNCRP_DISABLED;
        let policy_hr = DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            &policy as *const i32 as *const core::ffi::c_void,
            size,
        );
        let corner = DWMWCP_DONOTROUND;
        let corner_hr = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const i32 as *const core::ffi::c_void,
            size,
        );
        // Win10 不认识圆角属性，返回失败是正常的
        log::info!("关闭系统阴影：NCRENDERING={policy_hr:#x} CORNER={corner_hr:#x}");
    }
    install_window_filter(hwnd);
}

#[cfg(not(windows))]
pub fn disable_system_shadow(_cc: &eframe::CreationContext<'_>) {}

/// 标题栏拖动区（物理像素，相对客户区左上角）：`[min_x, min_y, max_x, max_y]`。
///
/// 顶栏布局每帧都可能变（窗口宽度、音乐按钮显隐），所以由 UI 每帧发布，
/// `WM_NCHITTEST` 直接读这组原子值。
#[cfg(windows)]
static DRAG_RECT: [std::sync::atomic::AtomicI32; 4] = [
    std::sync::atomic::AtomicI32::new(0),
    std::sync::atomic::AtomicI32::new(0),
    std::sync::atomic::AtomicI32::new(0),
    std::sync::atomic::AtomicI32::new(0),
];

/// 窗口四边用于拖拽缩放的厚度（物理像素）。0 表示禁止缩放（最大化 / 全屏）。
#[cfg(windows)]
static RESIZE_BORDER: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// 发布原生命中区域（物理像素，相对客户区左上角）。
///
/// * `min_x/min_y/max_x/max_y`：标题栏拖动区，命中的部分返回 `HTCAPTION`；
/// * `border`：四边 / 四角的缩放热区厚度，0 表示不启用。
///
/// 其他平台是空实现：那边的拖动 / 缩放由 `App::edge_resize_zones` 用
/// egui 的 `StartDrag` / `BeginResize` 完成。
pub fn set_hit_regions(min_x: i32, min_y: i32, max_x: i32, max_y: i32, border: i32) {
    #[cfg(windows)]
    {
        use std::sync::atomic::Ordering;
        DRAG_RECT[0].store(min_x, Ordering::Relaxed);
        DRAG_RECT[1].store(min_y, Ordering::Relaxed);
        DRAG_RECT[2].store(max_x, Ordering::Relaxed);
        DRAG_RECT[3].store(max_y, Ordering::Relaxed);
        RESIZE_BORDER.store(border.max(0), Ordering::Relaxed);
    }
    #[cfg(not(windows))]
    {
        let _ = (min_x, min_y, max_x, max_y, border);
    }
}

/// 让 winit 重新上报一次「窗口已聚焦」。
///
/// 背景：egui 只在 `RawInput::focused == true` 时绘制文本插入光标，而这个
/// 标志只由 `WindowEvent::Focused(true)` 更新。winit 的激活状态由
/// `WM_NCACTIVATE` 维护（`is_active`），并且只有 `is_active && is_focused`
/// 变化时才发事件。我们的窗口过程过滤器曾把 `WM_NCACTIVATE` 直接吞掉，
/// 于是 winit 一直认为窗口未激活 —— 即使 `GetFocus()` 已经是我们自己，
/// 也不会再产生焦点事件，所有输入框就都没有光标了。
///
/// 过滤器已改为「转发但不重绘」；这里再补一次启动期的状态对齐：
/// 当系统焦点确实在本窗口（`GetFocus() == hwnd`）时，补投
/// `WM_NCACTIVATE(TRUE)` + `WM_SETFOCUS`，让 winit 重新计算一次
/// `has_active_focus` 并发出 `Focused(true)`。
///
/// 返回是否真的投递了消息（非 Windows、或焦点不在本窗口时返回 false）。
#[cfg(windows)]
pub fn ensure_focus_reported(hwnd: isize) -> bool {
    const WM_SETFOCUS: u32 = 0x0007;
    const WM_NCACTIVATE: u32 = 0x0086;

    #[link(name = "user32")]
    extern "system" {
        fn GetFocus() -> isize;
        fn PostMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> i32;
    }

    if hwnd == 0 {
        return false;
    }
    unsafe {
        if GetFocus() != hwnd {
            return false;
        }
        PostMessageW(hwnd, WM_NCACTIVATE, 1, -1);
        PostMessageW(hwnd, WM_SETFOCUS, 0, 0);
    }
    true
}

#[cfg(not(windows))]
pub fn ensure_focus_reported(_hwnd: isize) -> bool {
    false
}

/// 子类化窗口过程：掐掉经典非客户区绘制，并补回拖动 / 缩放命中测试。
///
/// 问题现场一：窗口被别的应用挡住后，点任务栏把它切回前台，会闪一下「老版
/// Windows 窗口」——方形边框 + 标题栏的样子。
///
/// 原因：winit 为了保留 Aero Snap / 拖拽缩放，窗口上仍然带着
/// `WS_CAPTION | WS_SIZEBOX`，只是靠 `WM_NCCALCSIZE` 把客户区撑满；而我们又
/// 设了 `DWMNCRP_DISABLED`，DWM 不再画非客户区。于是系统在激活窗口
/// （`WM_NCACTIVATE` 默认处理）时退回**经典 GDI** 去重绘标题栏和边框，
/// 重定向表面被擦成窗口底色，就是那一帧「老窗口」。
///
/// 问题现场二：边框全部由 egui 自绘，系统不知道哪里是标题栏、哪里是边缘，
/// 于是窗口既不能拖动也不能缩放。
///
/// 所以这里做两件事：
/// * `WM_NCACTIVATE` 返回 TRUE、`WM_NCPAINT` 返回 0、`WM_ERASEBKGND` 返回 1，
///   经典非客户区永不重绘，背景完全交给 egui；
/// * `WM_NCHITTEST` 按 [`set_hit_regions`] 发布的区域返回 `HTCAPTION`（拖动）
///   或 `HTLEFT` 等（缩放），其余消息继续走 winit 原来的窗口过程。
#[cfg(windows)]
fn install_window_filter(hwnd: isize) {
    use std::ffi::c_void;

    const WM_ERASEBKGND: u32 = 0x0014;
    const WM_NCHITTEST: u32 = 0x0084;
    const WM_NCPAINT: u32 = 0x0085;
    const WM_NCACTIVATE: u32 = 0x0086;
    /// 子类 id，窗口生命周期内唯一即可
    const SUBCLASS_ID: usize = 0x4243;

    #[link(name = "comctl32")]
    extern "system" {
        fn SetWindowSubclass(hwnd: isize, pfn: *const c_void, id: usize, ref_data: usize) -> i32;
        fn DefSubclassProc(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
    }

    unsafe extern "system" fn proc_(
        hwnd: isize,
        msg: u32,
        wparam: usize,
        lparam: isize,
        _id: usize,
        _data: usize,
    ) -> isize {
        match msg {
            WM_NCACTIVATE => {
                // 必须继续往 winit 的窗口过程转发：它靠这条消息更新
                // `is_active`，而焦点事件只有在 `is_active && is_focused`
                // 时才发出。吞掉它会让 winit 永远认为窗口未激活，
                // 进而「窗口有焦点但 egui 收不到 Focused(true)」——
                // 表现就是输入框永远不显示光标。
                //
                // lParam 传 -1 是文档约定的「不要重绘非客户区」，
                // 避免系统退回经典标题栏（这正是之前闪烁的来源）。
                DefSubclassProc(hwnd, msg, wparam, -1);
                // 返回值仍为 TRUE，表示激活状态已处理
                1
            }
            WM_NCPAINT => 0,
            WM_ERASEBKGND => 1,
            WM_NCHITTEST => hit_test(hwnd, lparam),
            _ => DefSubclassProc(hwnd, msg, wparam, lparam),
        }
    }

    if hwnd == 0 {
        return;
    }
    let ok = unsafe { SetWindowSubclass(hwnd, proc_ as *const c_void, SUBCLASS_ID, 0) };
    if ok == 0 {
        log::warn!("安装窗口过程过滤器失败");
    }
}

/// `WM_NCHITTEST` 的命中判定。
///
/// 先看四角与四边（缩放优先级最高，和原生窗口一致），再是标题栏拖动区，
/// 其余一律 `HTCLIENT`，保证 egui 能正常收到点击。
#[cfg(windows)]
fn hit_test(hwnd: isize, lparam: isize) -> isize {
    use std::sync::atomic::Ordering;

    const HTCLIENT: isize = 1;
    const HTCAPTION: isize = 2;
    const HTLEFT: isize = 10;
    const HTRIGHT: isize = 11;
    const HTTOP: isize = 12;
    const HTTOPLEFT: isize = 13;
    const HTTOPRIGHT: isize = 14;
    const HTBOTTOM: isize = 15;
    const HTBOTTOMLEFT: isize = 16;
    const HTBOTTOMRIGHT: isize = 17;

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }
    #[repr(C)]
    #[derive(Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn ScreenToClient(hwnd: isize, point: *mut Point) -> i32;
        fn GetClientRect(hwnd: isize, rect: *mut Rect) -> i32;
    }

    // lparam 的低 16 位是 x、高 16 位是 y（可能有符号）
    let mut pt = Point {
        x: ((lparam & 0xffff) as u16 as i16) as i32,
        y: (((lparam >> 16) & 0xffff) as u16 as i16) as i32,
    };
    let mut rc = Rect::default();
    if unsafe { ScreenToClient(hwnd, &mut pt) } == 0 || unsafe { GetClientRect(hwnd, &mut rc) } == 0
    {
        return HTCLIENT;
    }

    let drag = [
        DRAG_RECT[0].load(Ordering::Relaxed),
        DRAG_RECT[1].load(Ordering::Relaxed),
        DRAG_RECT[2].load(Ordering::Relaxed),
        DRAG_RECT[3].load(Ordering::Relaxed),
    ];
    let in_drag = drag[2] > drag[0]
        && drag[3] > drag[1]
        && pt.x >= drag[0]
        && pt.x < drag[2]
        && pt.y >= drag[1]
        && pt.y < drag[3];

    let border = RESIZE_BORDER.load(Ordering::Relaxed);
    if border > 0 {
        let left = pt.x < border;
        let right = pt.x >= rc.right - border;
        let top = pt.y < border;
        let bottom = pt.y >= rc.bottom - border;
        match (left, right, top, bottom) {
            (true, _, true, _) => return HTTOPLEFT,
            (_, true, true, _) => return HTTOPRIGHT,
            (true, _, _, true) => return HTBOTTOMLEFT,
            (_, true, _, true) => return HTBOTTOMRIGHT,
            (true, _, _, _) => return HTLEFT,
            (_, true, _, _) => return HTRIGHT,
            (_, _, true, _) => return HTTOP,
            (_, _, _, true) => return HTBOTTOM,
            _ => {}
        }
    }

    if in_drag {
        HTCAPTION
    } else {
        HTCLIENT
    }
}

/// 上一次设置的窗口区域，避免尺寸没变时每帧重建（`i64::MIN` 表示还没设过）。
#[cfg(windows)]
static LAST_REGION: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(i64::MIN);

/// 裁掉窗口顶部那条 1px 的原生边框。
///
/// winit 在 `WM_NCCALCSIZE` 里给「未最大化、带阴影」的无边框窗口留了
/// `top += 1`（源码注释写着 *small black 1px border on the top*），
/// Win10 会把这 1 像素画成一条灰/白线，看上去就是一层系统边框。
/// 这里用窗口区域直接把它剪掉。
///
/// `trim` 为 false（最大化 / 全屏）时恢复整窗区域——最大化时 winit 自己
/// 就用 `rcWork` 铺满了，没有那 1px。
#[cfg(windows)]
pub fn sync_frame_region(hwnd: isize, width: i32, height: i32, trim: bool) {
    use std::sync::atomic::Ordering;

    if hwnd == 0 || width <= 0 || height <= 0 {
        return;
    }
    // 只在尺寸变化时重建区域
    let key = if trim {
        ((width as i64) << 32) | (height as i64 & 0xffff_ffff)
    } else {
        -1
    };
    if LAST_REGION.load(Ordering::Relaxed) == key {
        return;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateRectRgn(x1: i32, y1: i32, x2: i32, y2: i32) -> isize;
    }
    #[link(name = "user32")]
    extern "system" {
        fn SetWindowRgn(hwnd: isize, rgn: isize, redraw: i32) -> i32;
    }

    unsafe {
        if trim {
            let rgn = CreateRectRgn(0, 1, width, height);
            if rgn == 0 {
                return;
            }
            // 成功时区域归系统所有，不能自己 DeleteObject
            SetWindowRgn(hwnd, rgn, 1);
        } else {
            // 传 0 表示恢复整窗
            SetWindowRgn(hwnd, 0, 1);
        }
    }
    LAST_REGION.store(key, Ordering::Relaxed);
}

#[cfg(not(windows))]
pub fn sync_frame_region(_hwnd: isize, _width: i32, _height: i32, _trim: bool) {}
