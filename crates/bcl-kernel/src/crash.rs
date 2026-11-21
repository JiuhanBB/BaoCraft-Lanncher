//! 崩溃分析 —— 对应 PCL 的 `ModCrash.vb`（`CrashAnalyzer`）。
//!
//! PCL 的做法是分三轮匹配：`AnalyzeCrit1/2/3`，逐层从日志里找特征串，
//! 最后拼成一段人话。这里把常见的崩溃模式整理成一张规则表。

use std::collections::BTreeSet;

/// 崩溃原因分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CrashKind {
    /// Java 虚拟机参数有误
    BadJvmArgs,
    /// Mod 文件被解压
    ExtractedMods,
    /// MixinBootstrap 缺失
    MixinBootstrapMissing,
    /// 内存不足
    OutOfMemory,
    /// 使用了 JDK 而不是 JRE
    UsingJdk,
    /// 显卡不支持 OpenGL
    NoOpenGl,
    /// 使用 OpenJ9
    OpenJ9,
    /// Java 版本过高
    JavaTooNew,
    /// Java 版本不兼容
    JavaVersion,
    /// Mod 名称包含特殊字符
    ModNameInvalid,
    /// 无法设置像素格式
    PixelFormat,
    /// 极短的程序输出
    ShortOutput,
    /// Intel 驱动导致 EXCEPTION_ACCESS_VIOLATION
    IntelDriver,
    /// AMD 驱动导致 EXCEPTION_ACCESS_VIOLATION
    AmdDriver,
    /// Nvidia 驱动导致 EXCEPTION_ACCESS_VIOLATION
    NvidiaDriver,
    /// 玩家手动触发调试崩溃
    ManualDebugCrash,
    /// 光影/资源包导致 OpenGL 1282
    OpenGl1282,
    /// 文件或内容校验失败
    SignerMismatch,
    /// 确定 Mod 导致游戏崩溃
    CertainMod,
    /// 怀疑 Mod 导致游戏崩溃
    SuspectMod,
    /// Mod 配置文件导致游戏崩溃
    ModConfig,
    /// ModMixin 失败
    ModMixin,
    /// Mod 加载器报错
    ModLoaderError,
    /// Mod 初始化失败
    ModInitFailed,
    /// OptiFine 导致无法加载世界
    OptiFineWorld,
    /// 特定方块导致崩溃
    CertainBlock,
    /// 特定实体导致崩溃
    CertainEntity,
    /// 材质过大或显卡配置不足
    TextureTooLarge,
    /// 没有可用的分析文件
    NoLog,
    /// 使用 32 位 Java
    Java32Bit,
    /// Mod 重复安装
    DuplicateMods,
    /// Mod 互不兼容
    IncompatibleMods,
    /// OptiFine 与 Forge 不兼容
    OptiFineForge,
    /// Fabric 报错
    FabricError,
    /// Fabric 报错并给出解决方案
    FabricSolution,
    /// Forge 报错
    ForgeError,
    /// 低版本 Forge 与高版本 Java 不兼容
    ForgeJavaTooNew,
    /// 版本 Json 中存在多个 Forge
    MultipleForge,
    /// 版本 Json 的 libraries 里有重复条目（模块路径重复）
    DuplicateLibrary,
    /// Mod 过多导致超出 ID 限制
    TooManyMods,
    /// NightConfig 的 Bug
    NightConfigBug,
    /// ShadersMod 与 OptiFine 同时安装
    ShadersModConflict,
    /// Forge 安装不完整
    IncompleteForge,
    /// Mod 需要 Java 11
    NeedJava11,
    /// Mod 缺少前置或 MC 版本错误
    MissingDependency,
    /// 显卡/OpenGL 一般性问题
    Graphics,
    /// 资源包错误
    ResourcePack,
    /// 存档损坏
    CorruptedWorld,
    /// 文件权限或占用
    Permission,
    /// 未知
    Unknown,
}

impl CrashKind {
    pub fn title(self) -> &'static str {
        match self {
            CrashKind::BadJvmArgs => "Java 虚拟机参数有误",
            CrashKind::ExtractedMods => "Mod 文件被解压",
            CrashKind::MixinBootstrapMissing => "MixinBootstrap 缺失",
            CrashKind::OutOfMemory => "内存不足",
            CrashKind::UsingJdk => "使用的是 JDK 而非 JRE",
            CrashKind::NoOpenGl => "显卡不支持 OpenGL",
            CrashKind::OpenJ9 => "使用了 OpenJ9",
            CrashKind::JavaTooNew => "Java 版本过高",
            CrashKind::JavaVersion => "Java 版本不兼容",
            CrashKind::ModNameInvalid => "Mod 名称包含特殊字符",
            CrashKind::PixelFormat => "显卡驱动无法设置像素格式",
            CrashKind::ShortOutput => "程序输出极短（多半是启动立即失败）",
            CrashKind::IntelDriver => "Intel 驱动导致 EXCEPTION_ACCESS_VIOLATION",
            CrashKind::AmdDriver => "AMD 驱动导致 EXCEPTION_ACCESS_VIOLATION",
            CrashKind::NvidiaDriver => "Nvidia 驱动导致 EXCEPTION_ACCESS_VIOLATION",
            CrashKind::ManualDebugCrash => "玩家手动触发了调试崩溃",
            CrashKind::OpenGl1282 => "光影或资源包导致 OpenGL 1282 错误",
            CrashKind::SignerMismatch => "文件或内容校验失败",
            CrashKind::CertainMod => "确定是某个 Mod 导致崩溃",
            CrashKind::SuspectMod => "疑似某个 Mod 导致崩溃",
            CrashKind::ModConfig => "Mod 配置文件导致崩溃",
            CrashKind::ModMixin => "Mod 的 Mixin 注入失败",
            CrashKind::ModLoaderError => "Mod 加载器报错",
            CrashKind::ModInitFailed => "Mod 初始化失败",
            CrashKind::OptiFineWorld => "OptiFine 导致无法加载世界",
            CrashKind::CertainBlock => "特定方块导致崩溃",
            CrashKind::CertainEntity => "特定实体导致崩溃",
            CrashKind::TextureTooLarge => "材质过大或显卡配置不足",
            CrashKind::NoLog => "没有可用的分析文件",
            CrashKind::Java32Bit => "使用 32 位 Java，无法分配足够内存",
            CrashKind::DuplicateMods => "Mod 重复安装",
            CrashKind::IncompatibleMods => "Mod 互不兼容",
            CrashKind::OptiFineForge => "OptiFine 与 Forge 不兼容",
            CrashKind::FabricError => "Fabric 报错",
            CrashKind::FabricSolution => "Fabric 报错（日志里已给出解决方案）",
            CrashKind::ForgeError => "Forge 报错",
            CrashKind::ForgeJavaTooNew => "低版本 Forge 与高版本 Java 不兼容",
            CrashKind::MultipleForge => "版本 JSON 里存在多个 Forge",
            CrashKind::DuplicateLibrary => "启动库重复（版本 JSON 的 libraries 有重复项）",
            CrashKind::TooManyMods => "Mod 过多，超出 ID 限制",
            CrashKind::NightConfigBug => "NightConfig 的 Bug",
            CrashKind::ShadersModConflict => "ShadersMod 与 OptiFine 同时安装",
            CrashKind::IncompleteForge => "Forge 安装不完整",
            CrashKind::NeedJava11 => "该 Mod 需要 Java 11",
            CrashKind::MissingDependency => "缺少前置 Mod 或 MC 版本不对",
            CrashKind::Graphics => "显卡驱动或 OpenGL 问题",
            CrashKind::ResourcePack => "资源包错误",
            CrashKind::CorruptedWorld => "存档损坏",
            CrashKind::Permission => "文件权限或占用",
            CrashKind::Unknown => "未知原因",
        }
    }

    pub fn advice(self) -> &'static str {
        match self {
            CrashKind::BadJvmArgs => "检查自定义 JVM 参数里是否有拼错或多余的选项。",
            CrashKind::ExtractedMods => "把被解压开的 Mod 文件夹删掉，只保留 .jar 文件。",
            CrashKind::MixinBootstrapMissing => {
                "安装 MixinBootstrap 前置，或改用自带它的加载器版本。"
            }
            CrashKind::OutOfMemory => "调大内存分配，或减少同时加载的模组。",
            CrashKind::UsingJdk => "换成 JRE 而不是 JDK；或更新加载器版本。",
            CrashKind::NoOpenGl => "更新显卡驱动；确认不是远程桌面/虚拟机环境。",
            CrashKind::OpenJ9 => "OpenJ9 不被 Minecraft 支持，请换 HotSpot 版 Java。",
            CrashKind::JavaTooNew => "换用更低的 Java（日志里会写需要的版本）。",
            CrashKind::JavaVersion => "换成游戏要求的 Java 版本。",
            CrashKind::ModNameInvalid => "把 Mod 文件名里的空格/中文/特殊符号去掉再试。",
            CrashKind::PixelFormat => "更新显卡驱动；或在远程桌面外运行。",
            CrashKind::ShortOutput => "查看完整启动日志，通常是 Java 路径或参数有问题。",
            CrashKind::IntelDriver => "更新 Intel 显卡驱动（这是已知的官方 Bug）。",
            CrashKind::AmdDriver => "更新 AMD 显卡驱动（这是已知的官方 Bug）。",
            CrashKind::NvidiaDriver => "更新 Nvidia 显卡驱动（这是已知的官方 Bug）。",
            CrashKind::ManualDebugCrash => "这是手动触发的调试崩溃（F3+C），不是真的出错。",
            CrashKind::OpenGl1282 => "移除可疑光影/资源包，或降低分辨率与画质。",
            CrashKind::SignerMismatch => "删掉冲突的重复 jar，或重新下载该 Mod。",
            CrashKind::CertainMod => "日志已点名该 Mod，先禁用它。",
            CrashKind::SuspectMod => "逐个禁用日志里提到的 Mod 定位问题。",
            CrashKind::ModConfig => "删除该 Mod 的配置文件让它重新生成。",
            CrashKind::ModMixin => "更新该 Mod；仍失败就暂时移除。",
            CrashKind::ModLoaderError => "更新加载器与所有前置，再试一次。",
            CrashKind::ModInitFailed => "查看该 Mod 的依赖是否装全。",
            CrashKind::OptiFineWorld => "移除 OptiFine 或换用其他版本。",
            CrashKind::CertainBlock => "定位这个方块所属的 Mod 并禁用。",
            CrashKind::CertainEntity => "定位这个实体所属的 Mod 并禁用。",
            CrashKind::TextureTooLarge => "降低材质分辨率或分配更多显存。",
            CrashKind::NoLog => "确认游戏目录下有 logs/ 与 crash-reports/。",
            CrashKind::Java32Bit => "换成 64 位 Java，并把内存调到 4G 以上。",
            CrashKind::DuplicateMods => "删掉重复的 Mod 文件（日志里列出了文件名）。",
            CrashKind::IncompatibleMods => "按日志提示移除冲突的 Mod 之一。",
            CrashKind::OptiFineForge => "OptiFine 与当前 Forge 版本不匹配，换对应版本。",
            CrashKind::FabricError => "按日志提示更新 Fabric API 或相关 Mod。",
            CrashKind::FabricSolution => "日志已经给出解决方案，照着做即可。",
            CrashKind::ForgeError => "重装 Forge 或更新到匹配版本。",
            CrashKind::ForgeJavaTooNew => "给这个 Forge 版本配更低版本的 Java。",
            CrashKind::MultipleForge => "删除版本 JSON 里重复的 Forge 条目，或重装版本。",
            CrashKind::DuplicateLibrary => "删除版本 JSON 里 libraries 数组中的重复条目（日志里会写出重复的 jar），或让启动器重新生成该版本 JSON。",
            CrashKind::TooManyMods => "减少 Mod 数量，或安装 JEID/类似修复 Mod。",
            CrashKind::NightConfigBug => "更新该 Mod 的 NightConfig 依赖。",
            CrashKind::ShadersModConflict => "OptiFine 自带光影，删掉 ShadersMod。",
            CrashKind::IncompleteForge => "重装 Forge（libraries 目录不完整）。",
            CrashKind::NeedJava11 => "换成 Java 11 或更高。",
            CrashKind::MissingDependency => "安装日志里提示缺失的前置模组。",
            CrashKind::Graphics => {
                "更新显卡驱动；必要时加 -Dorg.lwjgl.opengl.Display.allowSoftwareOpenGL=true。"
            }
            CrashKind::ResourcePack => "移除最近添加的资源包或数据包。",
            CrashKind::CorruptedWorld => "备份后尝试修复存档，或新建世界。",
            CrashKind::Permission => "检查游戏目录读写权限，关闭占用文件的程序。",
            CrashKind::Unknown => "把完整日志发到社区求助。",
        }
    }
}

