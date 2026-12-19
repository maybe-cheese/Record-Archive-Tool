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
mod broadcast;
mod files;
mod html;
mod xlsx;
use std::{env, error::Error, io::{self, Write}, path::PathBuf, process::ExitCode};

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
