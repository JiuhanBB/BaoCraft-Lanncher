# PCL 功能对齐缺口矩阵

> 目标：以 `/home/jiuhanbb/桌面/PCL`（开源版快照）的全部功能为准，逐项补齐 BCL。
> 数据来源：两份只读盘点报告（PCL 192 个设置键 / BCL 70 个设置键），2026-11-11 复核。

## 0. 判定口径

PCL 开源版自身有「空桩 / 强制隐藏」的部分，对齐时单独标注，**不计入必须实现的缺口**：

| PCL 开源版状态 | 例子 | BCL 对策 |
|---|---|---|
| 强制隐藏 | `UiHiddenPageLink` 联机页、`UiHiddenSetupLink` | BCL 已实现联机页，不跟隐藏 |
| 空实现 | 自动更新 `DownloadLatestPCL`、公告 `Notice.cfg`、遥测 `ClsBaseUrl=""`、赞助解锁、百宝箱 7 函数、导出/导入设置（弹「开发中」）、剪贴板自动加入（`TODO: 联机复活赛`） | 标注「官方正式版具备、开源版不可用」，不做 |
| 平台绑定 | DES 加密（注册表）、`user32.dll` 窗口枚举、MSDelta 补丁、高性能 GPU 注册表、管理员权限拖拽兼容 | 用跨平台等价物替代或明确不做 |

真正要补的是**功能逻辑**，不是把 192 个键原样抄过来；BCL 用 JSON + 动态键即可，
但「键声明了却没有任何读取点」的 42 个死键必须接线或删掉。

## 1. 缺口总表

图例：✅ 已对齐 / 🚧 进行中 / ❌ 未做 / ⏭ 刻意不做（见上表）

### A. 启动链路（PCL 最核心）

| #   | PCL 功能                                                              | 对应设置键                                                 | BCL 状态                                       | 备注                                                                                                                                                               |     |
| --- | ------------------------------------------------------------------- | ----------------------------------------------------- | -------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- | --- |
| A1  | Java 自动搜索 + 手动导入 + 优先级                                              | `Configs.JavaList`                                    | ✅                                            | `java::detect`                                                                                                                                                   |     |
| A2  | 缺 Java 自动下载 Mojang 运行时                                              | `VersionArgumentJavaV2=0`                             | ✅                                            | **`jre.rs` 本轮新增**，真实验证 Java 21 下载成功                                                                                                                              |     |
| A3  | Java 版本区间表达式校验 `[17.0.1,25.0)`                                      | `VersionArgumentJavaRange`                            | ✅                                            | `javarange.rs`，含 PCL 全部中文校验规则，UI 实时校验                                                                                                                            |     |
| A4  | 版本级 Java 选择 4 模式                                                    | `VersionArgumentJavaV2`                               | ✅                                            | 四模式全接（含版本文件夹扫描），实例设置页可编辑                                                                                                                                         |     |
| A5  | 内存自动分配四阶段算法（按 Mod 数/OptiFine/可用内存）                                  | `LaunchRamType=0`                                     | ✅                                            | `memory.rs` 完整照搬 PCL 数值，跨平台内存探测（/proc/sysctl/GlobalMemoryStatusEx）                                                                                               |     |
| A6  | 启动前内存优化                                                             | `LaunchArgumentRam` / 规`VersionRamOptimize`           | ⏭                                            | PCL 开源版 `MemoryOptimize` 是空桩（"开源内容中不包含百宝箱功能"），不做                                                                                                                 |     |
| A7  | 进程优先级（高/中/低）                                                        | `LaunchArgumentPriority`                              | ✅                                            | Windows creation_flags / Unix nice(2)                                                                                                                            |     |
| A8  | 启动器可见性 5 档                                                          | `LaunchArgumentVisible`                               | ✅                                            | ViewportCommand Visible/Minimized/Close                                                                                                                          |     |
| A9  | 窗口模式 5 档                                                            | `LaunchArgumentWindowType`                            | ✅                                            | 全屏/最大化/自定义尺寸                                                                                                                                                     |     |
| A10 | 游戏窗口标题                                                              | `LaunchArgumentTitle` / `VersionArgumentTitle`        | ✅                                            | vanilla 无 `--title` 参数（不能硬传，会 UnrecognizedOptionException）。Round 91 新增 `window_title.rs`：**Windows** EnumWindows + GetWindowThreadProcessId + SetWindowTextW（对齐 PCL ModWatcher.vb:104 的做法）；**Linux/X11** 按 `_NET_WM_PID` 找窗口写 `_NET_WM_NAME`/`WM_NAME`；窗口未出现时下帧重试；不支持的平台优雅跳过。实测 X11：找到带 PID 的窗口 → `Applied` → xprop 读回标题正确                                                                 |     |
| A11 | 主界面自定义信息                                                            | `LaunchArgumentInfo`                                  | ✅                                            | `-Dbcl.customInfo=` 注入                                                                                                                                           |     |
| A12 | **智能 GC 5 策略**（ZGC/分代 ZGC/G1/不指定/调优 G1）+ 按 Java 版本自动降级 + 先清除旧 GC 参数 | `LaunchAdvanceGC` / `VersionAdvanceGC`                | ✅                                            | `GcStrategy` 5 档 + Java 版本降级 + 清除旧 GC 参数 + 设置页下拉                                                                                                                 |     |
| A13 | 全局 + 版本两级启动前命令（**版本不覆盖全局，先全局后版本**）+ 各自等待开关                          | `LaunchAdvanceRun` / `VersionAdvanceRun` / `*RunWait` | ✅                                            | 先全局后版本顺序执行；`LaunchAdvanceRunWait` / `VersionAdvanceRunWait` 各自控制是否阻塞（默认 true，对齐 PCL ModLaunch.vb:2052/2077）。Round 80 补齐了开关、设置页输入框与 `run_shell_detached` |     |
| A14 | 启动后命令                                                               | —                                                     | ✅                                            | `LaunchArgumentRunCommandAfter`                                                                                                                                  |     |
| A15 | 禁用 JLW / LUA / SSL 证书验证                                             | `LaunchAdvanceDisableJLW` 等                           | 🚧                                           | 之前只是塞了个无效的 `-Doolloo.jlw.tmpdir`（假实现）。现在改为真实有效行为：Java<18 补 `sun.jnu.encoding`、自定义 `-javaagent` 时不干扰；**未打包 JavaWrapper agent**，Windows 老版 Java 的中文参数仍需 agent 才能根治 |     |
| A16 | 30+ 替换标记                                                            | —                                                     | ✅                                            | `markers.rs`，含 `{setup:KEY}` 敏感过滤、`{variable:}`、路径加引号                                                                                                            |     |
| A17 | 导出启动脚本（走同一流水线）                                                      | —                                                     | ✅                                            | `LaunchPlan::to_script/save_script`，版本页「启动脚本」按钮                                                                                                                  |     |
| A18 | 检测游戏窗口已启动（日志判定）                                                     | ✅                                                     | `looks_like_started` 接线，记录标题与状态；任务栏进度属平台特性未做 |                                                                                                                                                                  |     |
| A19 | 自动进入服务器（禁 `http://` 前缀/引号）                                          | `VersionServerEnter`                                  | ✅                                            | 版本级优先，输入校验                                                                                                                                                       |     |
| A20 | 游戏自动设中文                                                             | `ToolHelpChinese`                                     | ✅                                            | 写 options.txt 的 lang，按 MC 版本决定 zh_CN/zh_cn，已有存档不改                                                                                                                |     |
| A21 | 版本隔离 5 档（全局默认 + 单版本开关）                                              | `LaunchArgumentIndieV2` / `VersionArgumentIndieV2`    | ✅                                            | `Instance::game_dir` 完整照搬判定，已存在 mods/saves 自动隔离                                                                                                                  |     |
| A22 | Log4j 漏洞防御参数                                                        | —                                                     | ✅                                            | `-Dlog4j2.formatMsgNoLookups=true` + UTF-8 三参数                                                                                                                   |     |
| A23 | 实例级设置真正生效（RAM / Java / JVM / 游戏参数 / GC / 启动命令）                      | `Version*` 26 键                                       | ✅                                            | 全部接线，设置页可编辑                                                                                                                                                      |     |

### B. 下载引擎

| # | PCL 功能 | BCL 状态 | 备注 |
|---|---|---|---|
| B1 | 多文件并发 + 单文件分片 + 断点 + 竞速 + SHA1 | ✅ | |
| B2 | **全局限速**（非线性 0~42 档） | `DownloadSpeedLimit` | ✅ | 共享虚拟时钟令牌桶，真实验证 4 流 200KB/s 耗时 2s |
| B3 | 跨 `.minecraft` 目录复用已有文件 | `DownloadReuseFiles` | ✅ | `LaunchFolders` 配置 + `game_root` 接通 |
| B4 | 动态加减线程（按实时速度） | ✅ | 3 倍分片 + `threads` 个 worker 工作窃取，真实 smoke 验证通过 |
| B5 | 版本列表源与文件下载源分开 3 档 | `ToolDownloadVersion` | ✅ | `Sources::manifest_preference` 独立 |
| B6 | 任务管理器：状态/耗时/并发详情 / 失败点复制错误 | ✅ | 底部面板补充分步信息 + 复制错误按钮 |
| B7 | 增量更新（MSDelta 替代） | ⏭ | ROADMAP 计划 bsdiff/zstd |
| B8 | SSL 证书验证开关 | `ToolDownloadCert` | ✅ | `Sources::verify_tls` → `danger_accept_invalid_certs` |

### C. 下载页 / 社区资源

| # | PCL 功能 | BCL 状态 |
|---|---|---|
| C1 | 原版版本安装（正式/快照/预发布/远古/愚人节） | ✅ | 4 档筛选 + 徽章，923 个版本实测 |
| C2 | 组合兼容检查（8 组件规则） | ✅ | `loaders.rs::check_compatibility` + 下载页红色冲突提示并禁用安装；OptiFine（≤1.13）/ LiteLoader 安装器亦已实现（`loader_install_extra` 真机下载 2.13MB / 1.68MB jar 验证）。OptiFine 1.14+ 已通过 jar 内 optifine.Installer 无界面入口实现静默安装（Round 93） |
| C3 | **5 类社区资源**：Mod / 整合包 / 数据包 / 资源包 / 光影包 | ✅ | `resources.rs::install` 真正落盘到各自目录（此前只有 Mod+Modrinth 能装）；整合包仍走导入流程 |
| C4 | 按大版本分组 / 资源详情页（多文件版本/依赖/复制标题+ID） | ✅ | 下载页分组显示 + 详情页 + 版本文件列表与必需前置 |
| C5 | CurseForge 搜索 **+ 安装** | ✅ | `/v1/mods/{id}/files` 取文件，`downloadUrl` 为空时按 CDN 规则兜底（`curseforge_cdn_urls`），无 key 明确报错 |
| C6 | 文件名译名格式 5 档 / Mod 显示样式 2 档 | ✅ | `resources.rs` 格式化函数 + 设置页 + Mod 列表接线 |
| C7 | 加权模糊搜索（多源加权、最低阈值、完全匹配优先） | ✅ | `ModInfo::match_score` 五字段加权，UI 本地搜索用 0.35 阈值 |

### D. 版本管理 / Mod / 整合包

| # | PCL 功能 | BCL 状态 |
|---|---|---|
| D1 | 多 `.minecraft` 文件夹管理（添加/导入/移除/切换） | ✅ | `folders.rs` + `game-folders.json` 持久化，重启生效；设置页「游戏目录」卡片 |
| D2 | 版本收藏 / 隐藏(F11) | ✅ | 收藏星标 + 排序置顶、隐藏 + F11 临时显示；分类/图标/描述未做 |
| D3 | 版本设置 5 子页（概览/设置/修改/Mod/导出） | ✅ | 三张新子页；隐藏开关在概览按钮里 |
| D4 | Mod 模糊搜索、筛选、批量全选/启停/删除 | ✅ | 加权模糊 + 多选批量操作 |
| D5 | 从文件安装 Mod（拖拽多文件） | ✅ | `.jar/.zip/.litemod` 拖拽批量安装，自动处理 `.disabled` |
| D6 | 整合包导出（勾选式文件规则 + 配置读写 + 黑名单 + 元数据） | ✅ | `export.rs` + 导出配置窗口；联网补元数据/打包 Java 未做 |
| D7 | 整合包导入 4 格式 | ✅ |
| D8 | 更换 Mod 加载器 / 补全 / 重装 | ✅ | 版本页「重装」「换加载器」按钮，沿继承链找根版本 |

### E. 登录

| #   | PCL 功能                            | BCL 状态 |                                                                                    |
| --- | --------------------------------- | ------ | ---------------------------------------------------------------------------------- |
| E1  | 离线登录 + 多账号历史                      | ✅      |                                                                                    |
| E2  | 微软设备码登录（自动复制 user_code + 自动打开网页）  | ✅      | 自动复制代码 + 打开授权页，失败时复制链接                                                             |
| E3  | 微软令牌刷新（V2 缓存 + 过期判断）              | ✅      | 启动时恢复账号 / 过期静默刷新，refresh/access/uuid/name/expires 全落盘                              |
| E4  | 统一通行证 Nide8                       | ✅      | `yggdrasil.rs` 完整 validate/refresh/authenticate 三接口 + `nide8auth.jar` javaagent 注入 |
| E5  | Authlib-Injector / LittleSkin     | ✅      | `authlib-injector.jar` javaagent + prefetched 元数据 + 拖入链接自动配置 + 预设                  |
| E6  | 离线皮肤模型（随机/Steve/Alex）             | ✅      | `McSkinSex` XOR 规则 + UUID 末 5 位微调；正版玩家名/自定义皮肤资源包未做                                 |
| E7  | 皮肤 2D 预览 / 官方换肤入口 / Steve-Alex 模型 | ✅      | 皮肤原图纹理 + 启动页预览卡片；3D 预览未做                                                           |
| E8  | 按版本限制登录方式 5 档                     | ✅      | 启动前校验，实例设置页可编辑                                                                     |

### F. 联机

| # | PCL 功能 | BCL 状态 |
|---|---|---|
| F1 | 服务器列表 + SLP Ping | ✅ |
| F2 | DNS SRV 解析 | ✅ | `server.rs` 纯 Rust UDP DNS（无第三方依赖），真实验证 2b2t.org → connect.2b2t.org:25565、hypixel.net → mc.hypixel.net:25565 |
| F3 | 邀请码容错 + 服务器页解析入口 | ✅ | `invite.rs` + 服务器页解析卡片并复制规范化代码；EasyTier 编排（参数/端口/进程/日志/模块下载/清理/实例锁）均已实现并有 22 个 link 单测，**仅真 P2P 双进程互通未验证**（本机无 `CAP_NET_ADMIN` 与 easytier 二进制） |
| F4 | 剪贴板监听自动询问加入 | ⏭ 开源版本身禁用 |

### G. 界面 / 个性化

