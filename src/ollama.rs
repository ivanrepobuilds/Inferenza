//! Local HTTP client for Ollama and llama.cpp, plus an isolated test server.

use crate::config;
use serde_json::{json, Value};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

pub use crate::config::{test_port, user_port};
const INTERRUPTED: &str = "Generation interrupted";

pub fn stesso_modello(a: &str, b: &str) -> bool {
    a.strip_suffix(":latest").unwrap_or(a) == b.strip_suffix(":latest").unwrap_or(b)
}

/// Only an explicit HTTP response may authorize a retry.
/// A network or JSON error does not say whether the server already generated text.
#[derive(Debug)]
enum ErroreHttp {
    Stato(u16, String),
    Altro(String),
}

impl From<String> for ErroreHttp {
    fn from(motivo: String) -> Self {
        Self::Altro(motivo)
    }
}

impl From<&str> for ErroreHttp {
    fn from(motivo: &str) -> Self {
        Self::Altro(motivo.to_owned())
    }
}

impl From<ErroreHttp> for String {
    fn from(errore: ErroreHttp) -> Self {
        match errore {
            ErroreHttp::Stato(codice, motivo) => {
                format!("The local server responded {codice}: {motivo}")
            }
            ErroreHttp::Altro(motivo) => motivo,
        }
    }
}

/// One handle per request. The weak reference does not keep finished
/// connections alive if the UI still holds the Stop button.
#[derive(Clone, Default)]
pub struct Stop(Arc<Mutex<StatoStop>>);

#[derive(Default)]
struct StatoStop {
    interrotto: bool,
    connessione: Weak<TcpStream>,
}

impl Stop {
    pub fn interrompi(&self) {
        let connessione = {
            let mut stato = self.0.lock().unwrap();
            stato.interrotto = true;
            stato.connessione.upgrade()
        };
        if let Some(flusso) = connessione {
            let _ = flusso.shutdown(Shutdown::Both);
        }
    }

    pub fn interrotto(&self) -> bool {
        self.0.lock().unwrap().interrotto
    }

    fn registra(&self, flusso: &Arc<TcpStream>) -> Result<(), String> {
        let mut stato = self.0.lock().unwrap();
        if stato.interrotto {
            return Err(INTERRUPTED.into());
        }
        stato.connessione = Arc::downgrade(flusso);
        Ok(())
    }
}

/// Even if Winsock does not wake a pending read immediately on shutdown,
/// the worker stops without waiting for the first token.
struct LettoreChat<'a> {
    rete: &'a TcpStream,
    stop: &'a Stop,
}

impl Read for LettoreChat<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let inizio = Instant::now();
        while !self.stop.interrotto() {
            match self.rete.read(buffer) {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) && inizio.elapsed() < Duration::from_secs(900) => {}
                esito => return esito,
            }
        }
        Err(io::Error::other(INTERRUPTED))
    }
}

#[derive(Clone, Copy)]
pub struct Client {
    porta: u16,
    pid_prova: Option<u32>,
    chiave_llama: Option<[u8; 16]>,
}

impl Client {
    pub fn new(porta: u16) -> Self {
        Self {
            porta,
            pid_prova: None,
            chiave_llama: None,
        }
    }

    pub fn porta(&self) -> u16 {
        self.porta
    }

    /// The port must belong to the process started by this application.
    pub fn figlio(pid: u32) -> Self {
        Self {
            porta: test_port(),
            pid_prova: Some(pid),
            chiave_llama: None,
        }
    }

    pub fn figlio_privato(pid: u32, chiave: [u8; 16]) -> Self {
        Self {
            chiave_llama: Some(chiave),
            ..Self::figlio(pid)
        }
    }

    pub(crate) fn runtime(porta: u16, pid: u32, key: Option<[u8; 16]>) -> Self {
        Self {
            porta,
            pid_prova: Some(pid),
            chiave_llama: key,
        }
    }

    pub(crate) fn local(
        &self,
        path: &str,
        body: Option<&Value>,
        seconds: u64,
    ) -> Result<Value, String> {
        self.richiesta(
            if body.is_some() { "POST" } else { "GET" },
            path,
            body,
            Duration::from_secs(seconds),
        )
    }

    pub(crate) fn probe_json(
        &self,
        path: &str,
        body: Option<&Value>,
        seconds: u64,
    ) -> Result<(u16, Value), String> {
        let net = self.invia(
            if body.is_some() { "POST" } else { "GET" },
            path,
            body,
            Duration::from_secs(seconds),
            None,
        )?;
        let (status, content) = read_status(BufReader::new(&*net)).map_err(String::from)?;
        let mut bytes = Vec::new();
        content
            .take(4 * 1024 * 1024)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        Ok((
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        ))
    }

    pub(crate) fn rejects_chat(&self) -> bool {
        matches!(
            self.richiesta_http(
                "POST",
                "/v1/chat/completions",
                Some(&json!({})),
                Duration::from_secs(3)
            ),
            Err(ErroreHttp::Stato(401, _))
        )
    }

