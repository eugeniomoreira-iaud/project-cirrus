//! The one place that sets colors, spacing and fonts for the viewer.

use eframe::egui::{self, Color32, CornerRadius, Margin, Stroke};

/// Single accent for selection, the active tool and hovered view-cube faces.
pub const ACCENT: Color32 = Color32::from_rgb(56, 132, 244);
pub const VIEWPORT_BACKGROUND: Color32 = Color32::BLACK;
pub const CLIP_BOX: Color32 = Color32::from_rgb(255, 200, 0);
pub const PIVOT: Color32 = Color32::from_rgb(0, 220, 255);
pub const MEASURE: Color32 = Color32::from_rgb(255, 96, 208);

/// Installs the phosphor icon font and the dark style. Call once at startup.
pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut(|style| {
        let radius = CornerRadius::same(4);
        let visuals = &mut style.visuals;
        *visuals = egui::Visuals::dark();
        visuals.selection.bg_fill = ACCENT;
        visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
        visuals.hyperlink_color = ACCENT;
        visuals.window_corner_radius = radius;
        visuals.menu_corner_radius = radius;
        let widgets = &mut visuals.widgets;
        for widget in [
            &mut widgets.noninteractive,
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
            &mut widgets.open,
        ] {
            widget.corner_radius = radius;
        }
        widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
        let spacing = &mut style.spacing;
        spacing.item_spacing = egui::vec2(8.0, 6.0);
        spacing.button_padding = egui::vec2(6.0, 4.0);
        spacing.indent = 12.0;
        spacing.window_margin = Margin::same(12);
        spacing.menu_margin = Margin::same(6);
    });
}