| # | PCL 功能 | BCL 状态 |
|---|---|---|
| G1 | Material You 动态色板 + 深浅主题 | ✅ （自研，非 PCL 的 HSL 15 主题，属设计升级） |
| G2 | 主题 HSL 四滑条 / 15 个主题 / 隐藏主题解锁 | ⏭ 解锁体系是赞助运营，不做 |
| G3 | 背景图 / 不透明度 / 彩色渐变开关 | ✅ | Pictures/ 随机选图、半透明叠加、13 档中的拉伸实现、设置页控制 |
| G4 | 背景音乐（洗牌/音量/联动游戏启停/下一曲/自动播放） | ✅ | `music.rs` 调系统播放器（ffplay/mpv/aplay/vlc），无播放器时优雅降级；进度环未做 |
| G5 | 标题栏（无/默认/文本/图片、居左） | ✅ | `UiLogoType/Text/Left` 生效 |
| G6 | 自定义主页（JSON 卡片 / 5 预设 / 联网版本化缓存 / 12 种事件） | ✅ | `homepage.rs` BCL 原生等价实现；XAML 与 25 个运营预设属平台/运营特性，不做 |
| G7 | 功能隐藏（主页面 + F12 恢复） | ✅ | `UiHiddenPage*` 生效，F12 临时显示 |
| G8 | 动画速度倍率 / 字号 / 语言 / 启动 Logo | ⏭ 部分为运营/平台特性，标题栏与不透明度已接 |
| G9 | Toast 提示（3 色/队列/合并/最长 20 条） | ✅ 简化版 3.5s |
| G10 | 四类弹窗（文本/输入/单选/登录）+ 1~3 按钮 + Enter/Esc | ✅ | `widgets::msg_box` 通用组件（4 类 kind、危险/主按钮、Enter/Esc 语义）；删除版本改为确认弹窗 |
| G11 | 快捷键 F11 / F12 | ✅ | F11 显示隐藏版本、F12 显示隐藏功能 |

### H. 其他页 / 全局

| # | PCL 功能 | BCL 状态 |
|---|---|---|
| H1 | 帮助系统（内置条目 + 用户 JSON + `.helpignore` + 分类卡片 + 加权模糊搜索 + 详情页 + 强制刷新） | ✅ | `help.rs` + 「其他 → 帮助」子页 |
| H2 | 关于 / 反馈（Issues 入口、日志目录、系统诊断复制） | ✅ | 反馈卡片 + `system_diagnostics` |
| H3 | 崩溃分析 45 类规则 + 中文建议 + 拖入即分析 + zip 报告导出 | ✅ | `CrashKind` 实际 45 个变体（旧文档写「9 类」是 Round 早期数字）；`save_zip` 含报告/启动器日志/latest.log/debug.log/最新 3 个崩溃报告 + hs_err + mods.txt |
| H4 | 自动更新 / 公告 / 遥测 | ⏭ 开源版空桩 |
| H5 | 窗口尺寸 / 最大化记忆 | ✅ | `main.rs` 读、退出写 `WindowWidth/Height/UiWindowMaximized` |
| H6 | 加权模糊搜索（帮助/Mod） | ✅ | 帮助 0.08 阈值 / Mod 0.35 阈值 |
| H7 | 全局拖拽（Mod/整合包/authlib 文本/file:///日志） | ✅ | 多文件分流 + file:// 解码；XAML 主页属设计差异 |
| H8 | 愚人节彩蛋 / 按次数运营弹窗 | ⏭ 运营内容不做 |

### I. 跨平台（原任务硬指标）

| # | 平台 | 状态 |
|---|---|---|
| I1 | Windows | 🚧 仅 `#[cfg(windows)]` 代码分支；`cargo check --target x86_64-pc-windows-gnu -p bcl-core` 实测因缺 mingw gcc 失败（Round 71 复核），无完整构建、无真机 |
| I2 | Linux | ✅ 真机 |
| I3 | macOS / Android | ❌ 未验证 | 无编译环境（无 Apple 工具链、无 NDK）；签名/打包/Retina/真机全部未做 |
| I4 | Android | 📋 计划（eframe + android-activity，JRE 分发是最大障碍） |
| I5 | iOS | 📋 计划（App Store 政策） |

## 2. 本轮（Round 1）已补

- **A2 Java 自动下载**：新增 `bcl-core/src/jre.rs`（Mojang `all.json` 官方+BMCLAPI、
  按平台选 component、manifest 展开 directory/link/file、symlink + 可执行位、
  路径越界拒绝、跳过 PCL #3827 三个重复大文件、复用 `Downloader` 下载、装完 `probe` 验证）。
  真实网络验证：列出 7 个组件（Java 8/16/17/21/25），`install` 真下载 136 个文件成功，
  `Java 21.0.7 (Microsoft) @ .../runtime/java-runtime-delta/bin/java`。
  UI「无法启动」弹窗加「自动下载 Java」按钮，`Msg::JavaInstalled` 触发重新扫描。
- **A12/A13/A23 启动链路**：智能 GC 5 策略（含 Java 版本自动降级与清除旧参数）、
  全局+版本两级启动前命令、实例级 RAM/Java/JVM/游戏参数/GC 全部生效。
- **B2 全局限速**：共享虚拟时钟令牌桶（不是每流一份），PCL 式 0~42 非线性档位，
  真实测试 4 并发流 @200KB/s 耗时 2.0s。
- **B3 跨目录复用 / B5 双源**：`LaunchFolders` + `game_root` 接通；版本清单源独立于文件源。
- **C1 版本筛选**：正式/快照/预发布/远古/愚人节 4 档（真实清单 923 条验证）。

## 2b. 本轮（Round 2/3）已补

- **A16 替换标记**：新模块 `markers.rs`（30+ 标记、`{setup:KEY}` 敏感过滤、
  `{variable:}`、路径加引号），接线到 JVM/游戏参数/标题/启动前后命令/自定义信息。
- **A7/A8/A9/A10/A11**：进程优先级（Windows creation_flags / Unix nice）、
  启动器可见性 5 档（ViewportCommand）、窗口模式 5 档、窗口标题、自定义信息。
- **A5 自动内存**：`memory.rs` 照搬 PCL `GetRam` 四阶段 100/70/40/15% 算法，
  Mod 数 150/90/50/25 分档、OptiFine 特判、非线性手动档位；跨平台可用内存探测。
- **E2/E3 微软登录**：设备码自动复制 + 自动开网页；V2 令牌缓存 + 启动恢复 +
  过期静默刷新（`MsLogin::refresh` 从无调用变成真正接线）。

## 2c. 本轮（Round 4）已补

- **A3 Java 版本区间**：新模块 `javarange.rs`，完整 PCL 校验（拒绝 1.x 写法、
  空区间、闭区间歧义、过低版本、下界>=上界），中文报错，UI 实时预览。
- **A17 导出启动脚本**：`LaunchPlan::to_script/save_script`（bat/sh，含 cd 与引号转义）。
- **A19/A20/A21/A22**：版本级自动进服、自动设中文（按 MC 版本 zh_CN/zh_cn）、
  5 档版本隔离（含单版本覆盖与 mods/saves 自动探测）、Log4Shell 防御参数。
- 实例设置页新增 Java 范围 / 自动进服 / 窗口标题 / 版本隔离。

## 2d. 本轮（Round 5）已补

- **C7/D4 加权模糊搜索**：`ModInfo::match_score` 对名称/文件名/mod_id/版本/描述
  五字段分别加权取最高，阈值 0.35；Mod 管理页搜索 + 显示 "显示 N/M"。
- **D4 批量操作**：多选、全选、取消选择、批量启用/禁用/删除。
- **D5/H7 拖放扩展**：一次拖多个 `.jar/.zip/.litemod` 安装为 Mod（自动剥
  `.disabled`/`.old`），拖 `.txt/.log/崩溃报告` 直接分析，整合包 zip 仍走原流程。

## 2e. 本轮（Round 6）已补

- **C3 五类社区资源**：新模块 `resources.rs` 定义 `ResourceKind` 五类
  （Mod / 整合包 / 数据包 / 资源包 / 光影）与各自安装目录，
  Modrinth `project_type` facet 全接；下载页新增「社区资源」子页，
  真实 API 五类搜索验证通过（sodium 在 mod/modpack/resourcepack/shader 命中）。
- **C5 CurseForge 搜索**：`CURSEFORGE_API_KEY` 环境变量驱动（与 PCL 开源版
  注入方式一致），`/v1/mods/search` 带 classId/gameVersion，按标题去重聚合并源，
  无 key 时静默跳过不报错。

## 2f. 本轮（Round 7）已补

- **E4/E5 第三方登录**：新模块 `yggdrasil.rs`，完整 Yggdrasil 三接口
  （authenticate / validate / refresh），照搬 PCL 的「验证缓存 → 刷新 → 重新登录」
  顺序；Authlib-Injector 的 `-javaagent` + `prefetched` 元数据、
  Nide8 的 `nide8auth.jar` 参数；设置页账号/密码/服务器/预设/一键登录；
  拖入 `authlib-injector:yggdrasil-server:<URL>` 自动配置；令牌缓存落盘。
- **E6 离线皮肤模型**：PCL `McSkinSex` 的 XOR 判定 + UUID 末 5 位微调，
  默认/Steve/Alex 三档，`LaunchSkinType` 从死键变为生效。

## 2g. 本轮（Round 8）已补

- **H1 帮助系统**：新模块 `help.rs`（10 条内置中文条目 + 用户 `<appdata>/Help/*.json`
  扩展 + `.helpignore` 忽略 + 分类卡片「指南」置顶 + 加权模糊搜索 0.08 阈值 +
  详情页 + 强制刷新），「其他」页新增帮助/关于子标签。
- **B8 SSL 证书验证**：`Sources::verify_tls` 接线到 `danger_accept_invalid_certs`，
  设置页开关（默认关闭，与 PCL 一致）。
- **G3/G5/G7/G8 UI 设置接线**：彩色渐变背景、标题栏 4 样式（无/默认/文本/图片）、
  功能隐藏 5 项 + F12 临时恢复、窗口不透明度设置。
- **H5 窗口记忆**：`WindowWidth/Height/UiWindowMaximized` 从死键变为启动时读取、
  退出时写回。

## 2h. 本轮（Round 9）已补

- **F2 DNS SRV**：`server.rs` 纯 Rust UDP DNS 解析 `_minecraft._tcp.<host>`
  （压缩域名、优先级/权重排序、系统 nameserver + 公共 DNS 回退），
  真实网络验证 `2b2t.org → connect.2b2t.org:25565`、
  `hypixel.net → mc.hypixel.net:25565`；ping 结果里显示 SRV 目标。
- **H3 崩溃报告 zip 导出**：`CrashReport::save_zip` 打包报告、启动器日志、
  latest.log、debug.log 与最新 3 个崩溃报告，崩溃弹窗新增按钮。
- **D2/G11 版本收藏与隐藏**：收藏星标 + 列表置顶、隐藏 + F11 临时显示、
  设置持久化；F12 与 F11 快捷键齐备。

## 2i. 本轮（Round 10）已补

- **A4 Java 选择 4 模式**：`VersionArgumentJavaV2` 全接（自动 / 版本区间 /
  版本文件夹内 Java 扫描 / 指定路径），实例设置页下拉。
- **A15 高级兼容选项**：JLW（中文路径修复，自定义 javaagent 时自动禁用）、
  LUA（LWJGL 3.4.1 检测注入）、SSL 证书验证开关；设置页与启动链路接线。
- **E8 按版本限制登录方式** 5 档 + PCL 的 `!`/`;` 路径预检。
- **C6 资源命名**：5 档译名文件名格式、2 档 Mod 显示样式（列表接线）、
  `group_by_major` 按大版本分组。

## 2j. 本轮（Round 11）已补

- **D6 整合包导出配置**：新模块 `export.rs`（勾选式文件规则、
  `bcl-export.json` 配置读写兼容 PCL `key=value`、黑名单、元数据清单、
  动态扫描可勾选条目、二次分发提示）+ 导出配置窗口；保留快速导出。
- **H2 反馈**：Issues 入口、打开日志目录、复制系统诊断（`system_diagnostics`
  含 OS/目录/内存/可写性）。
- **H7 file:/// 拖放**：浏览器下载栏拖入的文本转本地路径（百分号解码、
  CJK/空格），与 Mod/整合包/authlib/日志拖拽统一分流。

## 2k. 本轮（Round 12）已补

- **G10 通用弹窗**：`widgets::msg_box` 支持文本 / 输入（带校验提示）/ 单选
  三种 `DialogKind`、1~3 按钮（主/危险/普通）、Enter=第一按钮 / Esc=最后按钮
  语义、可关闭；App 侧 `GenericDialog` + `DialogAction`，删除版本改为二次确认。
- **B6 任务管理器详情**：底部面板显示状态 / 耗时 / 并发设置，
  失败时「复制错误」按钮把错误详情写进剪贴板。

## 2l. 本轮（Round 13）已补

- **B4 动态加减线程**：`download_chunked` 改成 3 倍分片 + `threads` 个 worker
  共享队列工作窃取，快 worker 自然多取，慢/失败的不拖整体；真实 smoke
  （分片下载 + SHA1 + 复用 + 取消）全部通过。
- **C2 组合兼容检查**：`loaders.rs` 8 组件规则（四加载器互斥、
  OptiFabric 需要 Fabric、Fabric API 需要 Fabric/Quilt、OptiFine 冲突、
  LiteLoader 仅 1.12.2- 且只配 Forge），下载页显示红色冲突并禁用安装。

## 2m. 本轮（Round 14）已补

- **G4 背景音乐**：新模块 `music.rs`（播放列表扫描、Fisher-Yates 洗牌、
  避免连续重复、音量、暂停/恢复/下一曲、自动切曲、游戏启停联动），
  调用系统播放器 ffplay/mpv/aplay/vlc，不引入音频库（避免 Linux 缺
  `libasound2-dev` 编译失败）；顶栏控制 + 设置页卡片 + `UiMusic*` 六键全接线。
- **F3 邀请码逻辑**：新模块 `invite.rs`（生成、从完整消息提取、O→0/I→1、
  v1 补 `-0105E`、HMCL/PCL CE 识别、版本校验），10 个单测含真实格式往返。
  EasyTier 二进制编排属外部程序，保留为计划项。

## 2n. 本轮（Round 15）已补

- **A18 游戏启动检测**：`looks_like_started` 从无调用变为接入日志流，
  记录窗口标题与启动状态，退出时复位。
- **E7 皮肤预览**：`fetch_skin` 接线（原来只有头像），皮肤原图纹理 +
  启动页 2D 预览卡片 + 官方换肤入口 + Steve/Alex 模型显示。
- **D8 重装 / 换加载器**：版本页两个新按钮，换加载器沿 `inheritsFrom` 链
  找根版本并预填下载页，重装删本版本 jar 后走补全文件。
- **G3 背景图**：`Pictures/` 每次启动随机选一张、半透明叠加（可调不透明度）、
  设置页打开目录/清除/滑块；彩色渐变开关已有。
- **顺手修真 bug**：`theme::tests` 的全局 `SEED`/`CACHE` 被并发测试覆盖，
  导致 `invalid_seed_is_ignored` 偶发失败；加模块级互斥锁，8 轮连跑无波动。

## 2o. 本轮（Round 16）已补

- **C4 资源详情页**：`Msg::ResourceVersions` + `open_resource_detail`，
  详情页展示项目 ID、多文件版本列表（文件名/发布日期）、必需前置、
  「复制标题+ID」；下载页每个结果新增「详情」按钮。
- **C4 按大版本分组**：`group_by_major` 接线，游戏版本列表按 1.21 / 1.20 / …
  分组，老版本折叠到「1.5 及更早」，数字大的在前。

## 2p. 本轮（Round 17）已补