/// 一条分析结论。
#[derive(Debug, Clone)]
pub struct Finding {
    pub kind: CrashKind,
    /// 命中的证据行。
    pub evidence: Vec<String>,
    /// 涉及的模组名。
    pub mods: Vec<String>,
}

/// 分析结果。
#[derive(Debug, Clone, Default)]
pub struct CrashReport {
    pub findings: Vec<Finding>,
    /// 从日志里抽出的模组列表。
    pub mods: Vec<String>,
    /// 是否是崩溃（而不是正常退出）。
    pub is_crash: bool,
    /// 日志要求的 Java 主版本（如 17/21）；有了它 UI 才能直接提供「安装 Java X」。
    pub java_needed: Option<i32>,
}

impl CrashReport {
    /// 主要结论（第一条）。
    pub fn primary(&self) -> Option<&Finding> {
        self.findings.first()
    }

    /// 把分析结果写成报告文件（对标 PCL 的 `CrashAnalyzer.Output`）。
    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        self.save_filtered(path, None, None)
    }

    /// 保存分析报告，并按 [`crate::privacy::sanitize`] 脱敏令牌与用户名。
    pub fn save_filtered(
        &self,
        path: &std::path::Path,
        token: Option<&str>,
        uuid: Option<&str>,
    ) -> std::io::Result<()> {
        let mut text = String::new();
        text.push_str("==== BCL 崩溃分析报告 ====\n");
        text.push_str(&format!(
            "生成时间：{}\n\n",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
        ));
        text.push_str(&crate::privacy::sanitize(&self.to_text(), token, uuid));
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, text)
    }

    /// 导出 zip 错误报告（PCL 的「导出错误报告」zip）。
    ///
    /// 包含：分析报告、游戏日志 latest.log、崩溃报告目录里最新的 txt、
    /// 以及启动器运行日志。所有条目都做路径清理，避免绝对路径写进 zip。
    pub fn save_zip(
        &self,
        path: &std::path::Path,
        instance_dir: Option<&std::path::Path>,
        launcher_logs: &[String],
    ) -> std::io::Result<()> {
        self.save_zip_filtered(path, instance_dir, launcher_logs, None, None)
    }

    /// 同 [`Self::save_zip`]，但把所有文本先做脱敏（分享给别人时用）。
    pub fn save_zip_filtered(
        &self,
        path: &std::path::Path,
        instance_dir: Option<&std::path::Path>,
        launcher_logs: &[String],
        token: Option<&str>,
        uuid: Option<&str>,
    ) -> std::io::Result<()> {
        use std::io::Write;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = std::fs::File::create(path)?;
        let mut zip = zip::ZipWriter::new(file);
        let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);

        let mut report = String::from("==== BCL 崩溃分析报告 ====\n");
        report.push_str(&format!(
            "生成时间：{}\n\n",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
        ));
        report.push_str(&crate::privacy::sanitize(&self.to_text(), token, uuid));
        zip.start_file("crash-report.txt", opts)?;
        zip.write_all(report.as_bytes())?;

        // 已加载模组清单（分享报告时对方能直接看到装了什么）
        if !self.mods.is_empty() {
            zip.start_file("mods.txt", opts)?;
            let list = format!("共 {} 个模组：\n{}", self.mods.len(), self.mods.join("\n"));
            zip.write_all(list.as_bytes())?;
        }

        if !launcher_logs.is_empty() {
            zip.start_file("launcher.log", opts)?;
            let logs = crate::privacy::sanitize(&launcher_logs.join("\n"), token, uuid);
            zip.write_all(logs.as_bytes())?;
        }

        if let Some(dir) = instance_dir {
            // 游戏日志
            for (src, name) in [
                (dir.join("logs").join("latest.log"), "logs/latest.log"),
                (dir.join("logs").join("debug.log"), "logs/debug.log"),
            ] {
                if let Ok(data) = std::fs::read(&src) {
                    zip.start_file(name, opts)?;
                    // 游戏日志同样可能带令牌/路径，一并脱敏
                    let text =
                        crate::privacy::sanitize(&String::from_utf8_lossy(&data), token, uuid);
                    zip.write_all(text.as_bytes())?;
                }
            }
            // hs_err（JVM 原生崩溃）—— 分享给别人时这份最有用
            for (i, p) in find_hs_err_logs(dir).into_iter().take(2).enumerate() {
                if let Ok(data) = std::fs::read(&p) {
                    let name = p
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("hs_err.log");
                    zip.start_file(format!("hs_err/{i}-{name}"), opts)?;
                    let text =
                        crate::privacy::sanitize(&String::from_utf8_lossy(&data), token, uuid);
                    zip.write_all(text.as_bytes())?;
                }
            }

            // 最新的 3 个崩溃报告
            let crash_dir = dir.join("crash-reports");
            if let Ok(rd) = std::fs::read_dir(&crash_dir) {
                let mut files: Vec<(std::time::SystemTime, std::path::PathBuf)> = rd
                    .flatten()
                    .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("txt"))
                    .filter_map(|e| {
                        e.metadata()
                            .ok()
                            .and_then(|m| m.modified().ok())
                            .map(|t| (t, e.path()))
                    })
                    .collect();
                files.sort_by_key(|a| std::cmp::Reverse(a.0));
                for (i, (_, p)) in files.into_iter().take(3).enumerate() {
                    if let Ok(data) = std::fs::read(&p) {
                        let name = p
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("crash.txt");
                        zip.start_file(format!("crash-reports/{i}-{name}"), opts)?;
                        let text =
                            crate::privacy::sanitize(&String::from_utf8_lossy(&data), token, uuid);
                        zip.write_all(text.as_bytes())?;
                    }
                }
            }
        }
        zip.finish()?;
        Ok(())
    }

    /// 生成一段可读的报告。
    pub fn to_text(&self) -> String {
        if !self.is_crash {
            return "日志中没有发现崩溃迹象。".to_string();
        }
        let mut out = String::new();
        // 注意：analyze() 定位不到时会塞一条 kind = Unknown 的空结论，
        // 所以"没有结论"要按「全部都是 Unknown」判断，不能只看 is_empty()。
        let all_unknown = self.findings.iter().all(|f| f.kind == CrashKind::Unknown);
        if self.findings.is_empty() || all_unknown {
            // 定位不到原因时也要给可执行的动作，而不是一句"不知道"
            out.push_str("未能定位具体原因。可以按顺序试：\n");
            for tip in [
                "把「版本设置 → 启动」里的内存调到 2–4 GB（太小会 OOM，太大会分配失败）",
                "暂时把 mods 目录改名再启动，确认是不是模组冲突",
                "更新显卡驱动；整合包用户确认用的是整合包自带的 Java",
                "点「导出错误报告」把结果发到社区或整合包作者处求助",
            ] {
                out.push_str(&format!("   - {tip}\n"));
            }
        } else {
            for (i, f) in self.findings.iter().enumerate() {
                out.push_str(&format!("{}. {}\n", i + 1, f.kind.title()));
                out.push_str(&format!("   建议：{}\n", f.kind.advice()));
                if f.kind == CrashKind::JavaVersion {
                    if let Some(major) = self.java_needed {
                        out.push_str(&format!(
                            "   这段日志需要 Java {}（class file version {}）\n",
                            major,
                            major + 44
                        ));
                    }
                }
                if !f.mods.is_empty() {
                    out.push_str(&format!("   相关模组：{}\n", f.mods.join(", ")));
                }
                for line in f.evidence.iter().take(3) {
                    out.push_str(&format!("   > {}\n", line.trim()));
                }
            }
        }
        if !self.mods.is_empty() {
            out.push_str(&format!(
                "\n已加载模组（{} 个）：{}\n",
                self.mods.len(),
                self.mods.join(", ")
            ));
        }
        out
    }
}

/// 规则表：特征串 → 结论。
struct Rule {
    kind: CrashKind,
    patterns: &'static [&'static str],
}

