# BCL · BaoCraft Lanncher

一个用 **Rust** 重写的跨平台 Minecraft 启动器，参考 [PCL（Plain Craft Launcher）](https://github.com/Meloong-Git/PCL) 的设计与交互，界面与游戏功能保持一致，同时补上 PCL 缺少的跨平台能力。

```
Windows 🚧(仅 #[cfg] 分支，完整构建/真机未验证)   Linux ✅(真机验证)   macOS 🚧(有代码分支，未验证)   Android 📋   iOS 📋
```

![仪表盘](docs/screenshots/dashboard.png)

## 为什么会有这个项目

PCL 是 VB.NET + WPF 写的，这套技术栈被牢牢钉在 Windows 上：注册表、`user32.dll`、`shell32.dll`、MSDelta 补丁、`My.Computer`…… 详见 [docs/LINUX.md](docs/LINUX.md)（里面逐条列出了 12 类硬依赖，附 PCL 源码行号）。

BCL 把 PCL 的**逻辑**搬到了 Rust：同一套加载器抽象、同一套多源下载、同一套启动流水线、同一套设置系统，但底层换成跨平台的实现。

## 功能状态

| 模块 | 状态 | 说明 |
|---|---|---|
| 下载引擎 | ✅ | 多文件并发 + 单文件分片 + 断点续传 + 多源竞速 + 已存在文件复用 + SHA1 校验 |
| 原版安装 | ✅ | jar / 依赖库 / natives / 资源索引 / 资源对象，全部 SHA1 校验 |
| 启动 | ✅ | `arguments` 与 `minecraftArguments` 双支持、变量替换、实时日志、进程监视、启动前/后自定义命令 |
| 实例管理 | ✅ | 扫描、状态判定、`inheritsFrom` 继承、独立设置、复制 / 重命名 / 导出 zip |
| Java 探测 | ✅ | 环境变量 + PATH + 各平台常见目录递归扫描；按版本 JSON 的 `javaVersion` **和 jar 的 class 版本**取较高者；缺版本时拦住并**自动下载 Mojang 官方运行时**（Java 8/16/17/21/25，真实下载验证通过） |
| 智能 GC | ✅ | 5 档策略（ZGC / 分代 ZGC / G1 / 不指定 / 调优 G1），按 Java 版本自动降级，注入前清除冲突参数 |
| 实例级设置 | ✅ | RAM / Java / JVM / 游戏参数 / GC / 启动命令独立生效，版本命令在全局之后执行 |
| 全局限速 | ✅ | PCL 式 42 档非线性限速，所有并发流共享总额度（令牌桶） |
| 跨目录复用 | ✅ | 其它 `.minecraft` 目录按相对路径 + SHA1 复用，免重复下载 |
| 账号 | ✅ | 离线（`OfflinePlayer:` MD5）；微软设备码登录（XBL→XSTS→MC），界面内完成授权 |
| Mod 管理 | ✅ | Fabric / Quilt / Forge / NeoForge 元数据解析、启用禁用、删除 |
| Modrinth 搜索 | ✅ | 按实例的游戏版本 + 加载器筛选，一键安装并自动补必需前置 |
| Mod 更新检查 | ✅ | 批量哈希比对，一键更新全部（38 个里查出 7 个的场景实测通过） |
| 皮肤 | ✅ | 头像自动获取（minotar → crafatar 回退），离线账号走首字母占位 |
| 多账号 | ✅ | 保存最近 8 个离线账号，下拉即切 |
| 崩溃分析 | ✅ | 异常退出自动分析 `crash-reports/` 与 `latest.log`，9 类规则 + 建议，可复制/存档 |
| 联机 | ✅ | 服务器列表 + 官方 Server List Ping（纯 Rust），一键 `--server` 进服 |
| 加载器安装 | ✅ | Fabric / Quilt 走 profile JSON；Forge / NeoForge 跑官方 installer |
| 整合包 | ✅ | CurseForge / Modrinth / MultiMC / 通用压缩包，拖进窗口即导入 |
| EasyTier 组网 | ✅ 编排 | 邀请码/端口/参数/进程/日志/模块下载解压已实现；本机无 EasyTier 二进制，真 P2P 互通未验证 |
| macOS / Android / iOS | 📋 | 见 [docs/ROADMAP.md](docs/ROADMAP.md) |

## 验证记录

> 下面是**历史快照**（早期环境的输出，数字与版本号可能已变化）。
> 当前可复现的验证请用 `./scripts/verify.sh --all`；真实启动看
> `launch_real`（原版 1.12.2 / 1.20.1）、`launch_forge`（Forge+OptiFine）、
> `launch_fabric`（Fabric）三个例子，它们都自建 fixtures，不依赖已有实例。

不是"能编译"，是跑过真实网络的：

```
$ cargo run -p bcl-core --example smoke
[1] 多源竞速 → 1.32s 拿到版本清单，922 个版本
[2] 分片下载 → 278 KB / 407ms / 667 KB/s
[3] SHA1 校验 → 命中已存在文件，跳过 1 个
[4] 错误 SHA1 → 如预期被拒绝
[5] 取消 → 正确返回「已取消」

$ cargo run -p bcl-core --example plan
1.21.4   文件 4111 个，共 495.2 MB，带校验 4111 个
1.20.1   文件 3652 个，共 699.5 MB，带校验 3652 个
1.16.5   文件 2666 个，共 383.6 MB，带校验 2666 个
1.12.2   文件 1344 个，共 172.8 MB，带校验 1343 个

$ cargo run -p bcl-core --example install -- 1.12.2
=== 安装成功 ===
耗时：25.7s（首次）/ 1.5s（全部命中缓存）
客户端 jar：true (9.7 MB)   natives：7 个 .so  依赖库：35 个  资源：123.4 MB
=== 启动参数预览 ===
状态：Ready，加载器：原版
主类：net.minecraft.client.main.Main
classpath：34 项

$ cargo run -p bcl-core --example loader -- 1.16.5 fabric
可用版本 255 个 → 选 0.20.1
=== 安装成功 ===  耗时 4.3s
1.16.5-fabric-0.20.1 · Fabric 0.20.1   Fabric   Ready
mainClass = net.fabricmc.loader.impl.launch.knot.KnotClient，classpath 50 项

$ cargo run -p bcl-core --example loader -- 1.16.5 forge
可用版本 136 个 → 选 36.0.0
=== 安装成功 ===  耗时 94s（installer 自己下了几百 MB）
1.16.5-forge-36.0.0 · Forge 36.0.0   Forge   Ready
mainClass = cpw.mods.modlauncher.Launcher，classpath 64 项

$ cargo run -p bcl-core --example modrinth -- 1.16.5 fabric sodium
搜索「sodium」→ 5 条结果 → 选 Sodium（2.4 亿下载）
=== 安装成功 ===  耗时 1.5s
sodium-fabric-mc1.16.5-0.2.0+build.4.jar (495.8 KB)

$ cargo run -p bcl-core --example launch_test -- 1.21.4
实例 1.21.4，状态 Ready，loader 原版
Java：Java 21.0.2 (Oracle Corporation)
主类 net.minecraft.client.main.Main，classpath 71 项
=== 启动 ===
  [20:31:42] [Render thread/INFO]: Setting user: BCLTester
  [20:31:42] [Render thread/INFO]: Backend library: LWJGL version 3.3.3+5
  [20:31:43] [Render thread/INFO]: Reloading ResourceManager: vanilla
=== 启动验证通过：游戏已进入初始化阶段 ===

$ cargo run -p bcl-core --example modpack -- /tmp/fo.mrpack --install
格式：Modrinth · 名称：Fabulously Optimized · 加载器：fabric-loader-0.13.3
文件：41 个，共 24.7 MB
=== 导入成功 ===  耗时 8.2s
Fabulously Optimized · Fabric   Ready        （41 个模组 + config/resourcepacks 覆盖）
```

关键点：

* **游戏真的起来了**：`Setting user` → `LWJGL 3.3.3` → `Reloading ResourceManager`，
  说明原版安装、classpath 拼装、JVM 参数、natives 加载在 Linux 上全部正确。
* 1.16.5 的 natives 解出来是 `liblwjgl.so` / `libopenal.so` / `libjinput-linux.so`，
  说明 `rules` 求值正确选中了 `natives-linux` 分类器。
* 这个过程里还抓出一个移植 bug：`-XX:G1NewSizePercent` 是实验参数，
  必须先 `-XX:+UnlockExperimentalVMOptions`，否则 JVM 直接起不来（PCL 原版也是这么排的）。

`cargo test --workspace` 共 311 个单元测试，`cargo clippy --all-targets -- -D warnings` 零警告。

## 界面

设计语言：Material You 动态色板（由一个种子色生成整套 tonal palette）+ iOS 式交互。
层级完全靠**同色系不同明度的表面**表达，不用边框；浮层用不透明"液态玻璃"面板
（egui 没有背景模糊，半透明会透字，所以玻璃内部合成到不透明色）；圆角统一走
`CornerRadius`，动效 0.10–0.22s。

| 仪表盘（实时连接统计） | 启动 |
|---|---|
| ![仪表盘](docs/screenshots/dashboard.png) | ![启动](docs/screenshots/launch.png) |

| 底部面板（可拖拽 · 三档吸附） | 深色主题 |
|---|---|
| ![底部面板](docs/screenshots/sheet.png) | ![深色](docs/screenshots/dark.png) |

| 版本管理 | 游戏版本下载 |
|---|---|
| ![版本](docs/screenshots/instance.png) | ![下载](docs/screenshots/download.png) |

| 模组加载器 | 模组（Modrinth 搜索） |
|---|---|
| ![加载器](docs/screenshots/loader.png) | ![模组](docs/screenshots/mods.png) |

| 服务器 | 设置 |
|---|---|
| ![服务器](docs/screenshots/link.png) | ![设置](docs/screenshots/setup.png) |

| 主题色（6 组种子色） | 崩溃分析 |
|---|---|
| ![主题](docs/screenshots/theme.png) | ![崩溃分析](docs/screenshots/crash.png) |

| 其他 |
|---|
| ![其他](docs/screenshots/other.png) |

## 架构

工作区分两个 crate，**核心库完全不依赖 UI**，这是能跨到移动端的前提：

```
crates/
  bcl-core/          平台无关的核心库
    src/loader.rs      ★ 加载器框架（对标 PCL 的 LoaderBase / LoaderTask / LoaderCombo）
    src/download.rs    ★ 下载引擎（对标 NetFile / NetThread / NetManager）
    src/http.rs        源改写与多源竞速（对标 DlSourceOrder / DlSourceLoader）
    src/meta.rs        版本 JSON、rules 求值、inheritsFrom 合并
    src/install.rs     安装与补全（对标 DlClientFix）
    src/launch.rs      参数拼装与进程管理（对标 McLaunchArgumentsJVM / McLaunchRun）
    src/auth.rs        离线 / 微软 / 第三方登录
    src/java.rs        跨平台 Java 探测
    src/instance.rs    实例模型（对标 McInstance）
    src/mods.rs        Mod 扫描与启停
    src/crash.rs       崩溃分析（对标 CrashAnalyzer）
    src/modpack.rs     整合包解析
    src/config.rs      设置系统（对标 Settings.vb）
    src/paths.rs       跨平台目录布局
  bcl-ui/            桌面界面（egui / eframe）
    src/app.rs         主壳：标题栏、导航、页面栈、后台任务
    src/theme.rs       配色与字体（配色取自 PCL 的 Color2 ~ Color8）
    src/widgets.rs     基础控件（对标 Controls/）
    src/pages/         各功能页面（对标 Pages/）
```

PCL 模块到 BCL 模块的完整映射见 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)。

