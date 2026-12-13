//! 日志脱敏 —— 对应 PCL 的 `FilterAccessToken` / `FilterUserName`。
//!
//! 用户把崩溃报告发到群里/论坛时，日志里常带：
//!
//! * `--accessToken 0f3a...`（正版令牌，泄露等于账号被盗）；
//! * `C:\Users\张三\...` / `/Users/张三/...`（真实用户名）。
//!
//! PCL 在导出错误报告前会把这两类内容打码（保留首尾各 5 位，便于比对）。
//! 这里做同样的处理，并且**默认开启**——宁可少点信息，也不要泄露凭据。
//!
//! 打码用等长掩码，保持日志对齐，方便用户仍能看出原文长度。

/// 打码字符。
pub const MASK: char = '*';

/// 打码 `accessToken` 后面的令牌（对应 PCL `FilterAccessToken`）。
///
/// 规则与 PCL 一致：保留前 5 位与后 5 位，中间全部替换成掩码。
pub fn filter_access_token(raw: &str, mask: char) -> String {
    // 令牌出现的位置不止 `--accessToken`：1.6 及更早用的是
    // `--session <token>`（`${auth_session}` 展开后就是原始令牌），
    // 漏掉它等于令牌照样进了日志。
    //
    // 关键字不能带尾随空格一起匹配：Windows 上命令行一律加引号，
    // 写成 `"--accessToken" "0f3a…"`，带空格的 pattern 匹配不到，
    // 令牌会原样进日志。所以这里先认关键字，再吃掉它与令牌之间的
    // 分隔符（空白 / 引号 / `=`）。
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    loop {
        let Some((_, key_end)) = find_token_key(rest) else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..key_end]);
        let after_key = &rest[key_end..];
        let sep_end = after_key
            .char_indices()
            .find(|(_, c)| !is_arg_sep(*c))
            .map(|(i, _)| i)
            .unwrap_or(after_key.len());
        out.push_str(&after_key[..sep_end]);
        let body = &after_key[sep_end..];
        let token_end = body
            .char_indices()
            .find(|(_, c)| is_arg_sep(*c))
            .map(|(i, _)| i)
            .unwrap_or(body.len());
        let (token, after) = body.split_at(token_end);
        out.push_str(&mask_token(token, mask));
        rest = after;
    }
    out
}

/// 参数分隔字符：空白、引号、`=`（`--accessToken=xxx` 的写法）。
fn is_arg_sep(c: char) -> bool {
    c.is_whitespace() || c == '"' || c == '\'' || c == '='
}

/// 找下一个令牌关键字，返回 `(关键字起点, 关键字终点)`。
///
/// 关键字后面必须紧跟分隔符，避免把 `--sessionId` 这类参数误当令牌位。
fn find_token_key(text: &str) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    for needle in ["accessToken", "--session"] {
        let hit = text.match_indices(needle).find(|(i, _)| {
            match text[i + needle.len()..].chars().next() {
                None => true,
                Some(c) => is_arg_sep(c),
            }
        });
        let Some((i, _)) = hit else {
            continue;
        };
        let better = match best {
            Some((j, _)) => i < j,
            None => true,
        };
        if better {
            best = Some((i, i + needle.len()));
        }
    }
    best
}

/// 把当前登录的令牌在全文里替换掉（对应 PCL 的第二条规则）。
///
/// `uuid == token` 时不打码（离线账号两者相同，打了反而看不出是谁）。
pub fn filter_current_token(raw: &str, token: &str, uuid: &str, mask: char) -> String {
    if token.len() < 10 || token == uuid {
        return raw.to_string();
    }
    if !raw.to_lowercase().contains(&token.to_lowercase()) {
        return raw.to_string();
    }
    // 大小写不敏感替换
    let mut out = String::with_capacity(raw.len());
    let lower_raw = raw.to_lowercase();
    let lower_tok = token.to_lowercase();
    let mut start = 0;
    while let Some(pos) = lower_raw[start..].find(&lower_tok) {
        let abs = start + pos;
        out.push_str(&raw[start..abs]);
        // 用实际匹配到的原文打码，保留大小写
        out.push_str(&mask_token(&raw[abs..abs + token.len()], mask));
        start = abs + token.len();
    }
    out.push_str(&raw[start..]);
    out
}

/// 打码路径里的用户名（对应 PCL `FilterUserName`）。
///
/// 处理 `C:\Users\xxx`、`/Users/xxx`、`C:/Users/xxx` 三种写法。
pub fn filter_user_name(raw: &str, mask: char) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    loop {
        let mut found: Option<(usize, &str)> = None;
        for pat in ["\\Users\\", "/Users/", "\\users\\", "/users/"] {
            if let Some(i) = rest.find(pat) {
                let better = match found {
                    Some((j, _)) => i < j,
                    None => true,
                };
                if better {
                    found = Some((i, pat));
                }
            }
        }
        let Some((idx, pat)) = found else {
            out.push_str(rest);
            break;
        };
        let cut = idx + pat.len();
        out.push_str(&rest[..cut]);
        let tail = &rest[cut..];
        let sep = if pat.contains('\\') { '\\' } else { '/' };
        let end = tail.find(sep).unwrap_or(tail.len());
        let (name, after) = tail.split_at(end);
        out.push_str(&name.chars().map(|_| mask).collect::<String>());
        rest = after;
    }
    out
}

