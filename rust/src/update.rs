//! Self-update from the GitHub repo's latest release, the same way the Python app did it:
//! 1. 20 s after start, then every 6 hours, read the VERSION file attached to the latest release (a plain
//!    download, no API, no rate limit).
//! 2. If it's newer, fetch SHA256SUMS.txt and TalkToMe-Update.exe into %LOCALAPPDATA%\TalkToMe\update and
//!    check the installer against the list.
//! 3. With "Install updates automatically" on, run it silently once you haven't talked for a bit; it closes
//!    this app, replaces TalkToMe.exe and starts the new one. With it off, the tray offers "Install update".
//!
//! IT can point updates elsewhere (UpdateSource) or turn them off / make them manual (Updates).
//! An all-users install in Program Files and a portable copy never update themselves.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

pub const VERSION: &str = env!("TTM_VERSION");
const INSTALLER: &str = "TalkToMe-Update.exe";

/// Set by the worker: talking or transcribing right now.
pub static BUSY: AtomicBool = AtomicBool::new(false);
/// Unix seconds of the last take (an update waits until you've been quiet for a while).
pub static LAST_TAKE: AtomicU64 = AtomicU64::new(0);
/// The "Install updates automatically" setting (kept current by the worker).
pub static AUTO: AtomicBool = AtomicBool::new(false);
/// A downloaded, checked update waiting to be installed.
pub static READY: Mutex<Option<String>> = Mutex::new(None);
static CHECKING: AtomicBool = AtomicBool::new(false);
static INSTALLING: AtomicBool = AtomicBool::new(false);

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn mark_take() {
    LAST_TAKE.store(now(), Ordering::Relaxed);
}