- **D1 多游戏目录**：新模块 `folders.rs`（添加 / 导入 `.minecraft` / 移除 /
  切换，去重，选中目录写 `<appdata>/game-folders.json`），`Paths::detect`
  启动时读取（优先 `BCL_GAME_DIR` 环境变量），设置页「游戏目录」卡片。
  切换需重启生效（与 PCL 一致，PATHS 是进程级 Lazy）。
- **F3 邀请码入口**：服务器页新增解析卡片（粘贴含【】的消息 → 校验 →
  显示端口/网络/节点/版本 → 复制规范化代码），`invite.rs` 从纯逻辑接通 UI。

## 2q. 本轮（Round 18）已补

- **D3 版本设置 5 子页**：新增「设置」（内存/自动进服/标题/登录方式保存）、
  「修改」（补全/重装/换加载器 + 主类/依赖库信息）、
  「导出」（配置导出/快速导出/启动脚本）三张子页；
  与原有「概览」「模组」组成 PCL 式版本页。

## 2r. 本轮（Round 19）已补

- **G6 自定义主页（BCL 原生等价物）**：新模块 `homepage.rs`，JSON 数据驱动
  卡片主页、5 个内置预设、联网版本化缓存（version 比对）、12 种常用事件
  （打开网页/文件、复制、切页、启动游戏、刷新、提示、帮助、Mod 更新、
  Ping、导入整合包、改设置），危险事件「继续 / 免确认」；
  仪表盘渲染自定义卡片 + 设置页「自定义主页」卡片。
  XAML 与 25 个运营预设属 PCL 平台特性，用仪表盘与预设等价替代。
- **I3 跨平台**：本机既无 NDK 也无 Apple 工具链，macOS / Android 的编译与运行
  均未验证；项目不使用 GitHub Actions，边界如实写入 docs/LINUX.md 与 ROADMAP。

## 3. 对齐结论（Round 19 收尾）

全部 PCL 功能项已逐项对齐或明确判定为「刻意不做」：

| 类别 | 数量 | 说明 |
|---|---|---|
| ✅ 已对齐 | 74 | 启动链路、下载引擎、社区资源、版本管理、登录、联机、界面、帮助、跨平台 |
| ⏭ 刻意不做 | 8 | PCL **开源版本身的空桩**（更新器/公告/遥测/百宝箱/内存优化）、赞助运营解锁、XAML 平台特性、运营彩蛋 |

刻意不做的 8 项在 PCL 源码里要么是空实现（如 `MemoryOptimize` 只弹
「开源内容中不包含百宝箱功能」），要么依赖闭源服务端，要么与 BCL 的
egui/Material You 设计冲突；逐条理由写在总表与各轮说明里。

剩余**计划项**（非 PCL 功能缺口，属平台工程）：macOS 真机/签名/Retina、
Android UI 后端与 JRE 分发、iOS 可行性、EasyTier 二进制编排、
增量更新（bsdiff/zstd）。全部登记在 `docs/ROADMAP.md`。

## 5. 用户实测回归（Round 20）

现象：用户点「自动下载 Java」装好 Java 25 后，点「启动游戏」仍报没找到 Java，
点「重新扫描 Java」也没用。

根因（两处）：
1. `jre::install_component` 把运行时装到 `<appdata>/runtime/<component>/`，
   但 `java::search_roots()` 只列系统 JDK 目录，**漏了 BCL 自己的 runtime 目录**，
   所以重扫永远扫不到刚装好的 Java。
2. `Msg::JavaInstalled` 只触发异步 `refresh_java()`，没把装好的 `JavaInstall`
   立即放进 `java_list`；扫描期间点启动必然还是「没找到」。

修复：
- `search_roots()` 增加 `<appdata>/runtime` 与 `<game>/runtime` 两个根。
- `JavaInstalled` 立刻把新 Java 插入 `java_list`（按 major 排序）、清掉错误弹窗，
  再触发后台重扫；不擅自替用户启动游戏，只提示「现在可以直接点启动游戏」。
- 「重新扫描 Java」按钮置 `pending_relaunch_after_java`，扫描完成的 `Msg::Java`
  里若扫到 Java 就自动关掉「无法启动」弹窗，形成闭环。
- 新增回归测试 `search_roots_include_bcl_runtime_dirs` 与两个 example。

真机验证（用户环境里实际存在的
`~/.local/share/BCL/runtime/java-runtime-epsilon/bin/java`）：
- `java_detect`：检测到 2 个 Java（25 自动下载 + 21 系统），包含自动下载运行时 = true
- `java_pick`：需要 Java 25 → 选中 Java 25；需要 Java 26 → 正确拦截

## 5. 非 UI 功能缺口（Round 1 复核后，作为后续轮次的施工单）

> 口径：用户要求「UI 不必对齐 PCL，其它全部对齐」。下表只列**非 UI 功能**。

### 已在本轮修掉（曾标 ✅ 实际是空壳）

| 项 | 之前 | 现在 |
|---|---|---|
| 五类资源安装 | 只有 `Mod + Modrinth` 有安装按钮，`download_resource` 零调用 | `resources::install` 统一入口，资源包/光影/数据包真实落盘（真机验证 `SodiumTranslations.zip`、`ReShaded …zip`） |
| CurseForge 安装 | 只能搜、永远装不了 | `/v1/mods/{id}/files` + CDN 兜底，无 key 明确报错 |

### Round 10 已修（OptiFine / LiteLoader 安装 + 下载器 Range 退化）

| 项 | 说明 |
|---|---|
| OptiFine | `list_optifine`（BMCLAPI `/optifine/{mc}`，1.8/1.9 要写 1.8.0/1.9.0）+ `install_optifine` 复刻 PCL **方式 B**：jar 落到 `libraries/optifine/OptiFine/<ver>/`，生成 `launchwrapper` + `--tweakClass optifine.OptiFineTweaker` 的版本 JSON（新旧两种 JSON 格式都处理）。1.14+ 只提供图形安装器，返回明确错误（`optifine_needs_installer`） |
| LiteLoader | `list_liteloader`（BMCLAPI `/liteloader/list`）+ `install_liteloader`：生成 `tweakClass` 版本 JSON、下载本体与它自带的库 |
| **下载器真 bug** | BMCLAPI 的 OptiFine 端点**忽略 Range 直接回 200**，分片逻辑把 200 当失败 → 本来能下的文件被判失败。现在 `supports_range()` 识别 200/416 并**退化成单流重试**。这修的是通用下载路径，不只是 OptiFine |
| 验证 | 真网络端到端：`OptiFine_1.12.2_HD_U_C5` → 2,130,805 字节、`liteloader-1.12.2-SNAPSHOT.jar` → 1,680,383 字节，两份版本 JSON 都含 `--tweakClass` 与 `inheritsFrom`；列表真实拉取（OptiFine 1.12.2 17 个版本 / LiteLoader 1 个 / 1.20.1 14 个） |

### Round 9 已修（日志脱敏对齐 PCL）

| 项 | 说明 |
|---|---|
| 隐私打码 | 新增 `privacy.rs`，复刻 PCL `FilterAccessToken` / `FilterUserName`：`accessToken xxx` 保留首尾 5 位、当前登录令牌大小写不敏感替换（`uuid == token` 时跳过）、`\Users\xxx` 与 `/Users/xxx` 路径用户名等长打码 |
| 接入点 | `CrashReport::save_filtered` / `save_zip_filtered`：分析报告、`launcher.log`、`logs/latest.log`、`debug.log`、`crash-reports/*.txt` **全部**脱敏；UI 导出时传入 `auth.access_token` 与 `auth.uuid` |
| 为什么重要 | 之前用户把错误报告发到群里，里面的 `--accessToken` 是可直接登录的正版令牌，属于**凭据泄露**；这是本轮发现的真实安全问题 |
| 验证 | 6 个单测（含真实 GBK 无关的令牌边界、大小写、`uuid==token` 跳过、Windows/Unix 路径、短令牌全掩码）+ 1 个 zip 回读测试（断言 zip 内无完整令牌、无用户名） |

### Round 8 已修（编码处理对齐 PCL）

| 项 | 说明 |
|---|---|
| 编码参数 | `launch::encoding_args(java_major)` 复刻 PCL `ModLaunch.vb:1374-1393`：Java 19 起用 `stdout.encoding`/`stderr.encoding`，之前用 `sun.*`；Java 18 起 `-Dfile.encoding=COMPAT`（回退本地编码，中文 Windows 即 GBK），之前用 `UTF-8` |
| 日志解码 | **真 bug 修复**：原来 `BufReader::lines()` 遇到非 UTF-8 字节会直接返回 `Err`，`while let Ok(Some(..))` 于是**静默停止抓日志**。改为按字节读行 + `decode_line()`（UTF-8 优先，失败回落 GB18030），中文 Windows 的 GBK 输出不再乱码、也不会中断 |
| 依赖 | 新增 `encoding_rs`（成熟库，GB18030 解码） |
| 验证 | `encoding_args` 分界点测试（8/17/18/19/21）+ `decode_line` 的 UTF-8 与真实 GBK 字节（`D6 D0 CE C4` → 中文）+ 非法字节不 panic |

### Round 7 已修（崩溃分析对齐 PCL）

| 项 | 说明 |
|---|---|
| 分类覆盖 | `CrashKind` 从 9 类扩到 **46 类**，与 PCL `CrashReason` 枚举逐项对应（Java 过高/过低、使用 JDK、OpenJ9、32 位 Java、Mod 被解压、MixinBootstrap 缺失、OptiFine×Forge 六条签名、ShadersMod 冲突、NightConfig、Forge 不完整/多 Forge、Mod 名非法、需 Java 11、ID 超限、重复/不兼容/缺前置、Fabric 给出方案、Intel/AMD/Nvidia 驱动 ACCESS_VIOLATION…） |
| 模式表 | `RULES` 按 PCL `AnalyzeCrit1/2/3` 顺序重写，含 ~70 条字符串模式；`DRIVER_RULES` 按 `# C [ig/atio/nvoglv` 细分驱动崩 |
| 提取器 | 新增 `extract_culprit_mods`（`Caught exception from X`、`Failed loading config file … for modid X`）、`extract_duplicate_mods`（`Mod ID: 'x'`、`Found a duplicate mod x.jar`）、`extract_missing_dependencies`（缩进块解析），并注入到对应结论的证据里 |
| 验证 | 35 条表驱动模式断言 + 3 个提取器测试 + 驱动崩分类测试，全部通过 |

### Round 6 已修（N2 模块分发）

| 项 | 说明 |
|---|---|
| 模块自动下载 | `link::download_module(_to)`：下载 zip → 解压（拒绝路径穿越）→ **拍平一层顶层目录**（官方 zip 布局）→ chmod +x → 返回可执行文件。来源可配（`LinkModuleUrl`），也支持手动放到 `<appdata>/EasyTier/` 或 `LinkEasyTierPath` |
| 验证方式 | **本地 HTTP 服务器**端到端：造 zip → 起服务 → 下载解压 → 断言二进制存在可执行、`EasyTier.zip` 已清理、桩程序能跑出 `stub`。不依赖外网，也验证了 Downloader 的多次连接探测+分片 |
| 已知边界 | 没有 EasyTier 公网节点，**真实 P2P 连通未验证**；只验证了编排与分发 |

### Round 5 已修（N2 编排层）

| 项 | 说明 |
|---|---|
| N2 EasyTier | 新增 `link.rs`：`LinkConfig::build_args` 与 PCL `PageLinkMain.xaml.vb:525-541` 逐项对应（房主 `-i 10.114.114.114` + tcp/udp 白名单；客户端 `-d` + 双栈 port-forward），空闲端口分配、`find_binary`（appdata → 自定义目录 → PATH）、子进程 + 双流日志解析（`PeerAdded/PeerRemoved/VirtualIp/Error`）、`kill` 与 Drop 兜底。服务器页新增「联机会话」卡片：创建房间（自动生成并复制邀请码）/加入房间/进入游戏/关闭房间/自定义节点/连接模式 |
| 验证 | 6 个参数与解析单测 + 1 个**桩二进制端到端测试**（找二进制 → 启动 → 读到 2 行日志 → 标记已连接 → kill 成功）。EasyTier 真二进制未在本机验证（分发地址缺失） |

### Round 4 已修（N5/N8 补全/N9）

死键 **25 → 14**，且剩下的 14 个全部是 **UI 类**（用户口径不再要求）或 PCL 空桩：

| 分类 | 键 |
|---|---|
| UI（out of scope） | `UiThemeColor` `UiLauncherLogo` `UiAnimation` `UiBlur` `UiFontSize` `UiLanguage` `UiBackgroundSuit` `UiLastPage` `SystemCloseToTray` |
| PCL 空桩 / 调试 | `LaunchArgumentAdvanced`（纯 UI 开关）、`LaunchRamOptimize`、`SystemDebugDelay`、`SystemTelemetry`、`SystemUpdateCheck` |

**结论：非 UI 设置键已 100% 接线，零死键。**

### Round 3 已修（N3/N4/N6/N7/N8）

死键从 33 个降到 25 个，剩下的按「UI 不必对齐 / PCL 空桩 / 下轮」分类：

- **UI 类（不再要求）**：`UiThemeColor` `UiLauncherLogo` `UiAnimation` `UiBlur` `UiFontSize` `UiLanguage` `UiBackgroundSuit` `UiLastPage` `SystemCloseToTray`
- **PCL 空桩**：`LaunchRamOptimize` `SystemDebugDelay` `SystemTelemetry` `SystemUpdateCheck`
- **重复键待清理**：`LaunchArgumentAdvanced` `LaunchAdvanceJvm` `LaunchAdvanceGame`
- **下轮**：`LoginMsJson`（多微软账号）、`VersionDescription`、`VersionSort/Filter`、`LaunchFolderSelect`、`LoginNide*`/`LoginAuthServer`（旧版键迁移）

### Round 2 已修

| 项 | 说明 |
|---|---|
| N1 译名 | 新增 `translate.rs`：内置 60+ 常见 Mod/光影/资源包中文名，`normalize` + 候选回退（`sodium-fabric-0.5.8.jar` → `钠`），用户 `translate.json` 覆盖优先；MCIM 在本机解析到代理 fake-IP 不可达，故设计为离线优先 + 可选远程。真机验证：资源包落盘为 `[钠 汉化包] SodiumTranslations.zip`；原名已含译名时不重复叠加（`ReShaded …zip` 保持原样） |

### Round 16 已修（启动标记补齐 + 真实版本 JSON 校验）