/// 快速判断：这段文本里有没有需要打码的内容。
///
/// 日志器每条记录都会调用 [`sanitize`]，先做一次廉价的子串检查避免无谓复制。
pub fn needs_mask(text: &str) -> bool {
    // 同 [`filter_access_token`]：不能带尾随空格，否则 Windows 上
    // `"--accessToken" "xxx"` 这种加引号的命令行会被判成"无需脱敏"。
    text.contains("accessToken") || text.contains("--session")
}

/// 一次性脱敏：令牌 + 用户名。
pub fn sanitize(raw: &str, token: Option<&str>, uuid: Option<&str>) -> String {
    let mut s = filter_access_token(raw, MASK);
    if let Some(t) = token.filter(|t| !t.is_empty()) {
        s = filter_current_token(&s, t, uuid.unwrap_or(""), MASK);
    }
    filter_user_name(&s, MASK)
}

/// 保留首尾各 5 位，中间打码；长度不足 12 位就全打码。
fn mask_token(token: &str, mask: char) -> String {
    let chars: Vec<char> = token.chars().collect();
    if chars.len() < 12 {
        return chars.iter().map(|_| mask).collect();
    }
    let head: String = chars[..5].iter().collect();
    let tail: String = chars[chars.len() - 5..].iter().collect();
    let mid: String = std::iter::repeat(mask).take(chars.len() - 10).collect();
    format!("{head}{mid}{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "0f3a9b8c7d6e5f4a3b2c1d0e9f8a7b6c";

    #[test]
    fn masks_access_token_keeping_edges() {
        let raw = format!("--accessToken {TOKEN} --uuid abc");
        let out = filter_access_token(&raw, MASK);
        assert!(out.starts_with("--accessToken 0f3a9"));
        assert!(out.ends_with("7b6c --uuid abc"));
        assert!(!out.contains(TOKEN));
        assert!(out.contains("**********"));
    }

    #[test]
    fn masks_current_token_any_case() {
        let raw = format!("token={} done", TOKEN.to_uppercase());
        let out = filter_current_token(&raw, TOKEN, "uuid-1", MASK);
        assert!(!out.to_lowercase().contains(TOKEN));
        assert!(out.starts_with("token=0F3A9"));
        assert!(out.ends_with("7B6C done"));
    }

    #[test]
    fn does_not_mask_when_token_equals_uuid() {
        let raw = format!("token={TOKEN}");
        assert_eq!(filter_current_token(&raw, TOKEN, TOKEN, MASK), raw);
    }

    #[test]
    fn masks_windows_and_unix_user_paths() {
        let win = r"java.io.FileNotFoundException: C:\Users\张三\Desktop\.minecraft\a.log";
        let out = filter_user_name(win, MASK);
        assert!(out.contains(r"C:\Users\**"), "实际：{out}");
        assert!(!out.contains("张三"));

        let unix = "/home/not-used /Users/alice/Library/x";
        let out2 = filter_user_name(unix, MASK);
        assert!(out2.contains("/Users/*****"));
        assert!(!out2.contains("alice"));
    }

    #[test]
    fn sanitize_combines_both() {
        let raw = format!("C:\\Users\\bob\\log --accessToken {TOKEN}");
        let out = sanitize(&raw, Some(TOKEN), Some("uuid-2"));
        assert!(!out.contains("bob"));
        assert!(!out.contains(TOKEN));
    }

    #[test]
    fn short_tokens_are_fully_masked() {
        assert_eq!(mask_token("abc", MASK), "***");
        assert_eq!(mask_token("0123456789ab", MASK), "01234**789ab");
    }

    #[test]
    fn masks_quoted_token_in_windows_command_line() {
        // Windows 上所有参数都加双引号：`"--accessToken" "TOKEN"`。
        // 旧实现只认 `accessToken `（引号后直接空格），这条路径令牌是明文的。
        let raw =
            format!("\"--session\" \"{TOKEN}\" \"--accessToken\" \"{TOKEN}\" --width \"854\"");
        let out = filter_access_token(&raw, MASK);
        assert!(!out.contains(TOKEN), "令牌不能明文出现：{out}");
        assert!(out.contains("\"--accessToken\" \"0f3a9"), "{out}");
        assert!(out.ends_with("--width \"854\""), "{out}");
    }

    #[test]
    fn masks_token_joined_by_equals() {
        let raw = format!("--accessToken={TOKEN} --uuid abc");
        let out = filter_access_token(&raw, MASK);
        assert!(!out.contains(TOKEN), "{out}");
        assert!(out.starts_with("--accessToken=0f3a9"), "{out}");
    }

    #[test]
    fn quoted_token_needs_mask() {
        let raw = format!("\"--accessToken\" \"{TOKEN}\"");
        assert!(needs_mask(&raw));
    }

    #[test]
    fn masks_token_after_session_flag_too() {
        // 1.6 及更早用 `--session <token>`，与 `--accessToken` 同样要打码
        let raw = format!("--session {TOKEN} --uuid abc");
        let out = filter_access_token(&raw, MASK);
        assert!(!out.contains(TOKEN), "session 后的令牌也必须打码：{out}");
        assert!(out.starts_with("--session 0f3a9"), "{out}");
        // 两个都出现时都要打
        let both = format!("--session {TOKEN} --accessToken {TOKEN} done");
        let out2 = filter_access_token(&both, MASK);
        assert!(!out2.contains(TOKEN), "{out2}");
        assert!(out2.ends_with("done"));
    }
}
