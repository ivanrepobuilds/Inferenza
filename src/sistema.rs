//! System memory and file verification.

pub use crate::integrita::sha256;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

#[repr(C)]
struct MemoryStatusEx {
    length: u32,
    memory_load: u32,
    total_phys: u64,
    avail_phys: u64,
    total_page_file: u64,
    avail_page_file: u64,
    total_virtual: u64,
    avail_virtual: u64,
    avail_extended_virtual: u64,
}

#[link(name = "kernel32")]
extern "system" {
    fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
    fn GetTickCount64() -> u64;
    fn QueryUnbiasedInterruptTime(ticks: *mut u64) -> i32;
    fn SetThreadExecutionState(flags: u32) -> u32;
    fn CreateMutexW(attributes: *const u8, owner: i32, name: *const u16) -> *mut u8;
    fn GetLastError() -> u32;
    fn CloseHandle(handle: *mut u8) -> i32;
}

/// A bounded measurement can be CPU-bound without generating user input.
/// Keep only this worker active. Allow the display to sleep and respect
/// manual suspend. The marker prevents a restore on another thread.
pub(crate) struct Measuring(u32, std::marker::PhantomData<*mut ()>);
impl Measuring {
    pub(crate) fn begin() -> Self {
        const CONTINUOUS: u32 = 0x8000_0000;
        const SYSTEM_REQUIRED: u32 = 1;
        // SAFETY: this updates only the current thread. If the request fails,
        // the independent elapsed-time guard still rejects interrupted runs.
        let previous = unsafe { SetThreadExecutionState(CONTINUOUS | SYSTEM_REQUIRED) };
        Self(previous, std::marker::PhantomData)
    }
}
impl Drop for Measuring {
    fn drop(&mut self) {
        if self.0 != 0 {
            // SAFETY: same thread and flags returned by the successful call.
            unsafe { SetThreadExecutionState(self.0 | 0x8000_0000) };
        }
    }
}

/// Windows uptime includes suspend, unbiased interrupt time only counts
/// active time. Ignore small scheduling and timer-resolution differences.
pub(crate) fn suspended_ms() -> Result<u64, String> {
    let mut ticks = 0;
    // SAFETY: ticks is a writable 64-bit integer and both clocks are read-only.
    unsafe {
        if QueryUnbiasedInterruptTime(&mut ticks) == 0 {
            return Err("Cannot verify system uptime".into());
        }
        Ok(GetTickCount64().saturating_sub(ticks / 10_000))
    }
}

/// A named mutex reserves the engine across GUI and CLI instances in the
/// current Windows session, including restarts on the test port.
pub struct Turno(*mut u8);

impl Turno {
    pub fn acquisisci() -> Result<Self, String> {
        let name: Vec<_> = "Local\\Inferenza.Ollama.11434-11435\0"
            .encode_utf16()
            .collect();
        // SAFETY: name is a terminated UTF-16 string; attributes are optional.
        // A non-null handle is always closed by Drop.
        let (handle, error) = unsafe {
            let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            (h, GetLastError())
        };
        if handle.is_null() {
            return Err(format!(
                "Unable to reserve the engine. Windows error {error}."
            ));
        }
        let reservation = Self(handle);
        const ERROR_ALREADY_EXISTS: u32 = 183;
        if error == ERROR_ALREADY_EXISTS {
            return Err("Another instance is using the engine. Wait for it to finish.".into());
        }
        Ok(reservation)
    }
}

impl Drop for Turno {
    fn drop(&mut self) {
        // SAFETY: each Turno owns a single valid handle.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

pub struct Memoria {
    pub totale: u64,
    pub disponibile: u64,
}

pub fn memoria() -> Result<Memoria, String> {
    let mut status = MemoryStatusEx {
        length: std::mem::size_of::<MemoryStatusEx>() as u32,
        memory_load: 0,
        total_phys: 0,
        avail_phys: 0,
        total_page_file: 0,
        avail_page_file: 0,
        total_virtual: 0,
        avail_virtual: 0,
        avail_extended_virtual: 0,
    };
    // SAFETY: the struct matches MEMORYSTATUSEX layout and `length` is set.
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return Err("unable to read system memory".into());
    }
    Ok(Memoria {
        totale: status.total_phys,
        disponibile: status.avail_phys,
    })
}

/// Records the minimum available RAM until stopped.
pub struct MonitorRam {
    stop: Arc<AtomicBool>,
    minimum: Arc<AtomicU64>,
    thread: Option<JoinHandle<()>>,
}

impl MonitorRam {
    pub fn avvia() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let minimum = Arc::new(AtomicU64::new(u64::MAX));
        let (flag, min) = (stop.clone(), minimum.clone());
        let thread = thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                if let Ok(mem) = memoria() {
                    min.fetch_min(mem.disponibile, Ordering::Relaxed);
                }
                thread::sleep(Duration::from_millis(200));
            }
        });
        Self {
            stop,
            minimum,
            thread: Some(thread),
        }
    }

    pub fn minimo(&self) -> u64 {
        self.minimum.load(Ordering::Relaxed)
    }
}

impl Drop for MonitorRam {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusive_engine_reservation_and_release() {
        let first = Turno::acquisisci().unwrap();
        assert!(Turno::acquisisci().is_err());
        drop(first);
        assert!(Turno::acquisisci().is_ok());
    }
}