/// 规则表：逐条对应 PCL `ModCrash.vb` 的 `AnalyzeCrit1/2/3`。
///
/// 顺序即优先级（PCL 也是「先命中先返回」的语义）。
const RULES: &[Rule] = &[
    Rule { kind: CrashKind::BadJvmArgs, patterns: &["Unrecognized option:", "Error: Could not create the Java Virtual Machine", "Error occurred during initialization of VM"] },
    Rule { kind: CrashKind::ExtractedMods, patterns: &[
        "The directories below appear to be extracted jar files. Fix this before you continue.",
        "Extracted mod jars found, loading will NOT continue",
    ] },
    Rule { kind: CrashKind::MixinBootstrapMissing, patterns: &["java.lang.ClassNotFoundException: org.spongepowered.asm.launch.MixinTweaker"] },
    Rule { kind: CrashKind::ManualDebugCrash, patterns: &["Manually triggered debug crash"] },
    Rule { kind: CrashKind::UsingJdk, patterns: &["java.lang.ClassCastException: java.base/jdk", "java.lang.ClassCastException: class jdk."] },
    Rule { kind: CrashKind::OpenJ9, patterns: &["Open J9 is not supported", "OpenJ9 is incompatible", ".J9VMInternals."] },
    Rule { kind: CrashKind::NoOpenGl, patterns: &["The driver does not appear to support OpenGL"] },
    Rule { kind: CrashKind::PixelFormat, patterns: &["Couldn't set pixel format"] },
    Rule { kind: CrashKind::OpenGl1282, patterns: &["1282: Invalid operation"] },
    Rule { kind: CrashKind::TextureTooLarge, patterns: &["Maybe try a lower resolution resourcepack?"] },
    Rule { kind: CrashKind::SignerMismatch, patterns: &["signer information does not match signer information of other classes in the same package"] },
    Rule { kind: CrashKind::JavaTooNew, patterns: &[
        "Unable to make protected final java.lang.Class java.lang.ClassLoader.defineClass",
        "java.lang.NoSuchFieldException: ucp",
        "because module java.base does not export",
        "java.lang.ClassNotFoundException: jdk.nashorn.api.scripting.NashornScriptEngineFactory",
        "java.lang.ClassNotFoundException: java.lang.invoke.LambdaMetafactory",
    ] },
    Rule { kind: CrashKind::Java32Bit, patterns: &["Invalid maximum heap size", "for 1048576KB object heap"] },
    Rule { kind: CrashKind::OutOfMemory, patterns: &[
        "java.lang.OutOfMemoryError",
        "GC overhead limit exceeded",
        "an out of memory error",
        "There is insufficient memory for the Java Runtime",
        "Could not reserve enough space for object heap",
        "The system is out of physical RAM or swap space",
        "Out of Memory Error",
    ] },
    Rule { kind: CrashKind::OptiFineForge, patterns: &[
        "java.lang.NoSuchMethodError: 'void net.minecraft.client.renderer.texture.SpriteContents.<init>",
        "java.lang.NoSuchMethodError: 'java.lang.String com.mojang.blaze3d.systems.RenderSystem.getBackendDescription",
        "java.lang.NoSuchMethodError: 'void net.minecraft.client.renderer.block.model.BakedQuad.<init>",
        "java.lang.NoSuchMethodError: 'void net.minecraftforge.client.gui.overlay.ForgeGui.renderSelectedItemName",
        "java.lang.NoSuchMethodError: 'void net.minecraft.server.level.DistanceManager",
        "java.lang.NoSuchMethodError: 'net.minecraft.network.chat.FormattedText net.minecraft.client.gui.Font.ellipsize",
    ] },
    Rule { kind: CrashKind::ShadersModConflict, patterns: &["java.lang.RuntimeException: Shaders Mod detected. Please remove it, OptiFine has built-in support for shaders."] },
    Rule { kind: CrashKind::ForgeJavaTooNew, patterns: &[
        "java.lang.NoSuchMethodError: sun.security.util.ManifestEntryVerifier",
        "java.lang.NoSuchMethodError: 'void sun.security.util.ManifestEntryVerifier",
    ] },
    Rule { kind: CrashKind::MultipleForge, patterns: &["Found multiple arguments for option fml.forgeVersion, but you asked for only one"] },
    Rule { kind: CrashKind::DuplicateLibrary, patterns: &[
        "java.lang.IllegalStateException: Duplicate key ",
        "cpw.mods.niofs.union.UnionFileSystem",
    ] },
    Rule { kind: CrashKind::IncompleteForge, patterns: &[
        "Cannot find launch target fmlclient, unable to launch",
        "Invalid paths argument, contained no existing paths",
    ] },
    Rule { kind: CrashKind::ModNameInvalid, patterns: &["Invalid module name: '' is not a Java identifier"] },
    Rule { kind: CrashKind::NeedJava11, patterns: &[
        "has been compiled by a more recent version of the Java Runtime (class file version 55.0)",
        "java.lang.NoSuchMethodException: no such method: sun.misc.Unsafe.defineAnonymousClass",
        "The requested compatibility level JAVA_11 could not be set",
    ] },
    Rule { kind: CrashKind::NightConfigBug, patterns: &["com.electronwill.nightconfig.core.io.ParsingException: Not enough data available"] },
    Rule { kind: CrashKind::OptiFineWorld, patterns: &["java.lang.NoSuchMethodError: net.minecraft.world.server.ChunkManager$ProxyTicketManager.shouldForceTicks"] },
    Rule { kind: CrashKind::TooManyMods, patterns: &["maximum id range exceeded", "Index out of bounds for registry"] },
    Rule { kind: CrashKind::DuplicateMods, patterns: &[
        "DuplicateModsFoundException",
        "Found a duplicate mod",
        "Found duplicate mods",
        "ModResolutionException: Duplicate",
        // Fabric Loader 的说法
        "Duplicate mods found for",
        "Duplicate mod id",
        "duplicate mod id",
    ] },
    Rule { kind: CrashKind::IncompatibleMods, patterns: &["Incompatible mods found!"] },
    Rule { kind: CrashKind::MissingDependency, patterns: &[
        "Missing or unsupported mandatory dependencies:",
        "has mods that were not found",
        "requires any version of",
        // NeoForge wording: "Mod X requires Y 1.2.3 or above" / "Currently, Y is not installed"
        " or above",
    ] },
    Rule { kind: CrashKind::FabricSolution, patterns: &[
        "A potential solution has been determined:",
        "A potential solution has been determined, this may resolve your problem:",
        "确定了一种可能的解决方法，这样做可能会解决你的问题：",
    ] },
    Rule { kind: CrashKind::ModConfig, patterns: &["Failed loading config file "] },
    Rule { kind: CrashKind::CertainMod, patterns: &["Caught exception from ", "LoaderExceptionModCrash: Caught exception from "] },
    Rule { kind: CrashKind::ModMixin, patterns: &[
        "Mixin prepare failed ",
        "Mixin apply failed ",
        "MixinApplyError",
        "MixinTransformerError",
        "mixin.injection.throwables.",
        "InvalidMixinException",
    ] },
    Rule { kind: CrashKind::ModInitFailed, patterns: &["Failed to create mod instance."] },
    Rule { kind: CrashKind::ModLoaderError, patterns: &["Mod resolution failed"] },
    Rule { kind: CrashKind::FabricError, patterns: &["An exception was thrown, the game will display an error screen and halt."] },
    Rule { kind: CrashKind::ForgeError, patterns: &["Multiple entries with same key: "] },
    Rule { kind: CrashKind::SuspectMod, patterns: &["Suspected Mod", "-- MOD "] },
    Rule { kind: CrashKind::CertainBlock, patterns: &["Exception ticking block", "Ticking block entity"] },
    Rule { kind: CrashKind::CertainEntity, patterns: &["Exception ticking entity", "Ticking entity"] },
    Rule { kind: CrashKind::JavaVersion, patterns: &[
        "UnsupportedClassVersionError",
        "has been compiled by a more recent version of the Java Runtime",
        "Unsupported class file major version",
        "Unsupported major.minor version",
        "Level is not supported by the active JRE or ASM version",
        "java.lang.NoClassDefFoundError: java/lang/record",
        "class file version",
    ] },
    Rule { kind: CrashKind::Graphics, patterns: &[
        "org.lwjgl.LWJGLException",
        "Failed to create display",
        "GLFW error",
        "Pixel format not accelerated",
        "OpenGL 3.2 is not supported",
    ] },
    Rule { kind: CrashKind::ResourcePack, patterns: &[
        "Unable to load resource pack",
        "Failed to load pack",
        "Invalid pack format",
    ] },
    Rule { kind: CrashKind::CorruptedWorld, patterns: &[
        "Failed to load chunk",
        "Region file",
        "java.util.zip.ZipException",
        "Chunk file at",
    ] },
    Rule { kind: CrashKind::Permission, patterns: &[
        "java.nio.file.AccessDeniedException",
        "The process cannot access the file",
        "Read-only file system",
        "Permission denied",
    ] },
];

/// 驱动崩溃细分：`hs_err` 里 `EXCEPTION_ACCESS_VIOLATION` 后跟着哪个 dll。
const DRIVER_RULES: &[(&str, CrashKind)] = &[
    ("# C  [ig", CrashKind::IntelDriver),
    ("# C  [atio", CrashKind::AmdDriver),
    ("# C  [nvoglv", CrashKind::NvidiaDriver),
];

/// 从日志里抽「确定导致崩溃」的 Mod 名（PCL `TryAnalyzeModName`）。
pub fn extract_culprit_mods(text: &str) -> Vec<String> {
    let mut out = BTreeSet::new();
    for line in text.lines() {
        let t = line.trim();
        if let Some(idx) = t.find("Caught exception from ") {
            let name = t[idx + "Caught exception from ".len()..]
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim();
            if !name.is_empty() && name.len() < 80 {
                out.insert(name.to_string());
            }
        }
        // `Failed loading config file xxx.toml for modid xyz`
        if let Some(idx) = t.find("Failed loading config file ") {
            let rest = &t[idx + "Failed loading config file ".len()..];
            if let Some(m) = rest.find("for modid ") {
                let name = rest[m + "for modid ".len()..]
                    .split_whitespace()
                    .next()
                    .unwrap_or("");
                if !name.is_empty() {
                    out.insert(name.to_string());
                }
            }
        }
    }
    out.into_iter().collect()
}

/// Fabric 在「A potential solution has been determined:」后面列出具体做法
/// （每行形如 `   - Install fabric-api, any version.`）。
///
/// 通用证据只带「匹配行 + 下一行」，多条方案时用户只能看到第一条，
/// 所以这里单独把整个方案块取出来。
pub fn extract_fabric_solutions(text: &str) -> Vec<String> {
    const HEADS: &[&str] = &[
        "A potential solution has been determined:",
        "A potential solution has been determined, this may resolve your problem:",
        "确定了一种可能的解决方法，这样做可能会解决你的问题：",
    ];
    let lines: Vec<&str> = text.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        if !HEADS.iter().any(|h| line.contains(h)) {
            continue;
        }
        let mut out: Vec<String> = Vec::new();
        for next in lines.iter().skip(i + 1) {
            let t = next.trim();
            if t.is_empty() {
                break;
            }
            // 方案条目以 `- ` 开头；遇到别的段落就停
            if t.starts_with("- ") {
                out.push(t.to_string());
                if out.len() >= 6 {
                    break;
                }
            } else {
                break;
            }
        }
        if !out.is_empty() {
            return out;
        }
    }
    Vec::new()
}

