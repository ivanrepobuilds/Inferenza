//! Markdown essenziale. Tutto l'output del modello resta testo inerte.

use eframe::egui::{self, text::LayoutJob, Color32, FontId, TextFormat};
use std::borrow::Cow;
use std::time::Duration;

use super::stile::{semibold, BORDO, CIANO, RILIEVO, SUPERFICIE, TESTO};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Allinea {
    Sinistra,
    Centro,
    Destra,
}

#[derive(Debug, PartialEq)]
enum Blocco<'a> {
    Testo(&'a str),
    Titolo(usize, &'a str),
    Voce(&'a str, &'a str),
    Codice(&'a str, &'a str),
    Tabella {
        intestazione: Vec<&'a str>,
        allineamenti: Vec<Allinea>,
        righe: Vec<Vec<&'a str>>,
    },
}

fn glifo_sostituito(c: char) -> bool {
    matches!(
        c,
        '\u{00A0}'
            | '\u{00AD}'
            | '\u{2000}'..='\u{200D}'
            | '\u{2010}'..='\u{2015}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{2212}'
            | '\u{3000}'
            | '\u{FE58}'
            | '\u{FE63}'
            | '\u{FEFF}'
            | '\u{FF0D}'
    )
}

/// I font incorporati di egui non coprono trattini e spazi tipografici.
/// Sostituisce i glifi assenti con equivalenti ASCII prima del rendering.
pub(super) fn normalizza_glifi(testo: &str) -> Cow<'_, str> {
    if !testo.chars().any(glifo_sostituito) {
        return Cow::Borrowed(testo);
    }
    let mut out = String::with_capacity(testo.len());
    for c in testo.chars() {
        match c {
            '\u{00A0}' | '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}' => {
                out.push(' ')
            }
            '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{FE58}' | '\u{FE63}' | '\u{FF0D}' => {
                out.push('-')
            }
            '\u{00AD}' | '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}' => {}
            _ => out.push(c),
        }
    }
    Cow::Owned(out)
}

fn riga(s: &str) -> Blocco<'_> {
    if let Some((prefisso, testo)) = s.split_once(char::is_whitespace) {
        let testo = testo.trim_start();
        if (1..=6).contains(&prefisso.len()) && prefisso.bytes().all(|b| b == b'#') {
            return Blocco::Titolo(prefisso.len(), testo);
        }
        if matches!(prefisso, "-" | "+" | "*") {
            return Blocco::Voce("•", testo);
        }
        if prefisso
            .strip_suffix(['.', ')'])
            .is_some_and(|n| (1..=9).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
        {
            return Blocco::Voce(prefisso, testo);
        }
    }
    Blocco::Testo(s)
}

fn sembra_riga_tabella(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty() && t.contains('|')
}

fn celle(riga: &str) -> Vec<&str> {
    let s = riga.trim();
    let s = s.strip_prefix('|').unwrap_or(s);
    let s = s.strip_suffix('|').unwrap_or(s);
    let mut celle = Vec::new();
    let mut inizio = 0;
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1] == b'|' {
            i += 2;
            continue;
        }
        if bytes[i] == b'|' {
            celle.push(s[inizio..i].trim());
            inizio = i + 1;
        }
        i += 1;
    }
    celle.push(s[inizio..].trim());
    celle
}

fn allinea_cella(cella: &str) -> Option<Allinea> {
    let c = cella.trim();
    let sinistra = c.starts_with(':');
    let destra = c.ends_with(':');
    let nucleo = c.trim_start_matches(':').trim_end_matches(':');
    if nucleo.is_empty() || !nucleo.bytes().all(|b| b == b'-') {
        return None;
    }
    Some(match (sinistra, destra) {
        (true, true) => Allinea::Centro,
        (false, true) => Allinea::Destra,
        _ => Allinea::Sinistra,
    })
}

fn e_separatore(s: &str) -> bool {
    let celle = celle(s);
    !celle.is_empty() && celle.iter().all(|c| allinea_cella(c).is_some())
}

fn adatta_riga(celle: Vec<&str>, colonne: usize) -> Vec<&str> {
    let mut riga = celle;
    riga.resize(colonne, "");
    riga.truncate(colonne);
    riga
}

