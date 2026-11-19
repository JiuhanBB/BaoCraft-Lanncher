//! 移动端平台端口（Android / iOS）。
//!
//! 这里的所有端口都是零大小类型，未实现的能力统一返回
//! [`crate::error::Unsupported`]，并带结构化 `TODO(android)` / `TODO(ios)` 文档标记。
//! 即便在没有 NDK/SDK 的桌面构建里，这些类型也始终是公开 API 的一部分，可编译、可测试。

pub mod android;
pub mod ios;
