//! IT policies: registry values under SOFTWARE\Policies\TalkToMe (HKLM wins over HKCU), the same ones the
//! Python app read, so a Group Policy set up for it (packaging/policy) keeps working. Read once at start.
//!   Updates         DWORD  0 = never contact the update server, 1 = only when the user picks Check for
//!                          updates, 2 = automatic (default)
//!   UpdateSource    string where updates come from instead of GitHub: an https:// address or a folder / UNC
//!                          path holding VERSION, SHA256SUMS.txt and TalkToMe-Update.exe
//!   ModelDownloads  DWORD  0 = never download speech models from huggingface.co
//!   ModelSource     string a folder / UNC path holding the ggml-*.bin speech model files
//! (CloudCleanup and LogText have nothing to lock here: this app has no cloud cleanup and never logs words.)

use std::sync::OnceLock;
use windows_sys::Win32::System::Registry::*;

#[derive(Default, Debug)]
pub struct Policy {
    pub updates: Option<u32>,
    pub update_source: Option<String>,
    pub model_downloads: Option<u32>,
    pub model_source: Option<String>,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn dword(hive: HKEY, name: &str) -> Option<u32> {
    let mut v: u32 = 0;
    let mut len = 4u32;
    let ok = unsafe {
        RegGetValueW(
            hive,
            wide("SOFTWARE\\Policies\\TalkToMe").as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut v as *mut u32 as _,
            &mut len,
        )
    };
    (ok == 0).then_some(v)
}

fn string(hive: HKEY, name: &str) -> Option<String> {
    let mut buf = vec![0u16; 2048];
    let mut len = (buf.len() * 2) as u32;
    let ok = unsafe {
        RegGetValueW(
            hive,
            wide("SOFTWARE\\Policies\\TalkToMe").as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as _,
            &mut len,
        )
    };
    if ok != 0 {
        return None;
    }
    let s = String::from_utf16_lossy(&buf[..(len as usize / 2)]).trim_end_matches('\0').trim().to_string();
    (!s.is_empty()).then_some(s)
}

pub fn get() -> &'static Policy {
    static P: OnceLock<Policy> = OnceLock::new();
    P.get_or_init(|| {
        let mut p = Policy::default();
        for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            // HKLM last, so it wins.
            p.updates = dword(hive, "Updates").or(p.updates);
            p.update_source = string(hive, "UpdateSource").or(p.update_source.take());
            p.model_downloads = dword(hive, "ModelDownloads").or(p.model_downloads);
            p.model_source = string(hive, "ModelSource").or(p.model_source.take());
        }
        if p.updates.is_some() || p.update_source.is_some() || p.model_downloads.is_some() || p.model_source.is_some() {
            crate::log::note(&format!("IT policy in effect: {p:?}"));
        }
        p
    })
}
