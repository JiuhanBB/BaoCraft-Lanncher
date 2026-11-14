# BCL 路线图

## 目标平台

| 平台 | 状态 | 说明 |
|---|---|---|
| **Windows** | 🚧 未验证 | 有 `#[cfg(windows)]` 代码分支；本机缺 mingw 工具链，`cargo check --target x86_64-pc-windows-gnu -p bcl-core` 实测因 `ring` 的 C 代码失败。**完整构建与真机运行均未验证**，不能称「可用」 |
| **Linux** | ✅ 可用 | 当前开发环境，已验证编译/运行/下载 |
| **macOS** | 🚧 有代码分支、未验证 | `paths.rs` / `java.rs` 有 macOS 分支；缺编译环境、真机、签名、Retina |
| **Android** | 📋 计划 | 需 NDK 才能编译；UI 后端与 JRE 分发待接入 |
| **iOS** | 📋 计划 | 同上，但 App Store 政策与 JVM 沙箱限制是主要障碍 |

> 核心库 `bcl-core` 完全不依赖 UI，也不直接调用任何平台 API——
> 所有平台相关逻辑都收敛在 `paths.rs` / `java.rs` / `launch.rs` 三个文件的 `#[cfg]` 分支里。
> 这是后续能扩到移动端的前提。

---

## 阶段

### Phase 1 · 桌面可用（已完成）

- [x] 加载器框架（`Task` / `TaskGroup` / `CancelToken`）
- [x] 设置系统（73 个设置项，JSON 持久化，实例级覆盖并真正生效）
- [x] 多源下载引擎
  - [x] 多文件并发（`Semaphore`）
  - [x] 单文件分片（`Range` 请求 + 定位写入）
  - [x] 断点续传（`.bclpart.json` 记录分片进度）
  - [x] 多源回退与竞速
  - [x] 已存在文件复用（跨 `.minecraft` 目录按相对路径 + SHA1 匹配）
  - [x] SHA1 校验
- [x] 原版安装（jar / libraries / natives / assets）
- [x] 版本 JSON 解析、`rules` 求值、`inheritsFrom` 合并
- [x] 启动参数拼装（`arguments` 与 `minecraftArguments`）
- [x] 进程启动、日志流式读取、退出检测
- [x] 跨平台 Java 探测
- [x] 离线 / 微软登录
- [x] 实例扫描与状态判定
- [x] Mod 扫描（Fabric / Quilt / Forge / NeoForge）、启停、删除
- [x] 崩溃分析（9 类规则）
- [x] egui 界面：概览（仪表盘）/ 启动 / 版本 / 下载 / 服务器 / 设置 / 其他
- [x] Mojang Java 运行时自动下载（PCL `SelectOrDownloadJava`，含 Java 25）
- [x] 智能 GC 5 策略 + Java 版本自动降级 + 清除旧 GC 参数
- [x] 版本清单 4 档筛选（正式/快照/预发布/远古/愚人节）
- [x] 版本隔离 5 档 + 单版本覆盖；Java 版本区间表达式
- [x] 导出启动脚本；自动进服；游戏自动中文；Log4j 漏洞防御
- [x] 版本列表源与文件下载源分离；多 `.minecraft` 目录复用
- [x] Material You 动态色板（OKLCH 手写色板生成，6 组种子色可换）
- [x] 底部任务面板（可拖拽、三档吸附、实时速度曲线）
- [x] 深色 / 浅色主题（同一套色板算法，两套 tonal 映射）

### Phase 2 · 功能补齐

