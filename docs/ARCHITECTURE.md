# 架构对照：PCL → BCL

这份表是重写时的"施工图"。左边是 PCL 的原始模块，右边是 BCL 里对应的实现。

## 核心模块

| PCL | 行数 | BCL | 说明 |
|---|---|---|---|
| `Modules/Base/ModLoader.vb` | 791 | `bcl-core/src/loader.rs` | `LoaderBase` / `LoaderTask` / `LoaderCombo` → `Task` / `TaskGroup` / `CancelToken` |
| `Modules/Base/ModNet.vb` | 1933 | `bcl-core/src/http.rs` + `download.rs` | `NetFile` / `NetThread` / `NetManagerClass` / `LoaderDownload` |
| `Modules/Base/ModBase.vb` | 1216 | `bcl-core/src/util.rs` + `paths.rs` | 文件、哈希、时间、模糊搜索、进程、剪贴板 |
| `Modules/Minecraft/ModLaunch.vb` | 2221 | `bcl-core/src/launch.rs` + `auth.rs` | 参数拼装、登录链路、进程管理 |
| `Modules/Minecraft/ModMinecraft.vb` | 2153 | `bcl-core/src/meta.rs` + `instance.rs` | 版本 JSON、rules、`McInstance` |
| `Modules/Minecraft/ModDownload.vb` | 1388 | `bcl-core/src/install.rs` + `http.rs` | `DlClientFix`、源改写 |
| `Modules/Minecraft/ModJava.vb` | 584 | `bcl-core/src/java.rs` + `jre.rs` | Java 探测 + Mojang 运行时自动下载 |
| `Modules/Minecraft/ModCrash.vb` | 1122 | `bcl-core/src/crash.rs` | `CrashAnalyzer` |
| `Modules/Minecraft/ModModpack.vb` | 866 | `bcl-core/src/modpack.rs` | 整合包解析与导入编排 |
| `DlFabricList*` / `DlForgeList*` / `DlNeoForgeList*` | ~400 | `bcl-core/src/loaders.rs` | 加载器版本列表与安装 |
| `Pages/PageSetup/Settings.vb` | 479 | `bcl-core/src/config.rs` | 设置系统 |
| `Modules/Minecraft/ModWatcher.vb` | 394 | `launch.rs::GameProcess` | 进程监视（放弃窗口枚举） |
| `Pages/PageInstance/PageInstanceMod.xaml.vb` | 839 | `bcl-core/src/mods.rs` | Mod 扫描与启停 |
| `PCLCS/Java.cs` | 252 | 合并进 `java.rs` | — |
| `PCLCS/Minecraft/McVersion.cs` | 295 | 合并进 `meta.rs` | — |

## 界面模块

| PCL | BCL |
|---|---|
| `FormMain.xaml.vb` | `bcl-ui/src/app.rs`（标题栏 + 导航 + 页面栈 + 后台任务） |
| `Controls/MyButton.xaml.vb` 等 30+ 控件 | `bcl-ui/src/widgets.rs` |
| `Modules/Base/ModAnimation.vb` | 不需要（egui 自带过渡，动画交给即时模式） |
| `Modules/ModSecret.vb`（配色部分） | `bcl-ui/src/theme.rs` |
| `Pages/PageLaunch*` | `bcl-ui/src/pages/launch.rs` |
| `Pages/PageInstance*` | `bcl-ui/src/pages/instance.rs` |
| `Pages/PageDownload*` | `bcl-ui/src/pages/download.rs` |
| `Pages/PageSetup*` | `bcl-ui/src/pages/setup.rs` |
| `Pages/PageOther*` | `bcl-ui/src/pages/other.rs` |
| `Pages/PageLink*` | `bcl-ui/src/pages/link.rs` + `bcl-core/src/server.rs` |
| —— | `bcl-ui/src/pages/dashboard.rs`（PCL 没有首页仪表盘，BCL 新增） |

## 设计系统（`theme.rs` + `widgets.rs`）

参考对象是 Material You 的动态色 + iOS 的交互，但实现全部手写，不引第三方主题库。

**色板生成**：只存一个种子色，其余全部算出来 ——
sRGB ↔ linear ↔ Oklab ↔ OKLCH 手写互转，按 tone(0–100) 生成一套中性色阶
（带一点点种子色调的"染色中性"）和一套主色阶；chroma 按钟形曲线随明度变化，
峰值在 tone 45；超色域时二分降 chroma 做色域映射。6 组内置种子，可换可存。