    fn autorizzazione(&self, metodo: &str, percorso: &str) -> String {
        let Some(chiave) = self.chiave_llama else {
            return String::new();
        };
        if self.porta == user_port()
            || self.porta == 0
            || self.pid_prova.is_none()
            || !matches!(
                (metodo, percorso),
                ("GET", "/health" | "/props" | "/v1/models" | "/slots")
                    | (
                        "POST",
                        "/v1/chat/completions" | "/tokenize" | "/apply-template"
                    )
            )
        {
            return String::new();
        }
        format!(
            "Authorization: Bearer {:032x}\r\n",
            u128::from_be_bytes(chiave)
        )
    }

    fn invia(
        &self,
        metodo: &str,
        percorso: &str,
        corpo: Option<&Value>,
        attesa: Duration,
        stop: Option<&Stop>,
    ) -> Result<Arc<TcpStream>, String> {
        if stop.is_some_and(Stop::interrotto) {
            return Err(INTERRUPTED.into());
        }
        let (servizio, http) = if percorso.starts_with("/api/") {
            ("Ollama", "HTTP/1.0")
        } else {
            ("llama.cpp", "HTTP/1.1")
        };
        let indirizzo = SocketAddr::from(([127, 0, 0, 1], self.porta));
        let rete = TcpStream::connect_timeout(&indirizzo, Duration::from_secs(2))
            .map_err(|e| format!("{servizio} is not responding on port {}: {e}", self.porta))?;
        if let Some(pid) = self.pid_prova {
            verifica_proprietario(pid, self.porta)?;
        }
        let rete = Arc::new(rete);
        if let Some(stop) = stop {
            stop.registra(&rete)?;
        }
        rete.set_read_timeout(Some(attesa))
            .and_then(|_| rete.set_write_timeout(Some(Duration::from_secs(10))))
            .map_err(|e| e.to_string())?;

        // PID verification happens before the key is composed and sent.
        let autorizzazione = self.autorizzazione(metodo, percorso);
        let dati = corpo.map(Value::to_string).unwrap_or_default();
        write!(
            &*rete,
            "{metodo} {percorso} {http}\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n{autorizzazione}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{dati}",
            self.porta,
            dati.len()
        )
        .map_err(|e| e.to_string())?;
        Ok(rete)
    }

    fn richiesta(
        &self,
        metodo: &str,
        percorso: &str,
        corpo: Option<&Value>,
        attesa: Duration,
    ) -> Result<Value, String> {
        self.richiesta_http(metodo, percorso, corpo, attesa)
            .map_err(String::from)
    }

    fn richiesta_http(
        &self,
        metodo: &str,
        percorso: &str,
        corpo: Option<&Value>,
        attesa: Duration,
    ) -> Result<Value, ErroreHttp> {
        let rete = self.invia(metodo, percorso, corpo, attesa, None)?;
        interpreta_risposta(BufReader::new(&*rete))
    }

