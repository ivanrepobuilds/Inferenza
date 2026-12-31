#![windows_subsystem = "windows"]

mod adatta;
use ottimizzatore::archivio;
mod catalogo;
mod chat;
mod diretto;
mod hardware;
mod markdown;
mod motore;
mod pannelli;
mod server;
mod stile;

use eframe::egui::{self, *};
use motore::*;
use ottimizzatore::config;
use ottimizzatore::ollama::{Client, ServerProva, Stop, VARIANTI};
use stile::*;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    config::validate_ports()?;
    // Solo per collaudo: non invia chat al processo personale dell'utente.
    let server = std::env::args()
        .any(|arg| arg == "--prova")
        .then(|| ServerProva::avvia(VARIANTI[1]))
        .transpose()?;
    let client = server
        .as_ref()
        .map_or_else(|| Client::new(config::user_port()), |s| s.client);
    let icona = eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/logo.png"))?;
    let immagine =
        ColorImage::from_rgba_unmultiplied([icona.width as _, icona.height as _], &icona.rgba);
    let opzioni = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_icon(icona)
            .with_inner_size([1150., 615.])
            .with_maximized(true)
            .with_min_inner_size([780., 500.])
            .with_clamp_size_to_monitor_size(true)
            .with_drag_and_drop(false),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "Inference",
        opzioni,
        Box::new(move |cc| {
            imposta(&cc.egui_ctx);
            let logo = cc.egui_ctx.load_texture(
                "marchio",
                immagine,
                TextureOptions::LINEAR.with_mipmap_mode(Some(TextureFilter::Linear)),
            );
            Ok(Box::new(App::nuova(&cc.egui_ctx, client, logo)))
        }),
    )?;
    Ok(())
}

#[derive(Default)]
struct Sessione {
    scambi: Vec<Scambio>,
    bozza: String,
    sistema: String,
    selezione: Option<Selezione>,
}

struct Selezione {
    modello: String,
    gguf: bool,
    dispositivo: Option<diretto::Dispositivo>,
    strati: u32,
    param: Parametri,
    auto: bool,
    selezione_auto: bool,
    motivazione: String,
}

struct Scambio {
    utente: String,
    modello: String,
    testo: String,
    metriche: Option<Metriche>,
    interrotto: bool,
}

impl Sessione {
    fn titolo(&self) -> String {
        let testo = self.scambi.first().map_or(&self.bozza, |s| &s.utente);
        let inizio = testo.trim().lines().next().unwrap_or_default();
        if inizio.is_empty() {
            "Untitled session".into()
        } else if inizio.chars().count() > 25 {
            format!("{}…", inizio.chars().take(24).collect::<String>())
        } else {
            inizio.to_owned()
        }
    }

    fn caratteri(&self) -> usize {
        self.sistema.chars().count()
            + self.bozza.chars().count()
            + self
                .scambi
                .iter()
                .filter(|s| !s.interrotto)
                .map(|s| s.utente.chars().count() + s.testo.chars().count())
                .sum::<usize>()
    }

    fn cronologia(&self) -> Vec<serde_json::Value> {
        use serde_json::json;
        let mut v = vec![];
        if !self.sistema.trim().is_empty() {
            v.push(json!({"role":"system","content": self.sistema.trim()}));
        }
        for s in &self.scambi {
            if s.interrotto {
                continue;
            }
            v.push(json!({"role":"user","content":s.utente}));
            v.push(json!({"role":"assistant","content":s.testo}));
        }
        v.push(json!({"role":"user","content":self.bozza.trim()}));
        v
    }
}

struct App {
    logo: TextureHandle,
    porta: u16,
    canali: Canali,
    server: server::Server,
    stato: Stato,
    rilevato: bool,
    modello: String,
    auto: bool,
    selezione_auto: bool,
    motivazione: String,
    adattamento: String,
    misure: std::collections::HashMap<String, f64>,
    gguf: bool,
    catalogo: Option<diretto::Catalogo>,
    dispositivo: Option<diretto::Dispositivo>,
    strati: u32,
    ripiego: Option<String>,
    ram_llama: Option<u64>,
    param: Parametri,
    sessioni: Vec<Sessione>,
    corrente: usize,
    stop: Option<Stop>,
    progresso: Option<String>,
    errore: Option<String>,
    velocita: Option<f64>,
    laterale: bool,
    motore: bool,
    sistema: bool,
    scrivi: bool,
    rapporto: Option<Risultato>,
    mostra_rapporto: bool,
    chiusura: bool,
}

