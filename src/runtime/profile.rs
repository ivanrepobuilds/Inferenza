use super::*;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const PROFILES: &[(&str, &str)] = &[
    ("chat", "Local Chat"),
    ("agent", "AI Agent"),
    ("hermes", "Hermes Agent"),
    ("coding", "Coding Assistant"),
    ("long", "Long Context"),
    ("low", "Low Memory"),
    ("custom", "Custom API"),
];

fn hash(path: &Path, stop: &Stop) -> Result<String> {
    let mut f = fs::File::open(path).map_err(ioerr)?;
    let mut buf = vec![0; 1024 * 1024];
    let mut hash = Sha256::new();
    loop {
        if stop.interrotto() {
            return Err("Stopped".into());
        }
        let n = f.read(&mut buf).map_err(ioerr)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn capture(mut pipe: impl Read) -> std::io::Result<String> {
    let mut bytes = Vec::new();
    pipe.by_ref().take(16384).read_to_end(&mut bytes)?;
    std::io::copy(&mut pipe, &mut std::io::sink())?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn device(line: &str) -> Option<&str> {
    let line = line.trim();
    line.split_once(": ")?
        .0
        .strip_prefix("Vulkan")?
        .parse::<u8>()
        .ok()?;
    Some(
        line.rsplit_once(" (")
            .filter(|(_, suffix)| suffix.contains("MiB"))
            .map_or(line, |(name, _)| name),
    )
}

fn describe(exe: &Path, flag: &str, stop: &Stop) -> Result<String> {
    let mut cmd = llama::comando(exe, flag == "--list-devices")?;
    cmd.arg(flag).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = guard::spawn(&mut cmd)?;
    // Drain both streams concurrently so verbose driver discovery cannot
    // block the child on a full pipe before it exits.
    let out = child.stdout.take().unwrap();
    let err = child.stderr.take().unwrap();
    let readers = [
        thread::spawn(move || capture(out)),
        thread::spawn(move || capture(err)),
    ];
    let start = Instant::now();
    loop {
        if stop.interrotto() {
            return Err("Stopped".into());
        }
        if start.elapsed().as_secs() > 15 {
            return Err("Engine discovery timed out".into());
        }
        if let Some(status) = child.try_wait().map_err(ioerr)? {
            if !status.success() {
                return Err("Engine discovery failed".into());
            }
            break;
        }
        thread::sleep(Duration::from_millis(80));
    }
    let mut output = String::new();
    drop(child);
    for reader in readers {
        output.push_str(
            &reader
                .join()
                .map_err(|_| "Engine discovery reader failed")?
                .map_err(ioerr)?,
        );
        output.push('\n');
    }
    if flag == "--version" {
        return output
            .lines()
            .find(|l| l.starts_with("version:"))
            .map(str::to_owned)
            .ok_or("Missing backend version".into());
    }
    Ok(output
        .lines()
        .filter_map(device)
        .collect::<Vec<_>>()
        .join(", "))
}

pub(super) fn identity(t: &Task, profile: &str) -> Result<Value> {
    let exe = config::llama_server()?;
    let version = describe(&exe, "--version", t.stop)?;
    let devices = describe(&exe, "--list-devices", t.stop).unwrap_or_default();
    let mut components = json!({});
    let mut names = [
        "llama-server.exe",
        "libllama.dll",
        "libllama-common.dll",
        "libllama-server-impl.dll",
        "ggml-base.dll",
        "ggml.dll",
        "vulkan/ggml-vulkan.dll",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect::<Vec<_>>();
    for entry in fs::read_dir(exe.parent().ok_or("Missing backend folder")?).map_err(ioerr)? {
        let name = entry
            .map_err(ioerr)?
            .file_name()
            .to_string_lossy()
            .to_lowercase();
        if name.starts_with("ggml-cpu") && name.ends_with(".dll") {
            names.push(name)
        }
    }
    for name in names {
        let path = exe.with_file_name(&name);
        if path.is_file() {
            components[name] = json!(hash(&path, t.stop)?);
        }
    }
    let digest = hash(&t.file.percorso, t.stop)?;
    if let Some(name) = t
        .file
        .percorso
        .file_name()
        .and_then(|v| v.to_str())
        .and_then(|s| s.strip_prefix("sha256-"))
    {
        if !name.eq_ignore_ascii_case(&digest) {
            return Err("Ollama GGUF digest mismatch".into());
        }
    }
    let cpu = env::var("PROCESSOR_IDENTIFIER").unwrap_or_default();
    Ok(
        json!({"schema":1,"id":profile,"model":t.file.nome,"sha256":digest,"bytes":t.file.peso,
        "backend":version,"components":components,"hardware":{"cpu":cpu,"threads":thread::available_parallelism().map(usize::from).unwrap_or(1),
        "ram_bytes":sistema::memoria()?.totale,"vulkan":devices,"layer":llama::layer_enabled()}}),
    )
}
fn location(id: &Value) -> Result<PathBuf> {
    let root = env::var_os("LOCALAPPDATA").ok_or("Missing LOCALAPPDATA")?;
    Ok(PathBuf::from(root).join("Inferenza/profiles").join(format!(
        "{}-{}.json",
        id["id"].as_str().ok_or("Missing profile")?,
        id["sha256"].as_str().ok_or("Missing SHA-256")?
    )))
}
fn valid(saved: &Value, id: &Value) -> bool {
    saved["identity"] == *id
        && saved["confirmed"] == true
        && saved["gain_pct"].as_f64().is_some_and(|x| x > 3.)
        && saved["unix_s"].as_u64().is_some_and(|n| n > 0)
        && benchmark::evidence(saved).is_some()
}
pub(super) fn read(id: &Value) -> Option<Settings> {
    let path = location(id).ok()?;
    if fs::metadata(&path).ok()?.len() > 1024 * 1024 {
        return None;
    }
    let saved: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    if !valid(&saved, id) {
        return None;
    }
    Settings::parse(&saved["config"]).ok()
}
pub(super) fn save(id: &Value, mut summary: Value) -> Result<bool> {
    summary["identity"] = id.clone();
    if !valid(&summary, id) {
        return Ok(false);
    }
    let path = location(id)?;
    fs::create_dir_all(path.parent().unwrap()).map_err(ioerr)?;
    let tmp = path.with_extension(format!("{:032x}.tmp", u128::from_be_bytes(new_key()?)));
    let mut file = fs::File::create_new(&tmp).map_err(ioerr)?;
    let result = writeln!(file, "{summary}").and_then(|_| file.sync_all());
    drop(file);
    if let Err(e) = result.and_then(|_| fs::rename(&tmp, path)) {
        let _ = fs::remove_file(tmp);
        return Err(ioerr(e));
    }
    Ok(true)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn example(id: &Value) -> Value {
        let b = Settings::reference();
        let a = Settings {
            device: "cpu".into(),
            layers: 0,
            ..b.clone()
        };
        let row = |cfg: &Settings, speed: f64| {
            json!({
                "config":cfg.json(),"valid":true,"quality":vec![true;8],
                "prompt_tps":speed,"generation_tps":speed,"estimated_s":640./speed,
                "resident":{"timings":{"predicted_n":48,"prompt_n":64,"cache_n":0,
                    "prompt_per_second":speed,"predicted_per_second":speed}},
                "stats":{"server_context":cfg.context,"min_free_bytes":u64::MAX,
                    "vulkan_error":false,"truncated":false,"actual_k":cfg.k,"actual_v":cfg.v,
                    "flash_enabled":true,"offloaded":cfg.layers,"peak_gpu_compute_pct":25.}
            })
        };
        json!({"unix_s":1,"identity":id,"confirmed":true,"baseline":a.json(),"config":b.json(),
            "before_s":64.,"after_s":32.,"gain_pct":50.,"quality":[8,8],"min_free_bytes":u64::MAX,
            "abba":[row(&a,10.),row(&b,20.),row(&b,20.),row(&a,10.)]})
    }

    #[test]
    fn discovery_bounds_text_and_preserves_device_names() {
        let bytes = vec![b'a'; 65536];
        let mut reader = &bytes[..];
        assert_eq!(capture(&mut reader).unwrap().len(), 16384);
        assert!(reader.is_empty());
        assert_eq!(
            device("  Vulkan0: Radeon (TM) Vega 8 (1 MiB, 0 MiB free)"),
            Some("Vulkan0: Radeon (TM) Vega 8")
        );
        assert_eq!(device("Vulkan0: Radeon (TM)"), Some("Vulkan0: Radeon (TM)"));
        assert_eq!(device("Vulkan warning: ignored"), None);
    }

    #[test]
    fn replays_all_four_trials_before_trusting_summary() {
        let id = json!({"sha256":"old","backend":"1","hardware":"A"});
        let saved = example(&id);
        assert!(valid(
            &serde_json::from_str(&saved.to_string()).unwrap(),
            &id
        ));
        for (path, bad) in [
            ("/config/threads", json!(6)),
            ("/abba/2/config/batch", json!(256)),
            ("/abba/1/quality/1", json!(false)),
            ("/abba/0/quality/0", Value::Null),
            ("/abba/3/stats/server_context", json!(4096)),
            ("/abba/2/stats/offloaded", json!(0)),
            ("/abba/0/stats/min_free_bytes", json!(1)),
            ("/gain_pct", json!(54.)),
            ("/abba/1/resident/timings/predicted_per_second", json!(10.)),
            ("/abba/0/resident/timings/cache_n", json!(1)),
            ("/abba/1", json!({"valid":true})),
        ] {
            let mut changed = saved.clone();
            *changed.pointer_mut(path).unwrap() = bad;
            assert!(!valid(&changed, &id), "{path}");
        }
    }

    #[test]
    fn stale_profiles_and_missing_evidence_are_rejected() {
        let id = json!({"sha256":"old","backend":"1","hardware":"A"});
        let mut profile = example(&id);
        assert!(valid(&profile, &id));
        for key in ["sha256", "hardware", "backend"] {
            let mut new = id.clone();
            new[key] = json!("changed");
            assert!(!valid(&profile, &new));
        }
        profile["confirmed"] = json!(false);
        assert!(!valid(&profile, &id));
        profile["confirmed"] = json!(true);
        profile["abba"][2]["valid"] = json!(false);
        assert!(!valid(&profile, &id));
    }
}
