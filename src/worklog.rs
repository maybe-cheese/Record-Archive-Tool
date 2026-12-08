//! Conversion diagnostics are sent from the worker to the GUI; CLI uses stdout.
use std::{cell::RefCell, fmt, fs::File, io::Write, sync::mpsc::Sender};
thread_local! { static SINK: RefCell<Option<Sender<String>>> = const { RefCell::new(None) }; static FILE: RefCell<Option<File>> = const { RefCell::new(None) }; }
#[cfg(windows)]
pub fn install_file(file: File) { FILE.with(|f| *f.borrow_mut() = Some(file)); }
pub fn install(tx: Sender<String>) { SINK.with(|s| *s.borrow_mut() = Some(tx)); }
pub fn line(args: fmt::Arguments<'_>) {
    let text = args.to_string();
    FILE.with(|f| { if let Some(file) = f.borrow_mut().as_mut() { let _ = writeln!(file, "{text}"); } });
    SINK.with(|s| { if let Some(tx) = s.borrow().as_ref() { let _ = tx.send(text); } else { println!("{text}"); } });
}
