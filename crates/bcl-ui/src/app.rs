//! 主程序外壳 —— 对应 PCL 的 `FormMain` + `PageType` / `PageStack`。
//!
//! 布局与 PCL 一致：顶部自绘标题栏、左侧导航、右侧内容区、左下角浮动提示。
//! 后台任务通过 `tokio` 跑，结果经 `mpsc` 回到 UI 线程。

use crate::pages;
use crate::theme::{self, Palette};
use crate::widgets;
use bcl_core::auth::{self, AuthInfo};
use bcl_core::config::Settings;
use bcl_core::download::DownloadOptions;
use bcl_core::http::HttpClient;
use bcl_core::install::Installer;
use bcl_core::instance::Instance;
use bcl_core::instance::LoaderKind;
use bcl_core::java::JavaInstall;
use bcl_core::launch::{self, GameProcess, LaunchParams};
use bcl_core::loader::Task;
use bcl_core::loaders::{self, LoaderVersion};
use bcl_core::meta::VersionManifest;
use bcl_core::modrinth;
use bcl_core::mods::ModInfo;
use bcl_core::paths::PATHS;
use bcl_core::server::{ServerEntry, ServerStatus};
use egui::{Align, Color32, Layout, Pos2, Rect, RichText, Sense, Vec2};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// 顶层页面。对应 PCL 的 `FormMain.PageType`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Dashboard,
    Launch,
    Instance,
    Download,
    Link,
    Setup,
    Other,
}

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Page::Dashboard => "概览",
            Page::Launch => "启动",
            Page::Instance => "版本",
            Page::Download => "下载",
            Page::Link => "服务器",
            Page::Setup => "设置",
            Page::Other => "其他",
        }
    }

    pub fn icon(self) -> theme::Icon {
        match self {
            Page::Dashboard => theme::Icon::Dashboard,
            Page::Launch => theme::Icon::Play,
            Page::Instance => theme::Icon::Layers,
            Page::Download => theme::Icon::Download,
            Page::Link => theme::Icon::Link,
            Page::Setup => theme::Icon::Sliders,
            Page::Other => theme::Icon::Info,
        }
    }

    pub const ALL: [Page; 7] = [
        Page::Dashboard,
        Page::Launch,
        Page::Instance,
        Page::Download,
        Page::Link,
        Page::Setup,
        Page::Other,
    ];
}

/// 实例页的子标签。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceTab {
    Overview,
    Mods,
    /// 版本设置（D3）
    Settings,
    /// 版本修改（D3）
    Modify,
    /// 整合包导出（D3）
    Export,
}

/// 下载页的子标签。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadTab {
    /// 原版游戏版本
    Game,
    /// 模组加载器
    Loader,
    /// 模组（Modrinth）
    Mods,
    /// 社区资源（五类：Mod/整合包/数据包/资源包/光影）
    Resources,
}

/// 版本清单筛选（对标 PCL 下载页的正式 / 快照 / 预发布 / 远古 / 愚人节）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionFilter {
    Release,
    Snapshot,
    Old,
    All,
}

impl VersionFilter {
    pub fn label(self) -> &'static str {
        match self {
            VersionFilter::Release => "正式版",
            VersionFilter::Snapshot => "快照",
            VersionFilter::Old => "远古版",
            VersionFilter::All => "全部",
        }
    }

    /// 判断某个版本条目是否属于本筛选。
    pub fn matches(self, id: &str, version_type: &str) -> bool {
        let is_april = id.contains("w14infinite")
            || id.contains("RV-Pre1")
            || id.eq_ignore_ascii_case("2.0")
            || id.eq_ignore_ascii_case("1.0-RV-Pre1");
        match self {
            VersionFilter::Release => version_type == "release",
            VersionFilter::Snapshot => {
                version_type == "snapshot"
                    || version_type == "pre-release"
                    || version_type == "release_candidate"
                    || is_april
            }
            VersionFilter::Old => {
                version_type == "old_alpha"
                    || version_type == "old_beta"
                    || id.starts_with("a1.")
                    || id.starts_with("b1.")
                    || id.starts_with("c0.")
                    || id.starts_with("rd-")
                    || id.starts_with("inf-")
                    || is_april
            }
            VersionFilter::All => true,
        }
    }
}

/// 设置页的子标签。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupTab {
    Launch,
    Download,
    Interface,
    System,
}

/// 其他页的子标签（帮助 / 关于）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OtherTab {
    About,
    Help,
}

/// 后台线程发回 UI 的消息。
pub enum Msg {
    Instances(Vec<Instance>),
    Java(Vec<JavaInstall>),
    Manifest(Box<VersionManifest>),
    Mods(Vec<ModInfo>),
    /// 加载器版本列表
    LoaderVersions(Vec<LoaderVersion>),
    /// Mod 搜索结果
    ModSearch(Vec<modrinth::SearchHit>),
    /// 社区资源搜索结果
    ResourceSearch(Vec<bcl_core::resources::ResourceHit>),
    /// 资源详情的版本文件列表
    ResourceVersions(String, Vec<bcl_core::modrinth::Version>),
    /// 自动下载的 Java 运行时已装好
    JavaInstalled(Box<JavaInstall>),
    /// 微软设备码
    MsDevice(Box<bcl_core::auth::DeviceCodeInfo>),
    /// 微软登录完成（身份信息 + refresh token）
    MsAuth(Box<AuthInfo>, String),
    /// 静默刷新微软令牌的结果
    MsRefreshed(Box<AuthInfo>, String),
    /// 静默刷新失败（退回离线，需要重新登录）
    MsRefreshFailed(String),
    /// 第三方登录结果
    ThirdLogin(Box<bcl_core::yggdrasil::LoginResult>, Vec<String>),
    /// 第三方登录失败
    ThirdLoginFailed(String),
    /// 微软登录失败
    MsFailed(String),
    /// 头像 PNG
    Skin(Vec<u8>),
    /// 皮肤原图 PNG（E7）
    SkinBody(Vec<u8>),
    /// N6：正版皮肤 UUID 查询完成
    PremiumIdentity(Box<AuthInfo>),
    /// Mod 更新检查结果
    ModUpdates(Vec<modrinth::ModUpdate>),
    /// 一台服务器的状态
    ServerState(String, Option<Box<ServerStatus>>),
    /// 某个操作完成（成功/失败）
    Done {
        title: String,
        result: Result<String, String>,
    },
    /// 整合包导入成功：带新建的实例 id，扫描完成后自动选中它
    ModpackInstalled(String),
    /// 普通提示
    Hint(String),
    /// 后台追加一行日志
    Log(String),
}

/// 版本页上的重命名 / 复制操作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstanceAction {
    Rename(String),
    Duplicate(String),
}

/// 一条浮动提示。
pub struct Hint {
    pub text: String,
    pub kind: HintKind,
    pub born: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HintKind {
    Info,
    Success,
    Error,
}

impl Hint {
    fn color(&self, p: Palette) -> Color32 {
        match self.kind {
            HintKind::Info => p.primary,
            HintKind::Success => p.success,
            HintKind::Error => p.danger,
        }
    }
}

/// 应用主体。
/// 一个通用弹窗实例（PCL MyMsgBox）。
pub struct GenericDialog {
    pub title: String,
    pub body: String,
    pub kind: widgets::DialogKind,
    pub buttons: Vec<widgets::DialogButton>,
    pub warn: bool,
    pub open: bool,
    /// 点击按钮后要执行的动作
    pub action: DialogAction,
}

/// 弹窗按钮触发的动作。
#[derive(Debug, Clone)]
pub enum DialogAction {
    /// 仅提示，无副作用
    None,
    /// 确认删除某个版本（点第一个按钮才执行）
    DeleteInstance(String),
    /// 提示信息
    Info,
}

/// 某个任务的完成消息是否应该清掉「当前任务」。
///
/// 用户可能在任务 A 运行中启动任务 B：此时 A 迟到的完成消息不该把 B 的
/// 进度面板清掉。用标题做归属判定（标题就是我们在 `task_title` 里存的值）。
fn should_clear_task(current_title: &str, done_title: &str) -> bool {
    current_title.is_empty() || current_title == done_title
}

/// 选择 Java 失败时的信息 + 建议安装的主版本。
///
/// 有了 `suggested_major`，"无法启动"弹窗里的「自动下载 Java」才能装对版本
/// （例如 1.8.9 + OptiFine 需要 Java 8，而不是机器上已有的 Java 21）。
struct JavaPickError {
    message: String,
    suggested_major: i32,
}

impl JavaPickError {
    fn new(message: String, suggested_major: i32) -> Self {
        Self {
            message,
            suggested_major: suggested_major.max(1),
        }
    }
}

pub struct App {
    pub rt: tokio::runtime::Runtime,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,

    pub settings: Arc<Settings>,
    pub dark: bool,

    pub page: Page,
    pub hints: Vec<Hint>,

    // 实例
    pub instances: Vec<Instance>,
    pub selected: usize,
    /// 收藏的版本 id（PCL `VersionFavorites`）
    pub version_favorites: Vec<String>,
    /// 隐藏的版本 id（PCL F11）
    pub version_hidden: Vec<String>,
    /// F11 临时显示隐藏版本
    pub temp_show_hidden_versions: bool,

    // Java
    pub java_list: Vec<JavaInstall>,
    pub java_scanning: bool,

    // 登录
    pub auth: AuthInfo,
    pub login_name: String,
    /// 保存过的离线账号
    pub accounts: Vec<String>,
    /// 微软设备码登录进行中的状态
    pub ms_device: Option<bcl_core::auth::DeviceCodeInfo>,
    pub ms_status: String,
    /// 启动后隐藏过启动器（用于游戏退出后恢复）
    launcher_hidden_by_game: bool,
    /// 最近一帧的 Context，用于退出时读窗口尺寸
    last_ctx: Option<egui::Context>,
    /// 自定义标题栏图片
    logo_texture: Option<egui::TextureHandle>,
    /// 背景图片（G3）
    pub background_texture: Option<egui::TextureHandle>,
    background_pending: Option<Vec<u8>>,
    /// F12 临时显示被隐藏的功能
    temp_show_hidden: bool,
    /// 其他页子标签
    pub other_tab: OtherTab,
    /// 帮助搜索词 / 当前打开的条目
    pub help_query: String,
    pub help_open: Option<bcl_core::help::HelpEntry>,
    pub help_entries: Vec<bcl_core::help::HelpEntry>,
    /// 通用弹窗（PCL MyMsgBox）
    pub dialog: Option<GenericDialog>,
    /// 背景音乐播放器（G4）
    pub music: bcl_core::music::MusicPlayer,
    /// G6：主页预设 id（dashboard = 默认仪表盘）
    pub home_preset: String,
    /// 自定义主页（来自 home.json）
    pub home_page: Option<bcl_core::homepage::HomePage>,
    /// 安全确认豁免（PCL HintCustomCommand）
    pub home_confirm_exempt: bool,
    /// 整合包导出配置窗口
    pub export_open: bool,
    pub export_config: bcl_core::export::ExportConfig,
    pub export_rules_available: Vec<String>,
    launcher_visible_mode: i64,
    pending_minimize: bool,
    pending_hide: bool,
    pending_close: bool,
    pending_restore: bool,
    /// 当前账号头像
    pub skin_texture: Option<egui::TextureHandle>,
    /// 等待解码的 PNG 字节
    skin_pending: Option<Vec<u8>>,
    /// 皮肤原图纹理
    pub skin_body_texture: Option<egui::TextureHandle>,
    skin_body_pending: Option<Vec<u8>>,
    /// 已经为哪个 UUID 取过头像
    skin_uuid: String,

    // 任务
    pub task: Option<Task>,
    /// 实例锁（对齐 PCL `McInstanceLock.IsLocked`）：
    /// 有任务在改某个版本时，禁止启动/删除/重命名它，避免读到半成品。
    pub instance_lock: bcl_core::instance::InstanceLock,
    pub task_title: String,

    // 日志
    pub log: Vec<String>,
    pub game: Option<GameProcess>,
    /// 正在运行的实例 id（用于崩溃分析定位日志）
    pub running_instance: Option<String>,
    /// 游戏是否已真正开始渲染（PCL ModWatcher 的窗口等待）
    pub game_started: bool,
    /// 用户主动点了「结束游戏」（此时非 0 退出码不该触发崩溃分析）。
    game_stopping_by_user: bool,
    /// 待设置的游戏窗口标题（窗口可能比日志标志晚出现，需重试）。
    pending_title: Option<(u32, String)>,
    /// 最近一次崩溃分析结果
    pub crash_report: Option<bcl_core::crash::CrashReport>,
    pub show_crash: bool,
    /// 启动前的硬错误（缺 Java、参数构造失败等），用常驻弹窗显示而不是一闪而过的 toast。
    pub launch_error: Option<String>,
    /// 弹窗里需要自动下载的 Java 主版本（None 表示不是缺 Java）。
    pub java_needed: Option<i32>,
    /// Java 重新扫描完成后自动重试启动（刚自动下载完 Java 的用户无需再点一次）
    pending_relaunch_after_java: bool,
    /// N8：待恢复的上次选中版本 id
    pending_version_select: String,
    /// 从「无法启动」弹窗点了「自动下载 Java」：装好后自动重试启动
    retry_launch_after_java: bool,
    /// 版本列表是否已经至少加载过一次（区分"还没扫完"和"真的没有版本"）
    instances_loaded: bool,
    /// 正在扫描版本列表（避免连续调用叠加多次全盘扫描）
    instances_scanning: bool,
    /// 扫描期间又有人要求刷新 → 扫完再补一次
    instances_rescan_pending: bool,
    /// BCL_AUTOLAUNCH：等实例和 Java 都就绪后再自动启动（截图 / 自动化用）
    pending_autolaunch: bool,

    // 下载页
    pub download_tab: DownloadTab,
    pub manifest: Option<VersionManifest>,
    pub manifest_loading: bool,
    pub show_snapshots: bool,
    /// 版本清单筛选（PCL 的正式/快照/预发布/远古/愚人节）
    pub version_filter: VersionFilter,
    pub search: String,

    // 外壳
    /// 底部面板目标高度（吸附值）
    pub sheet_target: f32,
    /// 底部面板当前高度
    pub sheet_height: f32,
    /// 顶栏搜索框
    pub palette_query: String,
    /// 搜索下拉是否展开
    pub palette_open: bool,
    /// 下载速度采样器
    pub speed: bcl_core::stats::SpeedSampler,
    /// 本次运行起点
    pub started_at: std::time::Instant,

    // 联机
    pub servers: Vec<ServerEntry>,
    pub server_selected: usize,
    /// key = "host:port"
    pub server_states: std::collections::HashMap<String, Option<ServerStatus>>,
    pub server_pinging: bool,
    pub server_input: String,
    pub server_name_input: String,
    /// 邀请码输入与解析结果（F3）
    pub invite_input: String,
    pub invite_result: Option<String>,
    /// 联机会话（EasyTier 进程）
    pub link: Option<bcl_core::link::LinkProcess>,
    pub link_status: String,
    /// 上次已展示的联机阶段（避免每帧重写状态文本、覆盖一次性提示）。
    pub link_stage_shown: Option<bcl_core::link::LinkStage>,
    pub link_code: String,
    pub link_game_address: String,

    // 加载器安装
    pub loader_kind: LoaderKind,
    /// 作为父版本的游戏版本（实例 id）
    pub loader_mc: String,
    pub loader_versions: Vec<LoaderVersion>,
    pub loader_versions_loading: bool,
    pub loader_pick: Option<String>,

    // 实例页
    pub instance_action: Option<InstanceAction>,
    pub instance_action_text: String,
    pub instance_tab: InstanceTab,
    pub mods: Vec<ModInfo>,
    pub mod_search: String,
    pub mod_results: Vec<modrinth::SearchHit>,
    /// 社区资源：当前类别、搜索词、结果、搜索中
    pub resource_kind: bcl_core::resources::ResourceKind,
    pub resource_query: String,
    pub resource_results: Vec<bcl_core::resources::ResourceHit>,
    pub resource_searching: bool,
    /// 当前打开的资源详情（项目 id + 标题）
    pub resource_detail: Option<(String, String)>,
    /// 详情里的版本文件
    pub resource_versions: Vec<bcl_core::modrinth::Version>,
    pub resource_versions_loading: bool,
    pub mod_searching: bool,
    /// 可更新的 Mod
    pub mod_updates: Vec<modrinth::ModUpdate>,
    pub mod_updating: bool,
    /// 本地 Mod 模糊搜索关键词
    pub mod_local_search: String,
    /// 批量选中的 Mod 路径
    pub mod_selected: std::collections::HashSet<PathBuf>,
    /// 第三方登录需要注入的 JVM 参数（javaagent / prefetched）
    pub third_jvm_args: Vec<String>,

    // 设置页
    pub setup_tab: SetupTab,

    // 整合包导入
    pub modpack_open: bool,
    pub modpack_path: String,

    // 启动页的附加选项
    pub launch_ram: u32,
    pub launch_server: String,

    // 截图模式（BCL_SCREENSHOT=/path/x.png），仅用于开发验证与文档
    screenshot_path: Option<String>,
    screenshot_delay: u32,
    frame_count: u32,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .expect("创建 tokio 运行时失败");

        let settings = Arc::new(Settings::load(&PATHS.appdata).unwrap_or_else(|e| {
            log::error!("读取设置失败：{e}");
            Settings::load(&std::env::temp_dir()).expect("无法创建设置")
        }));

        // BCL_DARK 便于截图 / 自动化验证深色主题
        let dark = match std::env::var("BCL_DARK") {
            Ok(v) => v != "0",
            Err(_) => settings.get_bool("UiDarkMode"),
        };
        let seed = settings.get_string("UiSeed");
        if !seed.is_empty() {
            theme::set_seed(&seed);
        }
        theme::install(&cc.egui_ctx, dark);

        let login_name = {
            let saved = settings.get_string("LoginLegacyName");
            if saved.is_empty() {
                "Steve".to_string()
            } else {
                saved
            }
        };

        let ram = settings.get_i64("VersionRam").clamp(512, 65536) as u32;
        let skin_type = settings.get_i64("LaunchSkinType");

        let (tx, rx) = channel();

        let mut app = App {
            rt,
            tx,
            rx,
            settings,
            dark,
            page: Page::Dashboard,
            hints: Vec::new(),
            instances: Vec::new(),
            selected: 0,
            version_favorites: Vec::new(),
            version_hidden: Vec::new(),
            temp_show_hidden_versions: false,
            java_list: Vec::new(),
            java_scanning: false,
            auth: auth::offline_with_skin(&login_name, auth::OfflineSkin::from_i64(skin_type)),
            login_name,
            accounts: Vec::new(),
            ms_device: None,
            ms_status: String::new(),
            launcher_hidden_by_game: false,
            last_ctx: None,
            logo_texture: None,
            background_texture: None,
            background_pending: None,
            temp_show_hidden: false,
            other_tab: OtherTab::About,
            help_query: String::new(),
            help_open: None,
            help_entries: Vec::new(),
            dialog: None,
            music: bcl_core::music::MusicPlayer::default(),
            home_preset: "dashboard".into(),
            home_page: None,
            home_confirm_exempt: false,
            export_open: false,
            export_config: bcl_core::export::ExportConfig::default(),
            export_rules_available: Vec::new(),
            launcher_visible_mode: 5,
            pending_minimize: false,
            pending_hide: false,
            pending_close: false,
            pending_restore: false,
            skin_texture: None,
            skin_pending: None,
            skin_body_texture: None,
            skin_body_pending: None,
            skin_uuid: String::new(),
            task: None,
            instance_lock: bcl_core::instance::InstanceLock::default(),
            task_title: String::new(),
            log: Vec::new(),
            game: None,
            running_instance: None,
            game_started: false,
            game_stopping_by_user: false,
            pending_title: None,
            crash_report: None,
            show_crash: false,
            launch_error: None,
            java_needed: None,
            pending_relaunch_after_java: false,
            pending_version_select: String::new(),
            retry_launch_after_java: false,
            instances_loaded: false,
            instances_scanning: false,
            instances_rescan_pending: false,
            pending_autolaunch: std::env::var("BCL_AUTOLAUNCH").is_ok(),
            download_tab: DownloadTab::Game,
            manifest: None,
            manifest_loading: false,
            show_snapshots: false,
            version_filter: VersionFilter::Release,
            search: String::new(),
            sheet_target: 0.0,
            sheet_height: 0.0,
            palette_query: String::new(),
            palette_open: false,
            speed: bcl_core::stats::SpeedSampler::default(),
            started_at: std::time::Instant::now(),
            servers: Vec::new(),
            server_selected: 0,
            server_states: std::collections::HashMap::new(),
            server_pinging: false,
            server_input: String::new(),
            server_name_input: String::new(),
            invite_input: String::new(),
            invite_result: None,
            link: None,
            link_status: String::new(),
            link_stage_shown: None,
            link_code: String::new(),
            link_game_address: String::new(),
            loader_kind: LoaderKind::Fabric,
            loader_mc: String::new(),
            loader_versions: Vec::new(),
            loader_versions_loading: false,
            loader_pick: None,
            instance_action: None,
            instance_action_text: String::new(),
            instance_tab: InstanceTab::Overview,
            mods: Vec::new(),
            mod_search: String::new(),
            mod_results: Vec::new(),
            resource_kind: bcl_core::resources::ResourceKind::Mod,
            resource_query: String::new(),
            resource_results: Vec::new(),
            resource_searching: false,
            resource_detail: None,
            resource_versions: Vec::new(),
            resource_versions_loading: false,
            mod_searching: false,
            mod_updates: Vec::new(),
            mod_updating: false,
            mod_local_search: String::new(),
            mod_selected: Default::default(),
            third_jvm_args: Vec::new(),
            setup_tab: SetupTab::Launch,
            modpack_open: false,
            modpack_path: String::new(),
            launch_ram: ram,
            launch_server: String::new(),
            screenshot_path: std::env::var("BCL_SCREENSHOT").ok(),
            screenshot_delay: std::env::var("BCL_SHOT_DELAY")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(90),
            frame_count: 0,
        };

        app.accounts = app
            .settings
            .get("LoginLegacyHistory")
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();