/// 从堆栈帧里猜哪些已装模组参与其中（PCL `AnalyzeModName` 的简化版）。
///
/// 做法：只看 `at <类名>` 行，把类名按 `.`/`/`/`$` 切开，逐段与已装模组 id
/// 比对（大小写不敏感）。名字本身就是包名的模组（`jei`、`sodium`、
/// `create`…）能直接命中；用公司域名反写的（`com.example.mymod`）也命中
/// 中间那段。
pub fn suspect_mods_from_stack(text: &str, mods: &[String]) -> Vec<String> {
    let mut out = BTreeSet::new();
    for line in text.lines() {
        let t = line.trim_start();
        let Some(frame) = t.strip_prefix("at ") else {
            continue;
        };
        // `at net.x.Y.method(Source.java:1)` → 取方法前的类名
        let class = frame.split('(').next().unwrap_or(frame).trim();
        for seg in class.split(['.', '/', '$']) {
            if seg.len() < 3 {
                continue;
            }
            for m in mods {
                if seg.eq_ignore_ascii_case(m) {
                    out.insert(m.clone());
                }
            }
        }
    }
    out.into_iter().collect()
}

/// 从日志里抽重复 Mod 的文件名 / modid（PCL 的 `DuplicateModsFoundException` 分支）。
pub fn extract_duplicate_mods(text: &str) -> Vec<String> {
    let mut out = BTreeSet::new();
    for line in text.lines() {
        let t = line.trim();
        // Forge：`Mod ID: 'jei'` / `Found a duplicate mod jei-1.12.2.jar at ...`
        if let Some(idx) = t.find("Mod ID: '") {
            let rest = &t[idx + "Mod ID: '".len()..];
            if let Some(end) = rest.find('\'') {
                let id = &rest[..end];
                if !id.is_empty() && id.len() < 60 {
                    out.insert(id.to_string());
                }
            }
        }
        if let Some(idx) = t.find("Found a duplicate mod ") {
            // 后面可能还跟着 " at /path/to/x.jar"，只取第一个词并去掉句尾符号
            let rest = &t[idx + "Found a duplicate mod ".len()..];
            let name = rest
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_end_matches([',', '.', ';', ':']);
            if name.ends_with(".jar") {
                out.insert(name.to_string());
            }
        }
        // Fabric：`Duplicate mods found for 'fabric-api'` / `Duplicate mod id 'x'`
        for needle in ["Duplicate mods found for ", "Duplicate mod id "] {
            if let Some(idx) = t.find(needle) {
                let rest = t[idx + needle.len()..].trim_start();
                let rest = rest.trim_start_matches(['\'', '"', ':']);
                let id: String = rest
                    .chars()
                    .take_while(|c| {
                        c.is_ascii_alphanumeric() || *c == '-' || *c == '_' || *c == '.'
                    })
                    .collect();
                if !id.is_empty() && id.len() < 60 {
                    out.insert(id);
                }
            }
        }
    }
    out.into_iter().collect()
}

/// 抽 `Missing or unsupported mandatory dependencies:` 后面缩进的若干行。
pub fn extract_missing_dependencies(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_block = false;
    for line in text.lines() {
        if line.contains("Missing or unsupported mandatory dependencies:")
            || line.contains("Unmet dependency listing:")
            || line.contains("Mod resolution encountered an incompatible mod set")
        {
            in_block = true;
            continue;
        }
        if in_block {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                break;
            }
            // 块内每行以 Tab 缩进；遇到非缩进行结束
            if !line.starts_with('\t') && !line.starts_with("    ") {
                break;
            }
            if out.len() < 20 && !out.iter().any(|e| e == trimmed) {
                out.push(trimmed.to_string());
            }
        }
    }
    out
}

/// 从 `class file version 69.0` 这类文本推出需要哪个 Java 主版本。
///
/// Java 主版本与 class 文件版本固定相差 44（Java 8 → 52，21 → 65，25 → 69）。
pub fn java_major_from_log(text: &str) -> Option<i32> {
    // 1) 「class file version 65.0」/「Unsupported class file major version 65」
    //    两种写法都出现过，取第一个数字按 +44 换算。
    for needle in [
        "class file version",
        "Unsupported class file major version",
        "class file major version",
    ] {
        if let Some(idx) = text.find(needle) {
            let rest = &text[idx + needle.len()..];
            let num: String = rest
                .trim_start_matches([':', ' ', '='])
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(class_version) = num.parse::<i32>() {
                let major = class_version - 44;
                if major >= 8 {
                    return Some(major);
                }
            }
        }
    }

    // 2) 加载器直说「requires Java 17」/「requires at least Java 17」
    for needle in ["requires at least Java ", "requires Java ", "需要 Java "] {
        if let Some(idx) = text.find(needle) {
            let rest = &text[idx + needle.len()..];
            let num: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(major) = num.parse::<i32>() {
                if major >= 8 {
                    return Some(major);
                }
            }
        }
    }
    None
}

/// 判断日志是否代表一次崩溃。
pub fn looks_like_crash(text: &str) -> bool {
    const MARKERS: &[&str] = &[
        "---- Minecraft Crash Report ----",
        "A fatal error has been detected",
        "Exception in thread",
        "Uncaught exception in thread",
        "java.lang.OutOfMemoryError",
        "Exiting with code",
        "Caught exception",
        // 加载器在「进游戏之前」就失败：这类日志里没有 MC 崩溃报告头，
        // 但用户看到的就是「点了启动没反应」，必须同样进入分析。
        "net.fabricmc.loader.impl.FormattedException",
        "Mod resolution encountered an incompatible mod set",
        "net.minecraftforge.fml.LoadingFailedException",
        "LoadingFailedException",
        "java.lang.UnsupportedClassVersionError",
        "java.lang.IllegalStateException: Duplicate key ",
        "Missing or unsupported mandatory dependencies:",
        "DuplicateModsFoundException",
        // JVM 原生崩溃（hs_err 文件里必有这句）
        "EXCEPTION_ACCESS_VIOLATION",
        "# Problematic frame:",
    ];
    MARKERS.iter().any(|m| text.contains(m))
}

/// 从日志里抽模组名。
pub fn extract_mods(text: &str) -> Vec<String> {
    let mut mods = BTreeSet::new();

    for line in text.lines() {
        // 真实日志行都带时间戳前缀，所以不能直接 strip_prefix。
        // 模组列表行用制表符缩进，取最后一个 	 之后的片段。
        let entry = line.rsplit('\t').next().unwrap_or(line);
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }

        // 1) Forge 1.12：`jei{4.16.1.302}: Just Enough Items (jei-….jar)`
        if let Some(brace) = entry.find('{') {
            let id = entry[..brace].trim();
            if valid_mod_id(id) {
                mods.insert(id.to_string());
                continue;
            }
        }

        // 2) Forge 1.13+ / NeoForge：`jei: Just Enough Items (jei-….jar)`
        if entry.ends_with(".jar)") {
            if let Some(colon) = entry.find(':') {
                let id = entry[..colon].trim();
                if valid_mod_id(id) {
                    mods.insert(id.to_string());
                    continue;
                }
            }
        }

        // 3) Fabric / Quilt：`- fabric-api 0.92.2+1.20.1`
        if let Some(rest) = entry.strip_prefix("- ") {
            let id = rest.split_whitespace().next().unwrap_or("");
            if valid_mod_id(id) {
                mods.insert(id.to_string());
                continue;
            }
        }

        // 4) 兜底：老式 `mod_id (modid:version)` 或 `name (modid:x)`
        if let Some(idx) = entry.find("(modid:") {
            let name = entry[..idx].trim();
            if !name.is_empty() && name.len() < 80 {
                mods.insert(name.to_string());
            }
        }
    }

    mods.into_iter().collect()
}

/// 模组 id 的合法形状：字母数字 + `-`/`_`/`.`，不含空格与路径。
fn valid_mod_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() < 80
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        && id.chars().any(|c| c.is_ascii_alphabetic())
}