### 关键设计：加载器抽象

PCL 最核心的设计是把「任何耗时操作」统一成一个有状态机、有进度、可取消的对象。BCL 用 tokio 重写了同一套语义：

```rust
let task = Task::new("安装 1.20.1");
task.spawn(async move {
    let cancel = task.cancel_token();
    installer.install_version("1.20.1", &task, &cancel).await
});
// UI 只需要读 task.state() / task.progress()
```

五个状态 `Waiting → Loading → Finished / Failed / Canceled`，与 PCL 的 `LoadState` 一一对应。

### 关键设计：下载源

```
官方源 ──┐
         ├─ 错峰启动，谁先返回用谁（race_text）
镜像源 ──┘
```

`DlSourceLoader` 的 Rust 版：多个源按 `stagger` 错开启动，第一个成功的结果胜出，其余自动丢弃。这解决了「官方源很慢但没死」时一直干等的问题。

## 构建

```bash
# 需要 Rust 1.80+
cargo build --release

# 运行（开发）
cargo run -p bcl-ui

# 测试
cargo test

# 真实网络冒烟测试（下载引擎）
cargo run -p bcl-core --example smoke

# 打印各版本的安装计划（不下载）
cargo run -p bcl-core --example plan
```

产物：`target/release/bcl`

### 目录约定

