use super::*;
use ottimizzatore::{config, ottimizza::ram_margin};

fn barra() -> Frame {
    Frame::new()
        .fill(SUPERFICIE)
        .inner_margin(Margin::symmetric(14, 0))
}

impl App {
    pub(super) fn titolo(&mut self, ctx: &Context, estesa: bool) {
        TopBottomPanel::top("titolo")
            .frame(barra())
            .exact_height(54.)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let spazio = if estesa { 232. } else { 30. };
                    ui.allocate_ui_with_layout(
                        vec2(spazio, 34.),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            if estesa {
                                logo(ui, self.logo.id(), 32.);
                                ui.label(titolo("Inference", 21.));
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if tasto(ui, Tipo::Nudo, Icona::Pannello, "", vec2(30., 30.))
                                    .on_hover_text("Expand or collapse the sidebar")
                                    .clicked()
                                {
                                    self.laterale = !estesa;
                                    if self.laterale && ctx.screen_rect().width() < 1060. {
                                        self.motore = false;
                                    }
                                }
                            });
                        },
                    );
                    ui.add_space(24.);
                    simbolo(ui, Icona::Strati, 19., RUGGINE);
                    let modello = if self.modello.is_empty() {
                        "No model selected"
                    } else {
                        breve(&self.modello)
                    };
                    ui.allocate_ui_with_layout(
                        vec2((ui.available_width() - 385.).max(48.), 32.),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.add(Label::new(titolo(modello, 16.)).truncate())
                                .on_hover_text(modello);
                        },
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let prova = self.porta == config::test_port();
                        ui.add_enabled_ui(!prova && self.progresso.is_none(), |ui| {
                            let tipo = if self.server.attivo() {
                                Tipo::Normale
                            } else {
                                Tipo::Nudo
                            };
                            if tasto(ui, tipo, Icona::Sistema, "Server", vec2(98., 34.))
                                .on_hover_text("Manage the local llama.cpp server")
                                .on_disabled_hover_text(if prova {
                                    "Server unavailable in test mode"
                                } else {
                                    "Wait for the current operation to finish"
                                })
                                .clicked()
                            {
                                self.server.apri(if self.gguf { &self.modello } else { "" });
                                self.mostra_rapporto = false;
                                ctx.request_repaint();
                            }
                        });
                        if tasto(
                            ui,
                            if self.motore {
                                Tipo::Normale
                            } else {
                                Tipo::Nudo
                            },
                            Icona::Regola,
                            "Engine",
                            vec2(98., 34.),
                        )
                        .clicked()
                        {
                            self.motore = !self.motore;
                        }
                        ui.add_space(6.);
                        let (stato, c) = if self.gguf {
                            ("GGUF · local".into(), OK)
                        } else if !self.rilevato {
                            ("Connecting…".into(), TENUE)
                        } else if self.stato.online() {
                            (format!("localhost:{}", self.porta), OK)
                        } else {
                            ("Offline".into(), ERRORE)
                        };
                        ui.horizontal(|ui| {
                            punto(ui, c);
                            ui.label(testo(stato, 13., if c == ERRORE { ERRORE } else { TENUE }));
                        })
                        .response
                        .on_hover_text(if self.gguf {
                            "llama.cpp uses the test port during the response"
                        } else {
                            self.stato
                                .errore
                                .as_deref()
                                .unwrap_or("Local Ollama connection")
                        });
                    });
                });
            });
    }

    pub(super) fn piede(&self, ctx: &Context) {
        TopBottomPanel::bottom("telemetria")
            .frame(barra())
            .exact_height(32.)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if self.server.attivo() {
                        self.server.indicatore(ui);
                        ui.label(testo("Open Server to stop it and resume chat.", 13., TENUE));
                        return;
                    }
                    let mut status = TENUE;
                    let versione = if self.gguf {
                        status = OK;
                        format!(
                            "llama.cpp · {}",
                            self.dispositivo.as_ref().map_or("CPU", |d| d.id.as_str())
                        )
                    } else if let Some(v) = &self.stato.versione {
                        status = if self.stato.online() { OK } else { ERRORE };
                        format!("Ollama {v}")
                    } else if self.rilevato {
                        status = ERRORE;
                        "Ollama offline".into()
                    } else {
                        "Ollama".into()
                    };
                    punto(ui, status);
                    ui.add(Label::new(testo(&versione, 13., TENUE)).truncate())
                        .on_hover_text(versione);
                    ui.separator();
                    if let Some(r) = &self.stato.ram {
                        ui.label(testo(
                            format!(
                                "RAM   {} used    /    {} free",
                                gib(r.totale - r.disponibile),
                                gib(r.disponibile)
                            ),
                            13.,
                            if r.disponibile < ram_margin() {
                                AVVISO
                            } else {
                                TESTO
                            },
                        ));
                    } else {
                        ui.label(mono("RAM n/a", 12., TENUE));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let velocita = if self.stop.is_some() {
                            "Running".to_owned()
                        } else {
                            self.velocita
                                .map_or_else(|| "— tok/s".into(), |v| format!("{v:.1} tok/s"))
                        };
                        ui.label(mono(velocita, 12., CIANO)).on_hover_text(
                            "Last completed response, according to the local engine",
                        );
                        ui.separator();
                        let (nome, c) = match &self.stato.caricati[..] {
                            _ if self.gguf && self.stop.is_some() => {
                                ("GGUF session active".into(), CIANO)
                            }
                            [] if self.gguf => ("GGUF idle".into(), TENUE),
                            [] if self.stop.is_some() => ("Loading".into(), CIANO),
                            [] if !self.stato.online() => ("Model RAM n/a".into(), TENUE),
                            [] => ("No model in RAM".into(), TENUE),
                            [m] => (format!("{} in RAM", breve(&m.nome)), OK),
                            lista => (format!("{} models in RAM", lista.len()), AVVISO),
                        };
                        ui.add(Label::new(testo(&nome, 13., c)).truncate())
                            .on_hover_text(nome);
                    });
                });
            });
    }

    pub(super) fn lato(&mut self, ctx: &Context, estesa: bool) {
        let larghezza = if estesa { 260. } else { 58. };
        SidePanel::left("sessioni")
            .resizable(false)
            .exact_width(larghezza)
            .frame(
                Frame::new()
                    .fill(SUPERFICIE)
                    .inner_margin(Margin::symmetric(if estesa { 14 } else { 9 }, 16)),
            )
            .show(ctx, |ui| {
                ui.add_enabled_ui(!self.occupato(), |ui| {
                    if tasto(
                        ui,
                        Tipo::Normale,
                        Icona::Piu,
                        if estesa { "New session" } else { "" },
                        vec2(ui.available_width(), 39.),
                    )
                    .on_hover_text("New session")
                    .clicked()
                    {
                        self.nuova_sessione();
                    }
                });
                if estesa {
                    TopBottomPanel::bottom("profilo")
                        .frame(Frame::new().fill(SUPERFICIE))
                        .show_separator_line(false)
                        .show_inside(ui, |ui| {
                            self.memoria(ui);
                            ui.add_space(8.);
                            ui.separator();
                            ui.add_space(4.);
                            sezione(ui, if self.gguf { "GGUF model" } else { "Profile" });
                            ui.add_enabled_ui(!self.occupato() && self.online(), |ui| {
                                ui.spacing_mut().interact_size.y = 34.;
                                let nome = if self.selezione_auto {
                                    "Automatic choice"
                                } else if self.gguf {
                                    "Manual GGUF"
                                } else {
                                    profilo(&self.modello).unwrap_or("Custom")
                                };
                                let mut scelto = None;
                                let mut automatico = false;
                                ComboBox::from_id_salt("scelta-profilo")
                                    .width(ui.available_width())
                                    .selected_text(nome)
                                    .show_ui(ui, |ui| {
                                        ui.set_max_width(224.);
                                        automatico = ui
                                            .selectable_label(
                                                self.selezione_auto,
                                                "Automatic choice",
                                            )
                                            .clicked();
                                        for m in self.modelli() {
                                            if m.motivo.is_none() {
                                                let p = if self.gguf {
                                                    breve(&m.nome)
                                                } else {
                                                    profilo(&m.nome).unwrap_or(breve(&m.nome))
                                                };
                                                if ui
                                                    .add(
                                                        Button::selectable(
                                                            !self.selezione_auto
                                                                && m.nome == self.modello,
                                                            p,
                                                        )
                                                        .truncate(),
                                                    )
                                                    .on_hover_text(&m.nome)
                                                    .clicked()
                                                {
                                                    scelto = Some(m.nome.clone());
                                                }
                                            }
                                        }
                                    });
                                if automatico {
                                    self.selezione_auto = true;
                                    self.suggerisci();
                                } else if let Some(nome) = scelto {
                                    self.manuale(nome);
                                }
                            });
                        });
                    ui.add_space(12.);
                    ui.horizontal(|ui| {
                        sezione(ui, "Sessions");
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(mono(self.sessioni.len().to_string(), 12., TENUE));
                        });
                    });
                } else {
                    ui.add_space(8.);
                }
                ui.add_enabled_ui(!self.occupato(), |ui| {
                    ScrollArea::vertical().id_salt("lista").show(ui, |ui| {
                        for i in (0..self.sessioni.len()).rev() {
                            let titolo = self.sessioni[i].titolo();
                            let selezionata = self.corrente == i;
                            let (r, risp) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 37.),
                                Sense::click(),
                            );
                            let p = ui.painter();
                            if selezionata || risp.hovered() || risp.has_focus() {
                                p.rect_filled(r, 8., if selezionata { SELEZIONE } else { RILIEVO });
                            }
                            if risp.has_focus() {
                                p.rect_stroke(r, 8., (1., HOVER), StrokeKind::Inside);
                            }
                            icona(
                                p,
                                Icona::Chat,
                                pos2(r.left() + 20., r.center().y),
                                16.,
                                if selezionata { HOVER } else { TENUE },
                            );
                            if estesa {
                                p.with_clip_rect(r.shrink(4.)).text(
                                    r.left_center() + vec2(37., 0.),
                                    Align2::LEFT_CENTER,
                                    &titolo,
                                    FontId::proportional(14.),
                                    if selezionata { HOVER } else { TENUE },
                                );
                            }
                            if risp
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text(titolo)
                                .clicked()
                            {
                                self.cambia_sessione(i);
                            }
                        }
                    });
                });
            });
    }

    pub(super) fn motore(&mut self, ctx: &Context, estesa: bool) {
        SidePanel::right("motore")
            .exact_width(318.)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(SUPERFICIE)
                    .inner_margin(Margin::symmetric(18, 15)),
            )
            .show(ctx, |ui| {
                let h = ui.available_height();
                let gap = if h < 510. { 2. } else { 10. };
                if h < 460. {
                    ui.spacing_mut().item_spacing.y = 3.;
                    ui.spacing_mut().interact_size.y = 21.;
                    ui.spacing_mut().button_padding.y = 3.;
                }
                if !self.gguf {
                    TopBottomPanel::bottom("azioni-motore")
                        .frame(Frame::new().fill(SUPERFICIE).inner_margin(Margin {
                            top: 10,
                            ..Default::default()
                        }))
                        .show_separator_line(false)
                        .show_inside(ui, |ui| self.prove(ui));
                }
                ScrollArea::vertical()
                    .id_salt("impostazioni")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.scelta_motore(ui);
                        ui.add_space(gap);
                        self.scelta_modello(ui);
                        ui.add_space(gap);
                        ui.separator();
                        ui.add_space(gap);
                        self.regolazione(ui);
                        if self.gguf {
                            ui.add_space(gap);
                            self.prove(ui);
                        }
                        if !estesa {
                            ui.add_space(gap);
                            ui.separator();
                            ui.add_space(12.);
                            self.memoria(ui);
                        }
                    });
            });
    }

    fn segnale(&self, m: &Modello) -> (Color32, &'static str) {
        if self.gguf && self.ram_llama.is_some() && self.modello == m.nome {
            return (OK, "GGUF loaded");
        }
        // Windows sottrae i byte in fase di caricamento, prima che /ps
        // esponga il modello. Evitiamo di contarli una seconda volta.
        if self.stop.is_some()
            && self.modello == m.nome
            && (self.gguf || !self.stato.caricato(&m.nome))
        {
            return (CIANO, "Loading");
        }
        let Some(r) = &self.stato.ram else {
            return (TENUE, "RAM not detected");
        };
        let necessario = if !self.gguf && self.stato.caricato(&m.nome) {
            0
        } else {
            m.peso
        };
        if r.disponibile < necessario {
            (ERRORE, "Insufficient RAM")
        } else if r.disponibile < necessario.saturating_add(ram_margin()) {
            (AVVISO, "Reduced RAM margin")
        } else if necessario == 0 {
            (OK, "Loaded in RAM")
        } else {
            (OK, "RAM available")
        }
    }

    fn scelta_modello(&mut self, ui: &mut Ui) {
        ui.scope(|ui| {
            ui.set_width(ui.available_width());
            sezione(
                ui,
                if self.gguf {
                    "GGUF file"
                } else {
                    "Local model"
                },
            );
            let selezionato = self.selezionato();
            let mut scelta = None;
            let mut automatico = false;
            ui.add_enabled_ui(!self.occupato() && self.online(), |ui| {
                ui.spacing_mut().interact_size.y = 31.;
                ComboBox::from_id_salt("modello")
                    .width(ui.available_width())
                    .selected_text(selezionato.map_or("No model", |m| breve(&m.nome)))
                    .truncate()
                    .show_ui(ui, |ui| {
                        ui.set_width(258.);
                        automatico = ui
                            .selectable_label(self.selezione_auto, "Automatic choice")
                            .clicked();
                        ui.separator();
                        for m in self.modelli() {
                            let (colore, stato) = self.segnale(m);
                            let abilitato = m.motivo.is_none();
                            let colore = if abilitato { colore } else { TENUE };
                            ui.horizontal(|ui| {
                                punto(ui, colore);
                                let risposta = ui.add_enabled(
                                    abilitato,
                                    Button::selectable(self.modello == m.nome, breve(&m.nome))
                                        .truncate(),
                                );
                                if risposta.on_hover_text(&m.nome).clicked() {
                                    scelta = Some(m.nome.clone());
                                }
                            });
                            ui.label(mono(format!("{} · {}", m.quant, gib(m.peso)), 12., TENUE));
                            ui.label(testo(m.motivo.as_deref().unwrap_or(stato), 12., colore));
                            ui.separator();
                        }
                    })
                    .response
                    .on_hover_text(&self.modello);
            });
            if let Some(m) = selezionato {
                let (c, stato) = self.segnale(m);
                ui.horizontal(|ui| {
                    ui.add(Label::new(mono(&m.quant, 12., TENUE)).truncate());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(mono(format!("{} on disk", gib(m.peso)), 12., TENUE));
                    });
                })
                .response
                .on_hover_text(stato);
                ui.horizontal(|ui| {
                    punto(ui, c);
                    ui.label(testo(stato, 13., c));
                });
            }
            if self.selezione_auto && !self.motivazione.is_empty() {
                ui.add(Label::new(testo(&self.motivazione, 13., TENUE)).truncate())
                    .on_hover_text(&self.motivazione);
            }
            if automatico {
                self.selezione_auto = true;
                self.suggerisci();
            } else if let Some(nome) = scelta {
                self.manuale(nome);
            }
            if self.gguf || self.stato.caricati.is_empty() {
                return;
            }
            ui.add_enabled_ui(!self.occupato(), |ui| {
                if tasto(
                    ui,
                    Tipo::Normale,
                    Icona::Scarica,
                    "Unload from RAM",
                    vec2(ui.available_width(), 32.),
                )
                .clicked()
                {
                    self.avvia("Unloading from RAM", Operazione::Scarica);
                }
            });
        });
    }

    fn regolazione(&mut self, ui: &mut Ui) {
        let occupato = self.occupato();
        ui.scope(|ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(titolo("Tuning", 17.));
                ui.label(testo(
                    if self.auto { "Automatic" } else { "Manual" },
                    13.,
                    TENUE,
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_enabled_ui(!occupato && !self.modello.is_empty(), |ui| {
                        let (r, risp) = ui.allocate_exact_size(vec2(38., 21.), Sense::click());
                        if risp.has_focus() {
                            ui.painter().rect_stroke(
                                r.expand(2.),
                                13.,
                                (1., HOVER),
                                StrokeKind::Outside,
                            );
                        }
                        if risp
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text("Turn automatic tuning on or off")
                            .clicked()
                        {
                            self.auto = !self.auto;
                            self.adattamento.clear();
                            if self.auto {
                                self.param = self.parametri_iniziali();
                            }
                        }
                        ui.painter()
                            .rect_filled(r, 11., if self.auto { RUGGINE } else { GRIGIO });
                        ui.painter().circle_filled(
                            pos2(
                                if self.auto {
                                    r.right() - 10.5
                                } else {
                                    r.left() + 10.5
                                },
                                r.center().y,
                            ),
                            7.5,
                            FONDO,
                        );
                    });
                });
            });
            ui.add_space(2.);
            let manuale = !self.auto && !occupato;
            let p = &mut self.param;
            controllo(
                ui,
                "Temperature",
                "temperature",
                &mut p.temperatura,
                0.0..=2.0,
                manuale,
            );
            controllo(
                ui,
                "Context",
                "num_ctx",
                &mut p.conf.contesto,
                512..=16384,
                manuale,
            );
            controllo(
                ui,
                "CPU threads",
                "num_thread",
                &mut p.conf.thread,
                1..=thread_disponibili(),
                manuale,
            );
            controllo(
                ui,
                "Batch",
                "num_batch",
                &mut p.conf.batch,
                32..=2048,
                manuale,
            );
            if !self.gguf {
                controllo(
                    ui,
                    "Keep alive (min)",
                    "keep_alive",
                    &mut p.minuti,
                    0..=60,
                    manuale,
                );
            }
            if self.auto && !self.adattamento.is_empty() {
                ui.label(testo(&self.adattamento, 12., TENUE));
            } else if self.auto && !self.gguf && profilo(&self.modello) == Some("Optimized") {
                ui.add_space(1.);
                ui.label(mono("Server settings managed by Ollama", 12., CIANO))
                    .on_hover_text(
                        "Flash attention and KV cache depend on server startup options.",
                    );
            }
        });
    }

    fn memoria(&self, ui: &mut Ui) {
        ui.scope(|ui| {
                ui.set_width(ui.available_width());
                let Some(r) = &self.stato.ram else {
                    ui.label("RAM unavailable");
                    return;
                };
                let uso = r.totale - r.disponibile;
                let modello = self.ram_llama.unwrap_or_else(||self.stato.caricati.iter().map(|m|m.peso).sum());
                let sistema = uso.saturating_sub(modello);
                let extra = self.stato.extra_ram().filter(|_| self.ram_llama.is_none() && modello <= uso);
                let differenza = extra.unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.label(titolo("System RAM", 15.));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(mono(format!("{:.0}%", 100. * uso as f64 / r.totale as f64), 14., if r.disponibile < ram_margin() { AVVISO } else { TESTO }));
                    });
                });
                ui.add_space(1.);
                let (riga, _) = ui.allocate_exact_size(vec2(ui.available_width(), 10.), Sense::hover());
                ui.painter().rect_filled(riga, 3., BORDO);
                let mut x = riga.left();
                for (n, c) in [(sistema, GRIGIO), (modello.min(uso)-differenza, RUGGINE), (differenza, CIANO)] {
                    let larg = riga.width() * (n as f64 / r.totale as f64) as f32;
                    if larg > 1. {
                        ui.painter().rect_filled(Rect::from_min_size(pos2(x, riga.top()), vec2(larg - 1., 10.)), 2., c);
                    }
                    x += larg;
                }
                ui.add_space(2.);
                ui.spacing_mut().interact_size.y=18.;
                let ctx = if self.ram_llama.is_some() {format!("{} tok",self.param.conf.contesto)} else {self.stato.caricati.first().and_then(|m| m.contesto).map_or_else(|| "—".into(), |v| format!("{v} tok"))};
                for (nome, valore, c) in [
                    ("System", gib(sistema), GRIGIO),
                    (if self.ram_llama.is_some() || self.gguf && self.stop.is_some() {"llama.cpp process"}else{"Ollama model"}, if self.ram_llama.is_some() || (self.stato.online() && (self.stop.is_none() || modello>0)) { gib(modello) } else { "—".into() }, RUGGINE),
                    ("Above file size",extra.map_or_else(||"—".into(),|n|format!("{:.1} MiB",n as f64/1048576.)),CIANO),
                    (if self.ram_llama.is_some() {"Requested context"}else{"Active context"}, ctx, Color32::TRANSPARENT),
                    ("Free", gib(r.disponibile), if r.disponibile < ram_margin() { AVVISO } else { BORDO }),
                ] {
                    ui.horizontal(|ui| {
                        punto(ui, c);
                        ui.label(testo(nome, 13., TENUE));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(mono(valore, 12., if c == AVVISO { AVVISO } else { TESTO }));
                        });
                    });
                }
            })
            .response
            .on_hover_text(if self.gguf {"During the response Windows reports the resident physical memory of the llama.cpp process, including buffers. Shared GPU RAM may be excluded."} else {"Windows measures available RAM. The model total comes from Ollama. Cyan is RAM above the on-disk size, computed as the difference between /api/ps and /api/tags. Ollama does not isolate KV cache from buffers."});
    }

    fn prove(&mut self, ui: &mut Ui) {
        if self.gguf {
            ui.label(testo("Chat releases the GGUF after each response. Open Server to keep it loaded or optimize it.",12.,TENUE));
            return;
        }
        ui.add_enabled_ui(self.pronto() && self.porta != config::test_port(), |ui| {
            ui.horizontal(|ui| {
                let w = (ui.available_width() - ui.spacing().item_spacing.x) / 2.;
                if tasto(ui, Tipo::Normale, Icona::Misura, "Measure", vec2(w, 39.)).on_hover_text("Release any resident models first. Measure three times on the test port.").clicked() {
                    self.avvia("Preparing the measurement", Operazione::Misura(self.modello.clone(), self.param.conf));
                }
                if tasto(ui, Tipo::Primario, Icona::Lampo, "Optimize", vec2(w, 39.))
                    .on_hover_text("Release any resident models first. Compare configurations on the test port. This can take several minutes.")
                    .clicked()
                {
                    self.avvia("Searching for a configuration", Operazione::Ottimizza(self.modello.clone(), self.param.conf.contesto));
                }
            });
        });
        if self.rapporto.is_some() && ui.button("Latest results").clicked() {
            self.mostra_rapporto = true;
        }
    }

    pub(super) fn risultati(&mut self, ctx: &Context) {
        let Some(r) = &self.rapporto else {
            return;
        };
        let mut usa = None;
        Window::new("Test results").open(&mut self.mostra_rapporto).resizable(false).collapsible(false).default_width(385.).show(ctx, |ui| {
            ui.label(testo(breve(&self.modello), 16., TESTO));
            let m = match r {
                Risultato::Misura(m) => m,
                Risultato::Ricerca(e) => {
                    ui.label(testo(if e.confermata { "Gain confirmed" } else { "No confirmed gain" }, 15., if e.confermata { OK } else { AVVISO }));
                    if let Some(g) = e.guadagno {
                        ui.label(mono(format!("Time reduction {:.1}% · Quality {}/{} → {}/{}", g * 100., e.qualita_prima.0, e.qualita_prima.1, e.qualita_dopo.0, e.qualita_dopo.1), 13., TESTO));
                    }
                    let c = e.configurazione;
                    if let Some(min) = e.ram_minima_confronto.filter(|min| *min < ram_margin()) {
                        ui.label(testo(format!("Low RAM during comparison · {} MiB free",min >> 20), 12., AVVISO));
                    }
                    ui.label(mono(format!("{} · {} thread · batch {}", e.variante.nome, c.thread, c.batch), 12., TENUE));
                    if e.confermata {
                        ui.label("Profile saved in profiles/.");
                        ui.label("You can copy the CPU and context parameters. Server startup options stay unchanged.");
                        if ui.add_enabled(self.progresso.is_none(), Button::new("Use parameters in chat")).clicked() {
                            usa = Some(c);
                        }
                    }
                    &e.misura
                }
                _ => return,
            };
            ui.separator();
            if matches!(r, Risultato::Misura(_)) && m.ram_minima < ram_margin() {
                ui.label(testo("Free RAM fell below the configured margin",12.,AVVISO));
            }
            for (k, v) in [("Read", format!("{:.2} tok/s", m.lettura)), ("Write", format!("{:.2} tok/s", m.scrittura)), ("Model RAM", gib(m.ram_modello)), ("Minimum free RAM", gib(m.ram_minima))] {
                ui.horizontal(|ui| {
                    ui.label(k);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(mono(v, 14., CIANO));
                    });
                });
            }
        });
        if let Some(c) = usa {
            self.auto = false;
            self.param.conf = c;
            self.mostra_rapporto = false;
        }
    }
}