- [x] Fabric 安装器（走 meta 官方 profile，自动继承父版本）
- [x] Forge / NeoForge 安装器（调用官方 installer `--installClient`）
- [x] Quilt 安装器
- [x] 整合包导入（CurseForge / Modrinth / MultiMC / 通用压缩包，支持拖拽）
- [x] Modrinth 搜索与一键安装（含必需前置解析）
- [x] 五类社区资源统一搜索（Mod / 整合包 / 数据包 / 资源包 / 光影）
- [x] CurseForge 搜索（`CURSEFORGE_API_KEY` 环境变量，无 key 优雅降级）
- [x] Mod 更新检查（`version_files/update` 批量哈希比对 + 一键更新）
- [x] 版本复制 / 重命名 / 导出 zip
- [x] 多账号管理与快速切换（离线账号历史 + 下拉切换）
- [x] 微软设备码登录 UI + 自动复制代码/打开网页
- [x] 微软令牌 V2 缓存、启动恢复与过期静默刷新
- [x] PCL 式自动内存分配（四阶段算法）与手动非线性档位
- [x] PCL 替换标记系统（30+ 标记 + `{setup:KEY}` + 自定义变量）
- [x] 窗口模式 / 启动器可见性 / 进程优先级 / 窗口标题 / 自定义信息
- [x] 微软设备码登录 UI
- [x] 下载限速（PCL 式 42 档，共享虚拟时钟令牌桶）
- [ ] 增量更新（替代 MSDelta，考虑 bsdiff 或 zstd 字典）

### Phase 3 · macOS

- [ ] 在 macOS 上编译验证（需要 macOS 机器）
- [x] `paths.rs` 的 macOS 分支核对（`dirs::data_dir` → `~/Library/Application Support`）
- [x] Java 探测路径核对（`/Library/Java/JavaVirtualMachines`，`java.rs` macOS 分支）
- [ ] natives 分类器核对（`natives-osx`，注意 Apple Silicon 的 `natives-macos-arm64`）
- [ ] `.app` 打包与签名
- [ ] Retina 缩放适配

### Phase 4 · Android

- [ ] `bcl-core` Android 目标编译验证（需要 NDK；UI 后端仍待接入）
- [ ] 触摸交互适配（点击热区、滚动手势）
- [ ] 窄屏布局（底部导航替代左侧栏）
- [ ] 内置中文字体（系统字体不一定有 CJK）
- [ ] 存储权限与 Scoped Storage（`Android/data` 访问限制）
- [ ] JRE 分发（Android 不能依赖系统 Java，需要打包 JVM 或改用其他方案）
- [ ] 后台保活与通知

> Android 最大的不确定性是 **JVM**：Minecraft Java 版需要真正的 HotSpot 兼容运行时。
> 可行路径是把 PojavLauncher 那套 JRE 打包方案接进来，工作量不小。

### Phase 5 · iOS

- [ ] 评估可行性（App Store 禁止下载并执行代码，JIT 受限）
- [ ] 侧载 / 自签方案
- [ ] 与 Android 共享 JRE 方案

> iOS 是五个平台里最不确定的。即使技术可行，也很难通过 App Store 审核。
> 计划里保留，但不作为近期目标。

---

## 已知技术债

| 位置 | 问题 | 计划 |
|---|---|---|
| `download.rs` | 单文件分片固定切 N 份，没有按实时速度动态加线程（PCL 有） | Phase 2 |
| `download.rs` | 没有限速 | Phase 2 |
| `launch.rs` | 没有窗口模式（全屏/窗口化）参数处理 | Phase 2 |
| `meta.rs` | `rules.features` 全部按 `false` 处理 | 低优先级 |
| `install.rs` | 资源文件走 `objects/`，没有处理 `virtual/legacy` 映射 | 影响 1.6 以前版本 |
| `loaders.rs` | Forge installer 的输出只在失败时回显尾部 12 行 | 可加实时日志流 |
| `config.rs` | 敏感项明文存储（仅在日志里打码） | 考虑接系统钥匙串 |
| `modpack.rs` | CurseForge 走 download 端点，依赖官方重定向 | 观察稳定性 |
| 音乐 | 需要音频后端（rodio/cpal），Linux 上要求 `libasound2-dev`。当前环境缺该库，接进来会直接编译失败，故暂缓 | 改为可选 feature |
| `widgets.rs` | 圆角走 `rect_filled` 的圆锥圆角，还不是 iOS 那种连续曲率超椭圆 | 需要自己写三角化，计划后续 |
| `server.rs` | ~~不解析 DNS SRV 记录~~ 已实现（纯 Rust UDP DNS），`2b2t.org` 这类走 SRV 的服务器需要手填真实地址 | 接 `hickory-resolver` |
| 联机 | 只做了服务器列表 + Ping，PCL 的 EasyTier P2P 组网未实现 | 需打包外部二进制，跨平台成本高 |
