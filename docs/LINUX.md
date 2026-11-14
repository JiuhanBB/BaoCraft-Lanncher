# PCL 为什么跑不了 Linux —— 逐条取证

> 本文是动手重写前对 PCL 源码（`Meloong-Git/PCL` @ `93ede5d`）做的跨平台阻塞项审计。
> 每一条都附了具体文件与行号，方便复核。

## 结论先行

PCL 不是"改几个路径就能上 Linux"的项目。它同时依赖 **WPF**（Windows 专属 UI 框架）、
**.NET Framework 4.8**（Windows 专属运行时）、**Win32 API**、**注册表**、
**Windows 专有原生 DLL** 五层东西。任何一层都足以让它无法在 Linux 启动。

粗略估算：要让它跑 Linux，等价于把 UI 层 + 系统交互层 + 更新器全部重写——
和"用另一门语言重写一遍"的工作量没有本质区别。这就是 BCL 选择 Rust 重写而不是打补丁的原因。

---

## 1. UI 框架：WPF（决定性阻塞）

`Plain Craft Launcher 2.vbproj` 里：

```xml
<TargetFrameworkVersion>v4.8</TargetFrameworkVersion>
<ProjectTypeGuids>{60dc8134-eba5-43b8-bcc9-bb4bc16c2548};{F184B08F-...}</ProjectTypeGuids>
```

`{60dc8134-...}` 是 WPF 项目类型 GUID。整个界面由 63 个 `.xaml` + 25 个引用
`System.Windows` 的 `.vb` 文件构成：

```
$ grep -rl "System.Windows" --include=*.vb . | wc -l
25
```

WPF 依赖 DirectX / DWM 合成，**只有 Windows 实现**。.NET Framework 4.8 也没有 Linux 版本
（Mono 不支持 WPF，.NET Core 也不带 WPF 的 Linux 实现）。

> **影响**：程序在 Linux 上连窗口都创建不出来。这一条无法绕过。

## 2. Win32 P/Invoke：17 处直接调用

| 文件:行 | 调用 | 用途 |
|---|---|---|
| `Application.xaml.vb:242` | `kernel32!SetDllDirectoryA` | 让 `libwebp64.dll` 能被找到 |
| `Controls/MyResizer.vb:129,131` | `user32!GetMonitorInfo` / `MonitorFromWindow` | 多显示器 DPI 适配 |
| `Controls/MyResizer.vb:313,314` | `user32!GetCursorPos` / `GetAsyncKeyState` | 拖拽缩放窗口 |
| `Modules/Minecraft/ModWatcher.vb:347-353` | `user32!EnumWindows` / `GetClassName` / `GetWindowText` / `SetWindowText` / `ShowWindow` / `IsWindowVisible` / `GetWindowThreadProcessId` | 找到并操作游戏窗口 |
| `Modules/ThirdParty/DragHelper.vb:60-88` | `user32` / `shell32` / `ole32` 共 8 个 | 从资源管理器拖文件进窗口 |

`ModWatcher` 那段尤其关键——PCL 靠枚举顶层窗口 + 比对进程 PID 来判断"游戏窗口是否出现"，
这是它启动流程的最后一步（`McLaunchWait`）。Linux 上要用 X11/Wayland 协议，是完全不同的一套。

## 3. 注册表：设置系统的一半在注册表里

`Pages/PageSetup/Settings.vb` 定义了三种存储源，其中 `Sources.Registry` 直接读写注册表：

```vb
' Settings.vb:265
RegistryUtils.Write($"HKEY_CURRENT_USER\Software\{RegFolder}", Key, Value)
' Settings.vb:334
GotValue = RegistryUtils.TryRead($"HKEY_CURRENT_USER\Software\{RegFolder}", Key, DefaultValue)
' Settings.vb:394 / 426
RegistryUtils.Delete(...) / RegistryUtils.Has(...)
```

192 个设置项里有 60+ 个走注册表，包括登录令牌、皮肤、窗口尺寸、启动次数等。

还有几处非设置类的注册表读取：

- `Application.xaml.vb:28` —— 读 `HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\NET Framework Setup\NDP\v4\Full` 判断 .NET 版本
- `Modules/ModMain.vb:803` —— 写 `HKEY_CURRENT_USER\Software\Microsoft\DirectX\UserGpuPreferences` 来切换独显/核显
- `Modules/ModMain.vb:898` —— 自定义事件从注册表读参数

Linux/macOS 没有注册表。这块只能整体换成配置文件。

## 4. `Microsoft.VisualBasic` 运行时：Windows 专属

VB.NET 的 `My.Computer` 命名空间是 Windows 专属实现：

```vb
' Application.xaml.vb:55,62,65
My.Computer.Info.AvailablePhysicalMemory     ' 物理内存
' FormMain.xaml.vb:400,401
My.Computer.Screen.WorkingArea.Height        ' 屏幕工作区
' ModMinecraft.vb:1596
My.Computer.Info.OSVersion                   ' 系统版本字符串
' ModBase.vb:1038,1039
My.Computer.Clipboard.SetText(Text)          ' 剪贴板
```