**层级**：`surface_lowest / low / surface / high / highest` 五档 + `card`，
层级只用明度差表达，全项目 `bg_stroke = NONE`，没有一条描边。

**浮层**：`glass` 是带 alpha 的玻璃色，`glass_solid` 是它合成到不透明底色后的结果。
大面积面板（底部 sheet、顶栏、导航栏）必须用 `glass_solid` —— egui 没有背景模糊，
半透明玻璃会把下面的正文透上来，看起来像渲染错误。

**踩过的渲染坑**（都写进注释了，改代码前先看）：

* `Shape::convex_polygon` / `Shape::Path` 填圆角矩形会画出**楔形补集**，
  反转绕向又会让 tessellator 挂死不出帧 —— 圆角一律走 `painter.rect_filled(rect, CornerRadius, fill)`。
* `painter.galley(pos, galley, fallback_color)` 的 fallback 只在 galley 本身没颜色时生效，
  按钮要先算出 `(bg, fg)` 再用 `layout_no_wrap(..., fg)` 排版，否则文字全是白色。
* `ui.scope_builder(max_rect)` 会把父级光标**回退**到子内容的实际高度，
  画完固定高度的卡片必须补 `ui.advance_cursor_after_rect(rect)`，否则后面的卡片会压上来。
* 深色下 `primary` 是高亮度色，深色卡片要用 `primary_container` + `on_primary_container`。

**动效**：`MOTION_FAST=0.10s` / `MOTION_BASE=0.22s`，统一走 `ctx.animate_bool_with_time`；
悬停按钮上浮 2px，弹层淡入 + 1.02→1.0 缩放。

## 刻意没照搬的部分

| PCL | 为什么不做 |
|---|---|
| `ModSecret.vb` 的更新器 / 遥测 / 赞助等级 / 主题解锁 | 属于发行方的服务端能力，开源版本来就是空的 |
| `ModEvent.vb`（XAML 附加事件） | egui 没有 XAML，事件模型不同 |
| `ModAnimation.vb`（自研补间引擎） | egui 立即模式，动画用状态插值即可 |
| `ModValidate.vb`（校验器链） | 用 `anyhow::Context` 替代 |
| `MyBitmap.vb` / WebP 解码 | 用 `image` crate |
| 窗口枚举（`EnumWindows`） | 换成"监视进程 + 解析日志"，跨平台且更可靠 |

## 关键概念的对应关系

### 状态机

```
PCL  LoadState: Waiting(0) Loading(1) Finished(2) Failed(3) Canceled(4)
BCL  LoadState: 同上，枚举值一致（loader.rs）
```

### 进度

```
PCL  LoaderBase.Progress: Double，0..1，-1 表示未开始
BCL  Task::progress(): f64，内部用 AtomicU64 存 f64 位模式
```

### 取消

```
PCL  CancellationTokenSource + Thread.Interrupt()
BCL  CancelToken(Arc<AtomicBool> + Notify)，tokio::select! 里竞速
```

### 下载源

```
PCL  DlSourceOrder(official, mirror) → 交错序列
     DlSourceLoader → 每 100ms 检查，超时切下一个源
BCL  Sources::order() → 同样交错
     HttpClient::race_text() → 错峰启动 + 第一个成功者胜出
```

## 数据流

```
        ┌─────────────────────────────────────────┐
        │  bcl-ui (egui, 单线程)                   │
        │   App::ui() → pages::*::show()          │
        └──────────────┬──────────────────────────┘
                       │ mpsc::Sender<Msg>
        ┌──────────────▼──────────────────────────┐
        │  tokio 运行时（后台线程池）               │
        │  Task::spawn → Installer / Downloader    │
        └──────────────┬──────────────────────────┘
                       │ HTTP (reqwest + rustls)
        ┌──────────────▼──────────────────────────┐
        │  官方源 / BMCLAPI 镜像                    │
        └─────────────────────────────────────────┘
```

UI 线程从不做网络或磁盘重活；所有异步结果通过 `Msg` 回到 `App::poll_background()`。
进度通过 `Task` 的原子变量共享，UI 每帧读取——和 PCL 的 `RunInUi` + 定时器刷新是一个思路。
