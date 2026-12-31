//! Windows telemetry for one engine PID. Poll on a worker, about once per second.
//! Working set, private commit and shared GPU allocations overlap. Never add them.
//! Process faults include soft faults. System page-ins include memory-mapped files.

use serde_json::{json, Value};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::ptr;

#[repr(C)]
#[derive(Default)]
struct MemoryCounters {
    size: u32,
    faults: u32,
    peak_working_set: usize,
    working_set: usize,
    // PROCESS_MEMORY_COUNTERS_EX: paged/nonpaged pools and pagefile, current + peak.
    other: [usize; 6],
    private: usize,
}

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> RawHandle;
    fn WaitForSingleObject(handle: RawHandle, timeout: u32) -> u32;
    fn K32GetProcessMemoryInfo(handle: RawHandle, data: *mut MemoryCounters, size: u32) -> i32;
    fn GetProcessTimes(
        handle: RawHandle,
        start: *mut u64,
        end: *mut u64,
        kernel: *mut u64,
        user: *mut u64,
    ) -> i32;
    fn GetSystemTimes(idle: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
}

#[derive(Clone, Copy)]
struct Times {
    process: u64,
    host: u64,
}

impl Times {
    fn read(handle: RawHandle) -> Option<Self> {
        let (mut start, mut end, mut kernel, mut user) = (0, 0, 0, 0);
        let (mut idle, mut host_kernel, mut host_user) = (0, 0, 0);
        // SAFETY: the live handle is borrowed, each FILETIME has separate 8-byte storage.
        unsafe {
            if GetProcessTimes(handle, &mut start, &mut end, &mut kernel, &mut user) == 0
                || GetSystemTimes(&mut idle, &mut host_kernel, &mut host_user) == 0
            {
                return None;
            }
        }
        Some(Self {
            process: kernel + user,
            host: host_kernel + host_user, // Kernel already includes idle.
        })
    }

    fn percent(self, prev: Self) -> Option<f64> {
        let elapsed = self.host.checked_sub(prev.host)?;
        let used = self.process.checked_sub(prev.process)?;
        (elapsed > 0).then(|| (100.0 * used as f64 / elapsed as f64).min(100.0))
    }
}

// PDH_FMT_COUNTERVALUE with the union set to doubleValue on Windows x64.
#[repr(C)]
#[derive(Default)]
struct Formatted {
    status: u32,
    value: f64,
}

impl Formatted {
    fn valid(&self) -> Option<f64> {
        // PDH_CSTATUS_VALID_DATA and PDH_CSTATUS_NEW_DATA
        (self.status <= 1 && self.value.is_finite() && self.value >= 0.0).then_some(self.value)
    }
}

#[repr(C)]
struct Item {
    name: *const u16,
    data: Formatted,
}

fn matches_engine(name: &[u16], prefix: &[u16], compute: bool) -> bool {
    if !name.starts_with(prefix) {
        return false;
    }
    let Some(end) = name.iter().position(|&c| c == 0) else {
        return false;
    };
    !compute
        || String::from_utf16_lossy(&name[..end])
            .to_ascii_lowercase()
            .contains("_engtype_compute")
}

// The GNU toolchain ships no libpdh.a. Use the same raw DLL import mechanism
// as windows-sys, resolved by the project's dlltool adapter.
#[link(name = "pdh", kind = "raw-dylib")]
extern "system" {
    fn PdhOpenQueryW(source: *const u16, tag: usize, query: *mut usize) -> u32;
    fn PdhCloseQuery(query: usize) -> u32;
    fn PdhAddEnglishCounterW(
        query: usize,
        path: *const u16,
        tag: usize,
        counter: *mut usize,
    ) -> u32;
    fn PdhCollectQueryData(query: usize) -> u32;
    fn PdhGetFormattedCounterArrayW(
        counter: usize,
        format: u32,
        bytes: *mut u32,
        count: *mut u32,
        items: *mut Item,
    ) -> u32;
    fn PdhGetFormattedCounterValue(
        counter: usize,
        format: u32,
        kind: *mut u32,
        data: *mut Formatted,
    ) -> u32;
}

