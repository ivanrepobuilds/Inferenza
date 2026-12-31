//! Catalogo locale di Ollama e scelta del modello. Nessun caricamento per
//! la selezione: si usano i metadati e le misure già disponibili.
use ottimizzatore::{
    config,
    ollama::stesso_modello,
    ottimizza::{self, ram_margin},
};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Default, Clone, Debug)]
pub struct Modello {
    pub nome: String,
    pub installata: Option<ottimizzatore::misura::Configurazione>,
    pub quant: String,
    /// Byte su disco da /api/tags, byte allocati da /api/ps.
    pub peso: u64,
    pub contesto: Option<u64>,
    pub massimo: Option<u64>,
    /// Numero di blocchi dichiarato dal GGUF (`*.block_count`).
    pub blocchi: Option<u64>,
    /// Se presente, impedisce la selezione sia manuale sia automatica.
    pub motivo: Option<String>,
    pub digest: String,
    pub pensa: bool,
}

pub fn alias(nome: &str) -> bool {
    config::is_profile_model(nome, &config::profile_name())
        || config::is_profile_model(nome, "locale-ottimizzato")
}

fn parametri_installati(text: &str) -> Option<ottimizzatore::misura::Configurazione> {
    let numero = |key: &str| {
        text.lines().find_map(|line| {
            let mut fields = line.split_whitespace();
            if fields.next()? != key {
                return None;
            }
            fields.next()?.parse::<u32>().ok().filter(|v| *v > 0)
        })
    };
    Some(ottimizzatore::misura::Configurazione {
        thread: numero("num_thread")?,
        batch: numero("num_batch")?,
        contesto: numero("num_ctx")?,
    })
}

fn capacita(m: &Value, richiesta: &str) -> bool {
    m["capabilities"].as_array().is_some_and(|elenco| {
        elenco.iter().any(|c| {
            c.as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(richiesta))
        })
    })
}

pub fn remoto(m: &Value) -> bool {
    // Un alias locale può puntare a un modello remoto anche senza il tag cloud.
    let marcatori = [
        "remote_host",
        "remote_model",
        "remote",
        "cloud",
        "is_cloud",
        "is_remote",
    ];
    if [m, &m["details"]].into_iter().any(|d| {
        marcatori.iter().any(|&campo| match &d[campo] {
            Value::Null | Value::Bool(false) => false,
            Value::String(s) => !s.trim().is_empty(),
            _ => true,
        })
    }) || capacita(m, "cloud")
        || capacita(m, "remote")
    {
        return true;
    }
    [
        &m["name"],
        &m["model"],
        &m["details"]["parent_model"],
        &m["details"]["runner"],
        &m["details"]["format"],
    ]
    .into_iter()
    .filter_map(Value::as_str)
    .any(|s| {
        s.contains("://")
            || s.trim().split([':', '-', '/', '_']).any(|parte| {
                parte.eq_ignore_ascii_case("cloud") || parte.eq_ignore_ascii_case("remote")
            })
    })
}

fn esclusione(m: &Value, nome: &str, peso: u64) -> Option<String> {
    let motivo = if remoto(m) {
        "Remote model excluded from local chat"
    } else if nome.trim().is_empty() || peso == 0 {
        "Local name or size is missing"
    } else if !m["capabilities"].is_array() {
        "Text generation capability not verified"
    } else if !capacita(m, "completion") {
        "Text generation is not supported"
    } else {
        return None;
    };
    Some(motivo.into())
}

