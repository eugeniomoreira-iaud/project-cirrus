//! The one place that sets colors, spacing and fonts for the viewer.

use cirrus_render::{ScalarRamp, SCALAR_NONE};
use eframe::egui::{self, Color32, CornerRadius, Margin, Stroke, TextStyle};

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

/// Grey a cloud's uniform colour starts from (linear RGB, data not chrome).
pub const UNIFORM_DEFAULT: [f32; 3] = [0.82; 3];

/// The pair's data colours while registering with Tint on.
pub const TINT_TARGET: Color32 = Color32::from_rgb(0xD4, 0xD4, 0xD8);
pub const TINT_MOVING: Color32 = Color32::from_rgb(0xA7, 0x8B, 0xFA);
/// Registration pair `n` draws in `PAIR_COLOURS[(n - 1) % 3]` (data colours).
pub const PAIR_COLOURS: [Color32; 3] = [
    Color32::from_rgb(0x4D, 0x7C, 0x0F),
    Color32::from_rgb(0xDB, 0x27, 0x77),
    Color32::from_rgb(0x0F, 0x76, 0x6E),
];

/// A data colour from a report, as stored.
pub const fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// The renderer's no-value grey, so legends match what the viewport draws.
pub const NO_MATCH: Color32 = rgb(SCALAR_NONE);

/// The renderer's `ramp` at `t` in -1..=1, linear between the stops, clamped.
pub fn ramp_colour(ramp: ScalarRamp, t: f32) -> Color32 {
    let stops = ramp.stops();
    let at = (t.clamp(-1.0, 1.0) + 1.0) * 2.0;
    let i = (at as usize).min(stops.len() - 2);
    let (a, b) = (stops[i], stops[i + 1]);
    let channel = |c: usize| {
        (f32::from(a[c]) + (f32::from(b[c]) - f32::from(a[c])) * (at - i as f32)).round() as u8
    };
    Color32::from_rgb(channel(0), channel(1), channel(2))
}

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

/// `VIEWPORT` as linear RGB: the render target is sRGB, `wgpu::Color` is linear.
pub fn viewport_clear() -> [f64; 3] {
    let linear = egui::Rgba::from(VIEWPORT);
    [linear.r(), linear.g(), linear.b()].map(f64::from)
}

/// Text painted on the dark viewport (view cube labels).
pub fn viewport_text() -> Color32 {
    SURFACE
}

/// `FontFamily::Name` keys for the extra faces.
pub const SEMIBOLD: &str = "inter-semibold";
pub const SLAB: &str = "roboto-slab";

/// Icon sizes in points.
pub const ICON_CHROME: f32 = 16.0;
pub const ICON_RAIL: f32 = 20.0;
pub const ICON_EMPTY: f32 = 32.0;

