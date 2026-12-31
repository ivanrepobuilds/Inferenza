//! Prova testuale nella VM Colab con protocollo, verifica del file e porte condivisi.
mod gpu;
#[path = "../../src/integrita.rs"]
mod integrita;
#[path = "../../src/porte.rs"]
mod porte;
#[path = "../../src/protocollo.rs"]
mod protocollo;

use protocollo::{conferma, corretta, mediana, prompt, secondi, velocita, DOMANDE};
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn host() -> String {
    format!("127.0.0.1:{}", porte::test_port())
}
const MODELLO: &str = "inferenza-qwen";
const GGUF: &str = "423f10b6ec2d99c3378143d7cd3b80eb4887b3ed92103103ac59173b404f4f7c";
const VERSIONE: &str = "0.40.26";
const RIPETIZIONI: usize = 3;
type Esito<T> = Result<T, String>;

fn errore(e: std::io::Error) -> String {
    e.to_string()
}

// curl legge il JSON da stdin. Le risposte del modello non vengono mai
// interpolate in comandi e non sono riportate nel file dei risultati.
fn api(percorso: &str, corpo: Option<Value>) -> Esito<Value> {
    let mut cmd = Command::new("curl");
    cmd.args([
        "-q",
        "--noproxy",
        "*",
        "-sS",
        "--connect-timeout",
        "2",
        "--max-time",
        "240",
        "--fail-with-body",
    ])
    .arg(format!("http://{}/api/{percorso}", host()))
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    if corpo.is_some() {
        cmd.args([
            "-H",
            "Content-Type: application/json",
            "--data-binary",
            "@-",
        ])
        .stdin(Stdio::piped());
    }
    let mut processo = cmd.spawn().map_err(errore)?;
    let invio = if let Some(v) = corpo {
        processo
            .stdin
            .take()
            .unwrap()
            .write_all(v.to_string().as_bytes())
    } else {
        Ok(())
    };
    let out = processo.wait_with_output().map_err(errore)?;
    invio.map_err(errore)?;
    if !out.status.success() {
        return Err(format!(
            "Ollama /{percorso} · {} {}",
            String::from_utf8_lossy(&out.stderr),
            String::from_utf8_lossy(&out.stdout)
                .chars()
                .take(400)
                .collect::<String>()
        ));
    }
    let v: Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("Risposta /{percorso} non valida. {e}"))?;
    if let Some(e) = v["error"].as_str() {
        return Err(e.into());
    }
    Ok(v)
}

