//! La GUI invia una sola operazione per volta. Le letture periodiche
//! hanno un canale separato e non intralciano lo streaming.
pub use super::catalogo::Modello;
use super::{
    catalogo::{modelli, remoto},
    diretto,
};
use eframe::egui;
use ottimizzatore::{
    config,
    misura::{self, Configurazione, Misura},
    ollama::{stesso_modello, Client, Stop},
    ottimizza::{self, Esito, Richiesta},
    sistema::{self, Memoria},
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::{
    net::TcpListener,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    thread,
    time::Duration,
};

pub fn profilo(nome: &str) -> Option<&'static str> {
    if super::catalogo::alias(nome) || ottimizza::has_confirmed_profile(nome) {
        Some("Optimized")
    } else {
        None
    }
}

pub fn breve(nome: &str) -> &str {
    nome.strip_suffix(":latest").unwrap_or(nome)
}

#[derive(Clone, Copy)]
pub struct Parametri {
    pub conf: Configurazione,
    pub temperatura: f32,
    pub minuti: u32,
}

pub fn thread_disponibili() -> u32 {
    std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(4)
        .max(1)
}

impl Parametri {
    pub fn iniziali(nome: &str) -> Self {
        Self::da_profilo(ottimizza::saved_config(nome))
    }

    pub fn per_modello(m: &Modello) -> Self {
        Self::da_profilo(ottimizza::saved_config(&m.nome).or(m.installata))
    }

    fn da_profilo(saved: Option<Configurazione>) -> Self {
        let thread = saved.map(|c| c.thread).unwrap_or(4);
        Self {
            conf: Configurazione {
                thread: thread.min(thread_disponibili()).max(1),
                contesto: saved.map(|c| c.contesto).unwrap_or(4096),
                batch: saved.map(|c| c.batch).unwrap_or(512),
            },
            temperatura: 0.7,
            minuti: 5,
        }
    }

    pub fn richiesta(self, modello: &str, messaggi: Vec<Value>) -> Value {
        let mut opzioni = self.conf.opzioni();
        opzioni["temperature"] = json!(self.temperatura);
        opzioni["num_gpu"] = json!(0);
        json!({
            "model": modello, "messages": messaggi,
            "stream": true, "think": false, "options": opzioni,
            "keep_alive": format!("{}m", self.minuti),
        })
    }
}

// Alcune versioni di /tags omettono le capacità. /show legge i metadati,
// senza caricare il modello. La cache vale solo per un digest invariato.
fn catalogo(c: Client, cache: &mut HashMap<String, Value>) -> Result<Vec<Modello>, String> {
    let mut dati = c.tags()?;
    for m in dati["models"].as_array_mut().into_iter().flatten() {
        if remoto(m) {
            continue;
        }
        let (Some(nome), Some(_)) = (m["name"].as_str(), m["size"].as_u64().filter(|x| *x > 0))
        else {
            continue;
        };
        if m["capabilities"].is_array() && !super::catalogo::alias(nome) {
            continue;
        }
        let digest = m["digest"].as_str().unwrap_or_default();
        let chiave = format!("{nome}@{digest}");
        let dettagli = if let Some(v) = cache.get(&chiave) {
            v.clone()
        } else {
            let Ok(v) = c.dettagli(nome) else { continue };
            let massimo = v["model_info"]
                .as_object()
                .and_then(|o| o.iter().find(|(k, _)| k.ends_with(".context_length")))
                .and_then(|(_, v)| v.as_u64());
            let essenziali = json!({"remote":remoto(&v),"capabilities":v["capabilities"],"massimo":massimo,"parameters":v["parameters"]});
            if !digest.is_empty() {
                cache.insert(chiave, essenziali.clone());
            }
            essenziali
        };
        m["remote"] = dettagli["remote"].clone();
        if !m["capabilities"].is_array() {
            m["capabilities"] = dettagli["capabilities"].clone();
        }
        if super::catalogo::alias(m["name"].as_str().unwrap_or_default()) {
            m["parameters"] = dettagli["parameters"].clone();
        }
        if m["details"]["context_length"].is_null()
            && (m["details"].is_object() || m["details"].is_null())
        {
            m["details"]["context_length"] = dettagli["massimo"].clone();
        }
    }
    Ok(modelli(dati))
}

