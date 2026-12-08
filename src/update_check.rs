//! One public release lookup; no downloads, credentials or archive data.
#[cfg(windows)]
pub const RELEASES: &str = "https://github.com/maybe-cheese/Record-Archive-Tool/releases/latest";

fn version(text: &str) -> Option<[u64; 3]> {
    let mut parts = text.split('.');
    let mut result = [0; 3];
    for n in &mut result {
        let p = parts.next()?;
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) || (p.len() > 1 && p.starts_with('0')) { return None; }
        *n = p.parse().ok()?;
    }
    if parts.next().is_some() { return None; }
    Some(result)
}

fn newer(body: &[u8], current: &str) -> Result<Option<String>, ()> {
    #[derive(serde::Deserialize)]
    struct Release { tag_name: String, draft: bool, prerelease: bool }
    let r: Release = serde_json::from_slice(body).map_err(|_| ())?;
    if r.draft || r.prerelease { return Err(()); }
    let remote = version(r.tag_name.strip_prefix('v').ok_or(())?).ok_or(())?;
    let current = version(current).ok_or(())?;
    Ok((remote > current).then_some(r.tag_name))
}

#[cfg(windows)]
mod windows {
    use super::newer;
    use std::{ffi::c_void, ptr::{null, null_mut}, sync::mpsc::{self, Receiver, TryRecvError}};
    type Internet = *mut c_void;
    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpOpen(agent: *const u16, access: u32, proxy: *const u16, bypass: *const u16, flags: u32) -> Internet;
        fn WinHttpConnect(session: Internet, server: *const u16, port: u16, reserved: u32) -> Internet;
        fn WinHttpOpenRequest(connection: Internet, verb: *const u16, object: *const u16, version: *const u16, referer: *const u16, accept: *const *const u16, flags: u32) -> Internet;
        fn WinHttpSetTimeouts(handle: Internet, resolve: i32, connect: i32, send: i32, receive: i32) -> i32;
        fn WinHttpSetOption(handle: Internet, option: u32, buffer: *const c_void, length: u32) -> i32;
        fn WinHttpSendRequest(request: Internet, headers: *const u16, headers_len: u32, optional: *mut c_void, optional_len: u32, total: u32, context: usize) -> i32;
        fn WinHttpReceiveResponse(request: Internet, reserved: *mut c_void) -> i32;
        fn WinHttpQueryHeaders(request: Internet, level: u32, name: *const u16, buffer: *mut c_void, length: *mut u32, index: *mut u32) -> i32;
        fn WinHttpReadData(request: Internet, buffer: *mut c_void, bytes: u32, read: *mut u32) -> i32;
        fn WinHttpCloseHandle(handle: Internet) -> i32;
    }
    struct Handle(Internet);
    impl Handle {
        fn new(raw: Internet) -> Result<Self, ()> { if raw.is_null() { Err(()) } else { Ok(Self(raw)) } }
    }
    impl Drop for Handle {
        fn drop(&mut self) { unsafe { WinHttpCloseHandle(self.0); } }
    }
    fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
    fn ok(value: i32) -> Result<(), ()> { if value == 0 { Err(()) } else { Ok(()) } }
    fn fetch() -> Result<Vec<u8>, ()> {
        // Synchronous WinHTTP lives only on the worker. Handles close in reverse order.
        unsafe {
            let session = Handle::new(WinHttpOpen(wide("Record-Archive-Tool").as_ptr(), 4, null(), null(), 0))?; // automatic proxy
            ok(WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 5000))?;
            let connection = Handle::new(WinHttpConnect(session.0, wide("api.github.com").as_ptr(), 443, 0))?;
            let request = Handle::new(WinHttpOpenRequest(connection.0, wide("GET").as_ptr(), wide("/repos/maybe-cheese/Record-Archive-Tool/releases/latest").as_ptr(), null(), null(), null(), 0x00800000))?; // HTTPS
            // Keep the request on the fixed API host; never follow redirects or disable TLS validation.
            let never_redirect = 0u32;
            ok(WinHttpSetOption(request.0, 88, (&never_redirect as *const u32).cast(), 4))?;
            let headers = wide("Accept: application/vnd.github+json\r\n");
            ok(WinHttpSendRequest(request.0, headers.as_ptr(), (headers.len()-1) as u32, null_mut(), 0, 0, 0))?;
            ok(WinHttpReceiveResponse(request.0, null_mut()))?;
            let mut status = 0u32;
            let mut size = 4u32;
            ok(WinHttpQueryHeaders(request.0, 19 | 0x20000000, null(), (&mut status as *mut u32).cast(), &mut size, null_mut()))?;
            if status != 200 { return Err(()); }
            let mut body = Vec::new();
            let mut buf = [0u8; 8192];
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
            loop {
                if std::time::Instant::now() >= deadline { return Err(()); }
                let mut read = 0u32;
                ok(WinHttpReadData(request.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut read))?;
                if read == 0 { return Ok(body); }
                if read as usize > buf.len() || body.len() + read as usize > 256 * 1024 { return Err(()); }
                body.extend_from_slice(&buf[..read as usize]);
            }
        }
    }

    pub enum Check {
        NotStarted,
        Checking(Receiver<Result<Option<String>, ()>>, std::time::Instant),
        Current,
        New(String),
        Failed,
    }
    impl Check {
        pub fn start(&mut self, enabled: bool, ctx: &eframe::egui::Context) {
            if !enabled || !matches!(self, Self::NotStarted) { return; }
            let (tx, rx) = mpsc::channel();
            let ctx = ctx.clone();
            *self = if std::thread::Builder::new().spawn(move || {
                let _ = tx.send(fetch().and_then(|b| newer(&b, env!("CARGO_PKG_VERSION"))));
                ctx.request_repaint();
            }).is_ok() { Self::Checking(rx, std::time::Instant::now()) } else { Self::Failed };
        }
        pub fn poll(&mut self) {
            if let Self::Checking(rx, started) = self {
                *self = match rx.try_recv() {
                    Ok(Ok(Some(tag))) => Self::New(tag),
                    Ok(Ok(None)) => Self::Current,
                    Ok(Err(())) | Err(TryRecvError::Disconnected) => Self::Failed,
                    Err(TryRecvError::Empty) if started.elapsed() >= std::time::Duration::from_secs(25) => Self::Failed,
                    Err(TryRecvError::Empty) => return,
                };
            }
        }
    }
}
#[cfg(windows)]
pub use windows::Check;

