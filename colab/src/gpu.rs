// Identificazione della prima GPU NVIDIA e verifica della memoria usata da Ollama.

use serde_json::Value;
use std::process::Command;

const REQUISITO: &str =
    "In Colab select a runtime with an NVIDIA GPU. CPU and TPU are not supported for this trial.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gpu {
    pub nome: String,
    pub uuid: String,
    pub driver: String,
    /// Capacità totale in MiB riportata da nvidia-smi.
    pub mib: u64,
}

pub fn rileva() -> Result<Gpu, String> {
    let risposta = Command::new("nvidia-smi")
        .args([
            "--id=0",
            "--query-gpu=name,uuid,driver_version,memory.total",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .map_err(|e| format!("Unable to start nvidia-smi ({e}). {REQUISITO}"))?;
    if !risposta.status.success() {
        return Err(format!(
            "nvidia-smi did not detect GPU 0 ({}). {REQUISITO}",
            risposta.status
        ));
    }
    let dati = std::str::from_utf8(&risposta.stdout)
        .map_err(|_| "nvidia-smi response is not readable UTF-8.")?;
    leggi_gpu(dati).map_err(|e| format!("{e} {REQUISITO}"))
}

fn leggi_gpu(dati: &str) -> Result<Gpu, &'static str> {
    let mut righe = dati.lines().map(str::trim).filter(|s| !s.is_empty());
    let riga = righe.next().ok_or("No GPU detected.")?;
    if righe.next().is_some() {
        return Err("nvidia-smi returned more than one row for GPU 0.");
    }
    let [nome, uuid, driver, memoria]: [&str; 4] = riga
        .split(',')
        .map(str::trim)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| "GPU 0 data is unavailable.")?;
    if nome.is_empty()
        || nome == "N/A"
        || !uuid.starts_with("GPU-")
        || uuid.len() == 4
        || !driver.starts_with(|c: char| c.is_ascii_digit())
    {
        return Err("GPU name, UUID, or driver is invalid.");
    }
    let mib = memoria
        .parse::<u64>()
        .ok()
        .filter(|&n| n > 0)
        .ok_or("GPU capacity in MiB is unavailable.")?;
    Ok(Gpu {
        nome: nome.to_owned(),
        uuid: uuid.to_owned(),
        driver: driver.to_owned(),
        mib,
    })
}

fn senza_latest(nome: &str) -> &str {
    nome.strip_suffix(":latest").unwrap_or(nome)
}

/// Restituisce i byte di VRAM attribuiti al modello da /api/ps. Una quota
/// positiva è compatibile anche con un modello ripartito fra CPU e GPU.
pub fn verifica(ps: &Value, nome: &str) -> Result<u64, String> {
    let modelli = ps["models"]
        .as_array()
        .ok_or("Model list missing from the Ollama /api/ps response.")?;
    let [modello] = modelli.as_slice() else {
        return Err(format!(
            "The trial requires exactly one loaded model. Ollama reports {}.",
            modelli.len()
        ));
    };
    let caricato = modello["name"]
        .as_str()
        .ok_or("Ollama did not report the loaded model name.")?;
    if senza_latest(nome).trim().is_empty() || senza_latest(caricato) != senza_latest(nome) {
        return Err(format!(
            "Requested model '{nome}', loaded model '{caricato}'."
        ));
    }
    // Il contesto attivo è sulla voce di /api/ps. details può riportare il limite del modello.
    if let Some(contesto) = modello
        .get("context_length")
        .filter(|c| c.as_u64() != Some(4096))
    {
        return Err(format!(
            "Active context {contesto}. The trial requires 4096 tokens."
        ));
    }
    match modello["size_vram"].as_u64() {
        Some(0) => Err("Ollama reports zero VRAM bytes. CPU-only trial stopped.".into()),
        Some(byte) => Ok(byte),
        None => Err("size_vram is missing or invalid. GPU use cannot be verified.".into()),
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use serde_json::json;

    #[test]
    fn legge_nome_uuid_driver_e_mib_su_linux_e_windows() {
        for fine in ["\n", "\r\n"] {
            let dati = format!("Tesla T4, GPU-abc, 550.54.15, 15360{fine}");
            let gpu = leggi_gpu(&dati).unwrap();
            assert_eq!(gpu.nome, "Tesla T4");
            assert_eq!(gpu.uuid, "GPU-abc");
            assert_eq!(gpu.driver, "550.54.15");
            assert_eq!(gpu.mib, 15360);
        }
    }

    #[test]
    fn esclude_rilevamenti_ambigui_o_incompleti() {
        for dati in [
            "",
            "No devices were found",
            "T4, GPU-abc, 550.54, 100\nT4, GPU-def, 550.54, 100",
            "T4, N/A, 550.54, 100",
            "T4, GPU-abc, N/A, 100",
            "T4, GPU-abc, 550.54, N/A",
            "T4, GPU-abc, 550.54, 0",
        ] {
            assert!(leggi_gpu(dati).is_err(), "{dati}");
        }
    }

    #[test]
    fn accetta_latest_e_vram_parziale_e_restituisce_byte() {
        let ps = json!({"models":[{
            "name":"locale:latest","size":8_000_000_000_u64,"size_vram":5_000_000_000_u64,
            "context_length":4096,"details":{"context_length":262144}
        }]});
        assert_eq!(verifica(&ps, "locale"), Ok(5_000_000_000));
        let ps = json!({"models":[{"name":"locale","size_vram":123,"details":{"context_length":262144}}]});
        assert_eq!(verifica(&ps, "locale:latest"), Ok(123));
    }

    #[test]
    fn rifiuta_modelli_assenti_diversi_o_multipli() {
        let modello = json!({"name":"locale","size_vram":100});
        for ps in [
            json!({}),
            json!({"models":[]}),
            json!({"models":[modello,modello]}),
            json!({"models":[{"name":"locale:altro","size_vram":100}]}),
            json!({"models":[{"size_vram":100}]}),
        ] {
            assert!(verifica(&ps, "locale").is_err());
        }
    }

    #[test]
    fn rifiuta_cpu_vram_non_verificabile_e_contesto_diverso() {
        let cpu = json!({"models":[{"name":"locale","size_vram":0}]});
        assert!(verifica(&cpu, "locale").unwrap_err().contains("CPU"));
        for modello in [
            json!({"name":"locale","size":100}),
            json!({"name":"locale","size_vram":-1}),
            json!({"name":"locale","size_vram":"100"}),
            json!({"name":"locale","size_vram":100,"context_length":2048}),
            json!({"name":"locale","size_vram":100,"context_length":null}),
        ] {
            assert!(verifica(&json!({"models":[modello]}), "locale").is_err());
        }
    }
}
