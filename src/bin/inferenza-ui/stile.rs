use eframe::egui::{self, *};
use ottimizzatore::sistema::GIB;

pub const FONDO: Color32 = Color32::from_rgb(19, 21, 25);
pub const SUPERFICIE: Color32 = Color32::from_rgb(26, 29, 34);
pub const RILIEVO: Color32 = Color32::from_rgb(37, 41, 48);
pub const BORDO: Color32 = Color32::from_rgb(53, 58, 67);
pub const RUGGINE: Color32 = Color32::from_rgb(255, 143, 85);
pub const HOVER: Color32 = Color32::from_rgb(255, 172, 125);
pub const CIANO: Color32 = Color32::from_rgb(124, 208, 221);
pub const TESTO: Color32 = Color32::from_rgb(243, 244, 246);
pub const TENUE: Color32 = Color32::from_rgb(171, 179, 192);
pub const OK: Color32 = Color32::from_rgb(115, 210, 168);
pub const AVVISO: Color32 = Color32::from_rgb(247, 190, 100);
pub const ERRORE: Color32 = Color32::from_rgb(255, 127, 120);
pub const GRIGIO: Color32 = Color32::from_rgb(112, 124, 142);
pub const SELEZIONE: Color32 = Color32::from_rgb(62, 46, 39);

pub fn semibold() -> FontFamily {
    FontFamily::Name("Figtree Semibold".into())
}

pub fn titolo(t: impl Into<String>, size: f32) -> RichText {
    testo(t, size, TESTO).family(semibold())
}

pub fn imposta(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    for (nome, file, famiglia) in [
        (
            "Figtree",
            include_bytes!("../../../assets/figtree/Regular.ttf").as_slice(),
            FontFamily::Proportional,
        ),
        (
            "Figtree Semibold",
            include_bytes!("../../../assets/figtree/Semibold.ttf").as_slice(),
            semibold(),
        ),
    ] {
        fonts
            .font_data
            .insert(nome.into(), FontData::from_static(file).into());
        let mut elenco = fallback.clone();
        elenco.insert(0, nome.into());
        fonts.families.insert(famiglia, elenco);
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(Theme::Dark);
    ctx.style_mut(|s| {
        s.visuals = Visuals::dark();
        let v = &mut s.visuals;
        v.disabled_alpha = 0.65;
        v.panel_fill = FONDO;
        v.window_fill = RILIEVO;
        v.extreme_bg_color = FONDO;
        v.faint_bg_color = SUPERFICIE;
        v.override_text_color = Some(TESTO);
        v.selection = egui::style::Selection {
            bg_fill: Color32::from_rgb(109, 61, 38),
            stroke: Stroke::new(1.0_f32, HOVER),
        };
        v.hyperlink_color = CIANO;
        v.window_stroke = Stroke::new(1.0_f32, BORDO);
        v.window_corner_radius = 10.into();
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDO);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TENUE);
        for (w, fill, border) in [
            (&mut v.widgets.inactive, RILIEVO, BORDO),
            (&mut v.widgets.hovered, BORDO, GRIGIO),
            (&mut v.widgets.active, BORDO, HOVER),
            (&mut v.widgets.open, BORDO, HOVER),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0_f32, border);
            w.fg_stroke = Stroke::new(1.5_f32, TESTO);
            w.corner_radius = 8.into();
            w.expansion = 0.0;
        }
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.interact_size.y = 24.0;
        s.spacing.button_padding = vec2(10.0, 5.0);
        s.spacing.scroll.bar_width = 5.0;
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(14.0));
        s.text_styles
            .insert(TextStyle::Button, FontId::proportional(14.0));
        s.text_styles
            .insert(TextStyle::Monospace, FontId::monospace(13.0));
    });
}

pub fn gib(bytes: u64) -> String {
    format!("{:.2} GiB", bytes as f64 / GIB)
}

pub fn mono(t: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(t).monospace().size(size).color(color)
}
pub fn testo(t: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(t).size(size).color(color)
}

pub fn sezione(ui: &mut Ui, nome: &str) {
    ui.label(titolo(nome, 15.));
}

pub fn punto(ui: &mut Ui, colore: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 3.6, colore);
}

pub fn logo(ui: &mut Ui, id: TextureId, lato: f32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(lato), Sense::hover());
    ui.painter().image(
        id,
        r,
        Rect::from_min_max(pos2(0.075, 0.075), pos2(0.925, 0.925)),
        Color32::WHITE,
    );
}

#[derive(Clone, Copy)]
pub enum Icona {
    Pannello,
    Regola,
    Chat,
    Piu,
    Invio,
    Stop,
    Scarica,
    Lampo,
    Misura,
    Cpu,
    Chiudi,
    Sistema,
    Strati,
}

