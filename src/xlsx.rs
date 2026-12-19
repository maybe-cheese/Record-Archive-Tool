//! Workbook access and cell conversion, independent of column layout.
use calamine::{open_workbook, Data, Range, Reader, Xlsx};
use std::{error::Error, path::Path, time::Instant};

pub fn first_sheet(path: &Path, progress: bool) -> Result<Range<Data>, Box<dyn Error>> {
    let started = Instant::now();
    if progress {
        crate::worklog::line(format_args!("[1/8] XLSX 열기 및 첫 번째 시트 읽는 중..."));
    }
    let mut workbook: Xlsx<_> = open_workbook(path)?;
    let range = workbook
        .worksheet_range_at(0)
        .ok_or("엑셀 파일에 시트가 없습니다.")??;
    if progress {
        crate::worklog::line(format_args!(
            "      시트 읽기 완료: 행 {}개(헤더 포함, 사용 범위), 열 {}개 / {:.2}초",
            range.height(),
            range.width(),
            started.elapsed().as_secs_f64()
        ));
    }
    Ok(range)
}

// pandas.read_excel의 기본 결측치 문자열을 반영한다 (공백 제거 전 검사).
fn is_na(s: &str) -> bool {
    matches!(
        s,
        "" | "#N/A"
            | "#N/A N/A"
            | "#NA"
            | "-1.#IND"
            | "-1.#QNAN"
            | "-NaN"
            | "-nan"
            | "1.#IND"
            | "1.#QNAN"
            | "<NA>"
            | "N/A"
            | "NA"
            | "NULL"
            | "NaN"
            | "None"
            | "n/a"
            | "nan"
            | "null"
    )
}
pub fn cell_text(cell: Option<&Data>) -> String {
    match cell {
        None | Some(Data::Empty | Data::Error(_)) => String::new(),
        Some(Data::String(s)) if is_na(s) => String::new(),
        Some(Data::String(s)) => s.trim().to_owned(),
        Some(Data::Bool(b)) => if *b { "True" } else { "False" }.to_owned(),
        Some(Data::Float(n)) if n.is_nan() => String::new(),
        Some(Data::DateTime(d)) => d
            .as_datetime()
            .map(|v| v.to_string())
            .unwrap_or_else(|| d.to_string()),
        Some(Data::DateTimeIso(s)) => s.replace('T', " "),
        Some(other) => other.to_string().trim().to_owned(),
    }
}
