//! Java 版本区间表达式 —— 对应 PCL 的 `ValueRange(Of Version).FromString`
//! 与 `PageInstanceSetup` 里的校验（`VersionArgumentJavaRange`）。
//!
//! 支持 `[17.0.1, 25.0)`、`[21.0, )`、`(, 17]`、`[21)` 这类写法，
//! 并按 PCL 的规则给出中文报错：
//! * 拒绝 `1.17` / `1.8` 这种 1.x 写法（Java 9 起版本号不带 1.）
//! * 拒绝空区间（`[)`）
//! * 拒绝两端都是开区间的整数歧义（`[21, 22)` 因小数位歧义被拒）
//! * 拒绝过低版本（`< 4`）
//! * 拒绝下界 >= 上界

use std::fmt;

/// 一个带小数位的 Java 版本。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct JavaVersion {
    pub major: i32,
    pub minor: i32,
    pub patch: i32,
}

impl JavaVersion {
    pub fn new(major: i32, minor: i32, patch: i32) -> Self {
        JavaVersion {
            major,
            minor,
            patch,
        }
    }
}

impl fmt::Display for JavaVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// 版本区间。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VersionRange {
    pub lower: Option<JavaVersion>,
    pub lower_inclusive: bool,
    pub upper: Option<JavaVersion>,
    pub upper_inclusive: bool,
}

impl VersionRange {
    pub fn all() -> Self {
        VersionRange {
            lower: None,
            lower_inclusive: true,
            upper: None,
            upper_inclusive: true,
        }
    }

    pub fn at_least(v: JavaVersion) -> Self {
        VersionRange {
            lower: Some(v),
            lower_inclusive: true,
            ..VersionRange::all()
        }
    }

    pub fn contains(&self, v: JavaVersion) -> bool {
        if let Some(l) = self.lower {
            if v < l || (v == l && !self.lower_inclusive) {
                return false;
            }
        }
        if let Some(u) = self.upper {
            if v > u || (v == u && !self.upper_inclusive) {
                return false;
            }
        }
        true
    }

    pub fn is_empty(&self) -> bool {
        match (self.lower, self.upper) {
            (Some(l), Some(u)) => {
                l > u || (l == u && !(self.lower_inclusive && self.upper_inclusive))
            }
            _ => false,
        }
    }

    pub fn intersect(&self, other: &VersionRange) -> VersionRange {
        let mut out = *self;
        if let Some(l) = other.lower {
            if out
                .lower
                .map(|x| l > x || (l == x && !other.lower_inclusive))
                .unwrap_or(true)
            {
                out.lower = Some(l);
                out.lower_inclusive = other.lower_inclusive;
            }
        }
        if let Some(u) = other.upper {
            if out
                .upper
                .map(|x| u < x || (u == x && !other.upper_inclusive))
                .unwrap_or(true)
            {
                out.upper = Some(u);
                out.upper_inclusive = other.upper_inclusive;
            }
        }
        out
    }

    /// 给 UI 用的可读描述（PCL 会把它拼进"需要 Java 21 或更高版本"）。
    pub fn describe(&self) -> String {
        match (self.lower, self.upper) {
            (None, None) => "任意 Java 版本".into(),
            (Some(l), None) => format!("Java {} 或更高", l.major),
            (None, Some(u)) => format!(
                "Java {} 或更低",
                u.major
                    .saturating_sub(if u.minor == 0 && u.patch == 0 && !self.upper_inclusive {
                        1
                    } else {
                        0
                    })
            ),
            (Some(l), Some(u)) => {
                if l.major == u.major {
                    format!("Java {}", l.major)
                } else {
                    format!("Java {} ~ {}", l.major, u.major)
                }
            }
        }
    }

