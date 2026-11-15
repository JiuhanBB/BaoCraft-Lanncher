# UI 改版分支的跨平台改造

> 基于 `origin/ui-redesign`（协作者 `MYwl-yyds` 的 UI 改版），分支
> `ui-cross-platform`。**不合并进 `main`**：`main` 走另一条功能验证线，
> 且按项目约定不使用 GitHub Actions；本分支保留协作者自带的 CI。

## 原分支的跨平台状态

| 能力 | Windows | Linux/X11+Wayland | macOS |
|---|---|---|---|
| 自绘圆角窗口 + 三端一致的阴影 | ✅ DWM 矩形阴影关闭 + 自绘 | ✅ 透明边距 + egui 自绘 | ✅ 系统阴影跟随透明度 |
| 无边框窗口拖动 / 边缘缩放 | ✅ `WM_NCHITTEST` 交回 DefWindowProc | ✅ `ViewportCommand::BeginResize`（X11 `_NET_WM_MOVERESIZE` / Wayland `xdg_toplevel.resize`） | ✅ `macos_edge_resize` 自算（winit 的 `drag_resize_window` 返回 NotSupported） |
| 焦点重报（输入框光标） | ✅ `WM_NCACTIVATE` + `WM_SETFOCUS` | 平台无关 | 平台无关 |
| **文件选择框（导入皮肤 PNG）** | ✅ `comdlg32::GetOpenFileNameW` | ❌ **原来直接返回 `None`** | ❌ **原来直接返回 `None`** |

## 本次改造

### 1. `filedialog.rs` 三端可用（核心缺口）

- Windows：完整保留协作者原来的 `GetOpenFileNameW` FFI 实现
- macOS：`osascript -e 'choose file of type {"png"}'`，解析 POSIX path
- Linux/BSD：按优先级探测 `zenity` → `kdialog` → `yad`，用 `std::process::Command` 调系统工具，**零新增依赖**
- `which()` 在 Unix 上检查可执行位（`mode & 0o111`），不会误选不可执行文件
- `parse_picked_path()` 纯函数：去换行/引号、只接受 `.png`、取消时返回 `None`
- 新增 `pick_png_available()`；`App::pick_local_skin` 在精简系统没有对话框时提示
  「请把皮肤 PNG 直接拖进窗口」，不再出现点了没反应的静默失败
- 4 个单测（Linux 输出解析、macOS 路径、which、本机 zenity 探测）

### 2. 清零编译告警（原分支 `clippy -D warnings` 不过）

| 位置 | 问题 | 处理 |
|---|---|---|
| `bcl-core/src/util.rs:321` | `unused_mut`（只在 `#[cfg(windows)]` 分支需要） | `#[allow(unused_mut)]` + 注释说明 |
| `bcl-ui/src/app.rs:3585` | `egui::Ui::id()` 在 0.37 已弃用 | 改 `scope_id()` |
| `bcl-ui/src/pages/instance.rs:731` | `format!("{e}")` | `e.to_string()` |
| `bcl-ui/src/widgets.rs:350` | `too_many_arguments` | `#[allow]`（绘制函数参数语义清晰） |

### 3. 依赖与 CI

- `raw-window-handle` 改为 `[target.'cfg(windows)'.dependencies]`，Linux/macOS 不再直接依赖
- `.github/workflows/build.yml` 的 `test` 作业由单 ubuntu 改为
  `[ubuntu-latest, windows-latest, macos-latest]` 矩阵；原有
  Windows/macOS 三端构建、macOS 双架构、Android core 编译保持不动

## 验证记录（2026-11-15，Linux 实机）

```
cargo fmt --all -- --check                              OK
cargo clippy --all-targets -- -D warnings                干净
cargo test --workspace                                  194 passed / 0 failed
cargo check --target x86_64-pc-windows-gnu -p bcl-ui     Finished（FFI 声明合法）
cargo build --release --workspace                        Finished
./target/release/bcl                                     实机运行 8s 无 panic，中文字体正常加载
```

`x86_64-pc-windows-gnu` 的 `cargo check` 不做链接，因此不要求 mingw gcc；
完整 Windows 链接与 macOS/Android 真机构建仍由 CI 矩阵覆盖，本机无对应
工具链（macOS target 未安装；Android 因 `ring` 的 C 代码缺 NDK 而失败）。
