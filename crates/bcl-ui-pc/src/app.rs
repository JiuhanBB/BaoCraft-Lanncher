//! 主程序外壳 —— 对应 PCL 的 `FormMain` + `PageType` / `PageStack`。
//!
//! 布局与 PCL 一致：顶部自绘标题栏、左侧导航、右侧内容区、左下角浮动提示。
//! 后台任务通过 `tokio` 跑，结果经 `mpsc` 回到 UI 线程。

use crate::pages;
use crate::theme::{self, Palette};
use crate::widgets;
use bcl_kernel::auth::{self, AuthInfo};
use bcl_kernel::config::Settings;
use bcl_kernel::download::DownloadOptions;
use bcl_kernel::http::HttpClient;
use bcl_kernel::install::Installer;
use bcl_kernel::instance::Instance;
use bcl_kernel::instance::LoaderKind;
use bcl_kernel::java::JavaInstall;
use bcl_kernel::launch::{self, GameProcess, LaunchParams};
use bcl_kernel::loader::{LoadState, Task};
use bcl_kernel::loaders::{self, LoaderVersion};
use bcl_kernel::meta::VersionManifest;
use bcl_kernel::modrinth;
use bcl_kernel::mods::ModInfo;
use bcl_kernel::paths::PATHS;
use bcl_kernel::server::{ServerEntry, ServerStatus};
use egui::{Align, Color32, Layout, Pos2, Rect, RichText, Sense, TextureHandle, Vec2};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// 窗口圆角半径（自绘，不依赖系统窗口装饰）。
/// 与顶栏 / 侧栏 / 底部面板共用同一曲率。
const WINDOW_CORNER: f32 = theme::SQUIRCLE_WINDOW;

/// 顶层页面。对应 PCL 的 `FormMain.PageType`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Dashboard,
    Launch,
    Instance,
    Download,
    /// 下载任务进度（PCL 的下载安装页）
    Task,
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
            Page::Task => "任务",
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
            Page::Task => theme::Icon::Tasks,
            Page::Link => theme::Icon::Link,
            Page::Setup => theme::Icon::Sliders,
            Page::Other => theme::Icon::Info,
        }
    }

    pub const ALL: [Page; 8] = [
        Page::Dashboard,
        Page::Launch,
        Page::Instance,
        Page::Download,
        Page::Task,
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

/// 下载页的页签（旧版扁平结构，保留以兼容尚未迁移的调用点）。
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

/// 下载页左侧二级导航（新流程）。
///
/// PCL 风格：把「安装游戏」与五类社区资源并列为一级入口，
/// 右侧内容区根据 InstallStep / 资源类别切换。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadSection {
    /// 安装原版 / 加载器（分两步：选版本 → 配置组件）。
    Install,
    /// 社区资源，按类别细分（Mod / 整合包 / 数据包 / 资源包 / 光影）。
    Resources(bcl_kernel::resources::ResourceKind),
}

/// 安装流程的当前步骤。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallStep {
    /// 第一步：筛选并点击游戏版本（点击只进入下一步，不开始下载）。
    VersionList,
    /// 第二步：编辑实例名、挑选加载器版本、确认开始安装。
    ComponentConfig,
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
    ResourceSearch(Vec<bcl_kernel::resources::ResourceHit>),
    /// 资源详情的版本文件列表
    ResourceVersions(String, Vec<bcl_kernel::modrinth::Version>),
    /// 自动下载的 Java 运行时已装好
    JavaInstalled(Box<JavaInstall>),
    /// 微软设备码
    MsDevice(Box<bcl_kernel::auth::DeviceCodeInfo>),
    /// 微软登录完成（身份信息 + refresh token）
    MsAuth(Box<AuthInfo>, String),
    /// 静默刷新微软令牌的结果
    MsRefreshed(Box<AuthInfo>, String),
    /// 静默刷新失败（退回离线，需要重新登录）
    MsRefreshFailed(String),
    /// 社区资源图标下载完成（URL, 原始字节）；失败时不发消息，直接回退到字母块
    ResourceIcon(String, Vec<u8>),
    /// 第三方登录结果
    ThirdLogin(Box<bcl_kernel::yggdrasil::LoginResult>, Vec<String>),
    /// 第三方登录失败
    ThirdLoginFailed(String),
    /// 微软登录失败
    MsFailed(String),
    /// 头像 PNG
    Skin(Vec<u8>),
    /// 皮肤原图 PNG（E7）
    SkinBody(Vec<u8>),
    /// Mod 更新检查结果
    ModUpdates(Vec<modrinth::ModUpdate>),
    /// 一台服务器的状态
    ServerState(String, Option<Box<ServerStatus>>),
    /// 某个操作完成（成功/失败）
    Done {
        title: String,
        result: Result<String, String>,
    },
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

/// 社区资源图标缓存最多保留多少个（`VecDeque` 里最旧的先淘汰）。
/// 搜索一次最多 30 条，128 个足够覆盖几页历史结果，同时把纹理内存压在 MB 级。
const RESOURCE_ICON_CACHE_CAP: usize = 128;

/// 一条已解码的资源图标纹理，按 URL 缓存。
struct CachedResourceIcon {
    url: String,
    texture: TextureHandle,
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

/// 队列里的一项下载 / 安装任务。
///
/// 同一时刻只跑队首那一项，其余保持 [`bcl_kernel::loader::LoadState::Waiting`]，
/// 和 PCL 下载页的行为一致。
pub struct QueuedTask {
    pub title: String,
    pub task: Task,
    /// 启动入口。保留下来供「重试」再调一次，所以是 `Fn` 而不是 `FnOnce`。
    start: Arc<dyn Fn(Task) + Send + Sync>,
    /// 是否已经启动过（在跑或已结束）；重试时会重新置回 `false`。
    started: bool,
    /// 结束结果，供「任务」页展示；`None` 表示还没结束
    pub result: Option<Result<String, String>>,
}

impl QueuedTask {
    /// 是否还在排队 / 进行中。
    pub fn is_active(&self) -> bool {
        self.result.is_none()
    }

    /// 是否在排队（还没开始）。
    pub fn is_queued(&self) -> bool {
        !self.started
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
    pub ms_device: Option<bcl_kernel::auth::DeviceCodeInfo>,
    pub ms_status: String,
    /// 启动后隐藏过启动器（用于游戏退出后恢复）
    launcher_hidden_by_game: bool,
    /// 最近一帧的 Context，用于退出时读窗口尺寸
    last_ctx: Option<egui::Context>,
    /// 自定义标题栏图片
    logo_texture: Option<egui::TextureHandle>,
    /// 下载页复刻 PCL 的版本 / 加载器小图标（按 key 懒加载）。
    download_icons: HashMap<String, TextureHandle>,
    /// 待解码的 Logo.png 字节（存在才加载，缺失时回退到主色 B 方块）
    logo_pending: Option<Vec<u8>>,
    /// 背景图片（G3）
    pub background_texture: Option<egui::TextureHandle>,
    background_pending: Option<Vec<u8>>,
    /// F12 临时显示被隐藏的功能
    temp_show_hidden: bool,
    /// 其他页子标签
    pub other_tab: OtherTab,
    /// 帮助搜索词 / 当前打开的条目
    pub help_query: String,
    pub help_open: Option<bcl_kernel::help::HelpEntry>,
    pub help_entries: Vec<bcl_kernel::help::HelpEntry>,
    /// 通用弹窗（PCL MyMsgBox）
    pub dialog: Option<GenericDialog>,
    /// 背景音乐播放器（G4）
    pub music: bcl_kernel::music::MusicPlayer,
    /// G6：主页预设 id（dashboard = 默认仪表盘）
    pub home_preset: String,
    /// 自定义主页（来自 home.json）
    pub home_page: Option<bcl_kernel::homepage::HomePage>,
    /// 安全确认豁免（PCL HintCustomCommand）
    pub home_confirm_exempt: bool,
    /// 整合包导出配置窗口
    pub export_open: bool,
    pub export_config: bcl_kernel::export::ExportConfig,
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

    // 任务队列（依次执行，对应 PCL 的下载安装任务队列）
    pub tasks: Vec<QueuedTask>,

    // 日志
    pub log: Vec<String>,
    pub game: Option<GameProcess>,
    /// 正在运行的实例 id（用于崩溃分析定位日志）
    pub running_instance: Option<String>,
    /// 游戏是否已真正开始渲染（PCL ModWatcher 的窗口等待）
    pub game_started: bool,
    /// 最近一次崩溃分析结果
    pub crash_report: Option<bcl_kernel::crash::CrashReport>,
    pub show_crash: bool,
    /// 启动前的硬错误（缺 Java、参数构造失败等），用常驻弹窗显示而不是一闪而过的 toast。
    pub launch_error: Option<String>,
    /// 弹窗里需要自动下载的 Java 主版本（None 表示不是缺 Java）。
    pub java_needed: Option<i32>,
    /// Java 重新扫描完成后自动重试启动（刚自动下载完 Java 的用户无需再点一次）
    pending_relaunch_after_java: bool,
    /// BCL_AUTOLAUNCH：等实例和 Java 都就绪后再自动启动（截图 / 自动化用）
    pending_autolaunch: bool,

    // 下载页
    pub download_tab: DownloadTab,
    /// 新流程：左侧二级导航当前选中项。
    pub download_section: DownloadSection,
    /// 新流程：安装向导当前步骤（选版本 / 配置组件）。
    pub install_step: InstallStep,
    /// 新流程：选中的游戏版本 id（第一步点击进入第二步用；尚未安装）。
    pub flow_version: Option<String>,
    /// 新流程：已知已安装的基础版本 id（从「换加载器」入口进入时预填）。
    pub flow_base_instance: Option<String>,
    /// 新流程：用户可编辑的实例名称。
    pub flow_name: String,
    /// 新流程：名称校验错误（Some 时阻止开始安装）。
    pub flow_name_error: Option<String>,
    /// 新流程：选中的加载器种类（None 表示只装原版）。
    pub flow_loader_kind: Option<LoaderKind>,
    /// 新流程：预拉取的加载器版本列表。
    pub flow_loader_versions: Vec<bcl_kernel::loaders::LoaderVersion>,
    /// 新流程：加载器版本列表是否正在请求。
    pub flow_loader_versions_loading: bool,
    /// 新流程：当前列表对应的 (基础版本, 加载器种类)，防止切种类后旧结果覆盖。
    pub flow_loader_versions_for: Option<(String, LoaderKind)>,
    /// 新流程：当前选中的加载器版本。
    pub flow_loader_pick: Option<String>,
    /// 新流程：正在准备中的步骤（用于 UI 显示加载态）。
    pub flow_loading_step: bool,
    /// 新流程：资源详情页滚动位置（保证返回列表后位置不丢）。
    pub resource_scroll_offset: f32,
    pub manifest: Option<VersionManifest>,
    pub manifest_loading: bool,
    pub show_snapshots: bool,
    /// 版本清单筛选（PCL 的正式/快照/预发布/远古/愚人节）
    pub version_filter: VersionFilter,
    pub search: String,

    // 外壳
    /// 顶栏搜索框
    pub palette_query: String,
    /// 搜索下拉是否展开
    pub palette_open: bool,
    /// 下载速度采样器
    pub speed: bcl_kernel::stats::SpeedSampler,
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
    pub resource_kind: bcl_kernel::resources::ResourceKind,
    pub resource_query: String,
    pub resource_results: Vec<bcl_kernel::resources::ResourceHit>,
    pub resource_searching: bool,
    /// 当前打开的资源详情（项目 id + 标题）
    pub resource_detail: Option<(String, String)>,
    /// 详情里的版本文件
    pub resource_versions: Vec<bcl_kernel::modrinth::Version>,
    pub resource_versions_loading: bool,
    /// 已经请求过下载的图标 URL（避免重复搜索时反复下载）
    resource_icon_requested: HashSet<String>,
    /// 等待 UI 线程解码成 egui 纹理的图标字节（URL, 字节）
    resource_icon_pending: Vec<(String, Vec<u8>)>,
    /// 已解码的图标纹理，按 LRU 淘汰（最旧先走）
    resource_icons: VecDeque<CachedResourceIcon>,
    /// 递增计数器，给 egui 纹理起唯一名字
    resource_icon_seq: usize,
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

    // 页面切换动画（淡入 + 轻微上浮）
    page_anim_start: f64,
    last_page: Page,

    /// 原生窗口句柄（仅 Windows 有效），用于裁掉 winit 留下的顶部 1px 边框
    #[cfg_attr(not(windows), allow(dead_code))]
    hwnd: isize,
    /// 焦点状态补偿：已补投的次数 / 上次补投时间
    ///
    /// 窗口创建即前台时 winit 可能错过 `WM_SETFOCUS`，导致 egui 永远认为
    /// 窗口未聚焦、文本插入光标不绘制。这里限次补投，避免消息风暴。
    focus_sync_attempts: u8,
    focus_sync_at: f64,

    /// macOS 边缘缩放状态（winit 在 macOS 上不支持 `drag_resize_window`）
    #[cfg(target_os = "macos")]
    edge_resize: Option<EdgeResize>,
}

/// macOS 手动缩放：记录起手时的窗口外框与实际指针位置。
#[cfg(target_os = "macos")]
struct EdgeResize {
    direction: egui::viewport::ResizeDirection,
    /// 起手时的窗口外框（屏幕逻辑坐标）
    start_outer: Rect,
    /// 起手时的指针（屏幕逻辑坐标）
    start_pointer: Pos2,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        // 圆角与阴影都自绘，先关掉 Windows 给矩形窗口投的系统阴影
        crate::window_effects::disable_system_shadow(cc);
        let hwnd = crate::window_effects::native_handle(cc);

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
            download_icons: HashMap::new(),
            logo_pending: std::fs::read(PATHS.base.join("Logo.png"))
                .ok()
                .or_else(|| std::fs::read(PATHS.appdata.join("Logo.png")).ok()),
            background_texture: None,
            background_pending: None,
            temp_show_hidden: false,
            other_tab: OtherTab::About,
            help_query: String::new(),
            help_open: None,
            help_entries: Vec::new(),
            dialog: None,
            music: bcl_kernel::music::MusicPlayer::default(),
            home_preset: "dashboard".into(),
            home_page: None,
            home_confirm_exempt: false,
            export_open: false,
            export_config: bcl_kernel::export::ExportConfig::default(),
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
            tasks: Vec::new(),
            log: Vec::new(),
            game: None,
            running_instance: None,
            game_started: false,
            crash_report: None,
            show_crash: false,
            launch_error: None,
            java_needed: None,
            pending_relaunch_after_java: false,
            pending_autolaunch: std::env::var("BCL_AUTOLAUNCH").is_ok(),
            download_tab: DownloadTab::Game,
            download_section: DownloadSection::Install,
            install_step: InstallStep::VersionList,
            flow_version: None,
            flow_base_instance: None,
            flow_name: String::new(),
            flow_name_error: None,
            flow_loader_kind: None,
            flow_loader_versions: Vec::new(),
            flow_loader_versions_loading: false,
            flow_loader_versions_for: None,
            flow_loader_pick: None,
            flow_loading_step: false,
            resource_scroll_offset: 0.0,
            manifest: None,
            manifest_loading: false,
            show_snapshots: false,
            version_filter: VersionFilter::Release,
            search: String::new(),
            palette_query: String::new(),
            palette_open: false,
            speed: bcl_kernel::stats::SpeedSampler::default(),
            started_at: std::time::Instant::now(),
            servers: Vec::new(),
            server_selected: 0,
            server_states: std::collections::HashMap::new(),
            server_pinging: false,
            server_input: String::new(),
            server_name_input: String::new(),
            invite_input: String::new(),
            invite_result: None,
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
            resource_kind: bcl_kernel::resources::ResourceKind::Mod,
            resource_query: String::new(),
            resource_results: Vec::new(),
            resource_searching: false,
            resource_detail: None,
            resource_versions: Vec::new(),
            resource_versions_loading: false,
            resource_icon_requested: HashSet::new(),
            resource_icon_pending: Vec::new(),
            resource_icons: VecDeque::new(),
            resource_icon_seq: 0,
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
            page_anim_start: -100.0,
            last_page: Page::Dashboard,
            hwnd,
            focus_sync_attempts: 0,
            focus_sync_at: -100.0,
            #[cfg(target_os = "macos")]
            edge_resize: None,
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
                "task" => Page::Task,
                _ => Page::Dashboard,
            };
        }

