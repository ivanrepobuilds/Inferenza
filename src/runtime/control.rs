//! Per-user discovery, per-Windows-session commands. The status file never
//! identifies a process to kill. Only the supervisor can stop its child.
use serde_json::{json, Map, Value};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
    },
    path::{Component, Path, PathBuf, Prefix},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

const FILE: &str = "runtime-v1.json";
const MAX_BYTES: u64 = 256 * 1024;
const WAIT_TIMEOUT: u32 = 258;
const WAIT_OBJECT_0: u32 = 0;

#[link(name = "kernel32")]
extern "system" {
    fn ProcessIdToSessionId(pid: u32, session: *mut u32) -> i32;
    fn CreateEventW(attr: *const u8, manual: i32, initial: i32, name: *const u16) -> RawHandle;
    fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> RawHandle;
    fn WaitForSingleObject(handle: RawHandle, millis: u32) -> u32;
    fn SetEvent(handle: RawHandle) -> i32;
}

fn location() -> Result<(PathBuf, String), String> {
    let root = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && matches!(p.components().next(),
            Some(Component::Prefix(d)) if matches!(d.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))))
        .ok_or("LOCALAPPDATA must be an absolute local path.")?;
    let mut session = 0;
    // SAFETY: session points to a writable DWORD for the duration of this call.
    if unsafe { ProcessIdToSessionId(std::process::id(), &mut session) } == 0 {
        return Err("Cannot identify the Windows session.".into());
    }
    Ok((root.join("Inferenza"), session.to_string()))
}

#[derive(Clone, Copy)]
enum Action {
    Stop,
    CopyKey,
}

struct Event(OwnedHandle);

impl Event {
    fn name(id: &str, action: Action) -> Vec<u16> {
        let suffix = match action {
            Action::Stop => "stop",
            Action::CopyKey => "copy-key",
        };
        format!("Local\\Inferenza.Runtime.1.{id}.{suffix}\0")
            .encode_utf16()
            .collect()
    }

    fn create(id: &str, action: Action) -> Result<Self, String> {
        const ERROR_ALREADY_EXISTS: i32 = 183;
        let name = Self::name(id, action);
        let manual = i32::from(matches!(action, Action::Stop));
        // SAFETY: the UTF-16 name is terminated. Null attributes make this
        // handle non-inheritable and use the caller's default security DACL.
        let raw = unsafe { CreateEventW(std::ptr::null(), manual, 0, name.as_ptr()) };
        let err = io::Error::last_os_error();
        if raw.is_null() {
            return Err(format!("Cannot create runtime event. {err}"));
        }
        // SAFETY: CreateEventW returned a non-null owned handle.
        let event = Self(unsafe { OwnedHandle::from_raw_handle(raw) });
        if err.raw_os_error() == Some(ERROR_ALREADY_EXISTS) {
            return Err("Runtime event name already in use.".into());
        }
        Ok(event)
    }

    fn open(id: &str, action: Action) -> Result<Option<Self>, String> {
        const SYNCHRONIZE: u32 = 0x0010_0000;
        const EVENT_MODIFY_STATE: u32 = 2;
        let name = Self::name(id, action);
        // SAFETY: name is a live, NUL-terminated UTF-16 string.
        let raw = unsafe { OpenEventW(SYNCHRONIZE | EVENT_MODIFY_STATE, 0, name.as_ptr()) };
        if raw.is_null() {
            let err = io::Error::last_os_error();
            return if err.kind() == io::ErrorKind::NotFound {
                Ok(None)
            } else {
                Err(format!("Cannot open runtime event. {err}"))
            };
        }
        // SAFETY: OpenEventW returned a non-null owned handle.
        Ok(Some(Self(unsafe { OwnedHandle::from_raw_handle(raw) })))
    }

    fn poll(&self) -> u32 {
        // SAFETY: the borrowed event handle remains valid throughout the call.
        unsafe { WaitForSingleObject(self.0.as_raw_handle(), 0) }
    }

    fn signal(&self) -> Result<(), String> {
        // SAFETY: the borrowed event handle has EVENT_MODIFY_STATE access.
        if unsafe { SetEvent(self.0.as_raw_handle()) } == 0 {
            return Err("Could not signal the runtime supervisor.".into());
        }
        Ok(())
    }
}

