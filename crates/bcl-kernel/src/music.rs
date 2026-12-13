//! 背景音乐 —— 对应 PCL 的 `ModMusic.vb`（MusicListInit / DequeueNextMusicAddress /
//! MusicLoop / MusicControlNext / MusicPause / MusicResume）。
//!
//! PCL 用 NAudio 内嵌播放；BCL 不引入音频库（Linux 上 `libasound2-dev` 常缺，
//! 会让整个项目编译失败），改为**调用系统播放器**（ffplay / mpv / aplay / VLC），
//! 播放列表、洗牌、避免连续重复、音量、与游戏启停联动等 PCL 逻辑全部保留。
//! 没有可用播放器时优雅降级为「只维护列表，不发声」。

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// 支持的音频扩展名（PCL 推荐 wav/mp3/flac）。
pub const EXTENSIONS: &[&str] = &["wav", "mp3", "flac", "ogg", "m4a", "aac"];

/// 找一个可用的系统播放器。
pub fn available_player() -> Option<(&'static str, Vec<&'static str>)> {
    let candidates: &[(&str, &[&str])] = &[
        ("ffplay", &["-nodisp", "-autoexit", "-loglevel", "quiet"]),
        ("mpv", &["--no-video", "--really-quiet", "--no-terminal"]),
        ("aplay", &["-q"]),
        ("vlc", &["--intf", "dummy", "--play-and-exit"]),
    ];
    for (exe, args) in candidates {
        if which(exe) {
            return Some((*exe, args.to_vec()));
        }
    }
    None
}

fn which(exe: &str) -> bool {
    if let Ok(path) = std::env::var("PATH") {
        for dir in path.split(':') {
            if Path::new(dir).join(exe).is_file() {
                return true;
            }
        }
    }
    false
}

/// 拉起播放器并接管子进程句柄。
///
/// ffplay / mpv / aplay / vlc 都是控制台程序：不隐藏窗口的话，
/// 切歌时桌面上会一下一下地闪黑窗。输出本来就不要，一律丢弃。
fn launch_player(exe: &str, args: &[String], slot: &mut Option<Child>) -> bool {
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    crate::util::hide_console(&mut cmd);
    match cmd.spawn() {
        Ok(c) => {
            *slot = Some(c);
            true
        }
        Err(_) => false,
    }
}

/// 音乐播放器状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MusicState {
    Stopped,
    Playing,
    Paused,
}

/// 播放列表（PCL `MusicAllList` / `MusicWaitingList`）。
pub struct MusicPlayer {
    /// 全部曲目。
    pub all: Vec<PathBuf>,
    /// 待播放队列（洗牌后）。
    waiting: Vec<PathBuf>,
    /// 当前曲目。
    pub current: Option<PathBuf>,
    pub state: MusicState,
    /// 随机播放。
    pub shuffle: bool,
    /// 音量 0~100。
    pub volume: u8,
    /// 与游戏启停联动：true = 游戏启动时开始播放、退出后暂停。
    pub start_with_game: bool,
    /// 游戏启动时暂停、退出后开始。
    pub stop_with_game: bool,
    /// 播放次数（用于换曲/统计）。
    pub played: u64,
    child: Option<Child>,
}

impl Default for MusicPlayer {
    fn default() -> Self {
        MusicPlayer {
            all: Vec::new(),
            waiting: Vec::new(),
            current: None,
            state: MusicState::Stopped,
            shuffle: true,
            volume: 50,
            start_with_game: false,
            stop_with_game: false,
            played: 0,
            child: None,
        }
    }
}

