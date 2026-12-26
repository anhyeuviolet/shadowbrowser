//! Colours, fonts and small drawing helpers.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontFamily, FontId, Margin, RichText, Shadow, Stroke,
    TextStyle, Theme, vec2,
};

/// Glyphs from "Segoe MDL2 Assets", shipped with every supported Windows version.
pub mod glyph {
    pub const BACK: &str = "\u{E72B}";
    pub const FORWARD: &str = "\u{E72A}";
    pub const UP: &str = "\u{E74A}";
    pub const REFRESH: &str = "\u{E72C}";
    pub const SEARCH: &str = "\u{E721}";
    pub const FILTER: &str = "\u{E71C}";
    pub const FOLDER: &str = "\u{E8B7}";
    pub const FILE: &str = "\u{E8A5}";
    pub const DRIVE: &str = "\u{EDA2}";
    pub const CALENDAR: &str = "\u{E787}";
    pub const CLOSE: &str = "\u{E711}";
    pub const ZIP: &str = "\u{E7B8}";
    pub const SAVE_TO: &str = "\u{E8DE}";
    pub const RIGHT: &str = "\u{E76C}";
    pub const DOWN: &str = "\u{E70D}";
    pub const CHEVRON_UP: &str = "\u{E70E}";
    pub const LEFT: &str = "\u{E76B}";
    pub const MORE: &str = "\u{E712}";
    pub const WARNING: &str = "\u{E7BA}";
    pub const INFO: &str = "\u{E946}";
    pub const OK: &str = "\u{E73E}";
    pub const LINK: &str = "\u{E71B}";
    pub const SHIELD: &str = "\u{EA18}";
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub surface: Color32,
    pub field: Color32,
    pub border: Color32,
    pub text: Color32,
    pub weak: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub hover: Color32,
    pub stripe: Color32,
    pub selected: Color32,
    pub warn: Color32,
    pub warn_bg: Color32,
    pub error: Color32,
    pub error_bg: Color32,
    pub ok: Color32,
    pub info_bg: Color32,
}

const fn c(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const LIGHT: Palette = Palette {
    bg: c(0xF3_F4F6),
    surface: c(0xFF_FFFF),
    field: c(0xFF_FFFF),
    border: c(0xDD_E0E5),
    text: c(0x1B_1D21),
    weak: c(0x5F_6670),
    accent: c(0x0F_5FB8),
    on_accent: c(0xFF_FFFF),
    hover: c(0xEC_F1F8),
    stripe: c(0xF8_F9FB),
    selected: c(0xD3_E5FA),
    warn: c(0x8A_5300),
    warn_bg: c(0xFF_F3D6),
    error: c(0xB4_2318),
    error_bg: c(0xFD_E8E6),
    ok: c(0x1A_7F42),
    info_bg: c(0xE3_EEFC),
};

const DARK: Palette = Palette {
    bg: c(0x1C_1E22),
    surface: c(0x24_272C),
    field: c(0x2C_3036),
    border: c(0x3A_3F47),
    text: c(0xE8_EAED),
    weak: c(0xA3_AAB5),
    accent: c(0x6C_B2FF),
    on_accent: c(0x0B_1A2B),
    hover: c(0x2E_333B),
    stripe: c(0x27_2A30),
    selected: c(0x24_4567),
    warn: c(0xFF_CC66),
    warn_bg: c(0x3D_3219),
    error: c(0xFF_9A8F),
    error_bg: c(0x45_2320),
    ok: c(0x6F_D699),
    info_bg: c(0x20_3448),
};

pub fn palette(ui: &egui::Ui) -> &'static Palette {
    if ui.visuals().dark_mode { &DARK } else { &LIGHT }
}

pub fn icon_font() -> FontFamily {
    FontFamily::Name("icons".into())
}

pub fn icon(g: &str, size: f32) -> RichText {
    RichText::new(g).font(FontId::new(size, icon_font()))
}