#[derive(Default)]
pub struct Stato {
    pub ram: Option<Memoria>,
    pub versione: Option<String>,
    pub errore: Option<String>,
    pub disco: Vec<Modello>,
    pub caricati: Vec<Modello>,
}

impl Stato {
    fn leggi(c: Client, prova: bool, cache: &mut HashMap<String, Value>) -> Self {
        let mut s = Self::default();
        let esito = (|| {
            s.versione = Some(c.versione()?);
            s.disco = catalogo(c, cache)?;
            s.caricati = modelli(c.ps()?);
            if prova && c.porta() != config::test_port() {
                // Il server di prova viene riavviato fra varianti.
                if let Ok(ps) = Client::new(config::test_port()).ps() {
                    s.caricati.extend(modelli(ps));
                }
            }
            Ok::<_, String>(())
        })();
        s.errore = esito.err();
        s.ram = sistema::memoria().ok();
        s
    }

    pub fn online(&self) -> bool {
        self.versione.is_some() && self.errore.is_none()
    }

    pub fn caricato(&self, nome: &str) -> bool {
        self.caricati.iter().any(|m| stesso_modello(&m.nome, nome))
    }

    pub fn trova(&self, nome: &str) -> Option<&Modello> {
        self.disco.iter().find(|m| stesso_modello(&m.nome, nome))
    }

    // Differenza fra due contatori di Ollama, non una misura dei soli
    // byte KV. Può includere buffer e altre allocazioni del runner.
    pub fn extra_ram(&self) -> Option<u64> {
        let [m] = self.caricati.as_slice() else {
            return None;
        };
        m.peso.checked_sub(self.trova(&m.nome)?.peso)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Metriche {
    pub token: Option<u64>,
    pub prompt: Option<u64>,
    pub diretto: bool,
    pub velocita: Option<f64>,
    pub ttft_ms: Option<u64>,
}

impl Metriche {
    fn leggi(fine: &Value, primo: Option<&str>) -> Self {
        let token = fine["eval_count"].as_u64();
        let durata = fine["eval_duration"].as_u64().filter(|&d| d > 0);
        let velocita = token.zip(durata).map(|(n, d)| n as f64 * 1e9 / d as f64);
        let ttft_ms = primo.and_then(|inizio| {
            let ultimo = fine["created_at"].as_str()?;
            if inizio.get(..10)? != ultimo.get(..10)? {
                return None;
            }
            let generazione = ora_ns(ultimo)?.checked_sub(ora_ns(inizio)?)?;
            let attesa = fine["total_duration"].as_u64()?.checked_sub(generazione)?;
            Some(attesa / 1_000_000)
        });
        Self {
            prompt: fine["prompt_eval_count"].as_u64(),
            diretto: false,
            token,
            velocita,
            ttft_ms,
        }
    }

    pub fn pillola(self) -> String {
        let mut parti = Vec::new();
        if let Some(v) = self.velocita {
            parti.push(format!("{v:.1} tok/s"));
        }
        if let Some(n) = self.token {
            parti.push(format!("{n} tok"));
        }
        if let Some(t) = self.ttft_ms {
            parti.push(format!("{t} ms TTFT"));
        }
        parti.join(" · ")
    }
}

// Ollama usa UTC e una parte frazionaria variabile fino a 9 cifre.
// Il TTFT è il tempo totale meno l'intervallo dal primo testo al record finale.
fn ora_ns(s: &str) -> Option<u64> {
    let ora = s.split_once('T')?.1.strip_suffix('Z')?;
    let (hms, ns) = ora.split_once('.').unwrap_or((ora, ""));
    let mut campi = hms.split(':').map(|x| x.parse::<u64>().ok());
    let (h, m, s) = (campi.next()??, campi.next()??, campi.next()??);
    if h >= 24 || m >= 60 || s >= 60 || campi.next().is_some() || ns.len() > 9 {
        return None;
    }
    Some(((h * 60 + m) * 60 + s) * 1_000_000_000 + format!("{ns:0<9}").parse::<u64>().ok()?)
}

pub enum Operazione {
    Chat(Value, Stop),
    Gguf(Box<diretto::Richiesta>, Stop),
    Scarica,
    Misura(String, Configurazione),
    Ottimizza(String, u32),
}

pub enum Risultato {
    Chat(Metriche),
    Stop,
    Scaricato,
    Misura(Misura),
    Ricerca(Esito),
}

pub enum Evento {
    Stato(Stato),
    Catalogo(diretto::Catalogo),
    Ripiego(String),
    RamLlama(Option<u64>),
    Testo(String),
    Passo(String),
    Fine(Result<Risultato, String>),
}

fn libera(client: Client) -> Result<(), String> {
    for (nome, _) in client.caricati()? {
        client.scarica_dalla_ram(&nome)?;
    }
    Ok(())
}

fn verifica_modello(client: Client, nome: &str) -> Result<Modello, String> {
    let m = catalogo(client, &mut HashMap::new())?
        .into_iter()
        .find(|m| stesso_modello(&m.nome, nome))
        .ok_or_else(|| format!("Local model {nome} is not installed."))?;
    if let Some(e) = m.motivo {
        return Err(e);
    }
    if client.porta() == config::user_port() {
        porta_libera()?
    } else if TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, config::user_port())).is_err()
        && !Client::new(config::user_port()).caricati()?.is_empty()
    {
        return Err(
            "The personal server already has a model in RAM. Free memory before the test.".into(),
        );
    }
    Ok(m)
}

