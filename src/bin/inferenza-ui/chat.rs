use super::*;

fn bolla_utente(ui: &mut Ui, messaggio: &str) -> Response {
    // Una riga alta quanto il testo. Con with_layout centrato, la prima
    // bolla assorbirebbe tutta l'altezza rimasta nello ScrollArea.
    let larghezza = ui.available_width();
    ui.allocate_ui_with_layout(
        vec2(larghezza, 0.),
        Layout::right_to_left(Align::Min),
        |ui| {
            Frame::new()
                .inner_margin(Margin::symmetric(14, 10))
                .fill(RILIEVO)
                .stroke((1., BORDO))
                .corner_radius(14)
                .show(ui, |ui| {
                    ui.set_max_width(larghezza * 0.84);
                    let visibile = markdown::normalizza_glifi(messaggio);
                    ui.add(
                        Label::new(testo(visibile.as_ref(), 15., TESTO))
                            .halign(Align::Min)
                            .selectable(true)
                            .wrap(),
                    );
                })
                .response
        },
    )
    .inner
}

#[test]
fn la_prima_bolla_non_riempie_la_chat() {
    let ctx = Context::default();
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(620., 440.))),
        ..Default::default()
    };
    let _ = ctx.run(input, |ctx| {
        CentralPanel::default().show(ctx, |ui| {
            let r = bolla_utente(ui, "What is 17 + 26?").rect;
            assert!(r.height() < 60. && r.width() < 300., "{r:?}");
            let lungo = bolla_utente(ui, &"testo ".repeat(120)).rect;
            assert!(
                lungo.height() > r.height() && lungo.width() <= 560.,
                "{lungo:?}"
            );
        });
    });
}

// Contorno astratto della schermata iniziale. Il disegno è indipendente dai dati del motore.
fn onda(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().min(300.), 80.), Sense::hover());
    if !ui.is_rect_visible(r) {
        return;
    }
    for i in 0..18 {
        let t = i as f32 / 17.;
        let punti = (0..=96)
            .map(|j| {
                let x = j as f32 / 48. - 1.;
                let campana =
                    |centro: f32, ampiezza: f32| (-((x - centro) / ampiezza).powi(2)).exp();
                let y = 0.60 + t * 0.32 * (1. - x * x)
                    - (0.54 - t * 0.32) * campana(-0.15 + 0.40 * t, 0.24)
                    - (0.14 + t * 0.20) * campana(0.35 - 0.68 * t, 0.21)
                    + 0.08 * (x * 12. - t * 3.).sin() * (1. - x * x);
                pos2(r.center().x + x * r.width() * 0.5, r.top() + y * r.height())
            })
            .collect();
        let colore =
            Color32::from_rgb(255, 115 + i * 4, 59 + i * 4).gamma_multiply(0.88 - t * 0.68);
        ui.painter()
            .add(Shape::line(punti, Stroke::new(1.05_f32, colore)));
    }
}

