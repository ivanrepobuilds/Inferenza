//! Windows process checks and private job ownership for local engines.
//! Snapshots only veto a launch. They never authorize stopping another process.

use std::io;
use std::ops::{Deref, DerefMut};
use std::os::windows::{
    io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
    process::{ChildExt, CommandExt},
};
use std::process::{Child, Command};
use std::ptr;
use std::sync::Arc;

#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    pid: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    name: [u16; 260],
}

// JOBOBJECT_EXTENDED_LIMIT_INFORMATION. Only LimitFlags is enabled.
#[repr(C)]
#[derive(Default)]
struct Limits {
    time_limits: [i64; 2],
    flags: u32,
    working_set: [usize; 2],
    max_processes: u32,
    affinity: usize,
    priority: u32,
    scheduling: u32,
    io_counters: [u64; 6],
    memory: [usize; 4],
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> RawHandle;
    fn Process32FirstW(snapshot: RawHandle, entry: *mut ProcessEntry) -> i32;
    fn Process32NextW(snapshot: RawHandle, entry: *mut ProcessEntry) -> i32;
    fn CreateJobObjectW(attributes: *const u8, name: *const u16) -> RawHandle;
    fn SetInformationJobObject(job: RawHandle, class: i32, data: *const Limits, size: u32) -> i32;
    fn AssignProcessToJobObject(job: RawHandle, process: RawHandle) -> i32;
    fn TerminateJobObject(job: RawHandle, code: u32) -> i32;
    fn ResumeThread(thread: RawHandle) -> u32;
}

fn conflict(exe: &str, benchmark: bool) -> bool {
    let exe = exe.to_ascii_lowercase();
    let name = exe.strip_suffix(".exe").unwrap_or(&exe);
    // The user's idle Ollama daemon is allowed. Check its /api/ps separately.
    matches!(
        name,
        "llama-server"
            | "llama-cli"
            | "llama-bench"
            | "llama-bench-matmult"
            | "llama-batched-bench"
            | "llama-completion"
            | "llama-perplexity"
            | "llama-embedding"
            | "llama-run"
            | "ollama_llama_server"
            | "ollama-llama-server"
            | "koboldcpp"
    ) || (benchmark && matches!(name, "cargo" | "rustc" | "clippy-driver" | "rust-lld"))
}

/// Check before loading and periodically during measurement. Only pass an
/// owned PID while holding the corresponding live process handle.
pub fn check_processes(owned: Option<u32>, benchmark: bool) -> Result<(), String> {
    const TH32CS_SNAPPROCESS: u32 = 2;
    const ERROR_NO_MORE_FILES: i32 = 18;
    // SAFETY: a process-only, read-only snapshot requires no target PID.
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if raw as isize == -1 || raw.is_null() {
        return Err(format!(
            "Process snapshot failed. {}",
            io::Error::last_os_error()
        ));
    }
    // SAFETY: a valid snapshot is closed once by OwnedHandle. ProcessEntry
    // contains only integers and its size is set before enumeration.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut entry: ProcessEntry = unsafe { std::mem::zeroed() };
    entry.size = size_of::<ProcessEntry>() as u32;
    // SAFETY: the snapshot and correctly sized output live throughout the loop.
    if unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) } == 0 {
        return Err(format!(
            "Cannot list processes. {}",
            io::Error::last_os_error()
        ));
    }
    loop {
        if Some(entry.pid) != owned {
            let end = entry
                .name
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.name.len());
            let exe = String::from_utf16_lossy(&entry.name[..end]);
            if conflict(&exe, benchmark) {
                return Err(format!(
                    "Another task is active ({exe}). Wait until it finishes."
                ));
            }
        }
        // SAFETY: same snapshot and output as Process32FirstW.
        if unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) } == 0 {
            let error = io::Error::last_os_error();
            return if error.raw_os_error() == Some(ERROR_NO_MORE_FILES) {
                Ok(())
            } else {
                Err(format!("Incomplete process snapshot. {error}"))
            };
        }
    }
}