const DOUBLE: u32 = 0x200;
const NO_SCALE: u32 = 0x1000;
const MORE_DATA: u32 = 0x8000_07d2;

#[derive(Default)]
struct Pdh {
    query: usize,
    engines: usize,
    shared: usize,
    pages: usize,
    scratch: Vec<u64>,
}

impl Drop for Pdh {
    fn drop(&mut self) {
        if self.query != 0 {
            // SAFETY: this object owns the query and all its counters.
            unsafe { PdhCloseQuery(self.query) };
        }
    }
}

impl Pdh {
    fn open() -> Self {
        let mut query = 0;
        // SAFETY: null selects real-time counters, query points to writable storage.
        if unsafe { PdhOpenQueryW(ptr::null(), 0, &mut query) } != 0 {
            return Self::default();
        }
        let add = |path: &str| {
            let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
            let mut handle = 0;
            // SAFETY: valid query, terminated UTF-16 path and writable counter handle.
            if unsafe { PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut handle) } == 0 {
                handle
            } else {
                0
            }
        };
        Self {
            query,
            engines: add(r"\GPU Engine(*)\Utilization Percentage"),
            shared: add(r"\GPU Process Memory(*)\Shared Usage"),
            pages: add(r"\Memory\Pages Input/sec"),
            scratch: Vec::new(),
        }
    }

    fn pages_in(&self) -> Option<f64> {
        if self.pages == 0 {
            return None;
        }
        let mut value = Formatted::default();
        // SAFETY: the live query owns this counter. The counter type output is optional.
        let status = unsafe {
            PdhGetFormattedCounterValue(self.pages, DOUBLE | NO_SCALE, ptr::null_mut(), &mut value)
        };
        (status == 0).then(|| value.valid()).flatten()
    }

    fn gpu(&mut self, prefix: &[u16], compute: bool) -> Option<f64> {
        let (counter, format) = if compute {
            (self.engines, DOUBLE)
        } else {
            (self.shared, DOUBLE | NO_SCALE)
        };
        if counter == 0 {
            return None;
        }
        let (mut bytes, mut count) = (0, 0);
        // SAFETY: sizing call with zero input length and null buffer.
        let status = unsafe {
            PdhGetFormattedCounterArrayW(counter, format, &mut bytes, &mut count, ptr::null_mut())
        };
        if status != MORE_DATA || bytes == 0 || bytes > 8 * 1024 * 1024 {
            return None;
        }
        let capacity = bytes;
        self.scratch.resize((bytes as usize).div_ceil(8), 0);
        let buffer = self.scratch.as_mut_ptr().cast::<Item>();
        // SAFETY: aligned, initialized storage of at least the requested size.
        let status = unsafe {
            PdhGetFormattedCounterArrayW(counter, format, &mut bytes, &mut count, buffer)
        };
        if status != 0 || bytes > capacity || count as usize > bytes as usize / size_of::<Item>() {
            return None;
        }
        // SAFETY: PDH returned count complete items followed by inline UTF-16 names.
        // Bound name reads to the returned bytes, even on missing terminators.
        let items = unsafe { std::slice::from_raw_parts(buffer, count as usize) };
        let names_start = std::mem::size_of_val(items);
        items
            .iter()
            .filter_map(|item| {
                let offset = (item.name as usize).checked_sub(buffer as usize)?;
                if offset < names_start || !offset.is_multiple_of(2) {
                    return None;
                }
                let remaining = (bytes as usize).checked_sub(offset)?;
                // SAFETY: the name is aligned and inside the trailing string pool.
                let name = unsafe {
                    std::slice::from_raw_parts(buffer.cast::<u16>().add(offset / 2), remaining / 2)
                };
                if !matches_engine(name, prefix, compute) {
                    return None;
                }
                item.data.valid()
            })
            .reduce(|a, b| if compute { a.max(b) } else { a + b })
    }
}

/// A process handle pins the identity for the sampler's entire lifetime.
pub struct Sampler {
    process: Option<OwnedHandle>,
    prefix: Vec<u16>,
    previous: Option<Times>,
    pdh: Pdh,
}

