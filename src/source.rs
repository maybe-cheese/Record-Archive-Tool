//! 출처 문자열만 정규화한다. 미등록 이름은 변경하지 않는다.
use std::collections::BTreeMap;

// 전체 v1.0.0 HTML에서 관측된 정상 이름. 별도 채널 이름은 합치지 않는다.
const CANONICAL: &[&str] = &[
    "Withny", "RPLAY", "TwitCasting", "Twitch", "NicoChannel", "X", "Fantia",
    "niconico", "fc2Live", "Ci-en", "fanbox", "YouTube", "openrec", "chzzk",
    "8181Live", "booth", "rulia-hoshina_fanbox_cc", "v-comm", "hivebee",
    "ronomiya_fanbox_cc", "appfans", "raidori", "mellow-fan", "agefans", "Kick",
    "bilibili", "Connectopia", "ronomiya", "nightmare", "tamaPro", "Candfans",
    "pink-punk-pro", "Fansly", "Pixiv", "senairoame_fanbox_cc", "nijisanji", "stripchat",
];

fn key(raw: &str) -> String {
    raw.chars().filter_map(|c| {
        if c.is_whitespace() || matches!(c, '\u{00ad}' | '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{200e}' | '\u{200f}' | '\u{2060}' | '\u{feff}') {
            return None;
        }
        // ASCII 전각 문자만 접는다. 임의의 다른 문자나 구두점은 삭제하지 않는다.
        let c = if ('\u{ff01}'..='\u{ff5e}').contains(&c) {
            char::from_u32(c as u32 - 0xfee0).unwrap_or(c)
        } else { c };
        Some(c.to_ascii_lowercase())
    }).collect()
}
fn wrapper(c: char) -> bool {
    matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | '《' | '》' | '〈' | '〉' | '「' | '」' | '『' | '』' | '【' | '】' | '"' | '\'')
}
fn lookup(k: &str) -> Option<&'static str> {
    CANONICAL.iter().copied().find(|name| key(name) == k)
}
pub fn normalize(raw: &str) -> String {
    if raw.is_empty() { return String::new(); }
    let k = key(raw);
    let clean = k.trim_matches(wrapper);
    if let Some(name) = lookup(clean) { return name.to_owned(); }
    // 알려진 정상 출처 앞에 숫자/기호만 붙은 경우. 임의 텍스트 접두사는 제거하지 않는다.
    if let Some((prefix, suffix)) = k.rsplit_once('《') {
        if prefix.chars().all(|c| c.is_ascii_digit() || c.is_ascii_punctuation() || matches!(c, '∩' | '《' | '》')) {
            if let Some(name) = lookup(suffix.trim_matches(wrapper)) { return name.to_owned(); }
        }
    }
    // 실제 자료에서 확인한 특정 오기. 다른 임의 접두사에는 확대 적용하지 않는다.
    if k == key("_！merch ！gg code → NYH《Twitch") { return "Twitch".to_owned(); }
    raw.to_owned()
}

pub type Counts = BTreeMap<String, usize>;

pub struct Plan {
    pub mapping: BTreeMap<String, String>,
    pub changes: Vec<(String, String, usize)>,
    pub distinct_after: usize,
    pub changed_rows: usize,
}
impl Plan {
    pub fn build(counts: &Counts) -> Self {
        let mut mapping = BTreeMap::new();
        let mut after = Counts::new();
        let mut changes = Vec::new();
        let mut changed_rows = 0;
        for (raw, &count) in counts {
            let fixed = normalize(raw);
            *after.entry(fixed.clone()).or_default() += count;
            if raw != &fixed {
                changes.push((raw.clone(), fixed.clone(), count));
                changed_rows += count;
            }
            mapping.insert(raw.clone(), fixed);
        }
        Self { mapping, changes, distinct_after: after.len(), changed_rows }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn observed_aliases_and_unicode() {
        for (raw, fixed) in [
            ("rplay", "RPLAY"), ("rPlay", "RPLAY"), ("3《RPLAY", "RPLAY"),
            (" Ｒ ＰＬＡＹ\u{200b} ", "RPLAY"), ("《RPLAY》", "RPLAY"),
            (")《X", "X"), ("3《TWITCH", "Twitch"), ("∩_)《Withny", "Withny"),
            ("_《Withny", "Withny"), ("《Withny", "Withny"),
            ("Ci－en", "Ci-en"), ("Twitcasting", "TwitCasting"), ("Nicochannel", "NicoChannel"),
            ("_！merch ！gg code → NYH《Twitch", "Twitch"), ("", ""),
            ("unlisted《Twitch", "unlisted《Twitch"), ("Twitch2", "Twitch2"),
            ("ronomiya_fanbox_cc", "ronomiya_fanbox_cc"), ("Platform", "Platform"),
            (" unknown\u{200b} ", " unknown\u{200b} "),
        ] {
            assert_eq!(normalize(raw), fixed, "{raw:?}");
            assert_eq!(normalize(fixed), fixed);
        }
    }
    #[test]
    fn plan_counts_and_empty_preservation() {
        let counts = Counts::from([("rplay".into(), 2), ("RPLAY".into(), 3), ("".into(), 4), ("Unknown".into(), 1)]);
        let p = Plan::build(&counts);
        assert_eq!(p.distinct_after, 3);
        assert_eq!(p.changed_rows, 2);
        assert_eq!(p.mapping.get("rplay").map(String::as_str), Some("RPLAY"));
        assert_eq!(p.mapping.get("").map(String::as_str), Some(""));
    }
}