fn porta_libera() -> Result<(), String> {
    if TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, config::test_port())).is_err() {
        return Err(format!(
            "Port {} is busy. Wait for the test to finish.",
            config::test_port()
        ));
    }
    Ok(())
}

fn esegui(c: Client, op: Operazione, invia: impl Fn(Evento)) -> Result<Risultato, String> {
    let _turno = sistema::Turno::acquisisci()?;
    match op {
        Operazione::Gguf(r, stop) => {
            ottimizzatore::guard::check_processes(None, false)?;
            if c.porta() == config::test_port() {
                return Err("The test port is reserved for Ollama.".into());
            }
            porta_libera()?;
            if !stop.interrotto()
                && TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, config::user_port())).is_err()
                && !c.caricati()?.is_empty()
            {
                return Err("Release resident Ollama models before loading a GGUF.".into());
            }
            r.esegui(&stop, invia)
        }
        Operazione::Chat(mut corpo, stop) => {
            let nome = corpo["model"].as_str().ok_or("Select a model.")?.to_owned();
            let modello = verifica_modello(c, &nome)?;
            if !modello.pensa {
                corpo.as_object_mut().unwrap().remove("think");
            }
            let nome = nome.as_str();
            if stop.interrotto() {
                return Ok(Risultato::Stop);
            }
            if c.caricati()?.iter().any(|(n, _)| !stesso_modello(n, nome)) {
                return Err("Unload the previous model before switching.".into());
            }
            ottimizza::controlla_ram_chat(c, nome)?;
            let mut primo = None;
            let mut iniziato = false;
            let risposta = c.chat(&corpo, &stop, |testo, quando| {
                if !iniziato {
                    primo = quando.map(str::to_owned);
                    iniziato = true;
                }
                invia(Evento::Testo(testo.to_owned()));
            });
            if stop.interrotto() {
                if !iniziato {
                    // Stop during load: /ps may still be empty.
                    c.scarica_dalla_ram(nome)?;
                }
                return Ok(Risultato::Stop);
            }
            let fine = risposta?;
            if !iniziato {
                return Err("Ollama finished without producing text.".into());
            }
            Ok(Risultato::Chat(Metriche::leggi(&fine, primo.as_deref())))
        }
        Operazione::Scarica => {
            libera(c)?;
            Ok(Risultato::Scaricato)
        }
        Operazione::Misura(nome, conf) => {
            verifica_modello(c, &nome)?;
            invia(Evento::Passo("Warm-up and 3 CPU measurements".into()));
            misura::isolata(&nome, conf, 3, false).map(Risultato::Misura)
        }
        Operazione::Ottimizza(modello, contesto) => {
            verifica_modello(c, &modello)?;
            let r = Richiesta {
                modello,
                contesto,
                ripetizioni: 3,
                applica: false,
                forza: false,
            };
            ottimizza::cerca_e_salva(&r, |s| invia(Evento::Passo(s.into()))).map(Risultato::Ricerca)
        }
    }
}

pub struct Canali {
    pub lavori: Sender<Operazione>,
    pub eventi: Receiver<Evento>,
}

