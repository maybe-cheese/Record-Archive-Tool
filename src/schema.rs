//! Strict conversion checks. All eight headers are required.
use calamine::Data;
use serde_json::Value;
use std::error::Error;

pub const KEYS: [&str; 7] = ["Stream_Cv", "Stream_Date", "Stream_title", "Stream_Planform", "Stream_MEGALinks", "Stream_MovieSize", "Stream_m4aSize"];

pub const TG: &str = "Stream_telegram_Link";

pub fn check_header(header: &[Data], start_row: u32) -> Result<(), Box<dyn Error>> {
    if start_row != 0 { return Err("첫 번째 행에 헤더가 없습니다.".into()); }
    let mut errors = Vec::new();
    for name in KEYS.into_iter().chain(std::iter::once(TG)) {
        let count = header.iter().filter(|c| matches!(c, Data::String(s) if s == name)).count();
        if count == 0 { errors.push(format!("필수 열 누락: {name}")); }
        if count > 1 { errors.push(format!("중복 헤더: {name}")); }
    }
    if errors.is_empty() { Ok(()) } else { Err(errors.join("\n").into()) }
}

#[derive(Default)]
pub struct Validation { errors: usize, examples: Vec<String>, populated: usize }
impl Validation {
    fn error(&mut self, row: usize, column: &str, reason: &str) {
        self.errors += 1;
        if self.examples.len() < 12 { self.examples.push(format!("{row}행 / {column}: {reason}")); }
    }
    pub fn check_row(&mut self, row_number: usize, row: &[Data], cols: &[Option<usize>; 7], tg_col: Option<usize>, fields: &[String; 7], tg: &str) {
        for (name, col) in KEYS.into_iter().zip(cols.iter().copied()).chain(std::iter::once((TG, tg_col))) {
            if matches!(col.and_then(|i| row.get(i)), Some(Data::Error(_))) { self.error(row_number, name, "Excel 셀 오류"); }
        }
        if fields.iter().any(|s| !s.is_empty()) || !tg.is_empty() { self.populated += 1; }
        // Empty cells are supported, but nonempty malformed link JSON is never silently dropped.
        for (column, text, telegram) in [("Stream_MEGALinks", fields[4].as_str(), false), (TG, tg, true)] {
            if let Err(reason) = check_links(text, telegram) { self.error(row_number, column, &reason); }
        }
    }
    pub fn finish(self, records: usize) -> Result<(), Box<dyn Error>> {
        if self.errors > 0 {
            return Err(format!("XLSX 구조/데이터 검사 실패 (문제 셀 {}개).\n{}{}", self.errors, self.examples.join("\n"), if self.errors > self.examples.len() { "\n나머지 오류 생략" } else { "" }).into());
        }
        if records == 0 || self.populated == 0 { return Err("실제 데이터 행이 없습니다. 빈 HTML로 덮어쓰지 않습니다.".into()); }
        Ok(())
    }
}
fn check_links(text: &str, telegram: bool) -> Result<(), String> {
    if text.is_empty() { return Ok(()); }
    let value: Value = serde_json::from_str(text).map_err(|_| "올바르지 않은 JSON".to_owned())?;
    let (array, url_key) = if telegram { ("TelegramLinks", "TelegramLink") } else { ("MEGALinks", "MEGALinks") };
    let items = value.get(array).and_then(Value::as_array).ok_or_else(|| format!("{array} 배열 누락 또는 타입 변경"))?;
    for (i, item) in items.iter().enumerate() {
        let err = |s: &str| format!("항목 {}: {s}", i + 1);
        let obj = item.as_object().ok_or_else(|| err("객체가 아님"))?;
        let url = obj.get(url_key).and_then(Value::as_str).map(str::trim).ok_or_else(|| err("링크 필드 누락 또는 타입 변경"))?;
        // The legacy parser explicitly skips empty MEGA placeholders; preserve that behavior.
        if !telegram && url.is_empty() { continue; }
        let valid = if telegram { crate::telegram::valid_post(url) } else {
            (url.starts_with("https://mega.nz/") || url.starts_with("https://mega.co.nz/")) && !url.chars().any(|c| c.is_whitespace() || c.is_control())
        };
        if !valid { return Err(err("지원하지 않는 링크 형식")); }
        if let Some(name) = obj.get("FileNames") {
            if !name.is_string() { return Err(err("FileNames 타입 변경")); }
        } else if !telegram { return Err(err("FileNames 누락")); }
        if !telegram {
            if let Some(size) = obj.get("Size") {
                let n = match size { Value::Number(n) => n.as_f64(), Value::String(s) => s.trim().parse::<f64>().ok(), _ => None };
                if !n.is_some_and(|n| n.is_finite() && n >= 0.0) { return Err(err("Size가 유효한 숫자가 아님")); }
            } else { return Err(err("Size 누락")); }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn header() -> Vec<Data> { KEYS.into_iter().chain([TG]).map(|s| Data::String(s.into())).collect() }
    #[test] fn header_order_and_extra_columns() { let mut h = header(); h.reverse(); h.push(Data::String("Extra".into())); assert!(check_header(&h, 0).is_ok()); }
    #[test] fn missing_and_duplicate_headers() {
        let mut h = header(); h.pop(); assert!(check_header(&h, 0).is_err());
        let mut h = header(); h.push(Data::String(KEYS[0].into())); assert!(check_header(&h, 0).is_err());
        assert!(check_header(&header(), 1).is_err());
    }
    #[test] fn links() {
        assert!(check_links("", false).is_ok());
        assert!(check_links(r#"{"MEGALinks":[{"MEGALinks":"https://mega.nz/file/example#key","FileNames":"a.m4a","Size":1024}]}"#, false).is_ok());
        assert!(check_links(r#"{"TelegramLinks":[{"TelegramLink":"https://t.me/c/123/45"}]}"#, true).is_ok());
        assert!(check_links("broken", false).is_err());
        assert!(check_links(r#"{"MEGALinks":{}}"#, false).is_err());
        assert!(check_links(r#"{"MEGALinks":[{"MEGALinks":"https://mega.nz/file/x","FileNames":"a","Size":"NaN"}]}"#, false).is_err());
        assert!(check_links(r#"{"TelegramLinks":[{"TelegramLink":"https://bad.example/123"}]}"#, true).is_err());
    }
}
