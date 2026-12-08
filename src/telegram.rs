use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct Preview { pub url: String, pub name: String }

#[derive(Default)]
pub struct Stats { pub accepted: usize, pub bad_json: usize, pub rejected: usize }

// Accept only HTTPS Telegram message links. No external request is made.
// Preserve the original URL, including optional query parameters.
pub(crate) fn valid_post(url: &str) -> bool {
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) { return false; }
    let Some(rest) = url.strip_prefix("https://t.me/") else { return false; };
    let path = rest.split(['?', '#']).next().unwrap_or("");
    let parts: Vec<_> = path.split('/').collect();
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && s.bytes().any(|b| b != b'0');
    let username = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') && !matches!(s.to_ascii_lowercase().as_str(), "c" | "joinchat" | "login" | "proxy" | "share" | "addlist" | "boost" | "contact" | "invoice" | "giftcode" | "s");
    match parts.as_slice() {
        ["c", channel, post] => number(channel) && number(post),
        ["c", channel, thread, post] => number(channel) && number(thread) && number(post),
        [user, post] => username(user) && number(post),
        [user, thread, post] => username(user) && number(thread) && number(post),
        _ => false,
    }
}

pub fn parse(text: &str, stats: &mut Stats) -> Vec<Preview> {
    if text.trim().is_empty() { return Vec::new(); }
    let Ok(data) = serde_json::from_str::<Value>(text) else { stats.bad_json += 1; return Vec::new(); };
    let Some(items) = data.get("TelegramLinks").and_then(Value::as_array) else { stats.bad_json += 1; return Vec::new(); };
    let mut previews = Vec::with_capacity(items.len());
    for item in items {
        let Some(url) = item.get("TelegramLink").and_then(Value::as_str).map(str::trim).filter(|u| valid_post(u)) else { stats.rejected += 1; continue; };
        let name = item.get("FileNames").and_then(Value::as_str).unwrap_or("").trim();
        previews.push(Preview { url: url.to_owned(), name: name.to_owned() });
        stats.accepted += 1;
    }
    previews
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn links_and_errors() {
        let mut stats = Stats::default();
        let items = parse(r#"{"TelegramLinks":[{"TelegramLink":"https://t.me/c/123/45","FileNames":"a.m4a"},{"TelegramLink":"https://t.me/example_channel/46"},{"TelegramLink":"https://t.me.evil.example/c/123/45"},{"TelegramLink":"javascript:alert(1)"},null]}"#, &mut stats);
        assert_eq!(items.len(), 2);
        assert_eq!(stats.accepted, 2);
        assert_eq!(stats.rejected, 3);
        assert!(parse("{broken", &mut stats).is_empty());
        assert_eq!(stats.bad_json, 1);
        assert!(parse("", &mut stats).is_empty());
        assert!(valid_post("https://t.me/c/123/5/46?single"));
        assert!(!valid_post("https://t.me/c/123/0"));
    }
}
