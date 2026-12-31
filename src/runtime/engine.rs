use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) struct Session {
    pub child: guard::Guarded,
    pub client: Client,
    pub key: [u8; 16],
    pub alias: String,
    pub load: f64,
    stats: Arc<Mutex<Value>>,
    done: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Drop for Session {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
fn number(s: &str) -> Option<f64> {
    s.split_whitespace().next()?.parse().ok()
}
fn observe(s: &str, v: &mut Value) {
    if s.contains("launch_slot_")
        || s.contains("new prompt, n_ctx")
        || s.contains("prompt processing progress")
    {
        v["started"] = json!(v["started"].as_u64().unwrap_or(0) + 1);
    }
    if s.contains("vkQueueSubmit") || s.contains("VK_ERROR_") {
        v["vulkan_error"] = json!(true);
    }
    if let Some(p) = s.split_once("offloaded ").map(|p| p.1) {
        if let Some((n, total)) = p.split_once('/') {
            v["offloaded"] = json!(n.parse::<u32>().ok());
            v["total_layers"] = json!(total
                .split_whitespace()
                .next()
                .and_then(|x| x.parse::<u32>().ok()));
        }
    }
    if s.contains("truncated = 1") || s.contains("truncating input") {
        v["truncated"] = json!(true);
    }
    if s.contains("prompt eval time") || s.contains("eval time") || s.contains("total time") {
        let field = if s.contains("prompt eval time") {
            "prompt"
        } else if s.contains("eval time") {
            "generation"
        } else {
            "total"
        };
        if let Some((_, tail)) = s.split_once('=') {
            v[format!("{field}_ms")] = json!(number(tail));
            if let Some((_, n)) = tail.split_once("ms /") {
                v[format!("{field}_n")] = json!(number(n));
            }
            if let Some((_, rate)) = tail.split_once(", ") {
                v[format!("{field}_tps")] = json!(number(rate));
            }
            if field == "total" {
                v["requests"] = json!(v["requests"].as_u64().unwrap_or(0) + 1);
            }
        }
    }
    for (marker, field) in [
        ("llama_kv_cache: size =", "kv_mib"),
        ("llama_memory_recurrent: size =", "recurrent_mib"),
        ("CPU KV buffer size =", "cpu_kv_mib"),
        ("Vulkan0 KV buffer size =", "gpu_kv_mib"),
        ("Vulkan0 model buffer size =", "gpu_weights_mib"),
        ("Vulkan0 compute buffer size =", "gpu_compute_mib"),
    ] {
        if let Some((_, tail)) = s.split_once(marker) {
            v[field] = json!(number(tail));
        }
    }
    if s.contains("llama_context: flash_attn") {
        v["flash_enabled"] = json!(s.contains("enabled"));
    }
    if s.contains("llama_kv_cache: size =") {
        for (marker, field) in [(" K (", "actual_k"), (" V (", "actual_v")] {
            if let Some(cache) = s
                .split_once(marker)
                .and_then(|(_, tail)| tail.split_once(')'))
                .map(|(x, _)| x)
            {
                if ["f16", "q4_0", "q8_0"].contains(&cache) {
                    v[field] = json!(cache);
                }
            }
        }
    }
}
impl Session {
    pub fn stats(&self) -> Value {
        self.stats.lock().unwrap().clone()
    }
    pub fn check(&self) -> Result<()> {
        if let Some(err) = self.stats()["error"].as_str() {
            return Err(err.into());
        }
        Ok(())
    }
    pub fn start(t: &Task, c: &Settings, key: [u8; 16], seconds: u64) -> Result<Self> {
        c.validate()?;
        if t.stop.interrotto() {
            return Err("Stopped".into());
        }
        guard::check_processes(None, t.bench)?;
        external()?;
        for p in [config::test_port(), t.port] {
            drop(
                TcpListener::bind((Ipv4Addr::LOCALHOST, p))
                    .map_err(|_| format!("Port {p} busy or unavailable"))?,
            );
        }
        let ram = sistema::memoria()?.disponibile;
        if ram < t.file.peso.saturating_add(config::ram_margin()) {
            return Err("Insufficient free RAM for the model plus safety margin".into());
        }
        let mut cmd = llama::comando(&config::llama_server()?, c.layers > 0)?;
        if t.idle > 0 {
            cmd.arg("--sleep-idle-seconds").arg(t.idle.to_string());
        }
        cmd.env(
            "LLAMA_API_KEY",
            format!("{:032x}", u128::from_be_bytes(key)),
        )
        .args([
            "--host",
            "127.0.0.1",
            "--port",
            &t.port.to_string(),
            "--offline",
            "--log-colors",
            "off",
            "--verbosity",
            "4",
            "--no-webui",
            "--no-warmup",
            "--parallel",
            "1",
            "--no-context-shift",
            "--cors-origins",
            "localhost",
            "--no-repack",
            "--fit",
            "off",
            "--alias",
            &t.alias,
            "--ctx-size",
            &c.context.to_string(),
            "--threads",
            &c.threads.to_string(),
            "--batch-size",
            &c.batch.to_string(),
            "--ubatch-size",
            &c.ubatch.to_string(),
            "--cache-type-k",
            &c.k,
            "--cache-type-v",
            &c.v,
            "--flash-attn",
            &c.flash,
            "--device",
            if c.layers == 0 { "none" } else { &c.device },
            "--gpu-layers",
            &c.layers.to_string(),
            "--model",
        ])
        .arg(&t.file.percorso)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
        let start = Instant::now();
        let suspend_baseline = if t.bench {
            Some(sistema::suspended_ms()?)
        } else {
            None
        };
        let mut child = guard::spawn(&mut cmd)?;
        let pid = child.id();
        let client = Client::runtime(t.port, pid, Some(key));
        let state = Arc::new(Mutex::new(
            json!({"initial_free_bytes":ram,"min_free_bytes":ram,"requests":0,"vulkan_error":false,"truncated":false}),
        ));
        let logs: [Box<dyn std::io::Read + Send>; 2] = [
            Box::new(child.stderr.take().unwrap()),
            Box::new(child.stdout.take().unwrap()),
        ];
        for log in logs {
            let stats = state.clone();
            thread::spawn(move || {
                for s in BufReader::new(log)
                    .lines()
                    .map_while(std::result::Result::ok)
                {
                    observe(&s, &mut stats.lock().unwrap());
                }
            });
        }
        let done = Arc::new(AtomicBool::new(false));
        let (end, stats, stop, job, bench) = (
            done.clone(),
            state.clone(),
            t.stop.clone(),
            child.killer(),
            t.bench,
        );
        // PID counters and Ollama probes can block. Keep them out of the
        // memory/cancellation watchdog and release the job on the first fault.
        let finish = end.clone();
        let sampler_stats = stats.clone();
        thread::spawn(move || {
            let mut sampler = Sampler::new(pid);
            let mut i = 0u32;
            while !finish.load(Ordering::Acquire) {
                if i.is_multiple_of(3) {
                    if let Err(e) =
                        guard::check_processes(Some(pid), bench).and_then(|_| external())
                    {
                        sampler_stats.lock().unwrap()["error"] = json!(e);
                        return;
                    }
                }
                let sample = sampler.sample();
                {
                    let mut v = sampler_stats.lock().unwrap();
                    for (k, val) in sample.as_object().unwrap() {
                        v[k] = val.clone();
                        let peak = format!("peak_{k}");
                        if val.as_f64() > v[&peak].as_f64() {
                            v[peak] = val.clone();
                        }
                    }
                    i = i.saturating_add(1);
                    v["samples"] = json!(i);
                }
                thread::sleep(Duration::from_secs(1));
            }
        });
        let worker = thread::spawn(move || {
            let check = || -> Result<()> {
                while !end.load(Ordering::Acquire) {
                    if let Some(baseline) = suspend_baseline {
                        if sistema::suspended_ms()?.saturating_sub(baseline) > 1000 {
                            return Err("System suspended during measurement".into());
                        }
                    }
                    if stop.interrotto() {
                        return Err("Stopped".into());
                    }
                    if seconds > 0 && start.elapsed().as_secs() >= seconds {
                        return Err("Time budget exhausted".into());
                    }
                    let free = sistema::memoria()?.disponibile;
                    {
                        let mut v = stats.lock().unwrap();
                        if let Some(e) = v["error"].as_str() {
                            return Err(e.into());
                        }
                        v["free_bytes"] = json!(free);
                        v["min_free_bytes"] =
                            json!(free.min(v["min_free_bytes"].as_u64().unwrap_or(free)));
                    }
                    if free < config::ram_margin() {
                        return Err("Stopped at RAM safety margin".into());
                    }
                    thread::sleep(Duration::from_millis(150));
                }
                Ok(())
            };
            if let Err(e) = check() {
                stats.lock().unwrap()["error"] = json!(e);
                guard::terminate(&job);
            }
        });
        let mut session = Self {
            child,
            client,
            key,
            alias: t.alias.clone(),
            stats: state,
            done,
            worker: Some(worker),
            load: 0.,
        };
        loop {
            session.check()?;
            if let Some(status) = session.child.try_wait().map_err(ioerr)? {
                return Err(format!(
                    "llama-server exited {status}. Check backend options, Vulkan and model."
                ));
            }
            if client.salute().is_ok() {
                break;
            }
            if start.elapsed().as_secs() > 120 {
                return Err("Engine load timeout".into());
            }
            thread::sleep(Duration::from_millis(120));
        }
        session.load = start.elapsed().as_secs_f64();
        session.stats.lock().unwrap()["load_s"] = json!(session.load);
        if !Client::runtime(t.port, pid, None).rejects_chat() {
            return Err("Expected HTTP 401 without a key".into());
        }
        let props = client.dispositivi()?;
        let actual = props["default_generation_settings"]["n_ctx"].as_u64();
        session.stats.lock().unwrap()["server_context"] = json!(actual);
        if actual != Some(c.context.into()) {
            return Err(format!(
                "Context mismatch: requested {}, got {actual:?}",
                c.context
            ));
        }
        let models = client.local("/v1/models", None, 3)?;
        if models["data"][0]["id"] != t.alias {
            return Err("Model alias mismatch".into());
        }
        let wait = Instant::now();
        while c.layers > 0
            && session.stats()["offloaded"].is_null()
            && wait.elapsed() < Duration::from_secs(1)
        {
            session.check()?;
            thread::sleep(Duration::from_millis(40));
        }
        let metrics = session.stats();
        if metrics["actual_k"].as_str().is_some_and(|x| x != c.k)
            || metrics["actual_v"].as_str().is_some_and(|x| x != c.v)
            || (c.flash != "auto"
                && metrics["flash_enabled"]
                    .as_bool()
                    .is_some_and(|v| v != (c.flash == "on")))
        {
            return Err("The backend changed cache or flash settings".into());
        }
        if metrics["offloaded"].as_u64().unwrap_or_default() != u64::from(c.layers) {
            return Err(format!(
                "Fallback or unverifiable offload: requested {}, reported {}",
                c.layers,
                session.stats()["offloaded"]
            ));
        }
        Ok(session)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_raw_log_or_prompt_in_state() {
        let mut v = json!({});
        for s in [
            "load_tensors: offloaded 12/33 layers to GPU",
            "llama_memory_recurrent: size = 50.25 MiB",
            "llama_kv_cache: size = 562.50 MiB, K (q4_0): 281.25 MiB, V (q4_0): 281.25 MiB",
            "prompt eval time = 35.4 ms / 4 tokens ( 8.85 ms per token, 112.99 tokens per second)",
            "total time = 56.0 ms / 8 tokens",
            "Authorization: Bearer do-not-save",
            "vkQueueSubmit: Invalid queue",
        ] {
            observe(s, &mut v);
        }
        assert_eq!(v["offloaded"], 12);
        assert_eq!(v["kv_mib"], 562.5);
        assert_eq!(v["actual_k"], "q4_0");
        assert_eq!(v["prompt_tps"], 112.99);
        assert_eq!(v["vulkan_error"], true);
        assert_eq!(v["requests"], 1);
        assert!(!v.to_string().contains("do-not-save"));
    }
}