impl Canali {
    pub fn avvia(ctx: egui::Context, client: Client) -> Self {
        let (tx, eventi) = mpsc::channel();
        let (lavori, comandi) = mpsc::channel();
        let (aggiorna, sveglia) = mpsc::channel();
        let prova = Arc::new(AtomicBool::new(false));
        let in_prova = prova.clone();
        let segnala = {
            let tx = tx.clone();
            let ctx = ctx.clone();
            move |e| {
                let _ = tx.send(e);
                ctx.request_repaint();
            }
        };
        thread::spawn(move || {
            for op in comandi {
                let test = matches!(op, Operazione::Misura(..) | Operazione::Ottimizza(..));
                in_prova.store(test, Ordering::Relaxed);
                let esito = esegui(client, op, &segnala);
                in_prova.store(false, Ordering::Relaxed);
                segnala(Evento::Fine(esito));
                let _ = aggiorna.send(());
            }
        });
        if client.porta() != config::test_port() {
            let tx = tx.clone();
            let ctx = ctx.clone();
            thread::spawn(move || {
                let _ = tx.send(Evento::Catalogo(diretto::Catalogo::leggi()));
                ctx.request_repaint();
            });
        }
        thread::spawn(move || {
            let mut cache = HashMap::new();
            loop {
                let s = Stato::leggi(client, prova.load(Ordering::Relaxed), &mut cache);
                if tx.send(Evento::Stato(s)).is_err() {
                    break;
                }
                ctx.request_repaint();
                if let Err(mpsc::RecvTimeoutError::Disconnected) =
                    sveglia.recv_timeout(Duration::from_millis(1500))
                {
                    break;
                }
            }
        });
        Self { lavori, eventi }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Requires Ollama and an installed profile alias. Reads metadata only."]
    fn alias_reale_senza_caricare_modelli() {
        use ottimizzatore::ollama::{ServerProva, VARIANTI};
        let _turno = sistema::Turno::acquisisci().unwrap();
        let server = ServerProva::avvia(VARIANTI[0]).unwrap();
        let c = server.client;
        assert!(c.caricati().unwrap().is_empty());
        let models = catalogo(c, &mut HashMap::new()).unwrap();
        let alias = models
            .iter()
            .find(|m| crate::catalogo::alias(&m.nome))
            .unwrap();
        let installed = alias.installata.expect("Missing installed CPU settings");
        let saved = ottimizza::saved_config(&alias.nome);
        let expected = saved.unwrap_or(installed);
        let request = Parametri::per_modello(alias).richiesta(&alias.nome, vec![]);
        let options = &request["options"];
        eprintln!(
            "{} installed={installed:?} saved={saved:?} request={options}",
            alias.nome
        );
        assert_eq!(
            options["num_thread"],
            expected.thread.min(thread_disponibili())
        );
        assert_eq!(options["num_ctx"], expected.contesto);
        assert_eq!(options["num_batch"], expected.batch);
        assert!(c.caricati().unwrap().is_empty());
    }

    #[test]
    #[ignore = "Requires Ollama, a local chat model, and a free test port"]
    fn chat_reale_ollama() {
        use ottimizzatore::ollama::{ServerProva, VARIANTI};
        let utente = Client::new(config::user_port());
        assert!(utente.caricati().unwrap().is_empty());
        let server = ServerProva::avvia(VARIANTI[1]).unwrap();
        let c = server.client;
        let model = c
            .modelli()
            .unwrap()
            .into_iter()
            .map(|(name, _)| name)
            .find(|name| verifica_modello(c, name).is_ok())
            .expect("install at least one local chat model");
        let m = verifica_modello(c, &model).unwrap();
        let mut p = Parametri::per_modello(&m);
        p.temperatura = 0.;
        let mut messaggi =
            vec![json!({"role":"user","content":"What is 17+26? Reply with the number only."})];
        let testo = std::cell::RefCell::new(String::new());
        let prima = Operazione::Chat(p.richiesta(&m.nome, messaggi.clone()), Stop::default());
        let esito = esegui(c, prima, |e| {
            if let Evento::Testo(t) = e {
                testo.borrow_mut().push_str(&t)
            }
        })
        .unwrap();
        let Risultato::Chat(metriche) = esito else {
            panic!()
        };
        assert!(testo.borrow().contains("43"));
        assert!(metriche.token.is_some());
        assert_eq!(c.caricati().unwrap().len(), 1);
        messaggi.push(json!({"role":"assistant","content":testo.into_inner()}));
        messaggi.push(json!({"role":"user","content":"List the numbers from 1 to 100."}));
        let stop = Stop::default();
        let seconda = Operazione::Chat(p.richiesta(&m.nome, messaggi), stop.clone());
        let esito = esegui(c, seconda, |e| {
            if let Evento::Testo(_) = e {
                stop.interrompi()
            }
        })
        .unwrap();
        assert!(matches!(esito, Risultato::Stop));
        esegui(c, Operazione::Scarica, |_| {}).unwrap();
        assert!(c.caricati().unwrap().is_empty());
        assert!(utente.caricati().unwrap().is_empty());
    }

    #[test]
    fn metriche_solo_dal_server() {
        let fine = json!({"created_at":"2026-01-02T18:12:10.123Z", "total_duration":3_050_000_000u64, "eval_count": 8, "eval_duration": 2_000_000_000});
        let m = Metriche::leggi(&fine, Some("2026-01-02T18:12:08.123000000Z"));
        assert_eq!(m.pillola(), "4.0 tok/s · 8 tok · 1050 ms TTFT");
        assert_eq!(Metriche::leggi(&Value::Null, None).pillola(), "");
        assert_eq!(
            Metriche::leggi(&fine, Some("2026-01-01T18:12:10Z")).ttft_ms,
            None
        );
    }

    #[test]
    fn contesto_attivo_distinto_dalla_capacita_del_modello() {
        let catalogo = modelli(json!({"models":[{
            "name":"local-optimized", "size":3074409575_u64,
            "details":{"context_length":262144,"quantization_level":"Q4_K_M"}
        }]}));
        let ram = modelli(json!({"models":[{
            "name":"local-optimized", "size":3500000000_u64, "context_length":4096
        }]}));
        assert_eq!(catalogo[0].quant, "Q4_K_M");
        assert_eq!(catalogo[0].contesto, None);
        assert_eq!(ram[0].contesto, Some(4096));
        assert_ne!(ram[0].peso, catalogo[0].peso);
        let mut stato = Stato {
            disco: catalogo,
            caricati: ram,
            ..Default::default()
        };
        assert_eq!(stato.extra_ram(), Some(425590425));
        stato.caricati[0].peso = 1;
        assert_eq!(stato.extra_ram(), None);
        stato.caricati.clear();
        assert_eq!(stato.extra_ram(), None);
    }

    #[test]
    fn profilo_e_opzioni_coerenti_con_la_misura_salvata() {
        let misurato: Value =
            serde_json::from_str(include_str!("../../../tests/fixtures/legacy-profile.json"))
                .unwrap();
        assert_eq!(misurato["modello"], "example/legacy-model:q4");
        assert_eq!(misurato["guadagno_confermato"], true);
        let saved = ottimizza::saved_config("example/legacy-model:q4");
        if let Some(conf) = saved {
            let p = Parametri::iniziali("example/legacy-model:q4");
            assert_eq!(p.conf.batch, conf.batch);
            assert_eq!(p.conf.contesto, conf.contesto);
            assert_eq!(p.conf.thread, conf.thread.min(thread_disponibili()));
        }
        let richiesta = Parametri::iniziali("any-model").richiesta("any-model", vec![]);
        assert_eq!(richiesta["options"]["num_gpu"], 0);
        assert_eq!(richiesta["stream"], true);
        assert_eq!(profilo("local-optimized:latest"), Some("Optimized"));
        assert_eq!(profilo("locale-ottimizzato:latest"), Some("Optimized"));
        assert_eq!(profilo("altro"), None);
    }

    #[test]
    fn usa_parametri_installati_per_alias() {
        let list = modelli(json!({"models":[{
            "name":"locale-ottimizzato:latest","size":1000,"capabilities":["completion"],
            "parameters":"num_batch  256\nnum_ctx 2048\nnum_thread     6\n"
        }]}));
        assert_eq!(list[0].installata.unwrap().thread, 6);
        let p = Parametri::da_profilo(list[0].installata);
        let options = &p.richiesta(&list[0].nome, vec![])["options"];
        assert_eq!(options["num_thread"], 6.min(thread_disponibili()));
        assert_eq!(options["num_batch"], 256);
        assert_eq!(options["num_ctx"], 2048);
    }
}
