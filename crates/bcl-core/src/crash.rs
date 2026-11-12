//! 崩溃分析 —— 对应 PCL 的 `ModCrash.vb`（`CrashAnalyzer`）。
//!
//! PCL 的做法是分三轮匹配：`AnalyzeCrit1/2/3`，逐层从日志里找特征串，
//! 最后拼成一段人话。这里把常见的崩溃模式整理成一张规则表。

use std::collections::BTreeSet;

/// 崩溃原因分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CrashKind {
    /// Java 版本不匹配
    JavaVersion,
    /// 内存不足
    OutOfMemory,
    /// 缺少前置 Mod
    MissingDependency,
    /// Mod 冲突
    ModConflict,
    /// 显卡 / OpenGL 问题
    Graphics,
    /// Mixin 注入失败
    Mixin,
    /// 资源包 / 数据包错误
    ResourcePack,
    /// 存档损坏
    CorruptedWorld,
    /// 权限 / 文件占用
    Permission,
    /// 未知
    Unknown,
}

impl CrashKind {
    pub fn title(self) -> &'static str {
        match self {
            CrashKind::JavaVersion => "Java 版本不匹配",
            CrashKind::OutOfMemory => "内存不足",
            CrashKind::MissingDependency => "缺少前置模组",
            CrashKind::ModConflict => "模组冲突",
            CrashKind::Graphics => "显卡驱动或 OpenGL 问题",
            CrashKind::Mixin => "Mixin 注入失败",
            CrashKind::ResourcePack => "资源包错误",
            CrashKind::CorruptedWorld => "存档损坏",
            CrashKind::Permission => "文件权限或占用",
            CrashKind::Unknown => "未知原因",
        }
    }

    pub fn advice(self) -> &'static str {
        match self {
            CrashKind::JavaVersion => {
                "换成游戏要求的 Java 版本（日志里会写需要哪个）；也可以在设置里让启动器自动选择。"
            }
            CrashKind::OutOfMemory => "调大内存分配，或减少同时加载的模组。",
            CrashKind::MissingDependency => "安装日志里提示缺失的前置模组。",
            CrashKind::ModConflict => "逐个禁用可疑模组定位冲突项。",
            CrashKind::Graphics => {
                "更新显卡驱动；必要时加 -Dorg.lwjgl.opengl.Display.allowSoftwareOpenGL=true。"
            }
            CrashKind::Mixin => "某个模组与当前加载器版本不兼容，检查其 Mixin 目标类是否存在。",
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
}

impl CrashReport {
    /// 主要结论（第一条）。
    pub fn primary(&self) -> Option<&Finding> {
        self.findings.first()
    }

    /// 把分析结果写成报告文件（对标 PCL 的 `CrashAnalyzer.Output`）。
    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        let mut text = String::new();
        text.push_str("==== BCL 崩溃分析报告 ====\n");
        text.push_str(&format!(
            "生成时间：{}\n\n",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
        ));
        text.push_str(&self.to_text());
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
        report.push_str(&self.to_text());
        zip.start_file("crash-report.txt", opts)?;
        zip.write_all(report.as_bytes())?;

        if !launcher_logs.is_empty() {
            zip.start_file("launcher.log", opts)?;
            zip.write_all(launcher_logs.join("\n").as_bytes())?;
        }