impl App {
    fn nuova(ctx: &Context, client: Client, logo: TextureHandle) -> Self {
        Self::con_canali(client.porta(), logo, Canali::avvia(ctx.clone(), client))
    }

    fn con_canali(porta: u16, logo: TextureHandle, canali: Canali) -> Self {
        Self {
            logo,
            porta,
            canali,
            server: server::Server::default(),
            stato: Stato::default(),
            rilevato: false,
            modello: String::new(),
            auto: true,
            selezione_auto: true,
            motivazione: String::new(),
            adattamento: String::new(),
            misure: Default::default(),
            gguf: false,
            catalogo: None,
            dispositivo: None,
            strati: 0,
            ripiego: None,
            ram_llama: None,
            param: Parametri::iniziali(""),
            sessioni: vec![Sessione::default()],
            corrente: 0,
            stop: None,
            progresso: None,
            errore: None,
            velocita: None,
            laterale: true,
            motore: true,
            sistema: false,
            scrivi: true,
            rapporto: None,
            mostra_rapporto: false,
            chiusura: false,
        }
    }

    fn occupato(&self) -> bool {
        self.progresso.is_some() || self.server.attivo()
    }

    fn online(&self) -> bool {
        if self.gguf {
            self.catalogo.as_ref().is_some_and(|c| c.disponibile())
        } else {
            self.stato.online()
        }
    }

    fn modelli(&self) -> &[Modello] {
        if self.gguf {
            self.catalogo.as_ref().map_or(&[], |c| &c.disco)
        } else {
            &self.stato.disco
        }
    }

    fn selezionato(&self) -> Option<&Modello> {
        self.modelli().iter().find(|m| m.nome == self.modello)
    }

    fn suggerisci(&mut self) {
        if !self.selezione_auto || !self.online() || self.occupato() {
            return;
        }
        let Some(ram) = &self.stato.ram else { return };
        let caricati = if self.gguf {
            &[][..]
        } else {
            &self.stato.caricati
        };
        // Never budget memory still occupied by the personal Ollama service.
        let libera = ram.disponibile;
        if let Some((m, mut nota)) =
            catalogo::consiglia(self.modelli(), caricati, libera, &self.misure)
        {
            if self.gguf && nota.starts_with("Optimized") {
                nota = "Compatible local GGUF".into()
            }
            let nome = m.nome.clone();
            self.scegli(nome);
            self.motivazione = nota;
        } else {
            self.scegli(String::new());
            self.motivazione = "No model fits the free RAM".into();
        }
    }

    fn cambia_motore(&mut self, gguf: bool) {
        if self.gguf == gguf || self.occupato() {
            return;
        }
        self.gguf = gguf;
        self.selezione_auto = true;
        self.scegli(String::new());
        self.suggerisci();
    }

    fn manuale(&mut self, nome: String) {
        self.selezione_auto = false;
        self.motivazione.clear();
        self.scegli(nome)
    }

    fn scegli(&mut self, nome: String) {
        if self.modello == nome {
            return;
        }
        self.adattamento.clear();
        self.modello = nome;
        if self.dispositivo.is_some() {
            self.strati = diretto::massimo_strati(self.selezionato().and_then(|m| m.blocchi));
        }
        self.param = self.parametri_iniziali();
        self.auto = true;
        self.velocita = None;
        self.errore = None;
        self.rapporto = None;
    }

    fn parametri_iniziali(&self) -> Parametri {
        self.selezionato().map_or_else(
            || Parametri::iniziali(&self.modello),
            Parametri::per_modello,
        )
    }

    fn pronto(&self) -> bool {
        !self.occupato() && self.online() && self.selezionato().is_some_and(|m| m.motivo.is_none())
    }

    fn avvia(&mut self, titolo: &str, lavoro: Operazione) {
        if self.occupato() {
            return;
        }
        self.errore = None;
        if self.canali.lavori.send(lavoro).is_ok() {
            self.progresso = Some(titolo.to_owned());
        } else {
            self.fine(Err(
                "The worker process is not responding. Reopen Inference.".into(),
            ));
        }
    }