        app.servers = app
            .settings
            .get("ServerList")
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| serde_json::from_value::<ServerEntry>(v.clone()).ok())
                    .collect()
            })
            .unwrap_or_default();

        app.version_favorites = app
            .settings
            .get("VersionFavorites")
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        app.version_hidden = app
            .settings
            .get("VersionHidden")
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();

        // 初始页面（截图 / 自动化时用）
        if let Ok(page) = std::env::var("BCL_PAGE") {
            app.page = match page.to_lowercase().as_str() {
                "instance" | "version" => Page::Instance,
                "download" => Page::Download,
                "link" | "server" => Page::Link,
                "setup" | "settings" => Page::Setup,
                "other" | "about" => Page::Other,
                "launch" => Page::Launch,
                _ => Page::Dashboard,
            };
        }

        // 截图 / 调试：强制拉起底部面板
        if let Ok(v) = std::env::var("BCL_SHEET") {
            app.sheet_target = v.parse().unwrap_or(320.0);
            app.sheet_height = app.sheet_target;
        }

        // 子标签（截图 / 自动化时用）
        if let Ok(tab) = std::env::var("BCL_TAB") {
            match tab.as_str() {
                "loader" => app.download_tab = DownloadTab::Loader,
                "resources" => app.download_tab = DownloadTab::Resources,
                "help" => {
                    app.page = Page::Other;
                    app.other_tab = OtherTab::Help;
                }
                "mods" => {
                    app.instance_tab = InstanceTab::Mods;
                    app.download_tab = DownloadTab::Mods;
                }
                "ui" => app.setup_tab = SetupTab::Interface,
                "system" => app.setup_tab = SetupTab::System,
                "download" => app.setup_tab = SetupTab::Download,
                _ => {}
            }
        }

        // 恢复上次登录的微软账号（PCL 的 V2 缓存 + 静默刷新）
        app.restore_ms_account();

        // G4：初始化背景音乐（扫描 Musics/，按 UiMusic* 设置恢复）
        app.music.reload(&bcl_core::paths::PATHS.appdata);
        app.music.shuffle = app.settings.get_bool("UiMusicRandom");
        app.music.volume = (app.settings.get_i64("UiMusicVolume") / 10).clamp(0, 100) as u8;
        app.music.start_with_game = app.settings.get_bool("UiMusicStart");
        app.music.stop_with_game = app.settings.get_bool("UiMusicStop");
        if app.settings.get_bool("UiMusicAuto") && app.settings.get_bool("UiMusic") {
            app.music.play_next();
        }

        // G6：主页预设 / 本地 home.json / 联网缓存
        app.home_preset = app.settings.get_string("UiCustomPreset");
        if app.home_preset.is_empty() {
            app.home_preset = "dashboard".into();
        }
        match app.settings.get_i64("UiCustomType") {
            1 => {
                app.home_page =
                    bcl_core::homepage::HomePage::load_local(&bcl_core::paths::PATHS.appdata)
            }
            3 => app.home_page = Some(bcl_core::homepage::HomePage::preset(&app.home_preset)),
            _ => {}
        }
        app.home_confirm_exempt = app.settings.get_bool("HintCustomCommand");

        // G3：从 <appdata>/Pictures/ 随机挑一张背景图
        let pics = bcl_core::paths::PATHS.appdata.join("Pictures");
        if let Ok(rd) = std::fs::read_dir(&pics) {
            let files: Vec<std::path::PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file()
                        && p.extension()
                            .and_then(|s| s.to_str())
                            .map(|e| {
                                matches!(e.to_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp")
                            })
                            .unwrap_or(false)
                })
                .collect();
            if !files.is_empty() {
                let idx = (bcl_core::util::now_ms() as usize) % files.len();
                if let Ok(bytes) = std::fs::read(&files[idx]) {
                    app.background_pending = Some(bytes);
                }
            }
        }

        // N8：恢复上次选中的版本（PCL VersionSelect）
        app.pending_version_select = app.settings.get_string("VersionSelect");

        // 旧版第三方登录配置迁移：LoginNide*/LoginAuthServer → LoginThird*
        app.migrate_legacy_login();

        // N6：启动时按皮肤设置重建离线身份（正版皮肤模式会异步查 UUID）
        app.apply_skin_identity();

        // 初始扫描
        app.refresh_instances();
        app.refresh_java();
        app.refresh_skin();
        if app.page == Page::Link {
            app.ping_servers();
        }
        app
    }

    /// 启动时恢复微软账号：缓存未过期直接用；接近过期则用 refresh token 静默换新。
    fn restore_ms_account(&mut self) {
        if self.settings.get_string("LoginType") != "Ms" {
            return;
        }
        let refresh = self.settings.get_string("LoginMsRefresh");
        let name = self.settings.get_string("LoginMsName");
        let uuid = self.settings.get_string("LoginMsUuid");
        let access = self.settings.get_string("LoginMsAccess");
        let expires = self.settings.get_i64("LoginMsExpires");
        if name.is_empty() || uuid.is_empty() {
            return;
        }

        // 缓存还有效（留 12 小时余量）→ 直接恢复身份，不发网络请求
        if !access.is_empty() && expires > bcl_core::util::now_ms() + 12 * 3600 * 1000 {
            self.auth = AuthInfo {
                name: name.clone(),
                uuid: uuid.clone(),
                access_token: access,
                user_type: "msa".into(),
                skin_url: None,
            };
            self.login_name = name;
            self.log("已恢复上次的微软账号");
            return;
        }
        if refresh.is_empty() {
            self.settings.set("LoginType", "Legacy".to_string());
            return;
        }

        // 静默刷新
        let client_id = std::env::var("BCL_MS_CLIENT_ID")
            .unwrap_or_else(|_| self.settings.get_string("LoginMsClientId"));
        let Ok(client) = self.http() else {
            return;
        };
        let tx = self.sender();
        self.rt.spawn(async move {
            let login = bcl_core::auth::MsLogin::new(client, client_id);
            let result = async {
                let (ms_token, new_refresh) = login.refresh(&refresh).await?;
                let info = login.authenticate(&ms_token).await?;
                Ok::<_, anyhow::Error>((info, new_refresh))
            }
            .await;
            let msg = match result {
                Ok((info, new_refresh)) => Msg::MsRefreshed(Box::new(info), new_refresh),
                Err(e) => Msg::MsRefreshFailed(bcl_core::error::display_error(&e)),
            };
            let _ = tx.send(msg);
        });
    }

    // -----------------------------------------------------------------------
    // 后台任务辅助
    // -----------------------------------------------------------------------

    /// 自动化用：实例列表与 Java 扫描都到位后自动点一次"启动游戏"。
    fn maybe_autolaunch(&mut self) {
        if !self.pending_autolaunch || self.instances.is_empty() || self.java_scanning {
            return;
        }
        self.pending_autolaunch = false;
        self.launch_game();
    }

    fn sender(&self) -> Sender<Msg> {
        self.tx.clone()
    }

    fn http(&self) -> anyhow::Result<HttpClient> {
        HttpClient::from_settings(&self.settings)
    }

    // -----------------------------------------------------------------------
    // 数据刷新
    // -----------------------------------------------------------------------

    pub fn refresh_instances(&mut self) {
        // 装完一个组件会连着触发多次刷新；合并成一次扫描，扫完再补扫
        if self.instances_scanning {
            self.instances_rescan_pending = true;
            return;
        }
        self.instances_scanning = true;
        let tx = self.sender();
        self.rt.spawn(async move {
            let list = tokio::task::spawn_blocking(|| {
                let mut list = Instance::scan_all();
                for inst in &mut list {
                    let _ = inst.load();
                }
                list
            })
            .await
            .unwrap_or_default();
            let _ = tx.send(Msg::Instances(list));
        });
    }

    pub fn refresh_java(&mut self) {
        if self.java_scanning {
            return;
        }
        self.java_scanning = true;
        let tx = self.sender();
        let mut configured = {
            let mut v = Vec::new();
            let global = self.settings.get_string("LaunchArgumentJava");
            if !global.is_empty() {
                v.push(std::path::PathBuf::from(global));
            }
            v
        };
        // N4：关闭「自动搜索」时只探测已持久化的列表，不扫盘
        let auto = self.settings.get_bool("SystemJavaAutoSearch");
        if !auto {
            if let Some(arr) = self.settings.get("SystemJavaList").as_array() {
                for v in arr.iter().filter_map(|v| v.as_str()) {
                    configured.push(std::path::PathBuf::from(v));
                }
            }
            // 当前列表里的（含刚装好的）也要探测，避免只信任可能过期的持久化数据
            for j in &self.java_list {
                configured.push(j.path.clone());
            }
            configured.sort();
            configured.dedup();
            let removed: Vec<String> = self
                .settings
                .get("SystemJavaRemoved")
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            self.rt.spawn(async move {
                let list = bcl_core::java::probe_paths(configured).await;
                let list: Vec<_> = list
                    .into_iter()
                    .filter(|j| !removed.iter().any(|r| j.path.to_string_lossy() == *r))
                    .collect();
                let _ = tx.send(Msg::Java(list));
            });
            return;
        }
        self.rt.spawn(async move {
            let list = bcl_core::java::detect(configured).await;
            let _ = tx.send(Msg::Java(list));
        });
    }

    /// N4：把当前 Java 列表与「手动移除」记录落盘（PCL `SystemJavaList/Removed`）。
    fn persist_java_list(&mut self) {
        let paths: Vec<String> = self
            .java_list
            .iter()
            .map(|j| j.path.to_string_lossy().to_string())
            .collect();
        self.settings
            .set("SystemJavaList", serde_json::json!(paths));
        let _ = self.settings.save();
    }

    pub fn load_manifest(&mut self) {
        if self.manifest_loading {
            return;
        }
        self.manifest_loading = true;
        let client = match self.http() {
            Ok(c) => c,
            Err(e) => {
                self.hint_error(format!("创建网络客户端失败：{e}"));
                return;
            }
        };
        let tx = self.sender();
        self.rt.spawn(async move {
            let cancel = bcl_core::loader::CancelToken::new();
            let installer = Installer::new(client, DownloadOptions::default());
            match installer.fetch_manifest(&cancel).await {
                Ok(m) => {
                    let _ = tx.send(Msg::Manifest(Box::new(m)));
                }
                Err(e) => {
                    let _ = tx.send(Msg::Done {
                        title: "获取版本列表".into(),
                        result: Err(bcl_core::error::display_error(&e)),
                    });
                }
            }
        });
    }

    pub fn refresh_mods(&mut self) {
        let Some(inst) = self.instances.get(self.selected) else {
            return;
        };
        let mode = self.settings.get_i64("LaunchArgumentIndieV2");
        let dir = inst.mods_dir_for(mode);
        let tx = self.sender();
        self.rt.spawn(async move {
            let mods = tokio::task::spawn_blocking(move || bcl_core::mods::scan(&dir))
                .await
                .unwrap_or_default();
            let _ = tx.send(Msg::Mods(mods));
        });
    }

    // -----------------------------------------------------------------------
    // 提示
    // -----------------------------------------------------------------------

    pub fn hint(&mut self, text: impl Into<String>) {
        self.hints.push(Hint {
            text: text.into(),
            kind: HintKind::Info,
            born: 0.0,
        });
        if self.hints.len() > 6 {
            self.hints.remove(0);
        }
    }

    pub fn hint_success(&mut self, text: impl Into<String>) {
        self.hints.push(Hint {
            text: text.into(),
            kind: HintKind::Success,
            born: 0.0,
        });
        if self.hints.len() > 6 {
            self.hints.remove(0);
        }
    }

    pub fn hint_error(&mut self, text: impl Into<String>) {
        self.hints.push(Hint {
            text: text.into(),
            kind: HintKind::Error,
            born: 0.0,
        });
        if self.hints.len() > 6 {
            self.hints.remove(0);
        }
    }

    pub fn log(&mut self, line: impl Into<String>) {
        // UI 日志面板里的内容用户会截图/复制，与落盘日志一样先脱敏
        let line = bcl_core::logger::sanitize_line(&line.into());
        self.log.push(line);
        if self.log.len() > 1000 {
            self.log.remove(0);
        }
    }

    // -----------------------------------------------------------------------
    // 操作
    // -----------------------------------------------------------------------

    pub fn current_instance(&self) -> Option<&Instance> {
        self.instances.get(self.selected)
    }

    /// 安装一个原版版本。
    pub fn install_version(&mut self, id: String) {
        let client = match self.http() {
            Ok(c) => c,
            Err(e) => {
                self.hint_error(format!("创建网络客户端失败：{e}"));
                return;
            }
        };
        let opts = DownloadOptions::from_settings(&self.settings);
        let tx = self.sender();
        let task = self.begin_task_for(&format!("安装 {id}"), Some(&id));

        let _guard = self.rt.enter();
        let task_inner = task.clone();
        task.spawn(async move {
            let cancel = task_inner.cancel_token();
            let installer = Installer::new(client, opts);
            let result = installer.install_version(&id, &task_inner, &cancel).await;
            let msg = match result {
                Ok(()) => Msg::Done {
                    title: format!("安装 {id}"),
                    result: Ok("安装完成".into()),
                },
                Err(e) => Msg::Done {
                    title: format!("安装 {id}"),
                    result: Err(bcl_core::error::display_error(&e)),
                },
            };
            let _ = tx.send(msg);
            Ok(())
        });
    }

    /// 拉取加载器版本列表。
    pub fn load_loader_versions(&mut self) {
        if self.loader_versions_loading {
            return;
        }
        if self.loader_mc.is_empty() {
            self.hint_error("请先选择一个已安装的游戏版本");
            return;
        }
        let client = match self.http() {
            Ok(c) => c,
            Err(e) => {
                self.hint_error(format!("创建网络客户端失败：{e}"));
                return;
            }
        };
        self.loader_versions_loading = true;
        self.loader_versions.clear();
        self.loader_pick = None;

        let tx = self.sender();
        let loader = self.loader_kind;
        let mc = self.loader_mc.clone();
        self.rt.spawn(async move {
            let cancel = bcl_core::loader::CancelToken::new();
            let list = match loaders::list_versions(&client, loader, &mc, &cancel).await {
                Ok(list) => list,
                Err(e) => {
                    log::warn!("获取 {} 版本列表失败：{e}", loader.name());
                    Vec::new()
                }
            };
            let _ = tx.send(Msg::LoaderVersions(list));
        });
    }

    /// 安装选中的加载器。
    /// D8：给当前版本重装 / 更换模组加载器。
    /// 跳转到下载页的「模组加载器」，把父版本预填成当前版本。
    pub fn change_loader(&mut self, inst_id: &str) {
        // 换加载器要基于原版版本，沿继承链找到最根部
        let root = self
            .instances
            .iter()
            .find(|i| i.id == inst_id)
            .map(|i| i.root_version_id())
            .unwrap_or_else(|| inst_id.to_string());
        self.loader_mc = root;
        self.loader_versions.clear();
        self.loader_pick = None;
        self.page = Page::Download;
        self.download_tab = DownloadTab::Loader;
        self.hint("请选择要安装的新加载器版本");
        self.load_loader_versions();
    }

    /// D8：重装当前版本（先删 jar 和依赖，再走补全文件）。
    pub fn reinstall_instance(&mut self, inst_id: &str) {
        let Some(inst) = self.instances.iter().find(|i| i.id == inst_id).cloned() else {
            self.hint_error("版本不存在");
            return;
        };
        // 只删本版本自己的 jar，父版本（inheritsFrom）的 jar 保留
        let jar = inst.dir.join(format!("{}.jar", inst.id));
        if jar.is_file() {
            if let Err(e) = std::fs::remove_file(&jar) {
                self.hint_error(format!("删除旧 jar 失败：{e}"));
                return;
            }
        }
        self.selected = self
            .instances
            .iter()
            .position(|i| i.id == inst_id)
            .unwrap_or(self.selected);
        self.hint(format!("已清除 {} 的客户端 jar，开始重新补全", inst.id));
        self.repair_instance();
    }

    pub fn install_loader(&mut self) {
        let Some(pick) = self.loader_pick.clone() else {
            self.hint_error("请先选择一个加载器版本");
            return;
        };
        let mc = self.loader_mc.clone();
        if mc.is_empty() {
            self.hint_error("请先选择一个已安装的游戏版本");
            return;
        }
        let client = match self.http() {
            Ok(c) => c,
            Err(e) => {
                self.hint_error(format!("创建网络客户端失败：{e}"));
                return;
            }
        };

        let loader = self.loader_kind;
        // Forge / NeoForge 的 installer 需要用目标游戏版本要求的 Java 跑
        // （1.20 的 Forge 安装器要 Java 17+，固定用 Java 8 会直接失败）
        let required_major = bcl_core::java::required_major_for(&mc);
        let java_path =
            bcl_core::java::select_best(&self.java_list, required_major).map(|j| j.path.clone());
        if loader.needs_installer() && java_path.is_none() {
            self.hint_error(format!(
                "没有找到满足要求的 Java {required_major}，装 {:?} 会失败；请先在设置里安装 Java",
                loader.name()
            ));
            return;
        }
        if loader.needs_installer() && java_path.is_none() {
            self.hint_error("安装 Forge/NeoForge 需要先配置 Java");
            return;
        }

        let title = format!("安装 {} {}", loader.name(), pick);
        let lock_id = self.loader_mc.clone();
        let task = self.begin_task_for(&title, Some(&lock_id));
        let tx = self.sender();
        let done_title = title.clone();

        let _guard = self.rt.enter();
        let task_inner = task.clone();
        task.spawn(async move {
            let cancel = task_inner.cancel_token();
            let result = loaders::install(
                &client,
                java_path.as_deref(),
                loader,
                &mc,
                &pick,
                &task_inner,
                &cancel,
            )
            .await;
            let msg = match result {
                Ok(id) => Msg::Done {
                    title: done_title.clone(),
                    result: Ok(format!("已创建版本 {id}")),
                },
                Err(e) => Msg::Done {
                    title: done_title,
                    result: Err(bcl_core::error::display_error(&e)),
                },
            };
            let _ = tx.send(msg);
            Ok(())
        });
    }

    /// 执行版本页上的重命名 / 复制。
    pub fn run_instance_action(&mut self) {
        let Some(action) = self.instance_action.clone() else {
            return;
        };
        let new_name = self.instance_action_text.trim().to_string();
        if new_name.is_empty() {
            self.hint_error("名字不能为空");
            return;
        }
        let new_id = bcl_core::paths::sanitize_file_name(&new_name);

        let source_id = match &action {
            InstanceAction::Rename(old) | InstanceAction::Duplicate(old) => old.clone(),
        };
        if self.instance_locked(&source_id) {
            self.hint_error(format!("版本 {source_id} 正在被修改，请稍后再操作！"));
            return;
        }

        let result = match &action {
            InstanceAction::Rename(old) => {
                if *old == new_id {
                    self.hint("名字没有变化");
                    return;
                }
                bcl_core::instance::rename_instance(old, &new_id)
            }
            InstanceAction::Duplicate(src) => bcl_core::instance::clone_instance(src, &new_id),
        };

        match result {
            Ok(()) => {
                self.instance_action = None;
                self.instance_action_text.clear();
                self.hint_success(match action {
                    InstanceAction::Rename(_) => format!("已重命名为 {new_id}"),
                    InstanceAction::Duplicate(_) => format!("已复制为 {new_id}"),
                });
                self.refresh_instances();
            }
            Err(e) => self.hint_error(bcl_core::error::display_error(&e)),
        }
    }

    /// 把当前版本导出成 zip。
    /// 打开整合包导出配置窗口（PCL PageInstanceExport）。
    pub fn open_export_config(&mut self) {
        let Some(inst) = self.current_instance().cloned() else {
            if !self.instances_loaded {
                self.hint("版本列表还在加载，请稍候再试");
            } else {
                self.hint_error("还没有安装任何版本，请先到「下载」装一个");
            }
            return;
        };
        self.export_config =
            bcl_core::export::ExportConfig::load(&bcl_core::export::config_path(&inst.dir));
        if self.export_config.name.is_empty() {
            self.export_config.name = inst.display_name();
        }
        self.export_rules_available = bcl_core::export::scan_rules(&inst.dir);
        self.export_open = true;
    }

    /// 按当前配置真正导出整合包。
    pub fn run_export(&mut self) {
        let Some(inst) = self.current_instance().cloned() else {
            return;
        };
        let _ = self
            .export_config
            .save(&bcl_core::export::config_path(&inst.dir));
        let target = bcl_core::paths::PATHS.base.join(format!(
            "{}.zip",
            bcl_core::paths::sanitize_file_name(&self.export_config.name)
        ));
        match bcl_core::export::export_with_config(&inst.dir, &target, &self.export_config) {
            Ok(count) => {
                self.hint_success(format!("已导出 {count} 个文件到 {}", target.display()));
                let _ = bcl_core::util::open_folder(&bcl_core::paths::PATHS.base);
                self.export_open = false;
            }
            Err(e) => self.hint_error(bcl_core::error::display_error(&e)),
        }
    }

    /// 快速导出（跳过配置，打包整个版本目录）。
    pub fn export_instance(&mut self) {
        let Some(inst) = self.current_instance().cloned() else {
            self.hint_error("请先选择一个版本");
            return;
        };
        let target = bcl_core::paths::PATHS.base.join(format!(
            "{}.zip",
            bcl_core::paths::sanitize_file_name(&inst.id)
        ));
        match bcl_core::instance::export_to_zip(&inst.id, &target) {
            Ok(count) => {
                self.hint_success(format!("已导出 {count} 个文件到 {}", target.display()));
                let _ = bcl_core::util::open_folder(&bcl_core::paths::PATHS.base);
            }
            Err(e) => self.hint_error(bcl_core::error::display_error(&e)),
        }
    }

    /// 检查已安装 Mod 的更新。
    pub fn check_mod_updates(&mut self) {
        if self.mod_updating {
            return;
        }
        let Some(inst) = self.current_instance().cloned() else {
            self.hint_error("请先选择一个版本");
            return;
        };
        let client = match self.http() {
            Ok(c) => c,
            Err(e) => {
                self.hint_error(format!("创建网络客户端失败：{e}"));
                return;
            }
        };

        self.mod_updating = true;
        self.mod_updates.clear();
        let tx = self.sender();
        let mode = self.settings.get_i64("LaunchArgumentIndieV2");
        let mods_dir = inst.mods_dir_for(mode);
        self.rt.spawn(async move {
            let dir = mods_dir;
            // 哈希计算是 CPU/IO 活，丢到阻塞线程池
            let hashed = tokio::task::spawn_blocking(move || {
                let mut out: Vec<(String, String)> = Vec::new();
                for file in bcl_core::util::list_files(&dir) {
                    let name = file
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string();
                    if !name.to_lowercase().ends_with(".jar") {
                        continue;
                    }
                    if let Ok(sha1) = bcl_core::util::sha1_file(&file) {
                        out.push((sha1, name));
                    }
                }
                out
            })
            .await
            .unwrap_or_default();

            if hashed.is_empty() {
                let _ = tx.send(Msg::ModUpdates(Vec::new()));
                return;
            }

            let names: std::collections::HashMap<String, String> = hashed
                .iter()
                .map(|(sha1, name)| (sha1.clone(), name.clone()))
                .collect();
            let hashes: Vec<String> = hashed.iter().map(|(sha1, _)| sha1.clone()).collect();

            let cancel = bcl_core::loader::CancelToken::new();
            let mut updates =
                modrinth::check_updates(&client, &hashes, &inst.mc_version, inst.loader, &cancel)
                    .await
                    .unwrap_or_else(|e| {
                        log::warn!("检查更新失败：{e}");
                        Vec::new()
                    });

            for update in &mut updates {
                if let Some(name) = names.get(&update.old_sha1) {
                    update.old_file = name.clone();
                }
            }
            updates.retain(|u| !u.old_file.is_empty());
            let _ = tx.send(Msg::ModUpdates(updates));
        });
    }

    /// 一键更新全部 Mod。
    pub fn update_all_mods(&mut self) {
        if self.mod_updates.is_empty() {
            return;
        }
        let Some(inst) = self.current_instance().cloned() else {
            return;
        };
        let client = match self.http() {
            Ok(c) => c,
            Err(e) => {
                self.hint_error(format!("创建网络客户端失败：{e}"));
                return;
            }
        };

        let updates = std::mem::take(&mut self.mod_updates);
        let title = format!("更新 {} 个 Mod", updates.len());
        let task = self.begin_task(&title);
        let tx = self.sender();
        let done_title = title.clone();

        let _guard = self.rt.enter();
        let task_inner = task.clone();
        let mode = self.settings.get_i64("LaunchArgumentIndieV2");
        let mods_dir_for_task = inst.mods_dir_for(mode);
        task.spawn(async move {
            let cancel = task_inner.cancel_token();
            let mods_dir = mods_dir_for_task;
            let mut ok = 0usize;
            let mut fail = 0usize;

            for (idx, update) in updates.iter().enumerate() {
                task_inner.set_message(format!(
                    "更新 {}/{}：{}",
                    idx + 1,
                    updates.len(),
                    update.new_file
                ));
                task_inner.set_progress(idx as f64 / updates.len() as f64);

                let target = mods_dir.join(&update.new_file);
                let files = vec![modules_download_file(&target, update)];
                let downloader = bcl_core::download::Downloader::new(
                    client.clone(),
                    bcl_core::download::DownloadOptions {
                        tolerate_failures: true,
                        ..Default::default()
                    },
                );
                match downloader.run(files, &task_inner, &cancel).await {
                    Ok(stats) if stats.failed == 0 => {
                        // 删掉旧文件
                        if !update.old_file.is_empty() {
                            let _ = std::fs::remove_file(mods_dir.join(&update.old_file));
                        }
                        ok += 1;
                    }
                    _ => fail += 1,
                }
            }

            task_inner.set_progress(1.0);
            let _ = tx.send(Msg::Done {
                title: done_title,
                result: Ok(format!("成功 {ok} 个，失败 {fail} 个")),
            });
            Ok(())
        });
    }

    /// 把服务器列表写回设置。
    fn save_servers(&mut self) {
        self.settings
            .set("ServerList", serde_json::json!(self.servers));
        let _ = self.settings.save();
    }

    /// 添加一个服务器（从输入框）。
    pub fn add_server(&mut self) {
        let input = self.server_input.trim().to_string();
        if input.is_empty() {
            self.hint_error("请填写服务器地址");
            return;
        }
        let name = self.server_name_input.trim();
        let name = if name.is_empty() {
            None
        } else {
            Some(name.to_string())
        };

        match ServerEntry::parse(&input, name) {
            Ok(entry) => {
                let key = entry.display_address();
                if self.servers.iter().any(|s| s.display_address() == key) {
                    self.hint_error("该服务器已在列表里");
                    return;
                }
                self.hint_success(format!("已添加 {}", key));
                self.servers.push(entry);
                self.server_input.clear();
                self.server_name_input.clear();
                self.save_servers();
                self.ping_servers();
            }
            Err(e) => self.hint_error(bcl_core::error::display_error(&e)),
        }
    }

    /// 删除第 idx 个服务器。
    pub fn remove_server(&mut self, idx: usize) {
        if idx >= self.servers.len() {
            return;
        }
        let removed = self.servers.remove(idx);
        self.server_states.remove(&removed.display_address());
        if self.server_selected >= self.servers.len() {
            self.server_selected = self.servers.len().saturating_sub(1);
        }
        self.save_servers();
    }

    /// 查询所有服务器的状态。
    pub fn ping_servers(&mut self) {
        if self.server_pinging || self.servers.is_empty() {
            return;
        }
        self.server_pinging = true;
        let tx = self.sender();
        let list = self.servers.clone();
        self.rt.spawn(async move {
            let mut set = tokio::task::JoinSet::new();
            for entry in list {
                let tx = tx.clone();
                set.spawn(async move {
                    let key = entry.display_address();
                    // F2：先解析 SRV（DNS 是阻塞调用，放 spawn_blocking 里）
                    let addr = entry.address.clone();
                    let port = entry.port;
                    let resolved =
                        tokio::task::spawn_blocking(move || bcl_core::server::resolve_srv(&addr))
                            .await
                            .ok()
                            .flatten();
                    let (host, target_port, srv) = match resolved {
                        Some(t) => (t.host.clone(), t.port, Some(t)),
                        None => (entry.address.clone(), port, None),
                    };
                    let mut status = bcl_core::server::ping(
                        &host,
                        target_port,
                        std::time::Duration::from_secs(6),
                    )
                    .await;
                    if let Ok(st) = &mut status {
                        if let Some(t) = srv {
                            st.srv_target = Some(format!("{}:{}", t.host, t.port));
                        }
                    }
                    let _ = tx.send(Msg::ServerState(key, status.ok().map(Box::new)));
                });
            }
            while set.join_next().await.is_some() {}
        });
    }

    /// 联机：作为房主创建房间（启动 EasyTier + 生成邀请码）。
    pub fn start_link_host(&mut self) {
        if self.link.is_some() {
            self.hint("已有联机会话在运行");
            return;
        }
        let port = self.settings.get_i64("LinkServerPort").clamp(1024, 65535) as u16;
        let Some(bin) = self.link_binary() else {
            return;
        };
        let ports = match bcl_core::link::free_ports(port) {
            Ok(p) => p,
            Err(e) => {
                self.hint_error(e.to_string());
                return;
            }
        };
        let random = |n: usize| -> String {
            let seed = bcl_core::util::now_ms() as u64;
            let base = format!("{seed:x}{:x}", std::process::id());
            base.chars()
                .rev()
                .take(n)
                .collect::<String>()
                .to_uppercase()
        };
        let name = random(5);
        let secret = random(5);
        let cfg = bcl_core::link::LinkConfig {
            server_port: port,
            network_name: name.clone(),
            network_secret: secret.clone(),
            role: bcl_core::link::Role::Host,
            peers: self.link_peers(),
            latency_first: self.settings.get_i64("LinkLatencyMode") == 1,
            identify: self.machine_identify(),
        };
        match bcl_core::link::LinkProcess::spawn(&bin, &cfg, ports) {
            Ok(p) => {
                self.link_code = bcl_core::invite::make_invite_code(
                    port,
                    &name,
                    &secret,
                    bcl_core::link::DEFAULT_PEER_ID,
                );
                // 立刻复制完整邀请文案，方便发给朋友
                bcl_core::util::copy_to_clipboard(&format!(
                    "在 BCL 启动器中输入邀请码【{}】，即可加入联机房间！",
                    self.link_code
                ));
                self.link_game_address = cfg.game_address(&ports);
                self.link_stage_shown = None;
                self.link_status = format!("房间已创建，监听端口 {port}，邀请码已复制");
                self.log(format!("创建联机房间：{}", self.link_code));
                self.link = Some(p);
                self.hint_success("房间已创建，邀请码已复制");
            }
            Err(e) => self.hint_error(format!("启动联机模块失败：{e}")),
        }
    }

    /// 联机：用邀请码加入房间（客户端 + 端口转发）。
    pub fn join_link(&mut self, code: &str) {
        if self.link.is_some() {
            self.hint("已有联机会话在运行，请先关闭");
            return;
        }
        let parsed = match bcl_core::invite::parse(code) {
            Ok(c) => c,
            Err(e) => {
                self.hint_error(e);
                return;
            }
        };
        let Some(bin) = self.link_binary() else {
            return;
        };
        let ports = match bcl_core::link::free_ports(parsed.port) {
            Ok(p) => p,
            Err(e) => {
                self.hint_error(e.to_string());
                return;
            }
        };
        let cfg = bcl_core::link::LinkConfig {
            server_port: parsed.port,
            network_name: parsed.network_name.clone(),
            network_secret: parsed.network_secret.clone(),
            role: bcl_core::link::Role::Client,
            // 按邀请码里的节点 ID 选，保证与房主连到同一个发现节点
            peers: bcl_core::link::peers_for_invite(
                parsed.node_id,
                &self.settings.get_string("LinkCustomPeer"),
            ),
            latency_first: self.settings.get_i64("LinkLatencyMode") == 1,
            identify: self.machine_identify(),
        };
        match bcl_core::link::LinkProcess::spawn(&bin, &cfg, ports) {
            Ok(p) => {
                self.link_game_address = cfg.game_address(&ports);
                self.link_code = parsed.raw.clone();
                self.link_stage_shown = None;
                self.link_status = format!("正在加入房间（转发端口 {}）…", ports.client_port);
                self.log(format!("加入联机房间：{}", parsed.raw));
                self.link = Some(p);
            }
            Err(e) => self.hint_error(format!("启动联机模块失败：{e}")),
        }
    }

    /// 按设置里的下载地址拉取联机模块（EasyTier），完成后提示可用。
    pub fn download_link_module(&mut self) {
        let url = self.settings.get_string("LinkModuleUrl");
        if let Err(e) = bcl_core::link::validate_module_url(&url) {
            self.hint_error(e);
            return;
        }
        let client = match self.http() {
            Ok(c) => c,
            Err(e) => {
                self.hint_error(format!("创建网络客户端失败：{e}"));
                return;
            }
        };
        let title = "下载联机模块".to_string();
        let task = self.begin_task(&title);
        let tx = self.sender();
        let _guard = self.rt.enter();
        let task_inner = task.clone();
        task.spawn(async move {
            let cancel = task_inner.cancel_token();
            let result = bcl_core::link::download_module(&client, &url, &task_inner, &cancel).await;
            let msg = match result {
                Ok(path) => Msg::Done {
                    title: title.clone(),
                    result: Ok(format!("联机模块已就绪：{}", path.display())),
                },
                Err(e) => Msg::Done {
                    title: title.clone(),
                    result: Err(bcl_core::error::display_error(&e)),
                },
            };
            let _ = tx.send(msg);
            Ok(())
        });
    }

    /// 关闭联机会话。
    pub fn stop_link(&mut self) {
        if let Some(mut p) = self.link.take() {
            p.kill();
            self.log("联机会话已关闭");
        }
        self.link_status.clear();
        self.link_stage_shown = None;
        self.link_code.clear();
        self.link_game_address.clear();
    }

    /// 联机模块所在目录（设置里填了就用，否则自动查找）。
    fn link_binary(&mut self) -> Option<std::path::PathBuf> {
        let custom = self.settings.get_string("LinkEasyTierPath");
        let extra: Vec<std::path::PathBuf> = if custom.trim().is_empty() {
            Vec::new()
        } else {
            vec![std::path::PathBuf::from(custom)]
        };
        match bcl_core::link::find_binary(&extra) {
            Some(p) => Some(p),
            None => {
                let dir = bcl_core::link::default_module_dir();
                let non_exec = bcl_core::link::non_executable_candidates(&extra);
                if let Some(p) = non_exec.first() {
                    self.hint_error(format!(
                        "联机模块存在但没有执行权限：{}。请给它加执行位（Linux/macOS 上执行 chmod +x）",
                        p.display()
                    ));
                } else {
                    self.hint_error(format!(
                        "没找到联机模块（EasyTier）。请把 easytier-core 放到 {}，\
                         或在「设置 · 联机」里指定目录/填写下载地址",
                        dir.display()
                    ));
                }
                None
            }
        }
    }

    fn link_peers(&self) -> Vec<String> {
        // 空设置时由 core 回退到内置公共节点，否则两边都没有 -p，
        // 跨网段无法组网（PCL 会从它的配置服务拉取节点列表）。
        bcl_core::link::resolve_peers(&self.settings.get_string("LinkCustomPeer"))
    }

    fn machine_identify(&self) -> String {
        std::env::var("HOSTNAME")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("bcl-{}", std::process::id()))
    }

    /// 每帧刷新联机状态（进程是否还活着 / 是否已连上）。
    fn link_tick(&mut self) {
        let Some(p) = self.link.as_mut() else { return };
        let alive = p.running();
        let stage = p.stage();
        let role = p.role;
        if !alive {
            // 进程退出时把 EasyTier 的最近日志转存到启动器日志面板：
            // 否则 `Arc<Mutex<Vec>>` 随 LinkProcess 一起被 drop，
            // 提示「请查看日志」但用户根本看不到任何内容（PCL 会把
            // LogHistory 直接塞进失败提示里）。
            let recent = p.recent_log(20);
            self.link = None;
            self.link_stage_shown = None;
            self.link_status = "联机模块已退出".into();
            if recent.is_empty() {
                self.log("联机模块已退出（没有留下任何输出）");
            } else {
                self.log("联机模块已退出，最近输出：");
                for line in recent {
                    self.log(format!("  {line}"));
                }
            }
            self.hint_error("联机模块已退出，请查看运行日志");
            return;
        }
        // 只在阶段变化时改文案：每帧无条件赋值会把「房间已创建，监听端口
        // N」这类一次性提示瞬间冲掉，而端口号恰恰是房主最需要看到的。
        if self.link_stage_shown == Some(stage) {
            return;
        }
        self.link_stage_shown = Some(stage);
        self.link_status = match (role, stage) {
            (_, bcl_core::link::LinkStage::Starting) => "正在连接联机节点……".into(),
            (bcl_core::link::Role::Host, bcl_core::link::LinkStage::NodeReady) => {
                "已连上联机节点，把邀请码发给朋友；对方进房间前请先别关".into()
            }
            (bcl_core::link::Role::Client, bcl_core::link::LinkStage::NodeReady) => {
                let addr = self.link_game_address.clone();
                // 日志不能证明 P2P 已打通（PCL 要额外查 Ping），所以只说
                // 「可以尝试」，不说「已连接房主」，避免用户进游戏后一脸茫然
                format!("节点已就绪，可尝试在游戏里连 {addr}（若连不上请检查邀请码）")
            }
        };
    }

    /// 启动游戏并直接进入某个服务器。
    pub fn join_server(&mut self, idx: usize) {
        let Some(entry) = self.servers.get(idx).cloned() else {
            return;
        };
        self.launch_server = entry.display_address();
        self.page = Page::Launch;
        self.hint(format!("将进入 {}", self.launch_server));
        self.launch_game();
    }

    /// 切换/添加一个离线账号。
    pub fn login_offline(&mut self, name: &str) {
        let name = name.trim().to_string();
        if name.is_empty() {
            self.hint_error("玩家名不能为空");
            return;
        }
        self.login_name = name.clone();
        self.apply_skin_identity();
        self.settings.set("LoginLegacyName", name.clone());

        // 维护历史列表（去重、最多 8 个）
        self.accounts.retain(|a| a != &name);
        self.accounts.insert(0, name.clone());
        self.accounts.truncate(8);
        self.settings
            .set("LoginLegacyHistory", serde_json::json!(self.accounts));
        let _ = self.settings.save();

        self.refresh_skin();
        self.hint_success(format!("已切换到离线账号 {name}"));
    }

    /// N6：按 `LaunchSkinType` 应用离线皮肤身份。
    ///
    /// 模式 3（正版皮肤）需要先查正版 UUID，走异步；其它模式同步即可。
    pub fn apply_skin_identity(&mut self) {
        let kind = bcl_core::auth::OfflineSkin::from_i64(self.settings.get_i64("LaunchSkinType"));
        if self.auth.user_type != "legacy" {
            return; // 正版登录时皮肤由账号自带，不改
        }
        let name = self.login_name.clone();
        if kind != bcl_core::auth::OfflineSkin::Premium {
            self.auth = bcl_core::auth::offline_with_skin(&name, kind);
            self.refresh_skin();
            return;
        }
        let premium = self.settings.get_string("LaunchSkinName");
        if premium.trim().is_empty() {
            self.hint_error("「正版皮肤」模式需要先在设置里填写正版玩家名");
            self.auth =
                bcl_core::auth::offline_with_skin(&name, bcl_core::auth::OfflineSkin::Random);
            return;
        }
        let Ok(client) = self.http() else {
            return;
        };
        let tx = self.sender();
        self.rt.spawn(async move {
            let cancel = bcl_core::loader::CancelToken::new();
            let uuid = bcl_core::auth::mojang_uuid(&client, &premium, &cancel).await;
            if uuid.is_none() {
                let _ = tx.send(Msg::Hint(format!(
                    "查不到正版玩家「{premium}」的皮肤，已退回普通离线皮肤"
                )));
            }
            let info = bcl_core::auth::offline_with_premium_skin(&name, &premium, uuid);
            let _ = tx.send(Msg::PremiumIdentity(Box::new(info)));
        });
    }

    /// 拉取当前账号的头像（UUID 变化时才真的请求）。
    pub fn refresh_skin(&mut self) {
        let uuid = self.auth.uuid.clone();
        if uuid.is_empty() || uuid == self.skin_uuid {
            return;
        }
        self.skin_uuid = uuid.clone();
        let client = match self.http() {
            Ok(c) => c,
            Err(_) => return,
        };
        let tx = self.sender();
        self.rt.spawn(async move {
            let cancel = bcl_core::loader::CancelToken::new();
            match bcl_core::skin::fetch_avatar(&client, &uuid, &cancel).await {
                Ok(bytes) => {
                    let _ = tx.send(Msg::Skin(bytes));
                }
                Err(e) => log::debug!("获取头像失败：{e}"),
            }
            // E7：同时取皮肤原图，供 2D 预览与换肤入口使用
            if let Ok(bytes) = bcl_core::skin::fetch_skin(&client, &uuid, &cancel).await {
                let _ = tx.send(Msg::SkinBody(bytes));
            }
        });
    }

    /// 启动微软设备码登录。
    /// 第三方登录（统一通行证 / Authlib-Injector）。
    pub fn login_third(&mut self) {
        let kind = match self.settings.get_string("LoginThirdKind").as_str() {
            "Nide" | "nide" => bcl_core::yggdrasil::LoginKind::Nide,
            _ => bcl_core::yggdrasil::LoginKind::Auth,
        };
        let username = self.settings.get_string("LoginThirdName");
        let password = self.settings.get_string("LoginThirdPass");
        let mut base_url = self.settings.get_string("LoginThirdServer");
        if base_url.trim().is_empty() {
            // 版本级地址优先
            if let Some(inst) = self.current_instance() {
                let s = inst.load_settings();
                let v = if kind == bcl_core::yggdrasil::LoginKind::Nide {
                    s.get_string("VersionServerNide")
                } else {
                    s.get_string("VersionServerAuthServer")
                };
                if !v.trim().is_empty() {
                    base_url = v;
                }
            }
        }
        if base_url.trim().is_empty() {
            self.hint_error("请先填写认证服务器地址（设置 → 启动 → 第三方登录）");
            return;
        }
        if username.trim().is_empty() || password.is_empty() {
            self.hint_error("请先填写第三方登录账号与密码");
            return;
        }
        let req = bcl_core::yggdrasil::LoginRequest {
            kind,
            username,
            password,
            base_url: base_url.clone(),
        };
        let cache = serde_json::from_value::<bcl_core::yggdrasil::LoginCache>(
            self.settings.get("LoginThirdCache"),
        )
        .unwrap_or_default();
        let Ok(client) = self.http() else {
            self.hint_error("创建网络客户端失败");
            return;
        };
        let tx = self.sender();
        let jar_dir = bcl_core::paths::PATHS.appdata.clone();
        self.hint("正在登录第三方认证服务器…");
        self.rt.spawn(async move {
            let result = async {
                let r = bcl_core::yggdrasil::login(&client, &req, cache).await?;
                let prefetched = if r.kind == bcl_core::yggdrasil::LoginKind::Auth {
                    bcl_core::yggdrasil::prefetch_metadata(&client, &base_url).await
                } else {
                    None
                };
                let java_major = 21;
                let args = bcl_core::yggdrasil::launch_args(
                    r.kind,
                    &base_url,
                    &jar_dir,
                    prefetched.as_deref(),
                    java_major,
                );
                Ok::<_, anyhow::Error>((r, args))
            }
            .await;
            let msg = match result {
                Ok((r, args)) => Msg::ThirdLogin(Box::new(r), args),
                Err(e) => Msg::ThirdLoginFailed(bcl_core::error::display_error(&e)),
            };
            let _ = tx.send(msg);
        });
    }

    /// 把 PCL 老版本的第三方登录键迁移到 BCL 的 `LoginThird*`。
    fn migrate_legacy_login(&mut self) {
        if !self
            .settings
            .get_string("LoginThirdServer")
            .trim()
            .is_empty()
        {
            return;
        }
        let nide = self.settings.get_string("LoginNideServer");
        let auth = self.settings.get_string("LoginAuthServer");
        let (server, kind) = if !nide.trim().is_empty() {
            (nide, "Nide")
        } else if !auth.trim().is_empty() {
            (auth, "Auth")
        } else {
            return;
        };
        self.settings.set("LoginThirdServer", server);
        self.settings.set("LoginThirdKind", kind.to_string());
        let email = self.settings.get_string("LoginNideEmail");
        if !email.trim().is_empty() {
            self.settings.set("LoginThirdName", email);
        }
        let pass = self.settings.get_string("LoginNidePass");
        if !pass.is_empty() {
            self.settings.set("LoginThirdPass", pass);
        }
        let _ = self.settings.save();
        self.log("已从旧版配置迁移第三方登录设置");
    }

    /// N5：切换到已保存的另一个微软账号（用它的 refresh token 静默刷新）。
    pub fn switch_ms_account(&mut self, name: &str) {
        let accounts = auth::MsAccounts::from_json(&self.settings.get_string("LoginMsJson"));
        let Some(refresh) = accounts.get(name).map(str::to_string) else {
            self.hint_error(format!("没有保存过账号 {name} 的令牌"));
            return;
        };
        let client_id = std::env::var("BCL_MS_CLIENT_ID")
            .unwrap_or_else(|_| self.settings.get_string("LoginMsClientId"));
        let Ok(client) = self.http() else {
            return;
        };
        let tx = self.sender();
        self.hint(format!("正在切换到 {name}…"));
        self.rt.spawn(async move {
            let login = bcl_core::auth::MsLogin::new(client, client_id);
            let result = async {
                let (token, new_refresh) = login.refresh(&refresh).await?;
                let info = login.authenticate(&token).await?;
                Ok::<_, anyhow::Error>((info, new_refresh))
            }
            .await;
            let msg = match result {
                Ok((info, rt)) => Msg::MsRefreshed(Box::new(info), rt),
                Err(e) => Msg::MsRefreshFailed(bcl_core::error::display_error(&e)),
            };
            let _ = tx.send(msg);
        });
    }

    pub fn start_ms_login(&mut self) {
        if self.ms_device.is_some() {
            return;
        }
        let client_id = std::env::var("BCL_MS_CLIENT_ID")
            .unwrap_or_else(|_| self.settings.get_string("LoginMsClientId"));

        let client = match self.http() {
            Ok(c) => c,
            Err(e) => {
                self.hint_error(format!("创建网络客户端失败：{e}"));
                return;
            }
        };

        let tx = self.sender();
        self.ms_status = "正在申请设备码…".into();
        self.rt.spawn(async move {
            let login = bcl_core::auth::MsLogin::new(client.clone(), client_id);
            let device = match login.request_device_code().await {
                Ok(d) => d,
                Err(e) => {
                    let _ = tx.send(Msg::MsFailed(bcl_core::error::display_error(&e)));
                    return;
                }
            };
            let _ = tx.send(Msg::MsDevice(Box::new(device.clone())));

            // 轮询令牌 → 换 Minecraft 身份
            let cancel = bcl_core::loader::CancelToken::new();
            let result = async {
                let (ms_token, refresh) = login.poll_token(&device, &cancel).await?;
                let info = login.authenticate(&ms_token).await?;
                Ok::<_, anyhow::Error>((info, refresh))
            }
            .await;

            let msg = match result {
                Ok((info, refresh)) => Msg::MsAuth(Box::new(info), refresh),
                Err(e) => Msg::MsFailed(bcl_core::error::display_error(&e)),
            };
            let _ = tx.send(msg);
        });
    }

    /// 导出启动脚本（PCL 版本设置→概览的「导出启动脚本」）。
    pub fn export_launch_script(&mut self, inst: &Instance) {
        let java = match self.pick_java(
            inst,
            &inst.load_settings().get_string("LaunchArgumentJavaSelect"),
        ) {
            Ok(j) => j,
            Err(e) => {
                self.hint_error(e.message);
                return;
            }
        };
        let json = match inst.resolve_json() {
            Ok(j) => j,
            Err(e) => {
                self.hint_error(format!("读取版本 JSON 失败：{e}"));
                return;
            }
        };
        let settings = inst.load_settings();
        let gc = if (1..=5).contains(&settings.get_i64("VersionAdvanceGC", 0)) {
            bcl_core::launch::GcStrategy::from_i64(settings.get_i64("VersionAdvanceGC", 0) - 1)
        } else if self.settings.get_bool("LaunchArgumentEnableGC") {
            bcl_core::launch::GcStrategy::from_i64(
                self.settings.get_i64("LaunchAdvanceGC").clamp(0, 4),
            )
        } else {
            bcl_core::launch::GcStrategy::None
        };
        let ram = settings.get_i64("VersionRam", 0);
        let params = LaunchParams {
            ram_mb: if ram > 0 {
                ram.max(512) as u32
            } else {
                self.launch_ram.max(512)
            },
            gc,
            gc_java_major: java.major,
            ..Default::default()
        };
        let plan = match bcl_core::launch::build_plan(inst, &json, &java.path, &self.auth, &params)
        {
            Ok(p) => p,
            Err(e) => {
                self.hint_error(format!("构造启动脚本失败：{e}"));
                return;
            }
        };
        let name = if cfg!(windows) {
            format!("启动 {}.bat", inst.id)
        } else {
            format!("启动 {}.sh", inst.id)
        };
        let path = inst.dir.join(&name);
        match plan.save_script(&path) {
            Ok(()) => {
                self.hint_success(format!("已导出：{}", path.display()));
                // 脚本里带着登录令牌，别让用户随手发出去
                self.hint("脚本包含登录令牌，请不要分享给他人");
                self.log(format!("导出启动脚本：{}", path.display()));
                self.log("提示：该脚本包含登录令牌，请勿分享");
            }
            Err(e) => self.hint_error(format!("写入脚本失败：{e}")),
        }
    }

    /// 结束正在运行的游戏（PCL 的「结束游戏」）。
    ///
    /// 之前界面上只有一个被禁用的「游戏运行中…」按钮，游戏卡死时用户
    /// 只能去任务管理器杀进程 —— 启动器本身没有出口。
    pub fn stop_game(&mut self) {
        if self.game.is_none() {
            self.hint("当前没有正在运行的游戏");
            return;
        }
        // 关键：不能把 self.game take 走。poll 循环靠 `game.is_some()` 检测
        // 退出并统一执行「启动后命令 / 崩溃提示 / 可见性恢复 / 音乐联动 /
        // LaunchAutoClose / running_instance 清理」。take 掉会让主动结束时
        // 这套退出逻辑全部不跑。
        // kill() 需要 &mut 且是 async；用 block_on 在当前线程完成，
        // 不移动 GameProcess 的所有权。
        self.log("正在结束游戏进程…");
        self.hint("正在结束游戏");
        self.game_stopping_by_user = true;
        if let Some(game) = self.game.as_mut() {
            if let Err(e) = self.rt.block_on(game.kill()) {
                log::warn!("结束游戏进程失败：{e}");
            }
        }
        // 退出处理交给 poll 循环（下一帧 child.try_wait 会返回 status）
        self.log("已发送结束信号，等待游戏退出…");
    }

    /// 分析崩溃日志（异常退出时自动调用，也可以手动触发）。
    pub fn analyze_crash(&mut self) {
        let instance_dir = self
            .running_instance
            .clone()
            .or_else(|| self.current_instance().map(|i| i.id.clone()))
            .and_then(|id| {
                self.instances
                    .iter()
                    .find(|i| i.id == id)
                    .map(|i| i.dir.clone())
            });

        let Some(dir) = instance_dir else {
            self.hint_error("找不到实例目录，无法分析");
            return;
        };

        let report = bcl_core::crash::collect_and_analyze(&dir, &self.log);
        if !report.is_crash {
            // 日志里没有崩溃特征时不要弹窗 —— 以前会弹一个几乎空白的窗口
            self.hint("游戏异常退出，但日志里没有崩溃特征，已写入运行日志");
            self.log("崩溃分析：日志中未发现可识别特征");
            self.crash_report = Some(report);
            return;
        }
        self.hint(format!(
            "崩溃分析完成：{}",
            report
                .primary()
                .map(|f| f.kind.title())
                .unwrap_or("未知原因")
        ));
        self.crash_report = Some(report);
        self.show_crash = true;
    }

    /// 在 Modrinth 上搜索 Mod（按当前实例的游戏版本与加载器筛选）。
    /// 打开资源详情，拉取该项目的版本文件列表（PCL PageDownloadCompDetail）。
    pub fn open_resource_detail(&mut self, id: String, title: String) {
        self.resource_detail = Some((id.clone(), title));
        self.resource_versions.clear();
        self.resource_versions_loading = true;
        let client = match self.http() {
            Ok(c) => c,
            Err(_) => return,
        };
        let mc = self
            .current_instance()
            .map(|i| i.mc_version.clone())
            .unwrap_or_default();
        let loader = self
            .current_instance()
            .map(|i| i.loader)
            .unwrap_or(LoaderKind::Vanilla);
        let tx = self.sender();
        self.rt.spawn(async move {
            let cancel = bcl_core::loader::CancelToken::new();
            let list = bcl_core::modrinth::versions(&client, &id, &mc, loader, &cancel)
                .await
                .unwrap_or_default();
            let _ = tx.send(Msg::ResourceVersions(id, list));
        });
    }

    /// 搜索社区资源（五类 × Modrinth + CurseForge）。
    pub fn search_resources(&mut self) {
        if self.resource_searching {
            return;
        }
        let query = self.resource_query.trim().to_string();
        if query.is_empty() {
            self.hint_error("请输入搜索关键词");
            return;
        }
        let client = match self.http() {
            Ok(c) => c,
            Err(e) => {
                self.hint_error(format!("创建网络客户端失败：{e}"));
                return;
            }
        };
        let kind = self.resource_kind;
        let mc = self
            .current_instance()
            .map(|i| i.mc_version.clone())
            .unwrap_or_default();
        let loader = self
            .current_instance()
            .map(|i| match i.loader {
                LoaderKind::Fabric => "fabric",
                LoaderKind::Forge => "forge",
                LoaderKind::NeoForge => "neoforge",
                LoaderKind::Quilt => "quilt",
                _ => "",
            })
            .unwrap_or("")
            .to_string();
        let tx = self.sender();
        self.resource_searching = true;
        self.rt.spawn(async move {
            let cancel = bcl_core::loader::CancelToken::new();
            let loader_opt = if loader.is_empty() {
                None
            } else {
                Some(loader.as_str())
            };
            let list = bcl_core::resources::search_all(
                &client, &query, kind, &mc, loader_opt, 30, &cancel,
            )
            .await
            .unwrap_or_default();
            let _ = tx.send(Msg::ResourceSearch(list));
        });
    }

    pub fn search_mods(&mut self) {
        if self.mod_searching {
            return;
        }
        let Some(inst) = self.current_instance().cloned() else {
            self.hint_error("请先选择一个版本");
            return;
        };
        let query = self.mod_search.trim().to_string();
        if query.is_empty() {
            self.hint_error("请输入搜索关键词");
            return;
        }
        let client = match self.http() {
            Ok(c) => c,
            Err(e) => {
                self.hint_error(format!("创建网络客户端失败：{e}"));
                return;
            }
        };

        self.mod_searching = true;
        let tx = self.sender();
        let loader = inst.loader;
        let mc = inst.mc_version.clone();
        self.rt.spawn(async move {
            let cancel = bcl_core::loader::CancelToken::new();
            let list = modrinth::search(&client, &query, &mc, loader, 20, &cancel)
                .await
                .unwrap_or_else(|e| {
                    log::warn!("搜索失败：{e}");
                    Vec::new()
                });
            let _ = tx.send(Msg::ModSearch(list));
        });
    }

    /// 从 Modrinth 装一个 Mod 到当前实例。
    /// 安装任意类别的社区资源（五类 × 两个来源），装到对应目录。
    pub fn install_resource(
        &mut self,
        kind: bcl_core::resources::ResourceKind,
        source: bcl_core::resources::ResourceSource,
        project_id: String,
        title: String,
    ) {
        let Some(inst) = self.current_instance().cloned() else {
            self.hint_error("请先选择一个版本");
            return;
        };
        // Mod 需要可装 Mod 的版本；资源包/光影/数据包不要求加载器
        if kind == bcl_core::resources::ResourceKind::Mod && !inst.modable() {
            self.hint_error("该版本不支持装 Mod，请换一个 Fabric / Forge 版本");
            return;
        }
        if kind == bcl_core::resources::ResourceKind::Modpack {
            self.hint_error("整合包请用「导入整合包」流程（.zip / .mrpack）");
            return;
        }
        let client = match self.http() {
            Ok(c) => c,
            Err(e) => {
                self.hint_error(format!("创建网络客户端失败：{e}"));
                return;
            }
        };
        let loader = match inst.loader {
            LoaderKind::Fabric => "fabric",
            LoaderKind::Quilt => "quilt",
            LoaderKind::Forge => "forge",
            LoaderKind::NeoForge => "neoforge",
            _ => "",
        }
        .to_string();

        let task_title = format!("安装{}", kind.label());
        let task = self.begin_task(&task_title);
        let tx = self.sender();
        let _guard = self.rt.enter();
        let task_inner = task.clone();
        // 资源/Mod 的落盘目录必须跟着版本隔离档位走（PCL 的 PathIndie），
        // 传 inst.dir 会在「关闭隔离」时装到游戏读不到的地方。
        let indie_mode = self.settings.get_i64("LaunchArgumentIndieV2");
        let resource_root = inst.game_dir(indie_mode);
        task.spawn(async move {
            let cancel = task_inner.cancel_token();
            let result = bcl_core::resources::install(
                &client,
                kind,
                source,
                &project_id,
                &inst.mc_version,
                Some(loader.as_str()),
                &resource_root,
                &task_inner,
                &cancel,
            )
            .await;
            let msg = match result {
                Ok(files) => Msg::Done {
                    title: task_title.clone(),
                    result: Ok(format!("已安装 {}", files.join(", "))),
                },
                Err(e) => Msg::Done {
                    title: task_title.clone(),
                    result: Err(bcl_core::error::display_error(&e)),
                },
            };
            let _ = tx.send(msg);
            Ok(())
        });
        self.hint(format!("开始安装 {title}"));
    }

    pub fn install_mod(&mut self, project_id: String) {
        let Some(inst) = self.current_instance().cloned() else {
            self.hint_error("请先选择一个版本");
            return;
        };
        if !inst.modable() {
            self.hint_error("该版本不支持装 Mod");
            return;
        }
        let client = match self.http() {
            Ok(c) => c,
            Err(e) => {
                self.hint_error(format!("创建网络客户端失败：{e}"));
                return;
            }
        };

        let title = "安装 Mod".to_string();
        let task = self.begin_task(&title);
        let tx = self.sender();

        let _guard = self.rt.enter();
        let task_inner = task.clone();
        let mode = self.settings.get_i64("LaunchArgumentIndieV2");
        let mods_dir_for_task = inst.mods_dir_for(mode);
        task.spawn(async move {
            let cancel = task_inner.cancel_token();
            let mods_dir = mods_dir_for_task;
            let result = modrinth::install(
                &client,
                &project_id,
                &inst.mc_version,
                inst.loader,
                &mods_dir,
                &task_inner,
                &cancel,
            )
            .await;

            let msg = match result {
                Ok(files) => Msg::Done {
                    title: "安装 Mod".into(),
                    result: Ok(format!(
                        "已安装 {} 个文件：{}",
                        files.len(),
                        files.join(", ")
                    )),
                },
                Err(e) => Msg::Done {
                    title: "安装 Mod".into(),
                    result: Err(bcl_core::error::display_error(&e)),
                },
            };
            let _ = tx.send(msg);
            Ok(())
        });
    }

    /// 导入一个整合包（拖拽或手填路径都会走到这里）。
    pub fn import_modpack(&mut self, path: std::path::PathBuf) {
        if !path.is_file() {
            self.hint_error(format!("文件不存在：{}", path.display()));
            return;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        // Modrinth 的官方后缀是 .mrpack；CurseForge / HMCL / MCBBS 用 .zip
        if ext != "zip" && ext != "mrpack" {
            self.hint_error("整合包需要是 .zip 或 .mrpack 文件");
            return;
        }

        let client = match self.http() {
            Ok(c) => c,
            Err(e) => {
                self.hint_error(format!("创建网络客户端失败：{e}"));
                return;
            }
        };
        // 先解析一遍拿到游戏版本，按它选 Java（1.20 的 Forge 安装器要 Java 17+，
        // 固定用 Java 8 会直接失败）
        let required_major = bcl_core::modpack::parse(&path)
            .ok()
            .and_then(|p| p.info)
            .and_then(|i| i.mc_version)
            .map(|v| bcl_core::java::required_major_for(&v))
            .unwrap_or(8);
        let java_path =
            bcl_core::java::select_best(&self.java_list, required_major).map(|j| j.path.clone());
        if java_path.is_none() {
            self.hint_error(format!(
                "没有找到满足要求的 Java {required_major}，导入会失败；请先在设置里安装 Java"
            ));
            return;
        }

        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "整合包".into());
        let title = format!("导入 {name}");
        let import_id = self.current_instance().map(|i| i.id.clone());
        let task = self.begin_task_for(&title, import_id.as_deref());
        let tx = self.sender();
        let done_title = title.clone();

        let _guard = self.rt.enter();
        let task_inner = task.clone();
        task.spawn(async move {
            let cancel = task_inner.cancel_token();
            let result = bcl_core::modpack::install(
                &client,
                java_path.as_deref(),
                &path,
                None,
                &task_inner,
                &cancel,
            )
            .await;

            let msg = match result {
                Ok(r) => {
                    let _ = tx.send(Msg::ModpackInstalled(r.instance_id.clone()));
                    Msg::Done {
                        title: done_title.clone(),
                        result: Ok(if r.failed_count > 0 {
                            format!(
                                "{} · 版本 {}（{} 个文件，{} 个覆盖，{} 个下载失败）",
                                r.name,
                                r.instance_id,
                                r.mod_count,
                                r.override_count,
                                r.failed_count
                            )
                        } else {
                            format!(
                                "{} · 版本 {}（{} 个文件，{} 个覆盖文件）",
                                r.name, r.instance_id, r.mod_count, r.override_count
                            )
                        }),
                    }
                }
                Err(e) => Msg::Done {
                    title: done_title,
                    result: Err(bcl_core::error::display_error(&e)),
                },
            };
            let _ = tx.send(msg);
            Ok(())
        });
    }

    /// 导入离线账号的本地皮肤 PNG（设置页与拖入共用）。
    pub fn set_local_skin(&mut self, path: std::path::PathBuf) {
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                self.hint_error(format!("读取皮肤失败：{e}"));
                return;
            }
        };
        if !bcl_core::skin_server::is_minecraft_skin_png(&bytes) {
            self.hint_error("皮肤需要是 64×64 或 128×128 的 Minecraft PNG");
            return;
        }
        let dir = bcl_core::paths::PATHS.appdata.join("Skins");
        if let Err(e) = bcl_core::util::create_dir_all(&dir) {
            self.hint_error(format!("创建皮肤目录失败：{e}"));
            return;
        }
        let store = dir.join("local-skin.png");
        if let Err(e) = bcl_core::util::write_atomic(&store, &bytes) {
            self.hint_error(format!("保存皮肤失败：{e}"));
            return;
        }
        self.settings
            .set("LaunchLocalSkin", store.display().to_string());
        let _ = self.settings.save();
        self.hint_success("已导入本地皮肤（离线账号游戏内可见）");
        self.prepare_skin_injector();
    }

    /// 确保离线皮肤所需的 authlib-injector.jar 就绪（后台下载，失败只提示）。
    fn prepare_skin_injector(&mut self) {
        if bcl_core::skin_server::injector_ready() {
            return;
        }
        let client = match self.http() {
            Ok(c) => c,
            Err(_) => return,
        };
        let tx = self.sender();
        self.rt.spawn(async move {
            let cancel = bcl_core::loader::CancelToken::new();
            match bcl_core::skin_server::ensure_injector(&client, &cancel).await {
                Ok(_) => {
                    let _ = tx.send(Msg::Hint("离线皮肤组件已就绪".into()));
                }
                Err(e) => {
                    let _ = tx.send(Msg::Hint(format!("离线皮肤组件下载失败：{e}")));
                }
            }
        });
    }

    /// 处理拖进窗口的文件。
    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        // PCL：拖入 authlib-injector:yggdrasil-server:<URL> 文本自动配置第三方登录
        let dropped_text: Vec<String> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.bytes().ok())
                .map(|b| String::from_utf8_lossy(&b).to_string())
                .collect()
        });
        for text in dropped_text {
            if let Some(url) = bcl_core::yggdrasil::parse_injector_link(&text) {
                self.settings.set("LoginThirdKind", "Auth".to_string());
                self.settings.set("LoginThirdServer", url.clone());
                self.hint_success(format!("已设置认证服务器：{url}"));
                self.page = Page::Setup;
                self.setup_tab = SetupTab::Launch;
            }
        }
        let dropped: Vec<std::path::PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        // PCL 支持一次拖多个文件：先分流，再分别处理
        let mut modpack: Option<std::path::PathBuf> = None;
        let mut mod_files: Vec<std::path::PathBuf> = Vec::new();
        let mut logs: Vec<std::path::PathBuf> = Vec::new();
        let mut other: Vec<std::path::PathBuf> = Vec::new();
        let mut skins: Vec<std::path::PathBuf> = Vec::new();
        // PCL：浏览器下载栏拖入的 file:/// 文本要转成本地路径
        let extra_paths: Vec<std::path::PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.bytes().ok())
                .map(|b| String::from_utf8_lossy(&b).to_string())
                .filter_map(|t| bcl_core::util::file_url_to_path(&t))
                .collect()
        });
        let mut dropped = dropped;
        dropped.extend(extra_paths);
        for path in dropped {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase();
            let base = name.trim_end_matches(".disabled").trim_end_matches(".old");
            if ext == "png" {
                skins.push(path);
            } else if matches!(ext.as_str(), "zip" | "mrpack" | "rar") {
                modpack = Some(path);
            } else if matches!(
                std::path::Path::new(base)
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_lowercase()
                    .as_str(),
                "jar" | "litemod"
            ) {
                mod_files.push(path);
            } else if ext == "txt" || ext == "log" || name.contains("crash") {
                logs.push(path);
            } else {
                other.push(path);
            }
        }

        for path in skins {
            self.set_local_skin(path);
        }
        if let Some(path) = modpack {
            self.import_modpack(path);
        }
        if !mod_files.is_empty() {
            self.install_mod_files(mod_files);
        }
        if !logs.is_empty() {
            self.analyze_dropped_log(logs);
        }
        for path in other {
            self.hint_error(format!("不支持的文件类型：{}", path.display()));
        }
    }

    /// 拖入 .jar / .zip / .litemod 安装为 Mod（PCL 拖拽安装）。
    fn install_mod_files(&mut self, files: Vec<PathBuf>) {
        let Some(inst) = self.current_instance().cloned() else {
            self.hint_error("请先选择一个版本");
            return;
        };
        if !inst.modable() {
            self.hint_error("该版本不支持模组，请换一个 Fabric / Forge 版本");
            return;
        }
        let mode = self.settings.get_i64("LaunchArgumentIndieV2");
        match bcl_core::mods::install_from_files(&files, &inst.mods_dir_for(mode)) {
            Ok(installed) => {
                self.hint_success(format!("已安装 {} 个模组", installed.len()));
                self.refresh_mods();
            }
            Err(e) => self.hint_error(format!("安装模组失败：{e}")),
        }
    }

    /// 拖入日志文件 / 崩溃报告直接分析（PCL 的错误报告拖入即分析）。
    fn analyze_dropped_log(&mut self, files: Vec<PathBuf>) {
        let mut text = String::new();
        for path in files {
            match std::fs::read_to_string(&path) {
                Ok(t) => {
                    text.push_str(&t);
                    text.push('\n');
                }
                Err(e) => self.log(format!("读取 {} 失败：{e}", path.display())),
            }
        }
        if bcl_core::crash::looks_like_crash(&text) {
            let report = bcl_core::crash::analyze(&text);
            self.crash_report = Some(report);
            self.show_crash = true;
            self.hint("已分析拖入的日志");
        } else {
            self.hint("拖入的日志里没有发现崩溃特征");
        }
    }

    /// 补全当前实例。
    pub fn repair_instance(&mut self) {
        let Some(inst) = self.current_instance().cloned() else {
            self.hint_error("请先选择一个版本");
            return;
        };
        let client = match self.http() {
            Ok(c) => c,
            Err(e) => {
                self.hint_error(format!("创建网络客户端失败：{e}"));
                return;
            }
        };
        let opts = DownloadOptions::from_settings(&self.settings);
        let tx = self.sender();
        let repair_id = self.current_instance().map(|i| i.id.clone());
        let task = self.begin_task_for("补全文件", repair_id.as_deref());

        let _guard = self.rt.enter();
        let task_inner = task.clone();
        task.spawn(async move {
            let cancel = task_inner.cancel_token();
            let installer = Installer::new(client, opts);
            let result = installer.repair_instance(&inst, &task_inner, &cancel).await;
            let msg = match result {
                Ok(()) => Msg::Done {
                    title: "补全文件".into(),
                    result: Ok("补全完成".into()),
                },
                Err(e) => Msg::Done {
                    title: "补全文件".into(),
                    result: Err(bcl_core::error::display_error(&e)),
                },
            };
            let _ = tx.send(msg);
            Ok(())
        });
    }

    /// 启动游戏。
    /// 为某个实例挑一个可用的 Java。
    ///
    /// 规则和 PCL 一致：设置里手动指定的优先；否则挑"满足要求里最低的"那个。
    /// 与 PCL 不同的是，**要求不满足时直接报错**，不退回高版本硬启动。
    fn pick_java(
        &self,
        inst: &bcl_core::instance::Instance,
        instance_java_override: &str,
    ) -> Result<bcl_core::java::JavaInstall, JavaPickError> {
        let required = inst.java_major.max(1);

        // A4：PCL 的 VersionArgumentJavaV2 四模式
        //   0 自动选择 / 1 按版本区间 / 2 版本文件夹内 Java / 3 指定路径
        let java_mode = inst.load_settings().get_i64("VersionArgumentJavaV2", 0);

        // A3：版本级 Java 版本区间（PCL VersionArgumentJavaRange）
        //
        // 注意：PCL 只在 `VersionArgumentJavaV2 = 1` 时才应用区间
        // （`ModJava.vb:131`）。之前我们只要区间非空就套用，用户把模式切回
        // 「自动」后仍会被旧区间限制，出现「明明有 Java 却说没有」。
        let inst_range = inst.load_settings().get_string("VersionArgumentJavaRange");
        let range = if !bcl_core::javarange::should_apply(java_mode, &inst_range) {
            None
        } else {
            match bcl_core::javarange::VersionRange::parse(&inst_range) {
                Ok(r) => Some(r),
                Err(e) => {
                    return Err(JavaPickError::new(
                        format!(
                            "版本设置里的 Java 版本范围有误：{e}\n当前值：{inst_range}\n正确示例：[21.0, ) 或 [17.0.1, 25.0)"
                        ),
                        required,
                    ));
                }
            }
        };
        if java_mode == 2 {
            for found in bcl_core::java::scan_root(&inst.dir, 3) {
                if let Ok(j) =
                    tokio::task::block_in_place(|| self.rt.block_on(bcl_core::java::probe(&found)))
                {
                    if j.major >= required {
                        return Ok(j);
                    }
                }
            }
            return Err(JavaPickError::new(
                format!(
                    "版本设置要求使用版本文件夹中的 Java，但 {} 里没有找到合适的 Java。",
                    inst.dir.display()
                ),
                required,
            ));
        }

        // 版本独立设置优先于全局设置（PCL 的 VersionArgumentJavaV2=3）
        let explicit = if instance_java_override.trim().is_empty() {
            self.settings.get_string("LaunchArgumentJava")
        } else {
            instance_java_override.to_string()
        };
        if !explicit.trim().is_empty() {
            if let Some(j) = self
                .java_list
                .iter()
                .find(|j| j.path.to_string_lossy() == explicit)
            {
                if j.major < required {
                    return Err(JavaPickError::new(
                        format!(
                            "{} 需要 Java {}，但设置里指定的是 Java {}。\n\
                             请在「设置 · 启动」把 Java 改成自动选择，或安装 Java {}。",
                            inst.display_name(),
                            required,
                            j.major,
                            required
                        ),
                        required,
                    ));
                }
                if let Some(r) = &range {
                    if !r.contains(bcl_core::javarange::from_major(j.major)) {
                        return Err(JavaPickError::new(
                            format!(
                                "版本设置的 Java 范围是 {}，但指定的是 Java {}",
                                r.describe(),
                                j.major
                            ),
                            required,
                        ));
                    }
                }
                return Ok(j.clone());
            }
            // 指定的路径已经不存在了（换机器、删了 JDK）→ 退回自动选择，别拦着用户
            log::warn!("设置里指定的 Java 不存在：{explicit}");
        }

        let candidates: Vec<bcl_core::java::JavaInstall> = self
            .java_list
            .iter()
            .filter(|j| {
                range
                    .as_ref()
                    .map(|r| r.contains(bcl_core::javarange::from_major(j.major)))
                    .unwrap_or(true)
            })
            .cloned()
            .collect();

        // 上限：老版本（1.5.2-）与 OptiFine 1.8~1.11 都只支持 Java 8，
        // 装了 Java 21 也不能用（PCL `ModJava.vb:167-195` 同样加这个约束）。
        let has_optifine = inst.loader == bcl_core::instance::LoaderKind::OptiFine
            || inst
                .json
                .as_ref()
                .map(|j| {
                    j.libraries.iter().any(|l| l.name.contains("optifine"))
                        || j.main_class
                            .as_deref()
                            .map(|m| m.contains("OptiFine"))
                            .unwrap_or(false)
                        // OptiFine 走 launchwrapper 时参数里带 tweakClass：
                        // 新格式在 arguments.game，老格式（1.12-）在
                        // minecraftArguments 字符串里
                        || j.minecraft_arguments
                            .as_deref()
                            .map(|s| s.contains("optifine.OptiFineTweaker"))
                            .unwrap_or(false)
                        || j.arguments
                            .as_ref()
                            .map(|a| {
                                a.game.iter().chain(a.jvm.iter()).any(|v| {
                                    v.as_str()
                                        .map(|s| s.contains("optifine.OptiFineTweaker"))
                                        .unwrap_or(false)
                                })
                            })
                            .unwrap_or(false)
                })
                .unwrap_or(false);
        let json_major = inst.json.as_ref().and_then(|j| {
            j.java_version
                .as_ref()
                .map(|v| v.major_version)
                .filter(|m| *m > 0)
        });
        // 非标准版本名（自定义整合包）按发布时间判定 Java 需求
        let release_time = inst.json.as_ref().and_then(|j| j.release_time.clone());
        let (bounds_min, bounds_upper) = bcl_core::java::bounds_for_release(
            &inst.mc_version,
            release_time.as_deref(),
            has_optifine,
            json_major,
        );
        // 客户端 jar 的 class 版本是硬事实（用户可能换过 jar），下限取两者较大值；
        // 若这样会和"上限"冲突（例如 jar 是 Java 21 而版本号称最高 8），
        // 以 jar 为准并丢掉上限，否则会给出自相矛盾的提示。
        let min = bounds_min.max(required);
        let upper = match bounds_upper {
            Some(u) if min >= u => {
                log::warn!(
                    "{} 的 jar 需要 Java {min}，但版本规则说最高 {}，以 jar 为准",
                    inst.id,
                    u - 1
                );
                None
            }
            other => other,
        };

        let majors: Vec<i32> = candidates.iter().map(|j| j.major).collect();
        match bcl_core::java::pick_major(&majors, min, upper) {
            Ok(Some(best)) => {
                if let Some(j) = candidates.iter().find(|j| j.major == best) {
                    return Ok(j.clone());
                }
            }
            Ok(None) => {}
            Err(msg) => {
                // 上限冲突：建议安装的正是上限内的最高版本（如 Java 8）
                let suggest = upper.map(|u| u - 1).unwrap_or(min);
                return Err(JavaPickError::new(
                    format!(
                        "{msg}。\n点「自动下载 Java」可以装一个 Java {suggest}，或手动安装后重试。"
                    ),
                    suggest,
                ));
            }
        }

        let have = if self.java_list.is_empty() {
            "还没扫描到任何 Java（可能仍在扫描中）".to_string()
        } else {
            let mut majors: Vec<i32> = self.java_list.iter().map(|j| j.major).collect();
            majors.sort_unstable();
            majors.dedup();
            let list = majors
                .iter()
                .map(|m| format!("Java {m}"))
                .collect::<Vec<_>>()
                .join("、");
            format!(
                "本机只有 {list}{}",
                range
                    .as_ref()
                    .map(|r| format!("，且限定 {}", r.describe()))
                    .unwrap_or_default()
            )
        };
        Err(JavaPickError::new(
            format!(
                "{} 需要 Java {} 或更高，{have}。\n\
                 装一个 Java {} 之后，到「设置 · 启动」点「重新扫描」即可。",
                inst.display_name(),
                min,
                min
            ),
            min,
        ))
    }

    /// 自动下载并安装 Mojang 官方 Java 运行时（PCL 的 SelectOrDownloadJava）。
    pub fn auto_install_java(&mut self, required_major: i32) {
        if self.task.is_some() {
            self.hint("已有任务在进行中");
            return;
        }
        let client = match self.http() {
            Ok(c) => c,
            Err(e) => {
                self.hint_error(format!("创建网络客户端失败：{e}"));
                return;
            }
        };
        let opts = DownloadOptions::from_settings(&self.settings);
        let tx = self.sender();
        let task = self.begin_task(&format!("安装 Java {required_major}"));
        self.launch_error = None;
        self.java_needed = None;
        // 先看本机（含之前自动下载到 runtime/ 的）有没有现成可用的
        if let Some(existing) = self
            .java_list
            .iter()
            .find(|j| j.major == required_major)
            .cloned()
        {
            self.hint_success(format!(
                "本机已有 Java {}（{}），无需重新下载",
                existing.major,
                existing.path.display()
            ));
            self.java_needed = None;
            self.launch_error = None;
            return;
        }
        let wanted = required_major;
        self.log(format!("开始获取 Java {required_major} 运行时清单"));

        let _guard = self.rt.enter();
        let task_inner = task.clone();
        task.spawn(async move {
            let cancel = task_inner.cancel_token();
            let result = async {
                // runtime/ 里已经装过就不重复下（用户点两次 / 另一个版本也要同一个 Java）
                if let Some(j) = bcl_core::jre::installed_matching(wanted).await {
                    return Ok(j);
                }
                let components = bcl_core::jre::list_components(&client, &cancel).await?;
                task_inner.set_message(format!("找到 {} 个 Java 组件", components.len()));
                let chosen = bcl_core::jre::choose_component(&components, required_major)
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                        "Mojang 没有提供 Java {required_major} 或更高版本，请手动安装后重新扫描"
                    )
                    })?;
                task_inner.set_message(format!("下载 {}", chosen.display()));
                bcl_core::jre::install_component(&client, &chosen, opts, &task_inner, &cancel).await
            }
            .await;
            let msg = match result {
                Ok(j) => Msg::JavaInstalled(Box::new(j)),
                Err(e) => Msg::Done {
                    title: format!("安装 Java {required_major}"),
                    result: Err(bcl_core::error::display_error(&e)),
                },
            };
            let _ = tx.send(msg);
            Ok(())
        });
    }

    /// 统一的「开始一个任务」入口：旧的还在跑就先取消，避免两个任务并行。
    fn begin_task(&mut self, title: &str) -> Task {
        self.begin_task_for(title, None)
    }

    /// 同 `begin_task`，但登记「这个任务正在修改某个实例」。
    fn begin_task_for(&mut self, title: &str, instance_id: Option<&str>) -> Task {
        if let Some(old) = self.task.take() {
            log::warn!(
                "任务「{}」尚未结束，已取消以开始「{title}」",
                self.task_title
            );
            old.cancel();
            self.instance_lock.clear();
        }
        let task = Task::new(title.to_string());
        self.task = Some(task.clone());
        self.task_title = title.to_string();
        match instance_id {
            Some(id) => self.instance_lock.begin(id),
            None => self.instance_lock.begin_unscoped(),
        }
        task
    }

    /// 某实例当前是否正被任务修改。
    fn instance_locked(&self, id: &str) -> bool {
        self.task.is_some() && self.instance_lock.is_locked(id)
    }

    pub fn launch_game(&mut self) {
        if self.game.is_some() {
            self.hint("游戏已经在运行了");
            return;
        }
        let Some(inst) = self.current_instance().cloned() else {
            self.hint_error("请先选择一个版本");
            return;
        };
        if self.instance_locked(&inst.id) {
            self.hint_error(format!("版本 {} 正在被修改，请稍后再启动！", inst.id));
            return;
        }
        if inst.state != bcl_core::instance::InstanceState::Ready {
            self.hint_error(format!("{} 尚未就绪：{}", inst.id, inst.info));
            return;
        }

        // E8：按版本限制登录方式（PCL VersionServerLogin 五档）
        let login_mode = inst.load_settings().get_i64("VersionServerLogin", 0);
        let mismatch = login_mode_mismatch(
            login_mode,
            &self.auth.user_type,
            !self.third_jvm_args.is_empty(),
        );
        if mismatch {
            self.launch_error = Some(format!(
                "{} 的登录方式被限制为「{}」，当前账号是「{}」。\n\
                 请到启动页切换账号后再启动。",
                inst.display_name(),
                match login_mode {
                    1 => "仅正版",
                    2 => "仅离线",
                    3 => "统一通行证",
                    _ => "第三方认证",
                },
                match self.auth.user_type.as_str() {
                    "msa" | "mojang" => "正版/第三方",
                    "legacy" => "离线",
                    _ => "其它",
                }
            ));
            return;
        }

        // PCL McLaunchPrecheck：游戏路径不能含 ! 或 ;（老版 Forge 会炸）
        for path in [&inst.dir, &bcl_core::paths::PATHS.game] {
            let text = path.to_string_lossy();
            if text.contains('!') || text.contains(';') {
                self.launch_error = Some(format!(
                    "游戏路径不可包含 ! 或 ;：{text}\n请把游戏目录移到不含这两个符号的位置。"
                ));
                return;
            }
        }

        // 版本独立设置（内存 / Java / JVM / 游戏参数 / 启动命令 / GC）
        // PCL 的语义是"版本不覆盖全局，而是在全局基础上叠加"：
        // 命令先全局后版本；参数两边都拼上；内存和 Java 有值才覆盖。
        let inst_settings = inst.load_settings();
        // A19：版本级自动进服优先于启动页输入框；禁止 http(s):// 前缀与引号
        let inst_server = {
            let raw = inst_settings.get_string("VersionServerEnter");
            let t = raw.trim();
            if t.is_empty()
                || t.starts_with("http://")
                || t.starts_with("https://")
                || t.contains(['"', '\''])
            {
                None
            } else {
                Some(t.to_string())
            }
        };
        let inst_java = inst_settings.get_string("LaunchArgumentJavaSelect");
        let inst_ram = inst_settings.get_i64("VersionRam", 0);
        let inst_jvm = inst_settings.get_string("VersionAdvanceJvm");
        let inst_game = inst_settings.get_string("VersionAdvanceGame");
        let inst_gc = inst_settings.get_i64("VersionAdvanceGC", 0); // 0 跟随全局
        let inst_before = inst_settings.get_string("VersionAdvanceRun");

        // 挑 Java（要求不满足时必须拦住，否则一定 UnsupportedClassVersionError）
        self.java_needed = None;
        let java = match self.pick_java(&inst, &inst_java) {
            Ok(j) => j,
            Err(e) => {
                self.log(format!("启动被阻止：{}", e.message));
                // 用建议的主版本（上限冲突时是 8，而不是机器上已有的 21）
                self.java_needed = Some(e.suggested_major);
                self.launch_error = Some(e.message);
                return;
            }
        };

        // PCL 的 ArgumentReplace：JVM / 游戏参数 / 标题 / 启动命令全支持 {…} 标记。
        // 标记展开在 split_args 之前，避免带空格的路径被拆成多个参数。
        let vars: std::collections::HashMap<String, String> = self
            .settings
            .get("CustomVariables")
            .as_object()
            .map(|m| {
                m.iter()
                    .map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let ctx = bcl_core::markers::MarkerContext {
            launcher_version: bcl_core::VERSION.into(),
            branch: "OpenSource".into(),
            user_name: self.auth.name.clone(),
            uuid: self.auth.uuid_dashed(),
            login_type: self.auth.user_type.clone(),
            version_id: inst.id.clone(),
            version_name: inst.display_name(),
            loader: inst.loader.name().into(),
            game_dir: bcl_core::paths::PATHS.game.to_string_lossy().to_string(),
            version_dir: inst.dir.to_string_lossy().to_string(),
            app_dir: bcl_core::paths::PATHS.base.to_string_lossy().to_string(),
            temp_dir: bcl_core::paths::PATHS.temp.to_string_lossy().to_string(),
            java_path: java.path.to_string_lossy().to_string(),
            variables: vars.clone(),
        };
        let settings_snapshot = self.settings.clone();
        let expand = |text: &str, quote: bool| {
            bcl_core::markers::replace(text, &ctx, Some(&settings_snapshot), &vars, quote)
        };
        // 别名兼容：PCL 老键 LaunchAdvanceJvm/Game 与新的 LaunchArgument* 语义相同
        let jvm_text = {
            let primary = self.settings.get_string("LaunchArgumentJvm");
            if primary.trim().is_empty() {
                self.settings.get_string("LaunchAdvanceJvm")
            } else {
                primary
            }
        };
        let mut extra_jvm = split_args(&expand(&jvm_text, true));
        extra_jvm.extend(split_args(&expand(&inst_jvm, true)));
        let game_text = {
            let primary = self.settings.get_string("LaunchArgumentGame");
            if primary.trim().is_empty() {
                self.settings.get_string("LaunchAdvanceGame")
            } else {
                primary
            }
        };
        let mut extra_game = split_args(&expand(&game_text, true));
        extra_game.extend(split_args(&expand(&inst_game, true)));
        // 第三方登录的 javaagent / prefetched 参数（登录成功时才非空）
        if self.auth.user_type == "mojang" && !self.third_jvm_args.is_empty() {
            extra_jvm.extend(self.third_jvm_args.clone());
        }
        // 离线账号导入的本地皮肤：起本机 Yggdrasil 服务 + 注入 authlib-injector。
        // 与第三方登录互斥（两者都要 -javaagent），避免互相覆盖。
        if self.auth.user_type == "legacy" {
            let local = self.settings.get_string("LaunchLocalSkin");
            if !local.trim().is_empty() {
                match std::fs::read(&local) {
                    Ok(bytes) if !bytes.is_empty() => {
                        let slim = bcl_core::auth::skin_model(&self.auth.uuid) == "Alex";
                        match bcl_core::skin_server::set_skin(
                            bytes,
                            &self.auth.name,
                            &self.auth.uuid,
                            slim,
                        ) {
                            Ok(url) => {
                                let jar = bcl_core::skin_server::injector_path();
                                if bcl_core::skin_server::injector_ready() {
                                    extra_jvm
                                        .extend(bcl_core::skin_server::launch_args(&jar, &url));
                                    self.log("已注入本地皮肤服务，游戏内将显示导入的皮肤");
                                } else {
                                    self.prepare_skin_injector();
                                    self.hint("离线皮肤组件还在下载，本次启动游戏内是默认皮肤");
                                }
                            }
                            Err(e) => self.log(format!("本地皮肤服务启动失败：{e}")),
                        }
                    }
                    Ok(_) => self.log("本地皮肤文件为空，已跳过"),
                    Err(e) => self.log(format!("读取本地皮肤失败：{e}")),
                }
            }
        }
        // 窗口标题（PCL 的 LaunchArgumentTitle；版本级覆盖优先）
        let title_text = {
            let own = inst_settings.get_string("VersionArgumentTitle");
            if own.trim().is_empty() {
                self.settings.get_string("LaunchArgumentTitle")
            } else {
                own
            }
        };
        let title = Some(expand(&title_text, false)).filter(|s| !s.trim().is_empty());
        // 启动前命令也在此处一次性展开，避免在后面持有 self 的不可变借用
        let before_global = expand(&self.settings.get_string("LaunchArgumentRunCommand"), true);
        let before_instance = expand(&inst_before, true);
        let wait_global = self.settings.get_bool("LaunchAdvanceRunWait");
        let wait_instance = inst_settings.get_bool("VersionAdvanceRunWait", true);
        // GC 策略：版本设置 1~5 对应全局 0~4，0 = 跟随全局
        let gc = if (1..=5).contains(&inst_gc) {
            bcl_core::launch::GcStrategy::from_i64(inst_gc - 1)
        } else if self.settings.get_bool("LaunchArgumentEnableGC") {
            bcl_core::launch::GcStrategy::from_i64(
                self.settings.get_i64("LaunchAdvanceGC").clamp(0, 4),
            )
        } else {
            bcl_core::launch::GcStrategy::None
        };
        // 内存分配：版本级固定值 > 全局设置（自动四阶段 / 自定义档位 / 固定 MB）
        let ram_mb = if inst_ram > 0 {
            inst_ram.max(512) as u32
        } else {
            match self.settings.get_i64("LaunchRamType") {
                0 => bcl_core::memory::recommend_mb(
                    &inst.dir,
                    inst.modable(),
                    inst.loader == bcl_core::instance::LoaderKind::OptiFine,
                ),
                1 => bcl_core::memory::manual_ram_mb(
                    self.settings.get_i64("LaunchRamCustom").clamp(0, 40),
                ),
                _ => self.launch_ram.max(512),
            }
        };
        let params = LaunchParams {
            ram_mb,
            server: inst_server.or_else(|| {
                if self.launch_server.trim().is_empty() {
                    None
                } else {
                    Some(self.launch_server.trim().to_string())
                }
            }),
            extra_jvm,
            extra_game,
            gc,
            gc_java_major: java.major,
            title,
            window_width: {
                let mode = self.settings.get_i64("LaunchArgumentWindowType");
                let (lw, _lh) = self.launcher_size();
                window_size_for_mode(mode, self.settings.get_i64("LaunchArgumentWindowWidth"), lw)
            },
            window_height: {
                let mode = self.settings.get_i64("LaunchArgumentWindowType");
                let (_lw, lh) = self.launcher_size();
                window_size_for_mode_height(
                    mode,
                    self.settings.get_i64("LaunchArgumentWindowHeight"),
                    lh,
                )
            },
            fullscreen: self.settings.get_i64("LaunchArgumentWindowType") == 0,
            maximized: self.settings.get_i64("LaunchArgumentWindowType") == 4,
            custom_info: {
                let info = self.settings.get_string("LaunchArgumentInfo");
                Some(expand(&info, false)).filter(|s| !s.trim().is_empty())
            },
            priority: self.settings.get_i64("LaunchArgumentPriority").clamp(0, 2) as i32,
            game_dir: Some(inst.game_dir(self.settings.get_i64("LaunchArgumentIndieV2"))),
            demo: inst_settings.get_bool("VersionLaunchDemo", false),
            disable_jlw: self.settings.get_bool("LaunchAdvanceDisableJLW")
                || inst_settings.get_bool("VersionAdvanceDisableJLW", false),
            disable_lua: self.settings.get_bool("LaunchAdvanceDisableLUA")
                || inst_settings.get_bool("VersionAdvanceDisableLUA", false),
        };

        let auth = self.auth.clone();
        self.log(format!("准备启动 {}", inst.id));
        self.log(format!(
            "使用 {}  ({})",
            java.display(),
            java.path.display()
        ));

        // A20：按 PCL ToolHelpChinese 自动设置游戏语言（写 options.txt 的 lang）
        if self.settings.get_bool("ToolHelpChinese") {
            apply_game_language(&inst, &self.settings);
        }

        // 拼参数是纯计算，直接在 UI 线程做
        let plan = (|| -> anyhow::Result<launch::LaunchPlan> {
            let json = inst.resolve_json()?;
            launch::build_plan(&inst, &json, &java.path, &auth, &params)
        })();
        let plan = match plan {
            Ok(p) => p,
            Err(e) => {
                self.launch_error = Some(format!(
                    "构造启动参数失败：{}",
                    bcl_core::error::display_error(&e)
                ));
                return;
            }
        };

        // 启动前自定义命令：先全局、后版本（PCL 版本命令不覆盖全局）。
        // 两条命令各有独立的「是否等待执行完毕」开关（PCL
        // LaunchAdvanceRunWait / VersionAdvanceRunWait，默认均为 True）。
        for (before, wait) in [
            (before_global, wait_global),
            (before_instance, wait_instance),
        ] {
            if before.trim().is_empty() {
                continue;
            }
            let result = if wait {
                self.rt.block_on(launch::run_shell(&before, &inst.dir))
            } else {
                launch::run_shell_detached(&before, &inst.dir)
            };
            match result {
                Ok(()) => self.log(format!(
                    "已{}启动前命令：{before}",
                    if wait {
                        "执行"
                    } else {
                        "后台启动（不等待）"
                    }
                )),
                Err(e) => {
                    self.launch_error = Some(format!(
                        "启动前命令失败：{}",
                        bcl_core::error::display_error(&e)
                    ));
                    return;
                }
            }
        }

        // 拉起进程（毫秒级，同步等待可接受）
        match self.rt.block_on(launch::launch(&plan)) {
            Ok(process) => {
                let pid = process.pid().unwrap_or(0);
                self.hint_success(format!("已启动，PID {pid}"));
                self.log(format!("进程已启动，PID {pid}"));
                self.game = Some(process);
                self.game_started = false;
                self.game_stopping_by_user = false;
                // PCL：版本级标题优先，为空才用全局
                let version_title = inst.load_settings().get_string("VersionArgumentTitle");
                let raw_title = if version_title.trim().is_empty() {
                    self.settings.get_string("LaunchArgumentTitle")
                } else {
                    version_title
                };
                let title = expand(&raw_title, false);
                self.pending_title = (!title.trim().is_empty()).then_some((pid, title));
                self.running_instance = Some(inst.id.clone());
                self.music.on_game_start();
                // N3：累计启动次数 + 记录上次运行的版本（PCL SystemCount / SystemLastVersion）
                let count = self.settings.get_i64("SystemCount").saturating_add(1);
                self.settings.set("SystemCount", count);
                self.settings.set("SystemLastVersion", inst.id.clone());
                self.settings.set("VersionSelect", inst.id.clone());
                let _ = self.settings.save();
                self.log(format!("累计启动 {count} 次"));
                // PCL LaunchArgumentVisible：0 立即关闭 / 2 隐藏退出后关闭 /
                // 3 隐藏退出后重开 / 4 最小化 / 5 保持不变
                let visible = self.settings.get_i64("LaunchArgumentVisible").clamp(0, 5);
                self.launcher_visible_mode = visible;
                // PCL ModLaunch.vb:2196-2212：
                //   0 直接关闭 / 2,3 隐藏 / 4 最小化 / 5 不变
                // 注意 GameProcess 没有 kill_on_drop，关窗口不会杀游戏，
                // 所以档 0 可以安全地在启动后立刻关。
                match visibility_action(visible) {
                    VisibilityAction::Close => self.pending_close = true,
                    VisibilityAction::Hide => self.pending_hide = true,
                    VisibilityAction::Minimize => self.pending_minimize = true,
                    VisibilityAction::None | VisibilityAction::Restore => {}
                }
            }
            Err(e) => {
                let text = bcl_core::error::display_error(&e);
                self.hint_error(format!("启动失败：{text}"));
                self.log(format!("启动失败：{text}"));
            }
        }
    }

    // -----------------------------------------------------------------------
    // 消息处理
    // -----------------------------------------------------------------------

    fn handle_msg(&mut self, msg: Msg) {
        match msg {
            Msg::Instances(list) => {
                self.instances_scanning = false;
                let prev = self.current_instance().map(|i| i.id.clone());
                self.instances = list;
                if let Some(prev) = prev {
                    if let Some(idx) = self.instances.iter().position(|i| i.id == prev) {
                        self.selected = idx;
                    }
                }
                if self.selected >= self.instances.len() {
                    self.selected = 0;
                }
                // 加载器安装页默认用第一个实例作为父版本
                if self.loader_mc.is_empty() {
                    if let Some(inst) = self.instances.first() {
                        self.loader_mc = inst.id.clone();
                    }
                }
                // 截图 / 自动化时指定初始实例
                // N8：优先恢复上次选中的版本（BCL_INSTANCE 调试钩子仍可覆盖）
                if !self.pending_version_select.is_empty() {
                    let wanted = std::mem::take(&mut self.pending_version_select);
                    if let Some(idx) = self.instances.iter().position(|i| i.id == wanted) {
                        self.selected = idx;
                        self.refresh_mods();
                    } else {
                        // 上次选中的版本被删了：退到「上次运行过的版本」，
                        // 再不行就选第一个就绪的，别让用户面对一个坏版本
                        let last = self.settings.get_string("SystemLastVersion");
                        let fallback =
                            bcl_core::instance::choose_default_index(&self.instances, &last);
                        if let Some(idx) = fallback {
                            self.selected = idx;
                            self.refresh_mods();
                            log::info!(
                                "上次选中的版本 {wanted} 不存在，已回退到 {}",
                                self.instances[idx].id
                            );
                        }
                    }
                }
                self.instances_loaded = true;
                if let Ok(wanted) = std::env::var("BCL_INSTANCE") {
                    if let Some(idx) = self.instances.iter().position(|i| i.id == wanted) {
                        self.selected = idx;
                        if self.instance_tab == InstanceTab::Mods {
                            self.refresh_mods();
                        }
                    }
                }
                if self.page == Page::Instance || self.page == Page::Dashboard {
                    self.refresh_mods();
                }
                // 截图 / 调试用
                if std::env::var("BCL_CRASH").is_ok() {
                    self.analyze_crash();
                }
                self.maybe_autolaunch();
                if self.instances_rescan_pending {
                    self.instances_rescan_pending = false;
                    self.refresh_instances();
                }
            }
            Msg::JavaInstalled(j) => {
                self.task = None;
                self.hint_success(format!("已装好 {}，正在重新扫描", j.display()));
                self.log(format!("Java 安装完成：{}", j.path.display()));
                // 关键修复：把刚装好的 Java 立刻加入列表，不等异步扫描。
                // 否则用户在「重新扫描」完成前点「启动游戏」仍然会报"没找到 Java"。
                if !self.java_list.iter().any(|x| x.home == j.home) {
                    self.java_list.push((*j).clone());
                    self.java_list.sort_by_key(|a| std::cmp::Reverse(a.major));
                }
                // 先落盘：关闭「自动搜索」时 refresh_java 会按持久化列表重建，
                // 不先写进去，刚装好的 Java 会被覆盖掉。
                self.persist_java_list();
                self.launch_error = None;
                self.java_needed = None;
                self.pending_relaunch_after_java = false;
                self.refresh_java();
                self.refresh_instances();
                if self.retry_launch_after_java {
                    self.retry_launch_after_java = false;
                    self.hint("Java 已就绪，正在重试启动…");
                    self.launch_game();
                } else {
                    self.hint("Java 已就绪，现在可以直接点「启动游戏」");
                }
            }
            Msg::Java(list) => {
                self.java_scanning = false;
                let n = list.len();
                self.java_list = list;
                if n == 0 {
                    self.hint_error("没有找到可用的 Java");
                } else {
                    self.hint_success(format!("已找到 {n} 个 Java"));
                }
                self.persist_java_list();
                // 「无法启动」弹窗里点过「重新扫描 Java」：扫描完成后自动关掉弹窗，
                // 用户不用手动关，再点一次「启动游戏」即可
                if self.pending_relaunch_after_java {
                    self.pending_relaunch_after_java = false;
                    if n > 0 && self.launch_error.is_some() {
                        self.launch_error = None;
                        self.java_needed = None;
                        self.hint("Java 已就绪，现在可以点「启动游戏」");
                    }
                }
                self.maybe_autolaunch();
            }
            Msg::Manifest(m) => {
                self.manifest_loading = false;
                self.manifest = Some(*m);
            }
            Msg::LoaderVersions(list) => {
                self.loader_versions_loading = false;
                let n = list.len();
                self.loader_pick = list.first().map(|v| v.version.clone());
                self.loader_versions = list;
                if n == 0 {
                    self.hint_error(format!(
                        "{} 没有适配 {} 的版本",
                        self.loader_kind.name(),
                        self.loader_mc
                    ));
                } else {
                    self.hint_success(format!("{} 有 {n} 个版本可选", self.loader_kind.name()));
                }
            }
            Msg::MsDevice(info) => {
                // PCL：设备码登录时自动复制 user_code 并打开验证网页
                bcl_core::util::copy_to_clipboard(&info.user_code);
                if let Err(e) = bcl_core::util::open_url(&info.verification_uri) {
                    self.log(format!("打开授权页失败（已复制链接）：{e}"));
                    bcl_core::util::copy_to_clipboard(&info.verification_uri);
                }
                self.ms_status = "代码已复制，请在浏览器里完成授权".into();
                self.hint("已复制登录代码并打开授权页面");
                self.ms_device = Some(*info);
            }
            Msg::MsAuth(info, refresh) => {
                self.ms_device = None;
                self.ms_status.clear();
                let name = info.name.clone();
                // PCL 的 V2 缓存：refresh / access / uuid / name / expires 全部落盘
                self.settings.set("LoginMsRefresh", refresh.clone());
                self.settings
                    .set("LoginMsAccess", info.access_token.clone());
                self.settings.set("LoginMsUuid", info.uuid.clone());
                self.settings.set("LoginMsName", name.clone());
                self.settings
                    .set("LoginMsExpires", bcl_core::util::now_ms() + 86_400_000);
                self.settings.set("LoginType", "Ms".to_string());
                // N5：多账号缓存（PCL LoginMsJson）
                let mut accounts =
                    auth::MsAccounts::from_json(&self.settings.get_string("LoginMsJson"));
                accounts.upsert(&name, &refresh);
                self.settings.set("LoginMsJson", accounts.to_json());
                let _ = self.settings.save();
                self.auth = *info;
                self.refresh_skin();
                self.hint_success(format!("微软登录成功：{name}"));
            }
            Msg::MsRefreshed(info, refresh) => {
                let mut accounts =
                    auth::MsAccounts::from_json(&self.settings.get_string("LoginMsJson"));
                accounts.upsert(&info.name, &refresh);
                self.settings.set("LoginMsJson", accounts.to_json());
                self.settings.set("LoginMsRefresh", refresh);
                self.settings
                    .set("LoginMsAccess", info.access_token.clone());
                self.settings
                    .set("LoginMsExpires", bcl_core::util::now_ms() + 86_400_000);
                let _ = self.settings.save();
                self.auth = *info;
                self.refresh_skin();
                self.log("微软令牌已自动刷新");
            }
            Msg::ThirdLogin(result, jvm_args) => {
                self.third_jvm_args = jvm_args;
                self.auth = AuthInfo {
                    name: result.name.clone(),
                    uuid: result.uuid.replace('-', ""),
                    access_token: result.access_token.clone(),
                    user_type: "mojang".into(),
                    skin_url: None,
                };
                self.login_name = result.name.clone();
                self.settings.set(
                    "LoginThirdCache",
                    serde_json::to_value(&result.cache).unwrap_or_default(),
                );
                self.settings
                    .set("LoginType", result.kind.token().to_string());
                let _ = self.settings.save();
                self.refresh_skin();
                self.hint_success(format!("{} 登录成功：{}", result.kind.label(), result.name));
            }
            Msg::ThirdLoginFailed(e) => {
                self.hint_error(format!("第三方登录失败：{e}"));
                self.log(format!("第三方登录失败：{e}"));
            }
            Msg::MsRefreshFailed(e) => {
                self.log(format!("微软令牌刷新失败：{e}"));
                self.hint_error("微软账号登录已过期，请重新登录");
                self.settings.set("LoginType", "Legacy".to_string());
            }
            Msg::ServerState(key, status) => {
                self.server_states.insert(key, status.map(|s| *s));
            }
            Msg::ModUpdates(list) => {
                self.mod_updating = false;
                let n = list.len();
                self.mod_updates = list;
                if n == 0 {
                    self.hint_success("所有 Mod 都是最新的");
                } else {
                    self.hint_success(format!("{n} 个 Mod 有更新"));
                }
            }
            Msg::Skin(bytes) => {
                self.skin_pending = Some(bytes);
            }
            Msg::SkinBody(bytes) => {
                self.skin_body_pending = Some(bytes);
            }
            Msg::PremiumIdentity(info) => {
                self.auth = *info;
                self.skin_uuid.clear();
                self.refresh_skin();
                self.log("已应用正版皮肤身份");
            }
            Msg::MsFailed(e) => {
                self.ms_device = None;
                self.ms_status.clear();
                self.hint_error(format!("微软登录失败：{e}"));
            }
            Msg::ModSearch(list) => {
                self.mod_searching = false;
                let n = list.len();
                self.mod_results = list;
                if n == 0 {
                    self.hint("没有搜到匹配的 Mod");
                } else {
                    self.hint_success(format!("找到 {n} 个 Mod"));
                }
            }
            Msg::ResourceSearch(list) => {
                self.resource_searching = false;
                let n = list.len();
                self.resource_results = list;
                if n == 0 {
                    self.hint("没有搜到匹配的资源");
                } else {
                    self.hint_success(format!("找到 {n} 个资源"));
                }
            }
            Msg::ResourceVersions(_id, versions) => {
                self.resource_versions_loading = false;
                self.resource_versions = versions;
            }
            Msg::Mods(list) => {
                self.mods = list;
            }
            Msg::ModpackInstalled(id) => {
                // 装完整合包后自动选中新版本（PCL 也是这个行为），
                // 不等用户自己去列表里找
                self.pending_version_select = id.clone();
                self.settings.set("VersionSelect", id.clone());
                let _ = self.settings.save();
                self.log(format!("整合包实例已就绪：{id}"));
            }
            Msg::Done { title, result } => {
                // 迟到的旧任务完成消息不能清掉新任务的进度
                if should_clear_task(&self.task_title, &title) {
                    self.task = None;
                    self.instance_lock.clear();
                }
                match result {
                    Ok(text) => {
                        self.hint_success(format!("{title}：{text}"));
                        self.log(format!("[{title}] {text}"));
                        self.refresh_instances();
                    }
                    Err(e) => {
                        self.hint_error(format!("{title} 失败：{e}"));
                        self.log(format!("[{title}] 失败：{e}"));
                    }
                }
            }
            Msg::Hint(text) => self.hint(text),
            Msg::Log(line) => self.log(line),
        }
    }

    fn poll_background(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            self.handle_msg(msg);
        }

        // 任务结束后清除
        if let Some(task) = &self.task {
            if task.state().is_done() {
                if task.state() == bcl_core::loader::LoadState::Failed {
                    if let Some(err) = task.error() {
                        self.hint_error(format!("{} 失败：{err}", self.task_title));
                    }
                }
                self.task = None;
            }
        }

        // 游戏进程
        if self.game.is_some() {
            let (lines, exited) = {
                let game = self.game.as_mut().unwrap();
                let lines = game.drain_log();
                let exited = game.child.try_wait().ok().flatten();
                (lines, exited)
            };

            for l in &lines {
                // A18：从日志判断游戏窗口已经起来（PCL ModWatcher）
                if !self.game_started
                    && bcl_core::launch::looks_like_started(std::slice::from_ref(l))
                {
                    self.game_started = true;
                    self.log("游戏窗口已启动");
                }
                self.log.push(l.clone());
            }
            // A10：窗口出现后从外部改标题（vanilla 没有 --title 参数）。
            // 窗口可能比日志标志晚创建，WindowNotFound 时保留 pending 下帧重试。
            if self.game_started {
                if let Some((pid, title)) = self.pending_title.clone() {
                    match bcl_core::window_title::set_window_title(pid, &title) {
                        bcl_core::window_title::TitleResult::Applied => {
                            self.log(format!(
                                "{}：{title}",
                                bcl_core::window_title::describe(
                                    bcl_core::window_title::TitleResult::Applied
                                )
                            ));
                            self.pending_title = None;
                        }
                        bcl_core::window_title::TitleResult::WindowNotFound => {}
                        r @ (bcl_core::window_title::TitleResult::Unsupported
                        | bcl_core::window_title::TitleResult::Failed) => {
                            self.log(bcl_core::window_title::describe(r));
                            self.pending_title = None;
                        }
                    }
                }
            }
            if self.log.len() > 1000 {
                let excess = self.log.len() - 1000;
                self.log.drain(..excess);
            }

            if let Some(status) = exited {
                // 在重置前捕获：PCL ModWatcher.vb:168-176 把「窗口从未出现
                // 就退出」也判为崩溃（最常见的缺库 / Java 不对），
                // 只看退出码会把它误报成「正常退出」。
                let window_appeared = self.game_started;
                self.game = None;
                self.game_started = false;
                self.music.on_game_exit();
                // 启动后自定义命令
                let after_raw = self.settings.get_string("LaunchArgumentRunCommandAfter");
                let vars: std::collections::HashMap<String, String> = self
                    .settings
                    .get("CustomVariables")
                    .as_object()
                    .map(|m| {
                        m.iter()
                            .map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                let after_ctx = bcl_core::markers::MarkerContext {
                    launcher_version: bcl_core::VERSION.into(),
                    branch: "OpenSource".into(),
                    user_name: self.auth.name.clone(),
                    uuid: self.auth.uuid_dashed(),
                    login_type: self.auth.user_type.clone(),
                    version_id: self.running_instance.clone().unwrap_or_default(),
                    ..Default::default()
                };
                let after = bcl_core::markers::replace(
                    &after_raw,
                    &after_ctx,
                    Some(&self.settings.clone()),
                    &vars,
                    true,
                );
                if !after.trim().is_empty() {
                    let dir = self
                        .running_instance
                        .as_ref()
                        .and_then(|id| self.instances.iter().find(|i| &i.id == id))
                        .map(|i| i.dir.clone())
                        .unwrap_or_else(|| bcl_core::paths::PATHS.game.clone());
                    let text = after.clone();
                    match self.rt.block_on(launch::run_shell(&text, &dir)) {
                        Ok(()) => self.log(format!("已执行启动后命令：{text}")),
                        Err(e) => self.hint_error(format!(
                            "启动后命令失败：{}",
                            bcl_core::error::display_error(&e)
                        )),
                    }
                }
                let user_stopped = self.game_stopping_by_user;
                self.game_stopping_by_user = false;
                if should_analyze_crash(user_stopped, status.success(), window_appeared) {
                    let reason = if !window_appeared {
                        "游戏窗口尚未出现就退出了"
                    } else {
                        "游戏异常退出"
                    };
                    self.hint_error(format!("{reason}（{status}），正在分析日志"));
                    self.log(format!("崩溃判定：{reason}"));
                    self.analyze_crash();
                } else if user_stopped {
                    self.hint_success("游戏已结束");
                } else {
                    self.hint_success("游戏已正常退出");
                }
                self.log(format!("游戏进程结束：{status}"));
                // PCL LaunchArgumentVisible：退出后按设置恢复 / 关闭启动器
                // 档 0 在启动时已经关了窗口，通常走不到这里。
                // 档 2：PCL ModWatcher.vb:43-52 默认恢复窗口（只有
                // TriggerLauncherShutdown 时才关），我们没有该触发源。
                if matches!(
                    exit_visibility_action(self.launcher_visible_mode),
                    VisibilityAction::Restore
                ) {
                    self.pending_restore = true;
                }
                // N7：旧的「启动后关闭启动器」开关（LaunchAutoClose）仍然生效
                if self.settings.get_bool("LaunchAutoClose") {
                    self.pending_close = true;
                }
                self.launcher_visible_mode = 5;
                self.running_instance = None;
            }
        }
    }

    // -----------------------------------------------------------------------
    // 绘制
    // -----------------------------------------------------------------------

    /// 顶部栏：液态玻璃 + 固定搜索 + 窗口控制。
    fn top_bar(&mut self, ui: &mut egui::Ui, p: Palette) {
        let ctx = ui.ctx().clone();

        egui::Panel::top("topbar")
            .exact_size(72.0)
            .frame(egui::Frame::NONE.fill(p.bg).inner_margin(egui::Margin {
                left: 16,
                right: 16,
                top: 10,
                bottom: 6,
            }))
            .show(ui, |ui| {
                let size = egui::vec2(ui.available_width(), 54.0);
                widgets::glass_sized(ui, p, size, 26.0, 0.0, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.add_space(22.0);
                        // G5：标题栏样式（无 / 默认 / 文本 / 图片）
                        match self.settings.get_i64("UiLogoType").clamp(0, 3) {
                            0 => {}
                            2 => {
                                let text = self.settings.get_string("UiLogoText");
                                ui.label(
                                    RichText::new(if text.is_empty() {
                                        self.page.title().to_string()
                                    } else {
                                        text
                                    })
                                    .size(16.0)
                                    .strong()
                                    .color(p.text),
                                );
                            }
                            3 => {
                                // 图片标题栏：从配置目录加载 Logo.png
                                let path = bcl_core::paths::PATHS.appdata.join("Logo.png");
                                if let Some(tex) = self.logo_texture.as_ref() {
                                    ui.add(egui::Image::new(tex).max_height(26.0));
                                } else {
                                    ui.label(
                                        RichText::new(format!(
                                            "{}（未找到 {}）",
                                            self.page.title(),
                                            path.display()
                                        ))
                                        .size(14.0)
                                        .color(p.text),
                                    );
                                }
                            }
                            _ => {
                                ui.label(
                                    RichText::new(self.page.title())
                                        .size(16.0)
                                        .strong()
                                        .color(p.text),
                                );
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new(bcl_core::APP_NAME)
                                        .size(11.0)
                                        .color(p.text_faint),
                                );
                            }
                        }

                        // 拖动区
                        let drag_w = (ui.available_width() - 500.0).max(20.0);
                        let (_, drag_resp) = ui
                            .allocate_exact_size(Vec2::new(drag_w, 44.0), Sense::click_and_drag());
                        if drag_resp.drag_started() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                        }
                        if drag_resp.double_clicked() {
                            let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                        }

                        let resp = widgets::search_field(
                            ui,
                            p,
                            &mut self.palette_query,
                            "搜索页面、实例、服务器…",
                            300.0,
                        );
                        self.palette_open =
                            resp.has_focus() && !self.palette_query.trim().is_empty();

                        ui.add_space(8.0);
                        // G4：背景音乐控制（暂停/恢复/下一曲）
                        if self.settings.get_bool("UiMusic") && !self.music.all.is_empty() {
                            let icon = match self.music.state {
                                bcl_core::music::MusicState::Playing => "❚❚",
                                bcl_core::music::MusicState::Paused => "▶",
                                bcl_core::music::MusicState::Stopped => "♪",
                            };
                            let btn = widgets::text_button(ui, p, icon);
                            if btn.clicked() {
                                match self.music.state {
                                    bcl_core::music::MusicState::Playing => self.music.pause(),
                                    bcl_core::music::MusicState::Paused => self.music.resume(),
                                    bcl_core::music::MusicState::Stopped => {
                                        self.music.play_next();
                                    }
                                }
                            }
                            if btn.secondary_clicked() {
                                self.music.play_next();
                            }
                            if let Some(cur) = &self.music.current {
                                btn.on_hover_text(
                                    cur.file_name()
                                        .map(|s| s.to_string_lossy().to_string())
                                        .unwrap_or_default(),
                                );
                            }
                        }

                        ui.add_space(8.0);
                        if widgets::text_button(ui, p, if self.dark { "浅色" } else { "深色" })
                            .clicked()
                        {
                            self.dark = !self.dark;
                            self.settings.set("UiDarkMode", self.dark);
                            let _ = self.settings.save();
                            theme::install(ui.ctx(), self.dark);
                        }

                        ui.add_space(8.0);
                        if window_button(ui, p, WindowButton::Close) {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if window_button(ui, p, WindowButton::Maximize) {
                            let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                        }
                        if window_button(ui, p, WindowButton::Minimize) {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }
                        ui.add_space(12.0);
                    });
                });
            });
    }

    /// 搜索下拉结果（Spotlight 风格）。
    fn palette_overlay(&mut self, ctx: &egui::Context, p: Palette, screen: Rect) {
        let query = self.palette_query.trim().to_lowercase();
        if query.is_empty() {
            return;
        }

        // 收集匹配项
        let mut results: Vec<(String, String, Page, Option<usize>)> = Vec::new();
        for page in Page::ALL {
            if page.title().to_lowercase().contains(&query) {
                results.push((page.title().to_string(), "页面".into(), page, None));
            }
        }
        for (idx, inst) in self.instances.iter().enumerate() {
            if inst.id.to_lowercase().contains(&query) {
                results.push((
                    inst.display_name(),
                    format!("版本 · {}", inst.id),
                    Page::Instance,
                    Some(idx),
                ));
            }
        }
        for (idx, entry) in self.servers.iter().enumerate() {
            if entry.name.to_lowercase().contains(&query)
                || entry.address.to_lowercase().contains(&query)
            {
                results.push((
                    entry.name.clone(),
                    format!("服务器 · {}", entry.display_address()),
                    Page::Link,
                    Some(idx),
                ));
            }
        }
        results.truncate(8);

        let width = 420.0_f32;
        egui::Area::new(egui::Id::unique("palette"))
            .fixed_pos(Pos2::new(screen.left() + 250.0, screen.top() + 74.0))
            .order(egui::Order::Tooltip)
            .show(ctx, |ui| {
                ui.set_width(width);
                widgets::glass(ui, p, 22.0, 8.0, |ui| {
                    ui.set_min_width(width - 20.0);
                    ui.set_max_width(width - 20.0);
                    if results.is_empty() {
                        ui.label(RichText::new("没有匹配项").size(12.5).color(p.text_faint));
                    }
                    for (title, kind, page, idx) in &results {
                        let resp = ui.horizontal(|ui| {
                            ui.label(RichText::new(title).size(13.5).color(p.text));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(kind).size(11.0).color(p.text_faint));
                            });
                        });
                        let resp = ui.interact(
                            resp.response.rect,
                            ui.scope_id().with(("palette-item", title)),
                            Sense::click(),
                        );
                        if resp.hovered() {
                            ui.painter().rect_filled(
                                resp.rect.expand2(Vec2::new(4.0, 2.0)),
                                theme::RADIUS_SMALL,
                                p.surface_high,
                            );
                        }
                        if resp.clicked() {
                            self.page = *page;
                            if let Some(i) = idx {
                                match page {
                                    Page::Instance => self.selected = *i,
                                    Page::Link => self.server_selected = *i,
                                    _ => {}
                                }
                            }
                            self.palette_query.clear();
                        }
                    }
                });
            });
    }

    /// 左侧导航（玻璃胶囊）。
    fn nav_rail(&mut self, ui: &mut egui::Ui, p: Palette) {
        egui::Panel::left("nav")
            .exact_size(224.0)
            .resizable(false)
            .frame(egui::Frame::NONE.fill(p.bg).inner_margin(egui::Margin {
                left: 16,
                right: 6,
                top: 2,
                bottom: 16,
            }))
            .show(ui, |ui| {
                let size = egui::vec2(ui.available_width(), ui.available_height());
                widgets::glass_sized(ui, p, size, 28.0, 12.0, |ui| {
                    for page in Page::ALL {
                        // G7：功能隐藏（PCL UiHiddenPage*），F12 临时恢复
                        let key = match page {
                            Page::Download => "UiHiddenPageDownload",
                            Page::Link => "UiHiddenPageLink",
                            Page::Setup => "UiHiddenPageSetup",
                            Page::Other => "UiHiddenPageOther",
                            _ => "",
                        };
                        if !key.is_empty() && self.settings.get_bool(key) && !self.temp_show_hidden
                        {
                            continue;
                        }
                        if widgets::nav_item(ui, p, page.icon(), page.title(), self.page == page)
                            .clicked()
                        {
                            self.page = page;
                            if page == Page::Instance {
                                self.refresh_mods();
                            }
                            if page == Page::Download && self.manifest.is_none() {
                                self.load_manifest();
                            }
                            if page == Page::Link {
                                self.ping_servers();
                            }
                        }
                        ui.add_space(2.0);
                    }

                    ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!(
                                "v{} · {}",
                                bcl_core::VERSION,
                                std::env::consts::OS
                            ))
                            .size(10.5)
                            .color(p.text_faint),
                        );
                    });
                });
            });
    }

    /// 底部面板：可拖拽、吸附三档，展示实时任务与下载统计。
    fn sheet(&mut self, ui: &mut egui::Ui, p: Palette) {
        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();

        let has_task = self.task.is_some();
        if has_task && self.sheet_target <= 0.0 && self.sheet_height <= 0.0 {
            self.sheet_target = 72.0;
        }
        if !has_task && self.sheet_target <= 0.0 && self.sheet_height < 4.0 {
            return;
        }

        let full = (screen.height() * 0.72).max(260.0);
        let half = (screen.height() * 0.40).max(180.0);
        let collapsed = 72.0f32;

        // 平滑跟随
        let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.1);
        self.sheet_height += (self.sheet_target - self.sheet_height) * (dt * 16.0).min(1.0);
        let h = self.sheet_height.clamp(0.0, full);
        if h < 4.0 {
            return;
        }

        let width = (screen.width() - 32.0).max(320.0);
        let pos = Pos2::new(screen.left() + 16.0, screen.bottom() - 12.0 - h);

        // 实时统计（采样在主循环里做）
        let bytes = bcl_core::stats::DOWNLOAD.bytes();
        let speed = self.speed.speed();
        let history = self.speed.history().to_vec();

        let task = self.task.clone();
        let mut cancel_clicked = false;
        let mut close_clicked = false;

        let rect = Rect::from_min_size(pos, Vec2::new(width, h));
        egui::Area::new(egui::Id::unique("sheet"))
            .fixed_pos(pos)
            .order(egui::Order::Foreground)
            .show(&ctx, |ui| {
                let painter = ui.painter().clone();
                // 背景：不透明玻璃面板 + 柔和投影（egui 没有背景模糊，
                // 半透明会让下面的页面文字透上来，必须用不透明色）
                widgets::soft_shadow(
                    &painter,
                    rect,
                    theme::SQUIRCLE_SHEET,
                    Color32::from_black_alpha(70),
                    20.0,
                );
                widgets::squircle(&painter, rect, theme::SQUIRCLE_SHEET, p.glass_solid);
                painter.rect_stroke(
                    rect.shrink(0.5),
                    egui::CornerRadius::same(theme::SQUIRCLE_SHEET.round() as u8),
                    egui::Stroke::new(1.0, p.glass_edge),
                    egui::StrokeKind::Inside,
                );
                // 吞掉落在面板上的点击，避免穿透到下面的页面
                ui.interact(
                    rect,
                    egui::Id::unique("sheet-block"),
                    Sense::click_and_drag(),
                );

                let inner = rect.shrink2(Vec2::new(22.0, 10.0));
                let clip = inner.intersect(painter.clip_rect());
                ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                    ui.set_clip_rect(clip);

                    // ---- 抓手 ----
                    let (grab_rect, grab_resp) = ui.allocate_exact_size(
                        Vec2::new(inner.width(), 20.0),
                        Sense::click_and_drag(),
                    );
                    if grab_resp.dragged() {
                        self.sheet_target = (self.sheet_target - grab_resp.drag_delta().y)
                            .clamp(collapsed * 0.6, full);
                        self.sheet_height = self.sheet_target;
                    }
                    if grab_resp.drag_stopped() {
                        let v = self.sheet_target;
                        let mut best = collapsed;
                        let mut best_d = f32::MAX;
                        for snap in [collapsed, half, full] {
                            let d = (v - snap).abs();
                            if d < best_d {
                                best_d = d;
                                best = snap;
                            }
                        }
                        self.sheet_target = best;
                    }
                    if grab_resp.clicked() {
                        // 点一下在"收起"和"一半"之间切换
                        self.sheet_target = if self.sheet_target > collapsed + 1.0 {
                            collapsed
                        } else {
                            half
                        };
                    }
                    widgets::squircle(
                        ui.painter(),
                        Rect::from_center_size(grab_rect.center(), Vec2::new(38.0, 4.0)),
                        2.0,
                        p.text_faint.gamma_multiply(0.55),
                    );

                    // ---- 标题行 ----
                    ui.horizontal(|ui| {
                        let (title, progress, msg) = match &task {
                            Some(t) => (self.task_title.clone(), t.progress() as f32, t.message()),
                            None => ("空闲".to_string(), 0.0, String::new()),
                        };
                        ui.label(RichText::new(title).size(14.5).strong().color(p.text));
                        if task.is_some() {
                            ui.label(
                                RichText::new(format!("{:.0}%", progress * 100.0))
                                    .size(12.0)
                                    .color(p.primary),
                            );
                        }
                        if !msg.is_empty() {
                            ui.label(RichText::new(&msg).size(11.5).color(p.text_faint));
                        }

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            // B6：失败时点错误详情复制到剪贴板（PCL 失败卡片同款）
                            if let Some(t) = &task {
                                if let Some(err) = t.error() {
                                    if widgets::text_button(ui, p, "复制错误").clicked() {
                                        bcl_core::util::copy_to_clipboard(&format!(
                                            "{}\n{}",
                                            self.task_title, err
                                        ));
                                        self.hint("错误详情已复制");
                                    }
                                }
                            }
                            if task.is_some() {
                                if widgets::text_button(ui, p, "取消").clicked() {
                                    cancel_clicked = true;
                                }
                            } else if widgets::text_button(ui, p, "关闭").clicked() {
                                close_clicked = true;
                            }
                        });
                    });

                    if h < 110.0 {
                        return;
                    }

                    ui.add_space(6.0);
                    widgets::progress_bar(
                        ui,
                        p,
                        task.as_ref().map(|t| t.progress() as f32).unwrap_or(0.0),
                        6.0,
                    );

                    if h < 190.0 {
                        return;
                    }

                    // B6：任务分步详情（状态 / 耗时 / 并发设置）
                    if let Some(t) = &task {
                        ui.add_space(8.0);
                        let state_text = match t.state() {
                            bcl_core::loader::LoadState::Waiting => "等待中",
                            bcl_core::loader::LoadState::Loading => "进行中",
                            bcl_core::loader::LoadState::Finished => "已完成",
                            bcl_core::loader::LoadState::Failed => "失败",
                            bcl_core::loader::LoadState::Canceled => "已取消",
                        };
                        ui.label(
                            RichText::new(format!(
                                "状态 {} · 耗时 {} · 并发 {} 文件 × {} 分片",
                                state_text,
                                bcl_core::util::format_duration(t.elapsed()),
                                self.settings.get_i64("DownloadThread"),
                                self.settings.get_i64("DownloadThreadPerFile"),
                            ))
                            .size(11.0)
                            .color(p.text_faint),
                        );
                    }

                    // ---- 实时统计 ----
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        let w = ui.available_width();
                        ui.allocate_ui_with_layout(
                            Vec2::new((w - 24.0) * 0.55, 96.0),
                            Layout::top_down(Align::Min),
                            |ui| {
                                widgets::sparkline(ui, p, &history, 94.0, p.primary);
                            },
                        );
                        ui.add_space(12.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;
                            ui.spacing_mut().interact_size.y = 21.0;
                            widgets::kv_row(ui, p, "速度", &bcl_core::util::format_speed(speed));
                            widgets::kv_row(
                                ui,
                                p,
                                "本次下载",
                                &bcl_core::util::format_bytes(bytes),
                            );
                            widgets::kv_row(
                                ui,
                                p,
                                "文件",
                                &format!("{} 个", bcl_core::stats::DOWNLOAD.files()),
                            );
                            widgets::kv_row(
                                ui,
                                p,
                                "运行时长",
                                &bcl_core::util::format_duration(self.started_at.elapsed()),
                            );
                        });
                    });

                    // ---- 日志 ----
                    ui.add_space(10.0);
                    let remaining = inner.bottom() - ui.cursor().top();
                    if remaining > 56.0 {
                        let max_h = (remaining - 2.0).min(inner.height() * 0.42);
                        widgets::log_view(ui, p, &self.log, max_h.max(48.0));
                    }
                });
            });

        if cancel_clicked {
            if let Some(t) = &self.task {
                t.cancel();
            }
        }
        if close_clicked {
            self.sheet_target = 0.0;
        }
    }

    fn ms_login_window(&mut self, ctx: &egui::Context, p: Palette) {
        let Some(device) = self.ms_device.clone() else {
            return;
        };
        let mut open = true;
        egui::Window::new("微软登录")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(460.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("在浏览器里输入下面的代码完成授权")
                        .size(13.0)
                        .color(p.text_dim),
                );
                ui.add_space(10.0);

                let (rect, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 52.0), Sense::hover());
                ui.painter()
                    .rect_filled(rect, theme::RADIUS_ITEM, p.primary_bg);
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    &device.user_code,
                    egui::FontId::proportional(26.0),
                    p.primary,
                );

                ui.add_space(10.0);
                ui.label(
                    RichText::new(&device.verification_uri)
                        .size(13.0)
                        .color(p.primary),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("{} 秒内有效", device.expires_in))
                        .size(11.5)
                        .color(p.text_faint),
                );

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if widgets::primary_button(ui, p, "打开授权页面").clicked() {
                        let _ = bcl_core::util::open_url(&device.verification_uri);
                    }
                    if widgets::ghost_button(ui, p, "复制代码").clicked() {
                        bcl_core::util::copy_to_clipboard(&device.user_code);
                        self.hint_success("代码已复制");
                    }
                    if widgets::ghost_button(ui, p, "取消").clicked() {
                        self.ms_device = None;
                        self.ms_status.clear();
                    }
                });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        RichText::new(&self.ms_status)
                            .size(11.5)
                            .color(p.text_faint),
                    );
                });
            });
        if !open {
            self.ms_device = None;
        }
    }

    /// 启动前的硬错误弹窗（缺 Java / 参数构造失败），必须常驻到用户处理。
    fn launch_error_window(&mut self, ctx: &egui::Context, p: Palette) {
        let Some(msg) = self.launch_error.clone() else {
            return;
        };
        let mut open = true;
        egui::Window::new("无法启动")
            .open(&mut open)
            .title_bar(false)
            .frame(widgets::dialog_frame(p))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_width(420.0);
                ui.horizontal(|ui| {
                    let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 5.0, p.danger);
                    ui.add_space(2.0);
                    ui.label(RichText::new("无法启动").size(16.0).strong().color(p.text));
                });
                ui.add_space(10.0);
                ui.label(RichText::new(&msg).size(12.5).color(p.text_dim));
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    if widgets::primary_button(ui, p, "去设置").clicked() {
                        self.page = Page::Setup;
                        self.setup_tab = SetupTab::Launch;
                        self.launch_error = None;
                        self.java_needed = None;
                    }
                    if widgets::ghost_button(ui, p, "重新扫描 Java").clicked() {
                        self.pending_relaunch_after_java = true;
                        self.refresh_java();
                        self.hint("正在重新扫描 Java…");
                    }
                    if let Some(major) = self.java_needed {
                        if widgets::primary_button(ui, p, "自动下载 Java").clicked() {
                            // PCL 的 SelectOrDownloadJava 是内嵌在启动流程里的：
                            // 下载完会继续启动，用户不用再点一次
                            self.retry_launch_after_java = true;
                            self.auto_install_java(major);
                        }
                    }
                    if msg.contains("Java") && widgets::ghost_button(ui, p, "手动下载").clicked()
                    {
                        let _ = bcl_core::util::open_url("https://adoptium.net/temurin/releases/");
                    }
                    if widgets::ghost_button(ui, p, "关闭").clicked() {
                        self.launch_error = None;
                        self.java_needed = None;
                        self.retry_launch_after_java = false;
                    }
                });
            });
        if !open {
            self.launch_error = None;
            self.java_needed = None;
        }
    }

    /// 整合包导出配置窗口（PCL PageInstanceExport）。
    fn export_window(&mut self, ctx: &egui::Context, p: Palette) {
        if !self.export_open {
            return;
        }
        let mut open = true;
        egui::Window::new("导出整合包")
            .open(&mut open)
            .title_bar(false)
            .frame(widgets::dialog_frame(p))
            .collapsible(false)
            .resizable(true)
            .default_size([520.0, 560.0])
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label(RichText::new("导出整合包").size(16.0).strong().color(p.text));
                ui.add_space(8.0);
                ui.label(
                    RichText::new("按 PCL 的勾选式文件规则打包，配置会保存在版本目录")
                        .size(11.5)
                        .color(p.text_faint),
                );
                ui.add_space(8.0);
                widgets::text_input(ui, p, &mut self.export_config.name, "整合包名称", 320.0);
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    widgets::text_input(ui, p, &mut self.export_config.version, "版本", 140.0);
                    widgets::text_input(ui, p, &mut self.export_config.author, "作者", 160.0);
                });
                widgets::text_input(
                    ui,
                    p,
                    &mut self.export_config.description,
                    "描述（可选）",
                    400.0,
                );
                ui.add_space(10.0);
                ui.label(RichText::new("打包内容").size(13.0).strong().color(p.text));
                ui.add_space(4.0);
                let mut include_mods = self.export_config.include_mods;
                if widgets::toggle(ui, p, &mut include_mods, "内嵌 Mod 文件（否则只写索引）")
                    .changed()
                {
                    self.export_config.include_mods = include_mods;
                }
                let rules = self.export_rules_available.clone();
                ui.horizontal_wrapped(|ui| {
                    for rule in &rules {
                        let mut selected = self.export_config.rules.contains(rule);
                        if ui.checkbox(&mut selected, RichText::new(rule).size(11.5)).changed() {
                            if selected {
                                if !self.export_config.rules.contains(rule) {
                                    self.export_config.rules.push(rule.clone());
                                }
                            } else {
                                self.export_config.rules.retain(|r| r != rule);
                            }
                        }
                    }
                });
                ui.add_space(6.0);
                ui.label(
                    RichText::new("黑名单（跳过）：Quark Programmer Art / EuphoriaPatches / PCL2 Skin / 临时文件")
                        .size(11.0)
                        .color(p.text_faint),
                );
                ui.label(
                    RichText::new("注意：二次分发 Mod 时请遵守各自的许可证。")
                        .size(11.0)
                        .color(p.warning),
                );
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if widgets::primary_button(ui, p, "导出").clicked() {
                        self.run_export();
                    }
                    if widgets::ghost_button(ui, p, "保存配置").clicked() {
                        if let Some(inst) = self.current_instance() {
                            let _ = self
                                .export_config
                                .save(&bcl_core::export::config_path(&inst.dir));
                            self.hint_success("已保存导出配置");
                        }
                    }
                    if widgets::ghost_button(ui, p, "关闭").clicked() {
                        self.export_open = false;
                    }
                });
            });
        if !open {
            self.export_open = false;
        }
    }

    /// G6：执行一个主页事件（PCL CustomEvent 的 BCL 子集）。
    pub fn run_home_event(&mut self, ev: bcl_core::homepage::HomeEvent) {
        use bcl_core::homepage::HomeEvent as E;
        match ev {
            E::OpenUrl(url) => {
                let _ = bcl_core::util::open_url(&url);
            }
            E::OpenPath(path) => {
                let _ = bcl_core::util::open_folder(std::path::Path::new(&path));
            }
            E::Copy(text) => {
                bcl_core::util::copy_to_clipboard(&text);
                self.hint("已复制");
            }
            E::SwitchPage(page) => {
                self.page = match page.as_str() {
                    "launch" => Page::Launch,
                    "instance" | "version" => Page::Instance,
                    "download" => Page::Download,
                    "link" | "server" => Page::Link,
                    "setup" => Page::Setup,
                    "other" => Page::Other,
                    _ => Page::Dashboard,
                };
            }
            E::LaunchGame { version } => {
                if let Some(id) = version {
                    if let Some(idx) = self.instances.iter().position(|i| i.id == id) {
                        self.selected = idx;
                    }
                }
                self.launch_game();
            }
            E::Refresh => {
                self.home_page =
                    bcl_core::homepage::HomePage::load_local(&bcl_core::paths::PATHS.appdata);
                self.hint("主页已刷新");
            }
            E::Hint(text) => self.hint(text),
            E::Help => {
                self.page = Page::Other;
                self.other_tab = OtherTab::Help;
                self.help_entries =
                    bcl_core::help::all_entries(&bcl_core::paths::PATHS.appdata, true);
            }
            E::CheckModUpdates => {
                self.page = Page::Instance;
                self.instance_tab = InstanceTab::Mods;
                self.refresh_mods();
                self.check_mod_updates();
            }
            E::PingServers => self.ping_servers(),
            E::ImportModpack(path) => {
                self.import_modpack(std::path::PathBuf::from(path));
            }
            E::SetSetting { key, value } => {
                self.settings.set(&key, value);
                let _ = self.settings.save();
                self.hint(format!("已修改设置 {key}"));
            }
        }
    }

    /// 打开一个通用文本弹窗。
    pub fn show_message(&mut self, title: impl Into<String>, body: impl Into<String>) {
        self.dialog = Some(GenericDialog {
            title: title.into(),
            body: body.into(),
            kind: widgets::DialogKind::Text,
            buttons: vec![widgets::DialogButton::new("确定").primary()],
            warn: false,
            open: true,
            action: DialogAction::Info,
        });
    }

    /// 打开删除版本确认弹窗。
    pub fn confirm_delete_instance(&mut self, id: String) {
        if self.instance_locked(&id) {
            self.hint_error(format!("版本 {id} 正在被修改，请稍后再删除！"));
            return;
        }
        self.dialog = Some(GenericDialog {
            title: "删除版本".into(),
            body: format!(
                "确定要永久删除「{id}」吗？\n该操作不可撤销，版本目录里的存档、Mod 与配置都会一起删除。"
            ),
            kind: widgets::DialogKind::Text,
            buttons: vec![
                widgets::DialogButton::new("删除").danger(),
                widgets::DialogButton::new("取消"),
            ],
            warn: true,
            open: true,
            action: DialogAction::DeleteInstance(id),
        });
    }

    /// 绘制并处理通用弹窗。
    fn generic_dialog(&mut self, ctx: &egui::Context, p: Palette) {
        // 把弹窗整体取出来，避免在处理动作时同时持有 self 的可变借用
        let Some(mut d) = self.dialog.take() else {
            return;
        };
        let clicked = widgets::msg_box(
            ctx,
            p,
            &d.title,
            &d.body,
            &mut d.kind,
            &d.buttons,
            d.warn,
            &mut d.open,
        );
        let mut remove = false;
        if let Some(idx) = clicked {
            match d.action.clone() {
                DialogAction::None | DialogAction::Info => {}
                DialogAction::DeleteInstance(id) if idx == 0 => {
                    // 弹窗停留期间可能又开始了任务，执行前再查一次
                    if self.instance_locked(&id) {
                        self.hint_error(format!("版本 {id} 正在被修改，请稍后再删除！"));
                    } else {
                        let path = bcl_core::paths::PATHS.version_dir(&id);
                        match std::fs::remove_dir_all(&path) {
                            Ok(()) => {
                                self.hint(format!("已删除 {id}"));
                                self.refresh_instances();
                            }
                            Err(e) => self.hint_error(format!("删除失败：{e}")),
                        }
                    }
                }
                DialogAction::DeleteInstance(_) => {}
            }
            remove = true;
        }
        if !d.open {
            remove = true;
        }
        if remove {
            self.dialog = None;
        } else {
            self.dialog = Some(d);
        }
    }

    /// 崩溃分析窗口。
    fn crash_window(&mut self, ctx: &egui::Context, p: Palette) {
        if !self.show_crash {
            return;
        }
        let Some(report) = self.crash_report.clone() else {
            self.show_crash = false;
            return;
        };

        let mut open = true;
        egui::Window::new("崩溃分析")
            .open(&mut open)
            .title_bar(false)
            .frame(widgets::dialog_frame(p))
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_width(560.0);
                ui.horizontal(|ui| {
                    let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                    ui.painter().circle_filled(
                        dot.center(),
                        5.0,
                        if report.is_crash { p.danger } else { p.success },
                    );
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(if report.is_crash {
                            "崩溃分析 · 检测到崩溃"
                        } else {
                            "崩溃分析 · 未发现崩溃"
                        })
                        .size(16.0)
                        .strong()
                        .color(p.text),
                    );
                });
                ui.add_space(10.0);

                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let text = report.to_text();
                        for line in text.lines() {
                            let color = if line.starts_with("   建议") {
                                p.primary
                            } else if line.starts_with("   >") {
                                p.text_faint
                            } else {
                                p.text
                            };
                            ui.label(RichText::new(line).size(12.5).color(color));
                        }
                    });

                ui.add_space(10.0);
                let java_problem = report
                    .primary()
                    .map(|f| f.kind == bcl_core::crash::CrashKind::JavaVersion)
                    .unwrap_or(false);
                ui.horizontal(|ui| {
                    // 日志已经说明要 Java 几：直接给一键安装，不用让用户自己找
                    if let Some(major) = report.java_needed {
                        let installed = self.java_list.iter().any(|j| j.major == major);
                        if !installed
                            && widgets::primary_button(ui, p, &format!("安装 Java {major}"))
                                .clicked()
                        {
                            self.auto_install_java(major);
                            self.show_crash = false;
                        }
                    }
                    if java_problem && widgets::primary_button(ui, p, "去设置换 Java").clicked()
                    {
                        self.page = Page::Setup;
                        self.setup_tab = SetupTab::Launch;
                        self.show_crash = false;
                    }
                    if widgets::ghost_button(ui, p, "复制报告").clicked() {
                        bcl_core::util::copy_to_clipboard(&report.to_text());
                        self.hint_success("报告已复制到剪贴板");
                    }
                    if widgets::ghost_button(ui, p, "保存到文件").clicked() {
                        let path = bcl_core::paths::PATHS.logs.join(format!(
                            "crash-{}.txt",
                            chrono::Local::now().format("%Y%m%d-%H%M%S")
                        ));
                        // 分享给别人前先脱敏（令牌 / 用户名）
                        let token = self.auth.access_token.clone();
                        let uuid = self.auth.uuid.clone();
                        match report.save_filtered(&path, Some(&token), Some(&uuid)) {
                            Ok(()) => self.hint_success(format!("已保存：{}", path.display())),
                            Err(e) => self.hint_error(format!("保存失败：{e}")),
                        }
                    }
                    if widgets::ghost_button(ui, p, "导出 zip 报告").clicked() {
                        let path = bcl_core::paths::PATHS.logs.join(format!(
                            "crash-report-{}.zip",
                            chrono::Local::now().format("%Y%m%d-%H%M%S")
                        ));
                        let inst_dir = self
                            .running_instance
                            .as_ref()
                            .and_then(|id| self.instances.iter().find(|i| &i.id == id))
                            .map(|i| i.dir.clone())
                            .or_else(|| self.current_instance().map(|i| i.dir.clone()));
                        let token = self.auth.access_token.clone();
                        let uuid = self.auth.uuid.clone();
                        match report.save_zip_filtered(
                            &path,
                            inst_dir.as_deref(),
                            &self.log,
                            Some(&token),
                            Some(&uuid),
                        ) {
                            Ok(()) => self.hint_success(format!("已导出：{}", path.display())),
                            Err(e) => self.hint_error(format!("导出失败：{e}")),
                        }
                    }
                    if widgets::ghost_button(ui, p, "关闭").clicked() {
                        self.show_crash = false;
                    }
                });
            });
        if !open {
            self.show_crash = false;
        }
    }

    fn draw_hints(&mut self, ctx: &egui::Context, p: Palette, sheet_h: f32) {
        let now = ctx.input(|i| i.time);
        // 初始化时间戳
        for h in &mut self.hints {
            if h.born == 0.0 {
                h.born = now;
            }
        }
        // 超过 3.5 秒的移除
        self.hints.retain(|h| now - h.born < 3.5);

        if self.hints.is_empty() {
            return;
        }

        egui::Area::new(egui::Id::unique("hints"))
            .anchor(
                egui::Align2::RIGHT_BOTTOM,
                egui::vec2(-24.0, -14.0 - sheet_h),
            )
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                for hint in &self.hints {
                    let color = hint.color(p);
                    egui::Frame::NONE
                        .fill(p.card)
                        .corner_radius(theme::RADIUS_ITEM)
                        .stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.4)))
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (r, _) =
                                    ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                                ui.painter().circle_filled(r.center(), 3.5, color);
                                ui.add_space(2.0);
                                ui.label(RichText::new(&hint.text).size(12.5).color(p.text));
                            });
                        });
                    ui.add_space(4.0);
                }
            });
        ctx.request_repaint_after(std::time::Duration::from_millis(120));
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_background();

        // PCL LaunchArgumentVisible：延迟到有 Context 的这一帧再发 viewport 命令
        let ctx = ui.ctx().clone();
        self.last_ctx = Some(ctx.clone());
        // G11：F12 临时恢复被隐藏的功能（PCL 同款）
        if ctx.input(|i| i.key_pressed(egui::Key::F12)) {
            self.temp_show_hidden = !self.temp_show_hidden;
            self.hint(if self.temp_show_hidden {
                "已临时显示隐藏功能（再按 F12 恢复）"
            } else {
                "已恢复功能隐藏设置"
            });
        }
        // G11：F11 临时显示被隐藏的版本（PCL 同款）
        if ctx.input(|i| i.key_pressed(egui::Key::F11)) {
            self.temp_show_hidden_versions = !self.temp_show_hidden_versions;
            self.hint(if self.temp_show_hidden_versions {
                "已临时显示隐藏版本（再按 F11 恢复）"
            } else {
                "已恢复版本隐藏设置"
            });
        }
        if self.pending_minimize {
            self.pending_minimize = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        if self.pending_hide {
            self.pending_hide = false;
            self.launcher_hidden_by_game = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        if self.pending_restore {
            self.pending_restore = false;
            if self.launcher_hidden_by_game {
                self.launcher_hidden_by_game = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            }
        }
        if self.pending_close {
            self.pending_close = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        let p = theme::palette(self.dark);

        // 每帧采样一次下载速度，供仪表盘与底部面板共用
        self.speed
            .sample(bcl_core::stats::DOWNLOAD.bytes(), bcl_core::util::now_ms());
        // 曲目播完自动切下一首
        self.music.tick();
        // 联机会话状态刷新
        self.link_tick();

        {
            let ctx = ui.ctx().clone();
            self.handle_dropped_files(&ctx);

            // 头像解码（需要 Context 才能建贴图）
            if let Some(bytes) = self.skin_pending.take() {
                match image::load_from_memory(&bytes) {
                    Ok(img) => {
                        let rgba = img.to_rgba8();
                        let size = [rgba.width() as usize, rgba.height() as usize];
                        let pixels = rgba.into_raw();
                        let color_image = egui::ColorImage::from_rgba_unmultiplied(size, &pixels);
                        self.skin_texture = Some(ctx.load_texture(
                            "player-skin",
                            color_image,
                            egui::TextureOptions::NEAREST,
                        ));
                    }
                    Err(e) => log::warn!("头像解码失败：{e}"),
                }
            }
            // 皮肤原图解码
            if let Some(bytes) = self.skin_body_pending.take() {
                match image::load_from_memory(&bytes) {
                    Ok(img) => {
                        let rgba = img.to_rgba8();
                        let size = [rgba.width() as usize, rgba.height() as usize];
                        let pixels = rgba.into_raw();
                        let color_image = egui::ColorImage::from_rgba_unmultiplied(size, &pixels);
                        self.skin_body_texture = Some(ctx.load_texture(
                            "player-skin-body",
                            color_image,
                            egui::TextureOptions::NEAREST,
                        ));
                    }
                    Err(e) => log::warn!("皮肤解码失败：{e}"),
                }
            }
            if let Some(bytes) = self.background_pending.take() {
                match image::load_from_memory(&bytes) {
                    Ok(img) => {
                        let rgba = img.to_rgba8();
                        let size = [rgba.width() as usize, rgba.height() as usize];
                        let pixels = rgba.into_raw();
                        let color_image = egui::ColorImage::from_rgba_unmultiplied(size, &pixels);
                        self.background_texture = Some(ctx.load_texture(
                            "background",
                            color_image,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                    Err(e) => log::warn!("背景图解码失败：{e}"),
                }
            }
        }

        // 面板必须先加，CentralPanel 才能拿到剩余空间
        self.top_bar(ui, p);
        self.nav_rail(ui, p);

        // G3：彩色渐变背景开关（关闭时用纯灰白底，对齐 PCL UiBackgroundColorful）
        let bg = if self.settings.get_bool("UiBackgroundColorful") {
            p.bg
        } else {
            egui::Color32::from_gray(if self.dark { 24 } else { 245 })
        };
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(bg).inner_margin(egui::Margin {
                left: 10,
                right: 18,
                top: 4,
                bottom: 10,
            }))
            .show(ui, |ui| {
                // G3：背景图（半透明叠加，不遮挡正文）
                if let Some(tex) = &self.background_texture {
                    let rect = ui.max_rect();
                    let opacity =
                        self.settings.get_i64("UiBackgroundOpacity").clamp(0, 1000) as f32 / 1000.0;
                    let tint = egui::Color32::from_white_alpha((opacity * 90.0) as u8);
                    ui.painter().image(
                        tex.id(),
                        rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        tint,
                    );
                }
                ui.add_space(2.0);
                ui.scope_builder(
                    egui::UiBuilder::new().layout(Layout::top_down(Align::Min)),
                    |ui| match self.page {
                        Page::Dashboard => pages::dashboard::show(self, ui, p),
                        Page::Launch => pages::launch::show(self, ui, p),
                        Page::Instance => pages::instance::show(self, ui, p),
                        Page::Download => pages::download::show(self, ui, p),
                        Page::Link => pages::link::show(self, ui, p),
                        Page::Setup => pages::setup::show(self, ui, p),
                        Page::Other => pages::other::show(self, ui, p),
                    },
                );
                if self.sheet_height > 4.0 {
                    ui.add_space(self.sheet_height);
                }
            });

        let ctx = ui.ctx().clone();
        self.sheet(ui, p);
        if self.palette_open {
            let screen = ctx.content_rect();
            self.palette_overlay(&ctx, p, screen);
        } else if self.palette_query.trim().is_empty() {
            self.palette_open = false;
        }
        self.crash_window(&ctx, p);
        self.launch_error_window(&ctx, p);
        self.ms_login_window(&ctx, p);
        self.export_window(&ctx, p);
        self.generic_dialog(&ctx, p);
        let sheet_h = if self.sheet_height > 4.0 {
            self.sheet_height + 12.0
        } else {
            0.0
        };
        self.draw_hints(&ctx, p, sheet_h);

        if self.task.is_some() || self.game.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        }

        // 截图模式
        if let Some(path) = self.screenshot_path.clone() {
            self.frame_count += 1;
            if self.frame_count == self.screenshot_delay {
                let target = path.clone();
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
                    egui::ScreenshotCallback::new(move |image| {
                        save_png(&target, &image);
                    }),
                ));
                ctx.request_repaint();
            } else if self.frame_count == self.screenshot_delay + 14 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // H5：退出时记住窗口尺寸与最大化状态（PCL `FormMain` 关闭时写 Window*）
        if let Some(ctx) = &self.last_ctx {
            let size = ctx.content_rect().size();
            self.settings.set("WindowWidth", size.x.round() as i64);
            self.settings.set("WindowHeight", size.y.round() as i64);
            self.settings.set(
                "UiWindowMaximized",
                ctx.input(|i| i.viewport().maximized.unwrap_or(false)),
            );
        }
        let _ = self.settings.save();
    }
}

impl App {
    /// 当前启动器窗口的物理尺寸（档 2 用）。
    fn launcher_size(&self) -> (i64, i64) {
        if let Some(ctx) = &self.last_ctx {
            let size = ctx.content_rect().size();
            return (size.x.round() as i64, size.y.round() as i64);
        }
        (
            self.settings.get_i64("WindowWidth"),
            self.settings.get_i64("WindowHeight"),
        )
    }
}

/// 游戏退出是否算崩溃（PCL ModWatcher.vb:168-176）。
///
/// 两条规则：①窗口从未出现 → 一定是崩溃（哪怕退出码 0）；
/// ②窗口出现过但退出码非 0 → 崩溃；否则正常关闭。
pub(crate) fn game_exit_is_crash(success: bool, window_appeared: bool) -> bool {
    !window_appeared || !success
}

/// 用户主动点「结束游戏」时，SIGKILL 造成的非 0 退出码不算崩溃。
pub(crate) fn should_analyze_crash(
    user_stopped: bool,
    success: bool,
    window_appeared: bool,
) -> bool {
    !user_stopped && game_exit_is_crash(success, window_appeared)
}

/// PCL `VersionServerLogin` 五档的登录方式校验。
///
/// 档 3/4 是「服务器要求统一通行证 / Authlib-Injector 认证」，
/// 不是限制为某种 user_type。第三方登录成功后 BCL 的 user_type 是
/// `mojang` 且 `third_jvm_args` 非空，之前写成 `!= "mojang"` 是反的，
/// 会错误拦截几乎所有用户。
pub(crate) fn login_mode_mismatch(mode: i64, user_type: &str, has_third_auth: bool) -> bool {
    let is_msa = user_type == "msa";
    let is_offline = user_type == "legacy";
    match mode {
        1 => !is_msa,                                        // 仅正版（微软）
        2 => !is_offline,                                    // 仅离线
        3 | 4 => !(user_type == "mojang" && has_third_auth), // 统一通行证 / Authlib
        _ => false,
    }
}

/// PCL `LaunchArgumentWindowType` 档 2：与启动器窗口尺寸一致，
/// 高度再减去标题栏（PCL ModLaunch.vb:1546-1556 用 29.5px @96DPI）。
pub(crate) fn window_size_for_mode(mode: i64, custom_w: i64, launcher_w: i64) -> u32 {
    let w = match mode {
        2 => launcher_w.max(320),
        3 => custom_w.max(100),
        _ => 854,
    };
    (w.max(320) as u32).min(7680)
}

pub(crate) fn window_size_for_mode_height(mode: i64, custom_h: i64, launcher_h: i64) -> u32 {
    let h = match mode {
        2 => launcher_h.saturating_sub(30).max(240),
        3 => custom_h.max(100),
        _ => 480,
    };
    (h.max(240) as u32).min(4320)
}

/// 启动后启动器可见性动作（PCL `LaunchArgumentVisible`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VisibilityAction {
    Close,
    Hide,
    Minimize,
    None,
    /// 游戏退出后恢复窗口
    Restore,
}