/// Gli indici avanzano solo per righe intere. La copia mantiene rientri,
/// caratteri UTF-8 e terminatori originali anche nei blocchi ancora in arrivo.
fn blocchi(testo: &str) -> Vec<Blocco<'_>> {
    let mut out = Vec::new();
    let mut righe = testo.split_inclusive('\n').peekable();
    let mut pos = 0;
    while let Some(linea) = righe.next() {
        pos += linea.len();
        let s = linea.trim();
        if s.starts_with("```") || s.starts_with("~~~") {
            let segno = s.as_bytes()[0] as char;
            let info = s.trim_start_matches(segno);
            let apertura = &s[..s.len() - info.len()];
            let lingua = info.split_whitespace().next().unwrap_or("Code");
            let inizio = pos;
            let mut fine = pos;
            for linea in righe.by_ref() {
                pos += linea.len();
                if linea
                    .trim()
                    .strip_prefix(apertura)
                    .is_some_and(|coda| coda.trim_matches(segno).is_empty())
                {
                    break;
                }
                fine = pos;
            }
            out.push(Blocco::Codice(lingua, &testo[inizio..fine]));
            continue;
        }
        if sembra_riga_tabella(s)
            && righe.peek().is_some_and(|n| {
                let sep = n.trim();
                e_separatore(sep) && celle(sep).len() == celle(s).len()
            })
        {
            let intestazione = celle(s);
            let colonne = intestazione.len().max(1);
            let sep = righe.next().expect("separatore già verificato");
            pos += sep.len();
            let mut allineamenti: Vec<Allinea> = celle(sep.trim())
                .into_iter()
                .map(|c| allinea_cella(c).unwrap_or(Allinea::Sinistra))
                .collect();
            allineamenti.resize(colonne, Allinea::Sinistra);
            allineamenti.truncate(colonne);
            let mut corpo = Vec::new();
            while let Some(prossima) = righe.peek() {
                let t = prossima.trim();
                if t.is_empty() || !sembra_riga_tabella(t) || e_separatore(t) {
                    break;
                }
                let linea = righe.next().expect("riga già verificata");
                pos += linea.len();
                corpo.push(adatta_riga(celle(linea.trim()), colonne));
            }
            out.push(Blocco::Tabella {
                intestazione: adatta_riga(intestazione, colonne),
                allineamenti,
                righe: corpo,
            });
            continue;
        }
        out.push(riga(s));
    }
    out
}

fn stile(font_id: FontId, color: Color32) -> TextFormat {
    TextFormat {
        line_height: Some(font_id.size * 1.35),
        font_id,
        color,
        valign: egui::Align::Center,
        ..Default::default()
    }
}

fn in_linea(job: &mut LayoutJob, mut testo: &str, punti: f32) {
    let base = stile(FontId::proportional(punti), TESTO);
    while let Some(i) = testo.find(['`', '*']) {
        job.append(&testo[..i], 0.0, base.clone());
        testo = &testo[i..];
        let marcatore = if testo.starts_with("**") {
            "**"
        } else {
            &testo[..1]
        };
        testo = &testo[marcatore.len()..];
        let Some((interno, resto)) = testo
            .split_once(marcatore)
            .filter(|(s, _)| !s.is_empty() && (marcatore == "`" || *s == s.trim()))
        else {
            // Mostra anche i marcatori incompleti durante lo streaming.
            job.append(marcatore, 0.0, base.clone());
            continue;
        };
        let formato = match marcatore {
            "`" => TextFormat {
                background: RILIEVO,
                ..stile(FontId::monospace(punti - 1.0), CIANO)
            },
            "**" => stile(FontId::new(punti, semibold()), TESTO),
            _ => TextFormat {
                italics: true,
                ..base.clone()
            },
        };
        job.append(interno, 0.0, formato);
        testo = resto;
    }
    job.append(testo, 0.0, base);
}

fn cursore(job: &mut LayoutJob) {
    job.append(
        "|",
        2.0,
        TextFormat {
            background: CIANO,
            ..stile(FontId::monospace(10.0), CIANO)
        },
    );
}