    fn streaming(
        &self,
        percorso: &str,
        corpo: &Value,
        stop: &Stop,
        interpreta: impl FnOnce(BufReader<LettoreChat<'_>>) -> Result<Value, String>,
    ) -> Result<Value, String> {
        let rete = self.invia(
            "POST",
            percorso,
            Some(corpo),
            Duration::from_millis(150),
            Some(stop),
        )?;
        let lettore = BufReader::new(LettoreChat { rete: &rete, stop });
        let esito = interpreta(lettore);
        if stop.interrotto() {
            return Err(INTERRUPTED.into());
        }
        esito
    }

    /// Delivers text fragments with Ollama's original timestamp when present.
    /// Returns the final record with counters and durations.
    pub fn chat(
        &self,
        corpo: &Value,
        stop: &Stop,
        token: impl FnMut(&str, Option<&str>),
    ) -> Result<Value, String> {
        self.streaming("/api/chat", corpo, stop, |lettore| {
            interpreta_chat(lettore, stop, token)
        })
    }

    pub fn salute(&self) -> Result<(), String> {
        let v = self.richiesta("GET", "/health", None, Duration::from_secs(2))?;
        match v["status"].as_str() {
            Some("ok") => Ok(()),
            Some(stato) => Err(format!("llama.cpp is not ready: {stato}")),
            None => Err("llama.cpp status is missing".into()),
        }
    }

    /// Properties as returned by the server, without inferring hardware.
    pub fn dispositivi(&self) -> Result<Value, String> {
        self.richiesta("GET", "/props", None, Duration::from_secs(5))
    }

    /// Receives the full request, including stream and stream_options.
    /// Returns usage and timings only when the local server reports them.
    pub fn chat_llama(
        &self,
        corpo: &Value,
        stop: &Stop,
        token: impl FnMut(&str),
    ) -> Result<Value, String> {
        self.streaming("/v1/chat/completions", corpo, stop, |lettore| {
            interpreta_llama(lettore, stop, token)
        })
    }

    pub fn versione(&self) -> Result<String, String> {
        let v = self.richiesta("GET", "/api/version", None, Duration::from_secs(5))?;
        v["version"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| "Ollama version is missing".into())
    }

    pub fn tags(&self) -> Result<Value, String> {
        self.elenco("/api/tags")
    }

    pub fn dettagli(&self, nome: &str) -> Result<Value, String> {
        self.richiesta(
            "POST",
            "/api/show",
            Some(&json!({"model": nome})),
            Duration::from_secs(10),
        )
    }

    pub fn ps(&self) -> Result<Value, String> {
        self.elenco("/api/ps")
    }

    fn elenco(&self, percorso: &str) -> Result<Value, String> {
        let v = self.richiesta("GET", percorso, None, Duration::from_secs(10))?;
        verifica_elenco(&v)?;
        Ok(v)
    }

    /// Name and size in bytes of installed models.
    pub fn modelli(&self) -> Result<Vec<(String, u64)>, String> {
        Ok(dimensioni(&self.tags()?))
    }

    /// Name and memory used by loaded models.
    pub fn caricati(&self) -> Result<Vec<(String, u64)>, String> {
        Ok(dimensioni(&self.ps()?))
    }

    pub fn genera(&self, modello: &str, prompt: &str, opzioni: &Value) -> Result<Value, String> {
        let corpo = json!({
            "model": modello,
            "prompt": prompt,
            "stream": false,
            "think": false,
            "keep_alive": "5m",
            "options": opzioni,
        });
        genera_compatibile(corpo, |richiesta| {
            self.richiesta_http(
                "POST",
                "/api/generate",
                Some(richiesta),
                Duration::from_secs(900),
            )
        })
    }

    pub fn scarica_dalla_ram(&self, modello: &str) -> Result<(), String> {
        let corpo = json!({"model": modello, "keep_alive": 0, "stream": false});
        self.richiesta(
            "POST",
            "/api/generate",
            Some(&corpo),
            Duration::from_secs(60),
        )?;
        // Unload is asynchronous: wait until the model actually disappears.
        let inizio = Instant::now();
        while inizio.elapsed() < Duration::from_secs(20) {
            if !self
                .caricati()?
                .iter()
                .any(|(n, _)| stesso_modello(n, modello))
            {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(250));
        }
        Err("the model stayed loaded in memory".into())
    }

    pub fn crea(&self, nome: &str, base: &str, parametri: &Value) -> Result<(), String> {
        let corpo = json!({"model": nome, "from": base, "parameters": parametri, "stream": false});
        self.richiesta(
            "POST",
            "/api/create",
            Some(&corpo),
            Duration::from_secs(300),
        )
        .map(|_| ())
    }
}

fn rifiuta_think(motivo: &str) -> bool {
    let testo = motivo.to_ascii_lowercase().replace(['"', '\''], "");
    [
        "does not support think",
        "does not support disabling think",
        "thinking is not supported",
        "thinking not supported",
        "think is not supported",
        "thinking cannot be disabled",
        "cannot disable thinking",
        "think cannot be false",
        "think=false is not supported",
        "think value false is not supported",
        "think must be",
        "invalid think value",
        "invalid value for think",
        "unknown field think",
    ]
    .into_iter()
    .any(|frase| testo.contains(frase))
}

/// Keep think=false for reproducible measurements. If the model rejects
/// that field, change only that field and retry at most once.
fn genera_compatibile(
    mut corpo: Value,
    mut invia: impl FnMut(&Value) -> Result<Value, ErroreHttp>,
) -> Result<Value, String> {
    let esito = match invia(&corpo) {
        Err(ErroreHttp::Stato(400, motivo)) if rifiuta_think(&motivo) => {
            corpo
                .as_object_mut()
                .ok_or("Invalid generation request")?
                .remove("think");
            invia(&corpo)
        }
        altro => altro,
    };
    esito.map_err(String::from)
}

fn dati_modello(m: &Value) -> Option<(&str, u64)> {
    let nome = m["name"].as_str().filter(|s| !s.trim().is_empty())?;
    Some((nome, m["size"].as_u64()?))
}

/// An incomplete list is not the same as zero models in memory.
fn verifica_elenco(v: &Value) -> Result<(), String> {
    let lista = v["models"]
        .as_array()
        .ok_or("Ollama model list is missing")?;
    if lista.iter().any(|m| dati_modello(m).is_none()) {
        return Err("Ollama response is missing a model name or size".into());
    }
    Ok(())
}

fn dimensioni(v: &Value) -> Vec<(String, u64)> {
    v["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(dati_modello)
        .map(|(n, b)| (n.to_owned(), b))
        .collect()
}

/// HTTP chunks can split an SSE event, even in the middle of a UTF-8
/// character. Reassemble the bytes before reading lines.
enum Corpo<R> {
    Diretto(io::Take<R>),
    Blocchi { rete: R, restanti: usize },
    Fine,
}

impl<R: BufRead> Read for Corpo<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let (rete, restanti) = match self {
            Self::Diretto(rete) => return rete.read(buffer),
            Self::Blocchi { rete, restanti } => (rete, restanti),
            Self::Fine => return Ok(0),
        };
        if buffer.is_empty() {
            return Ok(0);
        }
        if *restanti == 0 {
            let mut riga = String::new();
            rete.by_ref().take(8192).read_line(&mut riga)?;
            let dimensione = riga
                .strip_suffix("\r\n")
                .ok_or_else(|| io::Error::other("Incomplete HTTP chunk header"))?;
            let esadecimale = dimensione.split_once(';').map_or(dimensione, |(n, _)| n);
            *restanti = usize::from_str_radix(esadecimale.trim(), 16)
                .map_err(|_| io::Error::other("Invalid HTTP chunk size"))?;
            if *restanti == 0 {
                // The connection is not reused. Trailers are not needed.
                *self = Self::Fine;
                return Ok(0);
            }
        }
        let limite = buffer.len().min(*restanti);
        let n = rete.read(&mut buffer[..limite])?;
        if n == 0 {
            return Err(io::Error::other("Incomplete HTTP chunk"));
        }
        *restanti -= n;
        if *restanti == 0 {
            let mut fine = [0; 2];
            rete.read_exact(&mut fine)?;
            if &fine != b"\r\n" {
                return Err(io::Error::other("Invalid HTTP chunk terminator"));
            }
        }
        Ok(n)
    }
}