fn controllo<T: egui::emath::Numeric>(
    ui: &mut Ui,
    nome: &str,
    chiave: &str,
    val: &mut T,
    limiti: std::ops::RangeInclusive<T>,
    manuale: bool,
) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            vec2(102., 23.),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_width(102.);
                ui.label(testo(nome, 13.5, TENUE));
            },
        )
        .response
        .on_hover_text(chiave);
        let larghezza = ui.available_width() - 66.;
        let cifre = if T::INTEGRAL { 0 } else { 2 };
        if manuale {
            ui.spacing_mut().slider_width = larghezza;
            ui.visuals_mut().selection.bg_fill = RUGGINE;
            ui.add(
                Slider::new(val, limiti.clone())
                    .show_value(false)
                    .fixed_decimals(cifre)
                    .trailing_fill(true),
            );
            ui.add_sized(
                [58., 23.],
                DragValue::new(val)
                    .range(limiti)
                    .speed(if T::INTEGRAL { 1. } else { 0.01 })
                    .fixed_decimals(cifre),
            );
        } else {
            let (r, _) = ui.allocate_exact_size(vec2(larghezza, 20.), Sense::hover());
            let (a, b) = (limiti.start().to_f64(), limiti.end().to_f64());
            let t = if b > a {
                ((val.to_f64() - a) / (b - a)).clamp(0., 1.) as f32
            } else {
                1.
            };
            let y = r.center().y;
            let x = r.left() + t * r.width();
            ui.painter()
                .line_segment([pos2(r.left(), y), pos2(r.right(), y)], (3., BORDO));
            ui.painter()
                .line_segment([pos2(r.left(), y), pos2(x, y)], (3., RUGGINE));

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(mono(format!("{:.cifre$}", val.to_f64()), 13., TESTO));
            });
        }
    });
}