这些在 Linux 上要么不存在，要么行为不同（屏幕工作区、剪贴板都需要走 X11/Wayland）。

## 5. 路径处理：63 处硬编码反斜杠

```vb
' ModBase.vb:44
Public PathExe As String = Paths.Base & AppDomain.CurrentDomain.SetupInformation.ApplicationName
' Application.xaml.vb:71
DirectoryUtils.Create(Paths.Base & "PCL\Pictures\")
' Application.xaml.vb:167
FindWindow(Nothing, "Plain Craft Launcher　")   ' 全角空格结尾，Windows 标题匹配
```

全项目 `\` 硬编码出现 63 次。Linux 上 `\` 是合法文件名字符，不是分隔符——
这些路径会变成"名字里带反斜杠的单个文件"，而不是目录。

另外还有盘符假设：

```vb
' ModBase.vb:79
Public OsDrive As String = Environment.GetLogicalDrives().First(...)   ' "C:\"
```

以及大小写不敏感假设（`PathUtils.IsSame` 在 Windows 上做了 `ToLower`），
Linux 的 ext4 是大小写敏感的，同名不同大小写会是两个文件。

## 6. 更新器：MSDelta 二进制补丁

`patches/` 目录里 15 个文件，`file` 命令识别为 `PA30...` —— 这是 **MSDelta**
（Microsoft Delta Compression）补丁格式，靠 Windows 的 `ApplyDeltaB` API 应用。
`MeloongCore/Shared/General/MsDelta.cs` 就是它的 P/Invoke 封装。

Linux 上没有 MSDelta。要做增量更新得换 bsdiff / zstd-dict 之类的方案。

## 7. 原生 DLL：`libwebp64.dll`

```vb
' Application.xaml.vb:237
ExtractResources(PathPure.Value & "libwebp.dll", "libwebp64")
```

PCL 用 Imazen.WebP 这个 .NET 库解码 WebP 图片，它底下是 Windows 版 `libwebp64.dll`。
Linux 上得换成 `libwebp` 的 so，或者干脆换纯 Rust 的 `image` crate（BCL 就是这么做的）。

## 8. 字体与编码：GBK 假设

```vb
' ModBase.vb:67
Public IsGBKEncoding As Boolean = Encoding.Default.CodePage = 936
' ModLaunch.vb:1291
'非 GBK 编码下命令行参数乱码的问题（JDK-8272352）
' ModLaunch.vb:1381
McLaunchEncoding = Encoding.GetEncoding(If(EncodingName.Equals("GBK",...), "GB18030", EncodingName))
```

PCL 针对中文 Windows 的 GBK 控制台做了大量特判（启动参数编码、日志编码）。
Linux 默认 UTF-8，这套逻辑不但没用，还会引入 bug。

另外 `Application.xaml.vb:36` 还有一段修 WPF 字体加载的补丁：

```vb
Environment.SetEnvironmentVariable("windir", Environment.GetEnvironmentVariable("SystemRoot"), ...)
```

`windir` 是 Windows 专有环境变量。

## 9. 系统管理：WMI

`.vbproj` 引用了 `System.Management`（WMI 封装），用于查询硬件信息。
Linux 上对应的是 `/proc`、`/sys`、`lspci` 之类，接口完全不同。

## 10. 单例与窗口激活

```vb
' Application.xaml.vb:155
PclMutex = New Mutex(True, "PCL_SingletonMutex", MutexCreatedNew)   ' 这个能跨平台
' Application.xaml.vb:167-169
FindWindow(Nothing, "Plain Craft Launcher　")
ShowWindowToTop(WindowHwnd)
Beep()
```

Mutex 部分跨平台没问题，但"把已有窗口拉到前台 + 响铃"用的是 `user32!FindWindow` /
`ShowWindow` / `kernel32!Beep`。Linux 上要让窗口置顶得走 EWMH / wlroots 协议。

## 11. 拖拽：OLE Drag & Drop

`Modules/ThirdParty/DragHelper.vb` 用 `ole32!ReleaseStgMedium`、`shell32!DragQueryFile`
等 8 个 API 实现"从资源管理器拖文件到窗口"。Linux 上对应 XDND（X11）/ data_device（Wayland）。

## 12. 进程与退出码

```vb
' ModBase.vb:437
Public Enum ProcessReturnValues
    Success = 0 : Fail = 1 : Cancel = 2 : Exception = 3 : TaskDone = 4
