//! The EXE-side JSON stores only paths; SQLite owns user data and preferences.
use serde::{Deserialize, Serialize};
use std::{error::Error, fs, path::{Component, Path, PathBuf}, sync::Mutex};
use crate::manager;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
static ACTIVE: Mutex<Option<Paths>> = Mutex::new(None);
const DEFAULT: &str = "%LOCALAPPDATA%\\Record archive tool";
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Paths {
    pub data_path: PathBuf,
    pub xlsx_path: Option<PathBuf>,
    pub html_path: Option<PathBuf>,
}
impl Default for Paths {
    fn default() -> Self { Self { data_path: DEFAULT.into(), xlsx_path: None, html_path: None } }
}
fn base() -> Result<PathBuf> {
    Ok(std::env::current_exe()?.parent().ok_or("EXE 폴더를 확인할 수 없습니다.")?.to_owned())
}
pub fn default_dir() -> Result<PathBuf> {
    let root = std::env::var_os("LOCALAPPDATA").filter(|s| !s.is_empty()).ok_or("LOCALAPPDATA 경로를 확인할 수 없습니다.")?;
    Ok(PathBuf::from(root).join("Record archive tool"))
}
fn absolute_at(root: &Path, path: &Path) -> Result<PathBuf> {
    if path.as_os_str().is_empty() { return Err("빈 경로는 사용할 수 없습니다.".into()); }
    if path == Path::new(DEFAULT) { return default_dir(); }
    if !path.is_absolute() && path.has_root() { return Err("완전한 절대 경로 또는 EXE 기준 상대 경로를 입력하세요.".into()); }
    if !path.is_absolute() && matches!(path.components().next(), Some(Component::Prefix(_))) { return Err("드라이브 상대 경로는 지원하지 않습니다.".into()); }
    let joined = if path.is_absolute() { path.to_owned() } else { root.join(path) };
    // Normalize dot components without depending on the current working directory.
    let mut normalized = PathBuf::new();
    for c in joined.components() {
        match c { Component::CurDir => (), Component::ParentDir => { if normalized.parent().is_some() { normalized.pop(); } }, _ => normalized.push(c.as_os_str()) }
    }
    Ok(normalized)
}
fn portable_at(root: &Path, path: &Path) -> Result<PathBuf> {
    let full = absolute_at(root, path)?;
    // Resolve existing ancestors to account for Windows case and junctions.
    fn resolved(p: &Path) -> Result<PathBuf> {
        if p.exists() { return Ok(fs::canonicalize(p)?); }
        let parent = p.parent().ok_or("상위 경로가 없습니다.")?;
        Ok(resolved(parent)?.join(p.file_name().ok_or("파일 이름이 없습니다.")?))
    }
    if let (Ok(a), Ok(b)) = (resolved(root), resolved(&full)) {
        if let Ok(relative) = b.strip_prefix(a) { return Ok(Path::new(".").join(relative)); }
    }
    Ok(full)
}
pub fn resolve(path: &Path) -> Result<PathBuf> { absolute_at(&base()?, path) }
pub fn portable(path: &Path) -> Result<PathBuf> { portable_at(&base()?, path) }
pub fn normalize_data(path: &Path) -> Result<PathBuf> {
    let path = resolve(path)?;
    if default_dir().ok().is_some_and(|p| p == path) { return Ok(DEFAULT.into()); }
    portable(&path)
}
fn config_file() -> Result<PathBuf> { Ok(base()?.join("config.json")) }
fn read_at(file: &Path) -> Result<Option<Paths>> {
    match fs::read(file) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
pub fn read() -> Result<Option<Paths>> {
    let mut active = ACTIVE.lock().map_err(|_| "경로 설정 잠금 오류")?;
    if active.is_none() { *active = read_at(&config_file()?)?; }
    Ok(active.clone())
}
pub fn save(paths: &Paths) -> Result<()> {
    let mut active = ACTIVE.lock().map_err(|_| "경로 설정 잠금 오류")?;
    let file = config_file()?;
    if read_at(&file)? != *active { return Err("다른 곳에서 config.json이 변경되었습니다. 프로그램을 다시 실행하세요.".into()); }
    let mut bytes = serde_json::to_vec_pretty(paths)?;
    bytes.push(b'\n');
    manager::atomic_write(&file, &bytes, active.is_some())?;
    *active = Some(paths.clone());
    Ok(())
}
pub fn is_portable(path: &Path) -> bool { path != Path::new(DEFAULT) && !path.is_absolute() }

pub fn data_dir() -> Result<PathBuf> {
    let paths = read()?.ok_or("config.json이 없습니다. 프로그램을 다시 실행하세요.")?;
    let dir = resolve(&paths.data_path)?;
    if !dir.join("user_data.db").is_file() { return Err("지정된 user_data.db를 찾을 수 없습니다. 데이터 경로를 확인하세요.".into()); }
    Ok(dir)
}
pub fn save_archive(input: Option<&Path>, output: Option<&Path>) -> Result<()> {
    let mut paths = read()?.ok_or("config.json이 없습니다.")?;
    data_dir()?;
    paths.xlsx_path = input.map(portable).transpose()?;
    paths.html_path = output.map(portable).transpose()?;
    save(&paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn portable_paths_survive_move() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a"); let b = d.path().join("b");
        fs::create_dir_all(a.join("sub")).unwrap(); fs::create_dir(&b).unwrap();
        let relative = portable_at(&a, &a.join("sub/test.xlsx")).unwrap();
        assert!(!relative.is_absolute());
        assert_eq!(absolute_at(&b, &relative).unwrap(), b.join("sub/test.xlsx"));
        assert_eq!(portable_at(&a, &a).unwrap(), PathBuf::from("."));
        assert_eq!(portable_at(&a, &b.join("test.html")).unwrap(), b.join("test.html"));
        assert!(portable_at(&a, &a.join("../b/test.html")).unwrap().is_absolute());
    }
    #[test] fn json_has_only_paths_and_invalid_json_is_not_replaced() {
        let d = tempfile::tempdir().unwrap(); let file = d.path().join("config.json");
        assert!(read_at(&file).unwrap().is_none());
        let p = Paths::default(); let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v.as_object().unwrap().len(), 3);
        fs::write(&file, b"broken").unwrap(); assert!(read_at(&file).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"broken");
    }
}
