//! Pannello persistente. Il worker possiede il runtime e la prenotazione del
//! motore. La GUI riceve solo aggiornamenti, senza mai attendere l'inferenza.
use super::*;
use ottimizzatore::runtime;
use serde_json::{json, Value};
use std::{
    sync::{
        mpsc::{self, Receiver, TryRecvError},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

struct Lavoro {
    stop: Stop,
    stato: Arc<Mutex<Value>>,
    fine: Receiver<Result<(), String>>,
    ottimizza: bool,
}

impl Drop for Lavoro {
    fn drop(&mut self) {
        self.stop.interrompi();
    }
}

pub(super) struct Server {
    pub aperto: bool,
    modello: String,
    profilo: &'static str,
    dispositivo: String,
    contesto: u32,
    strati: u32,
    porta: String,
    chiave: Option<[u8; 16]>,
    copiato: Option<(&'static str, Instant)>,
    lavoro: Option<Lavoro>,
    dati: Value,
    esito: &'static str,
    errore: Option<String>,
}

impl Default for Server {
    fn default() -> Self {
        let porta = runtime::production_port();
        Self {
            aperto: false,
            modello: String::new(),
            profilo: "chat",
            dispositivo: "auto".into(),
            contesto: 4096,
            strati: 12,
            porta: porta.as_ref().map(u16::to_string).unwrap_or_default(),
            chiave: None,
            copiato: None,
            lavoro: None,
            dati: Value::Null,
            esito: "Stopped",
            errore: porta.err(),
        }
    }
}

fn hex(chiave: [u8; 16]) -> String {
    format!("{:032x}", u128::from_be_bytes(chiave))
}

fn oscura(testo: String, chiave: Option<[u8; 16]>) -> String {
    match chiave {
        Some(k) => testo.replace(&hex(k), "[redacted]"),
        None => testo,
    }
}

// Gli aggiornamenti possono essere parziali. Manteniamo un solo campione
// anche se la finestra è ridotta a icona. La chiave non entra nei widget.
fn aggiorna_campione(stato: &mut Value, v: &Value, chiave: Option<[u8; 16]>) {
    if matches!(v["state"].as_str(), Some("loading" | "screening")) && v["state"] != stato["state"]
    {
        *stato = json!({});
    }
    for k in [
        "state",
        "model",
        "alias",
        "profile",
        "device",
        "context",
        "layers",
        "k",
        "v",
        "free_bytes",
        "gpu_compute_pct",
        "prompt_tps",
        "generation_tps",
        "requests",
        "warning",
        "error",
        "message",
    ] {
        if let Some(valore) = v.get(k) {
            stato[k] = match valore {
                Value::String(s) => Value::String(oscura(s.clone(), chiave)),
                Value::Number(_) | Value::Null => valore.clone(),
                _ => continue,
            };
        }
    }
}

impl Server {
    pub(super) fn attivo(&self) -> bool {
        self.lavoro.is_some()
    }

    pub(super) fn apri(&mut self, preferito: &str) {
        self.aperto = true;
        if self.modello.is_empty() {
            self.modello = preferito.to_owned();
        }
    }

    pub(super) fn ferma(&self) {
        if let Some(lavoro) = &self.lavoro {
            lavoro.stop.interrompi();
        }
    }

    fn porta_valida(&self) -> Option<u16> {
        self.porta
            .parse::<u16>()
            .ok()
            .filter(|&p| p != 0 && p != config::user_port() && p != config::test_port())
    }

    fn argomenti(&self, ottimizza: bool) -> Result<Vec<String>, String> {
        if self.modello.is_empty() {
            return Err("Choose a local GGUF.".into());
        }
        let mut args = vec![
            if ottimizza { "optimize" } else { "serve" }.into(),
            "--model".into(),
            self.modello.clone(),
            "--profile".into(),
            self.profilo.into(),
        ];
        if !ottimizza {
            let porta = self
                .porta_valida()
                .ok_or("Choose a separate port for the server.")?;
            args.extend([
                "--port".into(),
                porta.to_string(),
                "--device".into(),
                self.dispositivo.clone(),
            ]);
            if self.dispositivo != "auto" {
                let n = if self.profilo == "hermes" {
                    64_000
                } else {
                    self.contesto
                };
                args.extend(["--context".into(), n.to_string()]);
                if self.dispositivo != "cpu" {
                    args.extend(["--layers".into(), self.strati.to_string()]);
                }
            }
        }
        Ok(args)
    }

    fn avvia(&mut self, ctx: &Context, ottimizza: bool) -> Result<(), String> {
        if self.attivo() {
            return Err("The engine is busy.".into());
        }
        let args = self.argomenti(ottimizza)?;
        let key = if ottimizza {
            None
        } else {
            if self.chiave.is_none() {
                self.chiave = Some(runtime::new_key()?);
            }
            self.chiave
        };
        let (tx, fine) = mpsc::channel();
        let stato = Arc::new(Mutex::new(json!({})));
        let campione = Arc::clone(&stato);
        let stop = Stop::default();
        let segnale = stop.clone();
        let ctx = ctx.clone();
        thread::Builder::new()
            .name("inferenza-server".into())
            .spawn(move || {
                let risultato = runtime::run(
                    args,
                    &segnale,
                    |v| {
                        aggiorna_campione(&mut campione.lock().unwrap(), &v, key);
                        ctx.request_repaint();
                    },
                    key,
                );
                let _ = tx.send(risultato.map_err(|e| oscura(e, key)));
                ctx.request_repaint();
            })
            .map_err(|e| format!("Failed to start the server worker. {e}"))?;
        self.lavoro = Some(Lavoro {
            stop,
            stato,
            fine,
            ottimizza,
        });
        self.dati = Value::Null;
        self.errore = None;
        Ok(())
    }

    pub(super) fn aggiorna(&mut self, ctx: &Context) {
        if let Some(lavoro) = &self.lavoro {
            let fine = lavoro.fine.try_recv();
            self.dati = lavoro
                .stato
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if let Some(e) = self.dati["error"].as_str().filter(|s| !s.is_empty()) {
                self.errore = Some(e.to_owned());
            }
            let risultato = match fine {
                Ok(esito) => esito,
                Err(TryRecvError::Disconnected) => {
                    Err("The server worker exited unexpectedly.".into())
                }
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(300));
                    return;
                }
            };
            self.esito = if let Err(e) = risultato {
                self.errore = Some(e);
                "Stopped"
            } else if lavoro.stop.interrotto() || !lavoro.ottimizza {
                "Stopped"
            } else {
                "Search finished"
            };
            self.lavoro = None;
        }
    }

    pub(super) fn indicatore(&self, ui: &mut Ui) {
        let (stato, colore) = match &self.lavoro {
            None => (self.esito, TENUE),
            Some(l) if l.stop.interrotto() => ("Stopping…", AVVISO),
            Some(l) => match self.dati["state"].as_str() {
                Some("ready") if !l.ottimizza => ("Ready", OK),
                Some("loading") => ("Loading…", CIANO),
                Some(stato) => (stato, CIANO),
                None if l.ottimizza => ("Optimizing…", CIANO),
                None => ("Starting…", CIANO),
            },
        };
        punto(ui, colore);
        ui.add(Label::new(testo(format!("Server · {stato}"), 14., colore)).truncate());
    }

    pub(super) fn mostra(
        &mut self,
        ctx: &Context,
        marchio: TextureId,
        catalogo: Option<&diretto::Catalogo>,
        ram: Option<u64>,
        bloccato: bool,
    ) {
        let modelli = catalogo.map_or(&[][..], |c| c.disco.as_slice());
        if self.modello.is_empty() && modelli.len() == 1 {
            self.modello.clone_from(&modelli[0].nome);
        }
        let pronto = !bloccato
            && catalogo.is_some_and(|c| c.disponibile())
            && modelli.iter().any(|m| m.nome == self.modello);
        TopBottomPanel::top("server-title")
            .exact_height(54.)
            .frame(
                Frame::new()
                    .fill(SUPERFICIE)
                    .inner_margin(Margin::symmetric(14, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    logo(ui, marchio, 32.);
                    if ui.available_width() > 465. {
                        ui.label(titolo("Inference", 21.));
                        ui.add_space(16.);
                    }
                    ui.allocate_ui_with_layout(
                        vec2((ui.available_width() - 230.).max(40.), 32.),
                        Layout::left_to_right(Align::Center),
                        |ui| self.indicatore(ui),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if tasto(ui, Tipo::Nudo, Icona::Chat, "Chat", vec2(88., 34.)).clicked() {
                            self.aperto = false;
                            ctx.request_repaint();
                        }
                        if self.attivo() {
                            if tasto(ui, Tipo::Stop, Icona::Stop, "Stop", vec2(104., 34.)).clicked()
                            {
                                self.ferma();
                            }
                        } else {
                            ui.add_enabled_ui(pronto && self.porta_valida().is_some(), |ui| {
                                if tasto(
                                    ui,
                                    Tipo::Primario,
                                    Icona::Sistema,
                                    "Start",
                                    vec2(104., 34.),
                                )
                                .on_disabled_hover_text(
                                    "Select a local model and a valid server port first.",
                                )
                                .clicked()
                                {
                                    if let Err(e) = self.avvia(ctx, false) {
                                        self.errore = Some(e);
                                    }
                                }
                            });
                        }
                    });
                });
            });
        CentralPanel::default()
            .frame(Frame::new().fill(FONDO).inner_margin(20))
            .show(ctx, |ui| {
                let margine = ((ui.available_width() - 1000.) / 2.).max(0.);
                let area = ui.available_rect_before_wrap().shrink2(vec2(margine, 0.));
                ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
                    ScrollArea::vertical()
                        .id_salt("server-body")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width() - 6.);
                            if let Some(e) = &self.errore {
                                ui.label(testo(format!("Last error · {e}"), 14., ERRORE));
                            }
                            if let Some(w) = self.dati["warning"].as_str().filter(|s| !s.is_empty())
                            {
                                ui.label(testo(w, 14., AVVISO));
                            }
                            if let Some(s) = self.dati["message"].as_str() {
                                ui.label(testo(s, 14., CIANO));
                            }
                            if ui.available_width() >= 710. {
                                ui.spacing_mut().item_spacing.x = 28.;
                                ui.columns(2, |cols| {
                                    for col in &mut *cols {
                                        col.spacing_mut().item_spacing.x = 8.;
                                    }
                                    self.impostazioni(&mut cols[0], catalogo, pronto, bloccato);
                                    self.monitor(&mut cols[1], ram, bloccato);
                                });
                            } else {
                                self.impostazioni(ui, catalogo, pronto, bloccato);
                                ui.add_space(18.);
                                self.monitor(ui, ram, bloccato);
                            }
                        });
                });
            });
    }

    fn impostazioni(
        &mut self,
        ui: &mut Ui,
        catalogo: Option<&diretto::Catalogo>,
        pronto: bool,
        bloccato: bool,
    ) {
        ui.label(titolo("Local server", 21.));
        ui.label(testo(
            "llama.cpp · One model and one request at a time",
            14.,
            TENUE,
        ));
        ui.add_space(10.);
        let Some(c) = catalogo else {
            ui.label(testo(
                "Looking for llama-server and local GGUF files…",
                14.,
                TENUE,
            ));
            return;
        };
        if let Some(e) = &c.errore {
            ui.label(testo(e, 14., AVVISO));
        }
        if c.disco.is_empty() {
            ui.label("Place a GGUF in the models folder next to the app and reopen it.");
            return;
        }
        ui.add_enabled_ui(!bloccato && !self.attivo() && c.disponibile(), |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().interact_size.y = 31.;
            sezione(ui, "GGUF model");
            let nome = if self.modello.is_empty() {
                "Choose a model"
            } else {
                breve(&self.modello)
            };
            let larghezza = ui.available_width();
            ComboBox::from_id_salt("server-model")
                .width(larghezza)
                .selected_text(nome)
                .truncate()
                .show_ui(ui, |ui| {
                    ui.set_max_width(larghezza - 12.);
                    for m in &c.disco {
                        if ui
                            .add(
                                Button::selectable(self.modello == m.nome, breve(&m.nome))
                                    .truncate(),
                            )
                            .on_hover_text(&m.nome)
                            .clicked()
                        {
                            self.modello.clone_from(&m.nome);
                        }
                    }
                })
                .response
                .on_hover_text(&self.modello);
            let modello = c.disco.iter().find(|m| m.nome == self.modello);
            if let Some(m) = modello {
                ui.label(mono(
                    format!("{} · {} on disk", m.quant, gib(m.peso)),
                    12.,
                    TENUE,
                ));
            }
            sezione(ui, "Profile");
            ComboBox::from_id_salt("server-profile")
                .width(larghezza)
                .selected_text(
                    runtime::PROFILES
                        .iter()
                        .find(|(id, _)| *id == self.profilo)
                        .map_or(self.profilo, |(_, nome)| *nome),
                )
                .show_ui(ui, |ui| {
                    for &(id, nome) in runtime::PROFILES {
                        ui.selectable_value(&mut self.profilo, id, nome);
                    }
                });
            if self.profilo == "hermes" {
                ui.label(testo(
                    "Hermes requires a configured context of at least 64,000 tokens.",
                    13.,
                    TENUE,
                ));
            }
            sezione(ui, "Hardware");
            let etichetta = match self.dispositivo.as_str() {
                "auto" => "Automatic",
                "cpu" => "CPU",
                id => id,
            };
            ComboBox::from_id_salt("server-device")
                .width(larghezza)
                .selected_text(etichetta)
                .show_ui(ui, |ui| {
                    ui.set_max_width(larghezza - 12.);
                    ui.selectable_value(&mut self.dispositivo, "auto".into(), "Automatic");
                    ui.selectable_value(&mut self.dispositivo, "cpu".into(), "CPU");
                    for d in c.dispositivi.iter().filter(|d| d.id.starts_with("Vulkan")) {
                        ui.selectable_value(
                            &mut self.dispositivo,
                            d.id.clone(),
                            format!("{} · {}", d.id, d.nome),
                        );
                    }
                });
            if self.dispositivo != "auto" {
                ui.horizontal(|ui| {
                    ui.label(testo("Context size", 14., TENUE));
                    if self.profilo == "hermes" {
                        ui.label(mono("64000", 13., TESTO));
                    } else {
                        let limite = modello
                            .and_then(|m| m.massimo)
                            .unwrap_or(64_000)
                            .clamp(512, 64_000);
                        ui.add(
                            DragValue::new(&mut self.contesto)
                                .range(512..=limite as u32)
                                .speed(256),
                        );
                        self.contesto = (self.contesto / 256).max(2) * 256;
                    }
                });
                if self.dispositivo != "cpu" {
                    ui.horizontal(|ui| {
                        ui.label(testo("GPU layers", 14., TENUE));
                        let max = diretto::massimo_strati(modello.and_then(|m| m.blocchi));
                        ui.add(DragValue::new(&mut self.strati).range(1..=max));
                    });
                }
            } else {
                ui.label(testo(
                    "Automatic uses a matching confirmed profile when available.",
                    13.,
                    TENUE,
                ));
            }
            ui.add_space(8.);
            ui.separator();
            ui.add_space(6.);
            sezione(ui, "Optimization");
            ui.label(testo(
                format!(
                    "Search uses automatic settings on test port {} and can take several minutes.",
                    config::test_port()
                ),
                13.,
                TENUE,
            ));
            ui.add_enabled_ui(pronto, |ui| {
                for (agente, titolo) in [
                    (false, "Optimize for my hardware"),
                    (true, "Optimize for AI Agents"),
                ] {
                    if tasto(
                        ui,
                        Tipo::Normale,
                        Icona::Lampo,
                        titolo,
                        vec2(ui.available_width(), 35.),
                    )
                    .clicked()
                    {
                        if agente {
                            self.profilo = "agent";
                        }
                        self.dispositivo = "auto".into();
                        if let Err(e) = self.avvia(ui.ctx(), true) {
                            self.errore = Some(e);
                        }
                    }
                }
            });
        });
    }

    fn monitor(&mut self, ui: &mut Ui, ram: Option<u64>, bloccato: bool) {
        let copiato = self
            .copiato
            .filter(|(_, t)| t.elapsed() < Duration::from_secs(2))
            .map(|(c, _)| c);
        ui.label(titolo("Connection", 21.));
        ui.horizontal_wrapped(|ui| {
            ui.label(testo("Port", 14., TENUE));
            ui.add_enabled(
                !self.attivo() && !bloccato,
                TextEdit::singleline(&mut self.porta)
                    .char_limit(5)
                    .desired_width(68.),
            );
            ui.label(testo("Local access only", 13., TENUE));
        });
        if let Some(porta) = self.porta_valida() {
            let url = format!("http://127.0.0.1:{porta}/v1");
            ui.horizontal_wrapped(|ui| {
                ui.label(mono(&url, 13., CIANO));
                let etichetta = if copiato == Some("url") {
                    "Copied"
                } else {
                    "Copy URL"
                };
                if ui.add_enabled(!bloccato, Button::new(etichetta)).clicked() {
                    ui.ctx().copy_text(url);
                    self.copiato = Some(("url", Instant::now()));
                    ui.ctx().request_repaint_after(Duration::from_secs(2));
                }
            });
        } else {
            ui.label(testo(
                "Enter a port between 1 and 65535, separate from Ollama and tests.",
                13.,
                AVVISO,
            ));
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(testo("Model alias", 14., TENUE));
            let alias = self.dati["alias"].as_str().unwrap_or("inferenza-local");
            ui.label(mono(alias, 13., TESTO));
        });
        ui.add_space(4.);
        sezione(ui, "API key");
        ui.horizontal_wrapped(|ui| {
            if let Some(chiave) = self.chiave {
                ui.label(mono("••••••••••••", 14., TENUE));
                let etichetta = if copiato == Some("key") {
                    "Copied"
                } else {
                    "Copy key"
                };
                if ui
                    .add_enabled(!bloccato, Button::new(etichetta))
                    .on_hover_text(
                        "Only paste into a trusted client. Clipboard history may retain a copy.",
                    )
                    .clicked()
                {
                    ui.ctx().copy_text(hex(chiave));
                    self.copiato = Some(("key", Instant::now()));
                    ui.ctx().request_repaint_after(Duration::from_secs(2));
                }
            }
            let azione = if self.chiave.is_some() {
                "Regenerate"
            } else {
                "Generate key"
            };
            if ui
                .add_enabled(!bloccato && !self.attivo(), Button::new(azione))
                .on_disabled_hover_text("Stop the server before changing its key.")
                .clicked()
            {
                match runtime::new_key() {
                    Ok(k) => {
                        self.chiave = Some(k);
                        self.copiato = None;
                    }
                    Err(e) => self.errore = Some(e),
                }
            }
        });
        ui.label(testo(
            "Start generates a key if needed. Stop the server to regenerate it. Closing the app discards it.",
            13.,
            TENUE,
        ));
        ui.add_space(10.);
        ui.separator();
        ui.add_space(8.);
        ui.label(titolo(
            if self.attivo() {
                "Live activity"
            } else {
                "Activity"
            },
            17.,
        ));
        let dati = &self.dati;
        let memoria = if self.attivo() {
            dati["free_bytes"].as_u64().or(ram)
        } else {
            ram
        };
        let valore = |campo: &str| match &dati[campo] {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => "—".into(),
        };
        let tps = |campo: &str| dati[campo].as_f64().map(|n| format!("{n:.2} tok/s"));
        let cache = if dati["k"].is_null() && dati["v"].is_null() {
            "—".into()
        } else {
            format!("K {} · V {}", valore("k"), valore("v"))
        };
        let riga = |ui: &mut Ui, etichetta: &str, misura: Option<String>| {
            ui.horizontal(|ui| {
                ui.label(testo(etichetta, 14., TENUE));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let t = misura.as_deref().unwrap_or("—");
                    ui.add(
                        Label::new(mono(t, 13., if t == "—" { TENUE } else { CIANO })).truncate(),
                    )
                    .on_hover_text(t);
                });
            });
        };
        riga(ui, "Available RAM", memoria.map(gib));
        if !self.attivo() && !dati.is_null() {
            ui.label(testo("Last run", 13., TENUE));
        }
        riga(ui, "Model", Some(valore("model")));
        riga(ui, "Profile", Some(valore("profile")));
        riga(ui, "Device", Some(valore("device")));
        riga(ui, "Context size", Some(valore("context")));
        riga(ui, "GPU layers", Some(valore("layers")));
        riga(ui, "KV cache", Some(cache));
        riga(
            ui,
            "GPU compute",
            dati["gpu_compute_pct"].as_f64().map(|n| format!("{n:.1}%")),
        );
        riga(ui, "Prompt", tps("prompt_tps"));
        riga(ui, "Generation", tps("generation_tps"));
        riga(ui, "Requests", Some(valore("requests")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn esempio() -> Server {
        let porta = (8080..=8082)
            .find(|p| ![config::user_port(), config::test_port()].contains(p))
            .unwrap();
        Server {
            modello: "demo model".into(),
            porta: porta.to_string(),
            chiave: Some([0xab; 16]),
            ..Server::default()
        }
    }

    #[test]
    fn profili_automatici_rispettati_e_chiave_separata() {
        let mut s = esempio();
        for &(id, _) in runtime::PROFILES {
            s.profilo = id;
            let a = s.argomenti(false).unwrap();
            assert!(a.windows(2).any(|p| p == ["--profile", id]));
            assert!(!a
                .iter()
                .any(|v| matches!(v.as_str(), "--context" | "--layers")));
            assert!(!a.join(" ").contains(&hex(s.chiave.unwrap())));
        }
        s.dispositivo = "cpu".into();
        s.profilo = "hermes";
        let a = s.argomenti(false).unwrap();
        assert!(a.windows(2).any(|p| p == ["--context", "64000"]));
        assert!(!a.iter().any(|v| v == "--layers"));
        s.dispositivo = "Vulkan0".into();
        let a = s.argomenti(false).unwrap();
        assert!(a.windows(2).any(|p| p == ["--layers", "12"]));
    }

    #[test]
    fn ottimizzazione_non_riutilizza_la_porta_di_produzione() {
        let mut s = esempio();
        s.profilo = "agent";
        for p in [
            "0".into(),
            "65536".into(),
            config::user_port().to_string(),
            config::test_port().to_string(),
        ] {
            s.porta = p;
            assert!(s.argomenti(false).is_err());
            assert_eq!(
                s.argomenti(true).unwrap(),
                ["optimize", "--model", "demo model", "--profile", "agent"]
            );
        }
    }

    #[test]
    fn telemetria_parziale_senza_dati_privati() {
        let key = [0xab; 16];
        let mut v = json!({});
        aggiorna_campione(
            &mut v,
            &json!({"state":"ready","requests":1,"message":hex(key),"secret":hex(key)}),
            Some(key),
        );
        aggiorna_campione(
            &mut v,
            &json!({"requests":2,"gpu_compute_pct":null}),
            Some(key),
        );
        assert_eq!(v["state"], "ready");
        assert_eq!(v["requests"], 2);
        assert!(!v.to_string().contains(&hex(key)));
        assert!(v.get("secret").is_none());
        aggiorna_campione(&mut v, &json!({"state":"loading"}), Some(key));
        assert!(v.get("requests").is_none());
    }

    #[test]
    fn arresto_server_e_blocco_chat_fino_alla_fine_del_worker() {
        let ctx = Context::default();
        let logo = ctx.load_texture(
            "test",
            ColorImage::filled([1, 1], TESTO),
            TextureOptions::LINEAR,
        );
        let (lavori, comandi) = mpsc::channel();
        let (_, eventi) = mpsc::channel();
        let mut app = App::con_canali(config::user_port(), logo, Canali { lavori, eventi });
        let (tx, fine) = mpsc::channel();
        let stop = Stop::default();
        app.server.lavoro = Some(Lavoro {
            stop: stop.clone(),
            stato: Arc::new(Mutex::new(json!({"state":"loading"}))),
            fine,
            ottimizza: false,
        });
        app.avvia("Unload", Operazione::Scarica);
        assert!(comandi.try_recv().is_err());
        app.server.ferma();
        assert!(stop.interrotto());
        app.server.aggiorna(&ctx);
        assert!(app.occupato());
        tx.send(Ok(())).unwrap();
        app.server.aggiorna(&ctx);
        assert!(!app.occupato());
        assert!(app.stop.is_none());
    }

    #[test]
    fn pannello_server_ad_alti_dpi_e_schermo_stretto() {
        let ctx = Context::default();
        imposta(&ctx);
        let logo = ctx.load_texture(
            "test",
            ColorImage::filled([1, 1], TESTO),
            TextureOptions::LINEAR,
        );
        let mut catalogo = diretto::Catalogo::default();
        let mut s = esempio();
        catalogo.disco.push(Modello {
            nome: s.modello.clone(),
            ..Default::default()
        });
        s.dati = json!({"model": "Long model name ".repeat(20), "warning": "CPU fallback", "requests":3});
        for (size, ppp) in [
            (vec2(780., 500.), 1.5),
            (vec2(460., 380.), 2.),
            (vec2(1150., 615.), 1.),
        ] {
            ctx.set_pixels_per_point(ppp);
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                s.mostra(ctx, logo.id(), Some(&catalogo), Some(1 << 30), true)
            });
            let secret = hex(s.chiave.unwrap());
            let mut start = false;
            for shape in &out.shapes {
                if let Shape::Text(t) = &shape.shape {
                    let label = t.galley.text();
                    assert!(!label.contains(&secret));
                    if label == "Start" {
                        start = true;
                        assert!(shape.clip_rect.contains(t.visual_bounding_rect().center()));
                    }
                }
            }
            assert!(start);
            assert!(!out
                .platform_output
                .commands
                .iter()
                .any(|c| matches!(c, OutputCommand::CopyText(_))));
        }
        assert!(!s.attivo());
    }

    #[test]
    fn copia_esplicita_solo_fuori_dalla_modalita_di_prova() {
        let ctx = Context::default();
        imposta(&ctx);
        let mut s = esempio();
        let render = |s: &mut Server, blocco, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600., 720.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| s.monitor(ui, None, blocco));
                },
            )
        };
        for blocco in [true, false] {
            let frame = render(&mut s, blocco, vec![]);
            let pos = frame
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == "Copy key" => {
                        Some(t.visual_bounding_rect().center())
                    }
                    _ => None,
                })
                .unwrap();
            let click = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            let out = render(
                &mut s,
                blocco,
                vec![Event::PointerMoved(pos), click(true), click(false)],
            );
            let key = hex(s.chiave.unwrap());
            assert_eq!(
                out.platform_output
                    .commands
                    .iter()
                    .any(|c| matches!(c, OutputCommand::CopyText(t) if t == &key)),
                !blocco
            );
        }
    }
}