End Enum
```

这套退出码本身没问题，但 `FormMain.EndProgramForce` 里还混了 `Environment.Exit` +
窗口关闭钩子，依赖 WPF 的 `Closing` 事件时序。

---

## 迁移难度评估

| 阻塞项 | 能否绕过 | 工作量 |
|---|---|---|
| WPF | ❌ 不能 | 换 UI 框架，等于重写全部界面 |
| Win32 P/Invoke | 🟡 部分 | 每处都要写平台分支 |
| 注册表 | ✅ 能 | 换成配置文件，但要迁移 60+ 个键 |
| `My.Computer` | ✅ 能 | 逐个替换成平台抽象 |
| 路径反斜杠 | ✅ 能 | 63 处改成 `PathBuf` |
| MSDelta | ❌ 不能 | 换更新方案 |
| `libwebp64.dll` | ✅ 能 | 换纯 Rust 解码库 |
| GBK 特判 | ✅ 能 | 删掉，统一 UTF-8 |
| WMI | ✅ 能 | 换 `/proc` |
| 窗口枚举 | ❌ 不能 | 换 X11/Wayland 实现 |

**"不能"的有 4 项，其中 WPF 一项就足够判死刑。**

---

## BCL 怎么解决的

| 问题 | BCL 的做法 |
|---|---|
| WPF | 换 **egui / eframe**：纯 Rust 立即模式 GUI，单二进制，Windows/Linux/macOS/Android/iOS/WASM 全覆盖 |
| .NET Framework 4.8 | 静态编译的 Rust 原生可执行文件，零运行时依赖 |
| Win32 P/Invoke | 全部删掉。窗口管理交给 winit，剪贴板用系统命令兜底，进程监视用 tokio |
| 注册表 | `Settings` 统一写 `settings.json`；`Sources.Registry` 的语义保留，但落盘改成文件 |
| `My.Computer` | `sysinfo` 思路：内存读 `/proc/meminfo`（Linux）或 API（Windows），屏幕尺寸由 winit 提供 |
| 路径反斜杠 | 全程 `PathBuf` / `Path::join`，分隔符由平台决定 |
| MSDelta | 暂不实现增量更新（见 ROADMAP） |
| `libwebp64.dll` | 用 `image` crate 解码，纯 Rust |
| GBK | 统一 UTF-8 |
| WMI | 需要时读 `/proc` 与 `/sys` |
| 窗口枚举 | 不做"找窗口"，改成监视**进程存活** + 解析日志判断启动成功 |
| 拖拽 | 用 winit 的 `DroppedFile` 事件，天然跨平台 |

对应代码位置：

- 跨平台路径：[`crates/bcl-core/src/paths.rs`](../crates/bcl-core/src/paths.rs)
- 跨平台设置：[`crates/bcl-core/src/config.rs`](../crates/bcl-core/src/config.rs)
- 跨平台 Java 探测：[`crates/bcl-core/src/java.rs`](../crates/bcl-core/src/java.rs)
- 进程监视：[`crates/bcl-core/src/launch.rs`](../crates/bcl-core/src/launch.rs)


---

## 附：BCL 的跨平台验证边界

诚实说明哪些经过真机验证、哪些只是"代码上跨平台"：

| 项 | 状态 | 证据 |
|---|---|---|
| Linux 编译 / 运行 / 下载 / 安装 / 启动 | ✅ 真机验证 | 实机启动过 1.12.2 + Java 8、1.20.1 + Java 21、1.12.2 + Forge + OptiFine、1.20.1 + Fabric 四条路径 |
| Linux natives 选择（`rules` 求值） | ✅ 真机验证 | 1.16.5 解出 `liblwjgl.so` / `libopenal.so` / `libjinput-linux.so` |
| Windows 专用 API 用法 | 🟡 仅代码审查 | `FileExt::seek_write`、`cmd /C start`、`cmd /C clip`、路径大小写归一化等有 `#[cfg(windows)]` 分支；但**整个 crate 在 `x86_64-pc-windows-gnu` 下无法 check**（见下），不能称「编译通过」 |
| Windows 完整构建 | ❌ 未验证 | `cargo check --target x86_64-pc-windows-gnu -p bcl-core` 实测失败：`cc-rs` 找不到 `x86_64-w64-mingw32-gcc`（`ring` 带 C 代码）。本机无该工具链且无 root 安装权限；需在 Windows 上构建 |
| macOS / Android / iOS | 📋 仅代码路径 | `paths.rs` / `java.rs` 有对应 `#[cfg]` 分支，未真机验证 |

> 本地交叉编译失败的原因记一下：`reqwest` 用 `rustls` → `ring`，`ring` 带 C 代码，
> 交叉到 Windows 需要 `x86_64-w64-mingw32-gcc`；本机没装且无 root 权限装不了。
> 这不是代码问题，是工具链问题。

## 新增验证边界（PCL 功能对齐 Round 19）

| 平台 | 本次验证方式 | 仍未验证 |
|---|---|---|
| Linux x86_64 | 真机运行 / 下载 / 安装 / 启动 / 截图 / 全部单测 | — |
| Windows x86_64 | 仅审查 `#[cfg(windows)]` 代码分支；`cargo check --target x86_64-pc-windows-gnu -p bcl-core` 实测失败（缺 mingw gcc） | 完整构建、真机运行 |
| macOS aarch64 / x86_64 | 未编译（无 Apple 工具链） | 全部：编译、真机、`.app` 打包、签名、Retina |
| Android aarch64 | 未编译（本机无 NDK） | 编译、UI 后端、JRE 分发、真机 |
| iOS | 未编译（App Store 政策 + JIT 限制） | 全部 |

本地环境没有 Android NDK（缺 `aarch64-linux-android-clang`），也没有 Apple 工具链，
因此 macOS / Android 的编译与运行**均未验证**；本项目不使用 GitHub Actions 做 CI。