    fn invia(&mut self) {
        // La RAM può cambiare fra l'apertura della sessione e il primo invio.
        // Non sostituire il modello di uno scambio già avviato.
        if self.auto && self.sessioni[self.corrente].scambi.is_empty() && self.rapporto.is_none() {
            self.suggerisci();
        }
        if !self.pronto() {
            return;
        }
        let s = &self.sessioni[self.corrente];
        if s.bozza.trim().is_empty() {
            return;
        }
        let messaggi = s.cronologia();
        let m = self.selezionato().unwrap();
        if self.auto {
            let precedenti = s
                .scambi
                .iter()
                .rev()
                .find(|s| !s.interrotto)
                .filter(|s| s.modello == self.modello)
                .and_then(|s| s.metriche)
                .filter(|v| v.diretto == self.gguf)
                .and_then(|v| v.prompt?.checked_add(v.token?));
            let peso = if !self.gguf && self.stato.caricato(&m.nome) {
                0
            } else {
                m.peso
            };
            let (param, nota) = adatta::adatta(
                Parametri::per_modello(m),
                m.massimo,
                self.stato.ram.as_ref().map(|r| r.disponibile),
                peso,
                &messaggi,
                precedenti,
            );
            self.param = param;
            self.adattamento = if self.gguf {
                nota.replace(&format!(" · {} min", param.minuti), "")
            } else {
                nota
            };
        } else {
            self.adattamento.clear()
        }
        let stop = Stop::default();
        let lavoro = if self.gguf {
            let Some(r) = self.catalogo.as_ref().and_then(|c| {
                c.prepara(
                    &self.modello,
                    self.param,
                    self.dispositivo.as_ref(),
                    self.strati,
                    messaggi,
                )
            }) else {
                self.errore = Some("GGUF is not available".into());
                return;
            };
            Operazione::Gguf(Box::new(r), stop.clone())
        } else {
            Operazione::Chat(self.param.richiesta(&self.modello, messaggi), stop.clone())
        };
        let s = &mut self.sessioni[self.corrente];
        s.scambi.push(Scambio {
            utente: s.bozza.trim().to_owned(),
            modello: self.modello.clone(),
            testo: String::new(),
            metriche: None,
            interrotto: false,
        });
        s.bozza.clear();
        self.stop = Some(stop);
        self.velocita = None;
        self.avvia("Waiting for the model", lavoro);
        self.scrivi = true;
    }

    fn fine(&mut self, esito: Result<Risultato, String>) {
        self.ram_llama = None;
        self.progresso = None;
        let chat = self.stop.take();
        if let Some(stop) = chat {
            let sess = &mut self.sessioni[self.corrente];
            if let Some(s) = sess.scambi.last_mut() {
                if let Ok(Risultato::Chat(m)) = esito {
                    s.metriche = Some(m);
                    self.velocita = m.velocita;
                } else {
                    s.interrotto = true;
                    if let Err(e) = esito {
                        if !stop.interrotto() {
                            self.errore = Some(e);
                            if s.testo.is_empty() && sess.bozza.is_empty() {
                                sess.bozza = s.utente.clone();
                                sess.scambi.pop();
                            }
                        }
                    }
                }
            }
        } else {
            match esito {
                Err(e) => self.errore = Some(e),
                Ok(r @ (Risultato::Misura(_) | Risultato::Ricerca(_))) => {
                    let misura = match &r {
                        Risultato::Misura(m) => Some(*m),
                        Risultato::Ricerca(e) if e.confermata => Some(e.misura),
                        _ => None,
                    };
                    if let (Some(m), Some(v)) = (self.selezionato(), misura) {
                        if !m.digest.is_empty() {
                            self.misure.insert(m.digest.clone(), v.secondi());
                        }
                    }
                    self.rapporto = Some(r);
                    self.mostra_rapporto = true;
                }
                Ok(Risultato::Scaricato) => self.velocita = None,
                _ => {}
            }
        }
    }

