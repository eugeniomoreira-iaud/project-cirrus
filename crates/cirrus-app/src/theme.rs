//! The one place that sets colors, spacing and fonts for the viewer.

use eframe::egui::{self, Color32, CornerRadius, Margin, Stroke};

// Colour tokens mirror the tables in docs/design/design-system.md; a unit test keeps them equal.
pub const INK: Color32 = Color32::from_rgb(0x1F, 0x23, 0x28);
pub const INK_2: Color32 = Color32::from_rgb(0x3D, 0x44, 0x4C);
pub const INK_3: Color32 = Color32::from_rgb(0x4B, 0x53, 0x5C);
pub const MUTED: Color32 = Color32::from_rgb(0x8A, 0x93, 0x9E);
pub const LINE: Color32 = Color32::from_rgb(0xC9, 0xCE, 0xD6);
pub const DIVIDER: Color32 = Color32::from_rgb(0xE4, 0xE7, 0xEB);
pub const HOVER: Color32 = Color32::from_rgb(0xEE, 0xF0, 0xF3);
pub const CANVAS: Color32 = Color32::from_rgb(0xF4, 0xF5, 0xF7);
pub const SURFACE: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
pub const ACCENT: Color32 = Color32::from_rgb(0x2F, 0x6F, 0xED);
pub const ACCENT_TEXT: Color32 = Color32::from_rgb(0x1D, 0x4F, 0xB8);
pub const SELECTED: Color32 = Color32::from_rgb(0xDC, 0xE7, 0xFD);
pub const SELECTED_LINE: Color32 = Color32::from_rgb(0x9D, 0xB8, 0xF5);
pub const SKY: Color32 = Color32::from_rgb(0x8F, 0xB3, 0xFF);
pub const CIRRUS_BLUE: Color32 = Color32::from_rgb(0x16, 0x3C, 0x8C);
pub const OK: Color32 = Color32::from_rgb(0x15, 0x80, 0x3D);
pub const WARNING: Color32 = Color32::from_rgb(0xB4, 0x53, 0x09);
pub const WARNING_FILL: Color32 = Color32::from_rgb(0xFF, 0xFB, 0xEB);
pub const ERROR: Color32 = Color32::from_rgb(0xB9, 0x1C, 0x1C);
pub const ERROR_FILL: Color32 = Color32::from_rgb(0xFE, 0xF2, 0xF2);
pub const VIEWPORT: Color32 = Color32::from_rgb(0x20, 0x25, 0x2B);
pub const PENDING: Color32 = Color32::from_rgb(0xFB, 0x92, 0x3C);
pub const GUIDE: Color32 = Color32::from_rgb(0xFD, 0xBA, 0x74);
pub const MEASURE: Color32 = Color32::from_rgb(0xFA, 0xCC, 0x15);
pub const AXIS_X: Color32 = Color32::from_rgb(0xF8, 0x71, 0x71);
pub const AXIS_Y: Color32 = Color32::from_rgb(0x4A, 0xDE, 0x80);
pub const AXIS_Z: Color32 = Color32::from_rgb(0x60, 0xA5, 0xFA);

/// Every token by name, in design-system order.
pub const TOKENS: &[(&str, Color32)] = &[
    ("INK", INK),
    ("INK_2", INK_2),
    ("INK_3", INK_3),
    ("MUTED", MUTED),
    ("LINE", LINE),
    ("DIVIDER", DIVIDER),
    ("HOVER", HOVER),
    ("CANVAS", CANVAS),
    ("SURFACE", SURFACE),
    ("ACCENT", ACCENT),
    ("ACCENT_TEXT", ACCENT_TEXT),
    ("SELECTED", SELECTED),
    ("SELECTED_LINE", SELECTED_LINE),
    ("SKY", SKY),
    ("CIRRUS_BLUE", CIRRUS_BLUE),
    ("OK", OK),
    ("WARNING", WARNING),
    ("WARNING_FILL", WARNING_FILL),
    ("ERROR", ERROR),
    ("ERROR_FILL", ERROR_FILL),
    ("VIEWPORT", VIEWPORT),
    ("PENDING", PENDING),
    ("GUIDE", GUIDE),
    ("MEASURE", MEASURE),
    ("AXIS_X", AXIS_X),
    ("AXIS_Y", AXIS_Y),
    ("AXIS_Z", AXIS_Z),
];

/// Text painted on the dark viewport (view cube labels).
pub fn viewport_text() -> Color32 {
    SURFACE
}