/// Pittogrammi lineari su griglia 24x24, indipendenti dai font di Windows.
pub fn icona(p: &Painter, tipo: Icona, centro: Pos2, lato: f32, colore: Color32) {
    let s = lato / 24.0;
    let a = |x: f32, y: f32| centro + vec2(x - 12., y - 12.) * s;
    let tratto = Stroke::new((1.9 * s).max(1.3), colore);
    let linea = |pts: &[(f32, f32)]| {
        p.add(Shape::line(
            pts.iter().map(|&(x, y)| a(x, y)).collect(),
            tratto,
        ));
    };
    let rett = |x, y, w, h| {
        p.rect_stroke(
            Rect::from_min_size(a(x, y), vec2(w, h) * s),
            2.0,
            tratto,
            StrokeKind::Middle,
        );
    };
    match tipo {
        Icona::Pannello => {
            rett(2., 4., 20., 16.);
            linea(&[(9., 4.), (9., 20.)]);
        }
        Icona::Regola => {
            for (y, x) in [(5., 16.), (12., 8.), (19., 14.)] {
                linea(&[(2., y), (x - 2., y)]);
                linea(&[(x + 2., y), (22., y)]);
                p.circle_stroke(a(x, y), 2.2 * s, tratto);
            }
        }
        Icona::Chat => linea(&[
            (3., 5.),
            (4., 4.),
            (20., 4.),
            (21., 5.),
            (21., 16.),
            (20., 17.),
            (9., 17.),
            (3., 21.),
            (3., 5.),
        ]),
        Icona::Piu => {
            linea(&[(4., 12.), (20., 12.)]);
            linea(&[(12., 4.), (12., 20.)]);
        }
        Icona::Invio => {
            linea(&[(4., 11.), (12., 3.), (20., 11.)]);
            linea(&[(12., 3.), (12., 21.)]);
        }
        Icona::Stop => {
            p.rect_filled(
                Rect::from_center_size(centro, Vec2::splat(lato * 0.68)),
                2.,
                colore,
            );
        }
        Icona::Scarica => {
            linea(&[(3., 15.), (12., 4.), (21., 15.), (3., 15.)]);
            linea(&[(3., 20.), (21., 20.)]);
        }
        Icona::Lampo => linea(&[
            (14., 1.),
            (3., 14.),
            (11., 14.),
            (10., 23.),
            (21., 9.),
            (13., 9.),
            (14., 1.),
        ]),
        Icona::Misura => {
            let arco = (0..=24)
                .map(|i| {
                    centro
                        + Vec2::angled(std::f32::consts::PI * (0.85 + i as f32 * 1.3 / 24.))
                            * 9.6
                            * s
                })
                .collect();
            p.add(Shape::line(arco, tratto));
            linea(&[(12., 13.), (17., 7.)]);
            p.circle_filled(a(12., 13.), 1.8 * s, colore);
        }
        Icona::Cpu => {
            rett(5., 5., 14., 14.);
            rett(9., 9., 6., 6.);
            for x in [8., 12., 16.] {
                for (b, c) in [(2., 5.), (19., 22.)] {
                    linea(&[(x, b), (x, c)]);
                    linea(&[(b, x), (c, x)]);
                }
            }
        }
        Icona::Chiudi => {
            linea(&[(5., 5.), (19., 19.)]);
            linea(&[(19., 5.), (5., 19.)]);
        }
        Icona::Sistema => {
            rett(2., 4., 20., 16.);
            linea(&[(6., 9.), (9., 12.), (6., 15.)]);
            linea(&[(12., 15.), (17., 15.)]);
        }
        Icona::Strati => {
            linea(&[(2., 8.), (12., 3.), (22., 8.), (12., 13.), (2., 8.)]);
            for y in [12., 16.] {
                linea(&[(2., y), (12., y + 5.), (22., y)]);
            }
        }
    }
}
pub fn simbolo(ui: &mut Ui, tipo: Icona, lato: f32, colore: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(lato), Sense::hover());
    icona(ui.painter(), tipo, r.center(), lato, colore);
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tipo {
    Primario,
    Normale,
    Nudo,
    Stop,
}

pub fn tasto(ui: &mut Ui, tipo: Tipo, segno: Icona, titolo: &str, misura: Vec2) -> Response {
    let (r, risp) = ui.allocate_exact_size(misura, Sense::click());
    let risp = risp.on_hover_cursor(CursorIcon::PointingHand);
    let sopra = risp.hovered() || risp.has_focus();
    let (sfondo, bordo, colore) = match tipo {
        Tipo::Primario if !ui.is_enabled() => (BORDO, Color32::TRANSPARENT, TESTO),
        Tipo::Primario => (
            if sopra { HOVER } else { RUGGINE },
            Color32::TRANSPARENT,
            FONDO,
        ),
        Tipo::Stop => (ERRORE, Color32::TRANSPARENT, FONDO),
        Tipo::Nudo => (
            if sopra { RILIEVO } else { Color32::TRANSPARENT },
            Color32::TRANSPARENT,
            if sopra { TESTO } else { TENUE },
        ),
        Tipo::Normale => (
            if sopra { BORDO } else { RILIEVO },
            if sopra { GRIGIO } else { BORDO },
            TESTO,
        ),
    };
    let p = ui.painter();
    p.rect(r, 9., sfondo, (1., bordo), StrokeKind::Inside);
    if risp.has_focus() {
        p.rect_stroke(r.expand(2.), 11., (1.5, HOVER), StrokeKind::Outside);
    }
    let font = FontId::new(if r.height() < 30. { 13. } else { 14. }, semibold());
    let larghezza = p
        .layout_no_wrap(titolo.to_owned(), font.clone(), colore)
        .size()
        .x;
    let ic = 16.;
    let x = if titolo.is_empty() {
        r.center().x
    } else {
        r.center().x - (larghezza + 8.) / 2.
    };
    icona(p, segno, pos2(x, r.center().y), ic, colore);
    if !titolo.is_empty() {
        p.text(
            pos2(x + ic / 2. + 8., r.center().y),
            Align2::LEFT_CENTER,
            titolo,
            font,
            colore,
        );
    }
    risp
}
