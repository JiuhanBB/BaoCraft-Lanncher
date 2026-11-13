//! 跨平台目录布局与路径工具。
//!
//! 对应 PCL 里 MeloongCore 的 `Paths` + `PathUtils`。PCL 只跑 Windows，
//! 大量路径直接拼 `\`、依赖注册表和 `%APPDATA%`；这里全部换成
//! `dirs` + `PathBuf`，让 Windows / Linux / macOS 走同一套逻辑。

use once_cell::sync::Lazy;
use std::path::{Component, Path, PathBuf};

/// 程序名，用于目录与窗口标题。
pub const APP_NAME: &str = "BCL";
/// 程序全名。
pub const APP_FULL_NAME: &str = "BaoCraft Lanncher";

/// 全局目录布局。进程内只初始化一次。
pub static PATHS: Lazy<Paths> = Lazy::new(Paths::detect);

#[derive(Debug, Clone)]
pub struct Paths {
    /// 可执行文件所在目录（开发时回退到当前工作目录）。
    pub base: PathBuf,
    /// Minecraft 游戏根目录，默认为 `base/.minecraft`。
    pub game: PathBuf,
    /// 临时/缓存目录。
    pub temp: PathBuf,
    /// 配置目录（Windows: `%APPDATA%\BCL`，Linux: `~/.config/BCL`，macOS: `~/Library/Application Support/BCL`）。
    pub appdata: PathBuf,
    /// 日志目录。
    pub logs: PathBuf,
}

impl Paths {
    fn detect() -> Paths {
        let mut base = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

        // 开发时从 target/debug 或 target/release 运行，回退到项目根目录，
        // 免得把 .minecraft 建到 target 里
        let in_target = base.components().any(|c| c.as_os_str() == "target");
        if in_target {
            if let Ok(cwd) = std::env::current_dir() {
                base = cwd;
            }
        }

        // 允许用环境变量覆盖游戏目录（多实例 / 测试用）
        // D1：也支持从 `<appdata>/game-folders.json` 里读取"上次选中的目录"，
        // 让设置页的多 .minecraft 文件夹管理能在重启后生效。
        let appdata = dirs::data_dir()
            .map(|d| d.join(APP_NAME))
            .unwrap_or_else(|| base.join("data"));
        let game = match std::env::var("BCL_GAME_DIR") {
            Ok(dir) if !dir.trim().is_empty() => PathBuf::from(dir),
            _ => {
                let selected = appdata.join("game-folders.json");
                let from_file = std::fs::read_to_string(selected)
                    .ok()
                    .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                    .and_then(|v| {
                        v.get("selected")
                            .and_then(|s| s.as_str())
                            .map(PathBuf::from)
                    })
                    .filter(|p| !p.as_os_str().is_empty());
                from_file.unwrap_or_else(|| base.join(".minecraft"))
            }
        };

        let temp = std::env::temp_dir().join(APP_NAME);

        let logs = appdata.join("logs");

        Paths {
            base,
            game,
            temp,
            appdata,
            logs,
        }
    }

    /// 确保所有目录存在。
    pub fn ensure(&self) -> std::io::Result<()> {
        for dir in [&self.game, &self.temp, &self.appdata, &self.logs] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(())
    }

    /// 版本目录。
    pub fn versions(&self) -> PathBuf {
        self.game.join("versions")
    }

    /// 某个版本的目录。
    pub fn version_dir(&self, id: &str) -> PathBuf {
        self.versions().join(id)
    }

    /// 共享资源目录。
    pub fn assets(&self) -> PathBuf {
        self.game.join("assets")
    }

    /// 共享依赖库目录。
    pub fn libraries(&self) -> PathBuf {
        self.game.join("libraries")
    }
}

// ---------------------------------------------------------------------------
// 路径工具
// ---------------------------------------------------------------------------

/// 在路径末尾补上分隔符（若没有）。
pub fn add_slash_suffix(path: &Path) -> PathBuf {
    let mut s = path.to_string_lossy().to_string();
    if !s.ends_with(std::path::MAIN_SEPARATOR) && !s.ends_with('/') {
        s.push(std::path::MAIN_SEPARATOR);
    }
    PathBuf::from(s)
}

