//! Loopback-only, one archive per session. No generic filesystem access.
use std::{error::Error, fs, io::Read, path::Path, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}, time::Duration};
use tiny_http::{Header, Method, Request, Response, Server};
use serde::Deserialize;
use crate::{favorites, history, manager};
const START: &str = "<script id=\"archive-data\" type=\"application/octet-stream\">";
pub(crate) fn payload(html: &str) -> Result<&str, &'static str> {
    let p = html.split_once(START).and_then(|(_, s)| s.split_once("</script>")).map(|(s, _)| s).ok_or("지원되는 압축 HTML이 아닙니다. HTML을 수동으로 다시 생성하세요.")?;
    if p.is_empty() || p.len() % 4 != 0 || !p.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=')) { return Err("압축 데이터 형식 오류"); }
    Ok(p)
}
// Read only actor names from the same compressed archive the browser uses.
#[cfg(any(windows, test))]
pub fn actor_names(path: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use std::collections::BTreeSet;
    #[derive(Deserialize)]
    struct Actor { sw: String }
    let html = fs::read_to_string(path)?;
    let bytes = STANDARD.decode(payload(&html)?)?;
    drop(html);
    let reader = std::io::BufReader::new(flate2::read::GzDecoder::new(bytes.as_slice()));
    let actors: Vec<Actor> = serde_json::from_reader(reader)?;
    Ok(actors.into_iter().map(|a| a.sw).filter(|name| !name.trim().is_empty()).collect::<BTreeSet<_>>().into_iter().collect())
}
// Both export paths check for external changes before atomic replacement.
fn replace_export(path: &Path, previous: &manager::Stamp, html: &str) -> Result<manager::Stamp, Box<dyn Error>> {
    if &manager::stamp(path)? != previous { return Err("저장 중 HTML이 변경되었습니다.".into()); }
    manager::atomic_write(path, html.as_bytes(), true)?;
    Ok(manager::stamp(path)?)
}

#[cfg(any(windows, test))]
const SNAPSHOT: &str = "<script id=\"favorite-snapshot\" type=\"application/json\">";

#[cfg(any(windows, test))]
pub fn sync_startup_favorites(path: &Path, db: &rusqlite::Connection) -> Result<Option<(manager::Stamp, manager::Stamp)>, Box<dyn Error>> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let previous = manager::stamp(path)?;
    let mut html = fs::read_to_string(path)?;
    let names = favorites::list(db)?;
    let (before, tail) = html.split_once(SNAPSHOT).ok_or("즐겨찾기 복사본이 없는 HTML입니다. 수동 저장을 이용하세요.")?;
    let (old, after) = tail.split_once("</script>").ok_or("즐겨찾기 복사본 형식 오류")?;
    if before.contains(START) || after.contains(SNAPSHOT) || !after.contains(START) || !html.trim_end().ends_with("</html>") {
        return Err("HTML 형식 오류".into());
    }
    let data = payload(&html)?;
    let old_names: Vec<String> = serde_json::from_str(old)?;
    if old_names == names { return Ok(None); }
    // Validate the compressed record array before changing an existing file.
    let bytes = STANDARD.decode(data)?;
    let reader = std::io::BufReader::new(flate2::read::GzDecoder::new(bytes.as_slice()));
    serde_json::from_reader::<_, Vec<serde::de::IgnoredAny>>(reader)?;
    let start = before.len() + SNAPSHOT.len();
    let end = start + old.len();
    html.replace_range(start..end, &crate::favorite_snapshot(&names));
    let next = replace_export(path, &previous, &html)?;
    Ok(Some((previous, next)))
}

