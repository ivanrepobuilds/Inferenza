use ottimizzatore::{config, misura, ollama, ottimizza, sistema};

use misura::Configurazione;
use ollama::Client;
use sistema::GIB;
use std::path::Path;
use std::process::ExitCode;

const HELP: &str = "\
Local model optimizer for Ollama

USAGE
  ottimizzatore status
  ottimizzatore measure <model> [--thread N] [--batch N] [--context N] [--repeats N] [--force]
  ottimizzatore optimize <model> [--context N] [--repeats N] [--apply] [--force]
  ottimizzatore verify <file> <sha256>";

struct Argomenti {
    positional: Vec<String>,
    numbers: Vec<(String, u32)>,
    switches: Vec<String>,
}

impl Argomenti {
    fn leggi(args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut a = Self {
            positional: vec![],
            numbers: vec![],
            switches: vec![],
        };
        let mut args = args;
        while let Some(x) = args.next() {
            match x.as_str() {
                "--thread" | "--batch" | "--context" | "--contesto" | "--repeats"
                | "--ripetizioni" => {
                    let n = args
                        .next()
                        .and_then(|v| v.parse().ok())
                        .filter(|n| *n > 0)
                        .ok_or_else(|| format!("{x} requires a positive number"))?;
                    a.numbers.push((x, n));
                }
                "--apply" | "--applica" | "--force" | "--forza" => a.switches.push(x),
                _ if x.starts_with("--") => return Err(format!("unknown option: {x}")),
                _ => a.positional.push(x),
            }
        }
        Ok(a)
    }

    fn numero(&self, names: &[&str], default: u32) -> u32 {
        self.numbers
            .iter()
            .rev()
            .find(|(n, _)| names.iter().any(|name| n == name))
            .map_or(default, |(_, v)| *v)
    }

    fn attivo(&self, names: &[&str]) -> bool {
        self.switches
            .iter()
            .any(|n| names.iter().any(|name| n == name))
    }
}

fn stato() -> Result<(), String> {
    let m = sistema::memoria()?;
    println!(
        "RAM: {:.1} GB free of {:.1}",
        m.disponibile as f64 / GIB,
        m.totale as f64 / GIB
    );
    let client = Client::new(config::user_port());
    println!("Ollama: {}", client.versione()?);
    for (title, list) in [
        ("Installed", client.modelli()?),
        ("Loaded in RAM", client.caricati()?),
    ] {
        println!("{title}:");
        for (name, bytes) in list {
            println!("  {name} ({:.2} GB)", bytes as f64 / GIB);
        }
    }
    Ok(())
}

fn esegui() -> Result<(), String> {
    let a = Argomenti::leggi(std::env::args().skip(1))?;
    let p: Vec<&str> = a.positional.iter().map(String::as_str).collect();
    match p.as_slice() {
        ["status"] | ["stato"] => stato(),
        ["measure", model] | ["misura", model] => {
            let _turn = sistema::Turno::acquisisci()?;
            let conf = Configurazione {
                thread: a.numero(&["--thread"], 4),
                batch: a.numero(&["--batch"], 512),
                contesto: a.numero(&["--context", "--contesto"], 4096),
            };
            let m = misura::isolata(
                model,
                conf,
                a.numero(&["--repeats", "--ripetizioni"], 3) as usize,
                a.attivo(&["--force", "--forza"]),
            )?;
            println!("Read:     {:.1} token/s", m.lettura);
            println!("Write:    {:.1} token/s", m.scrittura);
            println!("Model:    {:.2} GB", m.ram_modello as f64 / GIB);
            println!("Min RAM:  {:.2} GB", m.ram_minima as f64 / GIB);
            if m.ram_minima < config::ram_margin() {
                eprintln!("Warning: free RAM fell below the configured margin.");
            }
            Ok(())
        }
        ["optimize", model] | ["ottimizza", model] => ottimizza::esegui(&ottimizza::Richiesta {
            modello: model.to_string(),
            contesto: a.numero(&["--context", "--contesto"], 4096),
            ripetizioni: a.numero(&["--repeats", "--ripetizioni"], 3) as usize,
            applica: a.attivo(&["--apply", "--applica"]),
            forza: a.attivo(&["--force", "--forza"]),
        }),
        ["verify", file, expected] | ["verifica", file, expected] => {
            let computed = sistema::sha256(Path::new(file))?;
            if computed.eq_ignore_ascii_case(expected) {
                println!("Hash matches: {computed}");
                Ok(())
            } else {
                Err(format!(
                    "HASH MISMATCH, do not use the file. Computed: {computed}"
                ))
            }
        }
        [] => {
            println!("{HELP}");
            Ok(())
        }
        _ => Err(format!("invalid command\n\n{HELP}")),
    }
}

fn main() -> ExitCode {
    match esegui() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}