fn comando() -> Esito<Command> {
    let mut cmd = Command::new("./runtime/bin/ollama");
    cmd.env("OLLAMA_HOST", host())
        .env(
            "OLLAMA_MODELS",
            std::env::current_dir().map_err(errore)?.join("modelli"),
        )
        .env("OLLAMA_MAX_LOADED_MODELS", "1")
        .env("OLLAMA_NUM_PARALLEL", "1")
        .env("OLLAMA_NO_CLOUD", "1")
        .env("OLLAMA_FLASH_ATTENTION", "1")
        .env("OLLAMA_KV_CACHE_TYPE", "f16")
        .env("NO_PROXY", "127.0.0.1,localhost")
        .env("no_proxy", "127.0.0.1,localhost");
    Ok(cmd)
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            if let Ok(false) = vuoto() {
                let _ = scarica();
            }
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

fn vuoto() -> Esito<bool> {
    let v = api("ps", None)?;
    v["models"]
        .as_array()
        .map(Vec::is_empty)
        .ok_or("Elenco dei modelli in memoria non valido.".into())
}

fn scarica() -> Esito<()> {
    api(
        "generate",
        Some(json!({"model":MODELLO,"keep_alive":0,"stream":false})),
    )?;
    for _ in 0..100 {
        if vuoto()? {
            return Ok(());
        }
        sleep(Duration::from_millis(200));
    }
    Err("Il modello precedente è ancora caricato.".into())
}

fn avvia(g: &gpu::Gpu) -> Esito<Server> {
    for porta in [porte::user_port(), porte::test_port()] {
        drop(
            TcpListener::bind((Ipv4Addr::LOCALHOST, porta))
                .map_err(|_| format!("Porta {porta} già occupata. Usa un runtime Colab libero."))?,
        );
    }
    let log = fs::File::create("ollama.log").map_err(errore)?;
    let mut server = Server(
        comando()?
            .arg("serve")
            .env("CUDA_VISIBLE_DEVICES", &g.uuid)
            .stdout(Stdio::from(log.try_clone().map_err(errore)?))
            .stderr(Stdio::from(log))
            .spawn()
            .map_err(errore)?,
    );
    let inizio = Instant::now();
    loop {
        if server.0.try_wait().map_err(errore)?.is_some()
            || inizio.elapsed() > Duration::from_secs(60)
        {
            return Err(
                "Avvio di Ollama non riuscito. Controlla /content/inferenza-lab/ollama.log.".into(),
            );
        }
        if let Ok(v) = api("version", None) {
            if v["version"] != VERSIONE {
                return Err(format!("Versione Ollama inattesa. Richiesta {VERSIONE}."));
            }
            break;
        }
        sleep(Duration::from_millis(300));
    }
    if !vuoto()? {
        return Err("Server di prova già impegnato.".into());
    }
    println!("Importo il GGUF verificato nel server locale di prova.");
    fs::write("Modelfile", "FROM ./qwen.gguf\n").map_err(errore)?;
    let out = comando()?
        .args(["create", MODELLO, "-f", "Modelfile"])
        .output()
        .map_err(errore)?;
    if !out.status.success() {
        return Err(format!(
            "Importazione fallita. {}",
            String::from_utf8_lossy(&out.stderr)
                .chars()
                .rev()
                .take(550)
                .collect::<String>()
                .chars()
                .rev()
                .collect::<String>()
        ));
    }
    Ok(server)
}

fn opzioni(batch: u32, massimo: u32) -> Value {
    json!({"num_ctx":4096,"num_thread":2,"num_batch":batch,"num_predict":massimo,
           "temperature":0,"seed":42})
}

fn genera(testo: &str, batch: u32, massimo: u32) -> Esito<Value> {
    // La scelta dei layer spetta a Ollama. /api/ps deve confermare la VRAM.
    let v = api(
        "generate",
        Some(json!({"model":MODELLO,"prompt":testo,"stream":false,
       "think":false,"keep_alive":"5m","options":opzioni(batch,massimo)})),
    )?;
    if v["done"] != true || v["response"].as_str().is_none() {
        return Err("Generazione interrotta o priva del campo di risposta.".into());
    }
    Ok(v)
}

#[derive(Default)]
struct Serie {
    letture: Vec<f64>,
    scritture: Vec<f64>,
    campioni: Vec<Value>,
    punteggi: Vec<usize>,
    vram: u64,
}

impl Serie {
    fn registra(&mut self, v: &Value, turno: usize, vram: u64) -> Esito<()> {
        let l = velocita(v, "prompt_eval_count", "prompt_eval_duration")?;
        let s = velocita(v, "eval_count", "eval_duration")?;
        self.letture.push(l);
        self.scritture.push(s);
        self.vram = self.vram.max(vram);
        self.campioni
            .push(json!({"turno":turno,"lettura_tok_s":l,"scrittura_tok_s":s,
            "token_input":v["prompt_eval_count"],"token_output":v["eval_count"],
            "lettura_ns":v["prompt_eval_duration"],"scrittura_ns":v["eval_duration"],
            "vram_byte":vram}));
        Ok(())
    }

    fn turno(&mut self, batch: u32, turno: usize) -> Esito<()> {
        if !vuoto()? {
            return Err("È rimasto un modello in memoria.".into());
        }
        println!("Turno {turno} · batch {batch} · riscaldamento");
        genera("Ciao", batch, 1)?;
        let vram = gpu::verifica(&api("ps", None)?, MODELLO)?;
        println!("VRAM modello rilevata {:.0} MiB", vram as f64 / 1048576.);
        for i in 0..RIPETIZIONI {
            let identificatore = format!("{}-inferenza-2026", turno * 10 + i);
            let v = genera(&prompt(&identificatore), batch, 48)?;
            let vram = gpu::verifica(&api("ps", None)?, MODELLO)?;
            self.registra(&v, turno, vram)?;
            println!(
                "  Prova {} di {RIPETIZIONI} · lettura {:.1} · scrittura {:.1} tok/s",
                i + 1,
                self.letture.last().unwrap(),
                self.scritture.last().unwrap()
            );
        }
        let mut punti = 0;
        for &(domanda, attesa) in DOMANDE {
            let v = genera(domanda, batch, 24)?;
            let risposta = v["response"].as_str().unwrap_or_default();
            if corretta(risposta, attesa) {
                punti += 1;
            }
        }
        gpu::verifica(&api("ps", None)?, MODELLO)?;
        self.punteggi.push(punti);
        println!(
            "  Qualità {punti}/{} · scarico dalla memoria",
            DOMANDE.len()
        );
        scarica()
    }

    fn riepilogo(&mut self, batch: u32) -> Esito<(Value, f64, (usize, usize))> {
        if self.punteggi.is_empty() || self.letture.len() != RIPETIZIONI * self.punteggi.len() {
            return Err("Serie incompleta.".into());
        }
        let l = mediana(&mut self.letture);
        let s = mediana(&mut self.scritture);
        let sec = secondi(l, s);
        let q = (
            self.punteggi.iter().sum::<usize>(),
            self.punteggi.len() * DOMANDE.len(),
        );
        println!("Batch {batch} · lettura {l:.2} tok/s · scrittura {s:.2} tok/s · richiesta tipo {sec:.2} s · qualità {}/{}",q.0,q.1);
        Ok((
            json!({"batch":batch,"lettura_tok_s":l,"scrittura_tok_s":s,"secondi_stimati_512_128":sec,
           "vram_modello_byte_max_campionata":self.vram,"corrette":q.0,"totale":q.1,"qualita_per_turno":self.punteggi,"campioni":self.campioni}),
            sec,
            q,
        ))
    }
}

fn verifica_gguf(path: &Path) -> Esito<String> {
    let hash = integrita::sha256(path)?;
    if hash != GGUF {
        return Err(format!(
            "GGUF diverso dal modello previsto. SHA-256 rilevato {hash}, atteso {GGUF}."
        ));
    }
    Ok(hash)
}

fn misura(confronto: bool) -> Esito<Value> {
    porte::validate_ports()?;
    let hash = verifica_gguf(Path::new("qwen.gguf"))?;
    let g = gpu::rileva()?;
    println!("{} · {} MiB · driver {}", g.nome, g.mib, g.driver);
    let _server = avvia(&g)?;
    let mut a = Serie::default();
    let mut b = Serie::default();
    a.turno(512, 1)?;
    if confronto {
        b.turno(1024, 2)?;
        b.turno(1024, 3)?;
        a.turno(512, 4)?;
    }
    let (base, t0, q0) = a.riepilogo(512)?;
    let mut dati = json!({"schema":"inferenza-gpu-v1","gpu":g.nome,"driver":g.driver,"memoria_gpu_mib":g.mib,
        "ollama":VERSIONE,"modello":"Huihui-Qwen3.5-4B-abliterated.Q4_K_M.gguf","sha256":hash,
        "modalita":if confronto{"ABBA"}else{"rapida"},"opzioni_base":opzioni(512,48),
        "flash_attention_richiesta":true,"kv_richiesta":"f16","base":base});
    if confronto {
        let (candidato, t1, q1) = b.riepilogo(1024)?;
        let riduzione = 100. * (1. - t1 / t0);
        let ok = conferma(t0, t1, q0, q1);
        println!(
            "Riduzione del tempo stimato {riduzione:.2}% · {}",
            if ok {
                "guadagno confermato"
            } else {
                "nessun guadagno confermato"
            }
        );
        dati["candidato"] = candidato;
        dati["riduzione_percento"] = json!(riduzione);
        dati["guadagno_confermato"] = json!(ok);
    }
    Ok(dati)
}

fn esegui() -> Esito<()> {
    let mut args = std::env::args_os().skip(1);
    let confronto = match args.next().as_deref().and_then(|s| s.to_str()) {
        Some("verifica") => {
            let file = args.next().unwrap_or_else(|| "qwen.gguf".into());
            println!(
                "GGUF verificato, SHA-256 {}",
                verifica_gguf(Path::new(&file))?
            );
            return Ok(());
        }
        Some("prova") => false,
        Some("confronto") => true,
        _ => return Err("Usa verifica [file], prova o confronto.".into()),
    };
    let dati = misura(confronto)?;
    let epoca = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_millis();
    let file = Path::new("/content").join(format!("inferenza-{epoca}.json"));
    fs::write(
        &file,
        serde_json::to_vec_pretty(&dati).map_err(|e| e.to_string())?,
    )
    .map_err(errore)?;
    println!(
        "Scarica {} dal pannello File prima di cambiare runtime.",
        file.display()
    );
    Ok(())
}

fn main() {
    if let Err(e) = esegui() {
        eprintln!("Prova interrotta. {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rifiuta_file_diverso_prima_di_avviare_il_motore() {
        let errore = verifica_gguf(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("Cargo.toml")
                .as_path(),
        )
        .unwrap_err();
        assert!(errore.contains("GGUF diverso") && errore.contains(GGUF));
    }
    #[test]
    fn opzioni_non_forzano_la_cpu() {
        let o = opzioni(512, 48);
        assert!(o.get("num_gpu").is_none());
        assert_eq!(o["num_ctx"], 4096);
        assert_eq!(o["seed"], 42);
    }
    #[test]
    fn serie_non_accetta_zero_o_dati_incompleti() {
        let mut s = Serie::default();
        assert!(s.riepilogo(512).is_err());
        assert!(s.registra(&json!({}), 1, 100).is_err());
        for durata in [2, 1, 3] {
            let v = json!({"prompt_eval_count":200,"prompt_eval_duration":durata*1000000000u64,"eval_count":20,"eval_duration":durata*1000000000u64});
            s.registra(&v, 1, 100).unwrap();
        }
        assert!(s.riepilogo(512).is_err());
        s.punteggi.push(6);
        let (d, _, q) = s.riepilogo(512).unwrap();
        assert_eq!(d["scrittura_tok_s"], 10.);
        assert_eq!(q, (6, 8));
    }
    #[test]
    fn conferma_richiede_qualita_e_tempo() {
        assert!(!conferma(100., 97., (7, 8), (7, 8)));
        assert!(!conferma(100., 90., (7, 8), (6, 8)));
        assert!(conferma(100., 96., (7, 8), (7, 8)));
    }
}