pub fn modelli(v: Value) -> Vec<Modello> {
    v["models"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|m| {
            let nome = m["name"].as_str().unwrap_or_default();
            let peso = m["size"].as_u64().unwrap_or_default();
            let dettagli = &m["details"];
            Modello {
                nome: nome.into(),
                installata: m["parameters"].as_str().and_then(parametri_installati),
                quant: dettagli["quantization_level"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("n/a")
                    .into(),
                peso,
                contesto: m["context_length"].as_u64().filter(|&n| n > 0),
                massimo: dettagli["context_length"].as_u64().filter(|&n| n > 0),
                blocchi: None,
                motivo: esclusione(m, nome, peso),
                digest: m["digest"].as_str().unwrap_or_default().trim().into(),
                pensa: capacita(m, "thinking"),
            }
        })
        .collect()
}

/// Il peso del file è un filtro iniziale. Il controllo finale spetta a
/// Ollama, che conosce anche le allocazioni richieste dal contesto.
pub fn consiglia<'a>(
    disco: &'a [Modello],
    caricati: &[Modello],
    ram_libera: u64,
    misure: &HashMap<String, f64>,
) -> Option<(&'a Modello, String)> {
    struct Candidato<'a> {
        modello: &'a Modello,
        margine: bool,
        secondi: f64,
        ottimizzato: bool,
        residente: bool,
    }

    let scelta = disco
        .iter()
        .filter(|m| m.motivo.is_none() && m.peso > 0 && !m.nome.is_empty())
        .filter_map(|m| {
            let residente = caricati.iter().any(|c| {
                stesso_modello(&c.nome, &m.nome)
                    && (c.digest.is_empty() || m.digest.is_empty() || c.digest == m.digest)
            });
            // Windows ha già sottratto il modello residente. Non si presume
            // che lo scaricamento di un altro liberi tutti i byte indicati.
            let residuo = ram_libera.checked_sub(if residente { 0 } else { m.peso })?;
            let secondi = misure
                .get(&m.digest)
                .copied()
                .filter(|t| !m.digest.is_empty() && t.is_finite() && *t > 0.0)
                .unwrap_or(f64::INFINITY);
            Some(Candidato {
                modello: m,
                margine: residuo >= ram_margin(),
                secondi,
                ottimizzato: ottimizza::has_confirmed_profile(&m.nome) || alias(&m.nome),
                residente,
            })
        })
        .min_by(|a, b| {
            b.margine
                .cmp(&a.margine)
                .then_with(|| a.secondi.total_cmp(&b.secondi))
                .then_with(|| b.ottimizzato.cmp(&a.ottimizzato))
                .then_with(|| b.residente.cmp(&a.residente))
                .then_with(|| a.modello.peso.cmp(&b.modello.peso))
                .then_with(|| a.modello.nome.cmp(&b.modello.nome))
        })?;

    let mut motivo = if scelta.secondi.is_finite() {
        format!(
            "Local trial · {:.1} s for the typical request",
            scelta.secondi
        )
    } else if scelta.ottimizzato {
        "Optimized profile preferred".into()
    } else if scelta.residente {
        "Already loaded in RAM".into()
    } else {
        "Lightest compatible model".into()
    };
    if !scelta.margine {
        motivo.push_str(" · Reduced RAM margin");
    }
    Some((scelta.modello, motivo))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn locale(nome: &str, peso: u64) -> Value {
        json!({"name":nome, "digest":nome, "size":peso, "capabilities":["completion"]})
    }

    #[test]
    fn distingue_contesto_attivo_da_massimo() {
        let mut m = locale("test", 100);
        m["details"] = json!({"context_length":65536, "quantization_level":"Q5_K_M"});
        m["capabilities"] = json!(["thinking", "vision", "completion"]);
        let disco = modelli(json!({"models":[m]}));
        assert_eq!(disco[0].massimo, Some(65536));
        assert_eq!(disco[0].contesto, None);
        assert_eq!(disco[0].quant, "Q5_K_M");
        assert!(disco[0].motivo.is_none() && disco[0].pensa);
        m["context_length"] = json!(2048);
        assert_eq!(modelli(json!({"models":[m]}))[0].contesto, Some(2048));
    }

    #[test]
    fn mantiene_visibili_ma_esclude_modelli_remoti_e_non_testuali() {
        let mut alias = locale("alias", 20);
        alias["remote_host"] = json!("servizio");
        let mut indiretto = locale("alias-due", 10);
        indiretto["remote_model"] = json!("test");
        let disco = modelli(json!({"models":[
            alias, indiretto, locale("x:CLOUD", 1), locale("x:20b-cloud", 1),
            locale("senza-peso", 0), {"name":"ignoto","size":1},
            {"name":"vettori","size":100, "capabilities":["embedding"]}
        ]}));
        assert_eq!(disco.len(), 7);
        assert!(disco.iter().all(|m| m.motivo.is_some()));
        assert!(consiglia(&disco, &[], u64::MAX, &HashMap::new()).is_none());
    }

    #[test]
    fn privilegia_margine_poi_tempo_sul_digest_corrente() {
        let disco = modelli(
            json!({"models":[locale("piccolo", 10), locale("local-optimized:latest", 20)]}),
        );
        let mut tempi = HashMap::new();
        let ram = ram_margin() + 20;
        assert_eq!(
            consiglia(&disco, &[], ram, &tempi).unwrap().0.nome,
            disco[1].nome
        );
        assert_eq!(
            consiglia(&disco, &[], ram - 1, &tempi).unwrap().0.nome,
            "piccolo"
        );
        assert!(consiglia(&disco, &[], 9, &tempi).is_none());
        assert!(consiglia(&disco, &[], 10, &tempi)
            .unwrap()
            .1
            .contains("Reduced"));
        tempi.insert("piccolo".to_string(), 3.5);
        tempi.insert(disco[1].digest.clone(), 5.2);
        let (scelto, motivo) = consiglia(&disco, &[], ram, &tempi).unwrap();
        assert_eq!(scelto.nome, "piccolo");
        assert!(motivo.contains("3.5"));
        tempi.insert("piccolo".to_string(), f64::NAN);
        assert_eq!(
            consiglia(&disco, &[], ram, &tempi).unwrap().0.nome,
            disco[1].nome
        );
    }

    #[test]
    fn non_sottrae_due_volte_un_modello_residente() {
        let disco = modelli(json!({"models":[locale("test", 100)]}));
        let mut ram = disco.clone();
        ram[0].nome = "test:latest".into();
        ram[0].peso = 200;
        assert!(consiglia(&disco, &ram, 50, &HashMap::new()).is_some());
        ram[0].digest = "altra-versione".into();
        assert!(consiglia(&disco, &ram, 50, &HashMap::new()).is_none());
    }
}
