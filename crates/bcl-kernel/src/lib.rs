//! BCL 核心库。
//!
//! 模块划分基本沿用 PCL 的 `Modules/` 目录，但按职责重新归并：
//!
//! | PCL | BCL |
//! |---|---|
//! | `Modules/Base/ModLoader.vb` | [`loader`] |
//! | `Modules/Base/ModBase.vb` | [`paths`] + [`util`] |
//! | `Modules/Base/ModNet.vb` | [`http`] + [`download`] |
//! | `Modules/Minecraft/ModMinecraft.vb` | [`meta`] + [`instance`] |
//! | `Modules/Minecraft/ModDownload.vb` | [`install`] |
//! | `Modules/Minecraft/ModLaunch.vb` | [`launch`] |
//! | `Modules/Minecraft/ModJava.vb` | [`java`] |
//! | `Modules/Minecraft/ModModpack.vb` | [`modpack`] |
//! | `Modules/Minecraft/ModCrash.vb` | [`crash`] |
//! | `Modules/Minecraft/ModWatcher.vb` | `launch` 模块 |
//! | `Pages/PageSetup/Settings.vb` | [`config`] |
//! | 登录相关 | [`auth`] |
//! | Mod 管理 | [`mods`] |

pub mod auth;
pub mod config;
pub mod crash;
pub mod debug;
pub mod download;
pub mod error;
pub mod export;
pub mod folders;
pub mod help;
pub mod homepage;
pub mod http;
pub mod install;
pub mod instance;
pub mod invite;
pub mod java;
pub mod javarange;
pub mod jre;
pub mod launch;
pub mod link;
pub mod loader;
pub mod loaders;
pub mod logger;
pub mod markers;
pub mod memory;
pub mod meta;
pub mod modpack;
pub mod modrinth;
pub mod mods;
pub mod music;
pub mod paths;
pub mod platform;
pub mod privacy;
pub mod resources;
pub mod server;
pub mod skin;
pub mod skin_server;
pub mod stats;
pub mod translate;
pub mod util;
pub mod window_title;
pub mod yggdrasil;

pub use error::Canceled;
pub use error::{PlatformResult, Unsupported};
pub use loader::{CancelToken, LoadState, Progress, Task, TaskGroup};

/// 统一的返回类型。
pub type Result<T> = anyhow::Result<T>;

/// 版本号。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// 程序显示名。
pub const APP_NAME: &str = "BCL";
/// 完整名称（保留用户给定的拼写）。
pub const APP_FULL_NAME: &str = "BaoCraft Lanncher";
/// 用户代理。
pub fn user_agent() -> String {
    format!("BCL/{VERSION} (BaoCraft Lanncher)")
}
