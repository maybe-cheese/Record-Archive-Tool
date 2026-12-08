//! User data is deliberately independent of XLSX and HTML.
use rusqlite::{params, Connection, Result};
use std::{path::Path, time::Duration};
pub fn connect(path: &Path) -> Result<Connection> {
    let db = Connection::open(path)?;
    db.busy_timeout(Duration::from_secs(3))?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS favorite_actors (name TEXT PRIMARY KEY NOT NULL CHECK(length(name)>0));")?;
    crate::history::init(&db)?;
    Ok(db)
}
pub fn list(db: &Connection) -> Result<Vec<String>> {
    let mut stmt = db.prepare("SELECT name FROM favorite_actors ORDER BY name")?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    rows.collect()
}
// The original table has no creation timestamp; its rowid retains insertion order
// during normal inserts/deletes (not guaranteed after external database rebuilding).
#[cfg(any(windows, test))]
pub fn registered(db: &Connection) -> Result<Vec<String>> {
    let mut stmt = db.prepare("SELECT name FROM favorite_actors ORDER BY rowid")?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    rows.collect()
}
#[cfg(any(windows, test))]
pub fn set_batch(db: &mut Connection, names: &[String], selected: bool) -> std::result::Result<Vec<String>, Box<dyn std::error::Error>> {
    if names.iter().any(|name| name.trim().is_empty() || name.len() > 4096) {
        return Err("스트리머 이름 오류".into());
    }
    let tx = db.transaction()?;
    for name in names { set(&tx, name, selected)?; }
    let updated = registered(&tx)?;
    tx.commit()?;
    Ok(updated)
}
pub fn set(db: &Connection, name: &str, selected: bool) -> Result<()> {
    if selected { db.execute("INSERT OR IGNORE INTO favorite_actors(name) VALUES (?1)", params![name])?; }
    else { db.execute("DELETE FROM favorite_actors WHERE name=?1", params![name])?; }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn batch_order_and_atomicity() {
        let mut db = connect(Path::new(":memory:")).unwrap();
        set(&db, "Z", true).unwrap();
        set(&db, "A", true).unwrap();
        assert_eq!(set_batch(&mut db, &["B".into(), "Z".into(), "한글".into()], true).unwrap(), vec!["Z", "A", "B", "한글"]);
        assert!(set_batch(&mut db, &["new".into(), "".into()], true).is_err());
        assert_eq!(registered(&db).unwrap(), vec!["Z", "A", "B", "한글"]);
        assert_eq!(set_batch(&mut db, &["A".into(), "B".into()], false).unwrap(), vec!["Z", "한글"]);
        set(&db, "A", true).unwrap();
        assert_eq!(registered(&db).unwrap(), vec!["Z", "한글", "A"]);
        // An SQL error after the first write must also roll the batch back.
        db.execute_batch("CREATE TRIGGER reject_actor BEFORE INSERT ON favorite_actors WHEN NEW.name='fail' BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap();
        assert!(set_batch(&mut db, &["first".into(), "fail".into()], true).is_err());
        assert_eq!(registered(&db).unwrap(), vec!["Z", "한글", "A"]);
    }
    #[test] fn persistence_and_exact_names() {
        let dir = tempfile::tempdir().unwrap(); let p = dir.path().join("user_data.db");
        let db = connect(&p).unwrap();
        set(&db, "성우 ' A", true).unwrap(); set(&db, "성우 ' A", true).unwrap(); set(&db, "A", true).unwrap();
        drop(db); let db = connect(&p).unwrap(); assert_eq!(list(&db).unwrap(), vec!["A", "성우 ' A"]);
        set(&db, "A", false).unwrap(); assert_eq!(list(&db).unwrap(), vec!["성우 ' A"]);
    }
}