        // 子标签（截图 / 自动化时用）
        // 新流程：loader 直接进入安装向导第二步；资源入口按类别映射。
        if let Ok(tab) = std::env::var("BCL_TAB") {
            match tab.as_str() {
                "install" | "game" | "version" => {
                    app.set_download_section(DownloadSection::Install);
                }
                "loader" => {
                    app.set_download_section(DownloadSection::Install);
                    app.install_step = InstallStep::ComponentConfig;
                }
                "resources" | "mod" => {
                    app.set_download_section(DownloadSection::Resources(
                        bcl_kernel::resources::ResourceKind::Mod,
                    ));
                }
                "modpack" => {
                    app.set_download_section(DownloadSection::Resources(
                        bcl_kernel::resources::ResourceKind::Modpack,
                    ));
                }
                "help" => {
                    app.page = Page::Other;
                    app.other_tab = OtherTab::Help;
                }
                "mods" => {
                    app.instance_tab = InstanceTab::Mods;
                    app.set_download_section(DownloadSection::Resources(
                        bcl_kernel::resources::ResourceKind::Mod,
                    ));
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
        app.music.reload(&bcl_kernel::paths::PATHS.appdata);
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
                    bcl_kernel::homepage::HomePage::load_local(&bcl_kernel::paths::PATHS.appdata)
            }
            3 => app.home_page = Some(bcl_kernel::homepage::HomePage::preset(&app.home_preset)),
            _ => {}
        }
        app.home_confirm_exempt = app.settings.get_bool("HintCustomCommand");

        // G3：从 <appdata>/Pictures/ 随机挑一张背景图
        let pics = bcl_kernel::paths::PATHS.appdata.join("Pictures");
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
                let idx = (bcl_kernel::util::now_ms() as usize) % files.len();
                if let Ok(bytes) = std::fs::read(&files[idx]) {
                    app.background_pending = Some(bytes);
                }
            }
        }

        // 本地皮肤（拖入的 PNG）优先于账号皮肤
        let local_skin = app.settings.get_string("LaunchLocalSkin");
        if !local_skin.is_empty() {
            if let Ok(bytes) = std::fs::read(&local_skin) {
                app.skin_body_pending = Some(bytes);
            }
            // 离线皮肤需要 authlib-injector.jar，缺失时后台补下载
            app.prepare_skin_injector();
        }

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
        if !access.is_empty() && expires > bcl_kernel::util::now_ms() + 12 * 3600 * 1000 {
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
            let login = bcl_kernel::auth::MsLogin::new(client, client_id);
            let result = async {
                let (ms_token, new_refresh) = login.refresh(&refresh).await?;
                let info = login.authenticate(&ms_token).await?;
                Ok::<_, anyhow::Error>((info, new_refresh))
            }
            .await;
            let msg = match result {
                Ok((info, new_refresh)) => Msg::MsRefreshed(Box::new(info), new_refresh),
                Err(e) => Msg::MsRefreshFailed(bcl_kernel::error::display_error(&e)),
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
        let configured = {
            let mut v = Vec::new();
            let global = self.settings.get_string("LaunchArgumentJava");
            if !global.is_empty() {
                v.push(std::path::PathBuf::from(global));
            }
            v
        };
        self.rt.spawn(async move {
            let list = bcl_kernel::java::detect(configured).await;
            let _ = tx.send(Msg::Java(list));
        });
    }

    /// 切换下载页页签，并清掉上一个分类的搜索结果。
    pub fn set_download_tab(&mut self, tab: DownloadTab) {
        if self.download_tab == tab {
            return;
        }
        self.download_tab = tab;
        self.resource_detail = None;
        self.resource_versions.clear();
        if tab == DownloadTab::Resources {
            self.resource_results.clear();
            self.resource_query.clear();
        }
        if tab == DownloadTab::Game && self.manifest.is_none() {
            self.load_manifest();
        }
    }

    /// 统一下载入口（新流程）：任何页面需要下载时都跳到这里。
    pub fn goto_download(&mut self, section: DownloadSection) {
        self.page = Page::Download;
        self.set_download_section(section);
    }

    /// 切换下载页左侧二级导航；清理上一个分类的搜索状态。
    ///
    /// 进入 Install 时默认回到第一步（VersionList）；调用方若需要直接进
    /// ComponentConfig（例如 BCL_TAB=loader / 换加载器），在调用本函数之后
    /// 再写 `install_step`。
    pub fn set_download_section(&mut self, section: DownloadSection) {
        if self.download_section != section {
            self.download_section = section;
            self.install_step = InstallStep::VersionList;
            self.resource_detail = None;
            self.resource_versions.clear();
            self.resource_results.clear();
            self.resource_query.clear();
            self.resource_scroll_offset = 0.0;
        }
        // 进入安装区时确保版本清单已开始加载（无论是否发生切换）。
        if section == DownloadSection::Install && self.manifest.is_none() {
            self.load_manifest();
        }
    }

    /// 从某个已安装实例进入「换加载器」：定位到最根部原版版本，
    /// 直接进入安装向导第二步（组件配置），并建议一个默认实例名。
    pub fn goto_download_loader(&mut self, inst_id: &str) {
        let root = self
            .instances
            .iter()
            .find(|i| i.id == inst_id)
            .map(|i| i.root_version_id())
            .unwrap_or_else(|| inst_id.to_string());
        self.page = Page::Download;
        self.set_download_section(DownloadSection::Install);
        self.install_step = InstallStep::ComponentConfig;
        self.flow_version = Some(root.clone());
        self.flow_base_instance = Some(root.clone());
        self.flow_loader_kind = None;
        self.flow_loader_pick = None;
        self.flow_loader_versions.clear();
        self.flow_loader_versions_for = None;
        self.flow_loader_versions_loading = false;
        self.flow_loading_step = false;
        self.flow_name = root;
        self.flow_name_error = None;
        let _ = self.validate_flow_name();
        self.hint("请选择要安装的新加载器版本");
    }

    /// 用户点击版本列表中的一项：只进入向导第二步，不启动下载。
    pub fn begin_install_selection(&mut self, version_id: String) {
        self.flow_version = Some(version_id.clone());
        self.flow_base_instance = None;
        self.install_step = InstallStep::ComponentConfig;
        self.flow_loader_kind = None;
        self.flow_loader_pick = None;
        self.flow_loader_versions.clear();
        self.flow_loader_versions_for = None;
        self.flow_loader_versions_loading = false;
        self.flow_loading_step = false;
        self.flow_name = bcl_kernel::paths::sanitize_file_name(&version_id);
        self.flow_name_error = None;
        let _ = self.validate_flow_name();
    }

    /// 切换加载器种类（None = 只装原版）。切换后清空旧版本列表并预拉取新列表。
    pub fn set_flow_loader(&mut self, kind: Option<LoaderKind>) {
        if self.flow_loader_kind == kind {
            return;
        }
        // 如果名称还是旧的自动建议（或空），随加载器变化更新建议；用户改过的名字保留。
        let old_suggestion = self
            .flow_version
            .as_deref()
            .map(|v| match self.flow_loader_kind {
                Some(k) => format!("{}-{}", v, k.slug()),
                None => v.to_string(),
            })
            .map(|s| bcl_kernel::paths::sanitize_file_name(&s));
        let name_is_auto = self.flow_name.is_empty()
            || old_suggestion
                .as_deref()
                .map(|s| self.flow_name == s)
                .unwrap_or(false);

        self.flow_loader_kind = kind;
        self.flow_loader_pick = None;
        self.flow_loader_versions.clear();
        self.flow_loader_versions_for = None;

        if name_is_auto {
            if let Some(v) = self.flow_version.clone() {
                let suggested = match kind {
                    Some(k) => format!("{}-{}", v, k.slug()),
                    None => v,
                };
                self.flow_name = bcl_kernel::paths::sanitize_file_name(&suggested);
                self.flow_name_error = None;
                let _ = self.validate_flow_name();
            }
        }

        if kind.is_some() {
            self.prefetch_flow_loader_versions();
        } else {
            self.flow_loading_step = false;
            self.flow_loader_versions_loading = false;
        }
    }

    /// 根据当前 flow_version / flow_base_instance 与加载器种类预拉取版本列表。
    /// 结果由 `Msg::LoaderVersions` 回填到 `flow_loader_versions`。
    pub fn prefetch_flow_loader_versions(&mut self) {
        let Some(kind) = self.flow_loader_kind else {
            return;
        };
        let base = self
            .flow_base_instance
            .clone()
            .or_else(|| self.flow_version.clone())
            .filter(|s| !s.is_empty());
        let Some(base) = base else {
            self.flow_name_error = Some("请先选择一个游戏版本".into());
            self.hint_error("请先选择一个游戏版本");
            return;
        };
        let key = (base.clone(), kind);
        if self.flow_loader_versions_for.as_ref() == Some(&key) {
            return;
        }
        if self.flow_loader_versions_loading {
            return;
        }
        let client = match self.http() {
            Ok(c) => c,
            Err(e) => {
                self.hint_error(format!("创建网络客户端失败：{e}"));
                return;
            }
        };
        self.flow_loader_versions_loading = true;
        self.flow_loading_step = true;
        self.flow_loader_versions.clear();
        self.flow_loader_pick = None;
        self.flow_loader_versions_for = Some(key);

        let tx = self.sender();
        self.rt.spawn(async move {
            let cancel = bcl_kernel::loader::CancelToken::new();
            let list = match loaders::list_versions(&client, kind, &base, &cancel).await {
                Ok(list) => list,
                Err(e) => {
                    log::warn!("获取 {} 版本列表失败：{e}", kind.name());
                    Vec::new()
                }
            };
            let _ = tx.send(Msg::LoaderVersions(list));
        });
    }

    /// 校验 flow_name：非空、只含合法文件名字符、且不与现有实例重名。
    /// 成功时把修剪后的名字写回 `flow_name`，并清空错误。
    pub fn validate_flow_name(&mut self) -> bool {
        let trimmed = self.flow_name.trim().to_string();
        if trimmed.is_empty() {
            self.flow_name_error = Some("名称不能为空".into());
            return false;
        }
        let sanitized = bcl_kernel::paths::sanitize_file_name(&trimmed);
        if sanitized.is_empty() || sanitized != trimmed {
            self.flow_name_error = Some("名称包含非法文件名字符".into());
            return false;
        }
        if self.instances.iter().any(|i| i.id == trimmed) {
            self.flow_name_error = Some("该名称已存在".into());
            return false;
        }
        if bcl_kernel::paths::PATHS.version_dir(&trimmed).exists() {
            self.flow_name_error = Some("版本目录已存在".into());
            return false;
        }
        self.flow_name = trimmed;
        self.flow_name_error = None;
        true
    }

    /// 确认开始安装：按当前向导状态恰好入队一个任务。
    pub fn start_flow_install(&mut self) {
        if !self.validate_flow_name() {
            return;
        }
        let Some(version) = self.flow_version.clone() else {
            self.hint_error("请先选择一个游戏版本");
            return;
        };
        let desired = self.flow_name.trim().to_string();
        match self.flow_loader_kind {
            None => {
                self.install_version_named(version, desired);
            }
            Some(kind) => {
                let Some(pick) = self.flow_loader_pick.clone() else {
                    self.hint_error("请先选择加载器版本");
                    return;
                };
                let base = self
                    .flow_base_instance
                    .clone()
                    .unwrap_or_else(|| version.clone());
                if self.instances.iter().any(|i| i.id == base) {
                    self.install_loader_named(base, kind, pick, desired);
                } else if base == version {
                    self.install_version_then_loader_named(version, kind, pick, desired);
                } else {
                    self.hint_error(format!("请先安装基础版本 {base}"));
                    return;
                }
            }
        }
        // PCL 风格：入队后回到第一步，等待下一次安装。
        self.install_step = InstallStep::VersionList;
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
            let cancel = bcl_kernel::loader::CancelToken::new();
            let installer = Installer::new(client, DownloadOptions::default());
            match installer.fetch_manifest(&cancel).await {
                Ok(m) => {
                    let _ = tx.send(Msg::Manifest(Box::new(m)));
                }
                Err(e) => {
                    let _ = tx.send(Msg::Done {
                        title: "获取版本列表".into(),
                        result: Err(bcl_kernel::error::display_error(&e)),
                    });
                }
            }
        });
    }

    pub fn refresh_mods(&mut self) {
        let Some(inst) = self.instances.get(self.selected) else {
            return;
        };
        let dir = inst.mods_dir();
        let tx = self.sender();
        self.rt.spawn(async move {
            let mods = tokio::task::spawn_blocking(move || bcl_kernel::mods::scan(&dir))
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
        self.log.push(line.into());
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

    /// 入队一个后台任务，并切到「任务」页。
    ///
    /// `start` 只会在轮到这个任务时调用一次（用 `tokio::runtime::Handle`
    /// 在闭包里 `enter()`，所以调用点不用再自己持有 guard）。
    fn begin_task(&mut self, title: String, start: impl Fn(Task) + Send + Sync + 'static) {
        // 同名任务已在队列里就别重复排（连点「安装」的常见误操作）
        if self.tasks.iter().any(|j| j.is_active() && j.title == title) {
            self.hint(format!("{title} 已在队列中"));
            return;
        }
        self.tasks.push(QueuedTask {
            task: Task::new(title.clone()),
            title,
            start: Arc::new(start),
            started: false,
            result: None,
        });
        self.page = Page::Task;
        self.pump_tasks();
    }

    /// 队列里同一时刻只跑一项：前面没有未结束的任务时，启动下一项。
    ///
    /// 判断依据是前一项的 [`LoadState`] 真正结束，而不只是收到 `Msg::Done`：
    /// `Done` 是在任务体内部发的，那一刻它可能还在收尾写文件。
    fn pump_tasks(&mut self) {
        let Some(i) = self.tasks.iter().position(|j| !j.started) else {
            return;
        };
        if self.tasks[..i].iter().any(|j| !j.task.state().is_done()) {
            return;
        }
        let job = &mut self.tasks[i];
        job.started = true;
        let task = job.task.clone();
        let start = job.start.clone();
        (start)(task);
    }

    /// 重试一个失败 / 被取消的任务：进度归零，重新排进队列。
    pub fn retry_task(&mut self, index: usize) {
        let Some(job) = self.tasks.get(index) else {
            return;
        };
        if job.result.is_none() {
            return;
        }
        if self
            .tasks
            .iter()
            .any(|j| j.is_active() && j.title == job.title)
        {
            self.hint(format!("{} 已在队列中", job.title));
            return;
        }
        let job = &mut self.tasks[index];
        job.task = Task::new(job.title.clone());
        job.result = None;
        job.started = false;
        self.pump_tasks();
    }

    /// 取消 / 移除某一项：排队的直接踢出队列，已结束的直接移除，
    /// 在跑的打断它并让队列继续。
    pub fn cancel_task(&mut self, index: usize) {
        let Some(job) = self.tasks.get_mut(index) else {
            return;
        };
        if job.is_queued() || job.result.is_some() {
            self.tasks.remove(index);
            return;
        }
        job.task.cancel();
        if job.result.is_none() {
            job.result = Some(Err("已取消".into()));
        }
        self.pump_tasks();
    }

    /// 清掉所有已结束的任务。
    pub fn clear_finished_tasks(&mut self) {
        self.tasks.retain(|j| j.result.is_none());
    }

    /// 是否还有任务在排队或进行中。
    pub fn tasks_busy(&self) -> bool {
        self.tasks.iter().any(|j| j.result.is_none())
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
        let handle = self.rt.handle().clone();
        let title = format!("安装 {id}");
        self.begin_task(title.clone(), move |task: Task| {
            let _guard = handle.enter();
            let task_inner = task.clone();
            let title = title.clone();
            let id = id.clone();
            let tx = tx.clone();
            let client = client.clone();
            let opts = opts.clone();
            task.spawn(async move {
                let cancel = task_inner.cancel_token();
                let installer = Installer::new(client, opts);
                let result = installer.install_version(&id, &task_inner, &cancel).await;
                let msg = match result {
                    Ok(()) => Msg::Done {
                        title,
                        result: Ok("安装完成".into()),
                    },
                    Err(e) => Msg::Done {
                        title,
                        result: Err(bcl_kernel::error::display_error(&e)),
                    },
                };
                let _ = tx.send(msg);
                Ok(())
            });
        });
    }

    /// 安装原版版本，并在同一个后台任务里把实例改名为 `desired_name`。
    /// 这样 UI 只需要排一个任务，名称不会和下载进度脱节。
    pub fn install_version_named(&mut self, version_id: String, desired_name: String) {
        let client = match self.http() {
            Ok(c) => c,
            Err(e) => {
                self.hint_error(format!("创建网络客户端失败：{e}"));
                return;
            }
        };
        let opts = DownloadOptions::from_settings(&self.settings);
        let tx = self.sender();
        let handle = self.rt.handle().clone();
        let final_id = if desired_name.is_empty() {
            version_id.clone()
        } else {
            desired_name.clone()
        };
        let title = format!("安装 {final_id}");
        self.begin_task(title.clone(), move |task: Task| {
            let _guard = handle.enter();
            let task_inner = task.clone();
            let title = title.clone();
            let version_id = version_id.clone();
            let desired_name = desired_name.clone();
            let final_id = final_id.clone();
            let tx = tx.clone();
            let client = client.clone();
            let opts = opts.clone();
            task.spawn(async move {
                let cancel = task_inner.cancel_token();
                let installer = Installer::new(client, opts);
                let result = async {
                    installer
                        .install_version(&version_id, &task_inner, &cancel)
                        .await?;
                    if !desired_name.is_empty() && desired_name != version_id {
                        bcl_kernel::instance::rename_instance(&version_id, &desired_name)?;
                    }
                    Ok::<(), anyhow::Error>(())
                }
                .await;
                let msg = match result {
                    Ok(()) => Msg::Done {
                        title,
                        result: Ok(format!("已安装 {final_id}")),
                    },
                    Err(e) => Msg::Done {
                        title,
                        result: Err(bcl_kernel::error::display_error(&e)),
                    },
                };
                let _ = tx.send(msg);
                Ok(())
            });
        });
    }

    /// 给已安装的基础版本加装加载器，并在同一个任务里改名。
    pub fn install_loader_named(
        &mut self,
        base: String,
        loader: LoaderKind,
        pick: String,
        desired_name: String,
    ) {
        // Forge / NeoForge 需要 Java，和旧 install_loader 保持一致的前置校验。
        let java_path = bcl_kernel::java::select_best(&self.java_list, 8).map(|j| j.path.clone());
        if loader.needs_installer() && java_path.is_none() {
            self.hint_error("安装 Forge/NeoForge 需要先配置 Java");
            return;
        }
        let client = match self.http() {
            Ok(c) => c,
            Err(e) => {
                self.hint_error(format!("创建网络客户端失败：{e}"));
                return;
            }
        };
        let tx = self.sender();
        let handle = self.rt.handle().clone();
        let title = if desired_name.is_empty() {
            format!("安装 {} {}", loader.name(), pick)
        } else {
            format!("安装 {}", desired_name)
        };
        self.begin_task(title.clone(), move |task: Task| {
            let _guard = handle.enter();
            let task_inner = task.clone();
            let title = title.clone();
            let client = client.clone();
            let java_path = java_path.clone();
            let base = base.clone();
            let pick = pick.clone();
            let desired_name = desired_name.clone();
            let tx = tx.clone();
            task.spawn(async move {
                let cancel = task_inner.cancel_token();
                let result = async {
                    let auto_id = loaders::install(
                        &client,
                        java_path.as_deref(),
                        loader,
                        &base,
                        &pick,
                        &task_inner,
                        &cancel,
                    )
                    .await?;
                    if !desired_name.is_empty() && desired_name != auto_id {
                        bcl_kernel::instance::rename_instance(&auto_id, &desired_name)?;
                    }
                    Ok::<String, anyhow::Error>(if desired_name.is_empty() {
                        auto_id
                    } else {
                        desired_name
                    })
                }
                .await;
                let msg = match result {
                    Ok(id) => Msg::Done {
                        title,
                        result: Ok(format!("已创建版本 {id}")),
                    },
                    Err(e) => Msg::Done {
                        title,
                        result: Err(bcl_kernel::error::display_error(&e)),
                    },
                };
                let _ = tx.send(msg);
                Ok(())
            });
        });
    }

    /// 一步到位：先安装原版版本，再给它装加载器，最后改名。
    /// 只在任务队列里排一项，避免「先装原版再装加载器」两步之间状态丢失。
    pub fn install_version_then_loader_named(
        &mut self,
        version_id: String,
        loader: LoaderKind,
        pick: String,
        desired_name: String,
    ) {
        let java_path = bcl_kernel::java::select_best(&self.java_list, 8).map(|j| j.path.clone());
        if loader.needs_installer() && java_path.is_none() {
            self.hint_error("安装 Forge/NeoForge 需要先配置 Java");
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
        let handle = self.rt.handle().clone();
        let title = format!("安装 {} + {}", version_id, loader.name());
        self.begin_task(title.clone(), move |task: Task| {
            let _guard = handle.enter();
            let task_inner = task.clone();
            let title = title.clone();
            let version_id = version_id.clone();
            let pick = pick.clone();
            let desired_name = desired_name.clone();
            let client = client.clone();
            let opts = opts.clone();
            let java_path = java_path.clone();
            let tx = tx.clone();
            task.spawn(async move {
                let cancel = task_inner.cancel_token();
                let result = async {
                    let installer = Installer::new(client.clone(), opts);
                    installer
                        .install_version(&version_id, &task_inner, &cancel)
                        .await?;
                    let auto_id = loaders::install(
                        &client,
                        java_path.as_deref(),
                        loader,
                        &version_id,
                        &pick,
                        &task_inner,
                        &cancel,
                    )
                    .await?;
                    let final_id = if desired_name.is_empty() || desired_name == auto_id {
                        auto_id
                    } else {
                        bcl_kernel::instance::rename_instance(&auto_id, &desired_name)?;
                        desired_name
                    };
                    Ok::<String, anyhow::Error>(final_id)
                }
                .await;
                let msg = match result {
                    Ok(id) => Msg::Done {
                        title,
                        result: Ok(format!("已创建版本 {id}")),
                    },
                    Err(e) => Msg::Done {
                        title,
                        result: Err(bcl_kernel::error::display_error(&e)),
                    },
                };
                let _ = tx.send(msg);
                Ok(())
            });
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
            let cancel = bcl_kernel::loader::CancelToken::new();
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

    /// 兼容旧调用点：换加载器现在走新向导第二步。
    pub fn change_loader(&mut self, inst_id: &str) {
        self.goto_download_loader(inst_id);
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
        // Forge / NeoForge 需要 Java
        let java_path = bcl_kernel::java::select_best(&self.java_list, 8).map(|j| j.path.clone());
        if loader.needs_installer() && java_path.is_none() {
            self.hint_error("安装 Forge/NeoForge 需要先配置 Java");
            return;
        }

        let title = format!("安装 {} {}", loader.name(), pick);
        let tx = self.sender();
        let handle = self.rt.handle().clone();
        self.begin_task(title.clone(), move |task: Task| {
            let _guard = handle.enter();
            let task_inner = task.clone();
            let title = title.clone();
            let client = client.clone();
            let java_path = java_path.clone();
            let mc = mc.clone();
            let tx = tx.clone();
            let pick = pick.clone();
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
                        title,
                        result: Ok(format!("已创建版本 {id}")),
                    },
                    Err(e) => Msg::Done {
                        title,
                        result: Err(bcl_kernel::error::display_error(&e)),
                    },
                };
                let _ = tx.send(msg);
                Ok(())
            });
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
        let new_id = bcl_kernel::paths::sanitize_file_name(&new_name);

        let result = match &action {
            InstanceAction::Rename(old) => {
                if *old == new_id {
                    self.hint("名字没有变化");
                    return;
                }
                bcl_kernel::instance::rename_instance(old, &new_id)
            }
            InstanceAction::Duplicate(src) => bcl_kernel::instance::clone_instance(src, &new_id),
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
            Err(e) => self.hint_error(bcl_kernel::error::display_error(&e)),
        }
    }

    /// 把当前版本导出成 zip。
    /// 打开整合包导出配置窗口（PCL PageInstanceExport）。
    pub fn open_export_config(&mut self) {
        let Some(inst) = self.current_instance().cloned() else {
            self.hint_error("请先选择一个版本");
            return;
        };
        self.export_config =
            bcl_kernel::export::ExportConfig::load(&bcl_kernel::export::config_path(&inst.dir));
        if self.export_config.name.is_empty() {
            self.export_config.name = inst.display_name();
        }
        self.export_rules_available = bcl_kernel::export::scan_rules(&inst.dir);
        self.export_open = true;
    }

    /// 按当前配置真正导出整合包。
    pub fn run_export(&mut self) {
        let Some(inst) = self.current_instance().cloned() else {
            return;
        };
        let _ = self
            .export_config
            .save(&bcl_kernel::export::config_path(&inst.dir));
        let target = bcl_kernel::paths::PATHS.base.join(format!(
            "{}.zip",
            bcl_kernel::paths::sanitize_file_name(&self.export_config.name)
        ));
        match bcl_kernel::export::export_with_config(&inst.dir, &target, &self.export_config) {
            Ok(count) => {
                self.hint_success(format!("已导出 {count} 个文件到 {}", target.display()));
                let _ = bcl_kernel::util::open_folder(&bcl_kernel::paths::PATHS.base);
                self.export_open = false;
            }
            Err(e) => self.hint_error(bcl_kernel::error::display_error(&e)),
        }
    }

    /// 快速导出（跳过配置，打包整个版本目录）。
    pub fn export_instance(&mut self) {
        let Some(inst) = self.current_instance().cloned() else {
            self.hint_error("请先选择一个版本");
            return;
        };
        let target = bcl_kernel::paths::PATHS.base.join(format!(
            "{}.zip",
            bcl_kernel::paths::sanitize_file_name(&inst.id)
        ));
        match bcl_kernel::instance::export_to_zip(&inst.id, &target) {
            Ok(count) => {
                self.hint_success(format!("已导出 {count} 个文件到 {}", target.display()));
                let _ = bcl_kernel::util::open_folder(&bcl_kernel::paths::PATHS.base);
            }
            Err(e) => self.hint_error(bcl_kernel::error::display_error(&e)),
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
        self.rt.spawn(async move {
            let dir = inst.mods_dir();
            // 哈希计算是 CPU/IO 活，丢到阻塞线程池
            let hashed = tokio::task::spawn_blocking(move || {
                let mut out: Vec<(String, String)> = Vec::new();
                for file in bcl_kernel::util::list_files(&dir) {
                    let name = file
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string();
                    if !name.to_lowercase().ends_with(".jar") {
                        continue;
                    }
                    if let Ok(sha1) = bcl_kernel::util::sha1_file(&file) {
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

            let cancel = bcl_kernel::loader::CancelToken::new();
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
        let tx = self.sender();
        let handle = self.rt.handle().clone();
        self.begin_task(title.clone(), move |task: Task| {
            let _guard = handle.enter();
            let task_inner = task.clone();
            let title = title.clone();
            let updates = updates.clone();
            let tx = tx.clone();
            let inst = inst.clone();
            let client = client.clone();
            task.spawn(async move {
                let cancel = task_inner.cancel_token();
                let mods_dir = inst.mods_dir();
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
                    let downloader = bcl_kernel::download::Downloader::new(
                        client.clone(),
                        bcl_kernel::download::DownloadOptions {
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
                // 标题必须和队列项一致，否则「任务」页拿不到这条结果
                let _ = tx.send(Msg::Done {
                    title,
                    result: Ok(format!("成功 {ok} 个，失败 {fail} 个")),
                });
                Ok(())
            });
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
            Err(e) => self.hint_error(bcl_kernel::error::display_error(&e)),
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
                        tokio::task::spawn_blocking(move || bcl_kernel::server::resolve_srv(&addr))
                            .await
                            .ok()
                            .flatten();
                    let (host, target_port, srv) = match resolved {
                        Some(t) => (t.host.clone(), t.port, Some(t)),
                        None => (entry.address.clone(), port, None),
                    };
                    let mut status = bcl_kernel::server::ping(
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
        self.auth = auth::offline_with_skin(
            &name,
            auth::OfflineSkin::from_i64(self.settings.get_i64("LaunchSkinType")),
        );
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
        // 已经导入本地皮肤时不再用账号皮肤覆盖它
        let fetch_body = self.settings.get_string("LaunchLocalSkin").is_empty();
        // 离线账号没有真实皮肤，跳过皮肤原图抓取。
        let offline = self.auth.user_type == "legacy";
        self.rt.spawn(async move {
            let cancel = bcl_kernel::loader::CancelToken::new();
            match bcl_kernel::skin::fetch_avatar(&client, &uuid, &cancel).await {
                Ok(bytes) => {
                    let _ = tx.send(Msg::Skin(bytes));
                }
                Err(e) => log::debug!("获取头像失败：{e}"),
            }
            // E7：同时取皮肤原图，供 2D 预览使用；离线账号没有真实皮肤，跳过
            if fetch_body && !offline {
                // main 的 bcl-kernel 统一走 fetch_skin（内部已含官方/第三方候选源）。
                match bcl_kernel::skin::fetch_skin(&client, &uuid, &cancel).await {
                    Ok(bytes) => {
                        let _ = tx.send(Msg::SkinBody(bytes));
                    }
                    Err(e) => log::debug!("获取皮肤原图失败：{e}"),
                }
            }
        });
    }

    /// 启动微软设备码登录。
    /// 第三方登录（统一通行证 / Authlib-Injector）。
    pub fn login_third(&mut self) {
        let kind = match self.settings.get_string("LoginThirdKind").as_str() {
            "Nide" | "nide" => bcl_kernel::yggdrasil::LoginKind::Nide,
            _ => bcl_kernel::yggdrasil::LoginKind::Auth,
        };
        let username = self.settings.get_string("LoginThirdName");
        let password = self.settings.get_string("LoginThirdPass");
        let mut base_url = self.settings.get_string("LoginThirdServer");
        if base_url.trim().is_empty() {
            // 版本级地址优先
            if let Some(inst) = self.current_instance() {
                let s = inst.load_settings();
                let v = if kind == bcl_kernel::yggdrasil::LoginKind::Nide {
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
        let req = bcl_kernel::yggdrasil::LoginRequest {
            kind,
            username,
            password,
            base_url: base_url.clone(),
        };
        let cache = serde_json::from_value::<bcl_kernel::yggdrasil::LoginCache>(
            self.settings.get("LoginThirdCache"),
        )
        .unwrap_or_default();
        let Ok(client) = self.http() else {
            self.hint_error("创建网络客户端失败");
            return;
        };
        let tx = self.sender();
        let jar_dir = bcl_kernel::paths::PATHS.appdata.clone();
        self.hint("正在登录第三方认证服务器…");
        self.rt.spawn(async move {
            let result = async {
                let r = bcl_kernel::yggdrasil::login(&client, &req, cache).await?;
                let prefetched = if r.kind == bcl_kernel::yggdrasil::LoginKind::Auth {
                    bcl_kernel::yggdrasil::prefetch_metadata(&client, &base_url).await
                } else {
                    None
                };
                let java_major = 21;
                let args = bcl_kernel::yggdrasil::launch_args(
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
                Err(e) => Msg::ThirdLoginFailed(bcl_kernel::error::display_error(&e)),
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
            let login = bcl_kernel::auth::MsLogin::new(client.clone(), client_id);
            let device = match login.request_device_code().await {
                Ok(d) => d,
                Err(e) => {
                    let _ = tx.send(Msg::MsFailed(bcl_kernel::error::display_error(&e)));
                    return;
                }
            };
            let _ = tx.send(Msg::MsDevice(Box::new(device.clone())));

            // 轮询令牌 → 换 Minecraft 身份
            let cancel = bcl_kernel::loader::CancelToken::new();
            let result = async {
                let (ms_token, refresh) = login.poll_token(&device, &cancel).await?;
                let info = login.authenticate(&ms_token).await?;
                Ok::<_, anyhow::Error>((info, refresh))
            }
            .await;

            let msg = match result {
                Ok((info, refresh)) => Msg::MsAuth(Box::new(info), refresh),
                Err(e) => Msg::MsFailed(bcl_kernel::error::display_error(&e)),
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
                self.hint_error(e);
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
            bcl_kernel::launch::GcStrategy::from_i64(settings.get_i64("VersionAdvanceGC", 0) - 1)
        } else if self.settings.get_bool("LaunchArgumentEnableGC") {
            bcl_kernel::launch::GcStrategy::from_i64(
                self.settings.get_i64("LaunchAdvanceGC").clamp(0, 4),
            )
        } else {
            bcl_kernel::launch::GcStrategy::None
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
        let plan =
            match bcl_kernel::launch::build_plan(inst, &json, &java.path, &self.auth, &params) {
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
                self.log(format!("导出启动脚本：{}", path.display()));
            }
            Err(e) => self.hint_error(format!("写入脚本失败：{e}")),
        }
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
            self.hint_error("找不到版本目录，无法分析");
            return;
        };

        let report = bcl_kernel::crash::collect_and_analyze(
            &dir,
            &self.log,
            Some(&bcl_kernel::paths::PATHS.logs),
        );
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
            let cancel = bcl_kernel::loader::CancelToken::new();
            let list = bcl_kernel::modrinth::versions(&client, &id, &mc, loader, &cancel)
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
            let cancel = bcl_kernel::loader::CancelToken::new();
            let loader_opt = if loader.is_empty() {
                None
            } else {
                Some(loader.as_str())
            };
            let list = bcl_kernel::resources::search_all(
                &client, &query, kind, &mc, loader_opt, 30, &cancel,
            )
            .await
            .unwrap_or_default();
            let _ = tx.send(Msg::ResourceSearch(list));
        });
    }

    /// 为搜索结果里的图标异步下载字节（不阻塞 UI）。
    /// 每个 URL 只请求一次；失败或没有 URL 时保持静默，渲染层会画字母回退块。
    fn request_resource_icons(&mut self, hits: &[bcl_kernel::resources::ResourceHit]) {
        let Some(client) = self.http().ok() else {
            return;
        };
        let tx = self.sender();
        for url in hits
            .iter()
            .filter_map(|hit| hit.icon_url.as_deref())
            .filter(|url| !url.trim().is_empty())
        {
            if !self.resource_icon_requested.insert(url.to_string()) {
                continue;
            }
            let url = url.to_string();
            let client = client.clone();
            let tx = tx.clone();
            self.rt.spawn(async move {
                match client
                    .inner()
                    .get(&url)
                    .header("Accept", "image/png,image/jpeg,image/webp,image/*")
                    .send()
                    .await
                {
                    Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                        Ok(bytes) if !bytes.is_empty() => {
                            let _ = tx.send(Msg::ResourceIcon(url, bytes.to_vec()));
                        }
                        other => log::debug!("资源图标读取失败 {url}：{other:?}"),
                    },
                    other => log::debug!("资源图标下载失败 {url}：{other:?}"),
                }
            });
        }
    }

    /// 取某个 URL 对应的已解码图标纹理（不存在时由调用方画回退块）。
    /// 下载页 PCL 风格图标（版本 / 加载器），首次使用时解码并缓存为纹理。
    pub fn download_icon<'a>(
        &'a mut self,
        ctx: &egui::Context,
        key: &str,
    ) -> Option<&'a TextureHandle> {
        const KEYS: &[&str] = &[
            "version-release",
            "version-snapshot",
            "version-old",
            "version-special",
            "loader-fabric",
            "loader-quilt",
            "loader-forge",
            "loader-neoforge",
        ];
        if !KEYS.contains(&key) {
            return None;
        }
        if !self.download_icons.contains_key(key) {
            let bytes: &[u8] = match key {
                "version-release" => include_bytes!("../assets/icons/version-release.png"),
                "version-snapshot" => include_bytes!("../assets/icons/version-snapshot.png"),
                "version-old" => include_bytes!("../assets/icons/version-old.png"),
                "version-special" => include_bytes!("../assets/icons/version-special.png"),
                "loader-fabric" => include_bytes!("../assets/icons/loader-fabric.png"),
                "loader-quilt" => include_bytes!("../assets/icons/loader-quilt.png"),
                "loader-forge" => include_bytes!("../assets/icons/loader-forge.png"),
                "loader-neoforge" => include_bytes!("../assets/icons/loader-neoforge.png"),
                _ => return None,
            };
            if let Ok(img) = image::load_from_memory(bytes) {
                let rgba = img.to_rgba8();
                let color_image = egui::ColorImage::from_rgba_unmultiplied(
                    [rgba.width() as usize, rgba.height() as usize],
                    &rgba,
                );
                let tex = ctx.load_texture(
                    format!("download-icon-{key}"),
                    color_image,
                    egui::TextureOptions::NEAREST,
                );
                self.download_icons.insert(key.to_string(), tex);
            }
        }
        self.download_icons.get(key)
    }

    pub fn resource_icon(&self, url: Option<&str>) -> Option<&TextureHandle> {
        let url = url?;
        self.resource_icons
            .iter()
            .find(|icon| icon.url == url)
            .map(|icon| &icon.texture)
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
            let cancel = bcl_kernel::loader::CancelToken::new();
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

        let tx = self.sender();
        let handle = self.rt.handle().clone();
        let title = "安装 Mod".to_string();
        self.begin_task(title.clone(), move |task: Task| {
            let _guard = handle.enter();
            let task_inner = task.clone();
            let title = title.clone();
            let inst = inst.clone();
            let project_id = project_id.clone();
            let tx = tx.clone();
            let client = client.clone();
            task.spawn(async move {
                let cancel = task_inner.cancel_token();
                let mods_dir = inst.mods_dir();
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
                        title,
                        result: Ok(format!(
                            "已安装 {} 个文件：{}",
                            files.len(),
                            files.join(", ")
                        )),
                    },
                    Err(e) => Msg::Done {
                        title,
                        result: Err(bcl_kernel::error::display_error(&e)),
                    },
                };
                let _ = tx.send(msg);
                Ok(())
            });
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
        if ext != "zip" {
            self.hint_error("整合包需要是 .zip 文件");
            return;
        }

        let client = match self.http() {
            Ok(c) => c,
            Err(e) => {
                self.hint_error(format!("创建网络客户端失败：{e}"));
                return;
            }
        };
        let java_path = bcl_kernel::java::select_best(&self.java_list, 8).map(|j| j.path.clone());

        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "整合包".into());
        let title = format!("导入 {name}");
        let tx = self.sender();
        let handle = self.rt.handle().clone();
        self.begin_task(title.clone(), move |task: Task| {
            let _guard = handle.enter();
            let task_inner = task.clone();
            let title = title.clone();
            let path = path.clone();
            let tx = tx.clone();
            let client = client.clone();
            let java_path = java_path.clone();
            task.spawn(async move {
                let cancel = task_inner.cancel_token();
                let result = bcl_kernel::modpack::install(
                    &client,
                    java_path.as_deref(),
                    &path,
                    None,
                    &task_inner,
                    &cancel,
                )
                .await;

                let msg = match result {
                    Ok(r) => Msg::Done {
                        title,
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
                    },
                    Err(e) => Msg::Done {
                        title,
                        result: Err(bcl_kernel::error::display_error(&e)),
                    },
                };
                let _ = tx.send(msg);
                Ok(())
            });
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
            if let Some(url) = bcl_kernel::yggdrasil::parse_injector_link(&text) {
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
        let mut skin: Option<std::path::PathBuf> = None;
        let mut other: Vec<std::path::PathBuf> = Vec::new();
        // PCL：浏览器下载栏拖入的 file:/// 文本要转成本地路径
        let extra_paths: Vec<std::path::PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.bytes().ok())
                .map(|b| String::from_utf8_lossy(&b).to_string())
                .filter_map(|t| bcl_kernel::util::file_url_to_path(&t))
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
            if matches!(ext.as_str(), "zip" | "mrpack" | "rar") {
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
            } else if ext == "png" {
                // 皮肤原图：PCL 支持直接拖入预览
                skin = Some(path);
            } else {
                other.push(path);
            }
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
        if let Some(path) = skin {
            self.import_local_skin(path);
        }
        for path in other {
            self.hint_error(format!("不支持的文件类型：{}", path.display()));
        }
    }

    /// 从系统文件选择框导入本地皮肤。
    pub fn pick_local_skin(&mut self) {
        let dir = PATHS.appdata.join("skins");
        let _ = std::fs::create_dir_all(&dir);
        if !crate::filedialog::pick_png_available() {
            // 没有系统文件选择框（精简 Linux / 容器）时，仍可通过拖入 PNG 导入
            self.hint("当前系统没有文件选择框，请把皮肤 PNG 直接拖进窗口");
            return;
        }
        if let Some(path) = crate::filedialog::pick_png(Some(&dir)) {
            self.import_local_skin(path);
        }
    }

    /// 导入本地皮肤 PNG（选择文件 / 拖入窗口触发）。
    ///
    /// 皮肤会复制到数据目录，原文件被删掉或移动也不影响；
    /// 离线账号启动时还会把这张皮肤通过本地皮肤服务提供给游戏。
    fn import_local_skin(&mut self, path: PathBuf) {
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                self.hint_error(format!("读取皮肤失败：{e}"));
                return;
            }
        };
        let img = match image::load_from_memory(&bytes) {
            Ok(img) => img,
            Err(_) => {
                self.hint_error("不是有效的 PNG 皮肤文件");
                return;
            }
        };
        let (w, h) = (img.width(), img.height());
        let valid =
            (w == h && (w == 64 || w == 128)) || (w == 64 && h == 32) || (w == 128 && h == 64);
        if !valid {
            self.hint_error(format!("皮肤尺寸应为 64×64 或 64×32（当前 {w}×{h}）"));
            return;
        }

        // 复制到数据目录，避免原文件被移动后设置里的路径失效
        let dir = PATHS.appdata.join("skins");
        let dest = dir.join("local-skin.png");
        let store = if path == dest {
            dest
        } else {
            match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&dest, &bytes)) {
                Ok(()) => dest,
                Err(e) => {
                    self.hint_error(format!("保存皮肤副本失败：{e}"));
                    path.clone()
                }
            }
        };

        self.skin_body_pending = Some(bytes);
        self.settings
            .set("LaunchLocalSkin", store.display().to_string());
        let _ = self.settings.save();
        self.prepare_skin_injector();
        if self.auth.user_type == "legacy" {
            self.hint_success("已导入皮肤，离线启动时游戏内会生效");
        } else {
            self.hint_success("已导入皮肤，启动页可预览");
        }
    }

    /// 清除导入的本地皮肤，恢复显示账号皮肤。
    pub fn clear_local_skin(&mut self) {
        self.settings.set("LaunchLocalSkin", String::new());
        let _ = self.settings.save();
        self.skin_body_texture = None;
        self.skin_body_pending = None;
        // 重置后 refresh_skin 才会重新按账号拉取皮肤
        self.skin_uuid.clear();
        self.refresh_skin();
    }

    /// 确保离线皮肤所需的 authlib-injector.jar 就绪（后台下载，失败只提示）。
    fn prepare_skin_injector(&mut self) {
        if bcl_kernel::skin_server::injector_ready() {
            return;
        }
        let client = match self.http() {
            Ok(c) => c,
            Err(_) => return,
        };
        let tx = self.sender();
        self.rt.spawn(async move {
            let cancel = bcl_kernel::loader::CancelToken::new();
            match bcl_kernel::skin_server::ensure_injector(&client, &cancel).await {
                Ok(_) => {
                    let _ = tx.send(Msg::Hint("离线皮肤组件已就绪".into()));
                }
                Err(e) => {
                    let _ = tx.send(Msg::Hint(format!("离线皮肤组件下载失败：{e}")));
                }
            }
        });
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
        match bcl_kernel::mods::install_from_files(&files, &inst.mods_dir()) {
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
        if bcl_kernel::crash::looks_like_crash(&text) {
            let report = bcl_kernel::crash::analyze(&text);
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
        let handle = self.rt.handle().clone();
        let title = "补全文件".to_string();
        self.begin_task(title.clone(), move |task: Task| {
            let _guard = handle.enter();
            let task_inner = task.clone();
            let title = title.clone();
            let inst = inst.clone();
            let client = client.clone();
            let opts = opts.clone();
            let tx = tx.clone();
            task.spawn(async move {
                let cancel = task_inner.cancel_token();
                let installer = Installer::new(client, opts);
                let result = installer.repair_instance(&inst, &task_inner, &cancel).await;
                let msg = match result {
                    Ok(()) => Msg::Done {
                        title,
                        result: Ok("补全完成".into()),
                    },
                    Err(e) => Msg::Done {
                        title,
                        result: Err(bcl_kernel::error::display_error(&e)),
                    },
                };
                let _ = tx.send(msg);
                Ok(())
            });
        });
    }

    /// 启动游戏。
    /// 为某个实例挑一个可用的 Java。
    ///
    /// 规则和 PCL 一致：设置里手动指定的优先；否则挑"满足要求里最低的"那个。
    /// 与 PCL 不同的是，**要求不满足时直接报错**，不退回高版本硬启动。
    fn pick_java(
        &self,
        inst: &bcl_kernel::instance::Instance,
        instance_java_override: &str,
    ) -> Result<bcl_kernel::java::JavaInstall, String> {
        let required = inst.java_major.max(1);

        // A3：版本级 Java 版本区间（PCL VersionArgumentJavaRange）
        let inst_range = inst.load_settings().get_string("VersionArgumentJavaRange");
        let range = if inst_range.trim().is_empty() {
            None
        } else {
            match bcl_kernel::javarange::VersionRange::parse(&inst_range) {
                Ok(r) => Some(r),
                Err(e) => {
                    return Err(format!(
                        "版本设置里的 Java 版本范围有误：{e}\n当前值：{inst_range}\n正确示例：[21.0, ) 或 [17.0.1, 25.0)"
                    ));
                }
            }
        };

        // A4：PCL 的 VersionArgumentJavaV2 四模式
        // 2 = 使用版本文件夹里的 Java（先扫 inst.dir）
        let java_mode = inst.load_settings().get_i64("VersionArgumentJavaV2", 0);
        if java_mode == 2 {
            for found in bcl_kernel::java::scan_root(&inst.dir, 3) {
                if let Ok(j) = tokio::task::block_in_place(|| {
                    self.rt.block_on(bcl_kernel::java::probe(&found))
                }) {
                    if j.major >= required {
                        return Ok(j);
                    }
                }
            }
            return Err(format!(
                "版本设置要求使用版本文件夹中的 Java，但 {} 里没有找到合适的 Java。",
                inst.dir.display()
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
                    return Err(format!(
                        "{} 需要 Java {}，但设置里指定的是 Java {}。\n\
                         请在「设置 · 启动」把 Java 改成自动选择，或安装 Java {}。",
                        inst.display_name(),
                        required,
                        j.major,
                        required
                    ));
                }
                if let Some(r) = &range {
                    if !r.contains(bcl_kernel::javarange::from_major(j.major)) {
                        return Err(format!(
                            "版本设置的 Java 范围是 {}，但指定的是 Java {}",
                            r.describe(),
                            j.major
                        ));
                    }
                }
                return Ok(j.clone());
            }
            // 指定的路径已经不存在了（换机器、删了 JDK）→ 退回自动选择，别拦着用户
            log::warn!("设置里指定的 Java 不存在：{explicit}");
        }

        let candidates: Vec<bcl_kernel::java::JavaInstall> = self
            .java_list
            .iter()
            .filter(|j| {
                range
                    .as_ref()
                    .map(|r| r.contains(bcl_kernel::javarange::from_major(j.major)))
                    .unwrap_or(true)
            })
            .cloned()
            .collect();
        if let Some(j) = bcl_kernel::java::select_best(&candidates, required) {
            return Ok(j.clone());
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
        Err(format!(
            "{} 需要 Java {} 或更高，{have}。\n\
             装一个 Java {} 之后，到「设置 · 启动」点「重新扫描」即可。",
            inst.display_name(),
            required,
            required
        ))
    }

    /// 自动下载并安装 Mojang 官方 Java 运行时（PCL 的 SelectOrDownloadJava）。
    pub fn auto_install_java(&mut self, required_major: i32) {
        if self
            .tasks
            .iter()
            .any(|j| j.is_active() && j.title == format!("安装 Java {required_major}"))
        {
            self.hint("该 Java 已在下载队列中");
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
        let handle = self.rt.handle().clone();
        let title = format!("安装 Java {required_major}");
        self.begin_task(title.clone(), move |task: Task| {
            let _guard = handle.enter();
            let task_inner = task.clone();
            let title = title.clone();
            let client = client.clone();
            let opts = opts.clone();
            let tx = tx.clone();
            task.spawn(async move {
                let cancel = task_inner.cancel_token();
                let result = async {
                    let components = bcl_kernel::jre::list_components(&client, &cancel).await?;
                    task_inner.set_message(format!("找到 {} 个 Java 组件", components.len()));
                    let chosen = bcl_kernel::jre::choose_component(&components, required_major)
                        .ok_or_else(|| {
                            anyhow::anyhow!(
                                "Mojang 没有提供 Java {required_major} 或更高版本，请手动安装后重新扫描"
                            )
                        })?;
                    task_inner.set_message(format!("下载 {}", chosen.display()));
                    bcl_kernel::jre::install_component(&client, &chosen, opts, &task_inner, &cancel)
                        .await
                }
                .await;
                let msg = match result {
                    Ok(j) => Msg::JavaInstalled(Box::new(j)),
                    Err(e) => Msg::Done {
                        title,
                        result: Err(bcl_kernel::error::display_error(&e)),
                    },
                };
                let _ = tx.send(msg);
                Ok(())
            });
        });
        self.launch_error = None;
        self.java_needed = None;
        self.log(format!("开始获取 Java {required_major} 运行时清单"));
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
        if inst.state != bcl_kernel::instance::InstanceState::Ready {
            self.hint_error(format!("{} 尚未就绪：{}", inst.id, inst.info));
            return;
        }

        // E8：按版本限制登录方式（PCL VersionServerLogin 五档）
        let login_mode = inst.load_settings().get_i64("VersionServerLogin", 0);
        let is_premium = self.auth.user_type == "msa" || self.auth.user_type == "mojang";
        let is_offline = self.auth.user_type == "legacy";
        let mismatch = match login_mode {
            1 => !is_premium,                         // 仅正版
            2 => !is_offline,                         // 仅离线
            3 | 4 => self.auth.user_type != "mojang", // 统一通行证 / 第三方
            _ => false,
        };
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
                if is_premium {
                    "正版"
                } else if is_offline {
                    "离线"
                } else {
                    "其它"
                }
            ));
            return;
        }

        // PCL McLaunchPrecheck：游戏路径不能含 ! 或 ;（老版 Forge 会炸）
        for path in [&inst.dir, &bcl_kernel::paths::PATHS.game] {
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
            Err(msg) => {
                self.log(format!("启动被阻止：{msg}"));
                self.java_needed = Some(inst.java_major.max(1));
                self.launch_error = Some(msg);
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
        let ctx = bcl_kernel::markers::MarkerContext {
            launcher_version: bcl_kernel::VERSION.into(),
            branch: "OpenSource".into(),
            user_name: self.auth.name.clone(),
            uuid: self.auth.uuid_dashed(),
            login_type: self.auth.user_type.clone(),
            version_id: inst.id.clone(),
            version_name: inst.display_name(),
            loader: inst.loader.name().into(),
            game_dir: bcl_kernel::paths::PATHS.game.to_string_lossy().to_string(),
            version_dir: inst.dir.to_string_lossy().to_string(),
            app_dir: bcl_kernel::paths::PATHS.base.to_string_lossy().to_string(),
            temp_dir: bcl_kernel::paths::PATHS.temp.to_string_lossy().to_string(),
            java_path: java.path.to_string_lossy().to_string(),
            variables: vars.clone(),
        };
        let settings_snapshot = self.settings.clone();
        let expand = |text: &str, quote: bool| {
            bcl_kernel::markers::replace(text, &ctx, Some(&settings_snapshot), &vars, quote)
        };
        let mut extra_jvm = split_args(&expand(
            &self.settings.get_string("LaunchArgumentJvm"),
            true,
        ));
        extra_jvm.extend(split_args(&expand(&inst_jvm, true)));
        let mut extra_game = split_args(&expand(
            &self.settings.get_string("LaunchArgumentGame"),
            true,
        ));
        extra_game.extend(split_args(&expand(&inst_game, true)));
        // 第三方登录的 javaagent / prefetched 参数（登录成功时才非空）
        if self.auth.user_type == "mojang" && !self.third_jvm_args.is_empty() {
            extra_jvm.extend(self.third_jvm_args.clone());
        }
        // 离线账号：把导入的皮肤通过本机皮肤服务交给游戏，否则只能显示默认皮肤
        if self.auth.user_type == "legacy" {
            let local = self.settings.get_string("LaunchLocalSkin");
            if !local.is_empty() {
                match std::fs::read(&local) {
                    Ok(bytes) if !bytes.is_empty() => {
                        let slim = bcl_kernel::auth::skin_model(&self.auth.uuid) == "Alex";
                        match bcl_kernel::skin_server::set_skin(
                            bytes,
                            &self.auth.name,
                            &self.auth.uuid,
                            slim,
                        ) {
                            Ok(url) => {
                                let jar = bcl_kernel::skin_server::injector_path();
                                if jar.exists() {
                                    extra_jvm
                                        .extend(bcl_kernel::skin_server::launch_args(&jar, &url));
                                    self.log("已注入本地皮肤服务，游戏内将显示导入的皮肤");
                                } else {
                                    self.prepare_skin_injector();
                                    self.hint("离线皮肤组件还在下载，本次启动游戏内是默认皮肤");
                                }
                            }
                            Err(e) => self.log(format!("本地皮肤服务启动失败：{e}")),
                        }
                    }
                    Ok(_) => {}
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
        // GC 策略：版本设置 1~5 对应全局 0~4，0 = 跟随全局
        let gc = if (1..=5).contains(&inst_gc) {
            bcl_kernel::launch::GcStrategy::from_i64(inst_gc - 1)
        } else if self.settings.get_bool("LaunchArgumentEnableGC") {
            bcl_kernel::launch::GcStrategy::from_i64(
                self.settings.get_i64("LaunchAdvanceGC").clamp(0, 4),
            )
        } else {
            bcl_kernel::launch::GcStrategy::None
        };
        // 内存分配：版本级固定值 > 全局设置（自动四阶段 / 自定义档位 / 固定 MB）
        let ram_mb = if inst_ram > 0 {
            inst_ram.max(512) as u32
        } else {
            match self.settings.get_i64("LaunchRamType") {
                0 => bcl_kernel::memory::recommend_mb(
                    &inst.dir,
                    inst.modable(),
                    inst.loader == bcl_kernel::instance::LoaderKind::OptiFine,
                ),
                1 => bcl_kernel::memory::manual_ram_mb(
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
            window_width: self.settings.get_i64("LaunchArgumentWindowWidth").max(320) as u32,
            window_height: self.settings.get_i64("LaunchArgumentWindowHeight").max(240) as u32,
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
                    bcl_kernel::error::display_error(&e)
                ));
                return;
            }
        };

        // 启动前自定义命令：先全局、后版本（PCL 版本命令不覆盖全局）
        for before in [before_global, before_instance] {
            if before.trim().is_empty() {
                continue;
            }
            match self.rt.block_on(launch::run_shell(&before, &inst.dir)) {
                Ok(()) => self.log(format!("已执行启动前命令：{before}")),
                Err(e) => {
                    self.launch_error = Some(format!(
                        "启动前命令失败：{}",
                        bcl_kernel::error::display_error(&e)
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
                self.running_instance = Some(inst.id.clone());
                self.music.on_game_start();
                // PCL LaunchArgumentVisible：0 立即关闭 / 2 隐藏退出后关闭 /
                // 3 隐藏退出后重开 / 4 最小化 / 5 保持不变
                let visible = self.settings.get_i64("LaunchArgumentVisible").clamp(0, 5);
                self.launcher_visible_mode = visible;
                if visible == 4 {
                    self.pending_minimize = true;
                } else if visible == 0 || visible == 2 || visible == 3 {
                    self.pending_hide = true;
                }
            }
            Err(e) => {
                let text = bcl_kernel::error::display_error(&e);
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
            }
            Msg::JavaInstalled(j) => {
                // 任务页显示完成结果，然后继续跑队列里的下一项
                let text = format!("已装好 {}", j.display());
                if let Some(job) = self
                    .tasks
                    .iter_mut()
                    .find(|t| t.is_active() && !t.is_queued() && t.title.starts_with("安装 Java"))
                {
                    job.result = Some(Ok(text.clone()));
                }
                self.pump_tasks();
                self.hint_success(format!("已装好 {}，正在重新扫描", j.display()));
                self.log(format!("Java 安装完成：{}", j.path.display()));
                // 关键修复：把刚装好的 Java 立刻加入列表，不等异步扫描。
                // 否则用户在「重新扫描」完成前点「启动游戏」仍然会报"没找到 Java"。
                if !self.java_list.iter().any(|x| x.home == j.home) {
                    self.java_list.push((*j).clone());
                    self.java_list.sort_by_key(|a| std::cmp::Reverse(a.major));
                }
                self.launch_error = None;
                self.java_needed = None;
                self.pending_relaunch_after_java = false;
                self.refresh_java();
                self.refresh_instances();
                self.hint("Java 已就绪，现在可以直接点「启动游戏」");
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
                // 新流程：预拉取的版本列表回来时，优先回填 flow_* 字段。
                if self.flow_loader_versions_loading {
                    self.flow_loader_versions_loading = false;
                    self.flow_loading_step = false;
                    self.flow_loader_pick = list.first().map(|v| v.version.clone());
                    self.flow_loader_versions = list.clone();
                    if list.is_empty() {
                        if let Some((base, kind)) = self.flow_loader_versions_for.as_ref() {
                            self.hint_error(format!("{} 没有适配 {} 的版本", kind.name(), base));
                        }
                    } else {
                        self.hint_success(format!(
                            "{} 有 {} 个版本可选",
                            self.flow_loader_kind.map(|k| k.name()).unwrap_or("加载器"),
                            list.len()
                        ));
                    }
                }
                // 兼容旧加载器面板（legacy loader_* 字段）。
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
                bcl_kernel::util::copy_to_clipboard(&info.user_code);
                if let Err(e) = bcl_kernel::util::open_url(&info.verification_uri) {
                    self.log(format!("打开授权页失败（已复制链接）：{e}"));
                    bcl_kernel::util::copy_to_clipboard(&info.verification_uri);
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
                    .set("LoginMsExpires", bcl_kernel::util::now_ms() + 86_400_000);
                self.settings.set("LoginType", "Ms".to_string());
                let _ = self.settings.save();
                self.auth = *info;
                self.refresh_skin();
                self.hint_success(format!("微软登录成功：{name}"));
            }
            Msg::MsRefreshed(info, refresh) => {
                self.settings.set("LoginMsRefresh", refresh);
                self.settings
                    .set("LoginMsAccess", info.access_token.clone());
                self.settings
                    .set("LoginMsExpires", bcl_kernel::util::now_ms() + 86_400_000);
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
            Msg::ResourceIcon(url, bytes) => {
                self.resource_icon_pending.push((url, bytes));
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
                // 导入本地皮肤之后，迟到的账号皮肤不能再覆盖预览
                if self.settings.get_string("LaunchLocalSkin").is_empty() {
                    self.skin_body_pending = Some(bytes);
                }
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
                self.request_resource_icons(&list);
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
            Msg::Done { title, result } => {
                // 拉取清单失败时不会收到 Msg::Manifest，这里必须复位，
                // 否则下载页会一直停在“正在获取版本列表”，也没法重试。
                self.manifest_loading = false;
                // 结果记到对应的队列项上，留在「任务」页供查看。
                // 只认同名的队列项：`load_manifest` 失败也会发 `Done`，但不在队列里。
                if let Some(i) = self
                    .tasks
                    .iter()
                    .position(|j| j.is_active() && j.title == title)
                {
                    self.tasks[i].result = Some(result.clone());
                }
                match &result {
                    Ok(text) => {
                        self.hint_success(format!("{title}：{text}"));
                        self.log(format!("[{title}] {text}"));
                    }
                    Err(e) => {
                        self.hint_error(format!("{title} 失败：{e}"));
                        self.log(format!("[{title}] 失败：{e}"));
                    }
                }
                if result.is_ok() {
                    self.refresh_instances();
                }
                self.pump_tasks();
            }
            Msg::Hint(text) => self.hint(text),
            Msg::Log(line) => self.log(line),
        }
    }

    fn poll_background(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            self.handle_msg(msg);
        }

        // 兜底：任务自己结束了却没收到 Msg::Done（比如被中断），补结果并推进队列
        let mut finished: Vec<(String, Result<String, String>)> = Vec::new();
        for job in self.tasks.iter_mut() {
            if job.result.is_none() && !job.is_queued() && job.task.state().is_done() {
                let state = job.task.state();
                let result = match state {
                    LoadState::Finished => Ok("已完成".into()),
                    LoadState::Canceled => Err("已取消".into()),
                    _ => Err(job.task.error().unwrap_or_else(|| "任务失败".into())),
                };
                job.result = Some(result.clone());
                finished.push((job.title.clone(), result));
            }
        }
        for (title, result) in finished {
            if let Err(e) = result {
                self.hint_error(format!("{title} 失败：{e}"));
            }
        }
        // 每帧都试一次：前一项真正结束（状态落定）后才放行下一项
        if self.tasks_busy() {
            self.pump_tasks();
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
                    && bcl_kernel::launch::looks_like_started(std::slice::from_ref(l))
                {
                    self.game_started = true;
                    self.log("游戏窗口已启动");
                    let t = self.settings.get_string("LaunchArgumentTitle");
                    if !t.trim().is_empty() {
                        // 动态改标题由游戏自己处理 --title，这里只记录
                        self.log(format!("窗口标题：{t}"));
                    }
                }
                self.log.push(l.clone());
            }
            if self.log.len() > 1000 {
                let excess = self.log.len() - 1000;
                self.log.drain(..excess);
            }

            if let Some(status) = exited {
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
                let after_ctx = bcl_kernel::markers::MarkerContext {
                    launcher_version: bcl_kernel::VERSION.into(),
                    branch: "OpenSource".into(),
                    user_name: self.auth.name.clone(),
                    uuid: self.auth.uuid_dashed(),
                    login_type: self.auth.user_type.clone(),
                    version_id: self.running_instance.clone().unwrap_or_default(),
                    ..Default::default()
                };
                let after = bcl_kernel::markers::replace(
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
                        .unwrap_or_else(|| bcl_kernel::paths::PATHS.game.clone());
                    let text = after.clone();
                    match self.rt.block_on(launch::run_shell(&text, &dir)) {
                        Ok(()) => self.log(format!("已执行启动后命令：{text}")),
                        Err(e) => self.hint_error(format!(
                            "启动后命令失败：{}",
                            bcl_kernel::error::display_error(&e)
                        )),
                    }
                }
                if status.success() {
                    self.hint_success("游戏已正常退出");
                } else {
                    self.hint_error(format!("游戏异常退出：{status}，正在分析日志"));
                    self.analyze_crash();
                }
                self.log(format!("游戏进程结束：{status}"));
                // PCL LaunchArgumentVisible：退出后按设置恢复 / 关闭启动器
                match self.launcher_visible_mode {
                    0 | 2 => self.pending_close = true,
                    3 => self.pending_restore = true,
                    _ => {}
                }
                self.launcher_visible_mode = 5;
                self.running_instance = None;
            }
        }
    }

    // -----------------------------------------------------------------------
    // 绘制
    // -----------------------------------------------------------------------

    /// 页面与窗口的底色（跟随「彩色背景」开关，对齐 PCL UiBackgroundColorful）。
    pub fn page_bg(&self, p: Palette) -> Color32 {
        if self.settings.get_bool("UiBackgroundColorful") {
            p.bg
        } else {
            Color32::from_gray(if self.dark { 24 } else { 245 })
        }
    }

    /// 是否有模态弹窗正在显示。
    ///
    /// 用来决定要不要铺遮罩、拦截背景点击、以及"点击外部关闭"。
    fn modal_open(&self) -> bool {
        self.dialog.is_some()
            || self.export_open
            || self.ms_device.is_some()
            || self.launch_error.is_some()
            || self.show_crash
    }

    /// 关闭最上层的弹窗（点击弹窗外的区域时调用）。
    ///
    /// 顺序与绘制顺序相反：后画的窗口在上层，所以先关 `dialog`。
    fn close_top_modal(&mut self) {
        if self.dialog.is_some() {
            self.dialog = None;
        } else if self.export_open {
            self.export_open = false;
        } else if self.ms_device.is_some() {
            self.ms_device = None;
            self.ms_status.clear();
        } else if self.launch_error.is_some() {
            self.launch_error = None;
            self.java_needed = None;
        } else {
            self.show_crash = false;
        }
    }

    /// 窗口四周留给阴影的透明边距。最大化 / 全屏时归零，
    /// 否则屏幕上会露出一圈透明缝隙。
    fn window_margin(&self, ctx: &egui::Context) -> f32 {
        let (maximized, fullscreen) = ctx.input(|i| {
            let vp = i.viewport();
            (
                vp.maximized.unwrap_or(false),
                vp.fullscreen.unwrap_or(false),
            )
        });
        if maximized || fullscreen {
            0.0
        } else {
            crate::window_effects::SHADOW_MARGIN
        }
    }

    /// 非 Windows 的边缘缩放。
    ///
    /// 窗口去掉了系统装饰，窗口管理器不知道边框在哪。阴影留白本来是透明、
    /// 不接收交互的，这里在留白里铺 8 个隐形热区（四角 + 四边），把缩放意图
    /// 交给系统：
    ///
    /// * Linux：发 [`egui::ViewportCommand::BeginResize`]，X11 走
    ///   `_NET_WM_MOVERESIZE`、Wayland 走 `xdg_toplevel.resize`，由窗口管理器
    ///   接管整个缩放过程（热区只需给出方向，拖动由 WM 跟踪）；
    /// * macOS：winit 的 `drag_resize_window` 返回 `NotSupported`，只能自己算
    ///   （见 [`App::macos_edge_resize`]）。
    ///
    /// Windows 走原生的 `WM_NCHITTEST`（见 `window_effects::set_hit_regions`），
    /// 不需要这层。
    #[cfg(not(windows))]
    fn edge_resize_zones(&mut self, ui: &mut egui::Ui, margin: f32) {
        use egui::viewport::ResizeDirection as Dir;
        use egui::CursorIcon;

        let ctx = ui.ctx().clone();
        if margin <= 0.0 {
            // 最大化 / 全屏：没有留白，也不该再有缩放热区
            #[cfg(target_os = "macos")]
            {
                self.edge_resize = None;
            }
            return;
        }

        let full = ui.max_rect();
        let t = (margin + 4.0)
            .min(full.width() / 3.0)
            .min(full.height() / 3.0)
            .max(1.0);
        let (l, top, r, b) = (full.left(), full.top(), full.right(), full.bottom());

        // 角优先于边：八个矩形互不重叠，避免同一位置两个热区抢事件
        let zones = [
            (
                Dir::NorthWest,
                Rect::from_min_max(Pos2::new(l, top), Pos2::new(l + t, top + t)),
                CursorIcon::ResizeNwSe,
            ),
            (
                Dir::NorthEast,
                Rect::from_min_max(Pos2::new(r - t, top), Pos2::new(r, top + t)),
                CursorIcon::ResizeNeSw,
            ),
            (
                Dir::SouthWest,
                Rect::from_min_max(Pos2::new(l, b - t), Pos2::new(l + t, b)),
                CursorIcon::ResizeNeSw,
            ),
            (
                Dir::SouthEast,
                Rect::from_min_max(Pos2::new(r - t, b - t), Pos2::new(r, b)),
                CursorIcon::ResizeNwSe,
            ),
            (
                Dir::North,
                Rect::from_min_max(Pos2::new(l + t, top), Pos2::new(r - t, top + t)),
                CursorIcon::ResizeVertical,
            ),
            (
                Dir::South,
                Rect::from_min_max(Pos2::new(l + t, b - t), Pos2::new(r - t, b)),
                CursorIcon::ResizeVertical,
            ),
            (
                Dir::West,
                Rect::from_min_max(Pos2::new(l, top + t), Pos2::new(l + t, b - t)),
                CursorIcon::ResizeHorizontal,
            ),
            (
                Dir::East,
                Rect::from_min_max(Pos2::new(r - t, top + t), Pos2::new(r, b - t)),
                CursorIcon::ResizeHorizontal,
            ),
        ];

        for (i, (direction, rect, cursor)) in zones.into_iter().enumerate() {
            let resp = ui.interact(
                rect,
                ui.scope_id().with(("edge_resize", i)),
                Sense::click_and_drag(),
            );
            if resp.hovered() {
                ctx.set_cursor_icon(cursor);
            }
            if resp.drag_started() {
                #[cfg(target_os = "macos")]
                {
                    let outer = ctx.input(|i| i.viewport().outer_rect);
                    let local = ctx.input(|i| i.pointer.interact_pos());
                    if let (Some(outer), Some(local)) = (outer, local) {
                        // 起手时的基准：之后每帧都从这两个值重算，不累加位移
                        self.edge_resize = Some(EdgeResize {
                            direction,
                            start_outer: outer,
                            start_pointer: outer.min + local.to_vec2(),
                        });
                    }
                }
                #[cfg(not(target_os = "macos"))]
                ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(direction));
            }
        }

        #[cfg(target_os = "macos")]
        {
            if ctx.input(|i| i.pointer.any_down()) {
                self.macos_edge_resize(&ctx);
            } else {
                self.edge_resize = None;
            }
        }
    }

    /// macOS 手动缩放：按「起手外框 + 指针位移」算新的窗口几何。
    ///
    /// 指针位置用「当前窗口外框左上角 + 窗口内坐标」还原成屏幕坐标，
    /// 因此窗口被我们移动之后基准不会漂移。
    #[cfg(target_os = "macos")]
    fn macos_edge_resize(&mut self, ctx: &egui::Context) {
        use egui::viewport::ResizeDirection as Dir;

        let Some(state) = self.edge_resize else {
            return;
        };
        // 只在本帧真的收到指针移动事件时才重算。
        //
        // 我们移动窗口之后，指针的「窗口内坐标」要等下一个鼠标事件才会更新；
        // 如果拿没更新的坐标（外加已经变过的窗口位置）去算，位移会被重复
        // 计入，指针静止时窗口也会自己往一侧漂。
        let moved = ctx.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, egui::Event::PointerMoved(_)))
        });
        if !moved {
            return;
        }

        let (outer, local) = ctx.input(|i| (i.viewport().outer_rect, i.pointer.interact_pos()));
        let (Some(outer), Some(local)) = (outer, local) else {
            return;
        };

        let delta = (outer.min + local.to_vec2()) - state.start_pointer;
        let west = matches!(state.direction, Dir::West | Dir::NorthWest | Dir::SouthWest);
        let east = matches!(state.direction, Dir::East | Dir::NorthEast | Dir::SouthEast);
        let north = matches!(
            state.direction,
            Dir::North | Dir::NorthWest | Dir::NorthEast
        );
        let south = matches!(
            state.direction,
            Dir::South | Dir::SouthWest | Dir::SouthEast
        );

        let mut rect = state.start_outer;
        if west {
            rect.min.x = state.start_outer.min.x + delta.x;
        }
        if east {
            rect.max.x = state.start_outer.max.x + delta.x;
        }
        if north {
            rect.min.y = state.start_outer.min.y + delta.y;
        }
        if south {
            rect.max.y = state.start_outer.max.y + delta.y;
        }

        // 与 main.rs 的 min_inner_size 一致
        let min = Vec2::new(860.0, 540.0);
        if rect.width() < min.x {
            if west {
                rect.min.x = rect.max.x - min.x;
            } else {
                rect.max.x = rect.min.x + min.x;
            }
        }
        if rect.height() < min.y {
            if north {
                rect.min.y = rect.max.y - min.y;
            } else {
                rect.max.y = rect.min.y + min.y;
            }
        }

        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(rect.min));
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(rect.size()));
        ctx.request_repaint();
    }

    /// 自绘窗口背景。
    ///
    /// 窗口本身是透明、无系统装饰的（`decorations(false)` + `transparent(true)`），
    /// 这里在最外圈预留 [`crate::window_effects::SHADOW_MARGIN`] 的透明边距，
    /// 先画自绘阴影、再铺圆角底色，圆角外的像素保持透明，由桌面透出来。
    /// 因此阴影与圆角都不依赖平台的窗口管理能力，三端表现一致。
    fn window_background(&self, ui: &mut egui::Ui, p: Palette) {
        let margin = self.window_margin(ui.ctx());
        let rect = ui.max_rect().shrink(margin);
        // 最大化时直角铺满，避免屏幕四角露出桌面
        let radius = if margin > 0.0 { WINDOW_CORNER } else { 0.0 };
        let bg = self.page_bg(p);
        let painter = ui.painter();
        if radius > 0.0 {
            // 阴影只画在我们预留的透明边距内，正好铺满窗口边缘
            widgets::window_shadow(painter, rect, radius, margin);
            widgets::squircle(painter, rect, radius, bg);
            widgets::squircle_stroke(
                painter,
                rect.shrink(0.5),
                radius - 0.5,
                1.0,
                theme::hairline(&p),
            );
        } else {
            painter.rect_filled(rect, 0.0, bg);
        }
    }

    /// 顶部栏：液态玻璃 + 固定搜索 + 窗口控制。
    fn top_bar(&mut self, ui: &mut egui::Ui, p: Palette) {
        let ctx = ui.ctx().clone();
        // 最大化 / 全屏时没有阴影留白，边缘也不该再有缩放热区
        let margin = self.window_margin(&ctx);

        egui::Panel::top("topbar")
            .exact_size(60.0)
            // 不填底色：背景统一由 window_background 画，避免盖住窗口圆角
            .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                left: theme::SPACE_12 as i8,
                right: theme::SPACE_12 as i8,
                top: 6,
                bottom: 6,
            }))
            .show(ui, |ui| {
                let size = egui::vec2(ui.available_width(), 48.0);
                widgets::glass_sized(ui, p, size, theme::SQUIRCLE_WINDOW, 0.0, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::SPACE_8;
                        // 本栏在屏幕上的矩形，用来发布原生命中区域
                        let bar_rect = ui.max_rect();
                        ui.add_space(theme::SPACE_12);
                        // G5：标题栏样式（无 / 默认 / 文本 / 图片）
                        match self.settings.get_i64("UiLogoType").clamp(0, 3) {
                            0 => {}
                            2 => {
                                let text = self.settings.get_string("UiLogoText");
                                // 标题过长会把搜索框和窗口按钮挤出可视区，先截断
                                let shown = if text.is_empty() {
                                    self.page.title().to_string()
                                } else {
                                    bcl_kernel::util::truncate(&text, 20)
                                };
                                ui.label(
                                    RichText::new(shown)
                                        .size(theme::FONT_SECTION)
                                        .strong()
                                        .color(p.text),
                                );
                            }
                            3 => {
                                // 图片标题栏：从配置目录加载 Logo.png
                                if let Some(tex) = self.logo_texture.as_ref() {
                                    ui.add(egui::Image::new(tex).max_height(24.0).max_width(48.0));
                                } else {
                                    // 不打印完整路径：路径很长时会顶掉右侧控件
                                    ui.label(
                                        RichText::new(format!(
                                            "{}（未找到 Logo.png）",
                                            self.page.title()
                                        ))
                                        .size(theme::FONT_BODY)
                                        .color(p.text),
                                    );
                                }
                            }
                            _ => {
                                // 品牌行：图标 → BCL → 界面名称。
                                // 后两者底边对齐，界面名称字号略小。
                                let icon_size = 24.0;
                                if let Some(tex) = self.logo_texture.as_ref() {
                                    ui.add(
                                        egui::Image::new(tex)
                                            .max_height(icon_size)
                                            .max_width(icon_size * 2.0),
                                    );
                                } else {
                                    // 没有 Logo.png 时回退成主色小方块 + 白色 B
                                    let (chip, _) = ui.allocate_exact_size(
                                        Vec2::splat(icon_size),
                                        Sense::hover(),
                                    );
                                    widgets::squircle(ui.painter(), chip, 8.0, p.primary);
                                    ui.painter().text(
                                        chip.center(),
                                        egui::Align2::CENTER_CENTER,
                                        "B",
                                        egui::FontId::proportional(theme::FONT_BODY),
                                        p.on_primary,
                                    );
                                }
                                ui.add_space(theme::SPACE_8);

                                let brand = ui.painter().layout_no_wrap(
                                    bcl_kernel::APP_NAME.to_string(),
                                    egui::FontId::proportional(theme::FONT_SECTION),
                                    p.text,
                                );
                                let name = ui.painter().layout_no_wrap(
                                    self.page.title().to_string(),
                                    egui::FontId::proportional(theme::FONT_CAPTION),
                                    p.text_dim,
                                );
                                let (brand_size, name_size) = (brand.size(), name.size());
                                let gap = theme::SPACE_8;
                                let block =
                                    Vec2::new(brand_size.x + gap + name_size.x, brand_size.y);
                                let (rect, _) = ui.allocate_exact_size(block, Sense::hover());
                                // 以同一底边摆放：小字视觉上与大字底部齐平
                                let bottom = rect.bottom();
                                ui.painter().galley(
                                    Pos2::new(rect.left(), bottom - brand_size.y),
                                    brand,
                                    p.text,
                                );
                                ui.painter().galley(
                                    Pos2::new(
                                        rect.left() + block.x - name_size.x,
                                        bottom - name_size.y,
                                    ),
                                    name,
                                    p.text_dim,
                                );
                            }
                        }

                        // 右侧控件从右往左排：窗口按钮贴在窗口边缘，
                        // 空间不足时先压缩搜索框，保证任何宽度下都不会被裁掉。
                        let music_visible =
                            self.settings.get_bool("UiMusic") && !self.music.all.is_empty();
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(12.0);
                            // 顺序按 Windows 习惯：最小化、最大化、关闭
                            if window_button(ui, p, WindowButton::Close) {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            if window_button(ui, p, WindowButton::Maximize) {
                                let maximized =
                                    ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                            }
                            if window_button(ui, p, WindowButton::Minimize) {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                            }

                            ui.add_space(theme::SPACE_8);
                            // 细分隔线：把「主题切换」和「窗口控制」分成两组
                            let (sep, _) =
                                ui.allocate_exact_size(Vec2::new(1.0, 18.0), Sense::hover());
                            ui.painter()
                                .rect_filled(sep, 0.5, p.text_faint.gamma_multiply(0.25));
                            ui.add_space(theme::SPACE_8);

                            let theme_icon = if self.dark {
                                theme::Icon::Sun
                            } else {
                                theme::Icon::Moon
                            };
                            let tip = if self.dark {
                                "切换到浅色模式"
                            } else {
                                "切换到深色模式"
                            };
                            if widgets::icon_button(ui, p, theme_icon, theme::BTN_H_SM)
                                .on_hover_text(tip)
                                .clicked()
                            {
                                self.dark = !self.dark;
                                self.settings.set("UiDarkMode", self.dark);
                                let _ = self.settings.save();
                                theme::apply_theme(ui.ctx(), self.dark);
                            }

                            // G4：背景音乐控制（暂停/恢复/下一曲）
                            if music_visible {
                                ui.add_space(theme::SPACE_8);
                                let icon = match self.music.state {
                                    bcl_kernel::music::MusicState::Playing => theme::Icon::Pause,
                                    bcl_kernel::music::MusicState::Paused => theme::Icon::Play,
                                    bcl_kernel::music::MusicState::Stopped => theme::Icon::Music,
                                };
                                let btn = widgets::icon_button(ui, p, icon, theme::BTN_H_SM);
                                if btn.clicked() {
                                    match self.music.state {
                                        bcl_kernel::music::MusicState::Playing => {
                                            self.music.pause()
                                        }
                                        bcl_kernel::music::MusicState::Paused => {
                                            self.music.resume()
                                        }
                                        bcl_kernel::music::MusicState::Stopped => {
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

                            ui.add_space(theme::SPACE_8);
                            // 搜索框自适应：下限 0，窄窗口时让位给固定窗口按钮，
                            // 不再以 120px 硬下限把右侧控件挤出玻璃栏。
                            let search_w =
                                (ui.available_width() - theme::SPACE_12).clamp(0.0, 300.0);
                            let resp = widgets::search_field(
                                ui,
                                p,
                                &mut self.palette_query,
                                "搜索页面、版本、服务器…",
                                search_w,
                            );
                            self.palette_open =
                                resp.has_focus() && !self.palette_query.trim().is_empty();

                            // 剩余的宽度全部作为标题栏拖动区
                            let drag_w = ui.available_width();
                            if drag_w > 4.0 {
                                let (_, drag_resp) = ui.allocate_exact_size(
                                    Vec2::new(drag_w, 44.0),
                                    Sense::click_and_drag(),
                                );
                                if drag_resp.drag_started() {
                                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                                }
                                if drag_resp.double_clicked() {
                                    let maximized =
                                        ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(
                                        !maximized,
                                    ));
                                }
                            }

                            // 无边框窗口系统不知道哪里能拖、哪里能缩放：把
                            // 标题栏拖动区与边缘缩放区按物理像素发布给窗口过程，
                            // `WM_NCHITTEST` 据此返回 HTCAPTION / HTLEFT 等。
                            let ppp = ctx.pixels_per_point();
                            let origin = ctx.content_rect().min;
                            let to_x = |x: f32| ((x - origin.x) * ppp).round() as i32;
                            let to_y = |y: f32| ((y - origin.y) * ppp).round() as i32;
                            let border = if margin > 0.0 {
                                // 可视边缘到阴影留白外沿之间的区域都给缩放，
                                // 再往里多给 4pt，鼠标不必精确压在 1px 上
                                ((margin + 4.0) * ppp).round() as i32
                            } else {
                                0
                            };
                            crate::window_effects::set_hit_regions(
                                // 从窗口可视边缘起算，留白与内边距也算标题栏
                                to_x(origin.x + margin),
                                to_y(origin.y + margin),
                                to_x(resp.rect.left() - 6.0),
                                to_y(bar_rect.top() + size.y),
                                border,
                            );
                        });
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
                        ui.label(
                            RichText::new("没有匹配项")
                                .size(theme::FONT_CAPTION)
                                .color(p.text_faint),
                        );
                    }
                    for (title, kind, page, idx) in &results {
                        // 结果行命中高度 >=28px，避免两行小字只有 16px 可点区域。
                        ui.set_min_height(28.0);
                        let resp = ui.horizontal(|ui| {
                            ui.label(RichText::new(title).size(theme::FONT_BODY).color(p.text));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(kind)
                                        .size(theme::FONT_CAPTION)
                                        .color(p.text_faint),
                                );
                            });
                        });
                        let resp = ui.interact(
                            resp.response.rect,
                            ui.scope_id().with(("palette-item", title)),
                            Sense::click(),
                        );
                        if resp.hovered() {
                            widgets::squircle(
                                ui.painter(),
                                resp.rect.expand2(Vec2::new(4.0, 2.0)),
                                theme::SQUIRCLE_SMALL,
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

    fn nav_rail(&mut self, ui: &mut egui::Ui, p: Palette) {
        egui::Panel::left("nav")
            .exact_size(208.0)
            .resizable(false)
            .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                left: theme::SPACE_12 as i8,
                right: theme::SPACE_8 as i8,
                top: 4,
                bottom: theme::SPACE_12 as i8,
            }))
            .show(ui, |ui| {
                let size = egui::vec2(ui.available_width(), ui.available_height());
                widgets::glass_sized(ui, p, size, theme::SQUIRCLE_WINDOW, 12.0, |ui| {
                    // 底部版本号固定，剩下的高度全给可滚动列表。
                    // 这里用显式矩形 + 子 UI 强制裁剪，而不是依赖流式布局的
                    // available_height：窗口压到最小时列表只会滚动，绝不
                    // 可能画到版本号上（跨平台一致，与 DPI 缩放无关）。
                    let area = ui.available_rect_before_wrap();
                    // 底部条带要比一行正文高得多：只留 22px 时版本号几乎贴着
                    // 最后一个导航项（居中后只剩 3~4px 缝）。
                    let footer_h = 36.0;
                    let list_rect = egui::Rect::from_min_max(
                        area.min,
                        egui::Pos2::new(area.max.x, (area.max.y - footer_h).max(area.min.y + 44.0)),
                    );
                    let footer_rect = egui::Rect::from_min_max(
                        egui::Pos2::new(area.min.x, list_rect.max.y),
                        area.max,
                    );

                    let mut list_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(list_rect)
                            .layout(egui::Layout::top_down(egui::Align::LEFT))
                            // 玻璃是事后自绘的，Frame 链上没有不透明 fill：
                            // 给子 UI 声明等效不透明底色（glass_solid），
                            // 侧栏滚动区原生渐隐的 bg_color 才能取到正确颜色。
                            .ui_stack_info(
                                egui::UiStackInfo::new(egui::UiKind::Frame)
                                    .with_frame(egui::Frame::NONE.fill(p.glass_solid)),
                            ),
                    );
                    // 子 UI 自带裁剪矩形：内容超出也只能在自己区域内滚
                    list_ui.set_clip_rect(list_rect);

                    // 侧栏很窄，用极细的浮动滚动条，避免压住功能文字
                    list_ui.spacing_mut().scroll.bar_width = 3.0;
                    list_ui.spacing_mut().scroll.floating = true;
                    list_ui.spacing_mut().scroll.bar_inner_margin = 2.0;
                    list_ui.spacing_mut().scroll.bar_outer_margin = 2.0;
                    // 统一的 8dp 行间距：行高 44 由 nav_item 保证，不再叠加额外 add_space。
                    list_ui.spacing_mut().item_spacing.y = theme::SPACE_8;

                    egui::ScrollArea::vertical()
                        .id_salt("nav_scroll")
                        .max_height(list_rect.height())
                        .auto_shrink([false, false])
                        .scroll_bar_visibility(
                            egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                        )
                        .show(&mut list_ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            for page in Page::ALL {
                                // G7：功能隐藏（PCL UiHiddenPage*），F12 临时恢复
                                let key = match page {
                                    Page::Download => "UiHiddenPageDownload",
                                    Page::Link => "UiHiddenPageLink",
                                    Page::Setup => "UiHiddenPageSetup",
                                    Page::Other => "UiHiddenPageOther",
                                    _ => "",
                                };
                                if !key.is_empty()
                                    && self.settings.get_bool(key)
                                    && !self.temp_show_hidden
                                {
                                    continue;
                                }
                                let resp = widgets::nav_item(
                                    ui,
                                    p,
                                    page.icon(),
                                    page.title(),
                                    self.page == page,
                                );
                                // 「任务」在跑时显示百分比角标（PCL 侧栏的任务提示）
                                if page == Page::Task {
                                    let running = self
                                        .tasks
                                        .iter()
                                        .find(|j| j.is_active() && !j.is_queued())
                                        .map(|j| j.task.progress());
                                    let badge = match running {
                                        Some(v) => format!("{:.0}%", v * 100.0),
                                        None if self.tasks_busy() => "排队".to_string(),
                                        None => String::new(),
                                    };
                                    if !badge.is_empty() {
                                        let galley = ui.painter().layout_no_wrap(
                                            badge,
                                            egui::FontId::proportional(theme::FONT_CAPTION),
                                            p.primary,
                                        );
                                        let pad = egui::vec2(6.0, 2.0);
                                        let size = galley.size() + pad * 2.0;
                                        // 与 nav_item 的 12px 内边距对齐，角标不再贴边。
                                        let center = Pos2::new(
                                            resp.rect.right() - theme::SPACE_12 - size.x / 2.0,
                                            resp.rect.center().y,
                                        );
                                        let pill = Rect::from_center_size(center, size);
                                        widgets::squircle(
                                            ui.painter(),
                                            pill,
                                            size.y / 2.0,
                                            p.primary_container,
                                        );
                                        ui.painter().galley(pill.min + pad, galley, p.primary);
                                    }
                                }
                                if resp.clicked() {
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
                            }
                        });

                    // 版本号绝对定位于列表下方的专属条带，不参与流式布局。
                    // 底线对齐而非居中：让与列表之间留出稳定的呼吸间距。
                    ui.painter().text(
                        egui::Pos2::new(footer_rect.left(), footer_rect.bottom() - 2.0),
                        egui::Align2::LEFT_BOTTOM,
                        format!("v{} · {}", bcl_kernel::VERSION, std::env::consts::OS),
                        egui::FontId::proportional(theme::FONT_CAPTION),
                        p.text_faint,
                    );
                    // 把整块区域标记为已占用，外框按面板尺寸收口
                    ui.allocate_rect(area, Sense::hover());
                });
            });
    }

    fn ms_login_window(&mut self, ctx: &egui::Context, p: Palette) {
        let Some(device) = self.ms_device.clone() else {
            return;
        };
        let mut open = true;
        let mut canvas = None;
        let shown = egui::Window::new("微软登录")
            .open(&mut open)
            .title_bar(false)
            .frame(widgets::dialog_frame(p))
            .collapsible(false)
            .resizable(false)
            .default_width(460.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                canvas = Some(widgets::DialogCanvas::begin(ui));
                ui.label(RichText::new("微软登录").size(16.0).strong().color(p.text));
                ui.add_space(8.0);
                ui.label(
                    RichText::new("在浏览器里输入下面的代码完成授权")
                        .size(13.0)
                        .color(p.text_dim),
                );
                ui.add_space(8.0);

                let (rect, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 52.0), Sense::hover());
                widgets::squircle(ui.painter(), rect, theme::SQUIRCLE_ITEM, p.primary_bg);
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    &device.user_code,
                    egui::FontId::proportional(26.0),
                    p.primary,
                );

                ui.add_space(8.0);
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
                        let _ = bcl_kernel::util::open_url(&device.verification_uri);
                    }
                    if widgets::ghost_button(ui, p, "复制代码").clicked() {
                        bcl_kernel::util::copy_to_clipboard(&device.user_code);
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
        if let (Some(canvas), Some(resp)) = (canvas, shown) {
            canvas.end(ctx, resp.response.rect, p);
        }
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
        let mut canvas = None;
        let shown = egui::Window::new("无法启动")
            .open(&mut open)
            .title_bar(false)
            .frame(widgets::dialog_frame(p))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                canvas = Some(widgets::DialogCanvas::begin(ui));
                ui.set_width(420.0);
                ui.horizontal(|ui| {
                    let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 5.0, p.danger);
                    ui.add_space(2.0);
                    ui.label(RichText::new("无法启动").size(16.0).strong().color(p.text));
                });
                ui.add_space(8.0);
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
                            self.auto_install_java(major);
                        }
                    }
                    if msg.contains("Java") && widgets::ghost_button(ui, p, "手动下载").clicked()
                    {
                        let _ =
                            bcl_kernel::util::open_url("https://adoptium.net/temurin/releases/");
                    }
                    if widgets::ghost_button(ui, p, "关闭").clicked() {
                        self.launch_error = None;
                        self.java_needed = None;
                    }
                });
            });
        if let (Some(canvas), Some(resp)) = (canvas, shown) {
            canvas.end(ctx, resp.response.rect, p);
        }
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
        let mut canvas = None;
        let shown = egui::Window::new("导出整合包")
            .open(&mut open)
            .title_bar(false)
            .frame(widgets::dialog_frame(p))
            .collapsible(false)
            .resizable(true)
            .default_size([520.0, 560.0])
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                canvas = Some(widgets::DialogCanvas::begin(ui));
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
                ui.add_space(8.0);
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
                        if ui
                            .checkbox(&mut selected, RichText::new(rule).size(11.5))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .changed()
                        {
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
                ui.add_space(8.0);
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
                                .save(&bcl_kernel::export::config_path(&inst.dir));
                            self.hint_success("已保存导出配置");
                        }
                    }
                    if widgets::ghost_button(ui, p, "关闭").clicked() {
                        self.export_open = false;
                    }
                });
            });
        if let (Some(canvas), Some(resp)) = (canvas, shown) {
            canvas.end(ctx, resp.response.rect, p);
        }
        if !open {
            self.export_open = false;
        }
    }

    /// G6：执行一个主页事件（PCL CustomEvent 的 BCL 子集）。
    pub fn run_home_event(&mut self, ev: bcl_kernel::homepage::HomeEvent) {
        use bcl_kernel::homepage::HomeEvent as E;
        match ev {
            E::OpenUrl(url) => {
                let _ = bcl_kernel::util::open_url(&url);
            }
            E::OpenPath(path) => {
                let _ = bcl_kernel::util::open_folder(std::path::Path::new(&path));
            }
            E::Copy(text) => {
                bcl_kernel::util::copy_to_clipboard(&text);
                self.hint("已复制");
            }
            E::SwitchPage(page) => {
                self.page = match page.as_str() {
                    "launch" => Page::Launch,
                    "instance" | "version" => Page::Instance,
                    "download" => Page::Download,
                    "task" => Page::Task,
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
                    bcl_kernel::homepage::HomePage::load_local(&bcl_kernel::paths::PATHS.appdata);
                self.hint("主页已刷新");
            }
            E::Hint(text) => self.hint(text),
            E::Help => {
                self.page = Page::Other;
                self.other_tab = OtherTab::Help;
                self.help_entries =
                    bcl_kernel::help::all_entries(&bcl_kernel::paths::PATHS.appdata, true);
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
                    let path = bcl_kernel::paths::PATHS.version_dir(&id);
                    match std::fs::remove_dir_all(&path) {
                        Ok(()) => {
                            self.hint(format!("已删除 {id}"));
                            self.refresh_instances();
                        }
                        Err(e) => self.hint_error(format!("删除失败：{e}")),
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
        let mut canvas = None;
        let shown = egui::Window::new("崩溃分析")
            .open(&mut open)
            .title_bar(false)
            .frame(widgets::dialog_frame(p))
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                canvas = Some(widgets::DialogCanvas::begin(ui));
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
                ui.add_space(8.0);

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

                ui.add_space(8.0);
                let java_problem = report
                    .primary()
                    .map(|f| f.kind == bcl_kernel::crash::CrashKind::JavaVersion)
                    .unwrap_or(false);
                ui.horizontal(|ui| {
                    if java_problem && widgets::primary_button(ui, p, "去设置换 Java").clicked()
                    {
                        self.page = Page::Setup;
                        self.setup_tab = SetupTab::Launch;
                        self.show_crash = false;
                    }
                    if widgets::ghost_button(ui, p, "复制报告").clicked() {
                        bcl_kernel::util::copy_to_clipboard(&report.to_text());
                        self.hint_success("报告已复制到剪贴板");
                    }
                    if widgets::ghost_button(ui, p, "保存到文件").clicked() {
                        let path = bcl_kernel::paths::PATHS.logs.join(format!(
                            "crash-{}.txt",
                            chrono::Local::now().format("%Y%m%d-%H%M%S")
                        ));
                        match report.save(&path) {
                            Ok(()) => self.hint_success(format!("已保存：{}", path.display())),
                            Err(e) => self.hint_error(format!("保存失败：{e}")),
                        }
                    }
                    if widgets::ghost_button(ui, p, "导出 zip 报告").clicked() {
                        let path = bcl_kernel::paths::PATHS.logs.join(format!(
                            "crash-report-{}.zip",
                            chrono::Local::now().format("%Y%m%d-%H%M%S")
                        ));
                        let inst_dir = self
                            .running_instance
                            .as_ref()
                            .and_then(|id| self.instances.iter().find(|i| &i.id == id))
                            .map(|i| i.dir.clone())
                            .or_else(|| self.current_instance().map(|i| i.dir.clone()));
                        match report.save_zip(&path, inst_dir.as_deref(), &self.log) {
                            Ok(()) => self.hint_success(format!("已导出：{}", path.display())),
                            Err(e) => self.hint_error(format!("导出失败：{e}")),
                        }
                    }
                    if widgets::ghost_button(ui, p, "关闭").clicked() {
                        self.show_crash = false;
                    }
                });
            });
        if let (Some(canvas), Some(resp)) = (canvas, shown) {
            canvas.end(ctx, resp.response.rect, p);
        }
        if !open {
            self.show_crash = false;
        }
    }

    fn draw_hints(&mut self, ctx: &egui::Context, p: Palette) {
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

        // 提示贴在圆角窗口的右下角，需要让出外圈的阴影留白
        let margin = self.window_margin(ctx);
        egui::Area::new(egui::Id::unique("hints"))
            .anchor(
                egui::Align2::RIGHT_BOTTOM,
                egui::vec2(-24.0 - margin, -14.0 - margin),
            )
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                for hint in &self.hints {
                    let color = hint.color(p);
                    widgets::row(
                        ui,
                        theme::SQUIRCLE_ITEM,
                        p.card,
                        color.gamma_multiply(0.4),
                        egui::Margin::symmetric(12, 8),
                        |ui| {
                            ui.horizontal(|ui| {
                                let (r, _) =
                                    ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                                ui.painter().circle_filled(r.center(), 3.5, color);
                                ui.add_space(2.0);
                                ui.label(RichText::new(&hint.text).size(12.5).color(p.text));
                            });
                        },
                    );
                    ui.add_space(4.0);
                }
            });
        ctx.request_repaint_after(std::time::Duration::from_millis(120));
    }
}

impl eframe::App for App {
    /// 透明清屏：窗口圆角以外的区域交给桌面。
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_background();

        // 本帧开始时弹窗是否已经开着。
        // 「点击外部关闭」只对上一帧就存在的弹窗生效，否则打开弹窗的那一次
        // 点击会在同一帧把它立刻关掉。
        let modal_was_open = self.modal_open();

        // PCL LaunchArgumentVisible：延迟到有 Context 的这一帧再发 viewport 命令
        let ctx = ui.ctx().clone();
        self.last_ctx = Some(ctx.clone());
        // 修复「所有输入框都不显示光标」：
        // 窗口创建时就已经是前台的情况下，winit 可能错过那一次 WM_SETFOCUS
        // （消息早于它注册窗口过程），内部焦点状态永远是 false；而 egui 只在
        // `input.focused == true` 时才绘制文本插入光标。
        // 这里在系统焦点确实在本窗口、而 egui 仍认为未聚焦时限次补投
        // `WM_KILLFOCUS` + `WM_SETFOCUS`，让 winit 的状态对齐并发出
        // `WindowEvent::Focused(true)`。非 Windows 平台是空实现。
        if self.hwnd != 0 && !ctx.input(|i| i.focused) {
            let now = ctx.input(|i| i.time);
            if self.focus_sync_attempts < 5 && now - self.focus_sync_at > 0.4 {
                self.focus_sync_at = now;
                self.focus_sync_attempts += 1;
                if crate::window_effects::ensure_focus_reported(self.hwnd) {
                    log::info!("焦点状态失步，已补投焦点消息");
                }
            }
        }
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
        let margin = self.window_margin(&ctx);

        // 窗口背景自绘：透明窗口下圆角外的像素保持透明
        self.window_background(ui, p);

        // 非 Windows 没有原生命中测试：在阴影留白里铺隐形热区补回边缘缩放
        #[cfg(not(windows))]
        self.edge_resize_zones(ui, margin);

        // winit 给无边框窗口在顶部留了 1px 非客户区（DWM 阴影用），
        // Win10 上会画成一条灰线；用窗口区域剪掉，最大化时恢复整窗
        #[cfg(windows)]
        {
            let size = ctx.content_rect().size();
            let ppp = ctx.pixels_per_point();
            crate::window_effects::sync_frame_region(
                self.hwnd,
                (size.x * ppp).round() as i32,
                (size.y * ppp).round() as i32,
                margin > 0.0,
            );
        }

        // 外圈留白只用来放阴影，所有内容都收进圆角矩形里
        let content = ui.max_rect().shrink(margin);
        let mut content_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(content)
                .layout(Layout::top_down(Align::Min)),
        );
        let ui = &mut content_ui;

        // 每帧采样一次下载速度，供仪表盘与任务页共用
        self.speed.sample(
            bcl_kernel::stats::DOWNLOAD.bytes(),
            bcl_kernel::util::now_ms(),
        );
        // 曲目播完自动切下一首
        self.music.tick();

        {
            let ctx = ui.ctx().clone();
            self.handle_dropped_files(&ctx);

            // 标题栏 Logo 解码（Logo.png）
            if let Some(bytes) = self.logo_pending.take() {
                match image::load_from_memory(&bytes) {
                    Ok(img) => {
                        let rgba = img.to_rgba8();
                        let size = [rgba.width() as usize, rgba.height() as usize];
                        let pixels = rgba.into_raw();
                        let color_image = egui::ColorImage::from_rgba_unmultiplied(size, &pixels);
                        self.logo_texture = Some(ctx.load_texture(
                            "title-logo",
                            color_image,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                    Err(e) => log::warn!("Logo.png 解码失败：{e}"),
                }
            }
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
            // 社区资源图标：后台只负责取字节，这里在 UI 线程解码成纹理。
            // 失败 / 非法图片直接跳过，结果行会画字母回退块。
            let pending = std::mem::take(&mut self.resource_icon_pending);
            for (url, bytes) in pending {
                let img = match image::load_from_memory(&bytes) {
                    Ok(img) => img.into_rgba8(),
                    Err(e) => {
                        log::debug!("资源图标解码失败 {url}：{e}");
                        continue;
                    }
                };
                // 结果行只画 36×36 的缩略图，限制解码后的像素数量以压住纹理内存。
                const ICON_SIZE: u32 = 64;
                let img = if img.width() > ICON_SIZE || img.height() > ICON_SIZE {
                    image::DynamicImage::ImageRgba8(img)
                        .thumbnail(ICON_SIZE, ICON_SIZE)
                        .into_rgba8()
                } else {
                    img
                };
                let size = [img.width() as usize, img.height() as usize];
                let pixels = img.into_raw();
                let color_image = egui::ColorImage::from_rgba_unmultiplied(size, &pixels);
                let texture = ctx.load_texture(
                    format!("resource-icon-{}", self.resource_icon_seq),
                    color_image,
                    egui::TextureOptions::LINEAR,
                );
                self.resource_icon_seq = self.resource_icon_seq.wrapping_add(1);
                if let Some(existing) = self.resource_icons.iter_mut().find(|i| i.url == url) {
                    existing.texture = texture;
                } else {
                    if self.resource_icons.len() >= RESOURCE_ICON_CACHE_CAP {
                        self.resource_icons.pop_front();
                    }
                    self.resource_icons
                        .push_back(CachedResourceIcon { url, texture });
                }
            }
        }

        // 面板必须先加，CentralPanel 才能拿到剩余空间
        self.top_bar(ui, p);
        self.nav_rail(ui, p);

        // 页面区域铺底色（内置滚动渐隐取的是 stack bg_color）。
        // 填充放在内容层而不是面板层：面板填充会一直铺到窗口边缘，
        // 把窗口右下角的圆角盖成直角；内容层离窗口边缘还有外边距，
        // 圆角始终由 window_background 决定。
        let page_bg = self.page_bg(p);
        egui::CentralPanel::default()
            // 四周留出统一的 PAGE_GAP（12）：
            // 左 6 + 导航栏右内边距 6 = 12；右 10 + 下方再收 2 = 12；
            // 上/下各 12。卡片与窗口边缘、卡片之间的留白完全一致。
            .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                left: 6,
                right: 10,
                top: 12,
                bottom: 12,
            }))
            .show(ui, |ui| {
                egui::Frame::NONE.fill(page_bg).show(ui, |ui| {
                    // G3：背景图（半透明叠加，不遮挡正文）
                    if let Some(tex) = &self.background_texture {
                        let rect = ui.max_rect();
                        let opacity = self.settings.get_i64("UiBackgroundOpacity").clamp(0, 1000)
                            as f32
                            / 1000.0;
                        let tint = egui::Color32::from_white_alpha((opacity * 90.0) as u8);
                        ui.painter().image(
                            tex.id(),
                            rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            tint,
                        );
                    }
                    // 右侧再收 2px：卡片描边正好落在裁剪边界上时会被削掉半像素
                    let mut page_rect = ui.available_rect_before_wrap();
                    page_rect.max.x -= 2.0;
                    // 页面切换：0.18s 淡入 + 8px 上浮（PCL 的页面过渡手感）
                    let now = ui.ctx().input(|i| i.time);
                    if self.page != self.last_page {
                        self.last_page = self.page;
                        self.page_anim_start = now;
                    }
                    let t = (((now - self.page_anim_start) / 0.18).clamp(0.0, 1.0)) as f32;
                    let ease = 1.0 - (1.0 - t).powi(3);
                    if t < 1.0 {
                        ui.ctx().request_repaint();
                    }
                    let draw_rect = page_rect.translate(Vec2::new(0.0, (1.0 - ease) * 8.0));

                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .layout(Layout::top_down(Align::Min))
                            .max_rect(draw_rect),
                        |ui| {
                            // 滑动过程中裁掉超出页面的部分，避免压到顶栏/底部面板
                            ui.set_clip_rect(page_rect);
                            ui.multiply_opacity(0.25 + 0.75 * ease);
                            match self.page {
                                Page::Dashboard => pages::dashboard::show(self, ui, p),
                                Page::Launch => pages::launch::show(self, ui, p),
                                Page::Instance => pages::instance::show(self, ui, p),
                                Page::Download => pages::download::show(self, ui, p),
                                Page::Task => pages::task::show(self, ui, p),
                                Page::Link => pages::link::show(self, ui, p),
                                Page::Setup => pages::setup::show(self, ui, p),
                                Page::Other => pages::other::show(self, ui, p),
                            }
                        },
                    );
                });
            });

        let ctx = ui.ctx().clone();
        if self.palette_open {
            // 搜索下拉按内容区定位，和顶栏搜索框对齐（外圈留白不算）
            let screen = ctx.content_rect().shrink(self.window_margin(&ctx));
            self.palette_overlay(&ctx, p, screen);
        } else if self.palette_query.trim().is_empty() {
            self.palette_open = false;
        }
        // 弹窗遮罩：压暗背景并吞掉落在弹窗外的点击。
        // 画在这里（页面之后、弹窗之前），弹窗自己在更高图层，不会被压暗。
        widgets::reset_dialog_rects(&ctx);
        if self.modal_open() {
            // content_ui 的 max_rect 已经是圆角窗口区域，直接用，不再二次内缩，
            // 否则窗口内侧会留出一圈没压暗的亮边。
            let rect = ui.max_rect();
            let radius = if margin > 0.0 { WINDOW_CORNER } else { 0.0 };
            // 遮罩注册在页面之后，按 egui 的命中规则（同层后注册优先），
            // 落在弹窗外的点击会被它吃掉，背景按钮不会再生效。
            widgets::dialog_backdrop(ui, rect, p, radius);
        }
        self.crash_window(&ctx, p);
        self.launch_error_window(&ctx, p);
        self.ms_login_window(&ctx, p);
        self.export_window(&ctx, p);
        self.generic_dialog(&ctx, p);
        // 「点击弹窗外部关闭」：直接读原始指针按下事件判断，
        // 不依赖命中测试与图层顺序（`Response::clicked` 在自定义窗口里
        // 可能因为命中被滚动区/标题栏抢走而拿不到）。
        if modal_was_open && self.modal_open() && ctx.input(|i| i.pointer.primary_pressed()) {
            let pressed_outside = ctx.input(|i| i.pointer.interact_pos()).is_some_and(|pos| {
                !widgets::dialog_rects(&ctx)
                    .iter()
                    .any(|rect| rect.contains(pos))
            });
            if pressed_outside {
                self.close_top_modal();
            }
        }
        self.draw_hints(&ctx, p);

        if self.tasks_busy() || self.game.is_some() {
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

// ---------------------------------------------------------------------------
// 小部件
// ---------------------------------------------------------------------------

enum WindowButton {
    Minimize,
    Maximize,
    Close,
}

fn window_button(ui: &mut egui::Ui, p: Palette, kind: WindowButton) -> bool {
    // 与行内小按钮同尺寸，避免窗口控制按钮小到难以点中
    let size = Vec2::splat(theme::BTN_H_SM);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let (hover, press) = widgets::hover_press(ui, &resp);

    // 悬停淡入底色、按下再压深一点并在内部收缩 1px；
    // 全部画在按钮自身矩形里，贴窗口右上角也不会被裁掉
    let draw = rect.shrink(press);
    let base = match kind {
        WindowButton::Close => p.danger,
        _ => p.card_hover,
    };
    let alpha = (255.0 * hover.max(press * 0.85)) as u8;
    if alpha > 0 {
        let bg = Color32::from_rgba_unmultiplied(
            (base.r() as f32 * (1.0 - 0.08 * press)) as u8,
            (base.g() as f32 * (1.0 - 0.08 * press)) as u8,
            (base.b() as f32 * (1.0 - 0.08 * press)) as u8,
            alpha,
        );
        widgets::squircle(ui.painter(), draw, theme::SQUIRCLE_SMALL, bg);
    }

    let mix = |a: Color32, b: Color32, t: f32| {
        let t = t.clamp(0.0, 1.0);
        Color32::from_rgba_unmultiplied(
            (a.r() as f32 * (1.0 - t) + b.r() as f32 * t) as u8,
            (a.g() as f32 * (1.0 - t) + b.g() as f32 * t) as u8,
            (a.b() as f32 * (1.0 - t) + b.b() as f32 * t) as u8,
            255,
        )
    };
    let color = if matches!(kind, WindowButton::Close) {
        mix(p.text_dim, Color32::WHITE, hover)
    } else {
        mix(p.text_dim, p.text, hover)
    };
    let stroke = egui::Stroke::new(1.3, color);
    let c = draw.center();
    // 按下时图标微微缩小，配合底色收缩形成"按进去"的手感
    let s = 4.5 * (1.0 - 0.12 * press);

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
) -> bcl_kernel::download::FileTask {
    bcl_kernel::download::FileTask::new(target.to_path_buf(), vec![update.url.clone()])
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
    let _ = bcl_kernel::util::write_atomic(&path, out);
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
}
