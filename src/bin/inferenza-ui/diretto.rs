//! Adattatore per llama-server. Il percorso dell'eseguibile è determinato
//! dall'installazione o dall'utente, mai dal GGUF o dal testo generato.
use super::{
    archivio::{self, FileGguf},
    catalogo::Modello,
    motore::{Evento, Metriche, Parametri, Risultato},
};
use ottimizzatore::{
    config,
    ollama::{Client, Stop},
    sistema,
};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Read},
    os::windows::io::AsRawHandle,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    thread,
    time::{Duration, Instant},
};

use ottimizzatore::llama::{comando, new_key as chiave_temporanea};
#[repr(C)]
#[derive(Default)]
struct Contatori {
    dimensione: u32,
    page_faults: u32,
    picco: usize,
    residente: usize,
    altri: [usize; 6],
}

#[link(name = "kernel32")]
extern "system" {
    fn K32GetProcessMemoryInfo(
        processo: *mut std::ffi::c_void,
        info: *mut Contatori,
        dimensione: u32,
    ) -> i32;
}

fn memoria(processo: &Child) -> Option<u64> {
    let mut dati = Contatori {
        dimensione: size_of::<Contatori>() as u32,
        ..Default::default()
    };
    // SAFETY: l'handle appartiene al figlio ancora vivo, dati segue il layout
    // di PROCESS_MEMORY_COUNTERS e resta valido per la durata della chiamata.
    let ok =
        unsafe { K32GetProcessMemoryInfo(processo.as_raw_handle(), &mut dati, dati.dimensione) };
    (ok != 0).then_some(dati.residente as u64)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dispositivo {
    pub id: String,
    pub nome: String,
}

impl Dispositivo {
    pub fn npu(&self) -> bool {
        let descrizione = format!("{} {}", self.id, self.nome).to_ascii_lowercase();
        ["npu", "hexagon", "neural processing unit"]
            .iter()
            .any(|k| descrizione.contains(k))
    }
}

/// llama.cpp conta anche lo strato di output. Con tutti i blocchi del GGUF
/// si passa `all`, così non resta un numero fisso tipo 99.
pub(super) fn massimo_strati(blocchi: Option<u64>) -> u32 {
    blocchi
        .and_then(|n| u32::try_from(n.saturating_add(1)).ok())
        .filter(|&n| n > 1)
        .unwrap_or(128)
}

pub(super) fn gpu_layers(dispositivo: bool, strati: u32, blocchi: Option<u64>) -> String {
    if !dispositivo {
        "0".into()
    } else if blocchi.is_some() && strati >= massimo_strati(blocchi) {
        "all".into()
    } else {
        strati.to_string()
    }
}

fn dispositivi(elenco: &str) -> Vec<Dispositivo> {
    let mut dispositivi = Vec::new();
    let mut sezione = false;
    for riga in elenco.lines().map(str::trim) {
        if riga == "Available devices:" {
            sezione = true;
            continue;
        }
        let Some((id, descrizione)) = riga.split_once(": ") else {
            continue;
        };
        if !sezione
            || id.is_empty()
            || id.eq_ignore_ascii_case("cpu")
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        {
            continue;
        }
        let nome = descrizione
            .rsplit_once(" (")
            .filter(|(_, s)| s.contains("MiB"))
            .map_or(descrizione, |(s, _)| s);
        dispositivi.push(Dispositivo {
            id: id.into(),
            nome: nome.into(),
        });
    }
    dispositivi
}

fn percorso() -> Result<PathBuf, String> {
    config::llama_server()
}

struct Processo(ottimizzatore::guard::Guarded);

fn rileva(exe: &Path) -> Result<Vec<Dispositivo>, String> {
    let mut processo = Processo(ottimizzatore::guard::spawn(
        comando(exe, true)?
            .arg("--list-devices")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
    )?);
    fn leggi(mut flusso: impl Read + Send + 'static) -> thread::JoinHandle<String> {
        thread::spawn(move || {
            let mut s = String::new();
            let _ = flusso.read_to_string(&mut s);
            s
        })
    }
    let out = leggi(processo.0.stdout.take().unwrap());
    let err = leggi(processo.0.stderr.take().unwrap());
    let inizio = Instant::now();
    loop {
        if let Some(esito) = processo.0.try_wait().map_err(|e| e.to_string())? {
            if !esito.success() {
                return Err(format!("Accelerator check failed ({esito})"));
            }
            let elenco = out.join().unwrap_or_default() + "\n" + &err.join().unwrap_or_default();
            if !elenco.contains("Available devices:") {
                return Err("Device list is unavailable".into());
            }
            return Ok(dispositivi(&elenco));
        }
        if inizio.elapsed() > Duration::from_secs(15) {
            return Err("Timed out while searching for accelerators".into());
        }
        thread::sleep(Duration::from_millis(100));
    }
}

#[derive(Default)]
pub struct Catalogo {
    pub errore: Option<String>,
    pub dispositivi: Vec<Dispositivo>,
    pub disco: Vec<Modello>,
    file: Vec<FileGguf>,
    exe: Option<PathBuf>,
}

impl Catalogo {
    pub fn leggi() -> Self {
        let reservation = sistema::Turno::acquisisci().ok();
        Self::scan(reservation.as_ref())
    }

    fn scan(reservation: Option<&sistema::Turno>) -> Self {
        let mut c = Self::default();
        match percorso() {
            Ok(exe) => {
                match reservation
                    .ok_or_else(|| "Device discovery deferred while the engine is busy".to_string())
                    .and_then(|_| rileva(&exe))
                {
                    Ok(d) => c.dispositivi = d,
                    Err(e) => c.errore = Some(e),
                }
                c.exe = Some(exe);
            }
            Err(e) => c.errore = Some(e),
        }
        c.file = archivio::elenco();
        c.disco = c
            .file
            .iter()
            .map(|f| Modello {
                nome: f.nome.clone(),
                peso: f.peso,
                quant: f.quant.clone(),
                massimo: f.massimo,
                blocchi: f.blocchi,
                ..Default::default()
            })
            .collect();
        c
    }
    pub fn disponibile(&self) -> bool {
        self.exe.is_some()
    }

    pub fn prepara(
        &self,
        nome: &str,
        param: Parametri,
        dispositivo: Option<&Dispositivo>,
        strati: u32,
        messaggi: Vec<Value>,
    ) -> Option<Richiesta> {
        Some(Richiesta {
            exe: self.exe.clone()?,
            file: self.file.iter().find(|f| f.nome == nome)?.clone(),
            dispositivo: dispositivo.cloned(),
            strati,
            param,
            messaggi,
        })
    }
}

pub struct Richiesta {
    exe: PathBuf,
    file: FileGguf,
    dispositivo: Option<Dispositivo>,
    strati: u32,
    param: Parametri,
    messaggi: Vec<Value>,
}

impl Richiesta {
    fn avvia(&self, chiave: [u8; 16]) -> Result<Processo, String> {
        let p = self.param.conf;
        let dev = self.dispositivo.as_ref().map_or("none", |d| d.id.as_str());
        let strati = gpu_layers(self.dispositivo.is_some(), self.strati, self.file.blocchi);
        let mut cmd = comando(&self.exe, dev.starts_with("Vulkan"))?;
        cmd.env(
            "LLAMA_API_KEY",
            format!("{:032x}", u128::from_be_bytes(chiave)),
        )
        .env("LLAMA_ARG_CORS_ORIGINS", "localhost");
        cmd.args(["--host", "127.0.0.1", "--port"])
            .arg(config::test_port().to_string())
            .args([
                "--offline",
                "--no-webui",
                "--no-warmup",
                "--parallel",
                "1",
                "--model",
            ])
            .arg(&self.file.percorso)
            .arg("--ctx-size")
            .arg(p.contesto.to_string())
            .arg("--threads")
            .arg(p.thread.to_string())
            .arg("--batch-size")
            .arg(p.batch.to_string())
            .args(["--device", dev, "--gpu-layers"])
            .arg(strati);
        ottimizzatore::guard::spawn(cmd.stdout(Stdio::null()).stderr(Stdio::piped()))
            .map(Processo)
            .map_err(|e| format!("Failed to start llama.cpp. {e}"))
    }

    pub fn esegui(mut self, stop: &Stop, invia: impl Fn(Evento)) -> Result<Risultato, String> {
        let inizio = Instant::now();
        if stop.interrotto() {
            return Ok(Risultato::Stop);
        }
        let peso = self
            .file
            .percorso
            .metadata()
            .map_err(|e| format!("GGUF is not accessible. {e}"))?
            .len();
        if peso != self.file.peso {
            return Err("GGUF file changed. Refresh the catalog.".into());
        }
        if sistema::memoria()?.disponibile < peso {
            return Err("Insufficient RAM to load the GGUF file.".into());
        }
        let mut testo = false;
        let esito = self.genera(stop, inizio, |e| {
            if matches!(e, Evento::Testo(_)) {
                testo = true
            }
            invia(e)
        });
        if let (Err(errore), Some(dev)) = (&esito, self.dispositivo.take()) {
            // genera ha già distrutto il processo e atteso l'uscita.
            // Non duplicare prompt già parzialmente restituiti.
            if !testo && !stop.interrotto() {
                invia(Evento::Ripiego(format!(
                    "{} unavailable. Falling back to CPU. {errore}",
                    dev.id
                )));
                if sistema::memoria()?.disponibile < peso {
                    return Err("Insufficient RAM to retry on CPU.".into());
                }
                return self.genera(stop, inizio, invia);
            }
        }
        esito
    }

    fn genera(
        &self,
        stop: &Stop,
        inizio: Instant,
        mut invia: impl FnMut(Evento),
    ) -> Result<Risultato, String> {
        if stop.interrotto() {
            return Ok(Risultato::Stop);
        }
        invia(Evento::Passo("Loading GGUF".into()));
        let chiave = chiave_temporanea()?;
        let mut processo = self.avvia(chiave)?;
        let log = processo.0.stderr.take().unwrap();
        // Drena il flusso evitando di conservare prompt o risposte.
        let diagnostica = thread::spawn(move || {
            let mut errore = String::new();
            for riga in BufReader::new(log).lines().map_while(Result::ok) {
                let minuscolo = riga.to_ascii_lowercase();
                if minuscolo.contains("error")
                    || minuscolo.contains("failed")
                    || minuscolo.contains("invalid")
                {
                    errore = if minuscolo.contains("invalid queue") {
                        "Vulkan invalid queue".into()
                    } else {
                        "Engine reported a load or device error".into()
                    };
                }
            }
            errore
        });
        let client = Client::figlio_privato(processo.0.id(), chiave);
        let avvio = Instant::now();
        loop {
            if stop.interrotto() {
                return Ok(Risultato::Stop);
            }
            if let Some(esito) = processo.0.try_wait().map_err(|e| e.to_string())? {
                return Err(format!(
                    "llama.cpp exited ({esito}). {}",
                    diagnostica.join().unwrap_or_default()
                ));
            }
            match client.salute() {
                Ok(()) => break,
                Err(e) if avvio.elapsed() > Duration::from_secs(120) => {
                    return Err(format!("GGUF load timed out. {e}"))
                }
                Err(_) => thread::sleep(Duration::from_millis(120)),
            }
        }
        invia(Evento::Passo("GGUF loaded · generating".into()));
        invia(Evento::RamLlama(memoria(&processo.0)));
        let mut campione = Instant::now();
        let corpo = json!({
            "model":"local","messages":self.messaggi,
            "stream":true, "stream_options":{"include_usage":true},
            "chat_template_kwargs":{"enable_thinking":false},
            "temperature":self.param.temperatura,
        });
        let mut primo = None;
        let risposta = client.chat_llama(&corpo, stop, |testo| {
            primo.get_or_insert_with(|| inizio.elapsed().as_millis() as u64);
            if campione.elapsed() >= Duration::from_secs(1) {
                invia(Evento::RamLlama(memoria(&processo.0)));
                campione = Instant::now();
            }
            invia(Evento::Testo(testo.to_owned()));
        });
        if stop.interrotto() {
            return Ok(Risultato::Stop);
        }
        let v = risposta?;
        if primo.is_none() {
            return Err(
                "llama.cpp produced no text. Check that the model is compatible with chat.".into(),
            );
        }
        Ok(Risultato::Chat(Metriche {
            token: v["usage"]["completion_tokens"]
                .as_u64()
                .or_else(|| v["timings"]["predicted_n"].as_u64()),
            velocita: v["timings"]["predicted_per_second"]
                .as_f64()
                .filter(|v| v.is_finite() && *v > 0.),
            ttft_ms: primo,
            prompt: v["usage"]["prompt_tokens"].as_u64(),
            diretto: true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gguf_suggestion_never_borrows_ollama_memory() {
        use crate::{App, Canali};
        use eframe::egui::{Color32, ColorImage, Context, TextureOptions};
        let logo = Context::default().load_texture(
            "test",
            ColorImage::filled([1, 1], Color32::WHITE),
            TextureOptions::LINEAR,
        );
        let mut app = App::con_canali(
            config::test_port(),
            logo,
            Canali {
                lavori: std::sync::mpsc::channel().0,
                eventi: std::sync::mpsc::channel().1,
            },
        );
        app.gguf = true;
        app.stato.ram = Some(sistema::Memoria {
            totale: 10 << 30,
            disponibile: 1 << 30,
        });
        app.stato.caricati.push(Modello {
            nome: "resident".into(),
            peso: 4 << 30,
            ..Default::default()
        });
        app.catalogo = Some(Catalogo {
            exe: Some("example.exe".into()),
            disco: vec![Modello {
                nome: "candidate".into(),
                peso: 3 << 30,
                ..Default::default()
            }],
            ..Default::default()
        });
        app.suggerisci();
        assert_eq!(app.motivazione, "No model fits the free RAM");
        app.stato.caricati.clear();
        app.stato.ram.as_mut().unwrap().disponibile = 5 << 30;
        app.suggerisci();
        assert_eq!(app.modello, "candidate");
    }

    #[test]
    #[ignore = "Requires a real GGUF, llama-server, and a free test port"]
    fn chat_reale_gguf() {
        let _turno = sistema::Turno::acquisisci().unwrap();
        let utente = Client::new(config::user_port());
        assert!(utente.caricati().unwrap().is_empty());
        let libera = || {
            std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, config::test_port()))
                .is_ok()
        };
        assert!(libera());
        let c = Catalogo::scan(Some(&_turno));
        eprintln!("{:?} {:?} {:?}", c.disco, c.dispositivi, c.errore);
        let modello = &c.disco[0];
        let dev = std::env::var("INFERENZA_TEST_DEVICE")
            .ok()
            .map(|id| c.dispositivi.iter().find(|d| d.id == id).unwrap());
        let mut p = Parametri::iniziali(&modello.nome);
        p.temperatura = 0.;
        p.conf.contesto = 2048;
        let strati = std::env::var("INFERENZA_TEST_STRATI")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(4);
        let r = c
            .prepara(
                &modello.nome,
                p,
                dev,
                strati,
                vec![json!({"role":"user","content":"What is 17+26? Reply with the number only."})],
            )
            .unwrap();
        let testo = std::cell::RefCell::new(String::new());
        let ripiego = std::cell::RefCell::new(false);
        let stop = Stop::default();
        let interrompi = std::env::var_os("INFERENZA_TEST_STOP").is_some();
        let esito = r
            .esegui(&stop, |e| match e {
                Evento::Testo(t) => {
                    testo.borrow_mut().push_str(&t);
                    if interrompi {
                        stop.interrompi()
                    }
                }
                Evento::Passo(p) => eprintln!("{p}"),
                Evento::Ripiego(e) => {
                    *ripiego.borrow_mut() = true;
                    eprintln!("{e}")
                }
                Evento::RamLlama(n) => {
                    eprintln!("RAM processo {n:?}");
                    assert!(n.is_some_and(|n| n > 0));
                }
                _ => {}
            })
            .unwrap();
        assert!(libera());
        if interrompi {
            assert!(matches!(esito, Risultato::Stop));
            return;
        }
        if dev.is_some() {
            assert!(
                !*ripiego.borrow(),
                "When a device is requested the test must not fall back to CPU: see the fallback log above."
            );
        }
        let Risultato::Chat(m) = esito else { panic!() };
        eprintln!("Text {:?} · metrics {m:?}", testo.borrow());
        assert!(testo.borrow().contains("43"));
        assert!(m.token.is_some() && m.ttft_ms.is_some());
    }
    #[test]
    fn dispositivi_registrati_senza_ram_video_presunta() {
        let d=dispositivi("driver: inizializzazione\nAvailable devices:\n Vulkan0: AMD Radeon(TM) Vega 8 Graphics (6875 MiB, 6531 MiB free)\n NPU0: Neural Processing Unit (1024 MiB)\n --bad,x: esempio");
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].nome, "AMD Radeon(TM) Vega 8 Graphics");
        assert!(!d[0].npu());
        assert!(d[1].npu());
        assert!(dispositivi("Available devices:\n").is_empty());
    }

    #[test]
    fn gpu_layers_usa_all_quando_copre_il_modello() {
        assert_eq!(massimo_strati(Some(32)), 33);
        assert_eq!(gpu_layers(false, 33, Some(32)), "0");
        assert_eq!(gpu_layers(true, 33, Some(32)), "all");
        assert_eq!(gpu_layers(true, 16, Some(32)), "16");
        assert_eq!(gpu_layers(true, 4, None), "4");
        assert_eq!(gpu_layers(true, massimo_strati(None), None), "128");
    }
}
