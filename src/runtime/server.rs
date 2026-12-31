use super::*;
use control::Control;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::sync::atomic::{AtomicBool, Ordering};

fn copy_key(key: [u8; 16]) -> Result<()> {
    // The secret travels over stdin, never argv. Clip is a Windows component.
    let path = std::path::PathBuf::from(env::var_os("SystemRoot").ok_or("Missing Windows folder")?)
        .join("System32/clip.exe");
    let mut cmd = Command::new(path);
    cmd.creation_flags(0x0800_0000)
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .stdout(Stdio::null());
    let mut p = guard::spawn(&mut cmd)?;
    write!(p.stdin.take().unwrap(), "{:032x}", u128::from_be_bytes(key)).map_err(ioerr)?;
    let start = Instant::now();
    while start.elapsed().as_secs() < 3 {
        if let Some(result) = p.try_wait().map_err(ioerr)? {
            if result.success() {
                return Ok(());
            }
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    Err("Unable to copy the API key".into())
}
fn snapshot(t: &Task, options: &Options, c: &Settings, confirmed: bool) -> Value {
    let mut v = c.json();
    v["state"] = json!("loading");
    v["port"] = json!(t.port);
    v["model"] = json!(t.file.nome);
    v["alias"] = json!(t.alias);
    v["profile"] = json!(options.profile);
    v["confirmed"] = json!(confirmed);
    v["message"] = json!(if confirmed {
        "Using confirmed settings"
    } else {
        "Unconfirmed settings"
    });
    v
}

fn supervise(t: &Task, options: &Options, key: [u8; 16], control: &Control) -> Result<()> {
    control.publish(&json!({"state":"loading","port":t.port}))?;
    (t.report)(json!({"state":"loading","message":"Checking model and hardware"}));
    let identity = profile::identity(t, &options.profile)?;
    let (c, confirmed) = options.settings(&t.file, profile::read(&identity))?;
    let mut v = snapshot(t, options, &c, confirmed);
    (t.report)(v.clone());
    let test = options.action == "runtime-check";
    for attempt in 0..=1 {
        if t.stop.interrotto() {
            return Ok(());
        }
        let mut s = Session::start(t, &c, key, 0)?;
        v["state"] = json!("ready");
        v["pid"] = json!(s.child.id());
        let mut last_health = Instant::now();
        let mut failures = 0;
        let mut last_report = None;
        let start = Instant::now();
        loop {
            if t.stop.interrotto() {
                return Ok(());
            }
            s.check()?;
            if s.child.try_wait().map_err(ioerr)?.is_some() {
                break;
            }
            if last_health.elapsed().as_secs() >= 5 {
                last_health = Instant::now();
                if s.client.salute().is_err() {
                    failures += 1;
                } else {
                    failures = 0;
                }
                if failures >= 3 {
                    return Err("Health checks failed three times".into());
                }
            }
            if control.wants_key() {
                v["message"] = json!(match copy_key(key) {
                    Ok(()) => "Key copied to clipboard",
                    Err(_) => "Clipboard unavailable",
                });
            }
            if last_report.is_none_or(|instant: Instant| instant.elapsed().as_secs() >= 1) {
                let metrics = s.stats();
                if metrics["vulkan_error"] == true {
                    return Err("Vulkan execution error. Stopping.".into());
                }
                let unverified = c.layers > 0
                    && metrics["requests"].as_u64().unwrap_or(0) > 0
                    && !metrics["peak_gpu_compute_pct"]
                        .as_f64()
                        .is_some_and(|x| x > 0.);
                v["warning"] = json!(if unverified {
                    "GPU compute unverified. Possible CPU fallback."
                } else {
                    ""
                });
                v["fallback"] = json!(unverified);
                v.as_object_mut()
                    .unwrap()
                    .extend(metrics.as_object().unwrap().clone());
                control.publish(&v)?;
                (t.report)(v.clone());
                last_report = Some(Instant::now());
            }
            if test && start.elapsed().as_secs() >= 2 {
                // Test port only. Simulate a crash in our own job.
                if attempt == 0 {
                    s.child.kill().map_err(ioerr)?;
                    s.child.wait().map_err(ioerr)?;
                    break;
                }
                s.client.salute()?;
                let anon = Client::runtime(t.port, s.child.id(), None);
                let (health, _) = anon.probe_json("/health", None, 3)?;
                let (models, _) = anon.probe_json("/v1/models", None, 3)?;
                (t.report)(
                    json!({"state":"restart_verified","health":true,"anonymous_health_status":health,"anonymous_models_status":models,"missing_key_chat_rejected":anon.rejects_chat()}),
                );
                return Ok(());
            }
            thread::sleep(Duration::from_millis(150));
        }
        drop(s);
        if attempt > 0 {
            return Err("Second engine crash. Stopped.".into());
        }
        v = snapshot(t, options, &c, confirmed);
        v["state"] = json!("restarting");
        v["message"] = json!("Unexpected exit. One restart allowed.");
        control.publish(&v)?;
        (t.report)(v.clone());
        thread::sleep(Duration::from_secs(1));
        if profile::identity(t, &options.profile)? != identity {
            return Err("Model, backend or hardware changed".into());
        }
    }
    Ok(())
}

pub(super) fn serve(t: &Task, options: &Options, key: [u8; 16]) -> Result<()> {
    let control = Control::create()?;
    // Remote stop also interrupts a long file hash or model load.
    let done = AtomicBool::new(false);
    let stop = t.stop;
    thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Ordering::Acquire) {
                if control.stopping() {
                    stop.interrompi();
                    break;
                }
                thread::sleep(Duration::from_millis(120));
            }
        });
        struct Signal<'a>(&'a AtomicBool);
        impl Drop for Signal<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release)
            }
        }
        let _signal = Signal(&done);
        let result = supervise(t, options, key, &control);
        if stop.interrotto() {
            Ok(())
        } else {
            result
        }
    })
}