fn ver(s: &str) -> Vec<u64> {
    s.trim().trim_start_matches(['v', 'V']).split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

pub fn newer(a: &str, b: &str) -> bool {
    ver(a) > ver(b)
}

fn stage_dir() -> PathBuf {
    crate::config::app_dir().join("update")
}

/// 0 = never contact the update server, 1 = only when asked (tray), 2 = check by itself.
pub fn mode() -> u32 {
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
    let Some(dir) = exe_dir else { return 0 };
    if dir.join("config.json").is_file() {
        return 0; // a portable copy: the installer would put a second copy somewhere else
    }
    let probe = dir.join(".write-test");
    if std::fs::write(&probe, b"").is_err() {
        return 0; // Program Files (installed for all users): IT deploys new versions
    }
    let _ = std::fs::remove_file(probe);
    crate::policy::get().updates.unwrap_or(2).min(2)
}

/// Where VERSION, SHA256SUMS.txt and the installer come from: an https:// base address or a folder.
fn source(repo: &str) -> String {
    match &crate::policy::get().update_source {
        Some(s) => s.trim_end_matches(['/', '\\']).to_string(),
        None => format!("https://github.com/{repo}/releases/latest/download"),
    }
}

fn fetch_small(src: &str, name: &str) -> Result<String, String> {
    let bytes = if src.starts_with("https://") {
        crate::net::get(&format!("{src}/{name}"), 64 * 1024)?
    } else {
        std::fs::read(Path::new(src).join(name)).map_err(|e| format!("{src}\\{name}: {e}"))?
    };
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Checks for a newer version and, if there is one, downloads and verifies its installer.
/// Ok(Some(version)) when one is ready to install.
fn check_and_stage(repo: &str) -> Result<Option<String>, String> {
    let src = source(repo);
    let latest = fetch_small(&src, "VERSION")?.trim().to_string();
    if !newer(&latest, VERSION) {
        return Ok(None);
    }
    if READY.lock().unwrap().as_deref() == Some(latest.as_str()) {
        return Ok(Some(latest));
    }
    let sums = fetch_small(&src, "SHA256SUMS.txt")?;
    let want = sums
        .lines()
        .find_map(|l| {
            let mut it = l.split_whitespace();
            let (hash, name) = (it.next()?, it.next()?);
            (name.trim_start_matches('*') == INSTALLER).then(|| hash.to_lowercase())
        })
        .ok_or("SHA256SUMS.txt doesn't list the update installer")?;
    let dir = stage_dir();
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let exe = dir.join(INSTALLER);
    let got = if src.starts_with("https://") {
        crate::net::download(&format!("{src}/{INSTALLER}"), &exe, &mut |_, _| {}, &|| false)?
    } else {
        std::fs::copy(Path::new(&src).join(INSTALLER), &exe).map_err(|e| format!("copying the installer: {e}"))?;
        crate::net::sha256_file(&exe)?
    };
    if got != want {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(format!("the {latest} installer didn't match SHA256SUMS.txt; not installing it"));
    }
    crate::log::note(&format!("update {latest} downloaded and checked"));
    *READY.lock().unwrap() = Some(latest.clone());
    Ok(Some(latest))
}

/// Runs the downloaded installer silently. It closes this app (the same quit signal as opening it twice),
/// installs, and starts the new version.
pub fn install() {
    let Some(version) = READY.lock().unwrap().take() else { return };
    if INSTALLING.swap(true, Ordering::SeqCst) {
        return;
    }
    let exe = stage_dir().join(INSTALLER);
    let log = crate::config::app_dir().join("update-install.log");
    crate::log::note(&format!("installing update {version} (was {VERSION})"));
    use std::os::windows::process::CommandExt;
    let started = std::process::Command::new(&exe)
        .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/LAUNCH"])
        .arg(format!("/LOG={}", log.display()))
        .current_dir(stage_dir())
        .creation_flags(0x0000_0008 | 0x0000_0200) // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
        .spawn();
    if let Err(e) = started {
        crate::log::note(&format!("couldn't start the update installer: {e}"));
        INSTALLING.store(false, Ordering::SeqCst);
    }
}

/// One check, from the background timer (`manual` false) or the tray's Check for updates.
pub fn check(repo: String, manual: bool) {
    if CHECKING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let r = check_and_stage(&repo);
        CHECKING.store(false, Ordering::SeqCst);
        match r {
            Ok(Some(v)) => {
                if !AUTO.load(Ordering::Relaxed) || manual {
                    crate::ui::flash(
                        &format!("\u{2B07}  Talk To Me {v} is ready: tray menu \u{2192} Install update"),
                        crate::ui::GREEN,
                        6000,
                    );
                }
            }
            Ok(None) => {
                if manual {
                    crate::ui::flash(&format!("Talk To Me {VERSION} is up to date"), crate::ui::GREEN, 3000);
                }
            }
            Err(e) => {
                crate::log::note(&format!("update check: {e}"));
                if manual {
                    crate::ui::flash("Couldn't check for updates (see the log)", crate::ui::AMBER, 4000);
                }
            }
        }
    });
}

/// Starts the background checks (20 s after start, then every 6 h) and the idle installer.
pub fn start(repo: String) {
    let _ = std::fs::remove_dir_all(stage_dir()); // an installer that already ran, or a half download
    if mode() < 2 {
        if mode() == 0 {
            crate::log::note("automatic update checks are off (portable copy, all-users install or IT policy)");
        }
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(20));
        let mut next_check = 0u64;
        loop {
            if now() >= next_check {
                next_check = now() + 6 * 3600;
                check(repo.clone(), false);
            }
            // Install by itself only when you haven't talked for 2 minutes (and aren't talking now).
            let quiet = !BUSY.load(Ordering::Relaxed) && now().saturating_sub(LAST_TAKE.load(Ordering::Relaxed)) >= 120;
            if quiet && AUTO.load(Ordering::Relaxed) && READY.lock().unwrap().is_some() {
                install();
            }
            std::thread::sleep(Duration::from_secs(30));
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn versions_compare_by_number() {
        assert!(super::newer("2.0.1", "2.0.0"));
        assert!(super::newer("2.10.0", "2.9.9"));
        assert!(!super::newer("2.0.0", "2.0.0"));
        assert!(!super::newer("1.1.1", "2.0.0"));
        assert!(super::newer("v2.1", "2.0.5"));
    }
}
