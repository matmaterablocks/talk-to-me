//! If the app crashes, one line in talktome-rs.log says where: the exception code, the module and offset
//! where it happened, and the app's own code addresses found on the stack (offsets from the exe's base:
//! `llvm-objdump -d TalkToMe.exe` of that same build, at 0x140000000 + offset). Never logs any data,
//! only addresses.
//!
//! And if the app stops on its own (a crash, or the graphics driver giving up: whisper.cpp's Vulkan code
//! simply exits when the GPU is lost, which can happen after sleep), it starts itself again, so the talk keys
//! don't quietly stop working until the next restart of the PC.

use std::sync::atomic::{AtomicU32, Ordering};

#[repr(C)]
struct ExceptionRecord {
    code: u32,
    flags: u32,
    record: *mut ExceptionRecord,
    address: *mut core::ffi::c_void,
}

#[repr(C)]
struct ExceptionPointers {
    record: *mut ExceptionRecord,
    context: *mut u8,
}

#[link(name = "kernel32")]
extern "system" {
    fn AddVectoredExceptionHandler(
        first: u32,
        handler: unsafe extern "system" fn(*mut ExceptionPointers) -> i32,
    ) -> *mut core::ffi::c_void;
    fn GetModuleHandleExW(flags: u32, name: *const u16, module: *mut isize) -> i32;
    fn GetModuleFileNameW(module: isize, name: *mut u16, size: u32) -> u32;
    fn GetModuleHandleW(name: *const u16) -> isize;
    fn SetUnhandledExceptionFilter(
        filter: Option<unsafe extern "system" fn(*mut ExceptionPointers) -> i32>,
    ) -> *mut core::ffi::c_void;
}

// The C runtime: runs `atexit` functions on exit() (what whisper.cpp's Vulkan backend calls when the GPU is
// lost) and the SIGABRT handler on abort() (a C++ exception nobody caught, e.g. a lost Vulkan device).
extern "C" {
    fn atexit(f: extern "C" fn()) -> i32;
    fn signal(sig: i32, handler: usize) -> usize;
}
const SIGABRT: i32 = 22;

/// Set before every exit the app means to make (Quit, an update, a newer copy taking over).
static DELIBERATE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
static RELAUNCHED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// How many times in a row the app restarted itself (0 = started normally).
static RESTARTS: AtomicU32 = AtomicU32::new(0);
const RELAUNCH_ENV: &str = "TTM_RELAUNCHED";

/// Ends the app on purpose (no restart).
pub fn exit(code: i32) -> ! {
    DELIBERATE.store(true, Ordering::SeqCst);
    std::process::exit(code)
}

/// Starts a new copy of the app, once, unless this exit was meant or the app keeps failing.
fn relaunch(why: &str) {
    if DELIBERATE.load(Ordering::SeqCst) || RELAUNCHED.swap(true, Ordering::SeqCst) {
        return;
    }
    // Windows shutting down or logging off: let it.
    const SM_SHUTTINGDOWN: i32 = 0x2000;
    if unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics(SM_SHUTTINGDOWN) } != 0 {
        return;
    }
    // A copy that fails within a minute of starting (no GPU, broken model) would only fail again; and at most
    // 5 restarts in a row.
    let up = STARTED.get().map(|t| t.elapsed().as_secs()).unwrap_or(0);
    let count = RESTARTS.load(Ordering::SeqCst);
    if up < 60 || count >= 5 {
        crate::log::note(&format!("stopped unexpectedly ({why}) after {up} s; not restarting"));
        return;
    }
    crate::log::note(&format!("stopped unexpectedly ({why}) after {up} s; starting again"));
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).env(RELAUNCH_ENV, (count + 1).to_string()).spawn();
    }
}

/// Starts a fresh copy of the app, which closes this one as it starts (the same hand-over as opening the app
/// again). `quiet`: the new copy shows nothing while it loads (the automatic restart while you're away).
pub fn restart(quiet: bool) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let mut cmd = std::process::Command::new(exe);
    if quiet {
        cmd.env(QUIET_ENV, "1");
    }
    match cmd.spawn() {
        Ok(_) => true,
        Err(e) => {
            crate::log::note(&format!("couldn't restart: {e}"));
            false
        }
    }
}