// Keep the on-disk schema small and closed. Apply the same rules to reads,
// so an edited file cannot cause arbitrary text to be printed by status.
fn public(status: &Value) -> Result<Value, String> {
    let state = match status["state"].as_str() {
        Some(s @ ("loading" | "ready" | "restarting" | "stopping")) => s,
        _ => return Err("Invalid runtime state.".into()),
    };
    let mut out = json!({"state": state});
    for (field, limit) in [("pid", u32::MAX as u64), ("port", u16::MAX as u64)] {
        if let Some(n) = status[field].as_u64().filter(|n| (1..=limit).contains(n)) {
            out[field] = json!(n);
        }
    }
    if let Some(fallback) = status["fallback"].as_bool() {
        out["fallback"] = json!(fallback);
    }
    Ok(out)
}

fn read(dir: &Path) -> Result<Map<String, Value>, String> {
    let file = match File::open(dir.join(FILE)) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(format!("Cannot read runtime status. {e}")),
    };
    let mut bytes = vec![];
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("Runtime status is too large.".into());
    }
    let doc: Value = serde_json::from_slice(&bytes).map_err(|_| "Invalid runtime status.")?;
    let mut records = Map::new();
    for (session, item) in doc["sessions"]
        .as_object()
        .ok_or("Invalid runtime status.")?
    {
        let id = item["id"]
            .as_str()
            .filter(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or("Invalid runtime instance ID.")?;
        let key = session.parse::<u32>().map_err(|_| "Invalid session ID.")?;
        let mut status = public(item)?;
        status["id"] = json!(id);
        records.insert(key.to_string(), status);
    }
    Ok(records)
}

// LOCALAPPDATA can be shared by multiple desktop sessions of one account.
// Serialize their read/modify/rename operations. Windows deletes this short-
// lived lock even when a writer exits abruptly.
fn writer(dir: &Path) -> Result<File, String> {
    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    let start = Instant::now();
    loop {
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
            .open(dir.join("runtime-v1.lock"))
        {
            Ok(file) => return Ok(file),
            Err(e)
                if start.elapsed() < Duration::from_millis(500)
                    && matches!(e.raw_os_error(), Some(5 | 32 | 80 | 183)) =>
            {
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) => return Err(format!("Cannot reserve runtime status. {e}")),
        }
    }
}

pub(super) struct Control {
    dir: PathBuf,
    session: String,
    id: String,
    stop: Event,
    copy_key: Event,
    last: Mutex<Value>,
}

impl Control {
    pub fn create() -> Result<Self, String> {
        let (dir, session) = location()?;
        Self::start(dir, session)
    }

    fn start(dir: PathBuf, session: String) -> Result<Self, String> {
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        // Independent random instance ID. This is never the API credential.
        let id = format!("{:032x}", u128::from_be_bytes(crate::llama::new_key()?));
        let control = Self {
            stop: Event::create(&id, Action::Stop)?,
            copy_key: Event::create(&id, Action::CopyKey)?,
            last: Mutex::new(Value::Null),
            id,
            session,
            dir,
        };
        control.publish(&json!({"state":"loading"}))?;
        Ok(control)
    }

    pub fn publish(&self, status: &Value) -> Result<(), String> {
        let mut item = public(status)?;
        item["id"] = json!(self.id);
        // Most health samples only change volatile counters. Avoid touching
        // the disk until the published state actually changes.
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        if *last != item {
            self.update(Some(item.clone()))?;
            *last = item;
        }
        Ok(())
    }

    fn update(&self, item: Option<Value>) -> Result<(), String> {
        let _lock = writer(&self.dir)?;
        let mut records = read(&self.dir)?;
        let current = records.get(&self.session);
        if let Some(record) = item {
            if let Some(previous) = current.and_then(|r| r["id"].as_str()) {
                if previous != self.id && Event::open(previous, Action::Stop)?.is_some() {
                    return Err("A runtime is already active in this Windows session.".into());
                }
            }
            records.insert(self.session.clone(), record);
        } else if current.is_some_and(|s| s["id"] == self.id) {
            records.remove(&self.session);
        } else {
            return Ok(());
        }
        let path = self.dir.join(FILE);
        if records.is_empty() {
            return fs::remove_file(path).map_err(|e| e.to_string());
        }
        let bytes = json!({"sessions":records}).to_string();
        if bytes.len() as u64 > MAX_BYTES {
            return Err("Runtime status is too large.".into());
        }
        let tmp = self.dir.join(format!("runtime-v1-{}.tmp", self.id));
        let mut file = File::create_new(&tmp).map_err(|e| e.to_string())?;
        let written = file.write_all(bytes.as_bytes());
        drop(file);
        if let Err(e) = written.and_then(|_| fs::rename(&tmp, path)) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("Cannot publish runtime status. {e}"));
        }
        Ok(())
    }

    pub fn stopping(&self) -> bool {
        self.stop.poll() != WAIT_TIMEOUT
    }

    pub fn wants_key(&self) -> bool {
        !self.stopping() && self.copy_key.poll() == WAIT_OBJECT_0
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        let _ = self.stop.signal();
        let _ = self.update(None);
    }
}

