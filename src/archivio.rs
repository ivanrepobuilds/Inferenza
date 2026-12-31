//! Catalogo locale per il motore GGUF. Non richiede un server Ollama attivo.

use serde_json::Value;
use std::{
    collections::HashSet,
    env, fs,
    io::Read,
    os::windows::fs::MetadataExt,
    path::{Component, Path, PathBuf, Prefix},
};

#[derive(Clone, Debug)]
pub struct FileGguf {
    pub nome: String,
    pub percorso: PathBuf,
    pub peso: u64,
    pub quant: String,
    pub massimo: Option<u64>,
    pub blocchi: Option<u64>,
}

// Limiti per singolo file, indipendenti dalle dimensioni dichiarate nel file.
const LIMITE: u64 = 128 * 1024;
const TIPO_MODELLO: &str = "application/vnd.ollama.image.model";

#[link(name = "kernel32")]
extern "system" {
    fn GetDriveTypeW(radice: *const u16) -> u32;
}

fn locale(p: &Path) -> bool {
    let Some(Component::Prefix(prefisso)) = p.components().next() else {
        return false;
    };
    let (Prefix::Disk(disco) | Prefix::VerbatimDisk(disco)) = prefisso.kind() else {
        return false;
    };
    if !p.is_absolute()
        || p.components().any(|c| match c {
            Component::ParentDir => true,
            Component::Normal(s) => s.as_encoded_bytes().contains(&b':'),
            _ => false,
        })
    {
        return false;
    }
    let radice = [disco as u16, b':' as u16, b'\\' as u16, 0];
    // SAFETY: radice è una stringa UTF-16 terminata. Escludiamo anche le
    // condivisioni di rete mappate su una lettera di unità Windows.
    matches!(unsafe { GetDriveTypeW(radice.as_ptr()) }, 2 | 3 | 5 | 6)
}

fn attributi(p: &Path) -> Option<fs::Metadata> {
    let m = fs::symlink_metadata(p).ok()?;
    // Evita junction, link simbolici e segnaposto che attiverebbero il cloud.
    const EVITA: u32 = 0x400 | 0x1000 | 0x40000 | 0x400000;
    (m.file_attributes() & EVITA == 0).then_some(m)
}

fn radice_sicura(p: &Path) -> bool {
    if !locale(p) {
        return false;
    }
    let mut parte = PathBuf::new();
    for componente in p.components() {
        parte.push(componente);
        if matches!(componente, Component::Normal(_)) && attributi(&parte).is_none() {
            return false;
        }
    }
    true
}

fn visita(radice: &Path, mut leggi: impl FnMut(&Path)) {
    if !radice_sicura(radice) {
        return;
    }
    let mut coda = vec![(radice.to_owned(), 0)];
    let mut rimasti = 8192;
    while let Some((p, livello)) = coda.pop() {
        let Some(m) = attributi(&p) else { continue };
        if m.is_file() {
            leggi(&p);
        } else if m.is_dir() && livello < 6 {
            let Ok(voci) = fs::read_dir(p) else { continue };
            for voce in voci.take(rimasti) {
                rimasti -= 1;
                if let Ok(v) = voce {
                    coda.push((v.path(), livello + 1));
                }
            }
        }
    }
}

fn prefisso(p: &Path) -> Option<Vec<u8>> {
    let mut dati = vec![];
    fs::File::open(p)
        .ok()?
        .take(LIMITE)
        .read_to_end(&mut dati)
        .ok()?;
    Some(dati)
}

fn layer(manifest: &Value) -> Option<&str> {
    let modello = manifest["layers"]
        .as_array()?
        .iter()
        .find(|l| l["mediaType"] == TIPO_MODELLO)?;
    let hash = modello["digest"].as_str()?.strip_prefix("sha256:")?;
    (hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit())).then_some(hash)
}

fn nome_manifest(relativo: &Path) -> Option<String> {
    let nome = relativo.parent()?;
    let nome = nome
        .strip_prefix("registry.ollama.ai/library")
        .or_else(|_| nome.strip_prefix("registry.ollama.ai"))
        .unwrap_or(nome);
    let tag = relativo.file_name()?.to_str()?;
    let nome = nome.to_str()?.replace('\\', "/");
    (!nome.is_empty()).then(|| format!("{nome}:{tag}"))
}

