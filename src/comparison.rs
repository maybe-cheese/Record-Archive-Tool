//! Compare the previous archive's rendered records, not spreadsheet row numbers.
use crate::Record;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::{collections::{BTreeSet, HashMap}, error::Error, path::Path};

#[derive(Debug, Clone)]
pub struct Item { pub actor: String, pub date: String, pub title: String, pub source: String, pub favorite: bool }
impl From<&Record> for Item {
    fn from(r: &Record) -> Self { Self { actor: r.sw.clone(), date: r.dt.clone(), title: r.tt.clone(), source: r.sc.clone(), favorite: false } }
}
#[derive(Debug, Clone)]
pub struct Changed { pub before: Item, pub after: Item, pub files_changed: bool }
#[derive(Debug, Clone)]
pub struct Comparison {
    pub old_count: usize, pub new_count: usize,
    pub added: Vec<Item>, pub removed: Vec<Item>, pub changed: Vec<Changed>,
    pub new_actors: Vec<String>, pub favorite_added: usize,
}

pub fn read(path: &Path, new: &[Record], favorites: &[String]) -> Result<Comparison, Box<dyn Error>> {
    let html = std::fs::read_to_string(path)?;
    let bytes = STANDARD.decode(crate::archive_server::payload(&html)?)?;
    drop(html);
    let reader = std::io::BufReader::new(flate2::read::GzDecoder::new(bytes.as_slice()));
    let old: Vec<Record> = serde_json::from_reader(reader)?;
    Ok(compare(&old, new, favorites))
}

