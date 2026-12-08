//! File management, safe replacement and SQLite-backed settings.
use crate::{normalize_sources, output_path, read_records, render_with_favorites};
use serde::{Deserialize, Serialize};
use std::{error::Error, fs, io::Write, path::{Path, PathBuf}, time::{Instant, UNIX_EPOCH}};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp { pub(crate) bytes: u64, seconds: u64, nanos: u32 }
pub fn stamp(path: &Path) -> std::io::Result<Stamp> {
    let meta = fs::metadata(path)?;
    if !meta.is_file() { return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "파일이 아닙니다.")); }
    let t = meta.modified()?.duration_since(UNIX_EPOCH).map_err(std::io::Error::other)?;
    Ok(Stamp { bytes: meta.len(), seconds: t.as_secs(), nanos: t.subsec_nanos() })
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Generated { pub input: PathBuf, pub output: PathBuf, pub source_stamp: Stamp, pub output_stamp: Stamp, pub records: usize, pub bytes: usize, #[serde(skip)] pub comparison: Option<Result<crate::comparison::Comparison, String>> }
#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    #[serde(skip_serializing)] pub input: Option<PathBuf>, #[serde(skip)] pub output: Option<PathBuf>, pub generated: Option<Generated>, pub dark_mode: bool,
    pub remember_window_size: bool, pub check_updates: bool, pub window_size: Option<[f32; 2]>,
}
impl Default for Config {
    fn default() -> Self { Self { input: None, output: None, generated: None, dark_mode: false, remember_window_size: true, check_updates: true, window_size: None } }
}
impl Config {
    #[cfg(any(windows, test))]
    pub fn update_export_stamp(&mut self, previous: Stamp, next: Stamp) -> bool {
        let Some(output) = self.output.as_ref() else { return false; };
        let Some(g) = self.generated.as_mut().filter(|g| &g.output == output && g.output_stamp == previous) else { return false; };
        g.bytes = next.bytes as usize;
        g.output_stamp = next;
        true
    }
    pub fn initial_window_size(&self) -> [f32; 2] {
        self.window_size.filter(|s| self.remember_window_size && s.iter().all(|v| v.is_finite() && *v <= 8192.0) && s[0] >= 680.0 && s[1] >= 540.0).unwrap_or([900.0, 740.0])
    }
}