程序默认是**绿色便携**的（和 PCL 一致）：

```
<程序目录>/.minecraft/     游戏目录
~/.local/share/BCL/        配置目录（Windows: %APPDATA%\BCL，macOS: ~/Library/Application Support/BCL）
```

可用环境变量覆盖：

| 变量 | 作用 |
|---|---|
| `BCL_GAME_DIR` | 指定游戏目录 |
| `BCL_FONT` | 指定中文字体文件 |
| `BCL_MS_CLIENT_ID` | 微软登录的 Azure 应用 ID |
| `BCL_SCREENSHOT` | 截图模式（开发用） |
| `BCL_PAGE` | 启动时打开的页面（开发用） |

## 跨平台验证到什么程度

| 平台 | 状态 |
|---|---|
| Linux | 真机验证：编译、运行、下载、安装；**实际启动过 1.12.2 + Java 8、1.20.1 + Java 21、1.12.2 + Forge + OptiFine、1.20.1 + Fabric** 四条路径 |
| Windows | 仅 `#[cfg(windows)]` 代码分支存在；本机缺 `x86_64-w64-mingw32-gcc`，`cargo check --target x86_64-pc-windows-gnu -p bcl-core` 实测失败（`ring` 的 C 代码编不了），**完整构建与真机运行均未验证** |
| macOS / Android / iOS | 代码路径已留好，未真机验证，见 [docs/ROADMAP.md](docs/ROADMAP.md) |