// Recognized service IDs ignore access keys and address variants; unknown
// formats are matched by exact URL only, never by a guessed partial ID.
fn mega_key(url: &str) -> String {
    let valid = |s: &str| !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    let token = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    let rest = url.strip_prefix("https://mega.nz/").or_else(|| url.strip_prefix("https://mega.co.nz/"));
    if let Some(rest) = rest {
        if let Some((kind, tail)) = rest.split_once('/') {
            if matches!(kind, "file" | "folder") {
                let (id, fragment) = tail.split_once('#').map_or((tail, None), |(a,b)| (a,Some(b)));
                if valid(id) {
                    if let Some(f) = fragment {
                        let parts: Vec<_> = f.split('/').collect();
                        if let [key, child_kind, child] = parts.as_slice() {
                            if kind == "folder" && token(key) && matches!(*child_kind, "file" | "folder") && valid(child) {
                                return format!("mega:folder:{id}:{child_kind}:{child}");
                            }
                        }
                    }
                    if fragment.map_or(true, token) { return format!("mega:{kind}:{id}"); }
                }
            }
        }
        for (prefix, kind) in [("#!", "file"), ("#F!", "folder")] {
            if let Some(tail) = rest.strip_prefix(prefix) {
                let (id, key) = tail.split_once('!').map_or((tail,None), |(a,b)| (a,Some(b)));
                if valid(id) && key.map_or(true, token) { return format!("mega:{kind}:{id}"); }
            }
        }
    }
    format!("mega-url:{url}")
}
fn telegram_key(url: &str) -> String {
    if crate::telegram::valid_post(url) {
        let parts: Vec<_> = url["https://t.me/".len()..].split(['?', '#']).next().unwrap_or("").split('/').collect();
        let post = parts.last().unwrap_or(&"").trim_start_matches('0');
        if parts[0] == "c" { return format!("telegram:private:{}:{post}", parts[1].trim_start_matches('0')); }
        return format!("telegram:public:{}:{post}", parts[0].to_ascii_lowercase());
    }
    format!("telegram-url:{url}")
}
fn unique_links(records: &[Record]) -> HashMap<String, Option<usize>> {
    let mut result = HashMap::new();
    for (i,r) in records.iter().enumerate() {
        for key in r.lk.iter().filter(|l| !l.url.is_empty()).map(|l| mega_key(&l.url))
            .chain(r.tg.iter().filter(|l| !l.url.is_empty()).map(|l| telegram_key(&l.url))) {
            result.entry(key).and_modify(|owner| { if *owner != Some(i) { *owner = None; } }).or_insert(Some(i));
        }
    }
    result
}
fn compare(old: &[Record], new: &[Record], favorites: &[String]) -> Comparison {
    let mut old_matched = vec![false; old.len()];
    let mut new_matched = vec![false; new.len()];
    // Equality is checked by HashMap, so hash collisions do not become matches.
    // A stack of indices preserves the multiplicity of identical rows.
    let mut exact: HashMap<&Record, Vec<usize>> = HashMap::new();
    for (i,r) in old.iter().enumerate() { exact.entry(r).or_default().push(i); }
    for (j,r) in new.iter().enumerate() {
        if let Some(i) = exact.get_mut(r).and_then(Vec::pop) { old_matched[i] = true; new_matched[j] = true; }
    }
    drop(exact);
    // shortcut: a row with no shared unique link cannot be identified after editing; upgrade only with a stable source broadcast ID.
    let old_links = unique_links(old);
    let new_links = unique_links(new);
    let mut forward = vec![BTreeSet::new(); old.len()];
    let mut reverse = vec![BTreeSet::new(); new.len()];
    for (key, owner) in &old_links {
        if let (Some(i), Some(Some(j))) = (owner, new_links.get(key)) {
            forward[*i].insert(*j); reverse[*j].insert(*i);
        }
    }
    let mut changed = Vec::new();
    for (j, candidates) in reverse.iter().enumerate() {
        if new_matched[j] || candidates.len() != 1 { continue; }
        let i = *candidates.first().unwrap();
        if old_matched[i] || forward[i].len() != 1 { continue; }
        old_matched[i] = true; new_matched[j] = true;
        changed.push(Changed { before: (&old[i]).into(), after: (&new[j]).into(),
            files_changed: old[i].lk != new[j].lk || old[i].tg != new[j].tg || old[i].sz != new[j].sz || old[i].hl != new[j].hl });
    }
    let mut added: Vec<Item> = new.iter().zip(new_matched).filter(|(_, matched)| !*matched).map(|(r,_)| r.into()).collect();
    let removed = old.iter().zip(old_matched).filter(|(_, matched)| !*matched).map(|(r,_)| r.into()).collect();
    let old_actors: BTreeSet<_> = old.iter().map(|r| r.sw.as_str()).collect();
    let new_actors = new.iter().map(|r| r.sw.as_str()).filter(|s| !s.trim().is_empty() && !old_actors.contains(s)).collect::<BTreeSet<_>>().into_iter().map(str::to_owned).collect();
    let names: BTreeSet<_> = favorites.iter().map(String::as_str).collect();
    for item in &mut added { item.favorite = names.contains(item.actor.as_str()); }
    let favorite_added = added.iter().filter(|r| r.favorite).count();
    Comparison { old_count: old.len(), new_count: new.len(), added, removed, changed, new_actors, favorite_added }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(actor: &str, title: &str, urls: &[&str]) -> Record {
        let mut r = crate::make_record([actor.into(), "2026-12-07".into(), title.into(), "source".into(), "".into(), "".into(), "".into()]);
        r.lk = urls.iter().map(|url| crate::Link { url: (*url).into(), ext: "MP4".into(), size: "".into() }).collect(); r.hl = !r.lk.is_empty(); r
    }
    #[test] fn reordered_duplicates_changes_and_favorites() {
        let old = [row("A","same",&[]),row("A","same",&[]),row("B","before",&["https://mega.nz/file/x#key"]),row("C","gone",&[])];
        let new = [row("B","after",&["https://mega.co.nz/#!x!newkey"]),row("A","same",&[]),row("D","added",&[])];
        let r = compare(&old,&new,&["D".into()]);
        assert_eq!((r.old_count,r.new_count,r.added.len(),r.removed.len(),r.changed.len(),r.favorite_added),(4,3,1,2,1,1));
        assert_eq!(r.new_actors,vec!["D"]); assert_eq!(r.changed[0].before.title,"before"); assert_eq!(r.changed[0].after.title,"after"); assert!(r.changed[0].files_changed);
        let reordered = [row("C","gone",&[]),row("A","same",&[]),row("B","before",&["https://mega.nz/file/x#key"]),row("A","same",&[])];
        let r = compare(&old,&reordered,&[]); assert!(r.added.is_empty() && r.removed.is_empty() && r.changed.is_empty());
    }
    #[test] fn ambiguous_or_replaced_links_are_not_guessed() {
        let a="https://mega.nz/file/a#k"; let b="https://mega.nz/file/b#k";
        let old=[row("A","old",&[a,b])]; let new=[row("A","one",&[a]),row("A","two",&[b])];
        let r=compare(&old,&new,&[]); assert_eq!((r.added.len(),r.removed.len(),r.changed.len()),(2,1,0));
        let old=[row("A","old",&[a]),row("B","same",&[a])]; let new=[row("A","new",&[a]),row("B","same",&[a])];
        let r=compare(&old,&new,&[]); assert_eq!((r.added.len(),r.removed.len(),r.changed.len()),(1,1,0));
        assert_eq!(telegram_key("https://t.me/c/001/9/007?single"),telegram_key("https://t.me/c/1/7"));
        assert_ne!(mega_key("https://mega.nz/folder/x#key/file/y"),mega_key("https://mega.nz/folder/x#key"));
        let old=[row("A","same",&[a])]; let new=[row("A","same",&[b])];
        let r=compare(&old,&new,&[]); assert_eq!((r.added.len(),r.removed.len(),r.changed.len()),(1,1,0));
    }
}