pub fn atomic_write(path: &Path, bytes: &[u8], overwrite: bool) -> Result<(), Box<dyn Error>> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    if overwrite { temp.persist(path).map_err(|e| e.error)?; }
    else { temp.persist_noclobber(path).map_err(|e| e.error)?; }
    Ok(())
}
// The input uses ISO dates, optionally followed by an Excel time. Keep the
// original text and treat unrecognized or missing dates as the oldest.
fn broadcast_date_key(text: &str) -> Option<(u16, u8, u8)> {
    let date = text.split([' ', 'T']).next()?;
    let mut parts = date.split('-');
    let year = parts.next()?;
    let month = parts.next()?;
    let day = parts.next()?;
    if parts.next().is_some() || year.len() != 4 || !(1..=2).contains(&month.len()) || !(1..=2).contains(&day.len()) || !date.bytes().all(|b| b.is_ascii_digit() || b == b'-') { return None; }
    let year: u16 = year.parse().ok()?;
    let month: u8 = month.parse().ok()?;
    let day: u8 = day.parse().ok()?;
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => return None,
    };
    (year != 0 && day != 0 && day <= max_day).then_some((year, month, day))
}
fn sort_by_broadcast_date(records: &mut [crate::Record]) {
    records.sort_by_cached_key(|r| std::cmp::Reverse(broadcast_date_key(&r.dt)));
}
pub fn generate(path: &Path, overwrite: bool, progress: bool) -> Result<Generated, Box<dyn Error>> {
    generate_to(path, &output_path(path), overwrite, progress)
}
pub fn generate_to(path: &Path, output: &Path, overwrite: bool, progress: bool) -> Result<Generated, Box<dyn Error>> {
    #[cfg(all(windows, not(test)))]
    let names = crate::favorites::list(&settings_connection(&data_dir()?)?)?;
    #[cfg(any(not(windows), test))]
    let names = Vec::new();
    generate_to_with_favorites(path, output, overwrite, progress, &names)
}
#[cfg(test)]
fn generate_with_favorites(path: &Path, overwrite: bool, progress: bool, names: &[String]) -> Result<Generated, Box<dyn Error>> {
    generate_to_with_favorites(path, &output_path(path), overwrite, progress, names)
}
fn generate_to_with_favorites(path: &Path, output: &Path, overwrite: bool, progress: bool, names: &[String]) -> Result<Generated, Box<dyn Error>> {
    if !path.is_file() || !path.extension().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case("xlsx")) {
        return Err("올바른 .xlsx 파일을 선택하세요.".into());
    }
    let started = Instant::now();
    let source_stamp = stamp(path)?;
    if !output.extension().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case("html")) || !output.parent().map(|p| if p.as_os_str().is_empty() { Path::new(".") } else { p }).is_some_and(Path::is_dir) { return Err("올바른 HTML 저장 경로를 지정하세요.".into()); }
    let output = output.to_owned();
    if !overwrite && output.exists() { return Err("HTML이 이미 존재합니다. 자동으로 덮어쓰지 않습니다.".into()); }
    if progress { crate::worklog::line(format_args!("Record archive tool v{} / 입력: {}", env!("CARGO_PKG_VERSION"), path.display())); }
    let previous_stamp = if overwrite && output.exists() { Some(stamp(&output)?) } else { None };
    let mut records = read_records(path, progress)?;
    normalize_sources(&mut records, progress);
    sort_by_broadcast_date(&mut records);
    let comparison = previous_stamp.as_ref().map(|_| {
        if progress { crate::worklog::line(format_args!("      기존 HTML과 갱신 내역 비교 중...")); }
        crate::comparison::read(&output, &records, names).map_err(|_| "기존 HTML의 압축 데이터를 읽을 수 없어 비교하지 못했습니다.".to_owned())
    });
    let html = render_with_favorites(&records, progress, names)?;
    if stamp(path)? != source_stamp { return Err("변환 도중 XLSX가 변경되었습니다. 다시 시도하세요.".into()); }
    if progress { crate::worklog::line(format_args!("[8/8] HTML 안전 저장 중...")); }
    if overwrite && (output.exists() != previous_stamp.is_some() || previous_stamp.as_ref().is_some_and(|old| stamp(&output).map_or(true, |current| &current != old))) {
        return Err("변환 도중 기존 HTML이 변경되었습니다. 다시 시도하세요.".into());
    }
    atomic_write(&output, html.as_bytes(), previous_stamp.is_some())?;
    let output_stamp = stamp(&output)?;
    if progress { crate::worklog::line(format_args!("저장 완료: {} bytes / 총 {:.2}초", html.len(), started.elapsed().as_secs_f64())); }
    if progress {
        match &comparison {
            Some(Ok(r)) => crate::worklog::line(format_args!("갱신 비교: {} → {}개 / 추가 {} / 삭제 {} / 변경 {} / 신규 스트리머 {} / 즐겨찾기 신규 {}", r.old_count, r.new_count, r.added.len(), r.removed.len(), r.changed.len(), r.new_actors.len(), r.favorite_added)),
            Some(Err(e)) => crate::worklog::line(format_args!("갱신 비교 불가: {e}")),
            None => crate::worklog::line(format_args!("갱신 비교: 기존 HTML 없음")),
        }
    }
    Ok(Generated { input: path.to_owned(), output, source_stamp, output_stamp, records: records.len(), bytes: html.len(), comparison })
}
#[cfg(windows)]
pub use crate::paths::data_dir;
// Settings share the same SQLite file as favorites and history. The single
// JSON value preserves the existing config representation internally.
fn settings_connection(dir: &Path) -> Result<rusqlite::Connection, Box<dyn Error>> {
    fs::create_dir_all(dir)?;
    let db = crate::favorites::connect(&dir.join("user_data.db"))?;
    init_settings(&db)?;
    Ok(db)
}
pub(crate) fn init_settings(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS app_settings (id INTEGER PRIMARY KEY CHECK(id=1), config_json TEXT NOT NULL);")
}
fn read_settings(db: &rusqlite::Connection) -> Result<Option<Config>, Box<dyn Error>> {
    use rusqlite::OptionalExtension;
    let text: Option<String> = db.query_row("SELECT config_json FROM app_settings WHERE id=1", [], |r| r.get(0)).optional()?;
    Ok(text.map(|s| serde_json::from_str(&s)).transpose()?)
}
fn load_config_at(dir: &Path) -> Result<Config, Box<dyn Error>> {
    let db = settings_connection(dir)?;
    if let Some(config) = read_settings(&db)? { return Ok(config); }
    // First launch initializes SQLite. Concurrent launches must not
    // overwrite settings saved by another process.
    db.execute("INSERT OR IGNORE INTO app_settings(id,config_json) VALUES(1,?1)", [serde_json::to_string(&Config::default())?])?;
    read_settings(&db)?.ok_or_else(|| "설정 DB 초기화 실패".into())
}
fn save_config_at(dir: &Path, config: &Config) -> Result<(), Box<dyn Error>> {
    let db = settings_connection(dir)?;
    db.execute("INSERT INTO app_settings(id,config_json) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET config_json=json_set(json_remove(app_settings.config_json, '$.input', '$.output'), '$.generated', json(excluded.config_json -> '$.generated'), '$.dark_mode', json(excluded.config_json -> '$.dark_mode'), '$.remember_window_size', json(excluded.config_json -> '$.remember_window_size'), '$.window_size', json(excluded.config_json -> '$.window_size'), '$.check_updates', json(excluded.config_json -> '$.check_updates'))", [serde_json::to_string(config)?])?;
    Ok(())
}
// Read-only validation before switching to an existing DB. Never initialize an unrelated file.
#[cfg(any(windows, test))]
fn checked_db(path: &Path) -> Result<rusqlite::Connection, Box<dyn Error>> {
    let db = rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(std::time::Duration::from_secs(3))?;
    let check: String = db.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
    if check != "ok" { return Err("DB 무결성 검증 실패".into()); }
    crate::favorites::list(&db)?;
    crate::history::totals(&db)?;
    read_settings(&db)?.ok_or("DB 설정이 없습니다.")?;
    Ok(db)
}
#[cfg(any(windows, test))]
fn copy_database(source: &Path, target: &Path) -> Result<(), Box<dyn Error>> {
    if target.try_exists()? { return Err("대상 DB가 이미 있습니다.".into()); }
    for suffix in ["-wal", "-shm", "-journal"] {
        if target.with_file_name(format!("user_data.db{suffix}")).try_exists()? { return Err("대상 DB의 보조 파일이 존재합니다.".into()); }
    }
    let source = checked_db(source)?;
    let temp = tempfile::NamedTempFile::new_in(target.parent().ok_or("대상 폴더 없음")?)?;
    {
        let mut dest = rusqlite::Connection::open(temp.path())?;
        let backup = rusqlite::backup::Backup::new(&source, &mut dest)?;
        use rusqlite::backup::StepResult;
        let mut retries = 0;
        loop {
            match backup.step(128)? {
                StepResult::Done => break,
                StepResult::More => { retries = 0; },
                StepResult::Busy | StepResult::Locked => {
                    retries += 1;
                    if retries >= 30 { return Err("DB가 사용 중입니다. 다른 RAT 인스턴스를 닫으세요.".into()); }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                },
                _ => return Err("DB 복제 실패".into()),
            }
        }
    }
    drop(checked_db(temp.path())?);
    temp.as_file().sync_all()?;
    temp.persist_noclobber(target).map_err(|e| e.error)?;
    Ok(())
}
// Only regular, top-level work logs are copied; never overwrite a destination log.
#[cfg(any(windows, test))]
fn copy_logs(source: &Path, target: &Path) -> Result<(), Box<dyn Error>> {
    let source = source.join("logs");
    let target = target.join("logs");
    let entries = match fs::read_dir(&source) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    fs::create_dir_all(&target)?;
    if fs::canonicalize(&source)? == fs::canonicalize(&target)? { return Ok(()); }
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type()?.is_file() || !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("log")) { continue; }
        let bytes = fs::read(&path)?;
        for index in 0u64.. {
            let name = if index == 0 { entry.file_name() } else {
                let mut stem = path.file_stem().ok_or("로그 파일명 오류")?.to_os_string();
                stem.push(format!("-copy-{index}.log"));
                stem
            };
            let dest = target.join(name);
            match fs::symlink_metadata(&dest) {
                Ok(meta) => {
                    if meta.is_file() && fs::read(&dest)? == bytes { break; }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    atomic_write(&dest, &bytes, false)?;
                    break;
                }
                Err(e) => return Err(e.into()),
            }
        }
    }
    Ok(())
}
#[cfg(windows)]
pub fn load_config() -> Result<Config, Box<dyn Error>> {
    use crate::paths::{self, Paths};
    let paths = match paths::read()? {
        Some(p) => p,
        None => {
            let dir = paths::default_dir()?;
            let db_path = dir.join("user_data.db");
            let legacy = if db_path.try_exists()? { read_settings(&checked_db(&db_path)?)?.ok_or("DB 설정이 없습니다.")? }
                else { load_config_at(&dir)? };
            let p = Paths { xlsx_path: legacy.input.as_deref().map(paths::portable).transpose()?,
                html_path: legacy.input.as_deref().map(output_path).as_deref().map(paths::portable).transpose()?, ..Paths::default() };
            paths::save(&p)?;
            p
        }
    };
    let dir = paths::data_dir()?;
    let mut config = read_settings(&checked_db(&dir.join("user_data.db"))?)?.ok_or("DB 설정이 없습니다.")?;
    config.input = paths.xlsx_path.as_deref().map(paths::resolve).transpose()?;
    config.output = paths.html_path.as_deref().map(paths::resolve).transpose()?;
    save_config_at(&dir, &config)?;
    Ok(config)
}
#[cfg(windows)]
pub fn save_config(config: &Config) -> Result<(), Box<dyn Error>> { save_config_at(&data_dir()?, config) }
#[cfg(windows)]
pub fn change_data_dir(target: &Path, use_existing: bool) -> Result<Config, Box<dyn Error>> {
    use crate::paths;
    let mut paths = paths::read()?.ok_or("config.json 없음")?;
    let source = data_dir()?;
    let target = paths::resolve(target)?;
    fs::create_dir_all(&target)?;
    if fs::canonicalize(&source)? == fs::canonicalize(&target)? { return load_config(); }
    let db = target.join("user_data.db");
    if use_existing { drop(checked_db(&db)?); }
    else { drop(checked_db(&source.join("user_data.db"))?); }
    // Keep the old configuration active if any log cannot be copied.
    copy_logs(&source, &target)?;
    if !use_existing { copy_database(&source.join("user_data.db"), &db)?; }
    let mut config = read_settings(&checked_db(&db)?)?.ok_or("DB 설정이 없습니다.")?;
    config.input = paths.xlsx_path.as_deref().map(paths::resolve).transpose()?;
    config.output = paths.html_path.as_deref().map(paths::resolve).transpose()?;
    paths.data_path = paths::normalize_data(&target)?;
    // The previous DB remains intact even if publishing the new JSON fails.
    paths::save(&paths)?;
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn sqlite_settings_omit_active_paths_and_preserve_user_data() {
        let dir = tempfile::tempdir().unwrap();
        let initial = load_config_at(dir.path()).unwrap();
        assert!(initial.input.is_none() && initial.generated.is_none() && !initial.dark_mode && initial.check_updates);
        let files: Vec<_> = fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(files, vec![std::ffi::OsString::from("user_data.db")]);
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/strict_sample.xlsx");
        let input = dir.path().join("test.xlsx");
        fs::copy(source, &input).unwrap();
        let generated = generate(&input, false, false).unwrap();
        let config = Config { input:Some(input), output:Some(generated.output.clone()), generated:Some(generated), dark_mode:true, remember_window_size:true, check_updates:false, window_size:Some([1000.0, 800.0]) };
        let db = settings_connection(dir.path()).unwrap();
        crate::favorites::set(&db,"actor",true).unwrap();
        crate::history::record(&db,"mega:file:x").unwrap();
        let counts = crate::history::list(&db).unwrap();
        db.execute("UPDATE app_settings SET config_json=json_set(config_json,'$.html_dark_mode',json('true')) WHERE id=1", []).unwrap();
        drop(db);
        save_config_at(dir.path(),&config).unwrap();
        let loaded = load_config_at(dir.path()).unwrap();
        assert_eq!(serde_json::to_vec(&loaded).unwrap(),serde_json::to_vec(&config).unwrap());
        assert!(loaded.input.is_none() && loaded.output.is_none());
        let db = settings_connection(dir.path()).unwrap();
        assert_eq!(db.query_row("SELECT json_extract(config_json,'$.html_dark_mode') FROM app_settings WHERE id=1",[],|r|r.get::<_,bool>(0)).unwrap(),true);
        assert_eq!(crate::favorites::list(&db).unwrap(),vec!["actor"]);
        assert_eq!(crate::history::list(&db).unwrap(),counts);
        assert_eq!(db.query_row("SELECT COUNT(*) FROM link_events",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    }
    #[test] fn legacy_path_can_be_read_then_removed_without_losing_preferences() {
        let d = tempfile::tempdir().unwrap();
        let db = settings_connection(d.path()).unwrap();
        db.execute("INSERT INTO app_settings(id,config_json) VALUES(1,?1)",
            [serde_json::json!({"input":"old.xlsx","dark_mode":true,"html_dark_mode":true}).to_string()]).unwrap();
        let cfg = read_settings(&db).unwrap().unwrap();
        assert_eq!(cfg.input.as_deref(), Some(Path::new("old.xlsx")));
        drop(db);
        save_config_at(d.path(), &cfg).unwrap();
        let db = settings_connection(d.path()).unwrap();
        let json: String = db.query_row("SELECT config_json FROM app_settings WHERE id=1", [], |r| r.get(0)).unwrap();
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(value.get("input").is_none());
        assert_eq!(value["dark_mode"], true);
        assert_eq!(value["html_dark_mode"], true);
    }
    #[test] fn independent_html_destination_and_db_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("input.xlsx");
        fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/strict_sample.xlsx"), &input).unwrap();
        let output = dir.path().join("custom.html");
        let generated = generate_to(&input, &output, false, false).unwrap();
        assert_eq!(generated.output, output);
        assert!(!output_path(&input).exists());
        fs::remove_file(&input).unwrap();
        assert!(!crate::archive_server::actor_names(&output).unwrap().is_empty());
        load_config_at(dir.path()).unwrap();
        let db = settings_connection(dir.path()).unwrap();
        crate::favorites::set(&db, "Z", true).unwrap();
        crate::favorites::set(&db, "A", true).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL;").unwrap();
        crate::history::record(&db, "mega:file:x").unwrap();
        let counts = crate::history::list(&db).unwrap();
        let target = tempfile::tempdir().unwrap();
        let dest = target.path().join("user_data.db");
        copy_database(&dir.path().join("user_data.db"), &dest).unwrap();
        let copy = checked_db(&dest).unwrap();
        assert_eq!(crate::favorites::registered(&copy).unwrap(), vec!["Z", "A"]);
        assert_eq!(crate::history::list(&copy).unwrap(), counts);
        assert!(copy_database(&dir.path().join("user_data.db"), &dest).is_err());
        assert!(dir.path().join("user_data.db").is_file());
        drop(db);
    }
    #[test] fn logs_copy_without_overwriting_or_duplicate_retries() {
        let source = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        copy_logs(source.path(), target.path()).unwrap();
        assert!(!target.path().join("logs").exists());
        let a = source.path().join("logs"); let b = target.path().join("logs");
        fs::create_dir(&a).unwrap(); fs::create_dir(&b).unwrap();
        fs::write(a.join("conversion-a.log"), b"original").unwrap();
        fs::write(a.join("conversion-b.log"), b"same").unwrap();
        fs::write(a.join("conversion-c.log"), b"new").unwrap();
        fs::write(a.join("other.txt"), b"unrelated").unwrap();
        fs::write(b.join("conversion-a.log"), b"destination").unwrap();
        fs::write(b.join("conversion-b.log"), b"same").unwrap();
        copy_logs(source.path(), target.path()).unwrap();
        copy_logs(source.path(), target.path()).unwrap();
        assert_eq!(fs::read(b.join("conversion-a.log")).unwrap(), b"destination");
        assert_eq!(fs::read(b.join("conversion-a-copy-1.log")).unwrap(), b"original");
        assert_eq!(fs::read(b.join("conversion-c.log")).unwrap(), b"new");
        assert_eq!(fs::read(a.join("conversion-a.log")).unwrap(), b"original");
        assert_eq!(fs::read_dir(&b).unwrap().count(), 4);
        copy_logs(source.path(), source.path()).unwrap();
        let blocked = tempfile::tempdir().unwrap();
        fs::write(blocked.path().join("logs"), b"not a folder").unwrap();
        assert!(copy_logs(source.path(), blocked.path()).is_err());
        assert_eq!(fs::read(a.join("conversion-a.log")).unwrap(), b"original");
    }
    #[test] fn window_size_defaults_and_validation() {
        let mut c: Config = serde_json::from_str(r#"{"dark_mode":true}"#).unwrap();
        assert!(c.remember_window_size && c.check_updates);
        assert_eq!(c.initial_window_size(), [900.0, 740.0]);
        c.window_size = Some([1100.0, 800.0]);
        assert_eq!(c.initial_window_size(), [1100.0, 800.0]);
        c.remember_window_size = false;
        assert_eq!(c.initial_window_size(), [900.0, 740.0]);
        c.remember_window_size = true;
        c.window_size = Some([1.0, 99999.0]);
        assert_eq!(c.initial_window_size(), [900.0, 740.0]);
    }
    #[test] fn invalid_db_settings_are_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let db = settings_connection(dir.path()).unwrap();
        db.execute("INSERT INTO app_settings(id,config_json) VALUES(1,'invalid')", []).unwrap();
        drop(db);
        assert!(load_config_at(dir.path()).is_err());
        let db = settings_connection(dir.path()).unwrap();
        assert_eq!(db.query_row("SELECT config_json FROM app_settings WHERE id=1",[],|r|r.get::<_,String>(0)).unwrap(),"invalid");
    }
    #[test] fn newest_broadcast_dates_in_generated_html() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("input.xlsx");
        fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/sample_valid.xlsx"), &input).unwrap();
        let generated = generate(&input, false, false).unwrap();
        let html = fs::read_to_string(generated.output).unwrap();
        let actual = crate::tests::decode_rendered(&html);
        let expected: serde_json::Value = serde_json::from_str(include_str!("../tests/expected.json")).unwrap();
        let expected = expected.as_array().unwrap();
        let order = [6, 5, 4, 3, 1, 0, 2];
        assert_eq!(actual, serde_json::Value::Array(order.iter().map(|&i| expected[i].clone()).collect()));
        let mut records: Vec<_> = [("2026-12-07 23:00:00", "first"), ("", "blank"), ("2026-2-9", "older"), ("2026-12-07", "second"), ("2026-02-30", "invalid"), ("2026-10-01T08:00:00", "middle")]
            .into_iter().map(|(date, title)| crate::make_record([String::new(), date.into(), title.into(), String::new(), String::new(), String::new(), String::new()])).collect();
        sort_by_broadcast_date(&mut records);
        assert_eq!(records.iter().map(|r| r.tt.as_str()).collect::<Vec<_>>(), vec!["first", "second", "middle", "older", "blank", "invalid"]);
        assert_eq!(broadcast_date_key("2024-02-29"), Some((2024, 2, 29)));
        assert_eq!(broadcast_date_key("2026-02-29"), None);
    }
    #[test] fn generated_html_includes_favorites_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("input.xlsx");
        fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/strict_sample.xlsx"), &input).unwrap();
        let db = settings_connection(dir.path()).unwrap();
        let name = "한글 </script>";
        crate::favorites::set(&db, name, true).unwrap();
        let generated = generate_with_favorites(&input, false, false, &crate::favorites::list(&db).unwrap()).unwrap();
        let html = fs::read_to_string(&generated.output).unwrap();
        let marker = "<script id=\"favorite-snapshot\" type=\"application/json\">";
        let names: Vec<String> = serde_json::from_str(html.split_once(marker).unwrap().1.split_once("</script>").unwrap().0).unwrap();
        assert_eq!(names, vec![name]);
        let original = crate::tests::decode_rendered(&html);
        crate::favorites::set(&db, name, false).unwrap();
        crate::favorites::set(&db, "new", true).unwrap();
        generate_with_favorites(&input, true, false, &crate::favorites::list(&db).unwrap()).unwrap();
        let html = fs::read_to_string(&generated.output).unwrap();
        let names: Vec<String> = serde_json::from_str(html.split_once(marker).unwrap().1.split_once("</script>").unwrap().0).unwrap();
        assert_eq!(names, vec!["new"]);
        assert_eq!(crate::tests::decode_rendered(&html), original);
    }
    #[test] fn startup_favorites_follow_db_without_reconversion() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("input.xlsx");
        fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/strict_sample.xlsx"), &input).unwrap();
        let db_path = dir.path().join("user_data.db");
        let db = crate::favorites::connect(&db_path).unwrap();
        crate::favorites::set(&db, "old", true).unwrap();
        let generated = generate_with_favorites(&input, false, false, &crate::favorites::list(&db).unwrap()).unwrap();
        let output = generated.output.clone();
        let original_source_stamp = generated.source_stamp.clone();
        let mut config = Config { input: Some(input.clone()), output: Some(output.clone()), generated: Some(generated), ..Config::default() };
        let original = fs::read_to_string(&output).unwrap();
        let data = crate::archive_server::payload(&original).unwrap();
        let name = "한글 </script>";
        crate::favorites::set(&db, "old", false).unwrap();
        crate::favorites::set(&db, name, true).unwrap();
        drop(db); // Simulate closing without exporting favorites.
        fs::remove_file(&input).unwrap();
        let db = crate::favorites::connect(&db_path).unwrap();
        let (previous, next) = crate::archive_server::sync_startup_favorites(&output, &db).unwrap().unwrap();
        let updated = fs::read_to_string(&output).unwrap();
        assert_eq!(updated, crate::render_payload_with_favorites(data, &[name.into()]));
        assert_eq!(crate::archive_server::payload(&updated).unwrap(), data);
        assert!(config.update_export_stamp(previous.clone(), next.clone()));
        assert_eq!(config.generated.as_ref().unwrap().source_stamp, original_source_stamp);
        assert_eq!(config.generated.as_ref().unwrap().output_stamp, next);
        assert_eq!(config.generated.as_ref().unwrap().bytes, updated.len());
        assert!(!config.update_export_stamp(previous, next.clone()));
        assert!(crate::archive_server::sync_startup_favorites(&output, &db).unwrap().is_none());
        assert_eq!(stamp(&output).unwrap(), next);
        crate::favorites::set(&db, name, false).unwrap();
        assert!(crate::archive_server::sync_startup_favorites(&output, &db).unwrap().is_some());
        assert_eq!(fs::read_to_string(&output).unwrap(), crate::render_payload(data));
        // A failed DB read cannot replace the on-disk snapshot with an empty list.
        let before = fs::read(&output).unwrap();
        db.execute_batch("DROP TABLE favorite_actors").unwrap();
        assert!(crate::archive_server::sync_startup_favorites(&output, &db).is_err());
        assert_eq!(fs::read(&output).unwrap(), before);
    }
    #[test] fn startup_sync_does_not_replace_invalid_or_missing_html() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("archive.html");
        let db = crate::favorites::connect(Path::new(":memory:")).unwrap();
        crate::favorites::set(&db, "new", true).unwrap();
        assert!(crate::archive_server::sync_startup_favorites(&path, &db).is_err());
        assert!(!path.exists());
        let invalid_payload = crate::render_payload("AAAA");
        let valid = crate::render_with_favorites(&[], false, &[]).unwrap();
        let bad_snapshot = valid.replace("type=\"application/json\">[]</script>", "type=\"application/json\">{}</script>");
        for invalid in ["<html>unrelated</html>".to_owned(), invalid_payload, bad_snapshot, valid.replace("</html>", "")] {
            fs::write(&path, &invalid).unwrap();
            let before = stamp(&path).unwrap();
            assert!(crate::archive_server::sync_startup_favorites(&path, &db).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), invalid);
            assert_eq!(stamp(&path).unwrap(), before);
        }
    }
    #[test] fn regeneration_compares_previous_archive() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("input.xlsx");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/strict_sample.xlsx");
        fs::copy(fixture, &input).unwrap();
        let first = generate(&input, false, false).unwrap(); assert!(first.comparison.is_none());
        let next = generate(&input, true, false).unwrap();
        let report = next.comparison.unwrap().unwrap();
        assert_eq!((report.old_count,report.new_count,report.added.len(),report.removed.len(),report.changed.len()),(2,2,0,0,0));
        fs::write(&first.output, "invalid archive").unwrap();
        let next = generate(&input, true, false).unwrap(); assert!(matches!(next.comparison, Some(Err(_))));
        assert_eq!(next.records,2);
    }
    #[test] fn safe_replacement() {
        let dir = tempfile::tempdir().unwrap(); let p = dir.path().join("a.html");
        atomic_write(&p, b"old", false).unwrap();
        assert!(atomic_write(&p, b"new", false).is_err()); assert_eq!(fs::read(&p).unwrap(), b"old");
        atomic_write(&p, b"new", true).unwrap(); assert_eq!(fs::read(&p).unwrap(), b"new");
    }
    #[test] fn invalid_input_preserves_existing_html() {
        let dir = tempfile::tempdir().unwrap(); let p = dir.path().join("input.xlsx");
        fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/sample.xlsx"), &p).unwrap();
        let out = output_path(&p); fs::write(&out, b"old html").unwrap();
        let err = generate(&p, true, false).unwrap_err().to_string();
        assert!(err.contains("Stream_telegram_Link")); assert_eq!(fs::read(&out).unwrap(), b"old html");
    }
    #[test] fn valid_fixture_and_changed_stamp() {
        let dir = tempfile::tempdir().unwrap(); let p = dir.path().join("input.xlsx");
        fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/strict_sample.xlsx"), &p).unwrap();
        let result = generate(&p, false, false).unwrap();
        assert_eq!(result.records, 2); assert!(result.output.is_file()); assert_eq!(stamp(&p).unwrap(), result.source_stamp);
        assert!(generate(&p, false, false).is_err());
        fs::write(&p, b"changed").unwrap(); assert_ne!(stamp(&p).unwrap(), result.source_stamp);
    }
}