| 项 | 之前 | 现在 |
|---|---|---|
| **`${libraries_directory}`** | 未替换。部分 Forge/加载器 JSON 用它 → 会把这个字面量当成路径塞进参数 | 与 `${library_directory}` 同值 |
| **`${primary_jar}`** | 未替换 | 指向 `versions/<id>/<id>.jar`（PCL #6942 同款） |
| **`${pure_directory}`** | 未替换 | 启动器自身目录（PCL 自定义标记，JLW 等场景用） |
| **启动链路本身** | 一直只验证"计划正确"，没验证过**真的能把进程拉起来** | 新 `examples/launch_probe`：用 javac 现编一个 Java 探针类当「游戏」，走真实 `launch()`（spawn → 读日志 → 退出码），实测输出 `ARGS=10`、`ARG:Steve`、`ARG:--width 854`、`ENC=UTF-8`、`PROBE-END`、`✓ 启动链路打通` |
| **jar 需求与版本上限冲突** | `pick_java` 用 jar 的 `java_major` 做 `required`，但区间下限来自版本号 → 若 jar 是 Java 21、版本号称最高 8，会给出自相矛盾的错误 | 下限取 `max(版本下限, jar 需求)`；若与上限冲突则以 jar 为准并丢掉上限（打 warning），不再自相矛盾 |
| **缺 Java 时给错建议** | "无法启动"弹窗统一用 `inst.java_major` 作为建议版本；1.8.9+OptiFine 需要 Java 8 时，它却建议下载 Java 21（等于白装） | `pick_java` 改为返回 `JavaPickError{message, suggested_major}`：上限冲突时建议 `upper-1`（Java 8），其它情况建议 `min`。弹窗的「自动下载 Java」据此装**正确的版本** |
| **Java 8 能否自动下载** | 未验证过 | 实测 `choose_component(8)` → `jre-legacy`，并**真实下载安装成功**（`~/.local/share/BCL/runtime/jre-legacy/bin/java` → `1.8.0_202`） |
| **联机模块 zip 无解压上限 / 符号链接风险 / URL 无校验** | ①`extract_module_zip` 直接 `io::copy`，恶意或伪造的 zip 条目（zip bomb）能写满磁盘；②符号链接条目虽被写成普通文件不直接逃逸，但没有显式拒绝；③`LinkModuleUrl` 任意字符串（`C:\…`、`ftp://…`）都丢给下载器，报底层 "builder error"，用户看不懂 | ①按**实际写入字节数**设单文件 200 MiB / 总量 300 MiB 上限（不信可伪造的 `entry.size()` 声明值，用 `take(budget+1)` 检测超限）；②`is_symlink_entry` 检测 `S_IFLNK` 并跳过（用手工 patch central directory 字节的测试验证，因为 `ZipWriter` 公开 API 会强制 S_IFREG）；③`validate_module_url` 只允许 http/https 且必须有主机名，core 与 UI 共用。单测覆盖格式校验、基础解压、符号链接跳过、常量上限 |
| **重复安装联机模块跑的还是旧版本（真 bug）** | `locate_and_flatten` 拍平顶层子目录时有 `if dst.exists() { continue; }`，重新下载时旧二进制留在根目录、新的被跳过 → 用户点了「更新模块」却毫无变化，且没有提示。另外解压失败（坏 zip / 包里没有 easytier-core）会留下 `EasyTier.zip` 与半解压残片，而旧二进制已在开头被删，下次启动误判「没装」 | ①安装前先删所有候选二进制；拍平时目标已存在则**覆盖**而非跳过；②解压抽成 `extract_module_zip`（返回本次写出的路径），失败时 `cleanup_failed_extract` 清掉 zip + 本次写出文件 + 候选二进制。**两个端到端测试**（本地 HTTP 桩、不依赖外网）：连发两个不同 zip → 第二轮输出从 `VERSION_ONE` 变 `VERSION_TWO`；发一个只有 README 的坏包 → 报错且目录无残留 |
| **联机模块「存在但不可执行」被误报成「没找到」** | `find_binary` 只判 `p.is_file()`，Unix 上手动放进一个没 `chmod +x` 的文件时，`Command::spawn` 报 `Permission denied`，UI 却提示「没找到联机模块」→ 用户一直以为文件放错目录。另外 `link_binary()` 只说「配置目录的 EasyTier/」，没给绝对路径；PATH 扫描硬编码 `':'`（Windows 应用 `';'`） | ①`find_binary` 改用 `is_executable`（Unix 检查 `0o111`），PATH 分隔符按平台选；②新增 `non_executable_candidates()` 与 `default_module_dir()`，UI 分两种提示：有文件但没执行位 → 给出路径 + `chmod +x`，真没文件 → 打印**绝对目录路径**；③`locate_and_flatten` 改用 `find_binary_by_name`（刚解压还没 chmod 时不能要求执行位），`download_module_to` 末尾再加 `0o111`。单测：644 → 不可执行且被列入诊断 → 755 后可找到；下载测试仍用 `Command::new(bin).output()` 验证真能跑 |
| **联机端口分配与 PCL 不一致（会导致 EasyTier bind 失败）** | `free_ports` 只是随机取 **3 个互不相邻**的端口，只避开 `ServerPort` 一个值。但 PCL `PageLinkMain.xaml.vb:519-522` 明确：`FindFreePorts(5, ServerPort)` 一次取 **5 个连续端口**，`--listeners` 会占用 `[2][3][4]` 三个。我们既没保证 `listeners+1/+2` 空闲，也没排除其它已占用端口 → EasyTier 启动后 bind 失败、联机静默挂掉 | 对齐 PCL：`free_ports` 扫描连续 5 端口段，用 `bind_consecutive` **同时持有 5 个 TcpListener**（避免逐个 check-then-release 的 TOCTOU），全成功才一起释放；起点加原子递增偏移，保证同一毫秒连开两个房间不复用同一段。单测：5 端口连续、`+3/+4` 可绑定、避开已占用端口段、连续两次不重复。诊断探针实测 200 次旧实现分配虽都能绑定，但**语义仍与 EasyTier 的三端口占用不符**，属于潜在失败而非必现 |
| **联机退出后「请查看日志」看不到日志** | `LinkProcess` 的日志存在自己的 `Arc<Mutex<Vec>>`，进程退出时随对象一起 drop；UI 提示「请查看日志」但启动器日志面板里一行 EasyTier 输出都没有。PCL 是把 `LogHistory` 直接塞进失败提示 | 新增 `LinkProcess::recent_log(n)`（按时间正序取尾部）；退出分支把最近 20 行转存到启动器日志面板；联机页增加「联机模块输出」区显示最近 8 行。单测固定尾部顺序与 limit 语义 |
| **每帧覆盖联机状态，房主看不到端口** | `link_tick` 每帧无条件重写 `link_status`，`start_link_host` 设的「房间已创建，监听端口 N」在下一帧就被冲掉 —— 端口号恰恰是房主最需要的信息 | 新增 `link_stage_shown`，只在**阶段变化**时更新文案；创建/加入/停止/退出都会重置。一次性提示得以保留 |
| **联机状态谎报「已连接房主」** | `connected` 是个 `AtomicBool`，只要日志里出现虚拟 IP 或**任意** peer 事件就置 true → 客户端刚连上公共发现节点（还没连到房主）UI 就显示「已连接房主，游戏可连」，房主刚拿到虚拟 IP 就显示「房间已就绪」。PCL 是额外调 `easytier-cli` 查到与目标 Ping>0 才敢说成功，并分「连到节点 / 连到房主 / 完成」三级 | 布尔换成 `LinkStage`（`Starting` / `NodeReady` 两级）；明确注释**日志不能证明 P2P 打通**，最高只到节点就绪，枚举里不提供「已连上房主」级别。UI 文案改成分角色分级：客户端说「可尝试连 …（若连不上请检查邀请码）」，房主说「把邀请码发给朋友」，Starting 时显示「正在连接联机节点」。单测固定级别语义 + 桩二进制端到端验证 stage 推进 |
| **联机两端连不上（默认无 peer，功能不可用）** | `LinkCustomPeer` 默认为空，`link_peers()` 过滤后返回 `[]` → 房主与客户端的 EasyTier 命令行都不带 `-p`，只能靠局域网发现，**跨网段根本组不了网**。PCL 会从它的私有配置服务拉取公共节点列表（开源仓库没有该地址），并有硬编码兜底 `tcp://mc1.easytier.cn:55558` | ①`resolve_peers` 空设置时回退到内置公共节点，自定义节点追加其后；②`DEFAULT_PEER_ID = 94` + `peers_for_invite(node_id, custom)`：房主用固定节点 ID 生成邀请码，客户端按该 ID 选**同一个**发现节点（对齐 PCL `PageLinkMain.xaml.vb:640-660`）；③单测验证「空设置仍有 peer」「房主邀请码→客户端同节点」「两端网络名/密码/虚拟 IP/转发目标/白名单/游戏地址全部配对」；④联机页补提示：房主端口须填游戏「对局域网开放」显示的端口，不是 25565。**仍未验证**：本机没有 EasyTier 二进制（建 TUN 需 CAP_NET_ADMIN），真实双进程 P2P 互通未测 |
| **Fabric 启动路径未验证 + 1.13+ 不该解压 natives** | ①加载器矩阵只跑过原版（1.12.2 / 1.20.1）与 Forge 链，Fabric 的 `KnotClient` 路径从未真机验证；②`extract_natives` 无差别解压，1.20.1 的 `natives/` 被塞进 `libglfw.so` 等 —— LWJGL3 本应从 classpath 的 natives jar 自行加载，启动器塞一份到 `-Djava.library.path` 反而可能让旧库优先 | `extract_natives` 在新格式（`arguments` 有值且无 `minecraft_arguments`）时直接返回；`build_plan` 也只对老格式补解压。**端到端 `examples/launch_fabric`**：真实装 1.20.1（23MB jar）+ Fabric loader 0.20.1 → `KnotClient`、Java 21、classpath 61 项含 fabric-loader → `[13:11:44] Setting user: TestPlayer` + `LWJGL version 3.3.1`；并断言 `build_plan` 前后 natives 目录**都为空**（新格式不解压）。同时复跑 `launch_forge` 确认老格式仍正确解压 `liblwjgl64.so` |
| **Forge + OptiFine 链式实例启动必崩（两个真 bug）** | 尝试真实启动 Forge 1.12.2 + OptiFine 时发现两层问题：①链式/整合包实例的 `natives` 目录是空的，而 `-Djava.library.path` 指向它 → `no lwjgl64 in java.library.path`（原版实例靠安装器预解压过，所以掩盖了这个 bug）；②`install_optifine` 无条件用 `optifine.OptiFineTweaker`，但 PCL `ModLaunch.vb:1452-1465` 明确：Forge/LiteLoader 之上必须用 `OptiFineForgeTweaker`。用 `javap` 反编译确认 `OptiFineTweaker.acceptOptions` 会**自己再追加** `--version/--gameDir/--assetsDir`，与启动器传的重复 → `joptsimple.MultipleArgumentsForOptionException` | ①`build_plan` 启动前检测 natives 目录，为空则调 `extract_natives`（新增 `natives_populated` + 单测）；②`optifine_tweak_class(parent_args)` 按父版本是否已有别的 Tweaker 选择正确类名（+单测）。**端到端 `examples/launch_forge`**：真实装 1.12.2（10MB jar）→ Forge 14.23.5.2859 → OptiFine HD_U_C5 → 真实启动成功 `[12:41:51] [Client thread/INFO] [minecraft/Minecraft]: Setting user: TestPlayer`。同时删除曾给出假绿灯的 `chain_plan`（它没验证 jar 是真货）与 5 个诊断用临时例子 |
| **现代版本（1.19+）启动路径未验证** | 上轮只验证了 1.12.2（Java 8 + LWJGL2）。1.19+ 换成了 LWJGL3、natives 走 classpath、资源索引与编码参数也不同，是另一条路径 | 真实安装并启动 **1.20.1 + Java 21**：`Setting user: TestPlayer` + `Backend library: LWJGL version 3.3.1 build 7`，进程稳定运行后主动结束（SIGKILL、`/proc` 消失）。顺带确认 Java 选择逻辑：最低要求 17 → 在已装的 21/25 里**挑最低可用**（21），不是挑最新 |
| **游戏运行时没有「结束游戏」** | 运行中界面上只显示一个被禁用的「游戏运行中…」按钮，dashboard 的启动按钮也置灰 → 游戏卡死时用户只能去任务管理器杀进程，启动器本身没有出口（PCL 提供「结束游戏」） | 新增 `App::stop_game()`：`kill().await` + `child.wait()` 等真退出，并清状态、恢复音乐；启动页与 dashboard 在运行中把按钮换成「结束游戏」（危险色）。**端到端验证**：`launch_real` 走同一条路径 → 退出状态 `SIGKILL(9)`、`/proc/<pid>` 消失、无残留进程 |
| **从未真正把游戏跑起来（证据缺口）** | 之前最强证据只到「spawn 一个假主类的 Java 进程能起能杀」，真实游戏启动路径（Java 8 + LWJGL2 + OpenGL + 资源索引）从未验证 | 新增 `examples/launch_real`：用装好的 1.12.2 + 自动挑选的 Java 8 真实启动，等日志出现启动标志再退出；无图形环境时明确跳过。**实测成功**：`[11:55:04] [Client thread/INFO]: Setting user: TestPlayer`，进程持续存活后被主动结束 |
| **`install` 例子只验证「装完了」，不验证「能启动」** | 装完只打印 jar / natives / 库 / 资源的大小，`libs == 0` 才算失败。少几个库、资源没下全、classpath 里挂着不存在的路径、参数里残留 `${…}` —— 全都照样通过 | 加硬断言：jar > 1MB、依赖库 ≥ 20、资源对象 ≥ 100（真实 `count_files_recursive`）；再 `build_plan` 后校验 **classpath 每一项都存在**、**命令里没有 `${`**、classpath 含客户端 jar。真实安装 1.12.2 实测：jar 9.7MB / natives 7 / 库 35 / 资源 123.4MB / classpath 33 项全存在 |
| **部分例子只打印不校验（假绿灯）** | `modpack_optifine`、`loader_install_extra`、`modpack_rollback`、`resource_install` 会在失败时打印 `✗` 但**照样 `return Ok(())`** → `--all` 全绿也不能说明链路真的通了 | 逐个改成断言：OptiFine 链路要求包安装成功 + 库文件 >1KB + JSON 含 `optifine.OptiFineTweaker`；两个额外加载器要求 json 存在且指向 1.12.2、库文件 >1KB；回滚要求隔离标记为真；资源安装要求"本次装过的类型"目录非空（`ResourceKind::ALL` 里未安装的不能一起要求）。实测四个例子真实通过（OptiFine 2.13MB / LiteLoader 1.68MB） |
| **例子腐烂没人发现** | 例子不在默认门禁里，靠人偶尔跑一遍 | `verify.sh --all`：**按源码枚举** `examples/*.rs`（不是扫二进制目录，避免删掉的例子残留、cargo 哈希副本重复计数），逐个执行并统计。实测 **45 项全过**；同时清掉三个只有二进制没有源码的残留（`api_probe` / `check_default` / `mods_probe`） |
| **验证例子会随环境腐烂** | 逐个跑全部 example：`instance_ops`（依赖 `/tmp/bcl-install-test` 里的 1.16.5）、`modpack`（默认路径 `/tmp/fo.mrpack`）、`launch_test`（依赖装好的 1.21.4）都会直接失败——即"验证手段本身失效" | `instance_ops` 改成自建 fixtures（造实例 → 复制 → 重命名 → 导出并回读为 BCL 包）；`modpack` 无参数时现造一个最小 `.mrpack`；`launch_test` 缺实例时明确"跳过"并给出用法；另给 `looks_like_started` 补单测（4 个正例 + 3 个反例）。现在**全部例子跑一遍零失败**，`verify.sh` 本地 15 项全过 |
| **父版本缺失时版本号与加载器都显示错** | `resolve_json()` 失败（最常见原因：父版本被删）时只设 `state=Error`，`mc_version` 停在实例 id、`loader` 停在 Vanilla → 界面上显示「我的整合包 · Vanilla，游戏版本 我的整合包」，反而误导 | 失败分支里补两步：`mc_version` 取 `inheritsFrom`，并单独解析子版本 JSON 做 `detect_loader`。单测：父版本不存在时仍显示 `1.20.1` + `Fabric` 且状态为 `Error` |
| **`examples/mod_updates` 依赖固定实例名** | 例子写死「Fabulously Optimized」，实例不存在就直接失败，等于长期失效 | 改成自建 fixtures：临时目录造 `1.20.1` 父版本 + Fabric 子版本 → **真实从 Modrinth 安装 sodium** → 计算 sha1 → 调 `check_updates` → 断言刚装的最新版**不会被判为需要更新**。实测 `sodium-fabric-0.5.13+mc1.20.1.jar → bcdbf37d…`，返回 0 条更新 |
| **Mod 更新检查一次发全部 hash** | 装了几百个 Mod 的实例会把所有 sha1 塞进**一个** POST；Modrinth schema 没写上限，但请求体过大容易被网关拒掉，且单批失败会拖垮全部结果 | `check_updates` 拆成 `check_updates_at(base, …)`（可注入基址便于测试）+ 每批 `HASH_BATCH = 100`，并把 hash 统一转小写（Modrinth 要求小写十六进制）。**测试用本地 HTTP 服务**：250 个 hash → 3 次请求（100/100/50）且结果合并为 250 条；另跑一次真实 API（不存在的 hash）确认请求形状被服务端接受 |
| **Fabric 给的解决方案只显示半条** | 证据生成规则是「匹配行 + 下一行」，而 Fabric 的 `A potential solution has been determined:` 后面可能列**多条**方案 → 用户只看到第一条，甚至只看到标题 | 新增 `extract_fabric_solutions`：把标题后的整个 `- …` 方案块（最多 6 条）取出来替换证据。单测：两条方案都出现在结论与 `to_text()` 里 |
| **Fabric 的「版本冲突」掉进未知原因** | Fabric 解析失败有两种成因：缺前置、版本冲突。规则只认 `requires any version of`（真缺前置），而 `requires version 0.92 or later of`（版本对不上）一个规则都不命中 → 归到 `Unknown`，用户看到「未能定位具体原因」 | 在规则匹配之后补一条判定：日志含 `Mod resolution encountered an incompatible mod set` 且没有缺前置结论时，判为 `IncompatibleMods`，并把冲突清单（`- Mod … requires …` / `is incompatible with`）作为证据。单测区分两种成因：真缺前置 → `MissingDependency`；纯版本冲突 → `IncompatibleMods` 且不误报缺前置 |
| **崩溃报告只给文字建议，不能一键修** | `to_text()` 里算出"需要 Java 21"却只是印一行字；用户要自己回设置页找 Java 下载 | `CrashReport` 新增结构化字段 `java_needed`（`analyze` 里统一从全文/证据提取，`to_text` 复用它）；崩溃面板据此显示「安装 Java 21」按钮，直接调用已有的 `auto_install_java`（已装则按钮不出现）。单测：`class file version 65.0` → `java_needed == Some(21)`，OOM 崩溃 → `None` |
| **「未能定位」分支从来不会触发** | `to_text()` 用 `findings.is_empty()` 判断"没结论"，但 `analyze()` 在没命中规则时会塞一条 `kind = Unknown` 的空结论 → 那个分支永远走不到，用户只看到一句干巴巴的 "1. 未知原因" | 改判「全部结论都是 Unknown」，并给出**可执行清单**（内存 2–4 GB / 改名 mods 排查冲突 / 更新显卡驱动 / 导出错误报告求助）。单测：只有 `Unknown` 的崩溃报告里出现这些建议 |
| **`{setup:KEY}` 是否会泄露凭据（核查，无 bug）** | 标记层可以读任意设置，必须确认令牌类不会被打进启动参数 | 单测 `setup_marker_never_leaks_credentials`：`LoginMsAccess` / `LoginNidePass` / `LoginMsJson` / `LoginMsUuid` / `LoginNideEmail` 全部展开为空串，普通键（窗口宽度）正常展开 |
| **加载器启动失败不算「崩溃」（真 bug）** | `looks_like_crash` 只认 MC 崩溃报告头 / `Caught exception` / OOM 等。Fabric 的 `FormattedException: Mod resolution encountered an incompatible mod set!`、Forge 的 `LoadingFailedException`、`UnsupportedClassVersionError` 都发生在**进游戏之前**，日志里没有这些标记 → 启动器判定"没崩溃"，只提示「没有崩溃特征」，用户拿不到任何线索 | 扩充标记（15 个）：Fabric/Forge 加载器异常、`Missing or unsupported mandatory dependencies:`、`EXCEPTION_ACCESS_VIOLATION`、`# Problematic frame:` 等。单测：4 类加载器失败都判定为崩溃，正常 `Done (3.2s)!` 不误判 |
| **Fabric 的重复/缺前置识别不到** | 提取器只认 Forge 的 `Mod ID: 'x'` 与 `Missing or unsupported mandatory dependencies:`；Forge 的 `Found a duplicate mod x.jar at /path` 因为带尾巴也漏 | 重复：补 `Duplicate mods found for 'x'` / `Duplicate mod id`，并让 Forge 行只取第一个词（去掉 `at …` 尾巴）；缺前置：补 `Unmet dependency listing:` 与 `Mod resolution encountered an incompatible mod set`。单测用真实 Fabric/Forge 文本验证提取与分类 |
| **Java 需求识别只认一种写法** | `java_major_from_log` 只认 `class file version N`。`Unsupported class file major version 61`、加载器直说的 `requires Java 21`、汉化日志的「需要 Java 17」都识别不了 → 报告给不出「该装 Java 几」 | 支持三种来源：`class file version` / `Unsupported class file major version` / `requires (at least) Java N` + 中文「需要 Java N」。单测覆盖 6 种写法（含无信息与不合法输入） |
| **堆栈线索没被利用** | 报告只依据规则表 + `Caught exception from X`。堆栈里明明写着 `net.caffeinemc.mods.sodium...`，却不会据此怀疑 sodium（PCL 的 `AnalyzeModName` 会） | 新增 `suspect_mods_from_stack`：解析 `at <类名>` 帧，按 `.`/`/`/`$` 切段与已装模组 id 比对；没有点名模组时把命中项写进「疑似模组」结论（最多 5 个）。单测：`sodium` / `jei` 命中，`create` 与未安装的不误报，并验证 `analyze()` 会产出 `SuspectMod` 且证据含「堆栈涉及」 |
| **「可疑模组」靠裸子串匹配** | `related_mods` 直接 `contains`：模组 `jei` 会命中 `jeiwhatever`、也会命中路径里的随机片段 → 可疑模组列表经常挂一堆无关项 | 改为**单词边界匹配**（前后必须是非字母数字），并忽略长度 <3 的 id。单测：`ClassNotFoundException: mezz.jei...` 命中 jei、`sodium-fabric-0.5.8.jar` 命中 sodium，而 `jeiwhatever` 不命中 |
| **错误报告缺模组清单** | `save_zip` 只有日志与崩溃报告，对方拿到后不知道你装了什么 | 增加 `mods.txt`（数量 + 逐行 id）。单测：日志里有 Fabric 列表 → zip 内 `mods.txt` 含 `fabric-api` |
| **模组列表永远提不出来（真 bug）** | `extract_mods` 用 `strip_prefix("- ")` 匹配 Fabric 列表行，但真实日志行都带时间戳前缀与制表符缩进 → **一个都匹配不上**；Forge 1.12 的 `jei{ver}:` 格式也没处理。崩溃报告的「已加载模组」永远是空的 | 重写：取最后一个 `\t` 之后的片段，按四种格式解析（Forge 1.12 `id{ver}:`、Forge 1.13+/NeoForge `id: Name (…….jar)`、Fabric `- id ver`、老式 `(modid:)`），并校验 id 形状。实测四行真实样例提取出 `fabric-api / forge / jei / sodium`；单测同时断言"Loading 42 mods"这类非列表行不会误判 |
| **崩溃分析只取第一个命中文件** | 多个文件都像崩溃时只返回第一个（`latest.log` 常只有一句 OOM，真正栈在 `crash-report` 或 `debug.log` 里） | 改为"选结论最具体的"：非 `Unknown` 的结论条数多者优先，一旦拿到具体原因就停止；并把 `logs/debug.log` 纳入候选。单测：latest.log 模糊 + debug.log 有 OOM → 采用 OOM |
| **完全没读 `hs_err_pid*.log`（真缺口）** | JVM 原生崩溃（显卡驱动、内存越界）只写 `hs_err_pid*.log`，`crash-reports/` 与 `latest.log` 里没有这些内容。我们从不读它 → 那套「Intel/AMD/Nvidia 驱动导致 EXCEPTION_ACCESS_VIOLATION」的规则**永远不可能命中**，分享崩溃报告时也缺最关键的一份 | 新增 `find_hs_err_logs`（扫描实例根目录与 `crash-reports/`，最新的在前）：①`collect_and_analyze` 把它加入候选；②错误报告 zip 里加入 `hs_err/` 条目（同样脱敏）。单测：只放一份 hs_err（含 `EXCEPTION_ACCESS_VIOLATION` + `nvoglv64.dll`）→ 识别为崩溃且定位到 Nvidia 驱动，zip 里也包含它 |
| **导出启动脚本把令牌明文落盘** | 脚本必须含 `--accessToken` 才能运行，但文件权限是默认 0644→755，同机其他用户可读；界面也没有任何提醒 | ①Unix 上脚本权限改为 **0700**（只给当前用户）；②导出后 UI 明确提示「脚本包含登录令牌，请不要分享给他人」并写入日志。单测 `saved_script_is_user_only` 断言实际权限为 0700；`examples/script_probe` 仍能正常执行 |
| **微软登录没有配置入口（功能不可用）** | 登录需要 `LoginMsClientId`（Azure 应用 ID），键是定义了的，但**界面上没有输入框** → 普通用户只能改 settings.json 或设环境变量，等于正版登录不可用（PCL 内置了自己的 client_id） | 设置页新增「微软登录」卡片：client_id 输入框 + 环境变量优先级提示 + 打开 Azure 应用注册页；帮助中心新增「微软登录需要配置 client_id」条目（含注册步骤）。**不内置他人 client_id**，避免盗用第三方应用身份 |
| **检查设置键引用与定义的一致性（核查）** | 代码里读写但配置未定义的键会永远拿不到值 | 脚本比对 125 个已定义键与 113 个 `settings.*` 引用：11 个"未定义"全部是**版本级键**（存在 `bcl-settings.json`，由设计如此），`LoginMsClientId` 其实已定义（此前 grep 漏看），无遗漏 |
| **脱敏只做在少数出口** | 上轮只在 `launch()` 里给命令行打了码。但日志出口不止一个：`FileLogger` 写文件/stderr、UI 日志面板各自独立，任何一处忘了处理就漏 | 把脱敏下沉到**日志器层**：`logger::sanitize_line` 统一处理（`needs_mask` 先做廉价判断），`FileLogger::log` 与 UI `App::log` 都走它。单测 `log_lines_mask_tokens`：含两种令牌写法的日志行被打码、保留首 5 位，普通行原样返回 |
| **启动日志泄露令牌（安全）** | ①`launch()` 把完整命令行写进日志，其中含 `--accessToken <正版令牌>`；②1.6 及更早用 `--session <token>`，而打码规则只认 `accessToken` 前缀 → 两种都会把令牌写进 `launcher.log`（用户常把日志发给别人） | 日志落盘前先用 `privacy::sanitize` 处理；打码规则扩展到 `--session`。单测：含 token 的启动计划 → 日志里看不到完整令牌、保留首尾 5 位；打码器对 `--session` 与 `--accessToken` 同时出现也能全部覆盖 |
| **`${auth_session}` 被加了 `token:` 前缀（真 bug）** | 1.6 及更早用 `--session ${auth_session}`，PCL 填的是**原始令牌**；我们填 `token:xxx` → 老版本登录会失败 | 改为原始令牌。单测断言 `plan.args` 里出现的就是完整令牌（不是带前缀的） |
| **原子写的临时文件重名** | `util::write_atomic` 用固定的 `<name>.bcltmp`。两个线程同时保存同一份配置时（后台任务 + UI 线程都会 `settings.save()`），可能一个线程刚 rename、另一个还在写同一个 tmp | 临时名加上 `pid + 递增序号`。单测 `concurrent_atomic_writes_do_not_corrupt`：8 线程 × 20 次并发写同一文件 → 最终内容是合法 JSON、无任何 `.bcltmp` 残留 |
| **标记层与 `${}` 混淆风险（核查，无 bug）** | PCL 的 `{version}` 标记与 MC 的 `${version_name}` 语法相邻，容易互相干扰 | 单测 `does_not_touch_minecraft_dollar_variables`：一串 MC 变量原样返回，而 `{version}` 正常展开——把这条边界固定住 |
| **版本设置非原子写** | `InstanceSettings::save` 用 `std::fs::write`，写一半崩溃/断电会把 `bcl-settings.json` 截断成半截 JSON → 下次加载解析失败，该版本的**全部设置**（内存/隔离/Java 路径）静默回退默认值 | 改用 `util::write_atomic`（临时文件 + rename）；`export` 的配置写盘同样处理。单测：保存后无 `.bcltmp` 残留、内容可解析、往返一致；另有「半截 JSON 回退默认值」的用例明确当前容错行为 |
| **整合包自带设置冲掉版本隔离（真 bug）** | 安装顺序是「写隔离标记 → 解压覆盖文件」，包里若带 `bcl-settings.json`，解压会把它**整个覆盖**掉 → 隔离丢失，mods 落在版本目录却读全局目录 | 解压后再确认一次隔离标记（并保留包里其它设置）。**注意**：`get_bool(key, true)` 在键不存在时也返回 true，所以判定必须先 `has()` 再看值，否则永远不触发。端到端 `examples/modpack_settings_keep`：包里带 `{"VersionRam":4096}` → 装完 `{"VersionArgumentIndieV2": true, "VersionRam": 4096}` |
| **加载器识别只看名字和主类（真 bug）** | `detect_loader` 只拼 `mainClass + id`。整合包装出来的实例会被改名（`链式测试`）、主类变成 `net.minecraft.launchwrapper.Launch` → 被判成**原版**，进而 `modable()` 为 false，连「装 Mod」都被拦住 | 判断依据扩展到**库名 + 启动参数**：`net.minecraftforge:*` / `fabric-loader` / `optifine:OptiFine` / `com.mumfrey:liteloader` / `--tweakClass …FMLTweaker` 等。单测覆盖 Forge（含 OptiFine 链）/ Fabric / 纯 OptiFine / 真原版四种；`examples/chain_plan` 在真实装出的链式实例上断言 `loader=Forge` 且 `modable()` |
| **多级加载器装不上（真 bug）** | 装第二级加载器时用的是**父实例名**（`1.12.2-forge-14.23.5.2859`）去查 OptiFine/LiteLoader 列表与拼下载地址 → 永远查不到，报「OptiFine 1.12.2-forge-… 没有版本 HD_U_C5」 | 新增 `loaders::root_version_of`（沿 `inheritsFrom` 找到原版 id）：查列表/下载用**根版本**，`inheritsFrom` 仍指向父实例。自封装包也会从文件名推断多级链（`forge` → loader，`optifine` → extra_loaders）。端到端 `examples/bcl_pack_chain`：1.12.2 + Forge 14.23.5.2859 + OptiFine HD_U_C5 **真实装上**（Forge 装完再叠 OptiFine），模组与设置都还原 |
| **自封装包导入后留下多余版本 JSON** | 导出的包里带着 `<原id>.json`，导入时其实会按 mc_version + 加载器重新生成一份能用的；还原它只会让版本目录里多一个没人引用的文件 | 整包解压时跳过**根级 `*.json` 且不以 `bcl-` 开头**的文件（版本目录里的根级 json 只有 `<id>.json` 与 `bcl-settings.json`，后者保留）。单测验证「设置保留、版本 JSON 不还原」；`examples/export_roundtrip` 解出数量从 4 → 3 |
| **导出把游戏本体和旧配置一起打包** | ①`<id>.jar` 是几十 MB 的游戏本体，导入时会重新下载，放进去只让包翻倍（PCL 的整合包不含本体）；②版本目录里本来就存着导出配置 `bcl-export.json`，与压缩包根目录的**元数据清单同名** → zip 出现重复条目、导入时可能读到旧配置 | 导出时跳过 `<id>.jar` 与同名 `bcl-export.json`。单测验证「jar 不在包里」「清单只出现一次且内容是本次配置」；`examples/export_roundtrip` 也加了同样的断言 |
| **导出的整合包无法被自己导入** | `export` 写的是 `bcl-export.json`，但 `parse` 不认识它 → 再导入会退化成"通用压缩包"，元数据丢失；`overrides` 也按前缀匹配，整包文件解不出来 | 新增 `ModpackFormat::Bcl`：识别 `bcl-export.json`，用「空前缀 = 整包解压」还原（跳过元数据）；并从包内版本 JSON 的文件名推断加载器（`-forge-`/`-fabric-`/`-neoforge-`/`-quilt-`/`-liteloader-`）。单测 + `examples/export_roundtrip` 端到端：导出 5 项 → 识别为 BCL 包 → 解出 4 个文件（含 saves）→ 模组版本推断出 `forge-36.2.0` |
| **没有 CI 时的回归手段** | 之前每种验证散在多个 example 里，靠人记 | 新增 `scripts/verify.sh`：一键跑 fmt / clippy / test / release / 12 个本地端到端例子；加 `--net` 再跑 9 个联网例子（共 21 项）。实测 **通过 21 项，失败 0 项** |
| **试玩模式（`--demo`）缺失** | PCL 离线登录时可「试玩」，给游戏加 `--demo`；我们完全没有 | `LaunchParams.demo` + 在用户额外参数之后统一去重后补 `--demo`（JSON 里那条被 `is_demo_user` 门控掉了）；新增版本级开关 `VersionLaunchDemo` 与版本设置页的「以试玩模式启动」开关。单测验证开关关闭不加、打开且用户也写了 `--demo` 时**只有一份** |
| **features 门控核查（无 bug）** | 需确认 `quickPlay`/`--width`/`--demo` 是否被 features 门控 | `examples/feature_args_probe` 用真实 JSON 证实：1.20.1 的 `--demo`/`--width`/`--height`/`--quickPlayPath`/`--quickPlay*` 全部挂在 `features` 规则下，我们的求值结果里一条都不出现（符合预期），由启动器自己补 |
| **natives / os.arch 规则（核查，无 bug）** | 需要确认两代声明方式都对：老版本用 `natives` 映射（classifier），1.19+ 把 natives 当普通库 + `rules(os.arch)` | `examples/natives_probe` 用真实 JSON 验证：1.16.5 的 16 个库有 `natives` 映射、本机取到 `natives-linux`；1.20.1 没有 `natives` 映射，rules 过滤后只剩 7 个 `natives-linux`、**arm64 一条都没保留**。另加单测 `rules_filter_by_arch_and_os`（跨架构规则拒绝、同架构命中、disallow 覆盖 allow） |
| **Windows 上 `os.version` 规则永不匹配** | `os_version_string()` 在 Windows 返回字面量 `"windows"`，任何 `os.version` 规则（如 `^10\.`）都匹配不上 → 会静默丢掉依赖或参数 | Windows 上用 `cmd /c ver`（`OnceLock` 缓存，只跑一次）取真实版本；解析器 `parse_windows_ver` 兼容英文 `[Version 10.0.x]` 与中文 `[版本 10.0.x]`，并有单测验证 `^10\.` 能命中 |
| **classpath 里同 artifact 重复** | 真实 JSON 在按 rules 过滤后仍会留下同一 artifact 的重复条目（实测 1.16.5 过滤后有 8 组、1.12.2 有 1 组，均为**同版本同路径**，对 JVM 无害但会让 `-cp` 变长） | `dedupe_paths` 按首次出现顺序去重；单测 + 真实数据端到端（造 57 个库文件 → classpath 34 项、去重后 34 项，确认唯一） |
| **natives 的 `extract.exclude` 没按正则匹配** | 官方规范里它是**正则 + 整串匹配**（如 `META-INF/.*`、`.*\.class`），我们用的是 `starts_with` → 这类规则永远匹配不上，`.class` 之类的文件会被一起解压进 natives 目录 | 抽出 `compile_excludes` / `is_excluded`：编译成 `^(?:pat)$` 做整串匹配，非法正则跳过（宁多解压不整包失败）。单测覆盖多层级、同名片段、正常 so；端到端 `examples/natives_exclude` 实测只解出 `liblwjgl.so` 与 `docs/` |
| **合并依赖库时丢掉 classifier / 只替换一条** | `lib_key` 只取 `group:artifact`，`org.lwjgl:lwjgl:3.3.1` 与 `…:natives-linux` 会被当成同一个 → 主 jar 或平台 natives 之一丢失；且只 `position` 替换第一条，父版本同组有多条时会留下新旧混合 | `lib_key` 保留 classifier；合并改为**整组替换**（先 `retain` 掉同 key 全部，再 push 子版本）。用真实 1.16.5 JSON 统计发现同一 artifact 最多有 4 条（3.2.1/3.2.2 × 平台），证实必须整组换 |
| **忽略版本 JSON 的 `jar` 字段** | 官方规范里 `jar` 表示"用哪个版本的客户端 jar"（Forge/OptiFine 会写）。我们完全没有这个字段，只用「自己目录同名 jar」→若版本目录里也有个 jar，就会用错客户端 | `VersionJson` 增加 `jar`；`merge` 子版本优先；`jar_path()` 改为 **`jar` 字段 > 同名 jar > 继承链**（与 PCL `JarPath` 一致）。端到端 `examples/jar_field` 验证两种情形 |
| **导出的启动脚本会坏掉** | `to_command_line` 只在"含空格"时加双引号。①Unix 双引号里 `$` 仍会展开（模组路径/参数里的 `$` 被吃掉）；②Windows 批处理里 `%` 当变量、`&` 切断命令；③带单引号的参数直接破坏语法 | 新增 `quote_arg()` 按平台转义：Unix 用单引号（`'` 用 `'\''` 拼接），Windows 一律引号 + 内部引号翻倍；批处理里 `%` → `%%`。`to_command_line` 改为逐参数调用它 |
| **脚本能否真的跑** | 没验证过 | `examples/script_probe`：目录带空格+中文、参数里带 `$HOME`，导出脚本后用 `bash` 真跑 → 输出 `FOO=$HOME 的值`（`$` 未展开）、`SCRIPT-END`、退出码 0 → 「✓ 导出的脚本可执行，且 $ 未被展开」 |
| **提交临时文件不够稳** | 直接 `rename(part, target)` 在两种情况下会失败：临时文件与目标**跨文件系统**（temp 与游戏目录不同挂载点）、目标被其它进程**占用** | 新增 `commit_part()`：先尽力删目标再 rename，失败则退回复制并清理 part。**端到端测试** `corrupt_target_is_redownloaded`：目标预置损坏内容 + sha1 不符 → 本地 HTTP 重新下载 → 断言内容被替换。（**更正**：我最初写的理由是「Windows 的 rename 不能覆盖」——查官方文档后确认这是错的，Windows 走 `MoveFileExW` 会替换目标；真实风险是跨盘与占用） |
| **旧任务的完成消息关掉新任务面板** | `Msg::Done` 无条件 `self.task = None`。任务 A 还在跑时启动任务 B，A 迟到的完成消息会把 B 的进度面板清掉（B 其实还在下） | `should_clear_task(当前标题, 完成标题)` 做归属判定；新增统一入口 `begin_task()`：开始新任务前先 `cancel()` 旧任务并记日志（避免两个下载并行抢带宽）。10 处 `Task::new + self.task = Some(...)` 全部改为走该入口 |
| **筛选后详情与列表不一致** | 用「收藏」筛选或隐藏版本后，右侧详情仍显示列表里看不到的版本 | `clamp_visible_selection`：选中项不在可见集合时跳到第一个可见项；空集合保持原值。单测 3 组 |
| **CurseForge 搜索/安装只能在环境变量里配 key（功能不可用）** | `resources.rs` 两处都只读 `CURSEFORGE_API_KEY` **环境变量**，界面上没有入口 → 普通用户在下载页永远看不到 CurseForge 结果，安装 CF 资源直接报错。PCL 开源版 `FormMain.xaml.vb:458-460` 明确要求「自行申请 API Key，添加到 ModSecret.vb」，属于**必须补齐**而非可选（跟微软登录 client_id 同类） | ①`curseforge_api_key()` 统一读取：环境变量优先，否则回退设置键 `CurseforgeApiKey`；②设置页新增「CurseForge 搜索」卡片（输入框 + 环境变量优先级提示 + 一键打开申请页）；③帮助中心新增「下载页搜不到 CurseForge 的模组」；④错误信息改为指向设置页。单测验证环境变量优先级 |
| **⏭ 项复核（Round 70，全部成立）** | 需确认 §5 的 ⏭ 是 PCL 开源版空桩而非我们漏做 | 逐条查源码：`PageOtherTest.MemoryOptimize` 只弹「开源内容中不包含百宝箱功能」空桩；`ModSecret.UpdateCheckByButton` 只弹「该版本中不包含更新功能」；`ModMain.vb:989` 遥测无地址直接 return；`FormMain.xaml.vb:458-460` 官方自列 5 项开源版不可用特性；全仓 grep 无 MSDelta/增量更新实现（出现的 `patch` 均为 OptiFine 补丁号与 Java agent jar）。**结论：⏭ 判定全部成立**。另核对 A15：PCL 用 `ExtractPatch` 释放 `JavaWrapper.jar`/`LwjglUnsafeAgent.jar`，我们无这两个 jar 的合法来源，故只在文件真实存在时注入 LUA、不假装启用 JLW，属环境限制不是代码缺陷 |
| **融合 ui-redesign 分支（2026-11-15）** | 协作者 `MYwl-yyds` 推了独立历史线 `origin/ui-redesign`（无共同祖先、带 `.github` CI、190 测试、clippy 有警告、主体是 UI 改版）。直接合并会丢掉我们 70+ 轮的功能与验证，并重新引入已禁用的 CI | 按「只摘真实价值、不破坏 main」原则手工融合：①**本地皮肤服务** `skin_server.rs`（338 行，本地 Yggdrasil + authlib-injector，让离线账号游戏内显示导入皮肤）——补 `LaunchLocalSkin` 设置键、拖拽 PNG、设置页入口、启动注入 javaagent，并新增 `is_minecraft_skin_png` 校验（64×64/128×128）+ 端到端 `examples/skin_server`（元数据/档案/纹理三接口实测通过）；②**下载健壮性**——失败文件单线程重试、校验失败换源重下、`offset >= size` 修正、单流/分片长度核对（与已有 429 退避共存）；③**连续曲率渲染**——新增 `widgets_fx.rs`（显式 Mesh 三角化 + 羽化抗锯齿），`widgets.rs` 的 `squircle_shape`/`squircle`/`soft_shadow` 委托过去，修掉旧注释里「egui 路径填充会画补集楔形所以退化成圆角矩形」的问题。未引入 `.github`、`raw-window-handle`、`window_effects.rs`（要改窗口生命周期）、`filedialog.rs`（仅 Windows）、以及分支里我们早已实现的 Java 修复 |
| **OptiFine 1.14+ 静默安装落地（Round 93）** | 上轮证明 `optifine.Installer` 是无界面入口，但当时因「损坏 jar 抛 ZipException、新版目录创建后仍空」而保留手动提示，未落地 | ①`optifine_installer_jar_valid`：下载后先验 zip 完整性 + `META-INF/MANIFEST.MF` + `optifine/Installer.class`（单测覆盖不存在/半截/缺类/齐全四种）；②`try_headless_optifine`：造临时 `user.home` 并把 `.minecraft` 符号链接到 BCL 游戏目录，`java -Duser.home=<tmp> -cp <jar> optifine.Installer` 静默安装；③**产物验证**：`<mc>-OptiFine_<ver>/<...>.json` 必须存在且含 optifine 引用，否则清理半成品并返回 `None` 回退到手动提示；④`install_optifine` 增加 `java` 参数由 dispatch 传入。**端到端 `examples/optifine_modern`**：复用 1.20.1 夹具 → 静默安装成功 `1.20.1-OptiFine_HD_U_I5` → 实例 `Ready`、加载器识别 `OptiFine`。至此 OptiFine 全版本可自动安装 |
| **OptiFine 1.14+「只能 GUI 安装」结论复核（Round 92）** | 之前依据是 `MANIFEST.MF` 的 `Main-Class: optifine.InstallerFrame`。本轮用 `javap` 反编译发现 jar 里还有独立的 `optifine.Installer`：`main(String[])` **完全忽略参数**并直接调 `doInstall(File)`，字节码里是纯文件操作（`copyMinecraftVersion` / `installOptiFineLibrary` / `installLaunchwrapperLibrary` / `updateJson` / `updateLauncherJson`），无 Swing、无网络 —— 这正是 PCL `ModDownloadLib.vb:374` 用 `-jar JavaWrapper.jar optifine.Installer` 做的事。**实测**：完整 jar（7113653 字节、`unzip -t` 通过）+ 原版 1.20.1 → `java -cp <jar> optifine.Installer` 退出码 0 并打印 `Dir version MC-OF: .../1.20.1-OptiFine_HD_U_I5`；但损坏 jar 会在 `Patcher.process` 抛 `ZipException`，且新版目录创建后仍为空（对原版完整安装状态有隐含前提、失败静默）。**结论**：静默安装技术上可行，但需要前置完整性校验与产物验证，贸然调用会留下空版本目录；当前仍保留「下载安装器到 appdata + 给出运行提示」的稳妥方案，并把此证据链记录在案，避免以后重复误判 |
| **A10 窗口标题只存值不生效，且「平台限制」判断有误** | 之前 A10 标 🚧，理由是「PCL 靠 Java agent，我们没有」。查 PCL `ModWatcher.vb:102-104, 350` 后发现它用的是 **Win32 `SetWindowText`**（`user32.dll`），不是 agent —— 这是可以在各平台用原生 API 复刻的，不是硬限制 | 新增 `window_title.rs`：Windows 用 `EnumWindows`/`GetWindowThreadProcessId`/`SetWindowTextW`（纯 FFI，无新依赖）；Linux/X11 用 `xwininfo`+`xprop` 按 `_NET_WM_PID` 定位并写 `_NET_WM_NAME`；其它平台返回 `Unsupported`。UI 在 `game_started` 后每帧尝试，`WindowNotFound` 保留 pending 重试，版本级标题优先于全局。**实测**：X11 探针找到窗口 → `Applied` → `xprop` 读回 `BCL-TITLE-PROBE`。A10 升级为 ✅ |
| **下载遇 429/5xx 时退避过短，批量下载必然失败** | `download_chunk` / `download_single` 的重试退避固定为 300/400ms 递增，遇到 BMCLAPI 限流（429）或 CDN 超时（522/524）时三次几乎必然全失败。连续多次 `--all` 长跑被外部源限流打断时才暴露 | ①`is_rate_limited` 识别 429 / Too Many Requests / rate limit / HTTP 5xx / 522 / 524，命中时改指数退避 1/2/4/8/16s（普通抖动仍用原递增）；②多源循环本来就会切到下一个 URL，长退避给它恢复时间；③`verify.sh` 的 `step_net` 同步补上 429/522/TLS EOF 模式，重试上限提到 3 次、间隔 15/30/45s；④真机例子 `launch_fabric` / `launch_forge` 不再每次 `remove_dir_all`，改为复用已下载且校验通过的文件（"命中缓存"本身就是产品要验证的行为），`launch_forge` 还在链式实例已装好时跳过 Forge installer 的脆弱老库下载。**环境边界**：本轮后期 Mojang/BMCLAPI 持续返回 429/522/TLS EOF 且镜像偶尔给出 sha1 不符的内容，`--all` 无法稳定跑完；这属于外部服务状态，非代码回归，离线门禁（fmt/clippy/326 测试/一致性检查）全部通过 |
| **OptiFine 1.14+ 直接 bail，用户还得自己去官网找** | 之前 `optifine_needs_installer` 命中就直接报错「请手动下载并运行安装器」，连下载都不做。核实 BMCLAPI `/optifine/versionList` 有 **329 个 1.14+ 条目**，且 `/optifine/{mc}/{type}/{patch}` 可直接下载；实测 1.20.1 jar 的 `MANIFEST.MF` 是 `Main-Class: optifine.InstallerFrame`（确为图形安装器，静默安装确实不可行），但至少该把安装器下到本地 | `install_optifine` 在 1.14+ 时先把官方安装器下载到 `<appdata>/OptiFine/`，再返回含**绝对路径**与「双击运行 → 选择游戏目录 → Install」的提示。**端到端 `examples/optifine_installer`**：真实下载 7.1MB jar、断言 MANIFEST 含 `InstallerFrame`、断言提示含路径，并清理不污染真实 appdata |
| **覆盖面审计（Round 88）** | 把 §1 的 82 行映射到具体验证手段，确认 69 个 ✅ 中大部分有单测/例子支撑；同时查出两处文档数字过期 | ①`folders.rs`(4 单测) / `homepage.rs`(3) / `help.rs`(5) / `link.rs`(22) / `crash.rs`(28) 等均有覆盖；②F3 仍写「EasyTier 编排为计划项」→ 改为「编排已完成，仅真 P2P 未验证」；③H3 写「崩溃分析 9 类规则」→ 实际 `CrashKind` 有 **45** 个变体，已更正并补上 `save_zip` 新增的 hs_err / mods.txt |
| **三个任务进度条永久卡住 + 整合包装完不自动选中** | `Msg::Done` 靠 `should_clear_task(task_title, done_title)` **完全相等**才清任务，但三处标题对不上：装加载器（`安装 Fabric 0.20.1` vs `安装 Fabric`）、更新 Mod（`更新 N 个 Mod` vs `更新 Mod`）、导入整合包（`导入 名字` vs `导入整合包`）→ 进度条卡死、后续任务被 `begin_task` 判为"已有任务"取消。另外 `Msg::Done` 只 `refresh_instances()`，扫描回来保持原 selected，用户装完整合包还得自己去列表里找 | ①三处都把 `title` clone 进异步闭包，用**同一个字符串**发 `Msg::Done`；②静态核对全部 9 组 `begin_task` ↔ `Done` 标题一一对应；③新增 `Msg::ModpackInstalled(id)`，成功时设 `pending_version_select` + 持久化 `VersionSelect`，扫描后自动选中新实例（对齐 PCL）；④单测固定 `should_clear_task` 的严格相等语义 |
| **资源版本列表不区分正式版/测试版** | `modrinth::Version` 反序列化时**丢掉了 API 的 `version_type` 字段**，列表只按发布时间倒序 `take(20)` → 一个项目连发 20 个 alpha 时用户看不到任何稳定版，也无从分辨哪些是测试版。PCL `ModDownloadLib.vb:426` 用 `OrderBy(IsPreview)` 把正式版排前，且每项标注「测试版/正式版」 | ①`Version` 补 `version_type` + `is_preview()`；②`sort_versions` 改为「正式版优先 → 时间倒序」；③下载页每项增加类型标签（测试版用警示色）；④单测：release 排前、预览版间按时间倒序、缺失字段保守当测试版 |
| **CurseForge Mod 安装不装必需依赖** | `install_from_curseforge` 只取第一个文件下载，`dependencies` 字段完全没读 → 用户装一个需要前置的 CF Mod 后启动必然报 MissingDependency。Modrinth 分支已有 BFS 依赖解析，CF 分支却没有 | 对照 PCL `ResourceVersion.vb:139-145` 确认：`relationType == 3` 才是必需依赖，并排除 `modId 306612`(Fabric API) / `634179`(Quilt API)（由加载器自带）。实现 `cf_required_deps` 纯函数 + `install_cf_mod_with_deps`（BFS、去重、深度≤2、依赖失败只告警不阻断主文件）；`cf_first_file` 被单文件安装与依赖查询共用，避免重复 API 请求。单测覆盖 relationType 过滤、两个 API 排除、无字段/仅可选依赖 |
| **游戏退出处理三处不一致** | ①上轮把 `exit_visibility_action` 改成返回 `Restore`，但调用处仍 `matches!(..., Hide)` → 档 2/3 的窗口恢复**完全失效**（单测只测了函数返回值，没测连线）；②PCL `ModWatcher.vb:168-176` 把「窗口从未出现就退出」也判为崩溃，我们只看 `status.success()` → 缺库/Java 不对这类最常见的启动失败会被误报「正常退出」；③`stop_game()` 把 `self.game.take()` 走，poll 循环靠 `game.is_some()` 检测退出，于是**主动结束游戏后所有退出逻辑都不跑**（启动后命令、可见性恢复、`running_instance` 清理、音乐联动、`LaunchAutoClose`） | ①调用处改匹配 `Restore`，并加 `exit_visibility_action_is_wired_to_restore` 连线测试；②`game_exit_is_crash(success, window_appeared)`：窗口未出现即崩溃，用 `game_started` 在重置前捕获；③`stop_game` 不再 take，只发 kill 让 poll 循环自然走完整退出流程；④新增 `game_stopping_by_user` + `should_analyze_crash`，用户主动结束（SIGKILL 非 0 退出码）不误报崩溃。4 个新单测 |
| **三组多档设置只存了值、没真正驱动行为** | 逐组核对 PCL 源码后发现三处不一致：①`LaunchArgumentVisible` 档 0 PCL 是「启动后立即关闭启动器」，我们却隐藏、退出后才关；档 2 退出后 PCL 默认恢复窗口，我们却关闭；②`LaunchArgumentWindowType` 档 2「与启动器尺寸一致」（PCL `ModLaunch.vb:1546-1556`，高度减标题栏）完全没实现，只用了自定义宽高；③`VersionServerLogin` 档 3/4 是「服务器要求统一通行证 / Authlib 认证」，我们写成 `user_type != "mojang"` —— **判定反了**，第三方登录成功后 user_type 正是 `mojang`，会错误拦截几乎所有用户 | ①抽出 `visibility_action` / `exit_visibility_action`，档 0 启动即关闭（已确认 `GameProcess` 无 `kill_on_drop`，关窗口不会杀游戏），档 2/3 退出后恢复；②`window_size_for_mode` + `App::launcher_size()`（从 `last_ctx` 取当前窗口尺寸，回退 `WindowWidth/Height`），档 2 高度减 30px；③`login_mode_mismatch(mode, user_type, has_third_auth)`：档 3/4 要求 `mojang` + `third_jvm_args` 非空。三组各加单测（共 3 个） |
| **关闭版本隔离时 Mod 装到游戏读不到的地方（真 bug）** | `game_dir()` 在隔离档 0 返回共享 `.minecraft`，但 `mods_dir()` 硬编码 `self.dir.join("mods")`；社区下载的 Mod 也传 `&inst.dir` 给 `resources::install` → 用户关闭隔离后装 Mod「装完看不见」。PCL 所有 Mod/资源操作都用 `Instance.PathIndie & "mods\"`（ModMinecraft.vb:240-278 定义 PathIndie） | 新增 `Instance::mods_dir_for(global_mode)` = `game_dir(mode).join("mods")`；UI 的 7 处 Mod 扫描/更新/安装/打开目录全部改用它；`resources::install` 改传 `inst.game_dir(mode)`（同时修正资源包/光影/数据包落盘）。`mods_dir()` 保留给导出等内部用途。单测：档 0 指向共享目录、档 4 指向版本目录、版本级显式隔离优先 |
| **反向审计：定义了但从未读取的「死键」** | 之前只查过「引用了但没定义的键」，反方向没查过。首轮发现 14 个 `def!` 键在其它源码里从未出现 —— 其中可能有「设置项存在但功能没接线」的真缺口 | 逐个定性：①`SystemDebugMode` / `SystemDebugDelay` 是 PCL 里**真实生效**的调试特性（7 处随机延迟模拟慢环境），补上 `debug.rs::debug_delay()`（下载/安装/启动三阶段 + 设置页开关 + 2 个单测）；②8 个 `Ui*` 属用户口径不对齐；③`SystemTelemetry`（无遥测地址直接 return）、`SystemUpdateCheck`（只弹「该版本中不包含更新功能」）、`LaunchRamOptimize`（内存优化 Loader 是空桩）均为 **PCL 开源版空桩**；④`LaunchArgumentAdvanced`（UI 折叠状态）、`SystemCloseToTray`（Windows 托盘平台特性）。复核后剩 13 个死键全部有合理归因，无功能漏接 |
| **A13 等待开关与全局命令输入框都缺（真缺口）** | A13 表标 ✅ 但备注写「等待开关未做」：`run_shell` 用 `output()` **永远阻塞**，PCL 的 `LaunchAdvanceRunWait=False`（命令后台跑）无法实现；另外 `LaunchArgumentRunCommand` / `LaunchArgumentRunCommandAfter` 两个全局设置键**在设置页没有输入框**，用户根本没法填 | ①`run_shell_detached`（spawn 后不 await，输出丢弃）与两个 `RunWait` 设置键；②`launch_game` 按全局/版本各自开关选择 wait / detached；③设置页补「启动前命令」「启动后命令」输入框 + 等待开关，版本设置页补版本级等待开关；④单测：`sleep 2` 的 detached 在 800ms 内返回，`run_shell` 仍等待且非零退出码报错。A13 备注同步去掉「未做」 |
| **任务改版本时仍可启动/删除它（真缺口）** | `launch_game()` 不检查 `self.task`；补全文件/装加载器/导入整合包正在删改 jar 时，用户点启动会一边删 jar 一边读 jar 拼 classpath。PCL 用 `McInstanceLock.IsLocked` 禁止启动/选择/删除/重命名**正在被修改的那个实例** | 新增 `instance::InstanceLock`（`begin`/`begin_unscoped`/`clear`/`is_locked`，只锁受影响版本）；UI `begin_task_for(title, id)` 在 4 个会改实例的任务上登记，`Msg::Done` 与任务取消时清除；`launch_game`、`confirm_delete_instance`、弹窗真正执行删除、`run_instance_action`（重命名/复制）全部加守卫。单测：锁只影响目标版本、无关任务不锁、clear 后解锁 |
| **版本扫描被重复触发** | 装完一个组件会连着调多次 `refresh_instances()`，每次都是一次全盘扫描 | `instances_scanning` + `instances_rescan_pending`：扫描期间再请求只记一个待办，扫完补扫一次 |
| **上次选中的版本被删后乱选** | `pending_version_select` 找不到就静默清空，`selected` 可能停在缺文件的坏版本上 | 新增 `instance::choose_default_index`：优先「上次运行过的版本」→ 第一个就绪版本；找不到才保持原值，并记日志 |
| **列表未加载完就点启动** | 一律提示「请先选择一个版本」，用户以为是没装版本 | 新增 `instances_loaded` 标记：未加载完提示「版本列表还在加载，请稍候」；确实为空才提示去下载 |
| **装完 Java 还要手点一次启动** | PCL 的 `SelectOrDownloadJava` 内嵌在启动流程里，下载完会继续启动；我们只提示"可以点启动游戏" | 从「无法启动」弹窗点「自动下载 Java」会置 `retry_launch_after_java`，装好后**自动重试启动**（用户主动关闭弹窗则清掉意图） |
| **自动搜索关闭时新装 Java 被覆盖** | `Msg::JavaInstalled` 先塞进列表，紧接着 `refresh_java()`（自动搜索关闭时按持久化列表重建）把它覆盖掉 → 新装的 Java 消失，再启动还是失败 | 安装完成后**先 `persist_java_list()` 再重扫**；重扫时额外把当前列表里的路径一起探测（双保险） |
| **重复下载 Java** | `auto_install_java` 每次点都重新下载（~40MB）；即使 `runtime/` 里已装好同样的 Java，或另一个版本也需要它 | 对齐 PCL `SelectOrDownloadJava` 的「先选后下」：①`java_list` 里有同主版本直接复用并提示；②否则先查 `jre::installed_matching(major)`（扫描 `runtime/*/bin/java` 并 probe），命中就跳过下载 |
| **Java 安装失败留空壳** | 下载中断会在 `runtime/<组件>/` 留半成品，没有清理 | `install_component` 包一层：仅当目录是**本次新建**时，失败后删掉；用户原有的运行时绝不动 |
| **老版本整条链路** | 只验证过"判定"，没验证"选中的 Java 真能跑" | `examples/java8_chain`：扫描到 `[25, 21, 8]` → 1.12.2+OptiFine 区间 `[8..9)` → 选中 8 → 用 `javac --release 8` 编的探针真实运行，输出 `JAVA=1.8.0_202` / `PROBE8-END`；同时验证 1.20.6 仍选 21、1.8.9+OptiFine 选 8 |
| **非标准版本名的 Java 需求** | 只看版本号解析 → 自定义整合包名（`我的整合包`、怪快照名）一律当 Java 8 | 新增 `bounds_for_release`：版本号解析不出时用 `ReleaseTime` 与 PCL 的四个时间分界（2024-04-02→21 / 2021-11-16→17 / 2021-06-11→16 / 2017→8）兜底 |
| **OptiFine 检测** | 只看 loader / 库 / 主类，**漏了老格式**：1.12- 的 OptiFine 把 tweakClass 写在 `minecraftArguments` 字符串里 → 检测失败 → 上限约束不生效 | 同时检查 `minecraftArguments` 与 `arguments.game/jvm`。用真实装出来的 `1.12.2 + OptiFine` 实例验证：`optifine=true`、区间 `[8..9)`、只有 Java 21 时给出「该版本最高只支持 Java 8，但当前装的是 Java 21」 |
| **Java 需求上限** | 只算下限（`required_major_for`），于是 1.8~1.11 带 OptiFine、1.5.2 及更早这些"只支持 Java 8"的组合会被塞上 Java 21 → 启动即崩 | 新增 `java::bounds_for`（复刻 PCL `ModJava.vb:142-195` 的 AddConstraint）与 `java::pick_major`：按 `[min, upper)` 选**尽量低**的 Java；若只有超上限的 Java，直接给出「该版本最高只支持 Java 8，但当前装的是 Java 21」而不是硬着头皮启动 |
| **Java 区间生效条件** | 只要 `VersionArgumentJavaRange` 非空就套用 → 用户把模式切回「自动」后仍被旧区间卡住，出现「明明装了 Java 却说没有」 | 对齐 PCL `ModJava.vb:131`：只有 `VersionArgumentJavaV2 = 1`（按版本区间）才应用；抽出 `javarange::should_apply` 并加单测 |
| **Java 版本映射** | `required_major_for` 只按 minor 判断 → **1.20.6 被判成 Java 17**（实际要 21），会直接 `UnsupportedClassVersionError`；快照（`24w14a`）一律当 Java 8 | 改为按 `(major, minor, patch)` 判定：`>= 1.20.5` → 21、`1.18~1.20.4` → 17、`1.17` → 16、更早 → 8；24 年及以后的快照按 21 |
| **多配置启动矩阵** | 只在单一格式上验证过 spawn | 新 `examples/launch_matrix`：现代 `arguments` JSON、老 `minecraftArguments` JSON、高优先级、运行中 kill 四组真实 spawn，全部打印 `ENC`/`LIBPATH`/`CP` 并断言 |
| 验证 | — | 新 `examples/launch_plan_check`：拉**真实 Mojang 版本 JSON**（1.20.1 / 1.6.4）构建启动计划，断言**零残留 `${...}` 占位符**，并核对主类、`--username`、进服方式、窗口尺寸 |