fn private_job() -> Result<OwnedHandle, String> {
    const KILL_ON_JOB_CLOSE: u32 = 0x2000;
    const EXTENDED_LIMIT_INFORMATION: i32 = 9;
    // SAFETY: null attributes and name create a fresh, non-inheritable job.
    let raw = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
    if raw.is_null() {
        return Err(format!(
            "Cannot create engine job. {}",
            io::Error::last_os_error()
        ));
    }
    // SAFETY: the new handle is owned exclusively by this wrapper.
    let job = unsafe { OwnedHandle::from_raw_handle(raw) };
    let limits = Limits {
        flags: KILL_ON_JOB_CLOSE,
        ..Default::default()
    };
    // SAFETY: the information class matches the structure and byte count.
    let ok = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            EXTENDED_LIMIT_INFORMATION,
            &limits,
            size_of::<Limits>() as u32,
        )
    };
    if ok == 0 {
        return Err(format!(
            "Cannot secure engine job. {}",
            io::Error::last_os_error()
        ));
    }
    Ok(job)
}

pub struct Guarded {
    child: Child,
    job: Arc<OwnedHandle>,
}

impl Guarded {
    /// Share the private job with the RAM monitor, never a PID-based kill command.
    pub fn killer(&self) -> Arc<OwnedHandle> {
        Arc::clone(&self.job)
    }
}

impl Deref for Guarded {
    type Target = Child;

    fn deref(&self) -> &Child {
        &self.child
    }
}

impl DerefMut for Guarded {
    fn deref_mut(&mut self) -> &mut Child {
        &mut self.child
    }
}

pub fn terminate(job: &OwnedHandle) {
    // SAFETY: the handle stays open throughout the call. Only this job is affected.
    unsafe { TerminateJobObject(job.as_raw_handle(), 1) };
}

impl Drop for Guarded {
    fn drop(&mut self) {
        // Explicit termination also covers an outstanding monitor reference.
        terminate(&self.job);
        // Assignment itself may have failed while the child was suspended.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Spawn suspended so no model loads and no descendants start before job
/// assignment. The main thread handle comes directly from CreateProcessW.
pub fn spawn(cmd: &mut Command) -> Result<Guarded, String> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_SUSPENDED: u32 = 4;
    let job = Arc::new(private_job()?);
    let child = cmd
        .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
        .show_window(0)
        .spawn()
        .map_err(|e| format!("Cannot start child process. {e}"))?;
    let guarded = Guarded { child, job };
    // SAFETY: both handles are borrowed from live owners. On error Drop reaps the child.
    if unsafe {
        AssignProcessToJobObject(guarded.job.as_raw_handle(), guarded.child.as_raw_handle())
    } == 0
    {
        return Err(format!(
            "Cannot contain child process. {}",
            io::Error::last_os_error()
        ));
    }
    let main_thread = guarded.child.main_thread_handle();
    // SAFETY: this is the exact thread created suspended above, held by Child.
    match unsafe { ResumeThread(main_thread.as_raw_handle()) } {
        1 => Ok(guarded),
        u32::MAX => Err(format!(
            "Cannot resume child process. {}",
            io::Error::last_os_error()
        )),
        _ => Err("Unexpected suspension state for child process.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_x64_layouts() {
        assert_eq!(size_of::<ProcessEntry>(), 568);
        assert_eq!(size_of::<Limits>(), 144);
        assert_eq!(std::mem::offset_of!(Limits, flags), 16);
    }

    #[test]
    fn engines_always_conflict_builds_only_during_measurement() {
        for exe in [
            "LLAMA-SERVER.EXE",
            "llama-bench.exe",
            "ollama_llama_server.exe",
        ] {
            assert!(conflict(exe, false));
            assert!(conflict(exe, true));
        }
        for exe in ["cargo.exe", "RustC.exe"] {
            assert!(conflict(exe, true));
            assert!(!conflict(exe, false));
        }
        for exe in [
            "ollama.exe",
            "ollama app.exe",
            "my-llama-server.exe",
            "cargo-edit.exe",
        ] {
            assert!(!conflict(exe, true));
        }
    }

    #[test]
    fn suspended_child_runs_in_its_own_job() {
        // Only enumerate this test binary's test names. No shell or backend.
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.arg("--list").stdout(std::process::Stdio::null());
        let mut child = spawn(&mut cmd).unwrap();
        let started = std::time::Instant::now();
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                assert!(status.success());
                break;
            }
            assert!(started.elapsed().as_secs() < 15);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}