/// 启动时的分档动作（PCL ModLaunch.vb:2196-2212）。
pub(crate) fn visibility_action(mode: i64) -> VisibilityAction {
    match mode {
        0 => VisibilityAction::Close,
        2 | 3 => VisibilityAction::Hide,
        4 => VisibilityAction::Minimize,
        _ => VisibilityAction::None,
    }
}

/// 游戏退出时，哪些档位需要把隐藏的窗口恢复回来
/// （PCL ModWatcher.vb:43-52：档 2/3 恢复）。
pub(crate) fn exit_visibility_action(mode: i64) -> VisibilityAction {
    match mode {
        2 | 3 => VisibilityAction::Restore,
        _ => VisibilityAction::None,
    }
}

// ---------------------------------------------------------------------------
// 小部件
// ---------------------------------------------------------------------------

enum WindowButton {
    Minimize,
    Maximize,
    Close,
}

fn window_button(ui: &mut egui::Ui, p: Palette, kind: WindowButton) -> bool {
    let size = Vec2::splat(22.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hover = resp.hovered();

    let bg = if hover {
        match kind {
            WindowButton::Close => p.danger,
            _ => p.card_hover,
        }
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, theme::RADIUS_SMALL, bg);
    }

    let color = if hover && matches!(kind, WindowButton::Close) {
        Color32::WHITE
    } else {
        p.text_dim
    };
    let stroke = egui::Stroke::new(1.3, color);
    let c = rect.center();
    let s = 4.5;

    match kind {
        WindowButton::Minimize => {
            ui.painter().line_segment(
                [
                    egui::pos2(c.x - s, c.y + 3.0),
                    egui::pos2(c.x + s, c.y + 3.0),
                ],
                stroke,
            );
        }
        WindowButton::Maximize => {
            ui.painter().rect_stroke(
                egui::Rect::from_center_size(c, Vec2::splat(s * 1.8)),
                egui::CornerRadius::same(1),
                stroke,
                egui::StrokeKind::Middle,
            );
        }
        WindowButton::Close => {
            ui.painter().line_segment(
                [egui::pos2(c.x - s, c.y - s), egui::pos2(c.x + s, c.y + s)],
                stroke,
            );
            ui.painter().line_segment(
                [egui::pos2(c.x + s, c.y - s), egui::pos2(c.x - s, c.y + s)],
                stroke,
            );
        }
    }

    resp.clicked()
}

