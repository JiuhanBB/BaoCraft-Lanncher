//! BCL 移动端 UI 骨架（V2）。
//!
//! **状态：规划中（planned）。** 本 crate 只提供可编译的公开 API 表面：17 个空壳/桩，
//! 每个都带结构化 `TODO(v2)` / `TODO(mobile)` / `TODO(android)` / `TODO(ios)` 标记，
//! 未实现能力统一返回 [`bcl_kernel::Unsupported`]，绝不 panic。
//! 依赖方向：`bcl-ui-mobile → bcl-kernel`，不依赖 `bcl-ui-pc`。

pub mod app;
pub mod host;
pub mod platform;
pub mod screens;

/// 内核的 typed Unsupported 错误在 UI 层的别名（lead decision D2：UI 只定义别名）。
pub use bcl_kernel::Unsupported;

/// 移动端 UI 层统一结果类型。
pub type Result<T> = std::result::Result<T, Unsupported>;
