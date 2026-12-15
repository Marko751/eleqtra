#![allow(dead_code)]
//! Izgled Eleqtre: paleta, fontovi, stil i vlastiti widgeti.
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Rect, Response,
    RichText, Sense, Stroke, StrokeKind, TextStyle, Ui, Vec2,
};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(7, 9, 17);
pub const PANEL: Color32 = Color32::from_rgb(13, 16, 28);
pub const PANEL2: Color32 = Color32::from_rgb(20, 24, 40);
pub const PANEL3: Color32 = Color32::from_rgb(29, 34, 57);
pub const LINE: Color32 = Color32::from_rgb(36, 42, 68);
pub const TEXT: Color32 = Color32::from_rgb(230, 234, 242);
pub const MUTED: Color32 = Color32::from_rgb(133, 144, 166);
pub const ACCENT: Color32 = Color32::from_rgb(124, 112, 255);
pub const SKY: Color32 = Color32::from_rgb(78, 162, 255);
/// crvena boja žica kao u Multisimu
pub const MS_WIRE: Color32 = Color32::from_rgb(239, 68, 68);
pub const ACCENT2: Color32 = Color32::from_rgb(151, 88, 255);
pub const WIRE: Color32 = Color32::from_rgb(52, 211, 153);
pub const PIN: Color32 = Color32::from_rgb(251, 191, 36);
pub const GOOD: Color32 = Color32::from_rgb(74, 222, 128);
pub const WARN: Color32 = Color32::from_rgb(251, 146, 60);
pub const BAD: Color32 = Color32::from_rgb(248, 113, 113);
pub const DOT: Color32 = Color32::from_rgb(30, 36, 60);
pub const DOT_MAJOR: Color32 = Color32::from_rgb(52, 60, 96);

pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, semibold())
}

/// Boja simbola prema vrsti komponente.
pub fn cat_color(cat: &str) -> Color32 {
    match cat {
        "Otpornici" => Color32::from_rgb(245, 194, 107),
        "Kondenzatori" => Color32::from_rgb(125, 211, 252),
        "Zavojnice" => Color32::from_rgb(196, 181, 253),
        "Izvori" => Color32::from_rgb(253, 164, 175),
        "Poluvodiči" => Color32::from_rgb(134, 239, 172),
        "Pojačala" => Color32::from_rgb(253, 186, 116),
        "Instrumenti" => Color32::from_rgb(103, 232, 249),
        _ => Color32::from_rgb(214, 220, 232),
    }
}

fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// Toplinska karta napona: plavo (nisko) → zeleno → žuto → crveno (visoko).
pub fn heat(t: f32) -> Color32 {
    let stops = [
        Color32::from_rgb(56, 189, 248),
        Color32::from_rgb(52, 211, 153),
        Color32::from_rgb(250, 204, 21),
        Color32::from_rgb(248, 113, 113),
    ];
    let t = t.clamp(0.0, 1.0) * 3.0;
    let i = (t.floor() as usize).min(2);
    lerp(stops[i], stops[i + 1], t - i as f32)
}

pub fn apply(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert("plex".into(), Arc::new(FontData::from_static(include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf"))));
    fonts.font_data.insert("plex_semi".into(), Arc::new(FontData::from_static(include_bytes!("../assets/fonts/IBMPlexSans-SemiBold.ttf"))));
    fonts.font_data.insert("jb".into(), Arc::new(FontData::from_static(include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"))));
    let prop = fonts.families.entry(FontFamily::Proportional).or_default();
    prop.insert(0, "plex".into());
    let fallback: Vec<String> = prop.clone();
    let mut semi = vec!["plex_semi".to_string()];
    semi.extend(fallback.into_iter().filter(|n| n != "plex"));
    fonts.families.insert(semibold(), semi);
    fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "jb".into());
    ctx.set_fonts(fonts);

    let mut v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.extreme_bg_color = BG;
    v.faint_bg_color = PANEL2;
    v.window_stroke = Stroke::new(1.0, LINE);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(10);
    v.window_shadow = egui::Shadow { offset: [0, 10], blur: 28, spread: 0, color: Color32::from_black_alpha(150) };
    v.popup_shadow = egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(130) };
    v.hyperlink_color = ACCENT;
    v.selection.bg_fill = ACCENT.gamma_multiply(0.28);
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    let r = CornerRadius::same(8);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, MUTED);
    v.widgets.noninteractive.corner_radius = r;
    v.widgets.inactive.bg_fill = PANEL2;
    v.widgets.inactive.weak_bg_fill = PANEL2;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, LINE);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.inactive.corner_radius = r;
    v.widgets.hovered.bg_fill = PANEL3;
    v.widgets.hovered.weak_bg_fill = PANEL3;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT.gamma_multiply(0.55));
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.hovered.corner_radius = r;
    v.widgets.active.bg_fill = Color32::from_rgb(38, 53, 80);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(38, 53, 80);
    v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    v.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    v.widgets.active.corner_radius = r;
    v.widgets.open.bg_fill = PANEL3;
    v.widgets.open.weak_bg_fill = PANEL3;
    v.widgets.open.corner_radius = r;
    ctx.set_visuals(v);

    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = Vec2::new(8.0, 6.0);
        s.spacing.button_padding = Vec2::new(10.0, 5.0);
        s.spacing.interact_size.y = 26.0;
        s.spacing.window_margin = Margin::same(14);
        s.spacing.menu_margin = Margin::same(8);
        s.animation_time = 0.10;
        s.text_styles.insert(TextStyle::Body, FontId::proportional(13.5));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(13.5));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(11.0));
        s.text_styles.insert(TextStyle::Heading, bold(17.0));
        s.text_styles.insert(TextStyle::Monospace, FontId::monospace(12.5));
    });
}

