//! HTTPS downloads through Windows' own WinHTTP: it uses the computer's proxy settings (including a
//! company's automatic proxy script) and Windows' certificate store, so it works wherever the browser does,
//! with no extra libraries in the app. Only https:// addresses; redirects are followed.

use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::Path;
use windows_sys::Win32::Networking::WinHttp::*;

const AGENT: &str = concat!("TalkToMe/", env!("TTM_VERSION"));

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct Handle(*mut core::ffi::c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

fn last_error(what: &str) -> String {
    let code = unsafe { windows_sys::Win32::Foundation::GetLastError() };
    let hint = match code {
        12002 => " (timed out)",
        12007 => " (name not resolved: offline?)",
        12029 | 12030 => " (couldn't connect: offline or blocked?)",
        12175 | 12045 | 12169 => " (certificate problem)",
        _ => "",
    };
    format!("{what} failed: WinHTTP error {code}{hint}")
}

/// An open GET request whose response headers have arrived.
struct Response {
    req: Handle,
    _conn: Handle,
    _session: Handle,
    /// Content-Length, when the server sent one.
    pub length: Option<u64>,
}

fn open(url: &str) -> Result<Response, String> {
    let rest = url.strip_prefix("https://").ok_or_else(|| format!("not an https:// address: {url}"))?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    unsafe {
        // 4 = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: the system's proxy settings, auto-detect and PAC included.
        let session = Handle(WinHttpOpen(wide(AGENT).as_ptr(), 4, std::ptr::null(), std::ptr::null(), 0));
        if session.0.is_null() {
            return Err(last_error("WinHttpOpen"));
        }
        // Resolve, connect, send, receive (ms). Receive is per read, so a slow but steady download is fine.
        WinHttpSetTimeouts(session.0, 15_000, 15_000, 30_000, 60_000);
        let conn = Handle(WinHttpConnect(session.0, wide(host).as_ptr(), 443, 0));
        if conn.0.is_null() {
            return Err(last_error("connect"));
        }
        let req = Handle(WinHttpOpenRequest(
            conn.0,
            wide("GET").as_ptr(),
            wide(path).as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ));
        if req.0.is_null() {
            return Err(last_error("request"));
        }
        if WinHttpSendRequest(req.0, std::ptr::null(), 0, std::ptr::null(), 0, 0, 0) == 0 {
            return Err(last_error("send"));
        }
        if WinHttpReceiveResponse(req.0, std::ptr::null_mut()) == 0 {
            return Err(last_error("response"));
        }
        let number = |what: u32| -> Option<u64> {
            let mut v: u32 = 0;
            let mut len = 4u32;
            let ok = WinHttpQueryHeaders(
                req.0,
                what | WINHTTP_QUERY_FLAG_NUMBER,
                std::ptr::null(),
                &mut v as *mut u32 as _,
                &mut len,
                std::ptr::null_mut(),
            );
            (ok != 0).then_some(v as u64)
        };
        let status = number(WINHTTP_QUERY_STATUS_CODE).unwrap_or(0);
        if status != 200 {
            return Err(format!("{url}: HTTP {status}"));
        }
        // Content-Length as a string: a 32-bit number can't hold a file over 4 GB.
        let length = {
            let mut buf = [0u16; 32];
            let mut len = (buf.len() * 2) as u32;
            let ok = WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_CONTENT_LENGTH,
                std::ptr::null(),
                buf.as_mut_ptr() as _,
                &mut len,
                std::ptr::null_mut(),
            );
            if ok != 0 {
                String::from_utf16_lossy(&buf[..len as usize / 2]).trim().parse().ok()
            } else {
                None
            }
        };
        Ok(Response { req, _conn: conn, _session: session, length })
    }
}

impl Response {
    /// The next piece of the body; empty at the end.
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, String> {
        let mut got = 0u32;
        let ok = unsafe { WinHttpReadData(self.req.0, buf.as_mut_ptr() as _, buf.len() as u32, &mut got) };
        if ok == 0 {
            return Err(last_error("download"));
        }
        Ok(got as usize)
    }
}

/// A small file (VERSION, SHA256SUMS.txt), at most `max` bytes.
pub fn get(url: &str, max: usize) -> Result<Vec<u8>, String> {
    let mut r = open(url)?;
    let mut out = Vec::new();
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            return Ok(out);
        }
        out.extend_from_slice(&buf[..n]);
        if out.len() > max {
            return Err(format!("{url}: larger than expected"));
        }
    }
}

/// Downloads `url` into `dest` (overwritten), calling `progress(done, total)` now and then, and returns the
/// file's SHA-256 (lowercase hex). Stops with an error if `stop()` turns true.
pub fn download(
    url: &str,
    dest: &Path,
    progress: &mut dyn FnMut(u64, Option<u64>),
    stop: &dyn Fn() -> bool,
) -> Result<String, String> {
    let mut r = open(url)?;
    let mut file = std::fs::File::create(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    let mut last = std::time::Instant::now();
    loop {
        if stop() {
            return Err("stopped".into());
        }
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(|e| format!("{}: {e}", dest.display()))?;
        done += n as u64;
        if last.elapsed().as_millis() >= 250 {
            last = std::time::Instant::now();
            progress(done, r.length);
        }
    }
    file.sync_all().map_err(|e| format!("{}: {e}", dest.display()))?;
    if let Some(len) = r.length {
        if done != len {
            return Err(format!("{url}: got {done} of {len} bytes"));
        }
    }
    progress(done, r.length);
    Ok(hex(&hash.finalize()))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// SHA-256 of a file on disk (lowercase hex).
pub fn sha256_file(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("{}: {e}", path.display()))?;
        if n == 0 {
            return Ok(hex(&hash.finalize()));
        }
        hash.update(&buf[..n]);
    }
}
