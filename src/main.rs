#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod archive_server;
mod favorites;
mod history;
mod worklog;
mod source;
mod telegram;
mod schema;
mod manager;
#[cfg(any(windows, test))]
mod paths;
mod comparison;
#[cfg(windows)]
mod gui;
#[cfg(any(windows, test))]
mod update_check;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use flate2::{write::GzEncoder, Compression};
use calamine::{open_workbook, Data, Reader, Xlsx};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{env, error::Error, io::{self, Write}, path::{Path, PathBuf}, process::ExitCode, time::Instant};

const TEMPLATE: &str = include_str!("../assets/template.html");
const CSS: &str = include_str!("../assets/style.css");
const JS: &str = include_str!("../assets/script.js");
const KEYS: [&str; 7] = ["Stream_Cv", "Stream_Date", "Stream_title", "Stream_Planform", "Stream_MEGALinks", "Stream_MovieSize", "Stream_m4aSize"];

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
struct Link { url: String, ext: String, size: String }
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
struct Record { sw: String, dt: String, tt: String, sc: String, sz: String, lk: Vec<Link>, hl: bool, #[serde(default, skip_serializing_if = "Vec::is_empty")] tg: Vec<telegram::Preview> }

// pandas.read_excel의 기본 결측치 문자열을 반영한다 (공백 제거 전 검사).
fn is_na(s: &str) -> bool {
    matches!(s, "" | "#N/A" | "#N/A N/A" | "#NA" | "-1.#IND" | "-1.#QNAN" | "-NaN" | "-nan" | "1.#IND" | "1.#QNAN" | "<NA>" | "N/A" | "NA" | "NULL" | "NaN" | "None" | "n/a" | "nan" | "null")
}
fn cell_text(cell: Option<&Data>) -> String {
    match cell {
        None | Some(Data::Empty | Data::Error(_)) => String::new(),
        Some(Data::String(s)) if is_na(s) => String::new(),
        Some(Data::String(s)) => s.trim().to_owned(),
        Some(Data::Bool(b)) => if *b { "True" } else { "False" }.to_owned(),
        Some(Data::Float(n)) if n.is_nan() => String::new(),
        Some(Data::DateTime(d)) => d.as_datetime().map(|v| v.to_string()).unwrap_or_else(|| d.to_string()),
        Some(Data::DateTimeIso(s)) => s.replace('T', " "),
        Some(other) => other.to_string().trim().to_owned(),
    }
}
fn format_bytes(n: f64) -> String {
    if n.is_nan() || n <= 0.0 { return String::new(); }
    if n >= 1073741824.0 { format!("{:.2} GB", n / 1073741824.0) }
    else if n >= 1048576.0 { format!("{:.2} MB", n / 1048576.0) }
    else if n >= 1024.0 { format!("{:.2} KB", n / 1024.0) }
    else { format!("{} B", n as u64) }
}
// Python의 str()과 float()에 해당하는 JSON 값 처리.
fn json_text(v: Option<&Value>) -> String {
    match v {
        None => String::new(), Some(Value::Null) => "None".to_owned(),
        Some(Value::String(s)) => s.trim().to_owned(),
        Some(Value::Bool(b)) => if *b { "True" } else { "False" }.to_owned(),
        Some(v) => v.to_string(),
    }
}
fn json_float(v: Option<&Value>) -> Option<f64> {
    match v {
        None => Some(0.0), Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().parse().ok(),
        Some(Value::Bool(b)) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}
fn make_record([sw, dt, tt, sc, mega, movie, m4a]: [String; 7]) -> Record {
    let mut links = Vec::new();
    let mut total = 0.0;
    if let Ok(data) = serde_json::from_str::<Value>(&mega) {
        // 원본의 예외 처리와 동일하게 잘못된 항목을 만나면 중단하되 이전 링크는 유지.
        if let Some(items) = data.get("MEGALinks").and_then(Value::as_array) {
            for item in items {
                let Some(obj) = item.as_object() else { break; };
                let url = json_text(obj.get("MEGALinks"));
                if url.is_empty() { continue; }
                let filename = json_text(obj.get("FileNames"));
                let raw_size = json_float(obj.get("Size"));
                if let Some(n) = raw_size { total += n; }
                let ext = filename.rsplit_once('.').map(|(_, ext)| ext.to_uppercase()).unwrap_or_else(|| "파일".to_owned());
                links.push(Link { url, ext, size: raw_size.map(format_bytes).unwrap_or_default() });
            }
        }
    }
    let mut sz = format_bytes(total);
    if sz.is_empty() {
        sz = if !movie.is_empty() && movie != "0.00 MB" { movie }
             else if !m4a.is_empty() && m4a != "0.00 MB" { m4a }
             else if !movie.is_empty() { movie } else { m4a };
    }
    let hl = !links.is_empty();
    Record { sw, dt, tt, sc, sz, lk: links, hl, tg: Vec::new() }
}
fn read_records(path: &Path, progress: bool) -> Result<Vec<Record>, Box<dyn Error>> {
    let started = Instant::now();
    if progress { crate::worklog::line(format_args!("[1/8] XLSX 열기 및 첫 번째 시트 읽는 중...")); }
    let mut workbook: Xlsx<_> = open_workbook(path)?;
    let range = workbook.worksheet_range_at(0).ok_or("엑셀 파일에 시트가 없습니다.")??;
    if progress {
        crate::worklog::line(format_args!("      시트 읽기 완료: 행 {}개(헤더 포함, 사용 범위), 열 {}개 / {:.2}초", range.height(), range.width(), started.elapsed().as_secs_f64()));
        crate::worklog::line(format_args!("[2/8] 행별 데이터 변환 및 링크 분석 중..."));
    }
    let started = Instant::now();
    let mut rows = range.rows();
    let header = rows.next().ok_or("헤더가 없는 XLSX입니다.")?;
    schema::check_header(header, range.start().map(|(r, _)| r).unwrap_or(0))?;
    let cols = KEYS.map(|key| header.iter().position(|cell| matches!(cell, Data::String(s) if s == key)));
    let telegram_col = header.iter().position(|cell| matches!(cell, Data::String(s) if s == "Stream_telegram_Link"));
    let mut validation = schema::Validation::default();
    let mut telegram_stats = telegram::Stats::default();
    // pandas는 첫 번째 행을 헤더로 사용하며 중간 빈 행은 유지한다.
    let mut records = Vec::with_capacity(range.height().saturating_sub(1));
    for (offset, row) in rows.enumerate() {
        let fields = cols.map(|index| cell_text(index.and_then(|i| row.get(i))));
        let tg_text = cell_text(telegram_col.and_then(|i| row.get(i)));
        validation.check_row(offset + 2, row, &cols, telegram_col, &fields, &tg_text);
        let mut record = make_record(fields);
        record.tg = telegram::parse(&tg_text, &mut telegram_stats);
        records.push(record);
        if progress && records.len() % 25_000 == 0 {
            crate::worklog::line(format_args!("      {:>7} / {}행 처리", records.len(), range.height().saturating_sub(1)));
        }
    }
    validation.finish(records.len())?;
    if progress {
        let links: usize = records.iter().map(|r| r.lk.len()).sum();
        crate::worklog::line(format_args!("      기록 {}개, 링크 {}개 / {:.2}초", records.len(), links, started.elapsed().as_secs_f64()));
        let preview_rows = records.iter().filter(|r| !r.tg.is_empty()).count();
        crate::worklog::line(format_args!("      Telegram 미리보기: {}행, 링크 {}개, 잘못된 JSON {}행, 제외된 항목 {}개", preview_rows, telegram_stats.accepted, telegram_stats.bad_json, telegram_stats.rejected));
    }
    Ok(records)
}
fn normalize_sources(records: &mut [Record], progress: bool) {
    let started = Instant::now();
    if progress { crate::worklog::line(format_args!("[3/8] 전체 출처 수집 및 등장 횟수 집계 중...")); }
    let mut counts = source::Counts::new();
    for r in records.iter() { *counts.entry(r.sc.clone()).or_default() += 1; }
    if progress { crate::worklog::line(format_args!("      고유 출처 {}종 (빈 값 포함), 빈 출처 {}행 / {:.2}초", counts.len(), counts.get("").copied().unwrap_or(0), started.elapsed().as_secs_f64())); }
    let started = Instant::now();
    if progress { crate::worklog::line(format_args!("[4/8] 출처 정규화 및 중복 통합 중...")); }
    let plan = source::Plan::build(&counts);
    for r in records.iter_mut() {
        if let Some(fixed) = plan.mapping.get(&r.sc) {
            if fixed != &r.sc { r.sc.clone_from(fixed); }
        }
    }
    if progress {
        for (before, after, count) in &plan.changes {
            crate::worklog::line(format_args!("      {:?} -> {:?}: {}행", before, after, count));
        }
        crate::worklog::line(format_args!("      출처 {}종 -> {}종, 변경 {}행 ({}종) / {:.2}초", counts.len(), plan.distinct_after, plan.changed_rows, plan.changes.len(), started.elapsed().as_secs_f64()));
    }
}
fn compress_records(records: &[Record], progress: bool) -> Result<String, Box<dyn Error>> {
    let started = Instant::now();
    if progress { crate::worklog::line(format_args!("[5/8] JSON 직렬화 및 Gzip 압축 중...")); }
    // JSON을 바로 Gzip 인코더로 써서 중간의 큰 JSON 문자열을 만들지 않는다.
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    {
        // 작은 JSON 쓰기 호출을 묶어서 압축기의 호출 비용을 줄인다.
        let mut buffered = io::BufWriter::with_capacity(64 * 1024, &mut encoder);
        serde_json::to_writer(&mut buffered, records)?;
        buffered.flush()?;
    }
    let compressed = encoder.finish()?;
    if progress { crate::worklog::line(format_args!("      Gzip 압축 완료: {} bytes / {:.2}초", compressed.len(), started.elapsed().as_secs_f64())); }
    let started = Instant::now();
    if progress { crate::worklog::line(format_args!("[6/8] Base64 인코딩 중...")); }
    let encoded = STANDARD.encode(compressed);
    if progress { crate::worklog::line(format_args!("      인코딩 완료: {} bytes / {:.2}초", encoded.len(), started.elapsed().as_secs_f64())); }
    Ok(encoded)
}
#[cfg(test)]
fn render(records: &[Record], progress: bool) -> Result<String, Box<dyn Error>> {
    render_with_favorites(records, progress, &[])
}
fn render_with_favorites(records: &[Record], progress: bool, names: &[String]) -> Result<String, Box<dyn Error>> {
    let data = compress_records(records, progress)?;
    let started = Instant::now();
    if progress { crate::worklog::line(format_args!("[7/8] HTML, CSS, JavaScript 및 압축 데이터 결합 중...")); }
    let html = render_payload_with_favorites(&data, names);
    if progress { crate::worklog::line(format_args!("      HTML 생성 완료: {} bytes / {:.2}초", html.len(), started.elapsed().as_secs_f64())); }
    Ok(html)
}
fn render_payload(data: &str) -> String {
    render_payload_with_favorites(data, &[])
}
fn favorite_snapshot(names: &[String]) -> String {
    // Prevent HTML script termination even for arbitrary streamer names.
    serde_json::json!(names).to_string().replace('<', "\\u003c")
}
fn render_payload_with_favorites(data: &str, names: &[String]) -> String {
    let snapshot = favorite_snapshot(names);
    // 한 번에 치환: 데이터나 JS 내부에 같은 토큰이 있어도 다시 치환하지 않는다.
    let replacements = [("__CSS_PLACEHOLDER__", CSS), ("__JS_PLACEHOLDER__", JS), ("__DATA_GZIP_BASE64_PLACEHOLDER__", data), ("__FAVORITE_SNAPSHOT__", snapshot.as_str())];
    let mut html = String::with_capacity(TEMPLATE.len() + CSS.len() + JS.len() + data.len());
    let mut rest = TEMPLATE;
    loop {
        let next = replacements.iter().filter_map(|(token, replacement)| rest.find(*token).map(|idx| (idx, *token, *replacement))).min_by_key(|(idx, _, _)| *idx);
        match next {
            Some((idx, token, replacement)) => { html.push_str(&rest[..idx]); html.push_str(replacement); rest = &rest[idx + token.len()..]; }
            None => { html.push_str(rest); break; }
        }
    }
    html
}
fn output_path(input: &Path) -> PathBuf {
    let mut name = input.file_stem().unwrap_or_default().to_os_string();
    name.push("_result.html");
    input.with_file_name(name)
}
fn pause(message: &str) {
    print!("{message}");
    let _ = io::stdout().flush();
    let _ = io::stdin().read_line(&mut String::new());
}
fn main() -> ExitCode {
    let mut input = None;
    let mut cli = false;
    let mut no_pause = false;
    for arg in env::args_os().skip(1) {
        if arg == "--no-pause" { no_pause = true; cli = true; }
        else if arg == "--convert" { cli = true; }
        else if input.is_none() { input = Some(PathBuf::from(arg)); }
        else { eprintln!("하나의 XLSX만 지정할 수 있습니다."); return ExitCode::FAILURE; }
    }
    #[cfg(windows)]
    if !cli {
        return match gui::run(input) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => { let message = format!("GUI 실행 오류: {e}"); eprintln!("{message}"); rfd::MessageDialog::new().set_title("Record archive tool").set_description(&message).set_level(rfd::MessageLevel::Error).show(); ExitCode::FAILURE }
        };
    }
    #[cfg(not(windows))]
    let _ = cli;
    #[cfg(windows)]
    if cli {
        let log = (|| -> Result<std::fs::File, Box<dyn Error>> {
            manager::load_config()?;
            let dir=manager::data_dir()?.join("logs"); std::fs::create_dir_all(&dir)?;
            Ok(std::fs::File::create(dir.join(format!("cli-{}.log",uuid::Uuid::new_v4())))?)
        })();
        match log { Ok(f)=>worklog::install_file(f),Err(e)=>{eprintln!("로그 생성 실패: {e}");return ExitCode::FAILURE;} }
    }
    let result = match input {
        Some(path) => manager::generate(&path, true, true)
            .map(|r| { worklog::line(format_args!("\n[성공] HTML 생성: {} ({}개 기록)", r.output.display(), r.records)); }),
        None => Err("사용법: record-archive-tool.exe --convert <XLSX 경로> [--no-pause]".into()),
    };
    if let Err(error) = &result { worklog::line(format_args!("오류: {error}")); }
    if !no_pause && cfg!(any(not(windows), debug_assertions)) { pause("Enter 키를 누르면 종료합니다..."); }
    if result.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn byte_units() {
        assert_eq!(format_bytes(0.0), "");
        assert_eq!(format_bytes(123.9), "123 B");
        assert_eq!(format_bytes(1024.0), "1.00 KB");
        assert_eq!(format_bytes(1572864.0), "1.50 MB");
        assert_eq!(format_bytes(1073741824.0), "1.00 GB");
    }
    #[test]
    fn valid_conversion_fixture() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/sample_valid.xlsx");
        let actual = serde_json::to_value(read_records(&path, false).unwrap()).unwrap();
        let expected: Value = serde_json::from_str(include_str!("../tests/expected.json")).unwrap();
        assert_eq!(actual, expected);
    }
    pub(crate) fn decode_rendered(html: &str) -> Value {
        use std::io::Read;
        let payload = html.split_once("<script id=\"archive-data\" type=\"application/octet-stream\">").unwrap().1.split_once("</script>").unwrap().0;
        let bytes = STANDARD.decode(payload).unwrap();
        let mut decoder = flate2::read::GzDecoder::new(bytes.as_slice());
        let mut json = String::new();
        decoder.read_to_string(&mut json).unwrap();
        serde_json::from_str(&json).unwrap()
    }
    #[test]
    fn compressed_fixture_matches_expected() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/sample_valid.xlsx");
        let mut records = read_records(&path, false).unwrap();
        normalize_sources(&mut records, false);
        let html = render(&records, false).unwrap();
        let expected: Value = serde_json::from_str(include_str!("../tests/expected.json")).unwrap();
        assert_eq!(decode_rendered(&html), expected);
    }
    #[test]
    fn source_normalization_changes_only_source_and_keeps_order() {
        let mut records = [
            make_record(["A".into(), "2026-12-01".into(), "title 1".into(), "3《rPlay".into(), "".into(), "".into(), "".into()]),
            make_record(["B".into(), "".into(), "title 2".into(), "RPLAY".into(), "".into(), "".into(), "".into()]),
            make_record(["C".into(), "".into(), "title 3".into(), "Unregistered".into(), "".into(), "".into(), "".into()]),
        ];
        let mut expected = serde_json::to_value(&records).unwrap();
        expected[0]["sc"] = serde_json::json!("RPLAY");
        normalize_sources(&mut records, false);
        assert_eq!(decode_rendered(&render(&records, false).unwrap()), expected);
    }
    #[test]
    fn telegram_fixture_roundtrip() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/telegram_sample.xlsx");
        let records = read_records(&path, false).unwrap();
        assert_eq!(records.len(), 3);
        assert_eq!(records[0].tg.len(), 2);
        assert_eq!(records[0].tg[0].name, "sample.m4a");
        assert!(records[1].tg.is_empty());
        assert!(records[2].tg.is_empty());
        assert_eq!(decode_rendered(&render(&records, false).unwrap()), serde_json::to_value(&records).unwrap());
    }
    #[test]
    fn preserves_special_characters_and_empty_data() {
        let record = make_record(["".into(), "".into(), "</script>\u{2028}\u{2029}__JS_PLACEHOLDER__ 한글 日本語 🎙️".into(), "".into(), "".into(), "".into(), "".into()]);
        let records = [record];
        let html = render(&records, false).unwrap();
        assert_eq!(decode_rendered(&html), serde_json::to_value(&records).unwrap());
        assert!(html.contains(JS));
        assert!(html.contains(CSS));
        assert!(!html.contains("__DATA_GZIP_BASE64_PLACEHOLDER__"));
        assert_eq!(decode_rendered(&render(&[], false).unwrap()), serde_json::json!([]));
    }
}
