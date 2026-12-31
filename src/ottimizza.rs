//! Search for the best configuration, one parameter at a time.

use crate::config;
use crate::misura::{misura, qualita, ram_caricata, Configurazione, Misura};
use crate::ollama::{stesso_modello, Client, ServerProva, VarianteServer, VARIANTI};
use crate::protocollo::{conferma, mediana, migliora, GUADAGNO_MINIMO};
use crate::sistema::{memoria, GIB};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Memory to leave free beyond the model weight.
pub fn ram_margin() -> u64 {
    config::ram_margin()
}

/// Kept for callers that still expect a constant default.
pub const MARGINE_RAM: u64 = config::DEFAULT_RAM_MARGIN;

pub struct Richiesta {
    pub modello: String,
    pub contesto: u32,
    pub ripetizioni: usize,
    pub applica: bool,
    pub forza: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Esito {
    pub confermata: bool,
    pub variante: VarianteServer,
    pub configurazione: Configurazione,
    /// Relative time reduction of the candidate, even if quality is lower.
    /// Absent when the search found no alternative candidate.
    pub guadagno: Option<f64>,
    pub qualita_prima: (usize, usize),
    pub qualita_dopo: (usize, usize),
    /// Last measurement of the chosen configuration, used as reference if the trial fails.
    pub misura: Misura,
    /// Lowest available RAM across both configurations in the final comparison.
    pub ram_minima_confronto: Option<u64>,
    secondi: Option<(f64, f64)>,
}

fn peso_modello(client: Client, model: &str) -> Result<u64, String> {
    client
        .modelli()?
        .into_iter()
        .find(|(n, _)| stesso_modello(n, model))
        .map(|(_, b)| b)
        .ok_or_else(|| format!("Model '{model}' is not installed."))
}

pub fn controlla_ram(client: Client, model: &str, force: bool) -> Result<(), String> {
    controlla_spazio(client, model, force, ram_margin())
}

/// The RAM margin preserves benchmark reliability. In chat it stays a warning.
/// The weight must still fit in available memory, and Ollama validates the
/// actual context allocation.
pub fn controlla_ram_chat(client: Client, model: &str) -> Result<(), String> {
    controlla_spazio(client, model, false, 0)
}

fn controlla_spazio(client: Client, model: &str, force: bool, margin: u64) -> Result<(), String> {
    let weight = peso_modello(client, model)?;
    // Windows available memory already excludes a resident model.
    let to_load = if ram_caricata(client, model)?.is_some() {
        0
    } else {
        crate::guard::check_processes(None, false)?;
        weight
    };
    let free = memoria()?.disponibile;
    let needed = to_load.saturating_add(margin);
    if free < needed && !force {
        return Err(format!(
            "Insufficient RAM. {:.2} GiB available, about {:.2} needed. Close heavy apps and retry.",
            free as f64 / GIB,
            needed as f64 / GIB
        ));
    }
    Ok(())
}

fn riga(label: &str, m: &Misura) -> String {
    format!(
        "{label} · read {:.1} tok/s · write {:.1} tok/s · estimate {:.1} s · model {:.2} GiB · min RAM {:.2} GiB",
        m.lettura,
        m.scrittura,
        m.secondi(),
        m.ram_modello as f64 / GIB,
        m.ram_minima as f64 / GIB
    )
}

/// Try candidates and return the best. A failing candidate is discarded.
fn esplora(
    client: Client,
    r: &Richiesta,
    start: (Configurazione, Misura),
    candidates: impl IntoIterator<Item = (String, Configurazione)>,
    status: &mut impl FnMut(&str),
) -> Result<(Configurazione, Misura), String> {
    let mut best = start;
    for (label, conf) in candidates {
        if conf == start.0 {
            continue;
        }
        status(&label);
        controlla_ram(client, &r.modello, r.forza)?;
        match misura(client, &r.modello, conf, r.ripetizioni) {
            Ok(m) => {
                status(&riga(&label, &m));
                if migliora(m.secondi(), best.1.secondi()) {
                    best = (conf, m);
                }
            }
            Err(e) => status(&format!("{label} · discarded ({e})")),
        }
    }
    Ok(best)
}

fn profile_path(dir: &Path, model: &str) -> PathBuf {
    dir.join(format!("{}.json", config::profile_file_stem(model)))
}

fn read_profile_in(model: &str, dirs: Vec<PathBuf>) -> Option<Value> {
    let base = model.strip_suffix(":latest").unwrap_or(model);
    let latest = format!("{base}:latest");
    dirs.iter()
        .flat_map(|dir| [profile_path(dir, base), profile_path(dir, &latest)])
        .find_map(|path| {
            let text = fs::read_to_string(path).ok()?;
            let value: Value = serde_json::from_str(&text).ok()?;
            (profile_confirmed(&value)
                && stesso_modello(profile_model(&value)?, model)
                && profile_options(&value).is_some())
            .then_some(value)
        })
}

fn profile_model(value: &Value) -> Option<&str> {
    value["model"]
        .as_str()
        .or_else(|| value["modello"].as_str())
}

fn profile_confirmed(value: &Value) -> bool {
    value["gain_confirmed"]
        .as_bool()
        .or_else(|| value["guadagno_confermato"].as_bool())
        .unwrap_or(false)
}

fn profile_options(value: &Value) -> Option<Configurazione> {
    let options = value.get("options").or_else(|| value.get("opzioni"))?;
    let positive = |key: &str| {
        u32::try_from(options[key].as_u64()?)
            .ok()
            .filter(|n| *n > 0)
    };
    Some(Configurazione {
        thread: positive("num_thread")?,
        batch: positive("num_batch")?,
        contesto: positive("num_ctx")?,
    })
}

fn variant_from_server(server: &Value) -> Option<VarianteServer> {
    VARIANTI.iter().copied().find(|variant| {
        variant.variabili.iter().all(|(key, expected)| {
            server[*key].as_str() == Some(*expected)
                || server[*key].as_u64().map(|n| n.to_string()).as_deref() == Some(*expected)
        })
    })
}

pub fn saved_config(model: &str) -> Option<Configurazione> {
    profile_options(&read_profile_in(model, config::profile_dirs())?)
}

pub fn saved_variant(model: &str) -> Option<VarianteServer> {
    let profile = read_profile_in(model, config::profile_dirs())?;
    variant_from_server(profile.get("server")?)
}

pub fn has_confirmed_profile(model: &str) -> bool {
    saved_config(model).is_some()
}

/// The personal server must be idle. Never unload one of its models implicitly.
pub fn cerca(r: &Richiesta, mut status: impl FnMut(&str)) -> Result<Esito, String> {
    config::validate_ports()?;
    crate::guard::check_processes(None, true)?;
    if r.ripetizioni == 0 || r.contesto == 0 {
        return Err("Provide a positive context size and repetition count.".into());
    }
    // The user's server must not keep another model in RAM during tests.
    let user = Client::new(config::user_port());
    peso_modello(user, &r.modello)?;

    let logical = std::thread::available_parallelism().map_or(4, |n| n.get() as u32);
    let base = Configurazione {
        thread: (logical / 2).max(1),
        batch: 512,
        contesto: r.contesto,
    };

    let mut choice: Option<(VarianteServer, Misura)> = None;
    let mut last_error = String::new();
    for (index, &variant) in VARIANTI.iter().enumerate() {
        status(&format!("1/4 · Server settings · {}", variant.nome));
        let server = ServerProva::avvia(variant)?;
        if index == 0 {
            peso_modello(server.client, &r.modello)?;
            if !user.caricati()?.is_empty() {
                return Err("Release resident Ollama models before testing.".into());
            }
        }
        controlla_ram(server.client, &r.modello, r.forza)?;
        match misura(server.client, &r.modello, base, r.ripetizioni) {
            Ok(m) => {
                status(&riga(variant.nome, &m));
                let wins = match &choice {
                    None => true,
                    Some((_, current)) => {
                        // At equal speed, the lower memory use wins.
                        migliora(m.secondi(), current.secondi())
                            || (m.secondi() <= current.secondi() * (1.0 + GUADAGNO_MINIMO)
                                && m.ram_modello < current.ram_modello)
                    }
                };
                if wins {
                    choice = Some((variant, m));
                }
            }
            Err(e) => {
                status(&format!("{} · discarded ({e})", variant.nome));
                last_error = e;
            }
        }
    }
    let (variant, m) = choice.ok_or_else(|| format!("Server trials failed. {last_error}"))?;

    let mut best = (base, m);
    {
        let server = ServerProva::avvia(variant)?;
        let mut threads = vec![2, 3, logical / 2, logical * 3 / 4, logical];
        threads.retain(|&t| t > 0 && t <= logical);
        threads.sort_unstable();
        threads.dedup();
        best = esplora(
            server.client,
            r,
            best,
            threads.into_iter().map(|t| {
                (
                    format!("2/4 · {t} threads"),
                    Configurazione { thread: t, ..base },
                )
            }),
            &mut status,
        )?;
        let current = best.0;
        best = esplora(
            server.client,
            r,
            best,
            [128, 256, 1024].into_iter().map(|b| {
                (
                    format!("3/4 · Batch {b}"),
                    Configurazione {
                        batch: b,
                        ..current
                    },
                )
            }),
            &mut status,
        )?;
    }

    let baseline = (VARIANTI[0], base);
    let candidate = (variant, best.0);
    if candidate == baseline {
        return Ok(Esito {
            confermata: false,
            variante: variant,
            configurazione: base,
            guadagno: None,
            qualita_prima: (0, 0),
            qualita_dopo: (0, 0),
            misura: m,
            ram_minima_confronto: None,
            secondi: None,
        });
    }

    // Order reverses (A B B A) to offset laptop warm-up.
    let trials = [baseline, candidate];
    let mut times = [Vec::new(), Vec::new()];
    let mut answers = [(0, 0); 2];
    let mut measures = [m; 2];
    let mut minimum = u64::MAX;
    for (round, index) in [0, 1, 1, 0].into_iter().enumerate() {
        let (v, c) = trials[index];
        let name = ["baseline", "candidate"][index];
        status(&format!("4/4 · Confirmation {} of 4 · {name}", round + 1));
        let server = ServerProva::avvia(v)?;
        controlla_ram(server.client, &r.modello, r.forza)?;
        let m = misura(server.client, &r.modello, c, r.ripetizioni)?;
        status(&riga(name, &m));
        times[index].push(m.secondi());
        minimum = minimum.min(m.ram_minima);
        measures[index] = m;
        if round < 2 {
            status(&format!("4/4 · Quality check · {name}"));
            let q = qualita(server.client, &r.modello, c)?;
            status(&format!("{name} · quality {}/{}", q.0, q.1));
            answers[index] = q;
        }
    }
    let [before, after] = times.each_mut().map(|t| mediana(t));
    let [qualita_prima, qualita_dopo] = answers;
    let confirmed = minimum >= ram_margin() && conferma(before, after, qualita_prima, qualita_dopo);
    let index = usize::from(confirmed);
    let (variante, configurazione) = trials[index];
    Ok(Esito {
        confermata: confirmed,
        variante,
        configurazione,
        guadagno: Some(1.0 - after / before),
        qualita_prima,
        qualita_dopo,
        misura: measures[index],
        ram_minima_confronto: Some(minimum),
        secondi: Some((before, after)),
    })
}

/// CLI and desktop use the same persistence rules. Only the CLI can apply.
pub fn cerca_e_salva(r: &Richiesta, mut status: impl FnMut(&str)) -> Result<Esito, String> {
    let e = cerca(r, &mut status)?;
    if let Some(minimum) = e.ram_minima_confronto.filter(|min| *min < ram_margin()) {
        status(&format!(
            "Warning: available RAM fell below the margin during confirmation ({} MiB).",
            minimum >> 20
        ));
    }
    if let Some(file) = salva_in(Path::new("profiles"), r, &e)? {
        status(&format!("Profile saved to {}", file.display()));
    }
    Ok(e)
}

pub fn esegui(r: &Richiesta) -> Result<(), String> {
    let _turn = crate::sistema::Turno::acquisisci()?;
    let e = cerca_e_salva(r, |message| println!("{message}"))?;
    println!("{}", riga("Selected profile", &e.misura));
    if e.confermata {
        println!(
            "Confirmed gain of {:.1}%.",
            e.guadagno.unwrap_or_default() * 100.0
        );
    } else {
        println!("No confirmed gain. The baseline configuration remains.");
    }
    if r.applica && e.confermata {
        applica(r, e.variante, e.configurazione)?;
    } else if e.confermata {
        println!("Use --apply to activate the profile.");
    }
    Ok(())
}

fn salva_in(folder: &Path, r: &Richiesta, e: &Esito) -> Result<Option<PathBuf>, String> {
    if !e.confermata {
        return Ok(None);
    }
    let profile = json!({
        "model": r.modello,
        "gain_confirmed": e.confermata,
        "server": e.variante.variabili.iter().map(|(k, x)| (k.to_string(), json!(x))).collect::<serde_json::Map<_, _>>(),
        "options": e.configurazione.opzioni(),
        "baseline_seconds": e.secondi.map(|t| t.0),
        "optimized_seconds": e.secondi.map(|t| t.1),
        "baseline_quality": e.qualita_prima,
        "optimized_quality": e.qualita_dopo,
        "minimum_free_bytes": e.ram_minima_confronto,
    });
    fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let file = profile_path(
        folder,
        r.modello.strip_suffix(":latest").unwrap_or(&r.modello),
    );
    if file.exists() {
        let old: Value = serde_json::from_slice(&fs::read(&file).map_err(|e| e.to_string())?)
            .map_err(|e| format!("Cannot read existing profile {}: {e}", file.display()))?;
        if !profile_model(&old).is_some_and(|name| stesso_modello(name, &r.modello)) {
            return Err(format!("Profile name collision: {}", file.display()));
        }
    }
    let text = serde_json::to_string_pretty(&profile).map_err(|e| e.to_string())?;
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    if let Err(err) = fs::write(&tmp, text).and_then(|_| fs::rename(&tmp, &file)) {
        let _ = fs::remove_file(tmp);
        return Err(format!("Cannot save profile {}: {err}", file.display()));
    }
    Ok(Some(file))
}

fn applica(r: &Richiesta, v: VarianteServer, c: Configurazione) -> Result<(), String> {
    let name = config::profile_name();
    Client::new(config::user_port()).crea(&name, &r.modello, &c.opzioni())?;
    for (key, value) in v.variabili {
        let result = Command::new("setx")
            .args([*key, *value])
            .output()
            .map_err(|e| e.to_string())?;
        if !result.status.success() {
            return Err(format!("unable to set {key}"));
        }
    }
    println!("Created model '{name}'. Close and reopen Ollama, then run: ollama run {name}");
    Ok(())
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn ignores_minimal_gains() {
        assert!(!migliora(9.7, 10.0));
        assert!(!migliora(9.8, 10.0));
        assert!(migliora(9.0, 10.0));
        assert!(!migliora(f64::NAN, 10.0));
    }

    #[test]
    fn gain_only_with_comparable_and_not_lower_quality() {
        assert!(conferma(100.0, 96.9, (7, 8), (7, 8)));
        assert!(conferma(100.0, 96.9, (7, 8), (8, 8)));
        assert!(!conferma(100.0, 97.0, (7, 8), (8, 8)));
        assert!(!conferma(100.0, 92.0, (7, 8), (6, 8)));
        assert!(!conferma(100.0, 92.0, (7, 8), (7, 9)));
        assert!(!conferma(100.0, 92.0, (0, 0), (0, 0)));
        assert!(!conferma(f64::INFINITY, 92.0, (7, 8), (7, 8)));
    }

    #[test]
    fn safe_file_name() {
        assert_eq!(
            config::profile_file_stem("hf.co/a/b:Q4_K_M"),
            "hf.co-a-b-Q4-K-M"
        );
    }

    #[test]
    fn profilo_confermato_precede_lo_storico_e_resiste_ai_tentativi_falliti() {
        let root = std::env::temp_dir().join(format!(
            "inferenza-profile-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let active = root.join("profiles");
        let legacy = root.join("profili");
        let read = |name| read_profile_in(name, vec![active.clone(), legacy.clone()]).unwrap();
        let mut r = Richiesta {
            modello: "demo:latest".into(),
            contesto: 4096,
            ripetizioni: 3,
            applica: false,
            forza: false,
        };
        let mut e = Esito {
            confermata: true,
            variante: VARIANTI[0],
            configurazione: Configurazione {
                thread: 4,
                batch: 512,
                contesto: 4096,
            },
            guadagno: Some(0.1),
            qualita_prima: (7, 8),
            qualita_dopo: (7, 8),
            misura: Misura {
                lettura: 1.,
                scrittura: 1.,
                ram_modello: 1024,
                ram_minima: 1024,
            },
            ram_minima_confronto: Some(1024),
            secondi: Some((10., 9.)),
        };
        let old = salva_in(&legacy, &r, &e).unwrap().unwrap();
        fs::rename(old, legacy.join("demo-latest.json")).unwrap();
        assert_eq!(profile_options(&read("demo")).unwrap().thread, 4);
        e.variante = VARIANTI[1];
        e.configurazione.thread = 6;
        let path = salva_in(&active, &r, &e).unwrap().unwrap();
        assert_eq!(path, active.join("demo.json"));
        assert_eq!(profile_options(&read("demo:latest")).unwrap().thread, 6);
        assert_eq!(
            variant_from_server(&read("demo")["server"]),
            Some(VARIANTI[1])
        );
        r.modello = "demo".into();
        e.configurazione.thread = 3;
        salva_in(&active, &r, &e).unwrap();
        e.confermata = false;
        e.configurazione.thread = 2;
        assert!(salva_in(&active, &r, &e).unwrap().is_none());
        assert_eq!(profile_options(&read("demo:latest")).unwrap().thread, 3);
        fs::write(&path, "invalid").unwrap();
        assert_eq!(profile_options(&read("demo")).unwrap().thread, 4);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reads_legacy_italian_profile_keys() {
        let profile: Value =
            serde_json::from_str(include_str!("../tests/fixtures/legacy-profile.json")).unwrap();
        assert_eq!(profile_model(&profile), Some("example/legacy-model:q4"));
        assert!(profile_confirmed(&profile));
        let conf = profile_options(&profile).unwrap();
        assert_eq!(conf.thread, 6);
        assert_eq!(conf.batch, 512);
        assert_eq!(conf.contesto, 4096);
        assert_eq!(
            variant_from_server(&profile["server"]).map(|v| v.nome),
            Some("flash-attention")
        );
    }
}