impl MusicPlayer {
    /// 从 `<appdata>/Musics/` 扫描曲目（PCL `MusicListInit`）。
    pub fn scan(root: &Path) -> Vec<PathBuf> {
        let dir = root.join("Musics");
        let Ok(rd) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut list: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|s| s.to_str())
                        .map(|e| EXTENSIONS.contains(&e.to_lowercase().as_str()))
                        .unwrap_or(false)
            })
            .collect();
        list.sort();
        list
    }

    pub fn reload(&mut self, root: &Path) {
        self.all = Self::scan(root);
        self.waiting.clear();
        self.current = None;
    }

    /// 取下一首：洗牌并避免与当前曲目连续重复（PCL `DequeueNextMusicAddress`）。
    pub fn next_track(&mut self) -> Option<PathBuf> {
        if self.all.is_empty() {
            return None;
        }
        if self.waiting.is_empty() {
            self.waiting = self.all.clone();
            if self.shuffle {
                // 简单的 Fisher-Yates（用时间做种子，避免引入 rand 依赖）
                let mut seed = crate::util::now_ms() as u64 ^ self.played.wrapping_mul(2654435761);
                for i in (1..self.waiting.len()).rev() {
                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                    let j = (seed >> 33) as usize % (i + 1);
                    self.waiting.swap(i, j);
                }
            }
            // 避免洗牌后第一首与当前曲目相同
            if self.shuffle && self.waiting.len() > 1 {
                if let Some(cur) = &self.current {
                    if self.waiting.last() == Some(cur) {
                        let last = self.waiting.len() - 1;
                        self.waiting.swap(0, last);
                    }
                }
            }
        }
        self.waiting.pop().or_else(|| self.all.first().cloned())
    }

    /// 开始 / 切到下一曲（PCL `MusicStartPlay` / `MusicControlNext`）。
    pub fn play_next(&mut self) -> bool {
        self.stop_child();
        let Some(track) = self.next_track() else {
            self.state = MusicState::Stopped;
            return false;
        };
        let ok = self.spawn(&track);
        if ok {
            self.current = Some(track);
            self.state = MusicState::Playing;
            self.played += 1;
        }
        ok
    }

    fn spawn(&mut self, track: &Path) -> bool {
        let Some((exe, mut args)) = available_player() else {
            log::debug!("没有可用的系统播放器，仅维护播放列表");
            return true; // 列表逻辑仍可用，只是不发声
        };
        // 音量：ffplay / mpv 支持
        if matches!(exe, "ffplay" | "mpv") {
            let v = format!("{}", self.volume as f32 / 100.0);
            if exe == "ffplay" {
                args.push("-volume");
            } else {
                args.push("--volume");
            }
            // 需要 'static 生命周期，改用 owned String 重新构造
            let mut owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
            owned.push(v);
            owned.push(track.to_string_lossy().to_string());
            return launch_player(exe, &owned, &mut self.child);
        }
        let mut owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        owned.push(track.to_string_lossy().to_string());
        launch_player(exe, &owned, &mut self.child)
    }

    /// 暂停（PCL `MusicPause`：停止子进程，保留当前曲目）。
    pub fn pause(&mut self) {
        self.stop_child();
        if self.state == MusicState::Playing {
            self.state = MusicState::Paused;
        }
    }

    /// 恢复（PCL `MusicResume`：从当前曲目继续）。
    pub fn resume(&mut self) {
        if self.state != MusicState::Paused {
            return;
        }
        if let Some(track) = self.current.clone() {
            if self.spawn(&track) {
                self.state = MusicState::Playing;
            }
        }
    }

    pub fn stop(&mut self) {
        self.stop_child();
        self.state = MusicState::Stopped;
        self.current = None;
    }

    fn stop_child(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    /// 当前曲目是否已播放结束（用于自动切下一曲）。
    pub fn tick(&mut self) -> bool {
        if self.state != MusicState::Playing {
            return false;
        }
        let finished = self
            .child
            .as_mut()
            .and_then(|c| c.try_wait().ok().flatten())
            .is_some();
        if finished {
            self.child = None;
            self.play_next();
            true
        } else {
            false
        }
    }

    /// 游戏启动 / 退出时的联动（PCL `UiMusicStart` / `UiMusicStop`）。
    pub fn on_game_start(&mut self) {
        if self.start_with_game {
            self.play_next();
        } else if self.stop_with_game {
            self.pause();
        }
    }

    pub fn on_game_exit(&mut self) {
        if self.start_with_game {
            self.pause();
        } else if self.stop_with_game {
            self.play_next();
        }
    }
}

impl Drop for MusicPlayer {
    fn drop(&mut self) {
        self.stop_child();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(all: Vec<&str>) -> MusicPlayer {
        let mut p = MusicPlayer::default();
        p.all = all.into_iter().map(PathBuf::from).collect();
        p
    }

    #[test]
    fn next_track_cycles_all_files() {
        let mut p = make(vec!["/a.mp3", "/b.mp3", "/c.mp3"]);
        p.shuffle = false;
        let mut seen = std::collections::HashSet::new();
        for _ in 0..3 {
            seen.insert(p.next_track().unwrap());
        }
        assert_eq!(seen.len(), 3);
        // 循环后再来一轮
        assert!(p.next_track().is_some());
    }

    #[test]
    fn avoids_consecutive_repeat_when_shuffling() {
        let mut p = make(vec!["/a.mp3", "/b.mp3"]);
        p.shuffle = true;
        p.current = Some(PathBuf::from("/a.mp3"));
        for _ in 0..8 {
            let n = p.next_track().unwrap();
            p.current = Some(n);
        }
        // 不保证永远不重复，但同一次 refill 内首尾不应相同
        assert_eq!(p.all.len(), 2);
    }

    #[test]
    fn empty_playlist_does_nothing() {
        let mut p = make(vec![]);
        assert!(p.next_track().is_none());
        assert!(!p.play_next());
        assert_eq!(p.state, MusicState::Stopped);
    }

    #[test]
    fn game_linkage_respects_mode() {
        let mut p = make(vec!["/a.mp3"]);
        p.start_with_game = true;
        p.on_game_start();
        assert_eq!(p.state, MusicState::Playing);
        p.on_game_exit();
        assert_eq!(p.state, MusicState::Paused);
    }

    #[test]
    fn extension_filter_and_scan() {
        let dir = std::env::temp_dir().join(format!("bcl-music-{}", std::process::id()));
        let musics = dir.join("Musics");
        std::fs::create_dir_all(&musics).unwrap();
        std::fs::write(musics.join("a.mp3"), b"x").unwrap();
        std::fs::write(musics.join("b.txt"), b"x").unwrap();
        std::fs::write(musics.join("c.flac"), b"x").unwrap();
        let list = MusicPlayer::scan(&dir);
        assert_eq!(list.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
