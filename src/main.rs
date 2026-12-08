// Pas de console en version release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod core;
mod db;
mod gamepad;
mod i18n;
mod net;
mod rl_paths;
mod settings;
mod stats_api;
mod system;
mod update;
mod widgets;

use eframe::egui::{self, FontFamily, FontId, TextStyle};

fn setup_style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    ctx.set_fonts(fonts);

    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = widgets::BG;
    visuals.window_fill = widgets::PANEL;
    visuals.extreme_bg_color = egui::Color32::from_rgb(16, 17, 22);
    visuals.faint_bg_color = egui::Color32::from_rgb(38, 40, 52);
    visuals.selection.bg_fill = egui::Color32::from_rgb(150, 45, 55);
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, egui::Color32::WHITE);
    visuals.hyperlink_color = widgets::BLUE;
    visuals.widgets.noninteractive.fg_stroke.color = widgets::TEXT;
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(6);
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(6);
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(6);
    ctx.set_visuals(visuals);

    ctx.style_mut(|style| {
        // Comme sur le site : le texte de l'interface ne se surligne pas (les champs de saisie, si).
        style.interaction.selectable_labels = false;
        style.text_styles = [
            (TextStyle::Heading, FontId::new(24.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(15.5, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(15.5, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(12.5, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(14.0, FontFamily::Monospace)),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.interact_size.y = 26.0;
    });
}

fn main() -> eframe::Result<()> {
    // `--tray` : lancé par Windows, on démarre caché dans la zone de notification.
    let start_hidden = std::env::args().any(|a| a == "--tray");
    // Déjà lancée : on affiche la fenêtre existante (sauf démarrage caché) et on sort.
    if !system::ensure_single_instance(!start_hidden) {
        return Ok(());
    }

    let (rgba, width, height) = system::icon_rgba();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(settings::APP_NAME)
            .with_app_id("rl_reputation")
            .with_inner_size([1180.0, 780.0])
            .with_min_inner_size([560.0, 420.0])
            .with_visible(!start_hidden)
            .with_icon(egui::IconData { rgba, width, height }),
        ..Default::default()
    };
    eframe::run_native(
        settings::APP_NAME,
        options,
        Box::new(move |cc| {
            setup_style(&cc.egui_ctx);
            Ok(Box::new(app::App::new(cc, start_hidden)))
        }),
    )
}