/// Chrome sizes in points (design-system section 4).
pub const MENU_BAR_HEIGHT: f32 = 36.0;
pub const OPTIONS_BAR_HEIGHT: f32 = 40.0;
pub const STATUS_LINE_HEIGHT: f32 = 28.0;
pub const POPOVER_WIDTH: f32 = 260.0;
pub const POPOVER_RADIUS: u8 = 8;
pub const POPOVER_PADDING: i8 = 12;
/// Content width that makes a `popover_frame` card `POPOVER_WIDTH` outside (1 px stroke each side).
pub const POPOVER_CONTENT_WIDTH: f32 = POPOVER_WIDTH - 2.0 * POPOVER_PADDING as f32 - 2.0;
pub const BADGE_SIZE: f32 = 12.0;
pub const OPTIONS_BAR_PADDING: i8 = 12;
pub const RAIL_WIDTH: f32 = 48.0;
pub const RAIL_PADDING: f32 = 8.0;
pub const RAIL_GAP: f32 = 2.0;
pub const TOOL_BUTTON: f32 = 32.0;
pub const BUTTON_RADIUS: f32 = 6.0;
pub const CHROME_TEXT: f32 = 12.0;
/// Space between the wordmark and the first menu.
pub const MENU_GAP: f32 = 8.0;
/// Space above a rail divider; below it is this plus the 1 px rule.
pub const RAIL_DIVIDER_GAP: f32 = 4.0;
/// Legs of a group button's corner triangle.
pub const GROUP_TRIANGLE: f32 = 4.0;
/// Seconds a group button is held before its flyout opens.
pub const GROUP_HOLD: f64 = 0.3;
/// Stroke width of the keyboard focus ring.
pub const FOCUS_RING: f32 = 2.0;
/// Space before the first item on the options bar.
pub const OPTIONS_BAR_LEAD: f32 = 4.0;
pub const DOCK_WIDTH: f32 = 320.0;
/// The Align by pairs column, which stands in for the dock while picking.
pub const PAIRS_WIDTH: f32 = 360.0;
pub const DOCK_STRIP_WIDTH: f32 = 40.0;
pub const DOCK_TAB_HEIGHT: f32 = 28.0;
pub const INSPECTOR_WIDTH: f32 = 280.0;
pub const PANEL_MAX: f32 = 480.0;
pub const ROW_RADIUS: f32 = 5.0;
pub const ROW_MARGIN: Margin = Margin::symmetric(4, 1);
pub const COUNT_TEXT: f32 = 11.0;
pub const NAME_TEXT: f32 = 13.0;
pub const PROGRESS_HEIGHT: f32 = 4.0;
pub const PROGRESS_RADIUS: f32 = 2.0;
/// Refining progress bar width in the selection bar.
pub const SELECTION_PROGRESS_WIDTH: f32 = 120.0;
/// Edit progress bar width in the status line.
pub const EDIT_PROGRESS_WIDTH: f32 = 160.0;
/// Seconds an indeterminate bar's segment takes to cross the track.
pub const INDETERMINATE_PERIOD: f64 = 1.2;
/// Welcome and first-conversion card, and its content width inside `popover_frame`.
pub const CARD_WIDTH: f32 = 360.0;
pub const CARD_CONTENT_WIDTH: f32 = CARD_WIDTH - 2.0 * POPOVER_PADDING as f32 - BORDERS;
/// A 1 px border on both sides of a frame.
pub const BORDERS: f32 = 2.0;
/// Menu bar inset from the window edge at both ends.
pub const MENU_BAR_PADDING: f32 = 12.0;
/// Wordmark size in the menu bar and the welcome card.
pub const WORDMARK_TEXT: f32 = 18.0;
/// Overlay inset from the viewport edge.
pub const VIEWPORT_INSET: f32 = 12.0;
/// View cube size and its inset from the viewport's top-right corner.
pub const VIEW_CUBE_SIZE: f32 = 74.0;
pub const VIEW_CUBE_INSET: f32 = 14.0;
/// Measure label background radius and padding (x, y).
pub const LABEL_RADIUS: f32 = 4.0;
pub const LABEL_PAD: egui::Vec2 = egui::vec2(4.0, 2.0);
/// Gap between a measure label and its line's midpoint.
pub const LABEL_GAP: f32 = 4.0;
/// Inspect card grid spacing (x, y) and the gap above its footer.
pub const INSPECT_GRID_SPACING: egui::Vec2 = egui::vec2(12.0, 4.0);
pub const INSPECT_FOOTER_GAP: f32 = 4.0;
/// Plane pick disc radius, its number's size, and the dashed guide's width, dash and gap.
pub const PICK_RADIUS: f32 = 7.0;
pub const PICK_TEXT: f32 = 11.0;
pub const GUIDE_WIDTH: f32 = 1.5;
pub const GUIDE_DASH: f32 = 6.0;
pub const GUIDE_GAP: f32 = 4.0;
/// Width of the dashed box around each selected cloud.
pub const SELECTION_BOX_WIDTH: f32 = 1.0;
/// Transform handles (logical px): arrow length, ring radius, arrow head, line width,
/// hovered or dragged line width, and the pointer hit radius.
pub const HANDLE_ARROW: f32 = 90.0;
pub const HANDLE_RING: f32 = 70.0;
pub const HANDLE_HEAD: f32 = 10.0;
pub const HANDLE_WIDTH: f32 = 2.0;
pub const HANDLE_HOVER_WIDTH: f32 = 4.0;
pub const HANDLE_HIT: f32 = 6.0;
/// Transparent fill for buttons and rows that show no background at rest.
pub const NO_FILL: Color32 = Color32::TRANSPARENT;
/// View bar padding around its buttons.
pub const VIEW_BAR_PADDING: i8 = 3;
/// View bar outer height: button, padding each side and the 1 px border each side.
pub const VIEW_BAR_HEIGHT: f32 = TOOL_BUTTON + 2.0 * VIEW_BAR_PADDING as f32 + 2.0;
/// Selection bar above the viewport bottom: inset, view bar, 8 gap.
pub const SELECTION_BAR_LIFT: f32 = VIEWPORT_INSET + VIEW_BAR_HEIGHT + 8.0;