    fn aggiorna(&mut self) {
        while let Ok(evento) = self.canali.eventi.try_recv() {
            match evento {
                Evento::Stato(s) => {
                    if !self.rilevato
                        && !s.online()
                        && self
                            .catalogo
                            .as_ref()
                            .is_some_and(|c| c.disponibile() && !c.disco.is_empty())
                    {
                        self.cambia_motore(true);
                    }
                    self.rilevato = true;
                    self.stato = s;
                    if self.modello.is_empty()
                        || (self.selezionato().is_none_or(|m| m.motivo.is_some())
                            && self.sessioni[self.corrente].scambi.is_empty())
                    {
                        self.suggerisci();
                    }
                }
                Evento::Catalogo(c) => {
                    let usa_gguf = self.rilevato
                        && !self.stato.online()
                        && self.modello.is_empty()
                        && c.disponibile()
                        && !c.disco.is_empty();
                    self.catalogo = Some(c);
                    if usa_gguf {
                        self.cambia_motore(true)
                    }
                }
                Evento::Testo(t) => {
                    if self.stop.as_ref().is_some_and(|stop| !stop.interrotto()) {
                        if let Some(s) = self.sessioni[self.corrente].scambi.last_mut() {
                            s.testo.push_str(&t);
                        }
                    }
                }
                Evento::Passo(p) => self.progresso = Some(p),
                Evento::RamLlama(n) => self.ram_llama = n,
                Evento::Ripiego(motivo) => {
                    self.dispositivo = None;
                    self.ram_llama = None;
                    self.ripiego = Some(motivo);
                }
                Evento::Fine(esito) => self.fine(esito),
            }
        }
    }

    fn cambia_sessione(&mut self, indice: usize) {
        if self.occupato() || self.corrente == indice {
            return;
        }
        self.sessioni[self.corrente].selezione = Some(Selezione {
            modello: self.modello.clone(),
            gguf: self.gguf,
            dispositivo: self.dispositivo.clone(),
            strati: self.strati,
            param: self.param,
            auto: self.auto,
            selezione_auto: self.selezione_auto,
            motivazione: self.motivazione.clone(),
        });
        self.corrente = indice;
        self.adattamento.clear();
        self.ripiego = None;
        self.velocita = None;
        self.rapporto = None;
        self.mostra_rapporto = false;
        self.errore = None;
        self.scrivi = true;
        if let Some(s) = self.sessioni[indice].selezione.take() {
            self.modello = s.modello;
            self.gguf = s.gguf;
            self.dispositivo = s.dispositivo;
            self.strati = s.strati;
            self.param = s.param;
            self.auto = s.auto;
            self.selezione_auto = s.selezione_auto;
            self.motivazione = s.motivazione;
        } else {
            self.suggerisci();
        }
    }