fn read_status(mut lettore: impl BufRead) -> Result<(u16, impl BufRead), ErroreHttp> {
    let mut testata = lettore.by_ref().take(65536);
    let mut riga = String::new();
    testata.read_line(&mut riga).map_err(|e| e.to_string())?;
    let mut campi = riga.split_ascii_whitespace();
    if !matches!(campi.next(), Some("HTTP/1.0" | "HTTP/1.1")) {
        return Err("Invalid HTTP response".into());
    }
    let stato: u16 = campi
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or("Invalid HTTP status")?;
    let mut blocchi = false;
    let mut lunghezza = u64::MAX;
    loop {
        riga.clear();
        if testata.read_line(&mut riga).map_err(|e| e.to_string())? == 0 {
            return Err("HTTP header is incomplete or too long".into());
        }
        if riga == "\r\n" || riga == "\n" {
            break;
        }
        let (nome, valore) = riga.split_once(':').ok_or("Invalid HTTP header")?;
        if nome.eq_ignore_ascii_case("transfer-encoding") {
            if !valore.trim().eq_ignore_ascii_case("chunked") {
                return Err("Unsupported HTTP encoding".into());
            }
            blocchi = true;
        } else if nome.eq_ignore_ascii_case("content-length") {
            lunghezza = valore.trim().parse().map_err(|_| "Invalid HTTP length")?;
        }
    }
    let corpo = BufReader::new(if blocchi {
        Corpo::Blocchi {
            rete: lettore,
            restanti: 0,
        }
    } else {
        Corpo::Diretto(lettore.take(lunghezza))
    });
    Ok((stato, corpo))
}

fn leggi_corpo(lettore: impl BufRead) -> Result<impl BufRead, ErroreHttp> {
    let (stato, corpo) = read_status(lettore)?;
    if stato != 200 {
        let mut testo = String::new();
        corpo
            .take(65536)
            .read_to_string(&mut testo)
            .map_err(|e| e.to_string())?;
        let valore: Value = serde_json::from_str(&testo).unwrap_or(Value::Null);
        let errore = messaggio_errore(&valore)
            .or_else(|| valore["message"].as_str())
            .unwrap_or(testo.trim());
        return Err(ErroreHttp::Stato(stato, errore.to_owned()));
    }
    Ok(corpo)
}

fn messaggio_errore(valore: &Value) -> Option<&str> {
    let errore = &valore["error"];
    if errore.is_null() {
        return None;
    }
    errore
        .as_str()
        .or_else(|| errore["message"].as_str())
        .or(Some("Local server error"))
}

fn decodifica(dati: &[u8]) -> Result<Value, String> {
    let valore: Value = serde_json::from_slice(dati)
        .map_err(|e| format!("Invalid JSON from the local server: {e}"))?;
    if let Some(errore) = messaggio_errore(&valore) {
        return Err(errore.to_string());
    }
    if !valore.is_object() {
        return Err("Invalid response from the local server".into());
    }
    Ok(valore)
}

fn interpreta_risposta(lettore: impl BufRead) -> Result<Value, ErroreHttp> {
    const LIMIT: u64 = 16 * 1024 * 1024;
    let mut corpo = Vec::new();
    leggi_corpo(lettore)?
        .take(LIMIT + 1)
        .read_to_end(&mut corpo)
        .map_err(|e| format!("Response interrupted or too slow: {e}"))?;
    if corpo.len() as u64 > LIMIT {
        return Err("Local JSON response too large".into());
    }
    decodifica(&corpo).map_err(ErroreHttp::Altro)
}

const LIMITE_EVENTO: usize = 1 << 20;

fn riga_streaming<'a>(lettore: &mut impl BufRead, riga: &'a mut String) -> Result<&'a str, String> {
    riga.clear();
    let n = lettore
        .by_ref()
        .take(LIMITE_EVENTO as u64 + 1)
        .read_line(riga)
        .map_err(|e| format!("Streaming interrupted: {e}"))?;
    if n == 0 {
        return Err("Streaming ended before the final message".into());
    }
    if n > LIMITE_EVENTO {
        return Err("Streaming line is too long".into());
    }
    Ok(riga.trim_end_matches(['\r', '\n']))
}