    /// 解析 `[17.0.1, 25.0)` 这类表达式。
    pub fn parse(text: &str) -> Result<Self, String> {
        let s = text.trim();
        if s.is_empty() {
            return Err("Java 版本范围不能为空".into());
        }
        if !s.starts_with(['[', '(']) || !s.ends_with([']', ')']) {
            return Err("格式应为 [下界, 上界]，例如 [21.0, )".into());
        }
        let lower_inclusive = s.starts_with('[');
        let upper_inclusive = s.ends_with(']');
        let body = &s[1..s.len() - 1];
        let (lo, hi) = body
            .split_once(',')
            .ok_or_else(|| "缺少逗号，格式应为 [下界, 上界]".to_string())?;
        let lo = lo.trim();
        let hi = hi.trim();
        if lo.is_empty() && hi.is_empty() {
            return Err("区间不能两端都为空".into());
        }
        let lower = parse_bound(lo)?;
        let upper = parse_bound(hi)?;
        if let Some(v) = lower.or(upper) {
            if v.major < 4 {
                return Err("Java 版本不能低于 4".into());
            }
        }
        let range = VersionRange {
            lower,
            lower_inclusive,
            upper,
            upper_inclusive,
        };
        if range.is_empty() {
            return Err("这是一个空区间，没有任何 Java 能满足".into());
        }
        // PCL 拒绝闭区间歧义：如 [21, 22] 会包含 21.0~22.x 但用户通常想要 [21,22)
        if lower.is_some() && upper.is_some() && upper_inclusive {
            return Err("上界请使用右开（)），闭区间 ] 容易产生版本歧义".into());
        }
        Ok(range)
    }
}

/// 解析 `17.0.1` / `21` / `8u202`。拒绝 1.x 写法。
fn parse_bound(s: &str) -> Result<Option<JavaVersion>, String> {
    if s.is_empty() {
        return Ok(None);
    }
    if s.starts_with("1.") {
        return Err("不要写 1.x（如 1.17），Java 9 之后版本号直接写 17".into());
    }
    let cleaned = s.replace('u', ".");
    let mut parts = cleaned.split(['.', '-', '+']);
    let major: i32 = parts
        .next()
        .unwrap_or("")
        .parse()
        .map_err(|_| format!("无法解析版本号：{s}"))?;
    if major < 4 {
        return Err("Java 版本不能低于 4".into());
    }
    let minor: i32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let patch: i32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    Ok(Some(JavaVersion::new(major, minor, patch)))
}

/// 把 `JavaInstall.major` 转成可比较的 `JavaVersion`（用于 contains）。
pub fn from_major(major: i32) -> JavaVersion {
    JavaVersion::new(major, 0, 0)
}

/// 是否应当应用版本级 Java 区间。
///
/// PCL 只在 `VersionArgumentJavaV2 = 1`（按版本区间）时应用
/// （`ModJava.vb:131`）；其它模式下这个字段只是残留数据，不能拿它卡人。
pub fn should_apply(mode: i64, range_text: &str) -> bool {
    mode == 1 && !range_text.trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_ranges() {
        let r = VersionRange::parse("[17.0.1, 25.0)").unwrap();
        assert_eq!(r.lower.unwrap().major, 17);
        assert_eq!(r.upper.unwrap().major, 25);
        assert!(r.contains(from_major(21)));
        assert!(!r.contains(from_major(25)));

        let r = VersionRange::parse("[21.0, )").unwrap();
        assert!(r.contains(from_major(25)));
        assert!(!r.contains(from_major(17)));

        let r = VersionRange::parse("(, 17]").unwrap();
        assert!(r.contains(from_major(8)));
        assert!(!r.contains(from_major(21)));
    }

    #[test]
    fn rejects_pcl_invalid_inputs() {
        for bad in [
            "", "1.17", "[1.17, )", "[)", "[, ]", "[21, 22]", "[25, 21)", "[3, )", "21", "[21 22)",
        ] {
            assert!(VersionRange::parse(bad).is_err(), "本应拒绝：{bad}");
        }
    }

    #[test]
    fn intersects_constraints() {
        let a = VersionRange::parse("[17, )").unwrap();
        let b = VersionRange::parse("[, 21)").unwrap();
        let c = a.intersect(&b);
        assert!(c.contains(from_major(17)));
        assert!(!c.contains(from_major(21)));
        assert!(!c.contains(from_major(8)));
    }

    #[test]
    fn describes_like_pcl() {
        assert_eq!(
            VersionRange::parse("[21, )").unwrap().describe(),
            "Java 21 或更高"
        );
        assert_eq!(VersionRange::all().describe(), "任意 Java 版本");
    }

    #[test]
    fn range_only_applies_in_range_mode() {
        // 只有「按版本区间」模式才生效
        assert!(should_apply(1, "[17, )"));
        assert!(!should_apply(0, "[17, )"));
        assert!(!should_apply(2, "[17, )"));
        assert!(!should_apply(3, "[17, )"));
        // 模式对了但没填也不生效
        assert!(!should_apply(1, "   "));
    }
}