    fn nuova_sessione(&mut self) {
        if self.occupato() {
            return;
        }
        self.sessioni.push(Sessione::default());
        self.cambia_sessione(self.sessioni.len() - 1);
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.aggiorna();
        self.server.aggiorna(ctx);
        if ctx.input(|i| i.viewport().close_requested()) {
            if !self.occupato() {
                return;
            }
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.server.ferma();
            if let Some(stop) = &self.stop {
                stop.interrompi();
            }
            self.chiusura = true;
        }
        if self.chiusura && !self.occupato() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        if self.server.aperto {
            self.server.mostra(
                ctx,
                self.logo.id(),
                self.catalogo.as_ref(),
                self.stato.ram.as_ref().map(|ram| ram.disponibile),
                self.porta == config::test_port() || self.progresso.is_some() || self.chiusura,
            );
            return;
        }
        let largo = ctx.screen_rect().width();
        let estesa = self.laterale && (largo >= 1060. || !self.motore);
        self.titolo(ctx, estesa);
        self.piede(ctx);
        self.lato(ctx, estesa);
        if self.motore {
            self.motore(ctx, estesa);
        }
        self.chat(ctx);
        self.risultati(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn regolazione_per_turno_senza_sostituire_il_modello_o_alterare_il_manuale() {
        use ottimizzatore::sistema::Memoria;
        use std::sync::mpsc;
        let ctx = Context::default();
        let logo = ctx.load_texture(
            "test",
            ColorImage::filled([1, 1], Color32::WHITE),
            TextureOptions::LINEAR,
        );
        let (lavori, operazioni) = mpsc::channel();
        let (tx, eventi) = mpsc::channel();
        let mut app = App::con_canali(config::test_port(), logo, Canali { lavori, eventi });
        let stato = |disponibile| Stato {
            versione: Some("test".into()),
            ram: Some(Memoria {
                totale: 10 << 30,
                disponibile,
            }),
            disco: vec![
                Modello {
                    nome: "altro".into(),
                    peso: 1 << 30,
                    ..Default::default()
                },
                Modello {
                    nome: "local-optimized".into(),
                    peso: 3 << 30,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        tx.send(Evento::Stato(stato(5 << 30))).unwrap();
        app.aggiorna();
        assert_eq!(app.modello, "local-optimized");
        app.sessioni[0].bozza = "Ciao".into();
        app.invia();
        let Operazione::Chat(prima, _) = operazioni.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(prima["options"]["num_ctx"], 4096);
        tx.send(Evento::Testo("Ciao".into())).unwrap();
        tx.send(Evento::Fine(Ok(Risultato::Chat(Metriche {
            prompt: Some(3600),
            token: Some(2),
            ..Default::default()
        }))))
        .unwrap();
        tx.send(Evento::Stato(stato(6 << 30))).unwrap();
        app.aggiorna();
        app.sessioni[0].bozza = "E poi?".into();
        app.invia();
        let Operazione::Chat(seconda, _) = operazioni.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(seconda["options"]["num_ctx"], 5120);
        assert_eq!(seconda["messages"].as_array().unwrap().len(), 3);
        tx.send(Evento::Fine(Ok(Risultato::Stop))).unwrap();
        tx.send(Evento::Stato(stato(2 << 30))).unwrap();
        app.aggiorna();
        assert_eq!(app.modello, "local-optimized");
        app.nuova_sessione();
        assert_eq!(app.modello, "altro");
        app.manuale("altro".into());
        app.auto = false;
        app.param.conf.contesto = 3072;
        tx.send(Evento::Stato(stato(5 << 30))).unwrap();
        app.aggiorna();
        app.sessioni[1].bozza = "Test".into();
        app.invia();
        let Operazione::Chat(terza, _) = operazioni.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(terza["model"], "altro");
        assert_eq!(terza["options"]["num_ctx"], 3072);
        tx.send(Evento::Fine(Ok(Risultato::Stop))).unwrap();
        app.aggiorna();
        app.cambia_sessione(0);
        assert!(app.auto && app.selezione_auto);
        app.sessioni[0].bozza = "Ancora".into();
        app.invia();
        let Operazione::Chat(quarta, _) = operazioni.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(quarta["model"], "local-optimized");
        assert_eq!(quarta["messages"].as_array().unwrap().len(), 3);
        tx.send(Evento::Fine(Ok(Risultato::Stop))).unwrap();
        app.aggiorna();
        app.cambia_sessione(1);
        assert!(!app.auto && !app.selezione_auto);
        assert_eq!(app.param.conf.contesto, 3072);
    }

    #[test]
    fn invia_solo_scambi_completi_e_prompt_di_sistema() {
        let mut sess = Sessione {
            sistema: "English".into(),
            bozza: "Ciao".into(),
            ..Default::default()
        };
        for interrotto in [true, false] {
            sess.scambi.push(Scambio {
                utente: "Uno".into(),
                modello: "any-model".into(),
                testo: "Due".into(),
                metriche: None,
                interrotto,
            });
        }
        let v = sess.cronologia();
        assert_eq!(v.len(), 4);
        assert_eq!(v[0]["role"], "system");
        assert_eq!(v[2]["content"], "Due");
        assert_eq!(v[3]["content"], "Ciao");
        assert_eq!(sess.caratteri(), 17);
    }

    #[test]
    fn collaudo_ui_dpi_markdown_copia_stop_sessioni_e_avvisi() {
        use ottimizzatore::misura::Misura;
        use ottimizzatore::sistema::Memoria;
        use std::sync::mpsc;

        let ctx = Context::default();
        imposta(&ctx);

        let logo = ctx.load_texture(
            "test-logo",
            ColorImage::filled([2, 2], TESTO),
            TextureOptions::LINEAR,
        );
        let (lavori, _comandi) = mpsc::channel();
        let (_, eventi) = mpsc::channel();
        let mut app = App::con_canali(config::user_port(), logo, Canali { lavori, eventi });

        let render = |app: &mut App, size: Vec2, ppp: f32, events: Vec<Event>| {
            ctx.set_pixels_per_point(ppp);
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                events,
                ..Default::default()
            };
            ctx.run(input, |ctx| {
                let largo = ctx.screen_rect().width();
                let estesa = app.laterale && (largo >= 1060. || !app.motore);
                app.titolo(ctx, estesa);
                app.piede(ctx);
                app.lato(ctx, estesa);
                if app.motore {
                    app.motore(ctx, estesa);
                }
                app.chat(ctx);
                app.risultati(ctx);
            })
        };

        // 1. Offline and no-models banner at small size + high DPI (150% and 200%)
        app.rilevato = true;
        let _ = render(&mut app, vec2(780., 500.), 1.5, vec![]);
        assert!(ctx.fonts(|f| {
            f.families().contains(&semibold())
                && f.glyph_width(&FontId::new(16.0, semibold()), 'A') > 0.0
                && f.glyph_width(&FontId::proportional(15.0), 'A') > 0.0
        }));
        let _ = render(&mut app, vec2(780., 500.), 2.0, vec![]);

        // 2. Online with low RAM, chat + Markdown + code block + GFM table + results modal
        app.stato = Stato {
            versione: Some("0.40.26".into()),
            ram: Some(Memoria {
                totale: 10 << 30,
                disponibile: 400 << 20, // Below default 700 MiB RAM margin
            }),
            disco: vec![Modello {
                nome: "demo-model:latest".into(),
                quant: "Q4_K_M".into(),
                peso: 2 << 30,
                ..Default::default()
            }],
            ..Default::default()
        };
        app.manuale("demo-model:latest".into());
        app.sessioni[0].scambi.push(Scambio {
            utente: "Show a Rust snippet and a table.".into(),
            modello: "demo-model:latest".into(),
            testo: "## Example\n\n- **Bold** and *italic*\n\n```rust\nfn answer() -> u32 { 43 }\n```\n\n| Key | Value |\n| --- | ---: |\n| A | 43 |".into(),
            metriche: Some(Metriche {
                token: Some(24),
                prompt: Some(12),
                diretto: false,
                velocita: Some(6.5),
                ttft_ms: Some(420),
            }),
            interrotto: false,
        });
        app.rapporto = Some(Risultato::Misura(Misura {
            lettura: 32.0,
            scrittura: 6.5,
            ram_modello: 2 << 30,
            ram_minima: 400 << 20,
        }));
        app.mostra_rapporto = true;
        let _ = render(&mut app, vec2(1150., 615.), 1.5, vec![]);
        let _ = render(&mut app, vec2(780., 500.), 1.5, vec![]);
        app.mostra_rapporto = false;

        // 3. Copy button in code block copies exact fenced code text
        let copy_ctx = Context::default();
        imposta(&copy_ctx);
        let mut frame_rect = Rect::NOTHING;
        let _ = copy_ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(620., 400.))),
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    markdown::mostra(ui, "```rust\nlet x = 43;\n```", false);
                    frame_rect = ui.min_rect();
                });
            },
        );
        let copy_pos = pos2(frame_rect.right() - 40., frame_rect.top() + 22.);
        let out = copy_ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(620., 400.))),
                events: vec![
                    Event::PointerMoved(copy_pos),
                    Event::PointerButton {
                        pos: copy_pos,
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: Modifiers::NONE,
                    },
                    Event::PointerButton {
                        pos: copy_pos,
                        button: PointerButton::Primary,
                        pressed: false,
                        modifiers: Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    markdown::mostra(ui, "```rust\nlet x = 43;\n```", false);
                });
            },
        );
        assert!(out
            .platform_output
            .commands
            .iter()
            .any(|cmd| matches!(cmd, OutputCommand::CopyText(t) if t == "let x = 43;\n")));

        // 4. Streaming Stop & session switching between Ollama (manual) and GGUF (auto)
        app.auto = false;
        app.param.conf.contesto = 2048;
        app.nuova_sessione();
        app.gguf = true;
        app.dispositivo = Some(diretto::Dispositivo {
            id: "Vulkan0".into(),
            nome: "Demo GPU".into(),
        });
        app.strati = 16;
        app.auto = true;
        let _ = render(&mut app, vec2(1150., 615.), 1.5, vec![]);

        let stop = Stop::default();
        app.stop = Some(stop.clone());
        app.progresso = Some("Generating".into());
        let _ = render(&mut app, vec2(1150., 615.), 1.5, vec![]);
        stop.interrompi();
        assert!(stop.interrotto());
        app.fine(Ok(Risultato::Stop));
        assert!(!app.occupato());

        app.cambia_sessione(0);
        assert!(!app.gguf && !app.auto && app.param.conf.contesto == 2048);
        app.cambia_sessione(1);
        assert!(app.gguf && app.auto && app.strati == 16);
        assert_eq!(
            app.dispositivo.as_ref().map(|d| d.id.as_str()),
            Some("Vulkan0")
        );
    }
}