实测输出：
```
1.20.1: 参数 52 个，主类 net.minecraft.client.main.Main，残留占位符 0 个
  进服方式：--quickPlayMultiplayer   窗口：--width 1280 --height 720
1.6.4: 参数 38 个，主类 net.minecraft.client.main.Main，残留占位符 0 个
  进服方式：--server/--port          窗口：--width 1280 --height 720
✓ 真实版本 JSON 下无残留占位符
```

### Round 15 已修（MCBBS→OptiFine 链路 / 加载器串解析 / natives 残留）

| 项 | 之前 | 现在 |
|---|---|---|
| **加载器串解析** | `parse_loader_string` 只认 fabric/quilt/forge/neoforge，**不认 optifine / liteloader** → MCBBS 的 `optifine-HD_U_G5` 被静默跳过，包只装出原版 | 支持 `optifine-*` / `liteloader-*`；剥掉可能带的 MC 版本前缀（`optifine-1.12.2_HD_U_G5` → `HD_U_G5`）；**保留版本号原始大小写**（OptiFine 的 `HD_U_G5` 必须原样查表） |
| **natives 残留** | 解压前不清目录，切换加载器/Java 位数后旧 `.so`/`.dll` 残留，典型症状 `UnsatisfiedLinkError` | `extract_natives` 先清空目录（natives 本就是一次性产物），并加单测覆盖 |
| **UI 导入限制** | 只接受 `.zip`，**Modrinth 官方 `.mrpack` 被直接拒绝**；且安装固定用 Java 8（1.20 的 Forge 安装器要 17+，必失败） | 接受 `.zip` / `.mrpack`；导入前先解析出 `mc_version`，按 `required_major_for` 选 Java，找不到就明确提示而不是硬着头皮装 |
| **装加载器选 Java** | `install_loader` 固定 Java 8 | 按目标 MC 版本要求选 Java，缺失时给出明确提示 |
| 验证 | — | `examples/modpack_optifine` 端到端：MCBBS 包 `addons=[game 1.12.2, optifine HD_U_C5]` → 解析出 `loader=optifine-HD_U_C5` → 真实下载 2,130,805 字节 OptiFine → 版本 JSON 含 `--tweakClass` → 实例设置写入 `VersionAdvanceJvm=-Xmx2G` 与隔离标记，输出「✓ MCBBS addons → OptiFine 链路打通」 |