fn ollama(cartella: &Path, candidati: &mut Vec<(String, PathBuf)>) {
    let manifest = cartella.join("manifests");
    let blobs = cartella.join("blobs");
    if !radice_sicura(&blobs) {
        return;
    }
    visita(&manifest, |p| {
        let candidato = || {
            let nome = nome_manifest(p.strip_prefix(&manifest).ok()?)?;
            let dati: Value = serde_json::from_slice(&prefisso(p)?).ok()?;
            let hash = layer(&dati)?.to_ascii_lowercase();
            Some((nome, blobs.join(format!("sha256-{hash}"))))
        };
        candidati.extend(candidato());
    });
}

// Valori general.file_type di GGUF, diversi dai tipi dei singoli tensori.
const QUANT: &[&str] = &[
    "F32", "F16", "Q4_0", "Q4_1", "", "", "", "Q8_0", "Q5_0", "Q5_1", "Q2_K", "Q3_K_S", "Q3_K_M",
    "Q3_K_L", "Q4_K_S", "Q4_K_M", "Q5_K_S", "Q5_K_M", "Q6_K", "IQ2_XXS", "IQ2_XS", "Q2_K_S",
    "IQ3_XS", "IQ3_XXS", "IQ1_S", "IQ4_NL", "IQ3_S", "IQ3_M", "IQ2_S", "IQ2_M", "IQ4_XS", "IQ1_M",
    "BF16", "", "", "", "TQ1_0", "TQ2_0",
];

fn quantizzazione(tipo: Option<u64>, nome: &str) -> &'static str {
    if let Some(&sigla) = tipo.and_then(|n| QUANT.get(n as usize)) {
        if !sigla.is_empty() {
            return sigla;
        }
    }
    nome.rsplit(['-', ':', '.', ' '])
        .find_map(|s| {
            QUANT
                .iter()
                .copied()
                .find(|q| !q.is_empty() && s.eq_ignore_ascii_case(q))
        })
        .unwrap_or("n/a")
}

fn accessorio(nome: &str) -> bool {
    let nome = nome.to_ascii_lowercase();
    nome.contains("mmproj") || nome.contains("embed") || nome.contains("rerank")
}

enum Valore<'a> {
    Numero(u64),
    Testo(&'a str),
    Elenco,
}

fn intero(dati: &mut &[u8], n: usize) -> Option<u64> {
    let mut b = [0; 8];
    b[..n].copy_from_slice(dati.split_off(..n)?);
    Some(u64::from_le_bytes(b))
}

fn stringa<'a>(dati: &mut &'a [u8]) -> Option<&'a str> {
    let n = usize::try_from(intero(dati, 8)?).ok()?;
    std::str::from_utf8(dati.split_off(..n)?).ok()
}

fn ampiezza(tipo: u64) -> Option<usize> {
    match tipo {
        0 | 1 | 7 => Some(1),
        2 | 3 => Some(2),
        4..=6 => Some(4),
        10..=12 => Some(8),
        _ => None,
    }
}

fn campo<'a>(dati: &mut &'a [u8]) -> Option<(&'a str, Valore<'a>)> {
    let chiave = stringa(dati)?;
    let valore = match intero(dati, 4)? {
        8 => Valore::Testo(stringa(dati)?),
        9 => {
            let tipo = intero(dati, 4)?;
            let n = usize::try_from(intero(dati, 8)?).ok()?;
            if tipo == 8 {
                // Anche una stringa vuota richiede otto byte di lunghezza.
                if n > dati.len() / 8 {
                    return None;
                }
                for _ in 0..n {
                    stringa(dati)?;
                }
            } else {
                dati.split_off(..n.checked_mul(ampiezza(tipo)?)?)?;
            }
            Valore::Elenco
        }
        tipo => Valore::Numero(intero(dati, ampiezza(tipo)?)?),
    };
    Some((chiave, valore))
}