impl App {
    pub(super) fn chat(&mut self, ctx: &Context) {
        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(FONDO)
                    .inner_margin(Margin::symmetric(20, 12)),
            )
            .show(ctx, |ui| {
                let margine = ((ui.available_width() - 760.) * 0.5).max(0.);
                let area = ui.available_rect_before_wrap().shrink2(vec2(margine, 0.));
                ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
                    self.conversazione(ui);
                });
            });
    }

    fn conversazione(&mut self, ui: &mut Ui) {
        if self.sessioni[self.corrente].scambi.is_empty() {
            self.benvenuto(ui);
            return;
        }
        TopBottomPanel::bottom("compositore")
            .frame(Frame::new().fill(FONDO).inner_margin(Margin {
                top: 10,
                ..Default::default()
            }))
            .show_separator_line(false)
            .show_inside(ui, |ui| {
                self.avvisi(ui);
                self.compositore(ui);
            });
        let sess = &self.sessioni[self.corrente];
        ScrollArea::vertical().id_salt(("chat", self.corrente)).stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                ui.set_width(ui.available_width() - 6.);
                for (i, s) in sess.scambi.iter().enumerate() {
                    let streaming = i == sess.scambi.len() - 1 && self.stop.is_some();
                    ui.add_space(6.);
                    bolla_utente(ui, &s.utente);
                    ui.add_space(10.);
                    ui.horizontal(|ui| {
                        logo(ui, self.logo.id(), 23.);
                        ui.add(Label::new(titolo(breve(&s.modello), 15.)).truncate()).on_hover_text(&s.modello);
                    });
                    if streaming && s.testo.is_empty() {
                            ui.label(testo(if self.gguf {self.progresso.as_deref().unwrap_or("Loading…")} else {"Waiting for the first token…"}, 12., TENUE));
                        }
                    ui.push_id(i, |ui| {
                        markdown::mostra(ui, &s.testo, streaming);
                    });
                    if s.interrotto {
                        ui.label(testo("Response interrupted", 12., AVVISO));
                    } else if let Some(m) = s.metriche {
                        let dati = m.pillola();
                        if !dati.is_empty() {
                            ui.label(mono(dati, 12., TENUE)).on_hover_text(if m.diretto {"Tokens and speed from llama.cpp. Time to first text includes startup and GGUF load."} else {"Generation speed and tokens from Ollama. TTFT is derived from total duration and the timestamps of the first fragment and the end."});
                        }
                    }
                    ui.add_space(15.);
                }
            });
    }

    fn benvenuto(&mut self, ui: &mut Ui) {
        let altezza = ui.available_height();
        let avviso = self.errore.is_some() || !self.pronto();
        let spazio = altezza - if avviso { 65. } else { 0. } - if self.sistema { 95. } else { 0. };
        let disegno = spazio >= 350.;
        let intestazione = spazio >= 255.;
        let ingombro = if disegno {
            335.
        } else if intestazione {
            237.
        } else {
            150.
        };
        ScrollArea::vertical()
            .id_salt("inizio")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(((spazio - ingombro) * 0.42).max(0.));
                if intestazione {
                    ui.vertical_centered(|ui| {
                        if disegno {
                            onda(ui);
                            ui.add_space(6.);
                        }
                        ui.label(titolo(
                            "Start a conversation",
                            if ui.available_width() > 425. {
                                32.
                            } else {
                                26.
                            },
                        ));
                        ui.label(testo(
                            "Messages stay on this PC until you close the app.",
                            14.,
                            TENUE,
                        ));
                    });
                    ui.add_space(18.);
                }
                self.avvisi(ui);
                self.compositore(ui);
            });
    }

    fn avvisi(&mut self, ui: &mut Ui) {
        if let Some(p) = &self.progresso {
            if self.stop.is_none() {
                ui.horizontal_wrapped(|ui| {
                    ui.add(Spinner::new().color(CIANO).size(16.));
                    ui.label(testo(p, 13., CIANO));
                });
                if self.chiusura {
                    ui.label(testo(
                        "Closing after the test and unload finish.",
                        12.,
                        AVVISO,
                    ));
                    if ui.button("Stay open").clicked() {
                        self.chiusura = false;
                    }
                }
            }
        }
        let avviso = if self.rilevato && !self.online() && !self.gguf {
            Some(format!(
                "Ollama is unavailable on port {}. You can choose llama.cpp in the Engine panel.",
                self.porta
            ))
        } else if self.online() && self.selezionato().is_none_or(|m| m.motivo.is_some()) {
            Some(if self.gguf && self.modelli().is_empty() {
                "No GGUF found. Put a file in the models folder next to the app and reopen it."
                    .into()
            } else if self.modello.is_empty() {
                "No model selected. Check RAM and local models in the Engine panel.".into()
            } else {
                "The model is no longer available. Choose another one.".into()
            })
        } else {
            None
        };
        let rimovibile = avviso.is_none();
        if let Some(t) = avviso.or_else(|| self.errore.clone()) {
            Frame::new()
                .fill(ERRORE.gamma_multiply(0.10))
                .inner_margin(9)
                .corner_radius(6)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ScrollArea::vertical()
                        .id_salt("avviso")
                        .max_height(68.)
                        .show(ui, |ui| {
                            ui.horizontal_top(|ui| {
                                if rimovibile
                                    && tasto(ui, Tipo::Nudo, Icona::Chiudi, "", vec2(23., 23.))
                                        .clicked()
                                {
                                    self.errore = None;
                                }
                                ui.add(Label::new(testo(t, 13., TESTO)).wrap());
                            });
                        });
                });
        }
    }

    fn compositore(&mut self, ui: &mut Ui) {
        let id = Id::new(("bozza", self.corrente));
        let fuoco = ui.memory(|m| m.has_focus(id));
        let mut invia = fuoco && ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Enter));
        let pronto = self.pronto() && !self.sessioni[self.corrente].bozza.trim().is_empty();
        let bordo = if fuoco {
            Color32::from_rgb(151, 96, 69)
        } else {
            BORDO
        };
        let sessione = &mut self.sessioni[self.corrente];
        Frame::new()
            .inner_margin(Margin::symmetric(14, 13))
            .corner_radius(17)
            .fill(SUPERFICIE)
            .stroke((1., bordo))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if self.sistema {
                    ui.label(testo("System prompt", 12., CIANO));
                    ScrollArea::vertical()
                        .max_height(75.)
                        .id_salt("istruzioni")
                        .show(ui, |ui| {
                            ui.add(
                                TextEdit::multiline(&mut sessione.sistema)
                                    .desired_rows(2)
                                    .desired_width(f32::INFINITY)
                                    .hint_text("Optional instructions for this session…"),
                            );
                        });
                    ui.separator();
                }
                ScrollArea::vertical()
                    .max_height(115.)
                    .id_salt("editor")
                    .show(ui, |ui| {
                        let editor = ui.add(
                            TextEdit::multiline(&mut sessione.bozza)
                                .id(id)
                                .frame(false)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY)
                                .font(FontId::proportional(16.))
                                .hint_text(testo("Write a message…", 16., TENUE)),
                        );
                        if self.scrivi {
                            editor.request_focus();
                            self.scrivi = false;
                        }
                    });
                ui.horizontal(|ui| {
                    let sistema = if sessione.sistema.trim().is_empty() {
                        "System"
                    } else {
                        "System •"
                    };
                    if tasto(
                        ui,
                        if self.sistema {
                            Tipo::Normale
                        } else {
                            Tipo::Nudo
                        },
                        Icona::Sistema,
                        sistema,
                        vec2(90., 30.),
                    )
                    .on_hover_text("Edit the system prompt")
                    .clicked()
                    {
                        self.sistema = !self.sistema;
                        self.scrivi = !self.sistema;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(stop) = &self.stop {
                            if tasto(ui, Tipo::Stop, Icona::Stop, "Stop", vec2(84., 34.)).clicked()
                            {
                                stop.interrompi();
                            }
                        } else {
                            ui.add_enabled_ui(pronto, |ui| {
                                invia |=
                                    tasto(ui, Tipo::Primario, Icona::Invio, "Send", vec2(84., 34.))
                                        .on_hover_text("Send with Ctrl + Enter")
                                        .clicked();
                            });
                            if ui.available_width() > 100. {
                                ui.label(testo("Ctrl + Enter", 12., TENUE));
                            }
                        }
                    });
                });
            });
        ui.horizontal(|ui| {
            ui.label(testo(match sessione.caratteri() { 1 => "1 character".to_owned(), n => format!("{n} characters") }, 12.5, TENUE))
                .on_hover_text("Characters in the system prompt, completed messages, and draft. The engine may truncate the context.");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(testo(format!("Context · {} tokens", self.param.conf.contesto), 12.5, TENUE));
            });
        });
        if invia {
            self.invia();
        }
    }
}