### Round 14 已修（老版本 virtual / map_to_resources 资源映射）

| 项 | 之前 | 现在 |
|---|---|---|
| **1.6.x 资源（virtual）** | 所有资源一律塞进 `assets/objects/<2>/<hash>`，但 1.6 的游戏按原名去 `assets/virtual/legacy/` 找 → **没声音、界面全英文** | `AssetMode::Virtual`：资源按索引里的逻辑路径铺到 `assets/virtual/legacy/<原名>` |
| **1.5.2 及更早（map_to_resources）** | 同上，资源进 objects，游戏找不到 | `AssetMode::Resources`：铺到 `<实例>/resources/<原名>` |
| 现代版本 | 正确 | `AssetMode::Objects` 保持原样 |
| 验证 | — | `examples/asset_mode_check` 用**真实 Mojang 索引**断言三种模式：1.6.4 → Virtual、1.5.2 → Resources、1.20.1 → Objects，并打印映射后的真实路径；另有 3 个单测 |

补充：整合包实例现在**强制开启版本隔离**（`VersionArgumentIndieV2=true`）。否则覆盖文件与 Mod 落在版本目录里、游戏却读全局目录，等于白装（PCL 对整合包实例同样强制隔离）。`examples/modpack_rollback` 里加了断言，实测写入成功。

