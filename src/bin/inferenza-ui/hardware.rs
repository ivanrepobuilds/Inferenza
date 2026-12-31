use super::*;

impl App {
    pub(super) fn scelta_motore(&mut self, ui: &mut Ui) {
        let abilitato = !self.occupato() && self.porta != ottimizzatore::config::test_port();
        let disponibile = self.catalogo.as_ref().is_some_and(|c| c.disponibile());
        ui.horizontal(|ui| {
            ui.label(titolo("Engine", 17.));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(abilitato, |ui| {
                    ui.visuals_mut().selection.bg_fill = SELEZIONE;
                    if ui
                        .add_enabled(
                            disponibile,
                            Button::selectable(
                                self.gguf,
                                testo("llama.cpp", 14., if self.gguf { HOVER } else { TENUE }),
                            ),
                        )
                        .on_hover_text(
                            self.catalogo
                                .as_ref()
                                .and_then(|c| c.errore.as_deref())
                                .unwrap_or(if disponibile {
                                    "Open a local GGUF without the Ollama service"
                                } else {
                                    "Looking for llama-server.exe…"
                                }),
                        )
                        .clicked()
                    {
                        self.cambia_motore(true);
                    }
                    if ui
                        .selectable_label(
                            !self.gguf,
                            testo("Ollama", 14., if self.gguf { TENUE } else { HOVER }),
                        )
                        .on_hover_text("Local Ollama models on CPU")
                        .clicked()
                    {
                        self.cambia_motore(false);
                    }
                });
            });
        });
        if !self.gguf {
            return;
        }
        let massimo = diretto::massimo_strati(self.selezionato().and_then(|m| m.blocchi));
        let Some(c) = &self.catalogo else { return };
        let precedente = self.dispositivo.clone();
        ui.add_enabled_ui(abilitato,|ui|{
            ui.horizontal(|ui|{
                simbolo(ui,Icona::Cpu,17.,TENUE);
                ComboBox::from_id_salt("dispositivo")
                    .width(ui.available_width())
                    .selected_text(self.dispositivo.as_ref().map_or_else(||"CPU".to_string(),|d|format!("{} · {}",d.id,d.nome)))
                    .truncate().show_ui(ui,|ui|{
                        ui.set_width(245.);
                        ui.selectable_value(&mut self.dispositivo,None,"CPU");
                        for d in &c.dispositivi {
                            ui.selectable_value(&mut self.dispositivo,Some(d.clone()),format!("{} · {}",d.id,d.nome));
                        }
                        ui.separator();
                        if !c.dispositivi.iter().any(|d|d.npu()){
                            ui.label(testo("No NPU exposed by llama.cpp",12.,TENUE));
                        }
                        ui.label(testo("Only devices recognized by the local engine.",12.,TENUE));
                    });
            });
            self.strati = strati_dopo_selezione(
                precedente.as_ref(),
                self.dispositivo.as_ref(),
                self.strati,
                massimo,
            );
            if self.dispositivo.is_some(){
                ui.horizontal(|ui|{
                    ui.label(testo("Layers to offload",12.,TENUE))
                        .on_hover_text("Limit requested from llama.cpp. On an integrated GPU these layers still use system RAM. Lower the value if errors appear.");
                    ui.add(Slider::new(&mut self.strati, 1..=massimo).logarithmic(true));
                });
            }
        });
        if self.dispositivo.is_some() {
            self.ripiego = None;
        }
        if let Some(e) = &self.ripiego {
            ui.label(testo("Accelerator unavailable · using CPU", 12., AVVISO))
                .on_hover_text(e);
        }
        if let Some(e) = &c.errore {
            ui.label(testo(e, 12., AVVISO));
        }
    }
}

/// Sulla GPU integrata pochi strati lasciano quasi tutto il modello sulla CPU.
/// All'ingresso su un acceleratore si delegano tutti gli strati del modello;
/// lo slider resta modificabile finché si resta su un dispositivo.
fn strati_dopo_selezione(
    precedente: Option<&diretto::Dispositivo>,
    nuovo: Option<&diretto::Dispositivo>,
    strati: u32,
    massimo: u32,
) -> u32 {
    if nuovo.is_some() && precedente.is_none() {
        massimo
    } else if nuovo.is_some() {
        strati.clamp(1, massimo)
    } else {
        strati
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disp(id: &str) -> diretto::Dispositivo {
        diretto::Dispositivo {
            id: id.into(),
            nome: id.into(),
        }
    }

    #[test]
    fn acceleratore_parte_da_tutti_gli_strati_del_modello() {
        let vega = disp("Vulkan0");
        let altra = disp("Vulkan1");
        let npu = disp("NPU0");
        let massimo = diretto::massimo_strati(Some(32));
        assert_eq!(massimo, 33);
        assert_eq!(strati_dopo_selezione(None, Some(&vega), 4, massimo), 33);
        assert_eq!(
            strati_dopo_selezione(Some(&vega), Some(&vega), 16, massimo),
            16
        );
        assert_eq!(
            strati_dopo_selezione(Some(&vega), Some(&altra), 16, massimo),
            16
        );
        assert_eq!(strati_dopo_selezione(Some(&vega), None, 33, massimo), 33);
        assert_eq!(strati_dopo_selezione(None, Some(&npu), 4, massimo), 33);
        assert_eq!(
            strati_dopo_selezione(Some(&npu), Some(&vega), 4, massimo),
            4
        );
        assert_eq!(
            strati_dopo_selezione(Some(&vega), Some(&vega), 99, massimo),
            33
        );
    }
}