struct ExportState { path: std::path::PathBuf, stamp: manager::Stamp, pending: Option<(manager::Stamp, manager::Stamp)> }
impl ExportState {
    fn save(&mut self, db: &rusqlite::Connection) -> Result<Vec<String>, Box<dyn Error>> {
        if manager::stamp(&self.path)? != self.stamp { return Err("HTML이 외부에서 변경되었습니다. 아카이브를 다시 여세요.".into()); }
        let old = fs::read_to_string(&self.path)?;
        let names = favorites::list(db)?;
        let html = crate::render_payload_with_favorites(payload(&old)?, &names);
        let next = replace_export(&self.path, &self.stamp, &html)?;
        let previous = self.pending.take().map(|(first, _)| first).unwrap_or_else(|| self.stamp.clone());
        self.pending = Some((previous, next.clone()));
        self.stamp = next;
        Ok(names)
    }
}
pub struct Session { pub url: String, stop: Arc<AtomicBool>, alive: Arc<AtomicBool>, export: Arc<Mutex<ExportState>> }
impl Session {
    pub fn alive(&self) -> bool { self.alive.load(Ordering::Acquire) }
    #[cfg(windows)]
    pub fn take_export(&self) -> Option<(manager::Stamp, manager::Stamp)> { self.export.try_lock().ok()?.pending.take() }
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        // Wait only for an active file save, not an unrelated HTTP request.
        drop(self.export.lock());
    }
    pub fn start(path: &Path, db_path: &Path) -> Result<Self, Box<dyn Error>> {
        // Reuse data from v1.1+ generated HTML, but never run its arbitrary scripts.
        let stamp = manager::stamp(path)?;
        let old = fs::read_to_string(path)?;
        if manager::stamp(path)? != stamp { return Err("HTML이 변경되었습니다. 다시 여세요.".into()); }
        let export = Arc::new(Mutex::new(ExportState { path: path.to_owned(), stamp, pending: None }));
        let writer = export.clone();
        let html = crate::render_payload(payload(&old)?).into_bytes();
        drop(old); // Release the old large HTML before starting the server.
        let db = favorites::connect(db_path)?;
        manager::init_settings(&db)?;
        let server = Server::http("127.0.0.1:0").map_err(|e| std::io::Error::other(e.to_string()))?;
        let addr = server.server_addr().to_ip().ok_or("로컬 주소 오류")?;
        let host = addr.to_string(); let origin = format!("http://{host}");
        let prefix = format!("/s/{}/", uuid::Uuid::new_v4().simple());
        let url = format!("{origin}{prefix}");
        let stop = Arc::new(AtomicBool::new(false)); let flag = stop.clone();
        let alive = Arc::new(AtomicBool::new(true)); let live = alive.clone();
        std::thread::Builder::new().name("archive-loopback".into()).spawn(move || {
            while !flag.load(Ordering::Acquire) {
                match server.recv_timeout(Duration::from_millis(200)) {
                    Ok(Some(r)) => handle(r, &db, &html, &host, &origin, &prefix, &writer, &flag),
                    Ok(None) => (), Err(_) => break,
                }
            }
            drop(db);
            live.store(false, Ordering::Release);
        })?;
        Ok(Self { url, stop, alive, export })
    }
}
impl Drop for Session { fn drop(&mut self) { self.stop(); } }
fn header<'a>(r: &'a Request, name: &str) -> Option<&'a str> {
    r.headers().iter().find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name)).map(|h| h.value.as_str())
}
fn reply(r: Request, code: u16, kind: &str, bytes: Vec<u8>) {
    let mut response = Response::from_data(bytes).with_status_code(code);
    for (key, val) in [
        ("Content-Type", kind), ("Cache-Control", "no-store"), ("Referrer-Policy", "no-referrer"),
        ("X-Content-Type-Options", "nosniff"), ("X-Frame-Options", "DENY"),
        ("Content-Security-Policy", "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; img-src data:; base-uri 'none'; frame-ancestors 'none'; form-action 'none'"),
    ] { response.add_header(Header::from_bytes(key.as_bytes(), val.as_bytes()).unwrap()); }
    let _ = r.respond(response);
}
fn json(r: Request, code: u16, value: serde_json::Value) { reply(r, code, "application/json; charset=utf-8", value.to_string().into_bytes()); }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change { name: String, selected: bool }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HistoryChange { key: String, #[serde(default)] meta: history::Metadata }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeChange { dark_mode: bool }

pub(crate) fn read_theme(db: &rusqlite::Connection) -> rusqlite::Result<bool> {
    use rusqlite::OptionalExtension;
    Ok(db.query_row("SELECT COALESCE(json_extract(config_json, '$.html_dark_mode'),0) FROM app_settings WHERE id=1", [], |r| r.get::<_,bool>(0)).optional()?.unwrap_or(false))
}
pub(crate) fn write_theme(db: &rusqlite::Connection, dark_mode: bool) -> rusqlite::Result<()> {
    // Update only the browser preference; the GUI can save its own settings concurrently.
    db.execute("INSERT INTO app_settings(id,config_json) VALUES(1,json_object('html_dark_mode',json(?1))) ON CONFLICT(id) DO UPDATE SET config_json=json_set(app_settings.config_json,'$.html_dark_mode',json(?1))", [if dark_mode { "true" } else { "false" }])?;
    Ok(())
}
fn handle(mut r: Request, db: &rusqlite::Connection, html: &[u8], host: &str, origin: &str, prefix: &str, export: &Mutex<ExportState>, stop: &AtomicBool) {
    // Exact host and unguessable session path protect against DNS rebinding and unrelated pages.
    if header(&r, "Host") != Some(host) { return json(r, 403, serde_json::json!({"error":"잘못된 호스트"})); }
    if r.method() == &Method::Get && r.url() == prefix { return reply(r, 200, "text/html; charset=utf-8", html.to_vec()); }
    let is_history = r.url() == format!("{prefix}api/history");
    let is_theme = r.url() == format!("{prefix}api/theme");
    let is_export = r.url() == format!("{prefix}api/favorites/export");
    if !is_history && !is_theme && !is_export && r.url() != format!("{prefix}api/favorites") { return json(r, 404, serde_json::json!({"error":"경로 없음"})); }
    // Custom header requires same-origin or a preflight, which is never granted.
    if header(&r, "X-Archive-Client") != Some("1") || header(&r, "Sec-Fetch-Site").is_some_and(|v| v != "same-origin") {
        return json(r, 403, serde_json::json!({"error":"외부 요청 차단"}));
    }
    if r.method() == &Method::Post {
        if header(&r, "Origin") != Some(origin) || header(&r, "Content-Type") != Some("application/json") || !r.body_length().is_some_and(|n| n <= 8192) {
            return json(r, 403, serde_json::json!({"error":"저장 요청 형식 오류"}));
        }
        let mut body = Vec::new();
        if r.as_reader().take(8193).read_to_end(&mut body).is_err() || body.len() > 8192 { return json(r, 400, serde_json::json!({"error":"본문 오류"})); }
        if stop.load(Ordering::Acquire) { return json(r, 503, serde_json::json!({"error":"서버 종료 중"})); }
        if is_export {
            if serde_json::from_slice::<serde_json::Value>(&body).ok() != Some(serde_json::json!({})) { return json(r, 400, serde_json::json!({"error":"JSON 오류"})); }
            let result = (|| -> Result<Vec<String>, Box<dyn Error>> {
                let mut state = export.lock().map_err(|_| "저장 상태 오류")?;
                if stop.load(Ordering::Acquire) { return Err("서버 종료 중".into()); }
                state.save(db)
            })();
            return match result { Ok(names) => json(r, 200, serde_json::json!({"names":names})), Err(_) => json(r, 500, serde_json::json!({"error":"HTML 저장 실패. 파일 변경 및 쓰기 권한을 확인하세요."})) };
        }
        if is_history {
            let c: HistoryChange = match serde_json::from_slice(&body) { Ok(c) => c, Err(_) => return json(r, 400, serde_json::json!({"error":"JSON 오류"})) };
            if !history::valid_key(&c.key) || !c.meta.valid(&c.key) { return json(r, 400, serde_json::json!({"error":"링크 식별자 오류"})); }
            return match history::record_with_meta(db, &c.key, &c.meta) { Ok(entry) => json(r, 200, serde_json::json!({"entry":entry})), Err(_) => json(r, 500, serde_json::json!({"error":"DB 저장 실패"})) };
        }
        if is_theme {
            let c: ThemeChange = match serde_json::from_slice(&body) { Ok(c) => c, Err(_) => return json(r, 400, serde_json::json!({"error":"JSON 오류"})) };
            return match write_theme(db, c.dark_mode) { Ok(()) => json(r, 200, serde_json::json!({"dark_mode":c.dark_mode})), Err(_) => json(r, 500, serde_json::json!({"error":"DB 저장 실패"})) };
        }
        let c: Change = match serde_json::from_slice(&body) { Ok(c) => c, Err(_) => return json(r, 400, serde_json::json!({"error":"JSON 오류"})) };
        if c.name.trim().is_empty() || c.name.len() > 4096 { return json(r, 400, serde_json::json!({"error":"스트리머 이름 오류"})); }
        if favorites::set(db, &c.name, c.selected).is_err() { return json(r, 500, serde_json::json!({"error":"DB 저장 실패"})); }
    } else if r.method() != &Method::Get { return json(r, 405, serde_json::json!({"error":"지원하지 않는 요청"})); }
    if is_export { return json(r, 405, serde_json::json!({"error":"지원하지 않는 요청"})); }
    if is_history {
        return match history::list(db) { Ok(entries) => json(r, 200, serde_json::json!({"entries":entries})), Err(_) => json(r, 500, serde_json::json!({"error":"DB 읽기 실패"})) };
    }
    if is_theme {
        return match read_theme(db) { Ok(dark_mode) => json(r, 200, serde_json::json!({"dark_mode":dark_mode})), Err(_) => json(r, 500, serde_json::json!({"error":"DB 읽기 실패"})) };
    }
    match favorites::list(db) { Ok(names) => json(r, 200, serde_json::json!({"names":names})), Err(_) => json(r, 500, serde_json::json!({"error":"DB 읽기 실패"})) }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn snapshot(html: &str) -> Vec<String> {
        serde_json::from_str(html.split_once("<script id=\"favorite-snapshot\" type=\"application/json\">").unwrap().1.split_once("</script>").unwrap().0).unwrap()
    }
    #[test] fn only_embedded_payload() {
        assert_eq!(payload(&format!("<script>bad()</script>{START}AAAA</script>")).unwrap(), "AAAA");
        assert!(payload("<html>old</html>").is_err());
        assert!(payload(&format!("{START}<script></script>")).is_err());
    }
    #[test] fn archive_actor_names_are_unique_and_exact() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("archive.html");
        let records: Vec<_> = ["Z", "A", "Z", "", "성우 ' A", "a"].into_iter().map(|name| {
            crate::make_record([name.into(), String::new(), String::new(), String::new(), String::new(), String::new(), String::new()])
        }).collect();
        fs::write(&path, crate::render(&records, false).unwrap()).unwrap();
        assert_eq!(actor_names(&path).unwrap(), vec!["A", "Z", "a", "성우 ' A"]);
        fs::write(&path, "<html>bad</html>").unwrap();
        assert!(actor_names(&path).is_err());
    }
    // Decode HTTP framing as bytes before validating the UTF-8 entity body.
    // Chunk boundaries may split a single multi-byte character.
    fn decode_test_response(raw: &[u8]) -> (String, String) {
        let header_end = raw.windows(4).position(|w| w == b"\r\n\r\n").expect("HTTP header terminator");
        let headers = std::str::from_utf8(&raw[..header_end]).expect("HTTP headers");
        let status = headers.lines().next().expect("HTTP status line").to_owned();
        let mut chunked = false;
        let mut content_length = None;
        for line in headers.lines().skip(1) {
            let (name, value) = line.split_once(':').expect("HTTP header field");
            if name.eq_ignore_ascii_case("Transfer-Encoding") {
                assert!(value.trim().eq_ignore_ascii_case("chunked"), "unsupported transfer encoding");
                chunked = true;
            } else if name.eq_ignore_ascii_case("Content-Length") {
                content_length = Some(value.trim().parse::<usize>().expect("Content-Length"));
            }
        }
        let mut rest = &raw[header_end + 4..];
        let body = if chunked {
            let mut decoded = Vec::new();
            loop {
                let end = rest.windows(2).position(|w| w == b"\r\n").expect("chunk size terminator");
                let size_line = std::str::from_utf8(&rest[..end]).expect("chunk size line");
                let size = usize::from_str_radix(size_line.split(';').next().unwrap().trim(), 16).expect("chunk size");
                rest = &rest[end + 2..];
                if size == 0 {
                    // Consume the optional trailer fields and their terminating empty line.
                    loop {
                        let end = rest.windows(2).position(|w| w == b"\r\n").expect("trailer terminator");
                        rest = &rest[end + 2..];
                        if end == 0 { break; }
                    }
                    assert!(rest.is_empty(), "unexpected bytes after final chunk");
                    break;
                }
                assert!(size <= rest.len() && rest.len() - size >= 2, "incomplete chunk");
                assert_eq!(&rest[size..size + 2], b"\r\n", "chunk terminator");
                decoded.extend_from_slice(&rest[..size]);
                rest = &rest[size + 2..];
            }
            decoded
        } else {
            if let Some(size) = content_length { assert_eq!(rest.len(), size, "HTTP body length"); }
            rest.to_vec()
        };
        (status, String::from_utf8(body).expect("HTTP entity body must be valid UTF-8"))
    }
    #[test]
    fn http_response_decoding_preserves_split_utf8() {
        let text = "한글";
        let bytes = text.as_bytes();
        let mut raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\n".to_vec();
        raw.extend_from_slice(&bytes[..1]);
        raw.extend_from_slice(b"\r\n5\r\n");
        raw.extend_from_slice(&bytes[1..]);
        raw.extend_from_slice(b"\r\n0\r\n\r\n");
        assert!(std::str::from_utf8(&raw).is_err());
        assert_eq!(decode_test_response(&raw), ("HTTP/1.1 200 OK".to_owned(), text.to_owned()));
        let plain = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{text}", bytes.len());
        assert_eq!(decode_test_response(plain.as_bytes()), ("HTTP/1.1 200 OK".to_owned(), text.to_owned()));
    }
    #[test]
    fn loopback_routes_and_saved_favorites() {
        use std::{io::{Read, Write}, net::TcpStream};
        fn send(host:&str,path:&str,verb:&str,headers:&str,body:&str)->(String, String) {
            let mut stream=TcpStream::connect(host).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            write!(stream,"{verb} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n{body}",body.len()).unwrap();
            stream.flush().unwrap();
            let mut out=Vec::new();stream.read_to_end(&mut out).unwrap();decode_test_response(&out)
        }
        let dir=tempfile::tempdir().unwrap();let p=dir.path().join("old.html");let db=dir.path().join("user_data.db");
        let expected_html = crate::render(&[],false).unwrap();
        fs::write(&p,&expected_html).unwrap();
        let session=Session::start(&p,&db).unwrap();
        let (host,path)=session.url.strip_prefix("http://").unwrap().split_once('/').unwrap();
        assert!(host.starts_with("127.0.0.1:"));let page=format!("/{path}");let api=format!("{page}api/favorites");
        let (status, html) = send(host,&page,"GET","","");
        assert!(status.starts_with("HTTP/1.1 200"));
        assert_eq!(html, expected_html);
        assert!(send(host,&api,"GET","","").0.starts_with("HTTP/1.1 403"));
        assert!(send(host,"/user_data.db","GET","","").0.starts_with("HTTP/1.1 404"));
        let header=format!("X-Archive-Client: 1\r\nOrigin: http://{host}\r\nContent-Type: application/json\r\nSec-Fetch-Site: same-origin\r\n");
        let foreign="X-Archive-Client: 1\r\nOrigin: https://example.com\r\nContent-Type: application/json\r\n";
        let body=r#"{"name":"test actor","selected":true}"#;
        assert!(send(host,&api,"POST",foreign,body).0.starts_with("HTTP/1.1 403"));
        assert!(send(host,&api,"POST",&header,body).0.starts_with("HTTP/1.1 200"));
        assert!(send(host,&api,"GET","X-Archive-Client: 1\r\n","").1.contains("test actor"));
        assert_eq!(favorites::list(&favorites::connect(&db).unwrap()).unwrap(),vec!["test actor"]);
        let export = format!("{api}/export");
        assert_eq!(fs::read_to_string(&p).unwrap(), expected_html);
        assert!(send(host,&export,"POST",foreign,"{}").0.starts_with("HTTP/1.1 403"));
        assert!(send(host,&export,"GET","X-Archive-Client: 1\r\n","").0.starts_with("HTTP/1.1 405"));
        assert!(send(host,&export,"POST",&header,r#"{"path":"other.html"}"#).0.starts_with("HTTP/1.1 400"));
        assert_eq!(fs::read_to_string(&p).unwrap(), expected_html);
        assert!(send(host,&export,"POST",&header,"{}").0.starts_with("HTTP/1.1 200"));
        let saved_html = fs::read_to_string(&p).unwrap();
        assert_eq!(payload(&saved_html).unwrap(), payload(&expected_html).unwrap());
        assert_eq!(snapshot(&saved_html), vec!["test actor"]);
        let db2 = favorites::connect(&db).unwrap();
        favorites::set(&db2, "</script><script>alert(1)</script> 한글", true).unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), saved_html);
        assert!(send(host,&export,"POST",&header,"{}").0.starts_with("HTTP/1.1 200"));
        let second_html = fs::read_to_string(&p).unwrap();
        assert_eq!(snapshot(&second_html), favorites::list(&db2).unwrap());
        assert!(!second_html.contains("</script><script>alert(1)</script>"));
        assert_eq!(payload(&second_html).unwrap(), payload(&expected_html).unwrap());
        favorites::set(&db2, "</script><script>alert(1)</script> 한글", false).unwrap();
        drop(db2);

        assert!(send(host,&api,"POST",&header,r#"{"name":"test actor","selected":false}"#).0.starts_with("HTTP/1.1 200"));
        assert!(favorites::list(&favorites::connect(&db).unwrap()).unwrap().is_empty());
        assert_eq!(snapshot(&fs::read_to_string(&p).unwrap()).len(), 2);
        assert!(send(host,&export,"POST",&header,"{}").0.starts_with("HTTP/1.1 200"));
        assert!(snapshot(&fs::read_to_string(&p).unwrap()).is_empty());
        fs::write(&p, "external file").unwrap();
        assert!(send(host,&export,"POST",&header,"{}").0.starts_with("HTTP/1.1 500"));
        assert_eq!(fs::read_to_string(&p).unwrap(), "external file");

        let theme = format!("{page}api/theme");
        assert!(send(host,&theme,"GET","","").0.starts_with("HTTP/1.1 403"));
        assert!(send(host,&theme,"GET","X-Archive-Client: 1\r\n","").1.contains("false"));
        let settings = favorites::connect(&db).unwrap();
        settings.execute("INSERT INTO app_settings(id,config_json) VALUES(1,?1)", [r#"{"input":"test.xlsx","dark_mode":false}"#]).unwrap();
        assert!(send(host,&theme,"POST",foreign,r#"{"dark_mode":true}"#).0.starts_with("HTTP/1.1 403"));
        assert!(send(host,&theme,"POST",&header,r#"{"dark_mode":"true"}"#).0.starts_with("HTTP/1.1 400"));
        assert!(send(host,&theme,"POST",&header,r#"{"dark_mode":true}"#).0.starts_with("HTTP/1.1 200"));
        assert!(send(host,&theme,"GET","X-Archive-Client: 1\r\n","").1.contains("true"));
        let saved: String = settings.query_row("SELECT config_json FROM app_settings WHERE id=1",[],|r|r.get(0)).unwrap();
        let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
        assert_eq!(saved, serde_json::json!({"input":"test.xlsx","dark_mode":false,"html_dark_mode":true}));
        drop(settings);
        let hist = format!("{page}api/history");
        let key = r#"{"key":"telegram:private:123:456","meta":{"actor":"test actor","title":"test title","method":"web"}}"#;
        assert!(send(host,&hist,"GET","","").0.starts_with("HTTP/1.1 403"));
        assert!(send(host,&hist,"POST",foreign,key).0.starts_with("HTTP/1.1 403"));
        assert!(send(host,&hist,"POST",&header,r#"{"key":"https://mega.nz/file/x#secret"}"#).0.starts_with("HTTP/1.1 400"));
        assert!(send(host,&hist,"POST",&header,key).1.contains("\"count\":1"));
        assert!(send(host,&hist,"POST",&header,key).1.contains("\"count\":2"));
        assert!(send(host,&hist,"GET","X-Archive-Client: 1\r\n","").1.contains("telegram:private:123:456"));
        assert_eq!(history::list(&favorites::connect(&db).unwrap()).unwrap()[0].count,2);
        let logs=history::events(&favorites::connect(&db).unwrap(),"telegram","test title",0).unwrap();
        assert_eq!(logs.len(),2); assert_eq!(logs[0].method,"web");
        let alive=session.alive.clone();drop(session);
        for _ in 0..30 { if !alive.load(Ordering::Acquire){break;}std::thread::sleep(Duration::from_millis(50)); }
        assert!(!alive.load(Ordering::Acquire));
    }

}
