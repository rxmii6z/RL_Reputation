//! Petits éléments graphiques : couleurs, badges, boutons de manette dessinés.

use crate::gamepad::{btn_label, Btn, PadKind};
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Vec2};
use egui_phosphor::regular as ph;

pub const RED: Color32 = Color32::from_rgb(239, 83, 80);
pub const GREEN: Color32 = Color32::from_rgb(102, 204, 128);
pub const BLUE: Color32 = Color32::from_rgb(84, 156, 255);
pub const ORANGE: Color32 = Color32::from_rgb(255, 160, 60);
pub const DIM: Color32 = Color32::from_rgb(150, 152, 165);
pub const TEXT: Color32 = Color32::from_rgb(232, 232, 238);
pub const BG: Color32 = Color32::from_rgb(20, 21, 27);
pub const PANEL: Color32 = Color32::from_rgb(27, 28, 36);
pub const CARD: Color32 = Color32::from_rgb(34, 35, 45);
pub const CARD_HI: Color32 = Color32::from_rgb(52, 54, 72);

/// Infobulle avec curseur « main » au survol, pour signaler qu'il y a une explication.
pub trait Tip {
    fn tip(self, text: impl Into<egui::WidgetText>) -> Response;
}

impl Tip for Response {
    fn tip(self, text: impl Into<egui::WidgetText>) -> Response {
        self.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(text)
    }
}

pub fn team_color(team: i64) -> Color32 {
    if team == 0 {
        BLUE
    } else {
        ORANGE
    }
}

/// Pastille arrondie avec du texte.
pub fn badge(ui: &mut egui::Ui, text: &str, bg: Color32, fg: Color32) -> Response {
    let font = FontId::proportional(ui.text_style_height(&egui::TextStyle::Small));
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, fg);
    let size = galley.size() + Vec2::new(10.0, 4.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(5), bg);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, fg);
    resp
}

pub fn platform_badge(ui: &mut egui::Ui, platform: &str) -> Response {
    let p = platform.to_ascii_lowercase();
    let (txt, bg) = match p.as_str() {
        "steam" => (format!("{} Steam", ph::STEAM_LOGO), Color32::from_rgb(23, 58, 94)),
        "epic" => ("Epic".to_string(), Color32::from_rgb(60, 60, 68)),
        "ps4" | "ps5" | "psn" => ("PS".to_string(), Color32::from_rgb(0, 82, 160)),
        "xboxone" | "xbox" => ("Xbox".to_string(), Color32::from_rgb(16, 110, 16)),
        "switch" => ("Switch".to_string(), Color32::from_rgb(190, 20, 30)),
        _ => (platform.to_string(), Color32::from_rgb(60, 60, 68)),
    };
    badge(ui, &txt, bg, Color32::WHITE).tip(platform)
}

fn glyph_size(ui: &egui::Ui) -> f32 {
    ui.text_style_height(&egui::TextStyle::Body) + 6.0
}

/// Croix directionnelle avec haut/bas en surbrillance.
/// Croix directionnelle, avec l'axe utilisé en clair (vertical ↑↓ ou horizontal ←→).
pub fn dpad_glyph(ui: &mut egui::Ui, horizontal: bool) -> Response {
    let s = glyph_size(ui);
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(s), Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    let w = s * 0.34;
    let dim = Color32::from_rgb(115, 118, 135);
    let (h_col, v_col) = if horizontal { (TEXT, dim) } else { (dim, TEXT) };
    // L'axe en clair est dessiné en dernier, par-dessus l'autre.
    let h = Rect::from_center_size(c, Vec2::new(s, w));
    let v = Rect::from_center_size(c, Vec2::new(w, s));
    if horizontal {
        p.rect_filled(v, CornerRadius::same(2), v_col);
        p.rect_filled(h, CornerRadius::same(2), h_col);
    } else {
        p.rect_filled(h, CornerRadius::same(2), h_col);
        p.rect_filled(v, CornerRadius::same(2), v_col);
    }
    resp
}

/// Bouton de manette dessiné (A/B/X/Y façon Xbox, ✕○□△ façon PlayStation, ou pastille texte).
pub fn pad_glyph(ui: &mut egui::Ui, b: Btn, kind: PadKind) -> Response {
    let s = glyph_size(ui);
    match b {
        Btn::A | Btn::B | Btn::X | Btn::Y => {
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(s), Sense::hover());
            let p = ui.painter();
            let c = rect.center();
            let r = s / 2.0;
            match kind {
                PadKind::Xbox => {
                    let col = match b {
                        Btn::A => Color32::from_rgb(60, 170, 70),
                        Btn::B => Color32::from_rgb(210, 50, 50),
                        Btn::X => Color32::from_rgb(40, 110, 220),
                        _ => Color32::from_rgb(230, 180, 20),
                    };
                    p.circle_filled(c, r, col);
                    p.text(c, Align2::CENTER_CENTER, btn_label(b, kind), FontId::proportional(s * 0.6), Color32::WHITE);
                }
                PadKind::PlayStation => {
                    p.circle_filled(c, r, Color32::from_rgb(45, 46, 56));
                    let k = r * 0.48;
                    let (col, w) = match b {
                        Btn::A => (Color32::from_rgb(124, 178, 232), 2.2_f32),
                        Btn::B => (Color32::from_rgb(255, 102, 102), 2.0),
                        Btn::X => (Color32::from_rgb(230, 130, 220), 2.0),
                        _ => (Color32::from_rgb(64, 226, 160), 2.0),
                    };
                    let st = Stroke::new(w, col);
                    match b {
                        Btn::A => {
                            p.line_segment([c + Vec2::new(-k, -k), c + Vec2::new(k, k)], st);
                            p.line_segment([c + Vec2::new(-k, k), c + Vec2::new(k, -k)], st);
                        }
                        Btn::B => {
                            p.circle_stroke(c, k, st);
                        }
                        Btn::X => {
                            p.rect_stroke(Rect::from_center_size(c, Vec2::splat(k * 1.8)), CornerRadius::ZERO, st, StrokeKind::Middle);
                        }
                        _ => {
                            let pts = vec![
                                Pos2::new(c.x, c.y - k),
                                Pos2::new(c.x - k, c.y + k * 0.75),
                                Pos2::new(c.x + k, c.y + k * 0.75),
                            ];
                            p.add(Shape::closed_line(pts, st));
                        }
                    }
                }
            }
            resp
        }
        _ => {
            let font = FontId::proportional(s * 0.55);
            let galley = ui.painter().layout_no_wrap(btn_label(b, kind).to_string(), font, Color32::WHITE);
            let size = Vec2::new(galley.size().x + 12.0, s);
            let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
            ui.painter().rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(70, 72, 86));
            ui.painter().galley(rect.center() - galley.size() / 2.0, galley, Color32::WHITE);
            resp
        }
    }
}

/// Titre de section : icône + texte.
pub fn section_title(ui: &mut egui::Ui, icon: &str, title: &str) {
    ui.label(egui::RichText::new(format!("{icon}  {title}")).strong().size(ui.text_style_height(&egui::TextStyle::Heading) * 0.85).color(TEXT));
    ui.add_space(4.0);
}

/// Cadre « carte ».
pub fn card() -> egui::Frame {
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::same(14))
}

/// Petite icône ⓘ avec infobulle.
pub fn info(ui: &mut egui::Ui, tip: &str) {
    ui.label(egui::RichText::new(ph::INFO).color(DIM)).tip(tip);
}