/// Dark container of the view bar.
pub fn view_bar_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(INK)
        .stroke(Stroke::new(1.0_f32, INK_2))
        .corner_radius(POPOVER_RADIUS)
        .inner_margin(VIEW_BAR_PADDING)
}

/// Popover surface: 12 px padding, 1 px `LINE` border, radius 8.
pub fn popover_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, LINE))
        .corner_radius(POPOVER_RADIUS)
        .inner_margin(POPOVER_PADDING)
}

/// Error toast width, and the padding inside it and the missing-source banner.
pub const TOAST_WIDTH: f32 = 360.0;
pub const BANNER_PADDING: i8 = 12;

/// Status banner: `fill` with a 1 px `stroke` border, radius 8, 12 px padding.
pub fn banner_frame(fill: Color32, stroke: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, stroke))
        .corner_radius(POPOVER_RADIUS)
        .inner_margin(BANNER_PADDING)
}

/// Dialog radius, padding and the board's maximum widths (design-system section 10).
pub const DIALOG_RADIUS: u8 = 10;
pub const DIALOG_PADDING: i8 = 16;
pub const DIALOG_NARROW: f32 = 360.0;
pub const DIALOG_WIDE: f32 = 420.0;
/// Tallest the Open dialog's file list grows before it scrolls.
pub const OPEN_LIST_HEIGHT: f32 = 160.0;
/// Command palette width, its distance from the window top, results height, row height and row padding.
pub const PALETTE_WIDTH: f32 = 520.0;
pub const PALETTE_TOP: f32 = 96.0;
pub const PALETTE_LIST_HEIGHT: f32 = 360.0;
pub const PALETTE_ROW_HEIGHT: f32 = 28.0;
pub const PALETTE_ROW_PADDING: f32 = 8.0;
/// Tallest the keyboard sheet grows before it scrolls.
pub const SHEET_HEIGHT: f32 = 420.0;
/// Key cap text size, radius and padding (x, y).
pub const KBD_TEXT: f32 = 10.0;
pub const KBD_RADIUS: u8 = 4;
pub const KBD_PADDING: Margin = Margin::symmetric(5, 1);
/// `INK` at 25 % behind a dialog.
pub const BACKDROP: Color32 = Color32::from_rgba_premultiplied(8, 9, 10, 64);
/// Deeper than a popover: `INK` at 20 %, premultiplied.
pub const DIALOG_SHADOW: egui::Shadow = egui::Shadow {
    offset: [0, 8],
    blur: 24,
    spread: 0,
    color: Color32::from_rgba_premultiplied(6, 7, 8, 51),
};