/// 分析日志。
pub fn analyze(text: &str) -> CrashReport {
    let mut report = CrashReport {
        is_crash: looks_like_crash(text),
        mods: extract_mods(text),
        ..Default::default()
    };

    if !report.is_crash {
        return report;
    }

    let lines: Vec<&str> = text.lines().collect();

    for rule in RULES {
        let mut evidence: Vec<String> = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            if rule.patterns.iter().any(|p| line.contains(p)) {
                // 带上下一行，通常更有信息量
                let ctx = if i + 1 < lines.len() {
                    format!("{} ... {}", line.trim(), lines[i + 1].trim())
                } else {
                    line.trim().to_string()
                };
                if !evidence.iter().any(|e| e == &ctx) {
                    evidence.push(ctx);
                }
                if evidence.len() >= 5 {
                    break;
                }
            }
        }
        if !evidence.is_empty() {
            let mods = related_mods(&evidence, &report.mods);
            report.findings.push(Finding {
                kind: rule.kind,
                evidence,
                mods,
            });
        }
    }

    // Fabric 自带的解决方案：把整块方案列出来，别只显示标题行
    if let Some(f) = report
        .findings
        .iter_mut()
        .find(|f| f.kind == CrashKind::FabricSolution)
    {
        let solutions = extract_fabric_solutions(text);
        if !solutions.is_empty() {
            f.evidence = solutions;
        }
    }

    // Fabric 的「模组集合不兼容」有两种成因：缺前置、版本冲突。
    // 前者上面已经命中 MissingDependency；后者（`requires version 0.5.8 or
    // later of sodium`）不会命中任何规则，会掉进 Unknown —— 这里补一条。
    if text.contains("Mod resolution encountered an incompatible mod set")
        && !report
            .findings
            .iter()
            .any(|f| f.kind == CrashKind::MissingDependency)
    {
        let evidence: Vec<String> = text
            .lines()
            .filter(|l| {
                let t = l.trim();
                t.starts_with("- ")
                    && (t.contains("requires") || t.contains("is incompatible with"))
            })
            .take(5)
            .map(|l| l.trim().to_string())
            .collect();
        let mods = related_mods(&evidence, &report.mods);
        report.findings.push(Finding {
            kind: CrashKind::IncompatibleMods,
            evidence,
            mods,
        });
    }

    // 日志要求的 Java 版本：给 UI 一个可点击的「安装 Java X」入口
    report.java_needed = java_major_from_log(text).or_else(|| {
        report
            .findings
            .iter()
            .find(|f| f.kind == CrashKind::JavaVersion)
            .and_then(|f| f.evidence.iter().find_map(|e| java_major_from_log(e)))
    });

    // 驱动细分：hs_err 里 EXCEPTION_ACCESS_VIOLATION + 特定 dll
    if text.contains("EXCEPTION_ACCESS_VIOLATION") {
        for (needle, kind) in DRIVER_RULES {
            if text.contains(needle) {
                let evidence = text
                    .lines()
                    .filter(|l| l.contains(needle))
                    .take(3)
                    .map(|l| l.trim().to_string())
                    .collect();
                report.findings.push(Finding {
                    kind: *kind,
                    evidence,
                    mods: Vec::new(),
                });
                break;
            }
        }
    }

    // 点名 Mod / 重复 Mod / 缺失前置：把提取到的名字塞进对应结论
    let culprits = extract_culprit_mods(text);
    let dups = extract_duplicate_mods(text);
    let missing = extract_missing_dependencies(text);
    for f in &mut report.findings {
        match f.kind {
            CrashKind::CertainMod | CrashKind::ModConfig if !culprits.is_empty() => {
                for c in &culprits {
                    if !f.evidence.iter().any(|e| e.contains(c)) {
                        f.evidence.push(format!("涉及 Mod：{c}"));
                    }
                }
            }
            CrashKind::DuplicateMods if !dups.is_empty() => {
                for d in dups.iter().take(10) {
                    if !f.evidence.iter().any(|e| e.contains(d)) {
                        f.evidence.push(format!("重复项：{d}"));
                    }
                }
            }
            CrashKind::MissingDependency if !missing.is_empty() => {
                for m in missing.iter().take(10) {
                    if !f.evidence.iter().any(|e| e.contains(m)) {
                        f.evidence.push(format!("缺少：{m}"));
                    }
                }
            }
            _ => {}
        }
    }

    // 堆栈线索：没有点名模组时，看看调用栈里出现了哪些已装模组的包名。
    // PCL 的 `AnalyzeModName` 做的是同一件事。
    let stack_suspects = suspect_mods_from_stack(text, &report.mods);
    if !stack_suspects.is_empty() {
        let named = report
            .findings
            .iter()
            .any(|f| matches!(f.kind, CrashKind::CertainMod) && !f.mods.is_empty());
        if !named {
            match report
                .findings
                .iter_mut()
                .find(|f| f.kind == CrashKind::SuspectMod)
            {
                Some(f) => {
                    for m in stack_suspects.iter().take(5) {
                        f.evidence.push(format!("堆栈涉及：{m}"));
                        if !f.mods.contains(m) {
                            f.mods.push(m.clone());
                        }
                    }
                }
                None => report.findings.push(Finding {
                    kind: CrashKind::SuspectMod,
                    evidence: stack_suspects
                        .iter()
                        .take(5)
                        .map(|m| format!("堆栈涉及：{m}"))
                        .collect(),
                    mods: stack_suspects.iter().take(5).cloned().collect(),
                }),
            }
        }
    }

    // 排序：先具体、后笼统（规则表顺序本身已是优先级，这里只把 Unknown 压到最后）
    report
        .findings
        .sort_by_key(|f| usize::from(f.kind == CrashKind::Unknown));

    if report.findings.is_empty() {
        report.findings.push(Finding {
            kind: CrashKind::Unknown,
            evidence: Vec::new(),
            mods: Vec::new(),
        });
    }

    report
}

fn related_mods(evidence: &[String], mods: &[String]) -> Vec<String> {
    let mut hit = Vec::new();
    for line in evidence {
        for m in mods {
            if !hit.contains(m) && contains_word(line, m) {
                hit.push(m.clone());
            }
        }
        if hit.len() >= 5 {
            break;
        }
    }
    hit
}

/// 在文本里按「单词边界」找 needle（大小写不敏感）。
///
/// 之前是直接 `contains`：模组 `jei` 会命中 `jeiwhatever`、也会命中路径里的
/// 随机片段，导致「可疑模组」经常挂一堆不相关的东西。这里要求 needle 前后
/// 都是非字母数字字符（`-`/`.`/`/`/空格/引号都算边界）。
fn contains_word(haystack: &str, needle: &str) -> bool {
    if needle.chars().count() < 3 {
        return false;
    }
    let hay = haystack.to_lowercase();
    let n = needle.to_lowercase();
    let bytes = hay.as_bytes();
    let mut start = 0;
    while let Some(pos) = hay[start..].find(&n) {
        let abs = start + pos;
        let before_ok = abs == 0 || !is_word_byte(bytes.get(abs - 1).copied());
        let after = abs + n.len();
        let after_ok = after >= bytes.len() || !is_word_byte(bytes.get(after).copied());
        if before_ok && after_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

fn is_word_byte(b: Option<u8>) -> bool {
    b.map(|c| (c as char).is_ascii_alphanumeric())
        .unwrap_or(false)
}

/// 把可能是 GBK/GB18030 的日志字节解码成字符串（优先 UTF-8）。
///
/// 中文 Windows 上 Java 默认用 GBK 输出，直接 `from_utf8_lossy` 会把中文烧成乱码，
/// 并可能让 `lines()` / 关键字匹配失效。这里复用 launch 模块的解码器。
fn decode_log_bytes(bytes: &[u8]) -> String {
    crate::launch::decode_line(bytes)
}

/// 找启动器自己的运行日志（`PATHS.logs` 下的 `bcl-YYYY-MM-DD.log`）。
///
/// 游戏还没写出 `latest.log` 就失败时（例如模块路径重复、Java 路径错误），
/// 致命错误只出现在这里，所以崩溃收集也必须覆盖它。
fn find_launcher_logs(logs_dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let Ok(entries) = std::fs::read_dir(logs_dir) else {
        return Vec::new();
    };
    let mut found: Vec<(std::time::SystemTime, std::path::PathBuf)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("log"))
        .filter_map(|p| {
            let modified = std::fs::metadata(&p).ok()?.modified().ok()?;
            Some((modified, p))
        })
        .collect();
    found.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
    found.into_iter().map(|(_, p)| p).collect()
}

/// 找出实例目录下的 `hs_err_pid*.log`，最新的排在前面。
///
/// 这些文件由 JVM 在原生崩溃时直接写到游戏目录（或 `crash-reports/`），
/// 内容包含 `EXCEPTION_ACCESS_VIOLATION` 与出问题的原生库，是判断
/// 驱动崩溃的唯一依据。
pub fn find_hs_err_logs(instance_dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found: Vec<(std::time::SystemTime, std::path::PathBuf)> = Vec::new();
    for dir in [
        instance_dir.to_path_buf(),
        instance_dir.join("crash-reports"),
    ] {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_lowercase();
            if !name.starts_with("hs_err") || !name.ends_with(".log") {
                continue;
            }
            let modified = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            found.push((modified, path));
        }
    }
    found.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
    found.into_iter().map(|(_, p)| p).collect()
}