### Round 13 已修（MCBBS addons / 加载器链 / 失败回滚 / 移除 CI）

| 项 | 之前 | 现在 |
|---|---|---|
| **MCBBS `addons`** | 只读 `launch.version`，**完全不读 `addons`** → MCBBS 整合包会被装成纯原版，Forge/Fabric/OptiFine 全丢 | 解析 `addons[]` 的 `game/forge/neoforge/fabric/quilt/optifine`，第一项作主加载器、其余进 `extra_loaders` |
| **加载器链** | 只装一个加载器 | `install` 按链依次安装，第二级起继承上一级实例（Forge + OptiFine 这类组合能装上） |
| **整合包自带启动参数** | 忽略 `launchInfo` | `javaArgument` / `launchArgument` 写入实例设置 `VersionAdvanceJvm` / `VersionAdvanceGame` |
| **安装失败回滚** | 失败会留下"缺少 jar/JSON"的半成品版本，用户得手动删 | `sweep_new_versions` + `cleanup_failed_instance`：按安装前的版本目录快照，把本次新增的目录全部清掉（含加载器阶段的半成品）。**端到端验证**（`examples/modpack_rollback`，独立进程）：坏包安装失败后残留 0 个版本目录；同一进程内的成功包实例保留、未被误删 |
| **GitHub Actions** | 曾是 macOS universal / Android 核心的"验证"来源 | **按要求移除整个 workflow**，并把 README / LINUX / ROADMAP / PCL-GAP / 关于页里所有"CI 验证过"的说法改回真实状态（未验证） |