/// Dialog surface: 16 px padding, 1 px `LINE` border, radius 10, deep shadow.
pub fn dialog_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, LINE))
        .corner_radius(DIALOG_RADIUS)
        .inner_margin(DIALOG_PADDING)
        .shadow(DIALOG_SHADOW)
}

/// A dialog's primary action: `ACCENT_TEXT` fill, `SURFACE` text.
pub fn primary_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text).color(SURFACE)).fill(ACCENT_TEXT)
}

/// A destructive dialog action: `ERROR` fill, `SURFACE` text.
pub fn danger_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text).color(SURFACE)).fill(ERROR)
}

/// Section label: 11 px semibold caps in `INK_3`.
pub fn label_caps(text: &str) -> egui::RichText {
    egui::RichText::new(text.to_uppercase())
        .size(11.0)
        .extra_letter_spacing(11.0 * 0.06)
        .family(egui::FontFamily::Name(SEMIBOLD.into()))
        .color(INK_3)
}

/// The dock's look: `CANVAS` tab bar, `SURFACE` body, `DIVIDER` separators,
/// `ACCENT` focus and drop hints. The active tab's underline is drawn by the dock.
pub fn dock_style(style: &egui::Style) -> egui_dock::Style {
    let mut dock = egui_dock::Style::from_egui(style);
    dock.tab_bar.bg_fill = CANVAS;
    dock.tab_bar.height = DOCK_TAB_HEIGHT;
    dock.tab_bar.hline_color = DIVIDER;
    dock.tab.tab_body.bg_fill = SURFACE;
    dock.tab.tab_body.stroke = Stroke::NONE;
    for tab in [&mut dock.tab.inactive, &mut dock.tab.inactive_with_kb_focus] {
        tab.text_color = INK_2;
        tab.bg_fill = CANVAS;
    }
    dock.tab.hovered.bg_fill = CANVAS;
    for tab in [
        &mut dock.tab.active,
        &mut dock.tab.focused,
        &mut dock.tab.active_with_kb_focus,
        &mut dock.tab.focused_with_kb_focus,
    ] {
        tab.text_color = INK;
        tab.bg_fill = SURFACE;
    }
    for tab in [
        &mut dock.tab.inactive_with_kb_focus,
        &mut dock.tab.active_with_kb_focus,
        &mut dock.tab.focused_with_kb_focus,
    ] {
        tab.outline_color = ACCENT;
    }
    dock.separator.width = 1.0;
    dock.separator.color_idle = DIVIDER;
    dock.separator.color_hovered = ACCENT;
    dock.separator.color_dragged = ACCENT;
    dock.overlay.selection_color = ACCENT.gamma_multiply(0.2);
    dock.overlay.button_color = ACCENT;
    dock.overlay.button_border_stroke.color = ACCENT;
    // egui_dock draws the close cross on every closable tab; a transparent idle
    // colour shows it only while the pointer is over it.
    dock.buttons.close_tab_color = Color32::TRANSPARENT;
    dock.buttons.close_tab_active_color = INK;
    dock.buttons.close_tab_bg_fill = CANVAS;
    dock
}

/// An icon at 16 and its text at 12 in one layout job; the text colour comes from the widget.
pub fn icon_label(icon: &str, text: &str) -> egui::WidgetText {
    let format = |size| egui::TextFormat {
        font_id: egui::FontId::proportional(size),
        color: Color32::PLACEHOLDER,
        valign: egui::Align::Center,
        ..Default::default()
    };
    let mut job = egui::text::LayoutJob::default();
    job.append(icon, 0.0, format(ICON_CHROME));
    job.append(&format!(" {text}"), 0.0, format(CHROME_TEXT));
    job.into()
}

