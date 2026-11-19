//! 多 `.minecraft` 文件夹管理 —— 对应 PCL 的 `LaunchFolders` / `LaunchFolderSelect`
//! （`PageSetupLaunch.xaml.vb` 里的文件夹列表）。
//!
//! 面板里可以添加 / 导入 / 移除多个游戏目录，选中的那个写进
//! `<appdata>/game-folders.json`，重启时 `paths::Paths::detect` 会读它。
//! 注意：切换目录需要重启才能生效（和 PCL 一致，因为 PATHS 是进程级 Lazy）。

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// 多目录状态。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FolderList {
    /// 额外的游戏目录（当前目录也在列表里，但不重复存）。
    #[serde(default)]
    pub folders: Vec<String>,
    /// 当前选中的目录（空 = 程序目录下的 .minecraft）。
    #[serde(default)]
    pub selected: String,
}

impl FolderList {
    pub fn path(appdata: &Path) -> PathBuf {
        appdata.join("game-folders.json")
    }

    pub fn load(appdata: &Path) -> FolderList {
        let mut list = std::fs::read_to_string(Self::path(appdata))
            .ok()
            .and_then(|t| serde_json::from_str::<FolderList>(&t).ok())
            .unwrap_or_default();
        // 兼容旧键：game-folders.json 没记选中目录时，退回设置里的 LaunchFolderSelect
        if list.selected.is_empty() {
            if let Ok(settings) = crate::config::Settings::load(appdata) {
                let legacy = settings.get_string("LaunchFolderSelect");
                if !legacy.trim().is_empty() {
                    list.selected = legacy;
                }
            }
        }
        list
    }

    pub fn save(&self, appdata: &Path) -> Result<()> {
        crate::util::create_dir_all(appdata)?;
        crate::util::write_atomic(&Self::path(appdata), serde_json::to_string_pretty(self)?)
    }

    /// 全部可选目录（当前目录 + 额外目录），去重。
    pub fn all(&self, current: &Path) -> Vec<PathBuf> {
        let mut out = vec![current.to_path_buf()];
        for f in &self.folders {
            let p = PathBuf::from(f);
            if !out.contains(&p) {
                out.push(p);
            }
        }
        out
    }

    /// 添加一个目录；返回是否真的新增了。
    pub fn add(&mut self, path: &Path) -> bool {
        let s = path.to_string_lossy().to_string();
        if s.is_empty() || self.folders.contains(&s) {
            return false;
        }
        self.folders.push(s);
        true
    }

    /// 从目录里"导入"：把它自身或它的 `.minecraft` 子目录加进来。
    pub fn import(&mut self, path: &Path) -> Option<PathBuf> {
        let candidate = if path.file_name().and_then(|s| s.to_str()) == Some(".minecraft") {
            path.to_path_buf()
        } else {
            path.join(".minecraft")
        };
        if !candidate.is_dir() {
            return None;
        }
        self.add(&candidate).then_some(candidate)
    }

    pub fn remove(&mut self, path: &str) {
        self.folders.retain(|f| f != path);
        if self.selected == path {
            self.selected.clear();
        }
    }

    /// 选中某个目录（写盘后重启生效）。
    pub fn select(&mut self, path: &Path) {
        self.selected = path.to_string_lossy().to_string();
    }

    /// 当前选中的目录（空则回退到传入的默认目录）。
    pub fn selected_or(&self, default: &Path) -> PathBuf {
        if self.selected.is_empty() {
            default.to_path_buf()
        } else {
            PathBuf::from(&self.selected)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_is_idempotent_and_all_has_current_first() {
        let dir = std::env::temp_dir().join(format!("bcl-folders-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut list = FolderList::default();
        assert!(list.add(&dir.join("a")));
        assert!(!list.add(&dir.join("a")));
        let all = list.all(&dir.join("current"));
        assert_eq!(all.len(), 2);
        assert_eq!(all[0], dir.join("current"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_finds_dot_minecraft_child() {
        let dir = std::env::temp_dir().join(format!("bcl-import-{}", std::process::id()));
        let mc = dir.join(".minecraft");
        std::fs::create_dir_all(&mc).unwrap();
        let mut list = FolderList::default();
        assert_eq!(list.import(&dir), Some(mc.clone()));
        assert_eq!(list.folders.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remove_clears_selection_if_selected() {
        let mut list = FolderList::default();
        let p = "/some/game";
        list.add(Path::new(p));
        list.select(Path::new(p));
        assert_eq!(list.selected, p);
        list.remove(p);
        assert!(list.selected.is_empty());
        assert!(list.folders.is_empty());
    }

    #[test]
    fn save_load_round_trip() {
        let dir = std::env::temp_dir().join(format!("bcl-fsave-{}", std::process::id()));
        let mut list = FolderList::default();
        list.add(Path::new("/games/one"));
        list.select(Path::new("/games/one"));
        list.save(&dir).unwrap();
        let back = FolderList::load(&dir);
        assert_eq!(back.folders, vec!["/games/one"]);
        assert_eq!(back.selected, "/games/one");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
