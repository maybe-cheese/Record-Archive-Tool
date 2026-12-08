//! Link-open attempts, independent of archive rows. Never store raw URLs or MEGA keys.
use rusqlite::{params, Connection, Result, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
#[cfg(any(windows,test))]
use rusqlite::OptionalExtension;

#[derive(Debug, Serialize, PartialEq)]
pub struct Entry { pub key: String, pub first_open: i64, pub last_open: i64, pub count: i64 }

pub fn init(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS link_history (
        link_key TEXT PRIMARY KEY NOT NULL,
        first_open INTEGER NOT NULL, last_open INTEGER NOT NULL,
        open_count INTEGER NOT NULL CHECK(open_count > 0)
    );
    CREATE TABLE IF NOT EXISTS link_events (
        id INTEGER PRIMARY KEY AUTOINCREMENT, link_key TEXT NOT NULL,
        opened_at INTEGER NOT NULL, actor TEXT NOT NULL, title TEXT NOT NULL,
        broadcast_date TEXT NOT NULL, file_name TEXT NOT NULL, file_type TEXT NOT NULL,
        file_size TEXT NOT NULL, method TEXT NOT NULL
    );
    CREATE INDEX IF NOT EXISTS link_events_key ON link_events(link_key);")
}

pub fn valid_key(key: &str) -> bool {
    if key.len() > 256 { return false; }
    let parts: Vec<_> = key.split(':').collect();
    let handle = |s: &str| !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    let num = |s: &str| !s.is_empty() && s.len() <= 32 && !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit());
    let hex = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    match parts.as_slice() {
        ["mega", "file" | "folder", id] => handle(id),
        ["mega", "folder", id, "file" | "folder", child] => handle(id) && handle(child),
        ["mega", "sha256", digest] => hex(digest),
        ["telegram", "private", channel, post] => num(channel) && num(post),
        ["telegram", "public", user, post] => !user.is_empty() && user.len() <= 64 && user.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') && num(post),
        _ => false,
    }
}