// ---------- widgeti ----------

pub fn pill(ui: &mut Ui, text: &str, selected: bool) -> Response {
    let g = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(13.0), TEXT);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(g.size().x + 22.0, 28.0), Sense::click());
    let (fill, stroke, col) = if selected {
        (ACCENT.gamma_multiply(0.16), Stroke::new(1.0, ACCENT.gamma_multiply(0.8)), ACCENT)
    } else if resp.hovered() {
        (PANEL3, Stroke::new(1.0, LINE), TEXT)
    } else {
        (Color32::TRANSPARENT, Stroke::NONE, MUTED)
    };
    ui.painter().rect(rect, 14.0, fill, stroke, StrokeKind::Inside);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(13.0), col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Play,
    Stop,
    Pause,
    None,
}

fn paint_icon(p: &egui::Painter, icon: Icon, c: egui::Pos2, col: Color32) {
    match icon {
        Icon::Play => {
            p.add(egui::Shape::convex_polygon(
                vec![c + Vec2::new(-4.0, -6.0), c + Vec2::new(-4.0, 6.0), c + Vec2::new(6.0, 0.0)],
                col,
                Stroke::NONE,
            ));
        }
        Icon::Stop => {
            p.rect_filled(Rect::from_center_size(c, Vec2::splat(10.0)), 2.0, col);
        }
        Icon::Pause => {
            p.rect_filled(Rect::from_center_size(c + Vec2::new(-3.5, 0.0), Vec2::new(3.5, 11.0)), 1.0, col);
            p.rect_filled(Rect::from_center_size(c + Vec2::new(3.5, 0.0), Vec2::new(3.5, 11.0)), 1.0, col);
        }
        Icon::None => {}
    }
}

/// Glavni gumb (puna boja). `danger` = crveni (zaustavi).
pub fn accent_button(ui: &mut Ui, icon: Icon, text: &str, danger: bool) -> Response {
    let g = ui.painter().layout_no_wrap(text.to_string(), bold(13.0), BG);
    let extra = if icon == Icon::None { 0.0 } else { 20.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(g.size().x + 26.0 + extra, 30.0), Sense::click());
    let base = if danger { BAD } else { ACCENT };
    let fill = if resp.is_pointer_button_down_on() {
        base.gamma_multiply(0.8)
    } else if resp.hovered() {
        lerp(base, Color32::WHITE, 0.18)
    } else {
        base
    };
    ui.painter().rect_filled(rect, 15.0, fill);
    paint_icon(ui.painter(), icon, egui::Pos2::new(rect.min.x + 17.0, rect.center().y), BG);
    ui.painter().text(
        egui::Pos2::new(rect.min.x + 13.0 + extra + g.size().x / 2.0, rect.center().y),
        Align2::CENTER_CENTER,
        text,
        bold(13.0),
        BG,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Prekidač od dvije opcije. Vraća true kad se promijenio.
pub fn segmented(ui: &mut Ui, a: &str, b: &str, second: &mut bool) -> bool {
    let font = FontId::proportional(13.0);
    let wa = ui.painter().layout_no_wrap(a.to_string(), font.clone(), TEXT).size().x + 24.0;
    let wb = ui.painter().layout_no_wrap(b.to_string(), font.clone(), TEXT).size().x + 24.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(wa + wb + 6.0, 30.0), Sense::hover());
    ui.painter().rect(rect, 15.0, PANEL2, Stroke::new(1.0, LINE), StrokeKind::Inside);
    let ra = Rect::from_min_size(rect.min + Vec2::new(3.0, 3.0), Vec2::new(wa, 24.0));
    let rb = Rect::from_min_size(ra.right_top(), Vec2::new(wb, 24.0));
    let mut changed = false;
    for (r, txt, is_second) in [(ra, a, false), (rb, b, true)] {
        let resp = ui.interact(r, ui.scope_id().with(("seg", txt)), Sense::click());
        let sel = *second == is_second;
        if sel {
            ui.painter().rect(r, 12.0, ACCENT.gamma_multiply(0.2), Stroke::new(1.0, ACCENT.gamma_multiply(0.7)), StrokeKind::Inside);
        } else if resp.hovered() {
            ui.painter().rect_filled(r, 12.0, PANEL3);
        }
        ui.painter().text(r.center(), Align2::CENTER_CENTER, txt, font.clone(), if sel { ACCENT } else { MUTED });
        if resp.clicked() && !sel {
            *second = is_second;
            changed = true;
        }
    }
    changed
}

pub fn chip(ui: &mut Ui, text: &str, color: Color32) {
    egui::Frame::new()
        .fill(color.gamma_multiply(0.14))
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.35)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.5).color(color));
        });
}