#[test]
fn invio_da_tastiera_e_recupero_bozza_tra_schermate() {
    use std::sync::mpsc;
    let ctx = Context::default();
    imposta(&ctx);
    let logo = ctx.load_texture(
        "logo",
        ColorImage::filled([1, 1], TESTO),
        TextureOptions::LINEAR,
    );
    let (lavori, comandi) = mpsc::channel();
    let (_, eventi) = mpsc::channel();
    let mut app = App::con_canali(config::test_port(), logo, Canali { lavori, eventi });
    app.stato.versione = Some("test".into());
    app.stato.disco.push(Modello {
        nome: "test".into(),
        ..Default::default()
    });
    app.manuale("test".into());
    let disegna = |app: &mut App, dimensioni, events| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, dimensioni)),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| app.chat(ctx));
    };
    let stretta = vec2(404., 414.);
    let larga = vec2(1180., 720.);
    disegna(&mut app, stretta, vec![]);
    disegna(&mut app, stretta, vec![Event::Text("Città".into())]);
    assert_eq!(app.sessioni[0].titolo(), "Città");
    assert!(comandi.try_recv().is_err());
    disegna(
        &mut app,
        larga,
        vec![Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::CTRL,
        }],
    );
    assert!(matches!(comandi.try_recv(), Ok(Operazione::Chat(..))));
    disegna(&mut app, larga, vec![]);
    assert!(ctx.memory(|m| m.has_focus(Id::new(("bozza", 0usize)))));
    app.fine(Err("Errore di prova".repeat(100)));
    disegna(&mut app, stretta, vec![]);
    assert!(app.sessioni[0].scambi.is_empty());
    assert_eq!(app.sessioni[0].bozza, "Città");
    assert!(comandi.try_recv().is_err());
}
