//! Embedded archive format shared by generation, comparison and local serving.
use crate::broadcast::Record;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use flate2::{write::GzEncoder, Compression};
use std::{
    error::Error,
    io::{self, Write},
    path::Path,
    time::Instant,
};

pub const TEMPLATE: &str = include_str!("../assets/template.html");
pub const CSS: &str = include_str!("../assets/style.css");
pub const JS: &str = include_str!("../assets/script.js");
pub const START: &str = "<script id=\"archive-data\" type=\"application/octet-stream\">";
pub(crate) fn payload(html: &str) -> Result<&str, &'static str> {
    let p = html
        .split_once(START)
        .and_then(|(_, s)| s.split_once("</script>"))
        .map(|(s, _)| s)
        .ok_or("지원되는 압축 HTML이 아닙니다. HTML을 수동으로 다시 생성하세요.")?;
    if p.is_empty()
        || p.len() % 4 != 0
        || !p
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
    {
        return Err("압축 데이터 형식 오류");
    }
    Ok(p)
}

pub fn read_records<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Vec<T>, Box<dyn Error>> {
    let html = std::fs::read_to_string(path)?;
    let bytes = STANDARD.decode(payload(&html)?)?;
    drop(html);
    decode_records(&bytes)
}

pub fn decode_records<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
) -> Result<Vec<T>, Box<dyn Error>> {
    let reader = io::BufReader::new(flate2::read::GzDecoder::new(bytes));
    Ok(serde_json::from_reader(reader)?)
}

fn compress_records(records: &[Record], progress: bool) -> Result<String, Box<dyn Error>> {
    let started = Instant::now();
    if progress {
        crate::worklog::line(format_args!("[5/8] JSON 직렬화 및 Gzip 압축 중..."));
    }
    // JSON을 바로 Gzip 인코더로 써서 중간의 큰 JSON 문자열을 만들지 않는다.
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    {
        // 작은 JSON 쓰기 호출을 묶어서 압축기의 호출 비용을 줄인다.
        let mut buffered = io::BufWriter::with_capacity(64 * 1024, &mut encoder);
        serde_json::to_writer(&mut buffered, records)?;
        buffered.flush()?;
    }
    let compressed = encoder.finish()?;
    if progress {
        crate::worklog::line(format_args!(
            "      Gzip 압축 완료: {} bytes / {:.2}초",
            compressed.len(),
            started.elapsed().as_secs_f64()
        ));
    }
    let started = Instant::now();
    if progress {
        crate::worklog::line(format_args!("[6/8] Base64 인코딩 중..."));
    }
    let encoded = STANDARD.encode(compressed);
    if progress {
        crate::worklog::line(format_args!(
            "      인코딩 완료: {} bytes / {:.2}초",
            encoded.len(),
            started.elapsed().as_secs_f64()
        ));
    }
    Ok(encoded)
}
#[cfg(test)]
pub fn render(records: &[Record], progress: bool) -> Result<String, Box<dyn Error>> {
    render_with_favorites(records, progress, &[])
}
pub fn render_with_favorites(
    records: &[Record],
    progress: bool,
    names: &[String],
) -> Result<String, Box<dyn Error>> {
    let data = compress_records(records, progress)?;
    let started = Instant::now();
    if progress {
        crate::worklog::line(format_args!(
            "[7/8] HTML, CSS, JavaScript 및 압축 데이터 결합 중..."
        ));
    }
    let html = render_payload_with_favorites(&data, names);
    if progress {
        crate::worklog::line(format_args!(
            "      HTML 생성 완료: {} bytes / {:.2}초",
            html.len(),
            started.elapsed().as_secs_f64()
        ));
    }
    Ok(html)
}
pub fn render_payload(data: &str) -> String {
    render_payload_with_favorites(data, &[])
}
pub fn favorite_snapshot(names: &[String]) -> String {
    // Prevent HTML script termination even for arbitrary streamer names.
    serde_json::json!(names).to_string().replace('<', "\\u003c")
}
pub fn render_payload_with_favorites(data: &str, names: &[String]) -> String {
    let snapshot = favorite_snapshot(names);
    // 한 번에 치환: 데이터나 JS 내부에 같은 토큰이 있어도 다시 치환하지 않는다.
    let replacements = [
        ("__CSS_PLACEHOLDER__", CSS),
        ("__JS_PLACEHOLDER__", JS),
        ("__DATA_GZIP_BASE64_PLACEHOLDER__", data),
        ("__FAVORITE_SNAPSHOT__", snapshot.as_str()),
    ];
    let mut html = String::with_capacity(TEMPLATE.len() + CSS.len() + JS.len() + data.len());
    let mut rest = TEMPLATE;
    loop {
        let next = replacements
            .iter()
            .filter_map(|(token, replacement)| {
                rest.find(*token).map(|idx| (idx, *token, *replacement))
            })
            .min_by_key(|(idx, _, _)| *idx);
        match next {
            Some((idx, token, replacement)) => {
                html.push_str(&rest[..idx]);
                html.push_str(replacement);
                rest = &rest[idx + token.len()..];
            }
            None => {
                html.push_str(rest);
                break;
            }
        }
    }
    html
}