详见 [docs/LINUX.md](docs/LINUX.md) 末尾的验证边界表。

## 与 PCL 的差异

保留的：界面布局、配色、交互习惯、启动流程、下载策略、设置项语义。

改变的：

| PCL | BCL | 原因 |
|---|---|---|
| 设置写注册表 | 写 JSON 文件 | Linux/macOS 没有注册表 |
| `\` 硬编码路径（63 处） | `PathBuf` | 跨平台 |
| `Thread.Interrupt()` 取消 | `CancelToken` | tokio 下不可用 |
| DES 加密敏感设置 | 明文 + 日志打码 | 避免伪安全 |
| MSDelta 增量更新 | 暂不实现 | 需要 Windows API |
| GBK 编码特判 | UTF-8 | 现代 JVM 默认 UTF-8 |

## 许可

MIT

## 自行验证（不依赖 CI）

一键跑完所有门禁与端到端例子：

```bash
./scripts/verify.sh          # 15 项：fmt / clippy / test / release / 本地端到端
./scripts/verify.sh --net    # 25 项：额外跑需要联网的例子（下载、Mojang API）
./scripts/verify.sh --all    # 45 项：把 examples/ 下每个例子都跑一遍（防腐烂）
```

下面是单独运行每个例子的说明：

仓库不使用 GitHub Actions。下面这些都是可本地运行的例子（`cargo run --release -p bcl-core --example <名字>`）：

| 例子 | 验证内容 |
|---|---|
| `install` | 真实安装 1.12.2 并断言「能启动」：jar>1MB、库≥20、资源≥100、classpath 每项存在、无残留 `${…}` |
| `launch_real` | **真的把游戏跑起来**（1.12.2 + Java 8、1.20.1 + Java 21 均实测通过），等日志出现 `Setting user:` 再退出；需要图形环境，无显示时明确跳过 |
| `launch_forge` | 真实安装 1.12.2 + Forge + OptiFine 并真正启动（覆盖 launchwrapper / 双 TweakClass / natives 解压），是最完整的"整合包能不能玩"证据 |
| `launch_fabric` | 真实安装 1.20.1 + Fabric 并真正启动（KnotClient / LWJGL3 / 新格式不解压 natives），与上面两条构成完整加载器矩阵 |
| `optifine_installer` | 验证 1.14+ OptiFine 官方安装器下载到 appdata 并给出可操作提示 |
| `optifine_modern` | 验证 1.14+ OptiFine **静默安装**（jar 内 `optifine.Installer` 无界面入口 + 完整性校验 + 产物验证），实测实例 `Ready` |
| `skin_server` | 端到端验证本地 Yggdrasil 皮肤服务（元数据 / 档案 / 纹理三接口），离线账号游戏内显示导入的皮肤 |
| `smoke` | 分片下载、SHA1 校验与拒绝、复用、取消 |
| `launch_matrix` | 真实拉起 Java 进程：现代/老参数格式、优先级、运行中结束 |
| `launch_plan_check` | 用真实 Mojang JSON 构建启动计划，断言无残留 `${...}` |
| `asset_mode_check` | 1.6.4 / 1.5.2 / 1.20.1 的资源落盘模式 |
| `modpack_rollback` | 整合包安装失败回滚 + 成功保留 + 强制隔离 |
| `modpack_optifine` | MCBBS `addons` → OptiFine 真实安装链路 |
| `resource_install` | 资源包/光影真实下载到各自目录 |
| `java_detect` / `java_pick` | 扫描到自动下载的 Java，并能为指定版本选中 |
| `server_ping` / `srv` | 服务器 Ping 与 DNS SRV 解析 |
