//! Adattamento prudenziale per il singolo invio in modalità automatica.
//! Le soglie limitano le richieste su questo PC, senza stimare la RAM del KV.
use super::motore::Parametri;
use ottimizzatore::ottimizza::ram_margin;
use serde_json::Value;

const STANDARD: u32 = 4096;
const LIMITE_PC: u32 = 16384;
const SPAZIO_RISPOSTA: u64 = 512;

fn stima_input(messaggi: &[Value], precedenti: Option<u64>) -> u64 {
    // Senza il tokenizer del modello si può solo stimare. Usiamo tre byte
    // UTF-8 per token e un margine per i delimitatori di ogni messaggio.
    let stima = |m: &Value| {
        let byte = m["content"].as_str().unwrap_or_default().len() as u64;
        byte.div_ceil(3) + 12
    };
    let totale = messaggi.iter().map(stima).fold(0_u64, u64::saturating_add);
    // Il conteggio di Ollama può sottostimare la cronologia se il contesto
    // precedente è stato troncato o l'utente ha ampliato il prompt di sistema.
    if let (Some(prima), Some(ultimo)) = (precedenti, messaggi.last()) {
        totale.max(prima.saturating_add(stima(ultimo)))
    } else {
        totale
    }
}

/// Partire dai parametri del profilo a ogni turno permette di ripristinare
/// batch e permanenza in memoria appena la RAM torna disponibile.
pub fn adatta(
    base: Parametri,
    massimo: Option<u64>,
    libera: Option<u64>,
    da_caricare: u64,
    messaggi: &[Value],
    precedenti: Option<u64>,
) -> (Parametri, String) {
    let mut p = base;
    let input = stima_input(messaggi, precedenti);
    let richiesti = input.saturating_add(SPAZIO_RISPOSTA);
    let residuo = libera.map(|n| n.saturating_sub(da_caricare));
    let limite_ram = match residuo {
        Some(n) if n < ram_margin() / 2 => {
            p.conf.batch = p.conf.batch.min(64);
            p.minuti = 0;
            2048
        }
        Some(n) if n < ram_margin() => {
            p.conf.batch = p.conf.batch.min(128);
            p.minuti = p.minuti.min(1);
            STANDARD
        }
        Some(n) if n >= 4 * ram_margin() => LIMITE_PC,
        Some(n) if n >= 2 * ram_margin() => 8192,
        _ => STANDARD,
    };
    let limite_modello = massimo
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| n > 0)
        .unwrap_or(LIMITE_PC);
    let limite = limite_modello.min(limite_ram);
    // Crescita a blocchi per evitare di cambiare il contesto a ogni token.
    let target = (richiesti.min(u64::from(limite)) as u32).next_multiple_of(1024);
    p.conf.contesto = base.conf.contesto.max(STANDARD).max(target).min(limite);
    p.conf.batch = p.conf.batch.min(p.conf.contesto);

    let mut nota = format!("Estimated input {input} tok · context {}", p.conf.contesto);
    if libera.is_none() {
        nota.push_str(" · RAM not detected");
    } else if residuo.is_some_and(|n| n < ram_margin()) {
        let stato = if libera.is_some_and(|n| n < da_caricare) {
            "Insufficient RAM"
        } else {
            "Low RAM"
        };
        nota.push_str(&format!(
            " · {stato} · batch {} · {} min",
            p.conf.batch, p.minuti
        ));
    }
    if input >= u64::from(p.conf.contesto) {
        nota.push_str(" · The engine may truncate the history");
    } else if richiesti > u64::from(p.conf.contesto) {
        nota.push_str(" · Little room left for the reply");
    }
    (p, nota)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn profilo() -> Parametri {
        Parametri::iniziali("local-optimized")
    }

    #[test]
    fn usa_il_conteggio_precedente_e_riserva_spazio_per_la_risposta() {
        let messaggi = [json!({"role":"user","content":"Ciao"})];
        let ram = Some(2 * ram_margin());
        let (p, _) = adatta(profilo(), None, ram, 0, &messaggi, None);
        assert_eq!(p.conf.contesto, 4096);
        let (p, _) = adatta(profilo(), None, ram, 0, &messaggi, Some(3600));
        assert_eq!(p.conf.contesto, 5120);
    }

    #[test]
    fn considera_anche_la_cronologia_e_il_limite_del_modello() {
        let messaggi = [
            json!({"role":"system","content":"è".repeat(9000)}),
            json!({"role":"user","content":"Ciao"}),
        ];
        let ram = Some(4 * ram_margin());
        let (p, nota) = adatta(profilo(), Some(5000), ram, 0, &messaggi, Some(123));
        assert_eq!(p.conf.contesto, 5000);
        assert!(nota.contains("truncate"));
        let (p, _) = adatta(profilo(), Some(u64::MAX), ram, 0, &messaggi, Some(u64::MAX));
        assert_eq!(p.conf.contesto, LIMITE_PC);
    }

    #[test]
    fn adatta_solo_contesto_batch_e_permanenza() {
        let base = profilo();
        let libera = Some(3 * ram_margin());
        let (bassa, nota) = adatta(base, None, libera, 3 * ram_margin(), &[], None);
        assert_eq!(bassa.conf.contesto, 2048);
        assert_eq!(bassa.conf.batch, 64);
        assert_eq!(bassa.minuti, 0);
        assert_eq!(bassa.conf.thread, base.conf.thread);
        assert_eq!(bassa.temperatura, base.temperatura);
        assert!(nota.contains("Low RAM"));
        let (caricato, _) = adatta(base, None, libera, 0, &[], None);
        assert_eq!(caricato.conf, base.conf);
        assert_eq!(caricato.minuti, base.minuti);
    }

    #[test]
    fn manca_la_telemetria_non_inventa_la_disponibilita() {
        let (p, nota) = adatta(
            profilo(),
            None,
            None,
            100,
            &[json!({"content":"sì"})],
            Some(3900),
        );
        assert_eq!(p.conf.contesto, STANDARD);
        assert!(nota.contains("RAM not detected"));
        assert!(nota.contains("Little room"));
    }
}