fn interpreta_chat(
    lettore: impl BufRead,
    stop: &Stop,
    mut token: impl FnMut(&str, Option<&str>),
) -> Result<Value, String> {
    let mut lettore = leggi_corpo(lettore)?;
    let mut riga = String::new();
    while !stop.interrotto() {
        let dati = riga_streaming(&mut lettore, &mut riga)?;
        if dati.trim().is_empty() {
            continue;
        }
        let evento = decodifica(dati.as_bytes())?;
        let fine = evento["done"]
            .as_bool()
            .ok_or("Streaming is missing the done field")?;
        if let Some(testo) = evento["message"]["content"].as_str() {
            if !testo.is_empty() && !stop.interrotto() {
                token(testo, evento["created_at"].as_str());
            }
        } else if !fine {
            return Err("Ollama message is missing text".into());
        }
        if fine {
            return Ok(evento);
        }
    }
    Err(INTERRUPTED.into())
}

fn interpreta_llama(
    lettore: impl BufRead,
    stop: &Stop,
    mut token: impl FnMut(&str),
) -> Result<Value, String> {
    let mut lettore = leggi_corpo(lettore)?;
    let mut esito = json!({});
    let mut riga = String::new();
    let mut dati = String::new();
    let mut errore = false;
    while !stop.interrotto() {
        let linea = riga_streaming(&mut lettore, &mut riga)?;
        // SSE allows comments, optional fields, and multiple data lines per event.
        if !linea.is_empty() {
            let Some((campo, valore)) = linea.split_once(':') else {
                continue;
            };
            let valore = valore.strip_prefix(' ').unwrap_or(valore);
            match campo {
                "event" => errore = valore == "error",
                "data" | "error" => {
                    errore |= campo == "error";
                    if !errore && dati.is_empty() && valore.trim() == "[DONE]" {
                        return Ok(esito);
                    }
                    if !dati.is_empty() {
                        dati.push('\n');
                    }
                    if dati.len() + valore.len() > LIMITE_EVENTO {
                        return Err("SSE event is too long".into());
                    }
                    dati.push_str(valore);
                }
                _ => {}
            }
            continue;
        }
        if errore {
            let v: Value = serde_json::from_str(&dati).unwrap_or(Value::Null);
            let motivo = messaggio_errore(&v)
                .or_else(|| v["message"].as_str())
                .unwrap_or(dati.trim());
            return Err(format!("llama.cpp error: {motivo}"));
        }
        if dati.is_empty() {
            continue;
        }
        let mut evento = decodifica(dati.as_bytes())?;
        dati.clear();
        if let Some(testo) = evento["choices"][0]["delta"]["content"].as_str() {
            if !testo.is_empty() && !stop.interrotto() {
                token(testo);
            }
        }
        // llama.cpp may send timings and counts in two separate events,
        // including a last event with empty choices.
        for campo in ["usage", "timings"] {
            if evento[campo].is_object() {
                esito[campo] = evento[campo].take();
            }
        }
    }
    Err(INTERRUPTED.into())
}

/// Settings that Ollama reads only when the server starts.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct VarianteServer {
    pub nome: &'static str,
    pub variabili: &'static [(&'static str, &'static str)],
}

/// The first entry is the baseline. Values are always explicit so variables
/// already present in the user's environment cannot skew the comparison.
pub const VARIANTI: &[VarianteServer] = &[
    VarianteServer {
        nome: "standard",
        variabili: &[
            ("OLLAMA_FLASH_ATTENTION", "0"),
            ("OLLAMA_KV_CACHE_TYPE", "f16"),
        ],
    },
    VarianteServer {
        nome: "flash-attention",
        variabili: &[
            ("OLLAMA_FLASH_ATTENTION", "1"),
            ("OLLAMA_KV_CACHE_TYPE", "f16"),
        ],
    },
    VarianteServer {
        nome: "flash-attention + cache q8",
        variabili: &[
            ("OLLAMA_FLASH_ATTENTION", "1"),
            ("OLLAMA_KV_CACHE_TYPE", "q8_0"),
        ],
    },
];

pub struct ServerProva {
    processo: crate::guard::Guarded,
    pub client: Client,
}

#[link(name = "iphlpapi")]
extern "system" {
    fn GetExtendedTcpTable(
        tabella: *mut u32,
        dimensione: *mut u32,
        ordina: i32,
        famiglia: u32,
        classe: u32,
        riservato: u32,
    ) -> u32;
}