fn intestazione(mut dati: &[u8], nome: &str) -> Option<(&'static str, Option<u64>, Option<u64>)> {
    if dati.split_off(..4)? != b"GGUF"
        || !matches!(intero(&mut dati, 4)?, 2 | 3)
        || intero(&mut dati, 8)? == 0
    {
        return None;
    }
    let campi = intero(&mut dati, 8)?;
    let (mut tipo, mut massimo, mut blocchi) = (None, None, None);
    for _ in 0..campi.min(1024) {
        // Il tokenizer può essere enorme. Manteniamo i campi già disponibili
        // se il prossimo valore supera il prefisso letto.
        let Some((chiave, valore)) = campo(&mut dati) else {
            break;
        };
        match (chiave, valore) {
            ("general.architecture", Valore::Testo(s)) if s == "clip" || s.contains("bert") => {
                return None
            }
            ("general.type", Valore::Testo("adapter" | "projector" | "embedding")) => return None,
            ("general.name", Valore::Testo(s)) if accessorio(s) => return None,
            ("general.file_type", Valore::Numero(n)) => tipo = Some(n),
            (k, Valore::Numero(0)) if k.ends_with(".attention.causal") => return None,
            (k, Valore::Numero(n)) if k.ends_with(".pooling_type") && n > 0 => return None,
            (k, Valore::Numero(n)) if k.ends_with(".context_length") && n > 0 => massimo = Some(n),
            (k, Valore::Numero(n)) if k.ends_with(".block_count") && n > 0 => blocchi = Some(n),
            _ => {}
        }
    }
    Some((quantizzazione(tipo, nome), massimo, blocchi))
}

fn catalogo(mut candidati: Vec<(String, PathBuf)>) -> Vec<FileGguf> {
    candidati.sort_by_cached_key(|(nome, p)| {
        let nome = nome.to_lowercase();
        let profile = crate::config::profile_name();
        let stripped = nome.strip_suffix(":latest").unwrap_or(nome.as_str());
        let preferito = stripped.eq_ignore_ascii_case(&profile)
            || stripped.eq_ignore_ascii_case("locale-ottimizzato");
        (!preferito, nome, p.clone())
    });
    let mut percorsi = HashSet::new();
    let mut nomi = HashSet::new();
    candidati
        .into_iter()
        .filter_map(|(mut nome, percorso)| {
            let chiave = percorso.to_string_lossy().replace('/', "\\").to_lowercase();
            if accessorio(&nome) || !percorsi.insert(chiave.trim_start_matches(r"\\?\").to_owned())
            {
                return None;
            }
            let m = attributi(&percorso)?;
            if !m.is_file() {
                return None;
            }
            let (quant, massimo, blocchi) = intestazione(&prefisso(&percorso)?, &nome)?;
            if !nomi.insert(nome.clone()) {
                let base = nome;
                let mut n = 2;
                loop {
                    nome = format!("{base} ({n})");
                    if nomi.insert(nome.clone()) {
                        break;
                    }
                    n += 1;
                }
            }
            Some(FileGguf {
                nome,
                percorso,
                peso: m.len(),
                quant: quant.into(),
                massimo,
                blocchi,
            })
        })
        .collect()
}

fn candidates() -> Vec<(String, PathBuf)> {
    let mut candidati = vec![];
    let archivio = env::var_os("OLLAMA_MODELS")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(".ollama/models")));
    if let Some(dir) = archivio {
        ollama(&dir, &mut candidati);
    }
    let mut aggiungi = |p: &Path| {
        if p.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("gguf"))
        {
            if let Some(nome) = p.file_stem().and_then(|s| s.to_str()) {
                candidati.push((nome.to_owned(), p.to_owned()));
            }
        }
    };
    for dir in crate::config::model_dirs() {
        visita(&dir, &mut aggiungi);
    }
    candidati
}

pub fn elenco() -> Vec<FileGguf> {
    catalogo(candidates())
}

