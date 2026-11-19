<div align="center">

# BCL · BaoCraft Lanncher

[![Made with Rust](https://img.shields.io/badge/Made%20with-Rust-orange.svg?logo=rust)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Platform-Win%20%7C%20Linux%20%7C%20macOS%20%7C%20Android%20%7C%20iOS-blue.svg)]()
[![License](https://img.shields.io/badge/License-GPL--3.0-blue.svg)](LICENSE)

<br>

<img src="https://img.shields.io/badge/Built%20with-DeepSeek-4f46e5.svg?logo=deepseek&logoColor=white" alt="Built with DeepSeek" />
<img src="https://img.shields.io/badge/Built%20with-OpenAI%20GPT-10a37f.svg?logo=openai&logoColor=white" alt="Built with OpenAI GPT" />

<br>

一个使用 **Rust** 编写的跨平台 Minecraft（Java 版）启动器。

</div>

---

## 简介

**BCL（BaoCraft Lanncher）** 是一个用 Rust 编写的跨平台 Minecraft 启动器，目标是在五个平台上提供统一的核心功能：Windows、Linux、macOS、Android、iOS。
## 架构

项目按「一个内核 + 两套 UI」组织：
台 Mine
```
crates/
  bcl-kernel/       内核：所有功能逻辑，跨平台共用（零 UI 依赖）
    src/platform/   平台端口：桌面为真实实现，Android/iOS 为 typed Unsupported 桩
  bcl-ui-pc/        PC 端 UI（egui / eframe），用于 Windows / Linux / macOS，二进制名 bcl
  bcl-ui-mobile/    移动端 UI 骨架，用于 Android / iOS（含平板 / iPad），当前为预留空壳
```

- 内核不依赖任何 UI 框架；两个 UI crate 只依赖内核，彼此独立。
- 未实现的能力以空类 / 桩形式提供，统一返回 `Unsupported`，不会 panic。
- 移动端后续需要真正可用的 JRE / JVM 方案（这也是当前最大的未完成项）。

## 构建与运行

需要 Rust 1.80+。

```bash
# 全工作区编译
cargo build --release --workspace

# 运行 PC 端启动器
cargo run -p bcl-ui-pc

# 测试
cargo test --workspace
```

PC 端产物路径：`target/release/bcl`。
项目大量参考了以下优秀启动器的设计与实现：

| 参考项目 |
|---|
| [PCL（Plain Craft Launcher）](https://github.com/Meloong-Git/PCL) |
| [FoldCraftLauncher](https://github.com/FCL-Team/FoldCraftLauncher) |
| [Amethyst-iOS](https://github.com/AngelAuraMC/Amethyst-iOS) |


## 平台支持

| 平台 | 状态 |
|---|---|
| Windows | ✅ 支持 |
| Linux | ✅ 支持 |
| macOS | ⚠️ 未验证 |
| Android | 🚧 未实现 |
| iOS | 🚧 未实现 |


## 许可

本项目使用 [GNU General Public License v3.0 (GPL-3.0)](LICENSE) 许可证。