/// The initial port check is not enough if two programs start together or
/// the child exits. Before sending data (including in Drop), verify the PID
/// of the IPv4 listener on 127.0.0.1 and the configured test port.
pub(crate) fn verifica_proprietario(pid: u32, port: u16) -> Result<(), String> {
    const AF_INET: u32 = 2;
    const TCP_TABLE_OWNER_PID_LISTENER: u32 = 3;
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
    // MIB_TCPTABLE_OWNER_PID holds one DWORD for the count and six
    // per row (state, local IP and port, remote IP and port, PID).
    let mut dati = vec![0u32; 1 + 6 * 128];
    loop {
        let mut byte = (dati.len() * size_of::<u32>()) as u32;
        // SAFETY: the buffer is DWORD-aligned and byte is the writable capacity.
        // Windows copies the data during the call.
        let errore = unsafe {
            GetExtendedTcpTable(
                dati.as_mut_ptr(),
                &mut byte,
                0,
                AF_INET,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        match errore {
            0 => break,
            ERROR_INSUFFICIENT_BUFFER => dati.resize((byte as usize).div_ceil(size_of::<u32>()), 0),
            n => {
                return Err(format!(
                    "Unable to verify the test server: Windows error {n}"
                ))
            }
        }
    }
    if dati[1..]
        .as_chunks::<6>()
        .0
        .iter()
        .take(dati[0] as usize)
        .any(|r| {
            r[1].to_ne_bytes() == [127, 0, 0, 1] && u16::from_be(r[2] as u16) == port && r[5] == pid
        })
    {
        return Ok(());
    }
    Err(format!("Port {port} does not belong to the expected child"))
}

impl ServerProva {
    pub fn avvia(variante: VarianteServer) -> Result<Self, String> {
        config::validate_ports()?;
        drop(
            TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, test_port()))
                .map_err(|e| format!("Test port {} is busy or unavailable: {e}", test_port()))?,
        );
        let processo = crate::guard::spawn(
            Command::new(eseguibile()?)
                .arg("serve")
                .env("OLLAMA_HOST", format!("127.0.0.1:{}", test_port()))
                .env("OLLAMA_MAX_LOADED_MODELS", "1")
                .env("OLLAMA_NUM_PARALLEL", "1")
                .env("OLLAMA_NO_CLOUD", "1")
                .envs(variante.variabili.iter().copied())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null()),
        )
        .map_err(|e| format!("failed to start Ollama: {e}"))?;
        let client = Client::figlio(processo.id());
        let mut server = Self { processo, client };
        let inizio = Instant::now();
        while inizio.elapsed() < Duration::from_secs(60) {
            if let Some(stato) = server.processo.try_wait().map_err(|e| e.to_string())? {
                return Err(format!("the test server exited: {stato}"));
            }
            if client.versione().is_ok() {
                return Ok(server);
            }
            thread::sleep(Duration::from_millis(300));
        }
        Err("the test server did not start within 60 seconds".into())
    }
}

impl Drop for ServerProva {
    fn drop(&mut self) {
        if matches!(self.processo.try_wait(), Ok(Some(_))) {
            return;
        }
        // Unload the model first, otherwise the child process may stay in RAM.
        for (nome, _) in self.client.caricati().unwrap_or_default() {
            let _ = self.client.scarica_dalla_ram(&nome);
        }
        let _ = self.processo.kill();
        let _ = self.processo.wait();
    }
}