pub(super) fn remote(action: &str) -> Result<Value, String> {
    let (dir, session) = location()?;
    request(&dir, &session, action)
}

fn request(dir: &Path, session: &str, action: &str) -> Result<Value, String> {
    if !matches!(action, "status" | "stop" | "copy-key") {
        return Err("Invalid runtime command.".into());
    }
    let stopped = || {
        if action == "copy-key" {
            Err("No active server in this session.".to_string())
        } else {
            Ok(json!({"state":"stopped"}))
        }
    };
    let records = read(dir)?;
    let Some(record) = records.get(session) else {
        return stopped();
    };
    let id = record["id"]
        .as_str()
        .ok_or("Missing runtime instance ID.")?;
    let Some(stop) = Event::open(id, Action::Stop)? else {
        return stopped();
    };
    let mut status = public(record)?;
    if stop.poll() != WAIT_TIMEOUT {
        status["state"] = json!("stopping");
    }
    match action {
        "status" => Ok(status),
        "copy-key" => {
            if status["state"] != "ready" {
                return Err("The server is not ready.".into());
            }
            Event::open(id, Action::CopyKey)?
                .ok_or("Server session ended.")?
                .signal()?;
            Ok(json!({"state":"copy_requested"}))
        }
        _ => {
            stop.signal()?;
            // Do not keep the supervisor's event alive while checking for
            // its disappearance. Never follow a replacement instance ID.
            drop(stop);
            let start = Instant::now();
            while Event::open(id, Action::Stop)?.is_some() {
                if start.elapsed() >= Duration::from_secs(10) {
                    return Err("Stop requested. Timed out waiting for shutdown.".into());
                }
                thread::sleep(Duration::from_millis(50));
            }
            stopped()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox() -> PathBuf {
        let nonce = u128::from_be_bytes(crate::llama::new_key().unwrap());
        std::env::temp_dir().join(format!("inferenza-control-{nonce:x}"))
    }

    #[test]
    fn discovery_hides_credentials_and_isolates_sessions() {
        let dir = sandbox();
        let first = Control::start(dir.clone(), "1".into()).unwrap();
        let second = Control::start(dir.clone(), "2".into()).unwrap();
        assert!(Control::start(dir.clone(), "1".into()).is_err());
        assert!(request(&dir, "1", "copy-key").is_err());
        let port = crate::config::test_port();
        first
            .publish(&json!({
                "state":"ready", "port":port, "pid":17, "fallback":false,
                "id":"ignored", "key":"sensitive", "model":"private", "error":"secret"
            }))
            .unwrap();
        let file = fs::read_to_string(dir.join(FILE)).unwrap();
        for forbidden in ["ignored", "sensitive", "private", "secret"] {
            assert!(!file.contains(forbidden));
        }
        assert_eq!(
            request(&dir, "1", "status").unwrap(),
            json!({"state":"ready", "port":port, "pid":17, "fallback":false})
        );
        request(&dir, "1", "copy-key").unwrap();
        assert!(first.wants_key());
        assert!(!first.wants_key());
        assert!(!second.wants_key());
        let owner = thread::spawn(move || {
            let start = Instant::now();
            while !first.stopping() {
                assert!(start.elapsed() < Duration::from_secs(5));
                thread::sleep(Duration::from_millis(10));
            }
        });
        assert_eq!(request(&dir, "1", "stop").unwrap()["state"], "stopped");
        owner.join().unwrap();
        assert!(!second.stopping());
        assert_eq!(request(&dir, "2", "status").unwrap()["state"], "loading");
        drop(second);
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn stale_record_never_controls_replacement_or_deletes_its_record() {
        let dir = sandbox();
        let path = dir.join(FILE);
        let old = Control::start(dir.clone(), "7".into()).unwrap();
        let stale = fs::read(&path).unwrap();
        drop(old);
        fs::write(&path, &stale).unwrap();
        assert_eq!(request(&dir, "7", "status").unwrap()["state"], "stopped");
        let replacement = Control::start(dir.clone(), "7".into()).unwrap();
        fs::write(&path, &stale).unwrap();
        request(&dir, "7", "stop").unwrap();
        assert!(!replacement.stopping());
        drop(replacement);
        assert_eq!(fs::read(&path).unwrap(), stale);
        fs::write(&path, b"[]").unwrap();
        assert!(request(&dir, "7", "status").is_err());
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