fn codice(ui: &mut egui::Ui, lingua: &str, corpo: &str, attivo: bool) {
    let id = ui.next_auto_id().with("codice");
    egui::Frame::new()
        .fill(SUPERFICIE)
        .stroke((1.0, BORDO))
        .inner_margin(10)
        .corner_radius(10)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 24.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let ora = ui.input(|i| i.time);
                    let copiato = ui.data(|d| d.get_temp::<f64>(id)).is_some_and(|t| ora < t);
                    let etichetta = if copiato { "Copied" } else { "Copy" };
                    let pulsante = egui::Button::new(etichetta)
                        .min_size(egui::vec2(68.0, 24.0))
                        .fill(RILIEVO)
                        .corner_radius(6);
                    if ui.add_enabled(!corpo.is_empty(), pulsante).clicked() {
                        ui.ctx().copy_text(corpo.to_owned());
                        ui.data_mut(|d| d.insert_temp(id, ora + 1.5));
                        ui.ctx().request_repaint();
                        ui.ctx().request_repaint_after(Duration::from_millis(1500));
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let nome = egui::RichText::new(lingua)
                            .monospace()
                            .size(12.0)
                            .color(CIANO);
                        ui.add(egui::Label::new(nome).truncate());
                    });
                },
            );
            ui.separator();
            egui::ScrollArea::horizontal().id_salt(id).show(ui, |ui| {
                let mut job = LayoutJob::default();
                let visibile = if attivo {
                    corpo
                } else {
                    corpo.trim_end_matches(['\r', '\n'])
                };
                job.append(visibile, 0.0, stile(FontId::monospace(13.5), TESTO));
                if attivo {
                    cursore(&mut job);
                }
                ui.add(egui::Label::new(job).extend().selectable(true));
            });
        });
}

fn allinea_ui(a: Allinea) -> egui::Align {
    match a {
        Allinea::Sinistra => egui::Align::Min,
        Allinea::Centro => egui::Align::Center,
        Allinea::Destra => egui::Align::Max,
    }
}

const SPAZIO_COLONNE: f32 = 14.0;
const LARGHEZZA_MIN_COLONNA: f32 = 56.0;

fn peso_colonna(intestazione: &str, righe: &[Vec<&str>], indice: usize) -> f32 {
    let mut peso = intestazione.chars().count().max(1) as f32;
    for riga in righe {
        if let Some(cella) = riga.get(indice) {
            peso = peso.max(cella.chars().count().max(1) as f32);
        }
    }
    peso
}

/// Ripartisce la larghezza utile tra le colonne in base al contenuto,
/// così la tabella riempie la scheda e il wrap avviene sul bordo colonna.
fn larghezze_colonne(disponibile: f32, pesi: &[f32], spacing: f32) -> Vec<f32> {
    let n = pesi.len().max(1);
    let gaps = spacing * n.saturating_sub(1) as f32;
    let utile = (disponibile - gaps).max(n as f32 * LARGHEZZA_MIN_COLONNA);
    let somma: f32 = pesi.iter().copied().sum::<f32>().max(1.0);
    let mut larghezze: Vec<f32> = pesi
        .iter()
        .map(|peso| (utile * *peso / somma).max(LARGHEZZA_MIN_COLONNA))
        .collect();
    if larghezze.is_empty() {
        larghezze.push(utile);
    }
    let totale: f32 = larghezze.iter().sum();
    if totale > 0.0 && (totale - utile).abs() > 0.5 {
        let scala = utile / totale;
        for larghezza in &mut larghezze {
            *larghezza *= scala;
        }
    }
    larghezze
}

fn cella(
    ui: &mut egui::Ui,
    testo: &str,
    punti: f32,
    allinea: Allinea,
    forte: bool,
    larghezza: f32,
) {
    ui.allocate_ui_with_layout(
        egui::vec2(larghezza, 0.0),
        egui::Layout::top_down(allinea_ui(allinea)),
        |ui| {
            ui.set_min_width(larghezza);
            ui.set_max_width(larghezza);
            let mut job = LayoutJob::default();
            if forte {
                in_linea(&mut job, testo, punti + 1.0);
                for sezione in &mut job.sections {
                    sezione.format.color = Color32::WHITE;
                }
            } else {
                in_linea(&mut job, testo, punti);
            }
            ui.add(egui::Label::new(job).wrap().selectable(true));
        },
    );
}