const QUIET_ENV: &str = "TTM_QUIET_START";
static QUIET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// True when this copy was started by the automatic restart (no loading notices).
pub fn quiet_start() -> bool {
    QUIET.load(Ordering::SeqCst)
}

extern "C" fn on_exit() {
    relaunch("exit");
}

extern "C" fn on_abort(_: i32) {
    relaunch("abort");
}

unsafe extern "system" fn on_unhandled(_: *mut ExceptionPointers) -> i32 {
    relaunch("crash");
    0 // EXCEPTION_CONTINUE_SEARCH: Windows ends the process as usual
}

/// True when this copy was started by `relaunch`.
pub fn was_relaunched() -> bool {
    RESTARTS.load(Ordering::SeqCst) > 0
}

static LOGGED: AtomicU32 = AtomicU32::new(0);

fn module_of(addr: usize) -> (String, usize) {
    unsafe {
        let mut m: isize = 0;
        // FROM_ADDRESS | UNCHANGED_REFCOUNT
        if GetModuleHandleExW(4 | 2, addr as *const u16, &mut m) == 0 {
            return ("?".into(), addr);
        }
        let mut buf = [0u16; 260];
        let n = GetModuleFileNameW(m, buf.as_mut_ptr(), 260) as usize;
        let path = String::from_utf16_lossy(&buf[..n]);
        let name = path.rsplit('\\').next().unwrap_or("?").to_string();
        (name, addr - m as usize)
    }
}

unsafe extern "system" fn handler(info: *mut ExceptionPointers) -> i32 {
    let rec = &*(*info).record;
    // Only access violations and the like; drivers raise and handle other exceptions all the time.
    let serious = matches!(rec.code, 0xC000_0005 | 0xC000_041D | 0xC000_001D | 0xC000_0096);
    if !serious || LOGGED.fetch_add(1, Ordering::Relaxed) >= 3 {
        return 0; // EXCEPTION_CONTINUE_SEARCH
    }
    let (module, offset) = module_of(rec.address as usize);
    // x64 CONTEXT: Rsp at 0x98, Rip at 0xF8.
    let ctx = (*info).context;
    let rsp = *(ctx.add(0x98) as *const usize);
    let base = GetModuleHandleW(std::ptr::null()) as usize;
    let size = {
        let pe = base + *((base + 0x3c) as *const u32) as usize;
        *((pe + 0x18 + 0x38) as *const u32) as usize // OptionalHeader.SizeOfImage
    };
    // Don't read past the top of this thread's stack (TEB.StackBase).
    let stack_top: usize;
    core::arch::asm!("mov {}, gs:[8]", out(reg) stack_top);
    let mut ours = Vec::new();
    for i in 0..4096 {
        if rsp + i * 8 + 8 > stack_top {
            break;
        }
        let v = *((rsp + i * 8) as *const usize);
        if v > base && v < base + size {
            ours.push(format!("{:#x}", v - base));
            if ours.len() == 16 {
                break;
            }
        }
    }
    let thread = std::thread::current();
    crate::log::note(&format!(
        "CRASH {:#x} in {module}+{offset:#x} (thread {}) app frames: {}",
        rec.code,
        thread.name().unwrap_or("?"),
        ours.join(" ")
    ));
    0
}

pub fn install() {
    STARTED.get_or_init(std::time::Instant::now);
    // Read once and cleared, so programs this copy starts (the update installer) don't inherit it.
    let count = std::env::var(RELAUNCH_ENV).ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    RESTARTS.store(count, Ordering::SeqCst);
    std::env::remove_var(RELAUNCH_ENV);
    QUIET.store(std::env::var_os(QUIET_ENV).is_some(), Ordering::SeqCst);
    std::env::remove_var(QUIET_ENV);
    unsafe {
        AddVectoredExceptionHandler(1, handler);
        SetUnhandledExceptionFilter(Some(on_unhandled));
        atexit(on_exit);
        signal(SIGABRT, on_abort as extern "C" fn(i32) as usize);
    }
}
