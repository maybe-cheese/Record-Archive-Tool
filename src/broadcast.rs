//! Broadcast-specific rows, link handling, source normalization and ordering.
use crate::{schema, source, telegram, xlsx::cell_text};
use calamine::Data;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{error::Error, path::Path, time::Instant};

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct Link {
    pub url: String,
    pub ext: String,
    pub size: String,
}
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct Record {
    pub sw: String,
    pub dt: String,
    pub tt: String,
    pub sc: String,
    pub sz: String,
    pub lk: Vec<Link>,
    pub hl: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tg: Vec<telegram::Preview>,
}

fn format_bytes(n: f64) -> String {
    if n.is_nan() || n <= 0.0 {
        return String::new();
    }
    if n >= 1073741824.0 {
        format!("{:.2} GB", n / 1073741824.0)
    } else if n >= 1048576.0 {
        format!("{:.2} MB", n / 1048576.0)
    } else if n >= 1024.0 {
        format!("{:.2} KB", n / 1024.0)
    } else {
        format!("{} B", n as u64)
    }
}
// Python의 str()과 float()에 해당하는 JSON 값 처리.
fn json_text(v: Option<&Value>) -> String {
    match v {
        None => String::new(),
        Some(Value::Null) => "None".to_owned(),
        Some(Value::String(s)) => s.trim().to_owned(),
        Some(Value::Bool(b)) => if *b { "True" } else { "False" }.to_owned(),
        Some(v) => v.to_string(),
    }
}
fn json_float(v: Option<&Value>) -> Option<f64> {
    match v {
        None => Some(0.0),
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().parse().ok(),
        Some(Value::Bool(b)) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}
pub fn make_record([sw, dt, tt, sc, mega, movie, m4a]: [String; 7]) -> Record {
    let mut links = Vec::new();
    let mut total = 0.0;
    if let Ok(data) = serde_json::from_str::<Value>(&mega) {
        // 원본의 예외 처리와 동일하게 잘못된 항목을 만나면 중단하되 이전 링크는 유지.
        if let Some(items) = data.get("MEGALinks").and_then(Value::as_array) {
            for item in items {
                let Some(obj) = item.as_object() else {
                    break;
                };
                let url = json_text(obj.get("MEGALinks"));
                if url.is_empty() {
                    continue;
                }
                let filename = json_text(obj.get("FileNames"));
                let raw_size = json_float(obj.get("Size"));
                if let Some(n) = raw_size {
                    total += n;
                }
                let ext = filename
                    .rsplit_once('.')
                    .map(|(_, ext)| ext.to_uppercase())
                    .unwrap_or_else(|| "파일".to_owned());
                links.push(Link {
                    url,
                    ext,
                    size: raw_size.map(format_bytes).unwrap_or_default(),
                });
            }
        }
    }
    let mut sz = format_bytes(total);
    if sz.is_empty() {
        sz = if !movie.is_empty() && movie != "0.00 MB" {
            movie
        } else if !m4a.is_empty() && m4a != "0.00 MB" {
            m4a
        } else if !movie.is_empty() {
            movie
        } else {
            m4a
        };
    }
    let hl = !links.is_empty();
    Record {
        sw,
        dt,
        tt,
        sc,
        sz,
        lk: links,
        hl,
        tg: Vec::new(),
    }
}
pub fn read_records(path: &Path, progress: bool) -> Result<Vec<Record>, Box<dyn Error>> {
    let range = crate::xlsx::first_sheet(path, progress)?;
    if progress {
        crate::worklog::line(format_args!("[2/8] 행별 데이터 변환 및 링크 분석 중..."));
    }
    let started = Instant::now();
    let mut rows = range.rows();
    let header = rows.next().ok_or("헤더가 없는 XLSX입니다.")?;
    schema::check_header(header, range.start().map(|(r, _)| r).unwrap_or(0))?;
    let cols = schema::KEYS.map(|key| {
        header
            .iter()
            .position(|cell| matches!(cell, Data::String(s) if s == key))
    });
    let telegram_col = header
        .iter()
        .position(|cell| matches!(cell, Data::String(s) if s == schema::TG));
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
            crate::worklog::line(format_args!(
                "      {:>7} / {}행 처리",
                records.len(),
                range.height().saturating_sub(1)
            ));
        }
    }
    validation.finish(records.len())?;
    if progress {
        let links: usize = records.iter().map(|r| r.lk.len()).sum();
        crate::worklog::line(format_args!(
            "      기록 {}개, 링크 {}개 / {:.2}초",
            records.len(),
            links,
            started.elapsed().as_secs_f64()
        ));
        let preview_rows = records.iter().filter(|r| !r.tg.is_empty()).count();
        crate::worklog::line(format_args!(
            "      Telegram 미리보기: {}행, 링크 {}개, 잘못된 JSON {}행, 제외된 항목 {}개",
            preview_rows, telegram_stats.accepted, telegram_stats.bad_json, telegram_stats.rejected
        ));
    }
    Ok(records)
}
pub fn normalize_sources(records: &mut [Record], progress: bool) {
    let started = Instant::now();
    if progress {
        crate::worklog::line(format_args!("[3/8] 전체 출처 수집 및 등장 횟수 집계 중..."));
    }
    let mut counts = source::Counts::new();
    for r in records.iter() {
        *counts.entry(r.sc.clone()).or_default() += 1;
    }
    if progress {
        crate::worklog::line(format_args!(
            "      고유 출처 {}종 (빈 값 포함), 빈 출처 {}행 / {:.2}초",
            counts.len(),
            counts.get("").copied().unwrap_or(0),
            started.elapsed().as_secs_f64()
        ));
    }
    let started = Instant::now();
    if progress {
        crate::worklog::line(format_args!("[4/8] 출처 정규화 및 중복 통합 중..."));
    }
    let plan = source::Plan::build(&counts);
    for r in records.iter_mut() {
        if let Some(fixed) = plan.mapping.get(&r.sc) {
            if fixed != &r.sc {
                r.sc.clone_from(fixed);
            }
        }
    }
    if progress {
        for (before, after, count) in &plan.changes {
            crate::worklog::line(format_args!(
                "      {:?} -> {:?}: {}행",
                before, after, count
            ));
        }
        crate::worklog::line(format_args!(
            "      출처 {}종 -> {}종, 변경 {}행 ({}종) / {:.2}초",
            counts.len(),
            plan.distinct_after,
            plan.changed_rows,
            plan.changes.len(),
            started.elapsed().as_secs_f64()
        ));
    }
}