fn tabella(
    ui: &mut egui::Ui,
    intestazione: &[&str],
    allineamenti: &[Allinea],
    righe: &[Vec<&str>],
    attivo: bool,
) -> egui::Response {
    let id = ui.next_auto_id().with("tabella");
    egui::Frame::new()
        .fill(SUPERFICIE)
        .stroke((1.0, BORDO))
        .inner_margin(8)
        .corner_radius(10)
        .show(ui, |ui| {
            let disponibile = ui.available_width();
            ui.set_min_width(disponibile);
            let pesi: Vec<f32> = (0..intestazione.len())
                .map(|i| peso_colonna(intestazione[i], righe, i))
                .collect();
            let larghezze = larghezze_colonne(disponibile, &pesi, SPAZIO_COLONNE);
            let contenuto: f32 = larghezze.iter().sum::<f32>()
                + SPAZIO_COLONNE * larghezze.len().saturating_sub(1) as f32;
            let griglia = |ui: &mut egui::Ui| {
                egui::Grid::new(id)
                    .striped(true)
                    .spacing([SPAZIO_COLONNE, 6.0])
                    .min_col_width(LARGHEZZA_MIN_COLONNA)
                    .show(ui, |ui| {
                        for (i, testo) in intestazione.iter().enumerate() {
                            let allinea = allineamenti.get(i).copied().unwrap_or(Allinea::Sinistra);
                            let larghezza = larghezze.get(i).copied().unwrap_or(disponibile);
                            cella(ui, testo, 14.0, allinea, true, larghezza);
                        }
                        ui.end_row();
                        for riga in righe {
                            for i in 0..intestazione.len() {
                                let testo = riga.get(i).copied().unwrap_or("");
                                let allinea =
                                    allineamenti.get(i).copied().unwrap_or(Allinea::Sinistra);
                                let larghezza = larghezze.get(i).copied().unwrap_or(disponibile);
                                cella(ui, testo, 14.0, allinea, false, larghezza);
                            }
                            ui.end_row();
                        }
                    });
                if attivo {
                    let mut job = LayoutJob::default();
                    cursore(&mut job);
                    ui.label(job);
                }
            };
            if contenuto > disponibile + 1.0 {
                egui::ScrollArea::horizontal().id_salt(id).show(ui, griglia);
            } else {
                griglia(ui);
            }
        })
        .response
}