pub fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let dir = crate::vss::windows_dir().join("Fonts");
    let mut load = |name: &str, files: &[&str]| -> bool {
        for f in files {
            if let Ok(b) = std::fs::read(dir.join(f)) {
                fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(b)));
                return true;
            }
        }
        false
    };
    let has_ui = load("segoe", &["segoeui.ttf"]);
    let has_bold = load("segoe-bold", &["seguisb.ttf", "segoeuib.ttf"]);
    let has_icons = load("mdl2", &["segmdl2.ttf", "SegoeIcons.ttf"]);

    let base = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let with = |first: Option<&str>, then: Option<&str>| -> Vec<String> {
        first.into_iter().chain(then).map(str::to_owned).chain(base.iter().cloned()).collect()
    };
    let ui_font = has_ui.then_some("segoe");
    fonts.families.insert(FontFamily::Proportional, with(ui_font, None));
    fonts.families.insert(bold(), with(has_bold.then_some("segoe-bold"), ui_font));
    fonts.families.insert(icon_font(), with(has_icons.then_some("mdl2"), ui_font));
    ctx.set_fonts(fonts);
}

pub fn install(ctx: &egui::Context) {
    install_fonts(ctx);
    for (theme, p) in [(Theme::Light, &LIGHT), (Theme::Dark, &DARK)] {
        ctx.style_mut_of(theme, |s| {
            let v = &mut s.visuals;
            v.override_text_color = Some(p.text);
            v.weak_text_color = Some(p.weak);
            v.panel_fill = p.bg;
            v.window_fill = p.surface;
            v.window_stroke = Stroke::new(1.0, p.border);
            v.window_corner_radius = CornerRadius::same(10);
            v.menu_corner_radius = CornerRadius::same(8);
            v.extreme_bg_color = p.field;
            v.text_edit_bg_color = Some(p.field);
            v.faint_bg_color = p.hover;
            v.hyperlink_color = p.accent;
            v.selection.bg_fill = p.selected;
            v.selection.stroke = Stroke::new(1.0, p.text);
            v.warn_fg_color = p.warn;
            v.error_fg_color = p.error;
            let shadow = Shadow {
                offset: [0, 4],
                blur: 16,
                spread: 0,
                color: Color32::from_black_alpha(if theme == Theme::Dark { 110 } else { 36 }),
            };
            v.popup_shadow = shadow;
            v.window_shadow = shadow;
            v.table.selected_row_fill = Some(p.selected);
            v.table.stripe_fill = Some(p.stripe);
            v.table.hovered_row_fill = Some(p.hover);
            v.table.outer_stroke = Stroke::NONE;
            v.table.header_fill = p.surface;

            let r = CornerRadius::same(6);
            let w = &mut v.widgets;
            for x in
                [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open]
            {
                x.corner_radius = r;
                x.expansion = 0.0;
                x.fg_stroke = Stroke::new(1.0, p.text);
                x.bg_stroke = Stroke::new(1.0, p.border);
            }
            w.noninteractive.bg_fill = p.surface;
            w.noninteractive.weak_bg_fill = p.surface;
            w.inactive.bg_fill = p.field;
            w.inactive.weak_bg_fill = p.field;
            for x in [&mut w.hovered, &mut w.open] {
                x.bg_fill = p.hover;
                x.weak_bg_fill = p.hover;
            }
            w.hovered.bg_stroke = Stroke::new(1.0, p.weak);
            w.active.bg_fill = p.selected;
            w.active.weak_bg_fill = p.selected;

            s.spacing.item_spacing = vec2(8.0, 6.0);
            s.spacing.button_padding = vec2(10.0, 5.0);
            s.spacing.interact_size.y = 30.0;
            s.spacing.menu_margin = Margin::same(6);
            s.spacing.combo_height = 420.0;
            s.interaction.selectable_labels = false;
            s.interaction.tooltip_delay = 0.4;
            for (style, size) in [
                (TextStyle::Small, 12.0),
                (TextStyle::Body, 14.0),
                (TextStyle::Button, 14.0),
            ] {
                s.text_styles.insert(style, FontId::new(size, FontFamily::Proportional));
            }
            s.text_styles.insert(TextStyle::Heading, FontId::new(18.0, bold()));
        });
    }
}