// The input uses ISO dates, optionally followed by an Excel time. Keep the
// original text and treat unrecognized or missing dates as the oldest.
fn broadcast_date_key(text: &str) -> Option<(u16, u8, u8)> {
    let date = text.split([' ', 'T']).next()?;
    let mut parts = date.split('-');
    let year = parts.next()?;
    let month = parts.next()?;
    let day = parts.next()?;
    if parts.next().is_some()
        || year.len() != 4
        || !(1..=2).contains(&month.len())
        || !(1..=2).contains(&day.len())
        || !date.bytes().all(|b| b.is_ascii_digit() || b == b'-')
    {
        return None;
    }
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
pub fn sort_by_broadcast_date(records: &mut [Record]) {
    records.sort_by_cached_key(|r| std::cmp::Reverse(broadcast_date_key(&r.dt)));
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::html::{render, CSS, JS};
    use base64::{engine::general_purpose::STANDARD, Engine as _};

    #[test]
    fn stable_broadcast_date_order() {
        let mut records: Vec<_> = [
            ("2026-12-07 23:00:00", "first"),
            ("", "blank"),
            ("2026-2-9", "older"),
            ("2026-12-07", "second"),
            ("2026-02-30", "invalid"),
            ("2026-10-01T08:00:00", "middle"),
        ]
        .into_iter()
        .map(|(date, title)| {
            make_record([
                String::new(),
                date.into(),
                title.into(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
            ])
        })
        .collect();
        sort_by_broadcast_date(&mut records);
        assert_eq!(
            records.iter().map(|r| r.tt.as_str()).collect::<Vec<_>>(),
            vec!["first", "second", "middle", "older", "blank", "invalid"]
        );
        assert_eq!(broadcast_date_key("2024-02-29"), Some((2024, 2, 29)));
        assert_eq!(broadcast_date_key("2026-02-29"), None);
    }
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
        let payload = html
            .split_once("<script id=\"archive-data\" type=\"application/octet-stream\">")
            .unwrap()
            .1
            .split_once("</script>")
            .unwrap()
            .0;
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
            make_record([
                "A".into(),
                "2026-12-01".into(),
                "title 1".into(),
                "3《rPlay".into(),
                "".into(),
                "".into(),
                "".into(),
            ]),
            make_record([
                "B".into(),
                "".into(),
                "title 2".into(),
                "RPLAY".into(),
                "".into(),
                "".into(),
                "".into(),
            ]),
            make_record([
                "C".into(),
                "".into(),
                "title 3".into(),
                "Unregistered".into(),
                "".into(),
                "".into(),
                "".into(),
            ]),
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
        assert_eq!(
            decode_rendered(&render(&records, false).unwrap()),
            serde_json::to_value(&records).unwrap()
        );
    }
    #[test]
    fn preserves_special_characters_and_empty_data() {
        let record = make_record([
            "".into(),
            "".into(),
            "</script>\u{2028}\u{2029}__JS_PLACEHOLDER__ 한글 日本語 🎙️".into(),
            "".into(),
            "".into(),
            "".into(),
            "".into(),
        ]);
        let records = [record];
        let html = render(&records, false).unwrap();
        assert_eq!(
            decode_rendered(&html),
            serde_json::to_value(&records).unwrap()
        );
        assert!(html.contains(JS));
        assert!(html.contains(CSS));
        assert!(!html.contains("__DATA_GZIP_BASE64_PLACEHOLDER__"));
        assert_eq!(
            decode_rendered(&render(&[], false).unwrap()),
            serde_json::json!([])
        );
    }
}
