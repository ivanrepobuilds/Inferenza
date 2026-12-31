//! Shared local engine experiments. Only the worker which owns Turno starts a model.
pub use crate::llama::new_key;
use crate::{
    archivio::{self, FileGguf},
    config, guard, llama,
    ollama::{Client, Stop},
    sistema,
    telemetry::Sampler,
};
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{BufRead, BufReader},
    net::{Ipv4Addr, TcpListener},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
mod api;
mod benchmark;
mod context;
mod control;
mod engine;
mod experiments;
mod options;
mod profile;
mod server;
use engine::Session;
pub use options::production_port;
use options::Options;
pub use profile::PROFILES;
type Result<T> = std::result::Result<T, String>;
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn ioerr(e: std::io::Error) -> String {
    e.to_string()
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Settings {
    device: String,
    layers: u32,
    context: u32,
    threads: u32,
    batch: u32,
    ubatch: u32,
    k: String,
    v: String,
    flash: String,
}
impl Settings {
    fn reference() -> Self {
        Self {
            device: "Vulkan0".into(),
            layers: 12,
            context: 64000,
            threads: 4,
            batch: 128,
            ubatch: 64,
            k: "q4_0".into(),
            v: "q4_0".into(),
            flash: "on".into(),
        }
    }
    fn json(&self) -> Value {
        json!({"device":self.device,"layers":self.layers,"context":self.context,"threads":self.threads,"batch":self.batch,"ubatch":self.ubatch,"k":self.k,"v":self.v,"flash":self.flash})
    }
}
struct Task<'a> {
    file: FileGguf,
    stop: &'a Stop,
    report: &'a dyn Fn(Value),
    port: u16,
    alias: String,
    bench: bool,
    idle: u32,
}
fn external() -> Result<()> {
    let port = config::user_port();
    if TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_err() {
        let ps = Client::new(port)
            .local("/api/ps", None, 2)
            .map_err(|_| "Cannot verify the personal Ollama service")?;
        if !ps["models"].as_array().is_some_and(Vec::is_empty) {
            return Err("Another model is resident. Release it first.".into());
        }
    }
    Ok(())
}
pub fn run(
    args: Vec<String>,
    stop: &Stop,
    report: impl Fn(Value),
    key: Option<[u8; 16]>,
) -> Result<()> {
    if let [action] = args.as_slice() {
        if matches!(action.as_str(), "status" | "stop" | "copy-key") {
            report(control::remote(action)?);
            return Ok(());
        }
        if action == "models" {
            for m in archivio::elenco() {
                report(
                    json!({"model":m.nome,"bytes":m.peso,"context":m.massimo,"blocks":m.blocchi,"quant":m.quant}),
                );
            }
            return Ok(());
        }
    }
    config::validate_ports()?;
    let opt = Options::parse(args)?;
    let _turn = sistema::Turno::acquisisci()?;
    let file = archivio::select(opt.model.as_deref())?;
    // Deny writes and deletion while identifying and using the selected GGUF.
    use std::os::windows::fs::OpenOptionsExt;
    let _model_guard = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&file.percorso)
        .map_err(ioerr)?;
    let action = opt.action.as_str();
    let task = Task {
        file,
        stop,
        report: &report,
        port: opt.port,
        alias: opt.alias.clone(),
        bench: action != "serve",
        idle: opt.idle,
    };
    if matches!(action, "serve" | "runtime-check") {
        return server::serve(
            &task,
            &opt,
            match key {
                Some(k) => k,
                None => new_key()?,
            },
        );
    }
    guard::check_processes(None, true)?;
    external()?;
    let _active = sistema::Measuring::begin();
    let (cfg, _) = opt.settings(&task.file, None)?;
    let id = profile::identity(&task, &opt.profile)?;
    report(
        json!({"state":"experiment","identity":id,"unix_s":now(),"margin_bytes":config::ram_margin(),"port":task.port}),
    );
    match action {
        "benchmark" | "optimize" => {
            let summary = benchmark::search(
                &task,
                &cfg,
                action == "optimize",
                opt.overrides.contains_key("--layers"),
            )?;
            if action == "optimize" {
                let stored = profile::save(&id, summary)?;
                report(
                    json!({"state":"finished","message":if stored{"Confirmed profile saved"}else{"No gain confirmed. Existing profile preserved."}}),
                );
            }
        }
        "context-check" => context::probe(&task, &cfg)?,
        "hermes-suite" => experiments::suite(&task, &cfg)?,
        "api-check" | "hermes-check" => {
            let server = Session::start(&task, &cfg, new_key()?, 240)?;
            let result = if action == "hermes-check" {
                experiments::hermes(&server)
            } else {
                api::probe(&server, stop)
            };
            report(
                json!({"state":action,"result":result.as_ref().ok(),"error":result.as_ref().err(),"stats":server.stats(),"config":cfg.json(),"unix_s":now()}),
            );
            let result = result?;
            if action == "hermes-check" && (result["matches"] != true || result["success"] != true)
            {
                return Err("Hermes did not return the expected answer".into());
            }
        }
        _ => return Err("Unknown action".into()),
    }
    Ok(())
}