/// A key cap: `text` in mono 10 on a bordered `SURFACE` chip. Painted by hand so its height
/// is the text's plus padding, also in a row that centres vertically.
pub fn kbd(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let galley =
        ui.painter()
            .layout_no_wrap(text.to_owned(), egui::FontId::monospace(KBD_TEXT), INK_3);
    let padding = KBD_PADDING.sum();
    let (rect, response) = ui.allocate_exact_size(galley.size() + padding, egui::Sense::hover());
    ui.painter().rect(
        rect,
        KBD_RADIUS,
        SURFACE,
        Stroke::new(1.0_f32, LINE),
        egui::StrokeKind::Inside,
    );
    let corner = rect.min + egui::vec2(KBD_PADDING.left.into(), KBD_PADDING.top.into());
    ui.painter().galley(corner, galley, INK_3);
    response
}

/// Numbers, counts and coordinates: JetBrains Mono.
pub fn mono(text: impl Into<String>, size: f32) -> egui::RichText {
    egui::RichText::new(text).font(egui::FontId::monospace(size))
}

/// Runs `add` with every text in mono 12, so `DragValue` fields read as numbers.
pub fn with_mono_numbers<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let before = ui.style().override_font_id.clone();
    ui.style_mut().override_font_id = Some(egui::FontId::monospace(CHROME_TEXT));
    let result = add(ui);
    ui.style_mut().override_font_id = before;
    result
}

/// The 16 px ring cut drawn at 32 px, decoded once and cached in `ctx`.
pub fn mark_texture(ctx: &egui::Context) -> egui::TextureHandle {
    let id = egui::Id::new("cirrus_mark");
    if let Some(texture) = ctx.data(|data| data.get_temp::<egui::TextureHandle>(id)) {
        return texture;
    }
    let png = image::load_from_memory(include_bytes!("../assets/ring-16@2x.png"))
        .expect("bundled mark decodes")
        .to_rgba8();
    let size = [png.width() as usize, png.height() as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, png.as_raw());
    let texture = ctx.load_texture("cirrus_mark", image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
    texture
}

/// Menu item metrics: egui resets the padding inside menus, so each menu body calls this.
pub fn menu_items(ui: &mut egui::Ui) {
    ui.spacing_mut().button_padding = egui::vec2(10.0, 6.0);
    let widgets = &mut ui.style_mut().visuals.widgets;
    for widget in [
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
        &mut widgets.open,
    ] {
        widget.corner_radius = CornerRadius::same(4);
    }
}

fn font_definitions() -> egui::FontDefinitions {
    use egui::{FontData, FontFamily};
    let mut fonts = egui::FontDefinitions::default();
    for (name, bytes) in [
        (
            "inter",
            &include_bytes!("../assets/fonts/Inter-Regular.ttf")[..],
        ),
        (
            "inter-semibold",
            &include_bytes!("../assets/fonts/Inter-SemiBold.ttf")[..],
        ),
        (
            "jetbrains-mono",
            &include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf")[..],
        ),
        (
            "roboto-slab",
            &include_bytes!("../assets/fonts/RobotoSlab-Bold.ttf")[..],
        ),
    ] {
        fonts.font_data.insert(
            name.to_owned(),
            std::sync::Arc::new(FontData::from_static(bytes)),
        );
    }
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "inter".to_owned());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "jetbrains-mono".to_owned());
    fonts.families.insert(
        FontFamily::Name(SLAB.into()),
        vec!["roboto-slab".to_owned()],
    );
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    // Custom tool glyphs (U+F000..F005), a fallback right after phosphor.
    fonts.font_data.insert(
        "cirrus-icons".to_owned(),
        std::sync::Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/cirrus-icons.ttf"
        ))),
    );
    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    let after_phosphor = proportional
        .iter()
        .position(|n| n == "phosphor")
        .map_or(proportional.len(), |i| i + 1);
    proportional.insert(after_phosphor, "cirrus-icons".to_owned());
    let semibold: Vec<String> = std::iter::once("inter-semibold".to_owned())
        .chain(fonts.families[&FontFamily::Proportional].iter().cloned())
        .collect();
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD.into()), semibold);
    fonts
}