pub fn status_dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 6.0, color.gamma_multiply(0.25));
    ui.painter().circle_filled(rect.center(), 3.5, color);
}

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(PANEL2)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(10))
        .show(ui, add)
        .inner
}

pub fn search_icon(p: &egui::Painter, c: egui::Pos2, col: Color32) {
    p.circle_stroke(c + Vec2::new(-1.5, -1.5), 5.0, Stroke::new(1.6, col));
    p.line_segment([c + Vec2::new(2.2, 2.2), c + Vec2::new(6.5, 6.5)], Stroke::new(1.8, col));
}

/// Gumb koji je zaključan (simulacija nije moguća dok se ne riješi problem).
pub fn locked_button(ui: &mut Ui, text: &str) -> Response {
    let g = ui.painter().layout_no_wrap(text.to_string(), bold(13.0), MUTED);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(g.size().x + 46.0, 30.0), Sense::click());
    let stroke = Stroke::new(1.0, if resp.hovered() { BAD.gamma_multiply(0.8) } else { LINE });
    ui.painter().rect(rect, 15.0, PANEL2, stroke, StrokeKind::Inside);
    // lokot
    let c = egui::Pos2::new(rect.min.x + 18.0, rect.center().y + 1.5);
    let col = if resp.hovered() { BAD } else { MUTED };
    ui.painter().rect_filled(Rect::from_center_size(c + Vec2::new(0.0, 2.0), Vec2::new(10.0, 7.5)), 2.0, col);
    let sh: Vec<egui::Pos2> = (0..=10)
        .map(|k| {
            let a = std::f32::consts::PI * k as f32 / 10.0;
            c + Vec2::new(-3.6 * a.cos(), -2.0 - 3.6 * a.sin())
        })
        .collect();
    ui.painter().add(egui::Shape::line(sh, Stroke::new(1.5, col)));
    ui.painter().text(egui::Pos2::new(rect.min.x + 32.0 + g.size().x / 2.0, rect.center().y), Align2::CENTER_CENTER, text, bold(13.0), col);
    resp.on_hover_cursor(egui::CursorIcon::NotAllowed)
}

pub fn thermometer(p: &egui::Painter, c: egui::Pos2, level: f32, col: Color32) {
    let top = c + Vec2::new(0.0, -9.0);
    let bulb = c + Vec2::new(0.0, 6.0);
    let shell = MUTED.gamma_multiply(0.4);
    p.line_segment([top, bulb], Stroke::new(5.0, shell));
    p.circle_filled(top, 2.5, shell);
    p.circle_filled(bulb, 5.4, shell);
    let h = 14.0 * level.clamp(0.12, 1.0);
    p.line_segment([bulb, bulb + Vec2::new(0.0, -h)], Stroke::new(2.4, col));
    p.circle_filled(bulb, 3.5, col);
}

/// Traka boja od hladnog do vrućeg (za klizač temperature i legendu).
pub fn heat_bar(p: &egui::Painter, rect: Rect) {
    let mut mesh = egui::Mesh::default();
    for k in 0..=32 {
        let t = k as f32 / 32.0;
        let x = rect.min.x + rect.width() * t;
        let c = heat(t);
        mesh.colored_vertex(egui::Pos2::new(x, rect.min.y), c);
        mesh.colored_vertex(egui::Pos2::new(x, rect.max.y), c);
        if k > 0 {
            let i = (k * 2) as u32;
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i + 1, i);
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

/// Tanka linija s bojama loga (ljubičasta, plavoljubičasta, plava).
pub fn brand_line(p: &egui::Painter, rect: Rect) {
    let stops = [ACCENT2, ACCENT, SKY];
    let mut mesh = egui::Mesh::default();
    let n = 24;
    for k in 0..=n {
        let f = k as f32 / n as f32 * 2.0;
        let i = (f.floor() as usize).min(1);
        let c = lerp(stops[i], stops[i + 1], f - i as f32);
        let x = rect.min.x + rect.width() * k as f32 / n as f32;
        mesh.colored_vertex(egui::Pos2::new(x, rect.min.y), c);
        mesh.colored_vertex(egui::Pos2::new(x, rect.max.y), c);
        if k > 0 {
            let i = (k * 2) as u32;
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i + 1, i);
        }
    }
    p.add(egui::Shape::mesh(mesh));
}
