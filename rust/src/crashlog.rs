//! If the app crashes, one line in talktome-rs.log says where: the exception code, the module and offset
//! where it happened, and the app's own code addresses found on the stack (offsets from the exe's base:
//! `llvm-objdump -d TalkToMe.exe` of that same build, at 0x140000000 + offset). Never logs any data,
//! only addresses.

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
    unsafe { AddVectoredExceptionHandler(1, handler) };
}