pub fn select(name: Option<&str>) -> Result<FileGguf, String> {
    let mut files = elenco();
    if let Some(name) = name {
        if let Some(i) = files.iter().position(|f| f.nome == name) {
            return Ok(files.remove(i));
        }
        // A second manifest may share a blob with the preferred alias.
        files = catalogo(
            candidates()
                .into_iter()
                .filter(|(n, _)| n == name)
                .collect(),
        );
    }
    if files.len() == 1 {
        Ok(files.remove(0))
    } else {
        Err("Select one valid local GGUF by its exact catalog name with --model. See inferenza models.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn gguf(campi: &[(&str, u32)]) -> Vec<u8> {
        let mut b = b"GGUF".to_vec();
        b.extend(3_u32.to_le_bytes());
        b.extend(1_u64.to_le_bytes());
        b.extend((campi.len() as u64).to_le_bytes());
        for &(chiave, valore) in campi {
            b.extend((chiave.len() as u64).to_le_bytes());
            b.extend(chiave.as_bytes());
            b.extend(4_u32.to_le_bytes());
            b.extend(valore.to_le_bytes());
        }
        b
    }

    #[test]
    fn conserva_campi_parziali_e_ignora_lunghezze_ostili() {
        let mut b = gguf(&[
            ("qwen35.context_length", 262_144),
            ("general.file_type", 15),
        ]);
        assert_eq!(
            intestazione(&b, "prova"),
            Some(("Q4_K_M", Some(262_144), None))
        );
        b[16..24].copy_from_slice(&u64::MAX.to_le_bytes());
        b.extend(u64::MAX.to_le_bytes());
        assert_eq!(
            intestazione(&b, "prova"),
            Some(("Q4_K_M", Some(262_144), None))
        );
        assert_eq!(
            intestazione(&gguf(&[]), "prova-q8_0"),
            Some(("Q8_0", None, None))
        );
        assert_eq!(
            intestazione(
                &gguf(&[("qwen35.block_count", 32), ("general.file_type", 15)]),
                "prova"
            ),
            Some(("Q4_K_M", None, Some(32)))
        );
        assert_eq!(intestazione(b"GGUF", "prova"), None);
        assert_eq!(
            intestazione(&gguf(&[("bert.pooling_type", 1)]), "prova"),
            None
        );
        assert!(accessorio("mmproj-F16") && accessorio("nomic-embed-text"));
    }

    #[test]
    fn rifiuta_percorsi_non_locali_e_digest_non_validi() {
        for p in [
            r"\\server\disco\a.gguf",
            r"\\?\UNC\server\a",
            r"modelli\a.gguf",
            r"C:\..\a",
            r"C:\a:stream",
        ] {
            assert!(!locale(Path::new(p)));
        }
        for digest in [
            "md5:abc".to_owned(),
            "sha256:../file".into(),
            format!("sha256:{}!", "a".repeat(63)),
        ] {
            let v = json!({"layers":[{"mediaType":TIPO_MODELLO,"digest":digest}]});
            assert_eq!(layer(&v), None);
        }
    }

    #[test]
    fn due_manifest_stesso_blob_una_sola_voce_ottimizzata() {
        let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        fs::create_dir_all(&target).unwrap();
        let radice = target.join(format!("catalogo-{}", std::process::id()));
        fs::create_dir(&radice).unwrap();
        let hash = "d".repeat(64);
        let blob = radice.join("blobs").join(format!("sha256-{hash}"));
        fs::create_dir(blob.parent().unwrap()).unwrap();
        let contenuto = gguf(&[("general.file_type", 15)]);
        fs::write(&blob, &contenuto).unwrap();
        let v = json!({"layers":[
            {"mediaType":"application/vnd.ollama.image.projector","digest":format!("sha256:{}", "a".repeat(64))},
            {"mediaType":TIPO_MODELLO,"digest":format!("sha256:{hash}")}
        ]});
        for nome in [
            "hf.co/utente/modello/Q4_K_M",
            "registry.ollama.ai/library/local-optimized/latest",
        ] {
            let p = radice.join("manifests").join(nome);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, v.to_string()).unwrap();
        }
        let mut candidati = vec![];
        ollama(&radice, &mut candidati);
        let file = catalogo(candidati);
        fs::remove_dir_all(&radice).unwrap();
        assert_eq!(file.len(), 1);
        assert_eq!(file[0].nome, "local-optimized:latest");
        assert_eq!(file[0].percorso, blob);
        assert_eq!(file[0].peso, contenuto.len() as u64);
        assert_eq!(file[0].quant, "Q4_K_M");
    }
}