        if let Some(dir) = instance_dir {
            // 游戏日志
            for (src, name) in [
                (dir.join("logs").join("latest.log"), "logs/latest.log"),
                (dir.join("logs").join("debug.log"), "logs/debug.log"),
            ] {
                if let Ok(data) = std::fs::read(&src) {
                    zip.start_file(name, opts)?;
                    zip.write_all(&data)?;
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
                        zip.write_all(&data)?;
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
        if self.findings.is_empty() {
            out.push_str("未能定位具体原因。\n");
        } else {
            for (i, f) in self.findings.iter().enumerate() {
                out.push_str(&format!("{}. {}\n", i + 1, f.kind.title()));
                out.push_str(&format!("   建议：{}\n", f.kind.advice()));
                if f.kind == CrashKind::JavaVersion {
                    if let Some(major) = f
                        .evidence
                        .iter()
                        .find_map(|e| java_major_from_log(e))
                        .or_else(|| {
                            self.findings.iter().find_map(|x| {
                                x.evidence.iter().find_map(|e| java_major_from_log(e))
                            })
                        })
                    {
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

const RULES: &[Rule] = &[
    Rule {
        kind: CrashKind::OutOfMemory,
        patterns: &[
            "java.lang.OutOfMemoryError",
            "GC overhead limit exceeded",
            "There is insufficient memory for the Java Runtime",
            "Could not reserve enough space for object heap",
        ],
    },
    Rule {
        kind: CrashKind::JavaVersion,
        patterns: &[
            "UnsupportedClassVersionError",
            "has been compiled by a more recent version of the Java Runtime",
            "java.lang.NoClassDefFoundError: java/lang/record",
            "class file version",
        ],
    },
    Rule {
        kind: CrashKind::Mixin,
        patterns: &[
            "Mixin apply failed",
            "org.spongepowered.asm.mixin.transformer.throwables",
            "MixinTransformerError",
            "InvalidMixinException",
            "mixin injection",
        ],
    },
    Rule {
        kind: CrashKind::MissingDependency,
        patterns: &[
            "Missing or unsupported mandatory dependencies",
            "requires any version of",
            "Mod ID:",
            "java.lang.NoClassDefFoundError",
            "NoSuchMethodError",
            "net.minecraftforge.fml.ModLoadingException",
        ],
    },
    Rule {
        kind: CrashKind::ModConflict,
        patterns: &[
            "Duplicate mod",
            "Attempted to register a duplicate",
            "already registered",
            "Conflicting mods",
            "net.minecraftforge.fml.common.DuplicateModsFoundException",
        ],
    },
    Rule {
        kind: CrashKind::Graphics,
        patterns: &[
            "org.lwjgl.LWJGLException",
            "Failed to create display",
            "GLFW error",
            "Pixel format not accelerated",
            "The driver does not appear to support OpenGL",
            "OpenGL 3.2",
        ],
    },
    Rule {
        kind: CrashKind::ResourcePack,
        patterns: &[
            "Unable to load resource pack",
            "Failed to load pack",
            "Invalid pack format",
        ],
    },
    Rule {
        kind: CrashKind::CorruptedWorld,
        patterns: &[
            "Failed to load chunk",
            "Region file",
            "java.util.zip.ZipException",
            "Chunk file at",
        ],
    },
    Rule {
        kind: CrashKind::Permission,
        patterns: &[
            "java.nio.file.AccessDeniedException",
            "The process cannot access the file",
            "Read-only file system",
            "Permission denied",
        ],
    },
];

/// 从 `class file version 69.0` 这类文本推出需要哪个 Java 主版本。
///
/// Java 主版本与 class 文件版本固定相差 44（Java 8 → 52，21 → 65，25 → 69）。
pub fn java_major_from_log(text: &str) -> Option<i32> {
    let idx = text.find("class file version")?;
    let rest = &text[idx + "class file version".len()..];
    let num: String = rest
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let class_version: i32 = num.parse().ok()?;
    let major = class_version - 44;
    (major >= 8).then_some(major)
}

/// 判断日志是否代表一次崩溃。
pub fn looks_like_crash(text: &str) -> bool {
    text.contains("---- Minecraft Crash Report ----")
        || text.contains("A fatal error has been detected")
        || text.contains("Exception in thread \"main\"")
        || text.contains("Uncaught exception in thread")
        || text.contains("java.lang.OutOfMemoryError")
        || text.contains("Exiting with code")
        || text.contains("Caught exception")
}

/// 从日志里抽模组名。
pub fn extract_mods(text: &str) -> Vec<String> {
    let mut mods = BTreeSet::new();

    for line in text.lines() {
        let t = line.trim();
        // Forge 风格：`mod_id: Mod Name (modid:version)`
        if let Some(idx) = t.find("(modid:") {
            let name = t[..idx].trim();
            if !name.is_empty() && name.len() < 80 {
                mods.insert(name.to_string());
            }
        }
        // Fabric 风格：`- fabric-api 0.92.2+1.20.1`
        if let Some(rest) = t.strip_prefix("- ") {
            let name = rest.split_whitespace().next().unwrap_or("");
            if name.contains('-') && name.len() < 60 && !name.contains('/') {
                mods.insert(name.to_string());
            }
        }
    }

    mods.into_iter().collect()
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

    // 排序：先具体、后笼统
    report.findings.sort_by_key(|f| match f.kind {
        CrashKind::OutOfMemory => 0,
        CrashKind::JavaVersion => 1,
        CrashKind::MissingDependency => 2,
        CrashKind::ModConflict => 3,
        CrashKind::Mixin => 4,
        CrashKind::Graphics => 5,
        CrashKind::Permission => 6,
        CrashKind::ResourcePack => 7,
        CrashKind::CorruptedWorld => 8,
        CrashKind::Unknown => 9,
    });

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
        let lower = line.to_lowercase();
        for m in mods {
            if lower.contains(&m.to_lowercase()) && !hit.contains(m) {
                hit.push(m.clone());
            }
        }
        if hit.len() >= 5 {
            break;
        }
    }
    hit
}

/// 从实例目录收集日志并分析。
///
/// 优先看 `crash-reports/` 里最新的报告，其次 `logs/latest.log`，
/// 最后才用 PCL 捕获的实时输出（通常信息最少）。
pub fn collect_and_analyze(
    instance_dir: &std::path::Path,
    recent_output: &[String],
) -> CrashReport {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();

    // 1. 崩溃报告（最新优先）
    let crash_dir = instance_dir.join("crash-reports");
    if let Ok(entries) = std::fs::read_dir(&crash_dir) {
        let mut reports: Vec<(std::time::SystemTime, std::path::PathBuf)> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("txt"))
            .filter_map(|p| {
                let modified = std::fs::metadata(&p).ok()?.modified().ok()?;
                Some((modified, p))
            })
            .collect();
        reports.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
        candidates.extend(reports.into_iter().map(|(_, p)| p));
    }

    // 2. latest.log
    let latest = instance_dir.join("logs").join("latest.log");
    if latest.is_file() {
        candidates.push(latest);
    }

    for path in candidates {
        if let Ok(text) = std::fs::read_to_string(&path) {
            if looks_like_crash(&text) {
                log::info!("分析崩溃日志：{}", path.display());
                return analyze(&text);
            }
        }
    }

    // 3. 退回到实时输出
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

        let report = collect_and_analyze(&dir, &[]);
        assert!(report.is_crash);
        assert_eq!(report.primary().unwrap().kind, CrashKind::OutOfMemory);
    }

    #[test]
    fn falls_back_to_recent_output() {
        let dir = std::env::temp_dir().join("bcl-crash-empty");
        let _ = std::fs::create_dir_all(&dir);
        let report = collect_and_analyze(&dir, &["java.lang.OutOfMemoryError".to_string()]);
        assert!(report.is_crash);
    }

    #[test]
    fn report_text_contains_advice() {
        let log = "---- Minecraft Crash Report ----\njava.lang.OutOfMemoryError\n";
        let text = analyze(log).to_text();
        assert!(text.contains("内存不足"));
        assert!(text.contains("建议"));
    }
}