impl Sampler {
    pub fn new(pid: u32) -> Self {
        const QUERY_LIMITED_AND_SYNCHRONIZE: u32 = 0x0010_1000;
        // SAFETY: no inherited handles or write permissions. Ownership transfers once.
        let handle = unsafe { OpenProcess(QUERY_LIMITED_AND_SYNCHRONIZE, 0, pid) };
        let process = (!handle.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(handle) });
        Self {
            process,
            prefix: format!("pid_{pid}_").encode_utf16().collect(),
            previous: None,
            pdh: Pdh::open(),
        }
    }

    /// Rates need two samples. Missing counters are null. GPU Compute is the
    /// busiest matching engine for this PID. Shared bytes span all adapters.
    pub fn sample(&mut self) -> Value {
        let mut ram = None;
        let mut cpu = None;
        let mut gpu = None;
        let mut shared = None;
        // SAFETY: only collect from a live query.
        let ready = self.pdh.query != 0 && unsafe { PdhCollectQueryData(self.pdh.query) } == 0;
        if let Some(process) = &self.process {
            let handle = process.as_raw_handle();
            // SAFETY: zero-timeout check on the owned handle. WAIT_TIMEOUT means running.
            if unsafe { WaitForSingleObject(handle, 0) } == 258 {
                let size = size_of::<MemoryCounters>() as u32;
                let mut data = MemoryCounters {
                    size,
                    ..Default::default()
                };
                // SAFETY: matching layout and size, process handle is borrowed.
                if unsafe { K32GetProcessMemoryInfo(handle, &mut data, size) } != 0 {
                    ram = Some(data);
                }
                let now = Times::read(handle);
                cpu = now.zip(self.previous).and_then(|(a, b)| a.percent(b));
                self.previous = now;
                if ready {
                    gpu = self.pdh.gpu(&self.prefix, true);
                    shared = self.pdh.gpu(&self.prefix, false).map(|bytes| bytes as u64);
                }
            }
        }
        json!({
            "cpu_pct": cpu,
            "working_set_bytes": ram.as_ref().map(|m| m.working_set),
            "private_bytes": ram.as_ref().map(|m| m.private),
            "page_faults": ram.as_ref().map(|m| m.faults),
            "gpu_compute_pct": gpu,
            "gpu_shared_bytes": shared,
            "pages_in_per_sec": ready.then(|| self.pdh.pages_in()).flatten(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_by_exact_pid_and_compute_engine() {
        let wide = |s: &str| s.encode_utf16().collect::<Vec<_>>();
        let pid = wide("pid_42_");
        let compute = wide("pid_42_luid_0_phys_0_eng_1_engtype_Compute_0\0");
        let copy = wide("pid_42_luid_0_phys_0_eng_1_engtype_Copy\0");
        assert!(matches_engine(&compute, &pid, true));
        assert!(!matches_engine(&compute, &wide("pid_4_"), true));
        assert!(!matches_engine(&copy, &pid, true));
        assert!(!matches_engine(&wide("pid_42_luid_0"), &pid, false));
        assert!(matches_engine(&wide("pid_42_luid_0_phys_0\0"), &pid, false));
    }

    #[test]
    fn counter_layouts_match_win64() {
        assert_eq!(size_of::<MemoryCounters>(), 80);
        assert_eq!(size_of::<Formatted>(), 16);
        assert_eq!(size_of::<Item>(), 24);
    }

    #[test]
    fn cpu_fraction_requires_advancing_host_time() {
        let a = Times {
            host: 100,
            process: 7,
        };
        let b = Times {
            host: 500,
            process: 107,
        };
        assert_eq!(b.percent(a), Some(25.0));
        assert_eq!(a.percent(a), None);
        assert_eq!(a.percent(b), None);
    }

    #[test]
    fn missing_and_invalid_counters_are_distinct_from_zero() {
        assert_eq!(Formatted::default().valid(), Some(0.0));
        assert_eq!(
            Formatted {
                status: 1,
                value: f64::NAN
            }
            .valid(),
            None
        );
        assert_eq!(
            Formatted {
                status: 2,
                value: 0.0
            }
            .valid(),
            None
        );
        assert_eq!(Pdh::default().gpu(&[], true), None);
    }
}