fn entry(row: &rusqlite::Row<'_>) -> Result<Entry> {
    Ok(Entry { key: row.get(0)?, first_open: row.get(1)?, last_open: row.get(2)?, count: row.get(3)? })
}
pub fn list(db: &Connection) -> Result<Vec<Entry>> {
    let mut stmt = db.prepare("SELECT link_key, first_open, last_open, open_count FROM link_history")?;
    let rows = stmt.query_map([], entry)?;
    rows.collect()
}
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Metadata {
    pub actor: String, pub title: String, pub broadcast_date: String,
    pub file_name: String, pub file_type: String, pub file_size: String, pub method: String,
}
impl Metadata {
    pub fn valid(&self, key: &str) -> bool {
        let fields = [(&self.actor,600),(&self.title,2000),(&self.broadcast_date,160),(&self.file_name,800),(&self.file_type,120),(&self.file_size,160)];
        fields.iter().all(|(v,n)| v.len() <= *n && !v.contains("https://") && !v.contains("http://") && !v.contains('\0')) &&
            (self.method.is_empty() || (key.starts_with("mega:") && self.method == "download") || (key.starts_with("telegram:") && matches!(self.method.as_str(), "app" | "web")))
    }
}
#[cfg(test)]
pub fn record(db: &Connection, key: &str) -> Result<Entry> { record_with_meta(db,key,&Metadata::default()) }
pub fn record_with_meta(db: &Connection, key: &str, meta: &Metadata) -> Result<Entry> {
    if !valid_key(key) || !meta.valid(key) { return Err(rusqlite::Error::InvalidParameterName("link_key or metadata".into())); }
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    let now: i64 = tx.query_row("SELECT unixepoch()", [], |r| r.get(0))?;
    let entry = tx.query_row("INSERT INTO link_history(link_key, first_open, last_open, open_count)
        VALUES (?1, ?2, ?2, 1)
        ON CONFLICT(link_key) DO UPDATE SET first_open = min(first_open, excluded.first_open), last_open = max(last_open, excluded.last_open), open_count = open_count + 1
        RETURNING link_key, first_open, last_open, open_count", params![key,now], entry)?;
    tx.execute("INSERT INTO link_events(link_key,opened_at,actor,title,broadcast_date,file_name,file_type,file_size,method) VALUES (?1,?9,?2,?3,?4,?5,?6,?7,?8)",
        params![key,meta.actor,meta.title,meta.broadcast_date,meta.file_name,meta.file_type,meta.file_size,meta.method,now])?;
    tx.commit()?;
    Ok(entry)
}
// GUI only. Delete an event and its contribution to the aggregate together.
#[cfg(any(windows,test))]
#[derive(Debug)]
pub struct Event { pub id: i64, pub time: String, pub service: String, pub actor: String, pub title: String, pub broadcast_date: String, pub file_name: String, pub file_type: String, pub file_size: String, pub method: String }
#[cfg(any(windows,test))]
pub fn events(db: &Connection, service: &str, search: &str, offset: i64) -> Result<Vec<Event>> {
    let mut stmt = db.prepare("SELECT id,datetime(opened_at,'unixepoch','localtime'), CASE WHEN link_key LIKE 'mega:%' THEN 'MEGA' ELSE 'Telegram' END, actor,title,broadcast_date,file_name,file_type,file_size,method FROM link_events WHERE (?1='' OR link_key LIKE ?1 || ':%') AND (?2='' OR instr(lower(actor || ' ' || title || ' ' || file_name),lower(?2))>0) ORDER BY id DESC LIMIT 101 OFFSET ?3")?;
    let rows = stmt.query_map(params![service,search,offset], |r| Ok(Event { id:r.get(0)?,time:r.get(1)?,service:r.get(2)?,actor:r.get(3)?,title:r.get(4)?,broadcast_date:r.get(5)?,file_name:r.get(6)?,file_type:r.get(7)?,file_size:r.get(8)?,method:r.get(9)? }))?;
    rows.collect()
}
#[cfg(any(windows,test))]
pub fn delete_event(db: &Connection, id: i64) -> Result<()> {
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    let key: Option<String> = tx.query_row("DELETE FROM link_events WHERE id=?1 RETURNING link_key", [id], |r| r.get(0)).optional()?;
    if let Some(key) = key {
        let count: i64 = tx.query_row("SELECT open_count FROM link_history WHERE link_key=?1", [&key], |r| r.get(0))?;
        let (remaining, first, last): (i64, Option<i64>, Option<i64>) = tx.query_row(
            "SELECT count(*),min(opened_at),max(opened_at) FROM link_events WHERE link_key=?1", [&key],
            |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        if count <= remaining { return Err(rusqlite::Error::InvalidQuery); }
        if count == 1 {
            tx.execute("DELETE FROM link_history WHERE link_key=?1", [&key])?;
        } else if count - 1 == remaining {
            tx.execute("UPDATE link_history SET open_count=open_count-1,first_open=?2,last_open=?3 WHERE link_key=?1", params![key,first,last])?;
        } else {
            // shortcut: legacy aggregates lack event timestamps; retain their old bounds until fully reset.
            tx.execute("UPDATE link_history SET open_count=open_count-1 WHERE link_key=?1", [&key])?;
        }
    }
    tx.commit()
}
#[cfg(any(windows,test))]
pub fn delete_all(db: &Connection) -> Result<()> {
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    tx.execute("DELETE FROM link_events", [])?;
    tx.execute("DELETE FROM link_history", [])?;
    tx.commit()
}
#[cfg(any(windows,test))]
pub fn totals(db:&Connection) -> Result<(i64,i64,i64)> {
    db.query_row("SELECT coalesce(sum(open_count),0),coalesce(sum(CASE WHEN link_key LIKE 'mega:%' THEN open_count ELSE 0 END),0),coalesce(sum(CASE WHEN link_key LIKE 'telegram:%' THEN open_count ELSE 0 END),0) FROM link_history",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn events_migrate_and_delete_preserving_legacy_counts() {
        let db=Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE link_history(link_key TEXT PRIMARY KEY,first_open INTEGER NOT NULL,last_open INTEGER NOT NULL,open_count INTEGER NOT NULL); INSERT INTO link_history VALUES ('mega:file:x',1,2,4);").unwrap();
        init(&db).unwrap(); assert!(events(&db,"","",0).unwrap().is_empty());
        let meta=Metadata {actor:"성우".into(),title:"방송".into(),method:"download".into(),..Default::default()};
        let e=record_with_meta(&db,"mega:file:x",&meta).unwrap(); assert_eq!(e.count,5);
        let rows=events(&db,"mega","방송",0).unwrap(); assert_eq!(rows.len(),1); assert_eq!(rows[0].actor,"성우"); assert_eq!(rows[0].method,"download");
        assert!(events(&db,"telegram","",0).unwrap().is_empty());
        record(&db,"telegram:public:other:1").unwrap();
        delete_event(&db,rows[0].id).unwrap();
        let remaining=events(&db,"","",0).unwrap();
        assert_eq!(remaining.len(),1); assert_eq!(remaining[0].service,"Telegram");
        assert_eq!(list(&db).unwrap().iter().find(|e| e.key=="mega:file:x").unwrap().count,4);
        delete_event(&db,rows[0].id).unwrap(); // stale click cannot subtract twice
        assert_eq!(totals(&db).unwrap(),(5,4,1));
        delete_all(&db).unwrap();
        assert_eq!(totals(&db).unwrap(),(0,0,0));
        assert!(events(&db,"","",0).unwrap().is_empty());
    }
    #[test] fn delete_updates_bounds_and_rolls_back_on_failure() {
        let db = crate::favorites::connect(std::path::Path::new(":memory:")).unwrap();
        crate::favorites::set(&db,"A",true).unwrap();
        let key = "mega:file:x";
        for _ in 0..3 { record(&db,key).unwrap(); }
        record(&db,"telegram:private:123:456").unwrap();
        db.execute_batch("UPDATE link_events SET opened_at=id*10 WHERE link_key='mega:file:x'; UPDATE link_history SET first_open=10,last_open=30 WHERE link_key='mega:file:x';").unwrap();
        let rows=events(&db,"mega","",0).unwrap();
        delete_event(&db,rows[0].id).unwrap();
        assert_eq!(list(&db).unwrap().into_iter().find(|e|e.key==key).unwrap(),Entry { key:key.into(), first_open:10,last_open:20,count:2 });
        delete_event(&db,rows[2].id).unwrap();
        assert_eq!(list(&db).unwrap().into_iter().find(|e|e.key==key).unwrap(),Entry { key:key.into(), first_open:20,last_open:20,count:1 });
        db.execute_batch("CREATE TRIGGER fail_history_delete BEFORE DELETE ON link_history BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap();
        assert!(delete_event(&db,rows[1].id).is_err());
        assert!(delete_all(&db).is_err());
        assert_eq!(totals(&db).unwrap(),(2,1,1));
        assert_eq!(events(&db,"","",0).unwrap().len(),2);
        db.execute_batch("DROP TRIGGER fail_history_delete;").unwrap();
        delete_event(&db,rows[1].id).unwrap();
        assert_eq!(totals(&db).unwrap(),(1,0,1));
        assert!(!list(&db).unwrap().iter().any(|e|e.key==key));
        delete_all(&db).unwrap();
        assert!(list(&db).unwrap().is_empty());
        assert_eq!(crate::favorites::list(&db).unwrap(),vec!["A"]);
        assert_eq!(record(&db,key).unwrap().count,1);
        assert!(events(&db,"mega","",0).unwrap()[0].id > rows[0].id);
    }
    #[test] fn keys_and_persistence() {
        let dir = tempfile::tempdir().unwrap(); let path = dir.path().join("old.db");
        let old = Connection::open(&path).unwrap();
        old.execute_batch("CREATE TABLE favorite_actors(name TEXT PRIMARY KEY NOT NULL CHECK(length(name)>0)); INSERT INTO favorite_actors VALUES ('A');").unwrap();
        drop(old);
        let db = crate::favorites::connect(&path).unwrap();
        let k = "mega:file:Ab_1-";
        let first = record(&db, k).unwrap(); assert_eq!(first.count, 1);
        let second = record(&db, k).unwrap(); assert_eq!(second.count, 2); assert_eq!(first.first_open, second.first_open); assert!(second.last_open >= first.last_open);
        assert!(record(&db, "https://mega.nz/file/x#secret").is_err());
        assert!(valid_key("telegram:private:123:456")); assert!(valid_key("telegram:public:some_user:42"));
        assert!(valid_key("mega:folder:abc:file:def")); assert!(!valid_key("telegram:private:0:4"));
        assert!(valid_key(&format!("mega:sha256:{}", "a".repeat(64))));
        drop(db);
        let db = crate::favorites::connect(&path).unwrap();
        assert_eq!(list(&db).unwrap(), vec![second]); assert_eq!(crate::favorites::list(&db).unwrap(), vec!["A"]);
    }
}