/// Installs the bundled fonts, phosphor icons and the light style. Call once at startup.
pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(font_definitions());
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
        style.text_styles = [
            (TextStyle::Small, egui::FontId::proportional(11.0)),
            (TextStyle::Body, egui::FontId::proportional(12.0)),
            (TextStyle::Button, egui::FontId::proportional(12.0)),
            (TextStyle::Monospace, egui::FontId::monospace(12.0)),
            (
                TextStyle::Heading,
                egui::FontId::new(14.0, egui::FontFamily::Name(SEMIBOLD.into())),
            ),
        ]
        .into();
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
    use cirrus_render::SCALAR_RAMP;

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
    fn fonts_cover_app_symbols() {
        use egui_phosphor::regular as icons;
        let ctx = egui::Context::default();
        install(&ctx);
        // Fonts only exist after the first pass.
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        let proportional = egui::FontId::proportional(12.0);
        let symbols = "—…≥⌄×·●’";
        // Every phosphor constant used by panels.rs and class_tree.rs.
        let used = [
            icons::HAND,
            icons::ARROWS_OUT_CARDINAL,
            icons::BOUNDING_BOX,
            icons::INFO,
            icons::RULER,
            icons::LINE_SEGMENTS,
            icons::ARROWS_VERTICAL,
            icons::LASSO,
            icons::POLYGON,
            icons::FOLDER_OPEN,
            icons::FILE,
            icons::FOLDER,
            icons::FILE_CLOUD,
            icons::FLOPPY_DISK,
            icons::FLOPPY_DISK_BACK,
            icons::ARROW_U_UP_LEFT,
            icons::ARROW_U_UP_RIGHT,
            icons::X,
            icons::EYE,
            icons::EYE_SLASH,
            icons::CORNERS_OUT,
            icons::ARROWS_CLOCKWISE,
            icons::WARNING,
            icons::LINK_BREAK,
            icons::LINK_SIMPLE,
            icons::CARET_DOWN,
            icons::TRASH,
            icons::PERSPECTIVE,
            icons::SQUARE,
            icons::CIRCLE_HALF,
            icons::PALETTE,
            icons::MINUS,
            icons::EXPORT,
            icons::PLUS,
            icons::FUNNEL,
            icons::WARNING_OCTAGON,
            icons::MAGNIFYING_GLASS,
            icons::KEYBOARD,
            icons::INTERSECT,
            icons::CHECK,
        ];
        ctx.fonts_mut(|fonts| {
            // Inter ships private-use alternates over phosphor's codepoints; they are stripped
            // from the bundled files, else icons render as accented letters.
            let semibold = egui::FontId::new(12.0, egui::FontFamily::Name(SEMIBOLD.into()));
            for icon in used {
                for font in [&proportional, &semibold] {
                    assert!(fonts.has_glyphs(font, icon), "missing icon {icon:?}");
                }
            }
            for c in symbols.chars() {
                assert!(
                    fonts.has_glyphs(&proportional, &c.to_string()),
                    "missing {c}"
                );
            }
        });
    }

    #[test]
    fn icon_font_has_the_custom_glyphs() {
        use crate::icons;
        let ctx = egui::Context::default();
        install(&ctx);
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        let font = egui::FontId::proportional(20.0);
        ctx.fonts_mut(|fonts| {
            for glyph in [
                icons::SECTION,
                icons::NORMALS,
                icons::HEIGHT_ABOVE_GROUND,
                icons::CLOUD_DISTANCE,
                icons::M3C2,
                icons::LEVEL,
                icons::HAND,
            ] {
                assert!(fonts.has_glyphs(&font, glyph), "missing icon {glyph:?}");
            }
        });
    }

    #[test]
    #[ignore]
    fn snapshot_icon_font_glyphs() {
        use crate::icons;
        let glyphs = [
            icons::SECTION,
            icons::NORMALS,
            icons::HEIGHT_ABOVE_GROUND,
            icons::CLOUD_DISTANCE,
            icons::M3C2,
            icons::LEVEL,
        ];
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(300.0, 80.0))
            .build_ui(|ui| {
                install(ui.ctx());
                for size in [20.0_f32, 16.0] {
                    ui.horizontal(|ui| {
                        for glyph in glyphs {
                            ui.label(egui::RichText::new(glyph).size(size).color(INK_2));
                        }
                    });
                }
            });
        harness.run();
        harness.snapshot("icon_font_glyphs");
    }

    #[test]
    fn type_scale_matches() {
        let ctx = egui::Context::default();
        install(&ctx);
        let styles = ctx.style().text_styles.clone();
        let size = |style: &TextStyle| styles[style].size;
        assert_eq!(size(&TextStyle::Small), 11.0);
        assert_eq!(size(&TextStyle::Body), 12.0);
        assert_eq!(size(&TextStyle::Button), 12.0);
        assert_eq!(size(&TextStyle::Monospace), 12.0);
        assert_eq!(size(&TextStyle::Heading), 14.0);
        assert_eq!(
            styles[&TextStyle::Heading].family,
            egui::FontFamily::Name(SEMIBOLD.into())
        );
        assert_eq!(
            styles[&TextStyle::Monospace].family,
            egui::FontFamily::Monospace
        );
    }

    #[test]
    fn label_caps_is_small_uppercase_semibold() {
        let text = label_caps("Classes");
        assert_eq!(text.text(), "CLASSES");
        let job = egui::WidgetText::from(text).into_layout_job(
            &egui::Style::default(),
            egui::FontSelection::Default,
            egui::Align::Min,
        );
        assert!((job.sections[0].format.extra_letter_spacing - 0.66).abs() < 1e-6);
    }

    #[test]
    fn icon_label_sizes() {
        let egui::WidgetText::LayoutJob(job) = icon_label("x", "Fit") else {
            panic!("icon_label builds a layout job");
        };
        let sizes: Vec<f32> = job.sections.iter().map(|s| s.format.font_id.size).collect();
        assert_eq!(sizes, [16.0, 12.0]);
    }

    #[test]
    fn mono_numbers_override() {
        let ctx = egui::Context::default();
        let mut seen = None;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                with_mono_numbers(ui, |ui| seen = ui.style().override_font_id.clone());
                assert!(ui.style().override_font_id.is_none());
            });
        });
        assert_eq!(seen, Some(egui::FontId::monospace(12.0)));
    }

    #[test]
    fn viewport_clear_round_trips() {
        let [r, g, b] = viewport_clear().map(|c| c as f32);
        assert_eq!(Color32::from(egui::Rgba::from_rgb(r, g, b)), VIEWPORT);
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

    #[test]
    fn ramp_colour_hits_the_stops() {
        let blue_red = ScalarRamp::BlueRed;
        assert_eq!(ramp_colour(blue_red, -1.0), rgb(SCALAR_RAMP[0]));
        assert_eq!(ramp_colour(blue_red, 0.0), rgb(SCALAR_RAMP[2]));
        assert_eq!(ramp_colour(blue_red, 1.0), rgb(SCALAR_RAMP[4]));
        assert_eq!(ramp_colour(blue_red, 2.0), rgb(SCALAR_RAMP[4]));
        let viridis = ScalarRamp::Viridis.stops();
        assert_eq!(ramp_colour(ScalarRamp::Viridis, -1.0), rgb(viridis[0]));
        let (a, b) = (SCALAR_RAMP[2], SCALAR_RAMP[3]);
        let mid = ramp_colour(blue_red, 0.25).to_array();
        for c in 0..3 {
            let want = (f32::from(a[c]) + f32::from(b[c])) / 2.0;
            assert!((f32::from(mid[c]) - want).abs() <= 1.0, "channel {c}");
        }
    }
}