/// 去掉路径末尾的分隔符。
pub fn remove_slash_suffix(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    let trimmed = s.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        PathBuf::from(std::path::MAIN_SEPARATOR.to_string())
    } else {
        PathBuf::from(trimmed)
    }
}

/// 判断两个路径是否指向同一位置。
///
/// Windows 文件系统大小写不敏感，Linux/macOS 默认敏感——这一点 PCL 完全没考虑，
/// 是它无法跨平台的典型症状之一。
pub fn is_same(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| -> String {
        let s = remove_slash_suffix(p).to_string_lossy().replace('\\', "/");
        if cfg!(windows) {
            s.to_lowercase()
        } else {
            s
        }
    };
    norm(a) == norm(b)
}

/// 把路径规范化成可以安全比较的形式（去掉 `.`、解析 `..`，不做 IO）。
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// 去掉文件名里的非法字符，用于根据版本名生成目录名。
pub fn sanitize_file_name(name: &str) -> String {
    const ILLEGAL: &[char] = &['\\', '/', ':', '*', '?', '"', '<', '>', '|', '\0'];
    let cleaned: String = name
        .chars()
        .map(|c| if ILLEGAL.contains(&c) { '_' } else { c })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches('.');
    if trimmed.is_empty() {
        "unnamed".to_string()
    } else {
        trimmed.to_string()
    }
}

/// 把 Maven 坐标 `group:artifact:version[:classifier][@ext]` 转成相对路径。
///
/// 例：`org.lwjgl:lwjgl:3.3.1:natives-linux` →
/// `org/lwjgl/lwjgl/3.3.1/lwjgl-3.3.1-natives-linux.jar`
pub fn maven_to_path(name: &str) -> Option<String> {
    let (coords, ext) = match name.split_once('@') {
        Some((c, e)) => (c, e),
        None => (name, "jar"),
    };
    let parts: Vec<&str> = coords.split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let group = parts[0].replace('.', "/");
    let artifact = parts[1];
    let version = parts[2];
    let classifier = parts.get(3).copied().unwrap_or("");
    let file = if classifier.is_empty() {
        format!("{artifact}-{version}.{ext}")
    } else {
        format!("{artifact}-{version}-{classifier}.{ext}")
    };
    Some(format!("{group}/{artifact}/{version}/{file}"))
}

/// 当前平台的 Minecraft 名称，用于 `rules` 求值与 natives 分类器。
pub fn os_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else if cfg!(target_os = "android") {
        "android"
    } else {
        "linux"
    }
}

/// 当前 CPU 架构的 Minecraft 名称。
pub fn os_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x86_64",
        "x86" => "x86",
        "aarch64" => "arm64",
        "arm" => "arm32",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maven_coords_round_trip() {
        assert_eq!(
            maven_to_path("org.lwjgl:lwjgl:3.3.1").unwrap(),
            "org/lwjgl/lwjgl/3.3.1/lwjgl-3.3.1.jar"
        );
        assert_eq!(
            maven_to_path("org.lwjgl:lwjgl:3.3.1:natives-linux").unwrap(),
            "org/lwjgl/lwjgl/3.3.1/lwjgl-3.3.1-natives-linux.jar"
        );
        assert_eq!(
            maven_to_path("net.minecraftforge:forge:1.20.1-47.2.0:universal@zip").unwrap(),
            "net/minecraftforge/forge/1.20.1-47.2.0/forge-1.20.1-47.2.0-universal.zip"
        );
    }

    #[test]
    fn slash_helpers() {
        assert_eq!(
            remove_slash_suffix(Path::new("/a/b/")),
            PathBuf::from("/a/b")
        );
        assert_eq!(sanitize_file_name("a/b:c"), "a_b_c");
        assert_eq!(sanitize_file_name("   "), "unnamed");
    }

    #[test]
    fn same_path_is_case_aware() {
        let a = Path::new("/tmp/x");
        let b = Path::new("/tmp/x/");
        assert!(is_same(a, b));
    }
}