fn eseguibile() -> Result<PathBuf, String> {
    config::ollama_exe()
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn chiave_solo_per_il_figlio_privato_e_gli_endpoint_di_llama() {
        let client =
            Client::figlio_privato(7, 0x00112233445566778899aabbccddeeff_u128.to_be_bytes());
        for (metodo, percorso) in [
            ("GET", "/health"),
            ("GET", "/props"),
            ("POST", "/v1/chat/completions"),
        ] {
            assert_eq!(
                client.autorizzazione(metodo, percorso),
                "Authorization: Bearer 00112233445566778899aabbccddeeff\r\n"
            );
            for altro in [
                Client::new(user_port()),
                Client::figlio(7),
                Client {
                    porta: user_port(),
                    ..client
                },
                Client {
                    pid_prova: None,
                    ..client
                },
            ] {
                assert!(altro.autorizzazione(metodo, percorso).is_empty());
            }
        }
        for (metodo, percorso) in [
            ("GET", "/api/tags"),
            ("POST", "/api/chat"),
            ("GET", "/v1/chat/completions"),
            ("POST", "/health"),
            ("GET", "/props/altro"),
        ] {
            assert!(client.autorizzazione(metodo, percorso).is_empty());
        }
    }

    #[test]
    fn benchmark_riprova_solo_il_rifiuto_http_400_di_think() {
        let corpo = json!({
            "model":"a","prompt":"Ciao","think":false,"stream":false,"keep_alive":"5m",
            "options":{"seed":42,"temperature":0,"num_predict":48,"num_gpu":0}
        });
        let mut richieste = Vec::new();
        let esito = genera_compatibile(corpo.clone(), |dati| {
            richieste.push(dati.clone());
            if richieste.len() == 1 {
                return interpreta_risposta(
                    b"HTTP/1.0 400 Bad Request\r\n\r\n{\"error\":\"a does not support thinking\"}"
                        .as_slice(),
                );
            }
            Ok(json!({"eval_count": 48}))
        })
        .unwrap();
        assert_eq!(richieste.len(), 2);
        assert_eq!(richieste[0], corpo);
        assert!(richieste[1].get("think").is_none());
        richieste[1]["think"] = json!(false);
        assert_eq!(richieste[1], corpo);
        assert_eq!(esito["eval_count"], 48);
    }

    #[test]
    fn benchmark_non_duplica_richieste_in_caso_di_successo_o_altri_errori() {
        for esito in [
            Ok(json!({"response":"Ciao"})),
            Err(ErroreHttp::Stato(
                400,
                "think:latest does not support generate".into(),
            )),
            Err(ErroreHttp::Stato(500, "does not support thinking".into())),
            Err(ErroreHttp::Altro(
                "The local server responded 400: does not support thinking".into(),
            )),
        ] {
            let atteso = esito.is_ok();
            let mut unico = Some(esito);
            let ricevuto = genera_compatibile(json!({"think":false}), |_| unico.take().unwrap());
            assert!(unico.is_none());
            assert_eq!(ricevuto.is_ok(), atteso);
        }
    }

    #[test]
    fn benchmark_ferma_il_secondo_rifiuto() {
        let mut tentativi = 0;
        let errore = genera_compatibile(json!({"think":false}), |_| {
            tentativi += 1;
            Err(ErroreHttp::Stato(400, "unknown field \"think\"".into()))
        })
        .unwrap_err();
        assert_eq!(tentativi, 2);
        assert!(errore.contains("unknown field"));
    }

    fn a_blocchi(stato: u16, dati: &str) -> Vec<u8> {
        let mut risposta =
            format!("HTTP/1.1 {stato} Test\r\ntransfer-encoding: Chunked\r\n\r\n").into_bytes();
        // Each byte in a separate chunk, including inside an accented letter.
        for byte in dati.bytes() {
            risposta.extend_from_slice(b"1;ext=1\r\n");
            risposta.push(byte);
            risposta.extend_from_slice(b"\r\n");
        }
        risposta.extend_from_slice(b"0\r\n\r\n");
        risposta
    }

    #[test]
    fn legge_json_con_lunghezza_o_a_blocchi_e_riporta_errori_annidati() {
        let dati = r#"{"status":"ok"}"#;
        let risposta = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{dati}extra",
            dati.len()
        );
        assert_eq!(
            interpreta_risposta(risposta.as_bytes()).unwrap()["status"],
            "ok"
        );
        assert_eq!(
            interpreta_risposta(a_blocchi(200, dati).as_slice()).unwrap()["status"],
            "ok"
        );
        let errore = a_blocchi(503, r#"{"error":{"message":"Caricamento in corso"}}"#);
        let e = String::from(interpreta_risposta(errore.as_slice()).unwrap_err());
        assert!(e.contains("503") && e.contains("Caricamento in corso"));
    }

    #[test]
    fn rifiuta_blocchi_http_malformati_o_troncati() {
        for blocchi in ["X\r\n", "a\r\n{}", "2\r\n{}xx", "2\r\n{}\r\n"] {
            let risposta =
                format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{blocchi}");
            assert!(interpreta_risposta(risposta.as_bytes()).is_err());
        }
    }

    #[test]
    fn legge_sse_a_blocchi_con_metriche_in_eventi_distinti() {
        let risposta = a_blocchi(200, concat!(
            ": ping\n\n",
            "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"reasoning_content\":\"privato\"}}]}\n\n",
            "data: {\"choices\":\r\ndata: [{\"delta\":{\"content\":\"È \"}}]}\r\n\r\n",
            "data:{\"choices\":[{\"delta\":{\"content\":\"pronto\"}}],\"usage\":null}\n\n",
            "data: {\"choices\":[{\"finish_reason\":\"stop\"}],\"timings\":{\"predicted_ms\":423.7}}\n\n",
            "data: {\"choices\":[],\"usage\":{\"completion_tokens\":3},\"timings\":null}\n\n",
            "data: [DONE]\n\n",
        ));
        let mut testo = String::new();
        let esito = interpreta_llama(
            BufReader::with_capacity(1, risposta.as_slice()),
            &Stop::default(),
            |s| testo.push_str(s),
        )
        .unwrap();
        assert_eq!(testo, "È pronto");
        assert_eq!(
            esito,
            json!({"timings":{"predicted_ms":423.7},"usage":{"completion_tokens":3}})
        );
    }

    #[test]
    fn sse_senza_metriche_non_inventa_valori() {
        let dati = "HTTP/1.1 200 OK\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"A\"}}]}\n\ndata: [DONE]\n\n";
        let esito =
            interpreta_llama(dati.as_bytes(), &Stop::default(), |s| assert_eq!(s, "A")).unwrap();
        assert_eq!(esito, json!({}));
    }

    #[test]
    fn sse_propagazione_errori_e_fine_incompleta() {
        for (evento, motivo) in [
            (
                "data: {\"error\":{\"message\":\"RAM esaurita\"}}\n\n",
                "RAM esaurita",
            ),
            (
                "event: error\ndata: {\"message\":\"modello assente\"}\n\n",
                "modello assente",
            ),
            (
                "error: {\"message\":\"contesto pieno\"}\n\n",
                "contesto pieno",
            ),
            ("data: {\"choices\":[]}\n\n", "final message"),
            ("data: incompleto\n\n", "JSON"),
        ] {
            let risposta = format!("HTTP/1.1 200 OK\r\n\r\n{evento}");
            let errore =
                interpreta_llama(risposta.as_bytes(), &Stop::default(), |_| panic!()).unwrap_err();
            assert!(errore.contains(motivo), "{errore}");
        }
    }

    #[test]
    fn sse_stop_prima_della_connessione_e_durante_lo_streaming() {
        let stop = Stop::default();
        stop.interrompi();
        assert_eq!(
            Client::figlio(1)
                .chat_llama(&json!({}), &stop, |_| panic!())
                .unwrap_err(),
            INTERRUPTED
        );

        let stop = Stop::default();
        let altro = stop.clone();
        let dati = concat!(
            "HTTP/1.1 200 OK\r\n\r\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"A\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"B\"}}]}\n\n",
            "data: [DONE]\n\n",
        );
        let errore = interpreta_llama(dati.as_bytes(), &stop, |s| {
            assert_eq!(s, "A");
            altro.interrompi();
        })
        .unwrap_err();
        assert_eq!(errore, INTERRUPTED);
    }

    #[test]
    fn legge_una_risposta_valida() {
        let v =
            interpreta_risposta(b"HTTP/1.0 200 OK\r\nA: b\r\n\r\n{\"version\":\"1\"}".as_slice())
                .unwrap();
        assert_eq!(v["version"], "1");
    }

    #[test]
    fn riporta_l_errore_di_ollama() {
        let e =
            interpreta_risposta(b"HTTP/1.0 404 Not Found\r\n\r\n{\"error\":\"manca\"}".as_slice())
                .unwrap_err();
        assert!(matches!(e, ErroreHttp::Stato(404, messaggio) if messaggio == "manca"));
    }

    #[test]
    fn streaming_utf8_con_frammenti_e_metriche_finali() {
        let dati = concat!(
            "HTTP/1.0 200 OK\r\nContent-Type: application/x-ndjson\r\n\r\n",
            "{\"created_at\":\"2026-12-25T18:45:00.1Z\",\"message\":{\"content\":\"È \",\"thinking\":\"privato\"},\"done\":false}\r\n\n",
            "{\"message\":{\"content\":\"pronto\"},\"done\":false}\n",
            "{\"message\":{\"content\":\"!\"},\"done\":true,\"eval_count\":3}"
        );
        let mut testo = String::new();
        let mut timestamp = Vec::new();
        let fine = interpreta_chat(
            BufReader::with_capacity(1, dati.as_bytes()),
            &Stop::default(),
            |s, data| {
                testo.push_str(s);
                timestamp.push(data.map(str::to_owned));
            },
        )
        .unwrap();
        assert_eq!(testo, "È pronto!");
        assert_eq!(
            timestamp,
            [Some("2026-12-25T18:45:00.1Z".to_owned()), None, None]
        );
        assert_eq!(fine["eval_count"], 3);
    }

    #[test]
    fn streaming_rifiuta_errori_e_risposte_incomplete() {
        for corpo in [
            "{\"error\":\"memoria insufficiente\"}\n",
            "{\"message\":{\"content\":\"A\"},\"done\":false}\n",
            "{\"done\":tr",
            "{\"message\":{\"content\":\"senza stato\"}}\n",
        ] {
            let dati = format!("HTTP/1.0 200 OK\r\n\r\n{corpo}");
            let errore = interpreta_chat(dati.as_bytes(), &Stop::default(), |_, _| {}).unwrap_err();
            if corpo.contains("memoria") {
                assert!(errore.contains("memoria insufficiente"));
            }
        }
    }

    #[test]
    fn stop_prima_della_connessione_e_durante_lo_streaming() {
        let stop = Stop::default();
        stop.clone().interrompi();
        assert_eq!(
            Client::new(test_port())
                .chat(&json!({}), &stop, |_, _| panic!())
                .unwrap_err(),
            INTERRUPTED
        );

        let stop = Stop::default();
        let altro = stop.clone();
        let dati = concat!(
            "HTTP/1.0 200 OK\r\n\r\n",
            "{\"message\":{\"content\":\"A\"},\"done\":false}\n",
            "{\"message\":{\"content\":\"B\"},\"done\":true}\n",
        );
        let errore = interpreta_chat(dati.as_bytes(), &stop, |s, _| {
            assert_eq!(s, "A");
            altro.interrompi();
        })
        .unwrap_err();
        assert_eq!(errore, INTERRUPTED);
        assert!(stop.interrotto());
    }

    #[test]
    fn un_elenco_incompleto_non_autorizza_altri_caricamenti() {
        verifica_elenco(&json!({"models":[]})).unwrap();
        for v in [
            json!({}),
            json!({"models":null}),
            json!({"models":[{"size":10}]}),
            json!({"models":[{"name":"a","size":-1}]}),
        ] {
            assert!(verifica_elenco(&v).is_err());
        }
        let v = json!({"models":[{"name":"a:latest","size":10}]});
        verifica_elenco(&v).unwrap();
        assert_eq!(dimensioni(&v), vec![("a:latest".to_string(), 10)]);
        assert!(stesso_modello("a", "a:latest"));
        assert!(stesso_modello("a:latest", "a"));
        assert!(!stesso_modello("a", "a:Q4_K_M"));
    }
}