/// Installs the phosphor icon font and the light style. Call once at startup.
pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Light);
    ctx.style_mut_of(egui::Theme::Light, |style| {
        let visuals = &mut style.visuals;
        *visuals = egui::Visuals::light();
        visuals.panel_fill = SURFACE;
        visuals.window_fill = SURFACE;
        visuals.extreme_bg_color = SURFACE;
        visuals.faint_bg_color = CANVAS;
        visuals.code_bg_color = HOVER;
        visuals.hyperlink_color = ACCENT_TEXT;
        visuals.warn_fg_color = WARNING;
        visuals.error_fg_color = ERROR;
        visuals.selection.bg_fill = SELECTED;
        visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT_TEXT);
        visuals.text_cursor.stroke = Stroke::new(2.0_f32, ACCENT);
        visuals.window_corner_radius = CornerRadius::same(10);
        visuals.menu_corner_radius = CornerRadius::same(8);
        let widgets = &mut visuals.widgets;
        widgets.noninteractive.bg_fill = SURFACE;
        widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, DIVIDER);
        widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, INK_2);
        widgets.inactive.weak_bg_fill = SURFACE;
        widgets.inactive.bg_fill = HOVER;
        widgets.inactive.bg_stroke = Stroke::new(1.0_f32, LINE);
        widgets.inactive.fg_stroke = Stroke::new(1.0_f32, INK_2);
        widgets.hovered.weak_bg_fill = HOVER;
        widgets.hovered.bg_fill = HOVER;
        widgets.hovered.bg_stroke = Stroke::new(1.0_f32, LINE);
        widgets.hovered.fg_stroke = Stroke::new(1.0_f32, INK);
        widgets.active.weak_bg_fill = SELECTED;
        widgets.active.bg_fill = SELECTED;
        widgets.active.bg_stroke = Stroke::new(1.0_f32, SELECTED_LINE);
        widgets.active.fg_stroke = Stroke::new(1.0_f32, INK);
        widgets.open = widgets.hovered;
        for widget in [
            &mut widgets.noninteractive,
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
            &mut widgets.open,
        ] {
            widget.corner_radius = CornerRadius::same(6);
        }
        let spacing = &mut style.spacing;
        spacing.item_spacing = egui::vec2(8.0, 6.0);
        spacing.button_padding = egui::vec2(6.0, 4.0);
        spacing.indent = 12.0;
        spacing.window_margin = Margin::same(12);
        spacing.menu_margin = Margin::same(6);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_hex(hex: &str) -> Color32 {
        let value = u32::from_str_radix(hex.trim_start_matches('#'), 16).expect("hex colour");
        Color32::from_rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
    }

    fn luminance(color: Color32) -> f64 {
        let linear = |channel: u8| {
            let c = f64::from(channel) / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
    }

    fn contrast(a: Color32, b: Color32) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn tokens_match_design_system() {
        let doc = include_str!("../../../docs/design/design-system.md");
        let mut documented = Vec::new();
        let mut in_table = false;
        for line in doc.lines() {
            let cells: Vec<&str> = line.split('|').map(str::trim).collect();
            if line.starts_with('|') {
                if cells.get(1..4) == Some(&["Token", "Hex", "Use"]) {
                    in_table = true;
                } else if in_table && cells[1].starts_with('`') {
                    documented.push((cells[1].trim_matches('`').to_owned(), parse_hex(cells[2])));
                } else if !cells[1].starts_with('-') {
                    in_table = false;
                }
            } else {
                in_table = false;
            }
        }
        let coded: Vec<(String, Color32)> = TOKENS
            .iter()
            .map(|&(name, color)| (name.to_owned(), color))
            .collect();
        assert_eq!(documented.len(), 27, "design doc token rows");
        assert_eq!(documented, coded);
    }

    #[test]
    fn selection_reads_on_tint() {
        let ctx = egui::Context::default();
        install(&ctx);
        let style = ctx.style();
        assert_eq!(style.visuals.selection.bg_fill, SELECTED);
        assert_eq!(style.visuals.selection.stroke.color, ACCENT_TEXT);
    }

    #[test]
    fn strong_text_is_ink() {
        let ctx = egui::Context::default();
        install(&ctx);
        assert_eq!(ctx.style().visuals.strong_text_color(), INK);
    }

    #[test]
    fn viewport_text_uses_light_ink() {
        assert_eq!(viewport_text(), SURFACE);
        assert!(contrast(SURFACE, VIEWPORT) >= 4.5);
    }
}