/// 按空格拆分参数（支持引号）。
pub fn split_args(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut in_quote = false;
    for ch in text.chars() {
        match ch {
            '"' => in_quote = !in_quote,
            c if c.is_whitespace() && !in_quote => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// 把 egui 的截图写成 PNG（仅在 BCL_SCREENSHOT 模式下使用）。
fn save_png(path: &str, image: &egui::ColorImage) {
    let [w, h] = image.size;
    let mut buffer = Vec::with_capacity(w * h * 4);
    for pixel in &image.pixels {
        buffer.extend_from_slice(&[pixel.r(), pixel.g(), pixel.b(), pixel.a()]);
    }
    match image::RgbaImage::from_raw(w as u32, h as u32, buffer) {
        Some(img) => match img.save(path) {
            Ok(()) => log::info!("截图已保存：{path}"),
            Err(e) => log::error!("保存截图失败：{e}"),
        },
        None => log::error!("构造图像失败"),
    }
}

/// 把一条更新转成下载任务。
fn modules_download_file(
    target: &std::path::Path,
    update: &modrinth::ModUpdate,
) -> bcl_core::download::FileTask {
    bcl_core::download::FileTask::new(target.to_path_buf(), vec![update.url.clone()])
        .with_size(update.size)
        .with_sha1(update.new_sha1.clone())
}

/// 把游戏语言写进 `options.txt`（PCL `ToolHelpChinese` 的等价物）。
///
/// PCL 会按 MC 版本决定 `zh_CN`（1.10 及更早）还是 `zh_cn`（1.11+），
/// 并且只在没有 `saves` 目录时改（避免覆盖玩家/整合包的既有设置）。
fn apply_game_language(inst: &Instance, settings: &Settings) {
    let dir = &inst.dir;
    if dir.join("saves").exists() {
        return; // 已有存档，尊重玩家自己的语言设置
    }
    let path = dir.join("options.txt");
    let major = inst
        .mc_version
        .trim_start_matches("1.")
        .split('.')
        .next()
        .and_then(|s| s.parse::<i32>().ok())
        .unwrap_or(21);
    let lang = if major <= 10 { "zh_CN" } else { "zh_cn" };
    let _ = settings; // 保留参数供后续扩展（例如读取语言偏好）

    let mut out = String::new();
    let mut found = false;
    if let Ok(text) = std::fs::read_to_string(&path) {
        for line in text.lines() {
            if let Some(key) = line.split(':').next() {
                if key.trim() == "lang" {
                    out.push_str(&format!("lang:{lang}\n"));
                    found = true;
                    continue;
                }
            }
            out.push_str(line);
            out.push('\n');
        }
    }
    if !found {
        out.push_str(&format!("lang:{lang}\n"));
    }
    let _ = bcl_core::util::write_atomic(&path, out);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_filter_partitions_manifest_types() {
        assert!(VersionFilter::Release.matches("1.21.4", "release"));
        assert!(!VersionFilter::Release.matches("24w45a", "snapshot"));
        assert!(VersionFilter::Snapshot.matches("24w45a", "snapshot"));
        assert!(VersionFilter::Snapshot.matches("1.21.4-rc1", "release_candidate"));
        assert!(VersionFilter::Old.matches("b1.7.3", "old_beta"));
        assert!(VersionFilter::Old.matches("rd-132211", "old_alpha"));
        assert!(!VersionFilter::Old.matches("1.21.4", "release"));
        assert!(VersionFilter::All.matches("anything", "anything"));
    }

    #[test]
    fn april_fools_versions_are_visible() {
        assert!(VersionFilter::Snapshot.matches("20w14infinite", "snapshot"));
        assert!(VersionFilter::Old.matches("20w14infinite", "snapshot"));
    }

    #[test]
    fn visibility_modes_match_pcl() {
        use super::{exit_visibility_action, visibility_action, VisibilityAction};
        // 启动后：0 关闭 / 2,3 隐藏 / 4 最小化 / 5 不变
        assert_eq!(visibility_action(0), VisibilityAction::Close);
        assert_eq!(visibility_action(2), VisibilityAction::Hide);
        assert_eq!(visibility_action(3), VisibilityAction::Hide);
        assert_eq!(visibility_action(4), VisibilityAction::Minimize);
        assert_eq!(visibility_action(5), VisibilityAction::None);
        assert_eq!(visibility_action(99), VisibilityAction::None);
        // 退出后：2/3 恢复窗口；档 0 启动时已关，不再二次处理
        assert_eq!(exit_visibility_action(0), VisibilityAction::None);
        assert_eq!(exit_visibility_action(2), VisibilityAction::Restore);
        assert_eq!(exit_visibility_action(3), VisibilityAction::Restore);
        assert_eq!(exit_visibility_action(4), VisibilityAction::None);
    }

    #[test]
    fn window_mode_sizes_match_pcl() {
        use super::{window_size_for_mode, window_size_for_mode_height};
        // 档 1/5：默认 854x480
        assert_eq!(window_size_for_mode(1, 1920, 1280), 854);
        assert_eq!(window_size_for_mode_height(1, 1080, 800), 480);
        // 档 2：与启动器一致，高度减标题栏
        assert_eq!(window_size_for_mode(2, 1920, 1280), 1280);
        assert_eq!(window_size_for_mode_height(2, 1080, 800), 770);
        // 档 3：自定义
        assert_eq!(window_size_for_mode(3, 1920, 1280), 1920);
        assert_eq!(window_size_for_mode_height(3, 1080, 800), 1080);
        // 档 0/4：兜底默认，且过小值被夹住
        assert_eq!(window_size_for_mode(0, 100, 100), 854);
        assert_eq!(window_size_for_mode_height(4, 100, 100), 480);
        assert_eq!(window_size_for_mode_height(2, 100, 100), 240);
    }

    #[test]
    fn login_mode_matching_rules() {
        use super::login_mode_mismatch;
        // 档 0：不限制
        assert!(!login_mode_mismatch(0, "legacy", false));
        // 档 1：仅微软正版
        assert!(!login_mode_mismatch(1, "msa", false));
        assert!(login_mode_mismatch(1, "legacy", false));
        assert!(login_mode_mismatch(1, "mojang", true));
        // 档 2：仅离线
        assert!(!login_mode_mismatch(2, "legacy", false));
        assert!(login_mode_mismatch(2, "msa", false));
        // 档 3/4：第三方认证（mojang + javaagent），旧实现写反了
        assert!(!login_mode_mismatch(3, "mojang", true));
        assert!(!login_mode_mismatch(4, "mojang", true));
        assert!(login_mode_mismatch(3, "mojang", false));
        assert!(login_mode_mismatch(4, "legacy", false));
        assert!(login_mode_mismatch(3, "msa", false));
    }

    #[test]
    fn game_exit_crash_rules_match_pcl() {
        use super::game_exit_is_crash;
        // 窗口出现过 + 退出成功 → 正常
        assert!(!game_exit_is_crash(true, true));
        // 窗口出现过 + 非 0 退出码 → 崩溃
        assert!(game_exit_is_crash(false, true));
        // 窗口从未出现 → 即使退出码 0 也算崩溃（缺库/Java 不对）
        assert!(game_exit_is_crash(true, false));
        assert!(game_exit_is_crash(false, false));
    }

    #[test]
    fn exit_visibility_action_is_wired_to_restore() {
        use super::{exit_visibility_action, VisibilityAction};
        // 防止再次出现「函数返回 Restore、调用处却匹配 Hide」的脱节
        for mode in [2i64, 3] {
            assert_eq!(
                exit_visibility_action(mode),
                VisibilityAction::Restore,
                "档 {mode} 应触发窗口恢复"
            );
        }
        assert_eq!(exit_visibility_action(0), VisibilityAction::None);
        assert_eq!(exit_visibility_action(4), VisibilityAction::None);
        assert_eq!(exit_visibility_action(5), VisibilityAction::None);
    }

    #[test]
    fn user_initiated_stop_never_triggers_crash_analysis() {
        use super::should_analyze_crash;
        // 主动结束（SIGKILL，退出码非 0，窗口已出现）不该分析崩溃
        assert!(!should_analyze_crash(true, false, true));
        // 主动结束但窗口没出现，也不该分析
        assert!(!should_analyze_crash(true, true, false));
        // 正常退出不分析
        assert!(!should_analyze_crash(false, true, true));
        // 真崩溃要分析
        assert!(should_analyze_crash(false, false, true));
        assert!(should_analyze_crash(false, true, false));
    }

    #[test]
    fn done_title_must_match_task_title_exactly() {
        use super::should_clear_task;
        // 之前三处 Done 标题与 begin_task 标题不一致，
        // 进度条会永久卡住。这里固定"必须完全相等"的语义。
        assert!(should_clear_task("导入 我的包", "导入 我的包"));
        assert!(should_clear_task("", "任意"));
        assert!(!should_clear_task("导入 我的包", "导入整合包"));
        assert!(!should_clear_task("安装 Fabric 0.20.1", "安装 Fabric"));
    }
}

#[cfg(test)]
mod task_tests {
    use super::should_clear_task;

    #[test]
    fn done_only_clears_its_own_task() {
        // 标题一致 → 清掉
        assert!(should_clear_task("安装 Mod", "安装 Mod"));
        // 旧任务迟到的完成消息 → 不清（不能把新任务的面板关掉）
        assert!(!should_clear_task("安装 Mod", "下载游戏"));
        // 没记录标题时保持宽松
        assert!(should_clear_task("", "任意"));
    }
}