/// 收集并分析崩溃。
///
/// - `instance_dir`：游戏实例目录（含 `crash-reports/`、`logs/`）
/// - `recent_output`：启动器内存中的最近输出（兜底）
/// - `launcher_log_dir`：启动器写日志的目录（`PATHS.logs`），其中的
///   `bcl-*.log` 会被纳入候选；游戏还没写日志就失败时全靠它。
pub fn collect_and_analyze(
    instance_dir: &std::path::Path,
    recent_output: &[String],
    launcher_log_dir: Option<&std::path::Path>,
) -> CrashReport {
    // 收集所有候选，并带上修改时间统一排序。
    // 关键：启动器日志（模块路径重复等「游戏还没写日志就失败」的错误）可能与旧
    // crash-report 并存，必须按时间比较，不能把某一类固定排在前面然后 break。
    let mut candidates: Vec<(std::time::SystemTime, std::path::PathBuf)> = Vec::new();
    let mut push = |p: std::path::PathBuf| {
        let mtime = std::fs::metadata(&p)
            .and_then(|m| m.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        candidates.push((mtime, p));
    };

    // 1. crash-reports/ 里的所有 txt
    let crash_dir = instance_dir.join("crash-reports");
    if let Ok(entries) = std::fs::read_dir(&crash_dir) {
        for path in entries.flatten().map(|e| e.path()) {
            if path.extension().and_then(|e| e.to_str()) == Some("txt") {
                push(path);
            }
        }
    }

    // 2. hs_err_pid*.log —— JVM 原生崩溃（显卡驱动、内存越界）只写这里。
    for path in find_hs_err_logs(instance_dir) {
        push(path);
    }

    // 3. 启动器日志（logs/bcl-*.log）：游戏尚未写出 latest.log 就失败时
    //    （模块路径重复、Java 路径错误），致命错误只在这里。
    if let Some(dir) = launcher_log_dir {
        for path in find_launcher_logs(dir).into_iter().take(3) {
            push(path);
        }
    }

    // 4. latest.log / debug.log
    for name in ["latest.log", "debug.log"] {
        let p = instance_dir.join("logs").join(name);
        if p.is_file() {
            push(p);
        }
    }

    // 新→旧排序。选「最近一次成功识别出原因」的候选：
    // - 成功游玩会话的 latest.log/debug.log 里常有 WARN 级 mixin/反射告警，
    //   虽然 analyze 能匹配出几条，但它不是崩溃，不该压过真正失败的启动日志。
    // - 历史残留的 crash-report 也可能比本次失败更"具体"，同样不能采用。
    // 因此按时间从新到旧，第一个拿到具体结论的就是本次失败的原因。
    candidates.sort_by_key(|(t, _)| std::cmp::Reverse(*t));

    let mut best: Option<CrashReport> = None;
    for (_, path) in candidates {
        // 中文 Windows 上日志可能是 GBK/GB18030，不能直接 read_to_string。
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let text = decode_log_bytes(&bytes);
        if !looks_like_crash(&text) {
            continue;
        }
        log::info!("分析崩溃日志：{}", path.display());
        let report = analyze(&text);
        let has_specific = report
            .findings
            .iter()
            .any(|f| f.kind != CrashKind::Unknown);
        if has_specific {
            best = Some(report);
            break;
        }
        // 只有 Unknown 结论的也留作兜底，但继续找更新的具体结论
        if best.is_none() {
            best = Some(report);
        }
    }
    if let Some(report) = best {
        return report;
    }

    // 4. 退回到实时输出
    analyze(&recent_output.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_required_java_from_class_version() {
        assert_eq!(java_major_from_log("class file version 69.0"), Some(25));
        assert_eq!(java_major_from_log("class file version 65.0"), Some(21));
        assert_eq!(java_major_from_log("class file version 52.0"), Some(8));
        assert_eq!(java_major_from_log("no version here"), None);
    }

    #[test]
    fn detects_unsupported_class_version_from_fabric_log() {
        // 用户实际遇到的日志：Fabric 直接把 java.lang.UnsupportedClassVersionError 抛在 main 线程
        let log = "Uncaught exception in thread \"main\"
java.lang.UnsupportedClassVersionError: net/minecraft/client/main/Main has been compiled by a more recent version of the Java Runtime (class file version 69.0), this version of the Java Runtime only recognizes class file versions up to 65.0
\tat java.base/java.lang.ClassLoader.defineClass1(Native Method)
";
        let r = analyze(log);
        assert!(r.is_crash, "Fabric 的 Uncaught exception 必须算崩溃");
        assert_eq!(r.primary().unwrap().kind, CrashKind::JavaVersion);
        let text = r.to_text();
        assert!(
            text.contains("Java 25"),
            "报告里要写清需要 Java 25：\n{text}"
        );
    }

    #[test]
    fn zip_report_masks_tokens_and_user_names() {
        let dir = std::env::temp_dir().join(format!("bcl-crzipmask-{}", std::process::id()));
        let inst = dir.join("inst");
        std::fs::create_dir_all(inst.join("logs")).unwrap();
        let token = "0f3a9b8c7d6e5f4a3b2c1d0e9f8a7b6c";
        std::fs::write(
            inst.join("logs/latest.log"),
            format!("--accessToken {token}\nC:/Users/bob/game\n"),
        )
        .unwrap();
        let report = analyze("---- Minecraft Crash Report ----\njava.lang.OutOfMemoryError\n");
        let zip_path = dir.join("r.zip");
        report
            .save_zip_filtered(
                &zip_path,
                Some(&inst),
                &[format!("launcher --accessToken {token}")],
                Some(token),
                Some("uuid-x"),
            )
            .unwrap();
        // 读回 zip 检查
        let f = std::fs::File::open(&zip_path).unwrap();
        let mut z = zip::ZipArchive::new(f).unwrap();
        let mut all = String::new();
        for i in 0..z.len() {
            use std::io::Read;
            let mut e = z.by_index(i).unwrap();
            let mut s = String::new();
            e.read_to_string(&mut s).unwrap();
            all.push_str(&s);
        }
        assert!(!all.contains(token), "zip 里不应出现完整令牌");
        assert!(!all.contains("bob"), "zip 里不应出现用户名");
        assert!(all.contains("*****") || all.contains("**"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn zip_report_contains_all_sections() {
        let dir = std::env::temp_dir().join(format!("bcl-crashzip-{}", std::process::id()));
        let inst = dir.join("instance");
        std::fs::create_dir_all(inst.join("logs")).unwrap();
        std::fs::create_dir_all(inst.join("crash-reports")).unwrap();
        std::fs::write(inst.join("logs/latest.log"), b"game log line\n").unwrap();
        std::fs::write(
            inst.join("crash-reports/crash-1.txt"),
            b"---- Minecraft Crash Report ----",
        )
        .unwrap();
        let report = analyze("---- Minecraft Crash Report ----\njava.lang.OutOfMemoryError\n");
        let out = dir.join("report.zip");
        report
            .save_zip(&out, Some(&inst), &["launcher line".to_string()])
            .unwrap();
        assert!(out.is_file());
        let f = std::fs::File::open(&out).unwrap();
        let mut z = zip::ZipArchive::new(f).unwrap();
        let names: Vec<String> = (0..z.len())
            .map(|i| z.by_index(i).unwrap().name().to_string())
            .collect();
        assert!(names.contains(&"crash-report.txt".to_string()));
        assert!(names.contains(&"launcher.log".to_string()));
        assert!(names.contains(&"logs/latest.log".to_string()));
        assert!(names.iter().any(|n| n.starts_with("crash-reports/")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_out_of_memory() {
        let log = "---- Minecraft Crash Report ----\njava.lang.OutOfMemoryError: Java heap space\n";
        let r = analyze(log);
        assert!(r.is_crash);
        assert_eq!(r.primary().unwrap().kind, CrashKind::OutOfMemory);
    }

    #[test]
    fn detects_java_version_problem() {
        let log = "---- Minecraft Crash Report ----\njava.lang.UnsupportedClassVersionError: net/minecraft/client/main/Main has been compiled by a more recent version of the Java Runtime\n";
        let r = analyze(log);
        assert_eq!(r.primary().unwrap().kind, CrashKind::JavaVersion);
    }

    #[test]
    fn clean_log_is_not_a_crash() {
        let r = analyze("[12:00:00] [Render thread/INFO]: Setting user: Steve\n");
        assert!(!r.is_crash);
        assert!(r.findings.is_empty());
        assert_eq!(r.to_text(), "日志中没有发现崩溃迹象。");
    }

    #[test]
    fn extracts_forge_style_mods() {
        let log = "sodium: Sodium (modid:sodium:0.5.8)\nlithium: Lithium (modid:lithium:0.11.2)\n";
        let mods = extract_mods(log);
        assert!(mods.iter().any(|m| m.contains("Sodium")));
        assert!(mods.len() >= 2);
    }

    #[test]
    fn collects_from_crash_reports() {
        let dir = std::env::temp_dir().join("bcl-crash-test");
        let reports = dir.join("crash-reports");
        std::fs::create_dir_all(&reports).unwrap();
        std::fs::write(
            reports.join("crash-2026-01-01.txt"),
            "---- Minecraft Crash Report ----\njava.lang.OutOfMemoryError: Java heap space\n",
        )
        .unwrap();

        let report = collect_and_analyze(&dir, &[], None);
        assert!(report.is_crash);
        assert_eq!(report.primary().unwrap().kind, CrashKind::OutOfMemory);
    }

    #[test]
    fn falls_back_to_recent_output() {
        let dir = std::env::temp_dir().join("bcl-crash-empty");
        let _ = std::fs::create_dir_all(&dir);
        let report = collect_and_analyze(&dir, &["java.lang.OutOfMemoryError".to_string()], None);
        assert!(report.is_crash);
    }

    #[test]
    fn report_text_contains_advice() {
        let log = "---- Minecraft Crash Report ----\njava.lang.OutOfMemoryError\n";
        let text = analyze(log).to_text();
        assert!(text.contains("内存不足"));
        assert!(text.contains("建议"));
    }

    #[test]
    fn detects_duplicate_library_from_launcher_log() {
        // 用户实际日志：游戏还没写 latest.log，JVM 就在建联合文件系统时
        // 因为 libraries 里同一个 gson jar 出现两次而退出。
        let log = "准备启动 1.21.1-NeoForge_21.1.265
进程已启动，PID 12544
Exception in thread \"main\" java.lang.IllegalStateException: Duplicate key D:\\pcl\\.minecraft\\libraries\\com\\google\\code\\gson\\gson\\2.10.1\\gson-2.10.1.jar (attempted merging values EmbeddedFileSystemMetadata[path=..., fs=...])
\tat cpw.mods.securejarhandler/cpw.mods.niofs.union.UnionFileSystem.<init>(UnionFileSystem.java:134)
\tat cpw.mods.bootstraplauncher.BootstrapLauncher.main(BootstrapLauncher.java:69)
游戏进程结束：exit code: 1
";
        let r = analyze(log);
        assert!(r.is_crash, "Duplicate key 必须算崩溃");
        assert_eq!(
            r.primary().map(|f| f.kind),
            Some(CrashKind::DuplicateLibrary),
            "实际结论：{:?}",
            r.findings.iter().map(|f| f.kind).collect::<Vec<_>>()
        );
        let text = r.to_text();
        assert!(text.contains("libraries"), "建议里要指出版本 JSON 的 libraries：{text}");
    }

    #[test]
    fn collects_from_launcher_log_in_gbk() {
        // 场景：实例目录里没有任何崩溃报告/游戏日志，致命错误只落在
        // 启动器的 logs/bcl-*.log，且中文 Windows 上是 GBK 编码。
        let dir = std::env::temp_dir().join(format!("bcl-launcher-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("instance")).unwrap();
        std::fs::create_dir_all(dir.join("logs")).unwrap();
        let (gbk, _, _) = encoding_rs::GB18030.encode(
            "准备启动 1.21.1-NeoForge_21.1.265\nException in thread \"main\" java.lang.IllegalStateException: Duplicate key gson-2.10.1.jar\n",
        );
        std::fs::write(dir.join("logs/bcl-2026-11-17.log"), gbk).unwrap();

        let report = collect_and_analyze(&dir.join("instance"), &[], Some(&dir.join("logs")));
        assert!(report.is_crash);
        assert_eq!(
            report.primary().map(|f| f.kind),
            Some(CrashKind::DuplicateLibrary),
            "应从 GBK 启动器日志里识别出库重复：{:?}",
            report.findings.iter().map(|f| f.kind).collect::<Vec<_>>()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn newest_failure_beats_old_reports_and_successful_session_logs() {
        // 用户真实场景：成功游玩会话的 debug.log 里有 WARN 级 mixin 告警
        // （能匹配出几条结论），旧 crash-report 也有结论，但它们都比最后一次
        // 失败启动（库重复，只在 launcher.log）更早。必须选最新的那份。
        let dir = std::env::temp_dir().join(format!("bcl-newest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("instance/crash-reports")).unwrap();
        std::fs::create_dir_all(dir.join("instance/logs")).unwrap();
        std::fs::create_dir_all(dir.join("launcher-logs")).unwrap();

        // 旧崩溃报告（15:33）：内存不足
        let old = dir.join("instance/crash-reports/crash-old.txt");
        std::fs::write(
            &old,
            "---- Minecraft Crash Report ----\njava.lang.OutOfMemoryError: Java heap space\n",
        )
        .unwrap();
        // 成功会话的 debug.log（19:10，但只写 WARN，正常退出）
        let debug = dir.join("instance/logs/debug.log");
        std::fs::write(
            &debug,
            "[19:00:00] [WARN] [mixin/]: Mixin apply failed for mod foo\n[19:10:00] [INFO]: Stopping!\n",
        )
        .unwrap();
        // 最新的失败启动（19:43）：Duplicate key，只在启动器日志
        let launcher = dir.join("launcher-logs/bcl-latest.log");
        std::fs::write(
            &launcher,
            "Exception in thread \"main\" java.lang.IllegalStateException: Duplicate key gson.jar\n",
        )
        .unwrap();

        let set_time = |p: &std::path::Path, secs: u64| {
            let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
            std::fs::File::options()
                .write(true)
                .open(p)
                .unwrap()
                .set_times(std::fs::FileTimes::new().set_modified(t))
                .unwrap();
        };
        set_time(&old, 1_700_000_000);
        set_time(&debug, 1_700_000_500);
        set_time(&launcher, 1_700_001_000);

        let report = collect_and_analyze(
            &dir.join("instance"),
            &[],
            Some(&dir.join("launcher-logs")),
        );
        assert_eq!(
            report.primary().map(|f| f.kind),
            Some(CrashKind::DuplicateLibrary),
            "应采用最新启动日志的结论：{:?}",
            report.findings.iter().map(|f| f.kind).collect::<Vec<_>>()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 表驱动：PCL `ModCrash.vb` 里每一类代表模式都应被识别成对应结论。
    #[test]
    fn detects_pcl_categories() {
        let cases: &[(&str, CrashKind)] = &[
            ("Unrecognized option: --foo", CrashKind::BadJvmArgs),
            (
                "The directories below appear to be extracted jar files. Fix this before you continue.",
                CrashKind::ExtractedMods,
            ),
            (
                "java.lang.ClassNotFoundException: org.spongepowered.asm.launch.MixinTweaker",
                CrashKind::MixinBootstrapMissing,
            ),
            ("Manually triggered debug crash", CrashKind::ManualDebugCrash),
            ("java.lang.ClassCastException: class jdk.internal.loader.ClassLoaders$AppClassLoader", CrashKind::UsingJdk),
            ("OpenJ9 is incompatible with this version", CrashKind::OpenJ9),
            ("The driver does not appear to support OpenGL", CrashKind::NoOpenGl),
            ("Couldn't set pixel format", CrashKind::PixelFormat),
            ("1282: Invalid operation", CrashKind::OpenGl1282),
            ("Maybe try a lower resolution resourcepack?", CrashKind::TextureTooLarge),
            (
                "signer information does not match signer information of other classes in the same package",
                CrashKind::SignerMismatch,
            ),
            ("java.lang.NoSuchFieldException: ucp", CrashKind::JavaTooNew),
            ("Invalid maximum heap size: -Xmx2G", CrashKind::Java32Bit),
            (
                "java.lang.NoSuchMethodError: 'void net.minecraft.client.renderer.texture.SpriteContents.<init>",
                CrashKind::OptiFineForge,
            ),
            (
                "java.lang.RuntimeException: Shaders Mod detected. Please remove it, OptiFine has built-in support for shaders.",
                CrashKind::ShadersModConflict,
            ),
            (
                "java.lang.NoSuchMethodError: sun.security.util.ManifestEntryVerifier",
                CrashKind::ForgeJavaTooNew,
            ),
            (
                "Found multiple arguments for option fml.forgeVersion, but you asked for only one",
                CrashKind::MultipleForge,
            ),
            ("Cannot find launch target fmlclient, unable to launch", CrashKind::IncompleteForge),
            ("Invalid module name: '' is not a Java identifier", CrashKind::ModNameInvalid),
            (
                "has been compiled by a more recent version of the Java Runtime (class file version 55.0)",
                CrashKind::NeedJava11,
            ),
            (
                "com.electronwill.nightconfig.core.io.ParsingException: Not enough data available",
                CrashKind::NightConfigBug,
            ),
            ("maximum id range exceeded", CrashKind::TooManyMods),
            ("net.minecraftforge.fml.common.DuplicateModsFoundException", CrashKind::DuplicateMods),
            ("Incompatible mods found!", CrashKind::IncompatibleMods),
            ("Missing or unsupported mandatory dependencies:", CrashKind::MissingDependency),
            ("Failed loading config file foo.toml for modid bar", CrashKind::ModConfig),
            ("Caught exception from sodium", CrashKind::CertainMod),
            ("Mixin apply failed ", CrashKind::ModMixin),
            ("Failed to create mod instance.", CrashKind::ModInitFailed),
            ("Mod resolution failed", CrashKind::ModLoaderError),
            (
                "A potential solution has been determined, this may resolve your problem:",
                CrashKind::FabricSolution,
            ),
            (
                "An exception was thrown, the game will display an error screen and halt.",
                CrashKind::FabricError,
            ),
            ("Multiple entries with same key: ", CrashKind::ForgeError),
            ("Suspected Mod", CrashKind::SuspectMod),
            ("Exception ticking entity", CrashKind::CertainEntity),
        ];
        for (text, want) in cases {
            let body = format!("---- Minecraft Crash Report ----\n{text}\n");
            let report = analyze(&body);
            assert!(
                report.findings.iter().any(|f| f.kind == *want),
                "「{text}」应识别为 {:?}，实际 {:?}",
                want,
                report.findings.iter().map(|f| f.kind).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn extracts_culprit_and_duplicate_mods() {
        let text =
            "Caught exception from sodium\nFailed loading config file a.toml for modid lithium";
        let c = extract_culprit_mods(text);
        assert!(c.contains(&"sodium".to_string()));
        assert!(c.contains(&"lithium".to_string()));

        let dup = "Mod ID: 'jei' from mod files: 1.jar\nMod ID: 'jei' from mod files: 2.jar";
        let d = extract_duplicate_mods(dup);
        assert_eq!(d, vec!["jei".to_string()]);
    }

    #[test]
    fn extracts_missing_dependency_block() {
        let text = "Some line\nMissing or unsupported mandatory dependencies:\n\tMod ID: 'fabric-api', Requested by: 'sodium'\n\tMod ID: 'cloth-config'\nNot indented stop\n";
        let m = extract_missing_dependencies(text);
        assert_eq!(m.len(), 2);
        assert!(m[0].contains("fabric-api"));
    }

    #[test]
    fn driver_crash_is_classified_by_dll() {
        let text = "---- Minecraft Crash Report ----\nEXCEPTION_ACCESS_VIOLATION\n# C  [nvoglv64.dll+0x1234]\n";
        let r = analyze(text);
        assert!(r.findings.iter().any(|f| f.kind == CrashKind::NvidiaDriver));
    }

    #[test]
    fn reads_hs_err_and_classifies_driver_crash() {
        let dir = std::env::temp_dir().join(format!("bcl-hserr-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("logs")).unwrap();
        // 只有 hs_err，没有 crash-reports 也没有 latest.log
        std::fs::write(
            dir.join("hs_err_pid1234.log"),
            "# A fatal error has been detected by the Java Runtime Environment:\n\
             #  EXCEPTION_ACCESS_VIOLATION (0xc0000005)\n\
             # C  [nvoglv64.dll+0x9f1234]\n",
        )
        .unwrap();
        let report = collect_and_analyze(&dir, &[], None);
        assert!(report.is_crash, "hs_err 应当被识别为崩溃");
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.kind == CrashKind::NvidiaDriver),
            "应当定位到 Nvidia 驱动：{:?}",
            report.findings.iter().map(|f| f.kind).collect::<Vec<_>>()
        );
        assert_eq!(find_hs_err_logs(&dir).len(), 1);

        // 导出的 zip 里也要包含它（分享给别人时最有用）
        let zip_path = dir.join("r.zip");
        report.save_zip(&zip_path, Some(&dir), &[]).unwrap();
        let f = std::fs::File::open(&zip_path).unwrap();
        let z = zip::ZipArchive::new(f).unwrap();
        let names: Vec<String> = z.file_names().map(str::to_string).collect();
        assert!(
            names.iter().any(|n| n.starts_with("hs_err/")),
            "zip 应包含 hs_err：{names:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn picks_most_specific_report_among_candidates() {
        let dir = std::env::temp_dir().join(format!("bcl-best-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("logs")).unwrap();
        // latest.log：只有一句模糊的崩溃，分析不出具体原因
        std::fs::write(
            dir.join("logs/latest.log"),
            "---- Minecraft Crash Report ----\nSomething went wrong\n",
        )
        .unwrap();
        // debug.log：有明确的内存不足特征
        std::fs::write(
            dir.join("logs/debug.log"),
            "---- Minecraft Crash Report ----\njava.lang.OutOfMemoryError: Java heap space\n",
        )
        .unwrap();

        let report = collect_and_analyze(&dir, &[], None);
        assert!(report.is_crash);
        assert_eq!(
            report.primary().map(|f| f.kind),
            Some(CrashKind::OutOfMemory),
            "应当采用结论更具体的 debug.log：{:?}",
            report.findings.iter().map(|f| f.kind).collect::<Vec<_>>()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extracts_mods_from_real_world_log_lines() {
        // 真实日志都带时间戳前缀与制表符缩进；旧实现用 strip_prefix("- ")
        // 永远匹配不上，等于一个模组都提不出来。
        let text = [
            "[12:00:00] [Client thread/INFO] [FML]: \tjei{4.16.1.302}: Just Enough Items (jei-1.12.2.jar)",
            "[12:00:00] [main/INFO] [minecraft/ModLoader]: \tsodium: Sodium (sodium-neoforge-0.6.0.jar)",
            "[12:00:00] [main/INFO]: \t- fabric-api 0.92.2+1.20.1",
        ]
        .join("\n");
        let mods = extract_mods(&text);
        assert!(mods.contains(&"jei".to_string()), "{mods:?}");
        assert!(mods.contains(&"sodium".to_string()), "{mods:?}");
        assert!(mods.contains(&"fabric-api".to_string()), "{mods:?}");

        // 不是模组列表的行不该被误判
        let noise =
            "[12:00:00] [main/INFO]: Loading 42 mods:\n[12:00:00] [main/INFO]: Done (3.2s)!";
        assert!(extract_mods(noise).is_empty(), "{:?}", extract_mods(noise));
    }

    #[test]
    fn related_mods_use_word_boundaries() {
        let mods = vec![
            "jei".to_string(),
            "sodium".to_string(),
            "fabric-api".to_string(),
            "ae".to_string(),
        ];
        // 正常命中
        let ev = vec![
            "Caused by: java.lang.ClassNotFoundException: mezz.jei.JustEnoughItems".to_string(),
            "at net.caffeinemc.mods.sodium.SodiumClientMod (sodium-fabric-0.5.8.jar)".to_string(),
        ];
        let hit = related_mods(&ev, &mods);
        assert!(hit.contains(&"jei".to_string()));
        assert!(hit.contains(&"sodium".to_string()));
        // 太短的 id（<3）不参与匹配，避免噪声
        assert!(!hit.contains(&"ae".to_string()));

        // `jeiwhatever` 不应命中 jei
        let ev2 = vec!["some.other.jeiwhatever.Class".to_string()];
        assert!(related_mods(&ev2, &mods).is_empty());
    }

    #[test]
    fn crash_zip_lists_loaded_mods() {
        let dir = std::env::temp_dir().join(format!("bcl-modlist-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("logs")).unwrap();
        std::fs::write(
            dir.join("logs/latest.log"),
            "---- Minecraft Crash Report ----\njava.lang.OutOfMemoryError\n[1] [main/INFO]: \t- fabric-api 1.0\n",
        )
        .unwrap();
        let report = collect_and_analyze(&dir, &[], None);
        let zip = dir.join("r.zip");
        report.save_zip(&zip, Some(&dir), &[]).unwrap();
        let f = std::fs::File::open(&zip).unwrap();
        let mut z = zip::ZipArchive::new(f).unwrap();
        let mut text = String::new();
        {
            use std::io::Read;
            let mut e = z.by_name("mods.txt").unwrap();
            e.read_to_string(&mut text).unwrap();
        }
        assert!(
            text.contains("fabric-api"),
            "mods.txt 应列出已装模组：{text}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn java_requirement_from_various_log_phrasings() {
        // 经典写法
        assert_eq!(
            java_major_from_log(
                "has been compiled by a more recent version (class file version 65.0)"
            ),
            Some(21)
        );
        // 「Unsupported class file major version 61」
        assert_eq!(
            java_major_from_log(
                "java.lang.UnsupportedClassVersionError: Unsupported class file major version 61"
            ),
            Some(17)
        );
        // 加载器直说
        assert_eq!(
            java_major_from_log(
                "net.fabricmc.loader.impl.FormattedException: Minecraft 1.20.5 requires Java 21"
            ),
            Some(21)
        );
        assert_eq!(
            java_major_from_log("requires at least Java 17 to run"),
            Some(17)
        );
        // 中文提示（部分整合包的汉化日志）
        assert_eq!(java_major_from_log("该模组需要 Java 17"), Some(17));
        // 无信息 / 明显不合法
        assert_eq!(java_major_from_log("nothing useful here"), None);
        assert_eq!(java_major_from_log("class file version 10"), None);
    }

    #[test]
    fn suspects_mods_from_stack_frames() {
        let mods = vec![
            "sodium".to_string(),
            "jei".to_string(),
            "create".to_string(),
            "notinstalled".to_string(),
        ];
        let text = "\tat net.caffeinemc.mods.sodium.client.SodiumClientMod.onInitialize(SodiumClientMod.java:60)\n\
                    \tat mezz.jei.startup.JeiStarter.start(JeiStarter.java:20)\n\
                    \tat net.minecraft.client.main.Main.main(Main.java:1)";
        let hit = suspect_mods_from_stack(text, &mods);
        assert!(hit.contains(&"sodium".to_string()), "{hit:?}");
        assert!(hit.contains(&"jei".to_string()), "{hit:?}");
        assert!(!hit.contains(&"create".to_string()));
        assert!(!hit.contains(&"notinstalled".to_string()));

        // 集成到 analyze：没有点名模组时，堆栈线索进 SuspectMod
        let body = format!(
            "---- Minecraft Crash Report ----\njava.lang.OutOfMemoryError\n{text}\n\n[1] [main/INFO]: \t- sodium 0.5.8\n[1] [main/INFO]: \t- jei 1.0\n"
        );
        let report = analyze(&body);
        let suspect = report
            .findings
            .iter()
            .find(|f| f.kind == CrashKind::SuspectMod);
        assert!(suspect.is_some(), "应产出 SuspectMod 结论");
        let suspect = suspect.unwrap();
        assert!(
            suspect.mods.iter().any(|m| m == "sodium" || m == "jei"),
            "{:?}",
            suspect.mods
        );
        assert!(suspect.evidence.iter().any(|e| e.contains("堆栈涉及")));
    }

    #[test]
    fn fabric_duplicate_and_missing_dependency_phrasing() {
        // Fabric 的重复模组
        let dup =
            "net.fabricmc.loader.impl.FormattedException: Duplicate mods found for 'fabric-api'\n\
                   \t- fabric-api-0.92.jar";
        assert!(extract_duplicate_mods(dup).contains(&"fabric-api".to_string()));

        // Forge 的行尾还有 at /path，之前 ends_with(".jar") 会漏
        let forge = "Found a duplicate mod jei-1.12.2-4.16.jar at mods/jei-1.12.2-4.16.jar";
        assert!(
            extract_duplicate_mods(forge).contains(&"jei-1.12.2-4.16.jar".to_string()),
            "{:?}",
            extract_duplicate_mods(forge)
        );

        // Fabric 的缺前置清单
        let missing = "net.fabricmc.loader.impl.FormattedException: Mod resolution encountered an incompatible mod set!\n\
                       Unmet dependency listing:\n\
                       \t - Mod 'Sodium' (sodium) 0.5.8 requires any version of fabric-api, which is missing!\n\
                       \t - Mod 'Extra' (extra) 1.0 requires mod 'cloth-config', which is missing!";
        let list = extract_missing_dependencies(missing);
        assert!(list.iter().any(|l| l.contains("fabric-api")), "{list:?}");
        assert!(list.iter().any(|l| l.contains("cloth-config")), "{list:?}");

        // 分类也要对
        let report = analyze(missing);
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.kind == CrashKind::MissingDependency),
            "{:?}",
            report.findings.iter().map(|f| f.kind).collect::<Vec<_>>()
        );
    }

    #[test]
    fn loader_failures_count_as_crash() {
        // 加载器在进游戏前失败：没有 MC 崩溃报告头，也要进入分析
        for text in [
            "net.fabricmc.loader.impl.FormattedException: Mod resolution encountered an incompatible mod set!",
            "net.minecraftforge.fml.LoadingFailedException: Loading errors encountered: [mods]",
            "java.lang.UnsupportedClassVersionError: net/minecraft/client/main/Main has been compiled by a more recent version",
            "# A fatal error has been detected by the Java Runtime Environment:\n#  SIGSEGV",
        ] {
            assert!(looks_like_crash(text), "应判定为崩溃：{text}");
        }
        // 正常日志不应误判
        assert!(!looks_like_crash("[12:00:00] [main/INFO]: Done (3.2s)!"));
    }

    #[test]
    fn unknown_crash_gives_actionable_tips() {
        // 能判定为崩溃、但规则表没命中任何特征
        let text = "---- Minecraft Crash Report ----\nSomething completely unknown\n";
        let report = analyze(text);
        assert!(report.is_crash);
        assert!(
            report.findings.iter().all(|f| f.kind == CrashKind::Unknown),
            "{:?}",
            report.findings
        );
        let out = report.to_text();
        assert!(out.contains("未能定位具体原因"), "{out}");
        assert!(out.contains("mods 目录改名"), "应给出可执行建议：{out}");
        assert!(out.contains("导出错误报告"), "{out}");
    }

    #[test]
    fn report_exposes_java_requirement_for_ui() {
        let text = "---- Minecraft Crash Report ----\n\
                    java.lang.UnsupportedClassVersionError: has been compiled by a more recent version (class file version 65.0)\n";
        let report = analyze(text);
        assert_eq!(report.java_needed, Some(21), "应给出 Java 21");
        assert!(report.to_text().contains("需要 Java 21"));

        // 与 Java 无关的崩溃不应给出该字段
        let oom = "---- Minecraft Crash Report ----\njava.lang.OutOfMemoryError: Java heap space\n";
        assert_eq!(analyze(oom).java_needed, None);
    }

    #[test]
    fn fabric_resolution_failure_classified_by_cause() {
        // 真·缺前置：Fabric 的固定措辞 "requires any version of … which is missing!"
        let missing = "net.fabricmc.loader.impl.FormattedException: Mod resolution encountered an incompatible mod set!\n\
                       \t - Mod 'Extra' (extra) 1.0 requires any version of cloth-config, which is missing!";
        let report = analyze(missing);
        assert!(report.is_crash);
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.kind == CrashKind::MissingDependency),
            "{:?}",
            report.findings.iter().map(|f| f.kind).collect::<Vec<_>>()
        );

        // 版本冲突（只是版本对不上）：不该算「缺前置」，应给出「模组互不兼容」
        let conflict = "net.fabricmc.loader.impl.FormattedException: Mod resolution encountered an incompatible mod set!\n\
                        \t - Mod 'A' (a) 1.0 requires version 2.0 of b, but only 1.5 is present!\n\
                        \t - Mod 'A' (a) 1.0 is incompatible with 'C' (c) 2.0";
        let report = analyze(conflict);
        assert!(
            !report
                .findings
                .iter()
                .any(|f| f.kind == CrashKind::MissingDependency),
            "版本冲突不应报成缺前置：{:?}",
            report.findings.iter().map(|f| f.kind).collect::<Vec<_>>()
        );
        let inc = report
            .findings
            .iter()
            .find(|f| f.kind == CrashKind::IncompatibleMods);
        assert!(inc.is_some(), "应判为模组互不兼容");
        assert!(!inc.unwrap().evidence.is_empty(), "应带上冲突清单");
    }

    #[test]
    fn fabric_solutions_listed_in_full() {
        let text = "net.fabricmc.loader.impl.FormattedException: Mod resolution encountered an incompatible mod set!\n\
                    A potential solution has been determined, this may resolve your problem:\n\
                    \t - Install fabric-api, any version.\n\
                    \t - Replace mod 'Extra' (extra) 1.0 with any version that is compatible.\n\
                    \n\
                    A potential solution has been determined, this may resolve your problem:\n";
        let solutions = extract_fabric_solutions(text);
        assert_eq!(solutions.len(), 2, "{solutions:?}");
        assert!(solutions[0].contains("fabric-api"));
        assert!(solutions[1].contains("Extra"));

        // 结论里应带上这两条，而不是只有标题行
        let report = analyze(text);
        let f = report
            .findings
            .iter()
            .find(|f| f.kind == CrashKind::FabricSolution)
            .expect("应有 FabricSolution 结论");
        assert!(f.evidence.len() >= 2, "{:?}", f.evidence);
        assert!(f.evidence.iter().any(|e| e.contains("fabric-api")));
        let text_out = report.to_text();
        assert!(text_out.contains("fabric-api"), "{text_out}");
    }
}