#[cfg(test)]
mod tests {
    use super::*;
    fn release(tag: &str) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({"tag_name":tag,"draft":false,"prerelease":false,"html_url":"https://untrusted.example/"})).unwrap()
    }
    #[test]
    fn compares_numeric_versions() {
        assert_eq!(newer(&release("v1.10.0"), "1.9.0"), Ok(Some("v1.10.0".into())));
        assert_eq!(newer(&release("v1.1.0"), "1.1.0"), Ok(None));
        assert_eq!(newer(&release("v1.0.0"), "1.1.0"), Ok(None));
    }
    #[test]
    fn rejects_invalid_and_nonstable_releases() {
        for tag in ["v1.2", "v1.2.3-beta", "v01.2.3", "v1.2.3/evil", "v1.+2.3", "v1.2.3.4", "v18446744073709551616.0.0"] {
            assert!(newer(&release(tag), "1.1.0").is_err(), "{tag}");
        }
        for body in [r#"{"tag_name":"v2.0.0","draft":true,"prerelease":false}"#, r#"{"tag_name":"v2.0.0","draft":false,"prerelease":true}"#, r#"{"message":"API rate limit exceeded"}"#, "invalid"] {
            assert!(newer(body.as_bytes(), "1.1.0").is_err());
        }
    }
}