pub fn mostra(ui: &mut egui::Ui, testo: &str, streaming: bool) {
    let testo = normalizza_glifi(testo);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        let parti = blocchi(&testo);
        let n = parti.len();
        if testo.is_empty() && streaming {
            let mut job = LayoutJob::default();
            cursore(&mut job);
            ui.label(job);
        }
        for (i, parte) in parti.into_iter().enumerate() {
            let attivo = streaming && i + 1 == n;
            let mut job = LayoutJob::default();
            match parte {
                Blocco::Codice(lingua, corpo) => {
                    codice(ui, lingua, corpo, attivo);
                    continue;
                }
                Blocco::Tabella {
                    intestazione,
                    allineamenti,
                    righe,
                } => {
                    tabella(ui, &intestazione, &allineamenti, &righe, attivo);
                    continue;
                }
                Blocco::Testo("") if !attivo => {
                    ui.add_space(5.0);
                    continue;
                }
                Blocco::Titolo(livello, testo) => {
                    let punti = match livello {
                        1 => 22.0,
                        2 => 19.0,
                        _ => 17.0,
                    };
                    in_linea(&mut job, testo, punti);
                }
                Blocco::Voce(marcatore, testo) => {
                    job.append(marcatore, 4.0, stile(FontId::proportional(15.0), CIANO));
                    job.append("  ", 0.0, stile(FontId::proportional(15.0), TESTO));
                    in_linea(&mut job, testo, 15.0);
                }
                Blocco::Testo(testo) => in_linea(&mut job, testo, 15.0),
            }
            if attivo {
                cursore(&mut job);
            }
            ui.add(egui::Label::new(job).wrap().selectable(true));
        }
    });
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn titoli_liste_e_paragrafi() {
        let testo = "## Città\n\n- Roma\n12. Zürich\n1) 東京\n#tag";
        assert_eq!(
            blocchi(testo),
            [
                Blocco::Titolo(2, "Città"),
                Blocco::Testo(""),
                Blocco::Voce("•", "Roma"),
                Blocco::Voce("12.", "Zürich"),
                Blocco::Voce("1)", "東京"),
                Blocco::Testo("#tag"),
            ]
        );
    }

    #[test]
    fn copia_fedele_anche_con_recinti_annidati_e_streaming() {
        let testo = "````rust altri dati\r\n  // è\r\n```\r\n````\r\nFine\n~~~\n  β";
        assert_eq!(
            blocchi(testo),
            [
                Blocco::Codice("rust", "  // è\r\n```\r\n"),
                Blocco::Testo("Fine"),
                Blocco::Codice("Code", "  β"),
            ]
        );
    }

    #[test]
    fn il_codice_resta_letterale_e_i_frammenti_non_scompaiono() {
        let mut job = LayoutJob::default();
        in_linea(&mut job, "È **vero**: `*a*b` *sì* **anc", 15.0);
        assert_eq!(job.text, "È vero: *a*b sì **anc");
        assert!(job.sections.iter().any(|s| s.format.italics));
    }

    #[test]
    fn normalizza_trattini_e_spazi_assenti_dal_font() {
        let grezzo = "unione\u{2011}parole\u{2013}e\u{2014}altro\u{00A0}ok\u{202F}fine\u{2212}1";
        assert_eq!(normalizza_glifi(grezzo), "unione-parole-e-altro ok fine-1");
        assert_eq!(normalizza_glifi("già ASCII - ok"), "già ASCII - ok");
        assert!(!normalizza_glifi(grezzo).contains('\u{2011}'));
        assert!(!normalizza_glifi(grezzo).contains('\u{00A0}'));
        assert!(!normalizza_glifi(grezzo).contains('\u{202F}'));
    }

    #[test]
    fn tabelle_gfm_con_allineamento_e_pipe_interne() {
        let testo = "| Nome | Valore |\n| :--- | ---: |\n| alfa | 1 |\n| beta\\|x | 2 |\nDopo";
        assert_eq!(
            blocchi(testo),
            [
                Blocco::Tabella {
                    intestazione: vec!["Nome", "Valore"],
                    allineamenti: vec![Allinea::Sinistra, Allinea::Destra],
                    righe: vec![vec!["alfa", "1"], vec!["beta\\|x", "2"]],
                },
                Blocco::Testo("Dopo"),
            ]
        );
    }

    #[test]
    fn tabella_incompleta_resta_testo_finche_manca_il_separatore() {
        let testo = "| Nome | Valore |\n| alfa | 1 |";
        assert_eq!(
            blocchi(testo),
            [
                Blocco::Testo("| Nome | Valore |"),
                Blocco::Testo("| alfa | 1 |"),
            ]
        );
        let parziale = "| Nome | Valore |\n| --- |";
        assert_eq!(
            blocchi(parziale),
            [Blocco::Testo("| Nome | Valore |"), Blocco::Testo("| --- |"),]
        );
        let completa = "| Nome | Valore |\n| --- | --- |\n| alfa";
        assert_eq!(
            blocchi(completa),
            [Blocco::Tabella {
                intestazione: vec!["Nome", "Valore"],
                allineamenti: vec![Allinea::Sinistra, Allinea::Sinistra],
                righe: vec![vec!["alfa", ""]],
            }]
        );
    }

    #[test]
    fn colonne_riempiono_la_larghezza_disponibile() {
        let pesi = [
            peso_colonna("Categoria", &[vec!["Origine", "x"]], 0),
            peso_colonna("Valore", &[vec!["Italia", "y"]], 1),
        ];
        let larghezze = larghezze_colonne(400.0, &pesi, SPAZIO_COLONNE);
        assert_eq!(larghezze.len(), 2);
        let totale: f32 = larghezze.iter().sum::<f32>() + SPAZIO_COLONNE;
        assert!(
            (totale - 400.0).abs() < 1.0,
            "{larghezze:?} totale {totale}"
        );
        assert!(larghezze[0] > larghezze[1], "{larghezze:?}");
        assert!(larghezze.iter().all(|w| *w >= LARGHEZZA_MIN_COLONNA * 0.5));
    }

    #[test]
    fn la_tabella_usa_quasi_tutta_la_scheda() {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(640.0, 360.0),
            )),
            ..Default::default()
        };
        let mut larghezza = 0.0;
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_width(600.0);
                let prima = ui.available_width();
                let r = tabella(
                    ui,
                    &["Categoria", "Origine"],
                    &[Allinea::Sinistra, Allinea::Sinistra],
                    &[vec!["Algoritmo", "Italia"]],
                    false,
                );
                larghezza = r.rect.width();
                assert!(
                    larghezza > prima * 0.9,
                    "tabella stretta: {larghezza} su {prima}"
                );
            });
        });
        assert!(larghezza > 500.0);
    }

    #[test]
    fn le_pipe_nel_codice_non_diventano_tabelle() {
        let testo = "```\n| a | b |\n| --- | --- |\n```\n| x | y |\n| --- | --- |\n| 1 | 2 |";
        assert_eq!(
            blocchi(testo),
            [
                Blocco::Codice("Code", "| a | b |\n| --- | --- |\n"),
                Blocco::Tabella {
                    intestazione: vec!["x", "y"],
                    allineamenti: vec![Allinea::Sinistra, Allinea::Sinistra],
                    righe: vec![vec!["1", "2"]],
                },
            ]
        );
    }
}