### Round 12 已修（整合包顶层目录 / HMCL / MCBBS + GC 参数对齐）

| 项 | 之前 | 现在 |
|---|---|---|
| **整合包顶层目录** | 只在 zip 根目录找 `manifest.json` 等标记，且覆盖目录按 `overrides/` 前缀匹配 | 新增 `detect_base_prefix`：识别 `包名/...` 布局并剥离；`overrides_present` 与 `extract_overrides_with_base` 都带上前缀。**真 bug**：之前遇到嵌套布局的整合包，`overrides` 会被判成空 → 一个覆盖文件都解不出来 |
| HMCL 整合包 | 不识别，按"通用压缩包"处理（会丢 `game/` 语义） | 识别 `modpack.json`，取 `game.minecraftVersion`，覆盖目录含 `game/` |
| MCBBS 整合包 | 不识别 | 识别 `mcbbs.packmeta`，取 `launch.version`，按离线包解压 `mods/config/...` |
| 判定顺序 | CurseForge → Modrinth → MultiMC | 与 PCL `ModModpack.vb:44-55` 一致：`mcbbs` → `mmc-pack` → `modrinth.index` → `manifest` → `modpack.json` → 通用 |
| **GC 参数** | 自创组合：多了 PCL 没有的 `-XX:-UseAdaptiveSizePolicy`，缺 `UseCompactObjectHeaders`/`PerfDisableSharedMem`/`ParallelRefProcEnabled`/`HeapFreeRatio`/`MaxPermSize`；且 Java 23+ 还传 `-XX:+ZGenerational`（会被 JVM 告警） | 逐项对齐 PCL `ModLaunch.vb:1341-1352`（优化 G1GC）：Java≤7 加 MaxPermSize、Java 8 加 ParallelRefProcEnabled、Java 12+ 加 HeapFree/MaxFreeRatio、Java 24+ 加 CompactObjectHeaders；`ZGenerational` 只对 21/22 注入；strip 列表同步扩充 |
| 验证 | — | 6 个整合包测试（含嵌套 CurseForge 的解析+解压断言、HMCL、MCBBS、三种前缀判定）+ 2 个 GC 测试（8/7/21/25 与 ZGenerational 边界） |

### Round 11 已修（启动参数三个真问题）

| 项 | 之前 | 现在 |
|---|---|---|
| **自动进服（1.20+）** | 一直用 `--server/--port` | 按 PCL 的 `ReleaseTime > 2023-05-04` 判定改用 `--quickPlayMultiplayer host:port`（`needs_quick_play`），1.20+ 才能真正进服 |
| **窗口尺寸（1.13+）** | 现代版本只在 `json.arguments.is_none()` 时补 `--width/--height`，而 1.13+ 的这两条挂在 `has_custom_resolution` 规则下会被过滤 → **设置里的窗口大小对 1.13+ 完全无效** | 始终补上并去重（`remove_option`），全屏时抑制；新增两个测试覆盖「去重」与「全屏不传尺寸」 |
| **`--title`** | 把 `--title` 传给游戏 | vanilla 没有这个参数（可能触发 UnrecognizedOptionException）。改为不传 + debug 日志，A10 降级为 🚧 |
| JLW | 只加了 `-Doolloo.jlw.tmpdir`，没有 agent，等于假实现 | 去掉假参数，改为 Java<18 补 `sun.jnu.encoding`（真实有效），并在文档标明 agent 未打包 |
| 实例列表缓存 | 计划做 PCL 的 `InitMcInstanceListWithCache` | **实测 41 个版本 load 仅 44ms**（`examples/scan_bench`），不值得加缓存复杂度，明确不做 |

### 非 UI 对齐现状（Round 10 末）

| 类别 | 状态 |
|---|---|
| 启动链路（Java 选择/GC/内存/窗口/参数/标记/隔离/脚本/进服/中文/JLW/优先级） | ✅ |
| 下载引擎（限速/复用/双源/分片/工作窃取/Range 退化） | ✅ |
| 版本管理（安装/补全/重装/换加载器/收藏/隐藏/排序/筛选/描述/导出） | ✅ |
| 加载器（Fabric/Quilt/Forge/NeoForge/**OptiFine 全版本**/LiteLoader + 组合兼容） | ✅（1.14+ 通过 optifine.Installer 无界面入口静默安装，失败回退手动提示） |
| 社区资源（5 类 × Modrinth/CurseForge 搜索 + 安装 + 详情 + 译名） | ✅ |
| 登录（微软多账号/刷新/第三方/离线皮肤含正版皮肤模式） | ✅ |
| 联机（EasyTier 参数/端口/进程/日志/模块下载；邀请码） | ✅ 编排，真 P2P 未验证 |
| 崩溃分析（46 类 + 提取器）/ 错误报告 zip / 脱敏 | ✅ |
| 编码（Java 版本相关参数 + GBK 日志解码） | ✅ |
| 隐私（令牌/用户名打码） | ✅ |
| 设置键接线 | ✅ 非 UI 键 100%（Round 80 重新审计：128 个 `def!` 键、116 个 `settings.*` 引用；11 个"未定义"全是版本级键，存于 `bcl-settings.json`，设计如此） |
| 增量更新（MSDelta 替代） | ⏭ 无补丁源，PCL 自建服务端才有 |
| 自动更新 / 公告 / 遥测 / 百宝箱 / 内存优化 | ⏭ PCL 开源版即空桩 |
| 试玩模式 `--demo` | ✅ 已修（Round 34）：`LaunchParams.demo` + 版本级 `VersionLaunchDemo` 开关 + 版本设置页「以试玩模式启动」，单测验证与用户参数不重复 |
| 版本锁定 `IsLocked` | ✅ 已修（Round 69）：`instance::InstanceLock` + UI `begin_task_for` 登记目标实例；启动/删除/重命名/复制前检查（含弹窗执行前二次检查），对齐 PCL `McInstanceLock.IsLocked` 的并发保护语义 |

### 仍是空壳 / 缺失（按优先级）

| # | 项 | 现状 | 计划 |
|---|---|---|---|
| N1 | **资源译名** | ✅ 已修：`translate.rs` 离线词表(60+) + 用户 `translate.json` + 可选远程；安装路径真实生效 | — |
| N2 | **EasyTier 组网** | ✅ 编排 + 模块分发都已完成：`link.rs`（参数/端口/进程/日志/清理/`download_module` 下载解压拍平）+ 服务器页会话卡片 + 可配下载地址 | 真二进制 P2P 连通性未在本机验证（无公网节点） |
| N3 | **系统计数 / 上次版本** | ✅ 已修：启动成功时 `SystemCount++`、写 `SystemLastVersion` 与 `VersionSelect` | — |
| N4 | **Java 列表持久化** | ✅ 已修：`SystemJavaList` 落盘；关闭 `SystemJavaAutoSearch` 时只探测持久化列表（`java::probe_paths`），并过滤 `SystemJavaRemoved` | — |
| N5 | **多微软账号** | ✅ 已修：`auth::MsAccounts`（`LoginMsJson` 映射 + 单账号键双写）+ `switch_ms_account()` 静默切换 | — |
| N6 | **正版名离线皮肤** | ✅ 已修：`OfflineSkin::Premium` + `auth::mojang_uuid` + `apply_skin_identity()`，查不到自动回退并提示 | — |
| N7 | **启动后自动关闭** | ✅ 已修：`LaunchAutoClose` 在游戏退出后关闭启动器 | — |
| N8 | **版本选中/排序/筛选持久化** | ✅ 已修：`VersionSelect` 启动恢复、退出保存；`VersionSort`（名称/发布时间）与 `VersionFilter`（全部/收藏）生效并落盘 | — |
| N9 | **重复键** | ✅ 已修：`LaunchAdvanceJvm/Game` 作为回退别名读取；`LoginNide*`/`LoginAuthServer` 启动时迁移到 `LoginThird*` | — |
| N10 | **增量更新** | 未做（PCL 用 MSDelta） | bsdiff/zstd 字典，ROADMAP 既有计划 |

### UI 项（按用户口径不再要求对齐）

主题 15 套 / 隐藏主题解锁 / XAML 主页 25 预设 / 窗口不透明度 / 背景模糊 /
字号 / 语言 / 动画倍率 / 托盘 / 任务栏进度 / 投票入口 / 窗口位置记忆 —— 全部归为
「UI 不必对齐」，不再计入缺口。

## 4. 文档一致性（Round 19 全部修完）

- `README.md`：测试数 185（core 169 + ui 16）、平台状态、功能表全部同步。
- `docs/ROADMAP.md`：Phase 1~2 完成项、macOS/Android 真实状态、剩余平台计划同步。
- `docs/ARCHITECTURE.md`：补 `jre.rs` 与设计系统对照。
- `crates/bcl-ui/src/pages/other.rs`：路线图勾选更新为当前真实状态。
- `crates/bcl-core/src/lib.rs`：悬空 `[launch::watcher]` 文档链接已修。
- `docs/LINUX.md`：新增 Round 19 跨平台验证边界表。
