//! The hourly health line in the log: how long the app has been up, how much memory it holds, and how often
//! it had to reopen the mic or reload a model. So "it got worse over time" can be checked against numbers.

use std::time::Duration;
use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// (working set, private bytes) in MB.
pub fn memory_mb() -> (f64, f64) {
    unsafe {
        let mut c: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        if GetProcessMemoryInfo(GetCurrentProcess(), &mut c as *mut _ as *mut _, c.cb) == 0 {
            return (0.0, 0.0);
        }
        (c.WorkingSetSize as f64 / 1048576.0, c.PrivateUsage as f64 / 1048576.0)
    }
}

pub fn line(up: Duration, takes: u32, mic_reopens: u32, model_reloads: u32) -> String {
    let (ws, private) = memory_mb();
    format!(
        "health: up {:.1} h, {takes} takes, memory {ws:.0} MB (private {private:.0} MB), mic reopened {mic_reopens}x, model reloaded {model_reloads}x",
        up.as_secs_f64() / 3600.0
    )
}
