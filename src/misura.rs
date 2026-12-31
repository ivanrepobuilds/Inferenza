//! Speed, memory, and quality measurements.

use crate::config;
use crate::ollama::{stesso_modello, Client};
pub use crate::protocollo::mediana;
use crate::protocollo::{corretta, prompt, secondi, velocita, DOMANDE};
use crate::sistema::MonitorRam;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Configurazione {
    pub thread: u32,
    pub batch: u32,
    pub contesto: u32,
}

impl Configurazione {
    pub fn opzioni(&self) -> Value {
        json!({
            "num_thread": self.thread,
            "num_batch": self.batch,
            "num_ctx": self.contesto,
        })
    }

    fn opzioni_prova(&self, massimo: u32) -> Value {
        let mut o = self.opzioni();
        o["num_gpu"] = json!(0);
        o["num_predict"] = json!(massimo);
        o["temperature"] = json!(0);
        o["seed"] = json!(42);
        o
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Misura {
    pub lettura: f64,
    pub scrittura: f64,
    pub ram_modello: u64,
    pub ram_minima: u64,
}

impl Misura {
    /// Estimated seconds for the typical request: lower is better.
    pub fn secondi(&self) -> f64 {
        secondi(self.lettura, self.scrittura)
    }
}

/// Each prompt starts differently, otherwise Ollama reuses the cache
/// and prompt-read speed looks falsely high.
fn prompt_unico() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    prompt(&format!("{time}-{n}"))
}

fn ram_esclusiva(loaded: &[(String, u64)], model: &str) -> Result<Option<u64>, String> {
    match loaded {
        [] => Ok(None),
        [(name, bytes)] if stesso_modello(name, model) => Ok(Some(*bytes)),
        _ => Err("Another model is already in RAM. Unload it before continuing.".into()),
    }
}

/// During a test the main server must also stay free.
/// An /api/ps error never authorizes a load.
pub(crate) fn ram_caricata(client: Client, model: &str) -> Result<Option<u64>, String> {
    if client.porta() == config::test_port()
        && !Client::new(config::user_port()).caricati()?.is_empty()
    {
        return Err(format!(
            "Test stopped. A model is in use on port {}.",
            config::user_port()
        ));
    }
    ram_esclusiva(&client.caricati()?, model)
}

/// A single measurement uses the same isolation as a full search.
pub fn isolata(
    model: &str,
    conf: Configurazione,
    repeats: usize,
    force: bool,
) -> Result<Misura, String> {
    use crate::ollama::{ServerProva, VARIANTI};
    config::validate_ports()?;
    crate::guard::check_processes(None, true)?;
    let user = Client::new(config::user_port());
    if !user
        .modelli()?
        .iter()
        .any(|(n, _)| stesso_modello(n, model))
    {
        return Err(format!("Model '{model}' is not installed."));
    }
    let variant = crate::ottimizza::saved_variant(model).unwrap_or(VARIANTI[0]);
    let server = ServerProva::avvia(variant)?;
    if !user.caricati()?.is_empty() {
        return Err("Release resident Ollama models before testing.".into());
    }
    crate::ottimizza::controlla_ram(server.client, model, force)?;
    misura(server.client, model, conf, repeats)
}

pub fn misura(
    client: Client,
    model: &str,
    conf: Configurazione,
    repeats: usize,
) -> Result<Misura, String> {
    if repeats == 0 {
        return Err("Provide at least one repetition.".into());
    }
    ram_caricata(client, model)?;
    let monitor = MonitorRam::avvia();
    // Warm-up: load the model; the result is discarded.
    client.genera(model, "Hello", &conf.opzioni_prova(1))?;

    let (mut read, mut write) = (Vec::new(), Vec::new());
    for _ in 0..repeats {
        ram_caricata(client, model)?;
        let r = client.genera(model, &prompt_unico(), &conf.opzioni_prova(48))?;
        read.push(velocita(&r, "prompt_eval_count", "prompt_eval_duration")?);
        write.push(velocita(&r, "eval_count", "eval_duration")?);
    }
    let ram_modello = ram_caricata(client, model)?
        .filter(|&bytes| bytes > 0)
        .ok_or("Ollama did not report the model RAM.")?;
    let ram_minima = monitor.minimo();
    if ram_minima == u64::MAX {
        return Err("Windows did not provide available-RAM samples.".into());
    }
    Ok(Misura {
        lettura: mediana(&mut read),
        scrittura: mediana(&mut write),
        ram_modello,
        ram_minima,
    })
}

/// Correct answers and total. This is a check against obvious regressions, not a benchmark.
pub fn qualita(
    client: Client,
    model: &str,
    conf: Configurazione,
) -> Result<(usize, usize), String> {
    let mut correct = 0;
    for (question, expected) in DOMANDE {
        ram_caricata(client, model)?;
        let r = client.genera(model, question, &conf.opzioni_prova(24))?;
        let response = r["response"]
            .as_str()
            .ok_or("Quality response is missing text.")?;
        if corretta(response, expected) {
            correct += 1;
        }
    }
    Ok((correct, DOMANDE.len()))
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn ram_of_a_single_model() {
        let mut list = vec![];
        assert_eq!(ram_esclusiva(&list, "local"), Ok(None));
        list.push(("local:latest".to_string(), 1234));
        assert_eq!(ram_esclusiva(&list, "local"), Ok(Some(1234)));
        assert!(ram_esclusiva(&list, "other").is_err());
        list.push(("other".to_string(), 456));
        assert!(ram_esclusiva(&list, "local").is_err());
    }

    #[test]
    fn speed_from_valid_counters() {
        let v = |r: Value| velocita(&r, "eval_count", "eval_duration");
        assert_eq!(
            v(json!({"eval_count": 12, "eval_duration": 1_500_000_000})),
            Ok(8.0)
        );
        assert!(v(json!({"eval_count": 12})).is_err());
        assert!(v(json!({"eval_count": 12, "eval_duration": 0})).is_err());
    }

    #[test]
    fn median_even_and_odd() {
        assert_eq!(mediana(&mut [3.0, 1.0, 2.0]), 2.0);
        assert_eq!(mediana(&mut [4.0, 1.0, 2.0, 3.0]), 2.5);
    }

    #[test]
    fn accepts_a_single_value_even_when_formatted() {
        for &(_, expected) in DOMANDE {
            assert!(corretta(
                &format!("  {}\n", expected.to_uppercase()),
                expected
            ));
        }
        assert!(corretta("The answer is 43.", "43"));
        assert!(corretta("Yes!", "yes"));
        assert!(corretta("Answer: **Canberra**.", "canberra"));
        assert!(corretta("`mut`", "mut"));
        assert!(corretta("«window»", "window"));
    }

    #[test]
    fn rejects_alternatives_negations_and_different_numbers() {
        for (response, expected) in [
            ("42 or 43", "43"),
            ("43\n44", "43"),
            ("No, it is not 43.", "43"),
            ("The answer is 43.5.", "43"),
            ("-43", "43"),
            (".43", "43"),
            ("143", "43"),
            ("63/2", "63"),
            ("32%", "32"),
            ("Yes or no", "yes"),
            ("Sydney, Canberra", "canberra"),
            ("let mut", "mut"),
            ("window-frame", "window"),
            ("", "emor"),
        ] {
            assert!(!corretta(response, expected), "{response:?}");
        }
    }

    #[test]
    fn prompts_are_always_different() {
        assert_ne!(prompt_unico(), prompt_unico());
    }

    #[test]
    fn seconds_for_the_typical_request() {
        let m = Misura {
            lettura: 51.2,
            scrittura: 12.8,
            ram_modello: 0,
            ram_minima: 0,
        };
        assert!((m.secondi() - 20.0).abs() < 1e-9);
    }
}
