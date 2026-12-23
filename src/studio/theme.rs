//! Colours and fonts. The palette was checked for colour blindness (each
//! neighbouring pair stays apart) against the dark card colour.
use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke};

pub const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub const PAGE: Color32 = hex(0x0f1117);
pub const CARD: Color32 = hex(0x171a22);
pub const INK: Color32 = hex(0xefefef);
pub const INK2: Color32 = hex(0x9c9c9c);
pub const MUTED: Color32 = hex(0x6f6f6f);
pub const GRID: Color32 = hex(0x2a2e38);
pub const TRACK: Color32 = hex(0x262b36);

pub const S1: Color32 = hex(0x338ced);
pub const S2: Color32 = hex(0xe76624);
pub const S3: Color32 = hex(0x00a888);
pub const S4: Color32 = hex(0xd28e05);
pub const S5: Color32 = hex(0xe24d8b);
pub const S6: Color32 = hex(0x0aac23);
pub const S7: Color32 = hex(0x9887ef);

pub const GOOD: Color32 = hex(0x0aac23);
pub const WARN: Color32 = hex(0xfbb315);
pub const SERIOUS: Color32 = hex(0xf18a59);
pub const CRIT: Color32 = hex(0xdc3c3d);

/// Green → yellow → red for 0..1.
pub fn ramp(v: f64) -> Color32 {
    let v = v.clamp(0.0, 1.0);
    let lerp = |a: Color32, b: Color32, t: f64| {
        let l = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * t).round() as u8;
        Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
    };
    if v < 0.5 {
        lerp(hex(0x1d3b5c), S1, v * 2.0)
    } else if v < 0.8 {
        lerp(S1, WARN, (v - 0.5) / 0.3)
    } else {
        lerp(WARN, CRIT, (v - 0.8) / 0.2)
    }
}

pub fn apply(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = PAGE;
    v.window_fill = CARD;
    v.extreme_bg_color = hex(0x0b0d12);
    v.faint_bg_color = hex(0x1c2029);
    v.override_text_color = Some(INK);
    v.window_stroke = Stroke::new(1.0, GRID);
    v.window_corner_radius = CornerRadius::same(10);
    v.selection.bg_fill = hex(0x1f4f86);
    v.selection.stroke = Stroke::new(1.0, INK);
    v.hyperlink_color = S1;
    let r = CornerRadius::same(6);
    v.widgets.noninteractive.bg_fill = CARD;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, GRID);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, INK2);
    v.widgets.inactive.bg_fill = hex(0x232835);
    v.widgets.inactive.weak_bg_fill = hex(0x232835);
    v.widgets.inactive.corner_radius = r;
    v.widgets.hovered.bg_fill = hex(0x2c3343);
    v.widgets.hovered.weak_bg_fill = hex(0x2c3343);
    v.widgets.hovered.corner_radius = r;
    v.widgets.active.bg_fill = hex(0x34405a);
    v.widgets.active.weak_bg_fill = hex(0x34405a);
    v.widgets.active.corner_radius = r;
    ctx.set_visuals(v);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.interaction.tooltip_delay = 0.1;
    });
    // Segoe UI on Windows, the built-in font elsewhere
    let mut fonts = FontDefinitions::default();
    for (name, file) in [("segoe", "segoeui.ttf"), ("segoe-b", "segoeuib.ttf")] {
        let p = std::path::Path::new("C:\\Windows\\Fonts").join(file);
        if let Ok(bytes) = std::fs::read(&p) {
            fonts.font_data.insert(name.into(), std::sync::Arc::new(FontData::from_owned(bytes)));
            if name == "segoe" {
                fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, name.into());
            } else {
                fonts.families.insert(FontFamily::Name("bold".into()), vec![name.into(), "segoe".into()]);
            }
        }
    }
    if !fonts.families.contains_key(&FontFamily::Name("bold".into())) {
        let p = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(FontFamily::Name("bold".into()), p);
    }
    ctx.set_fonts(fonts);
}

pub fn bold(size: f32) -> egui::FontId {
    egui::FontId::new(size, FontFamily::Name("bold".into()))
}

/// The lens icon, drawn here so no image file is needed.
pub fn icon_rgba(size: u32) -> Vec<u8> {
    let mut px = vec![0u8; (size * size * 4) as usize];
    let c = size as f32 / 2.0;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 + 0.5 - c;
            let dy = y as f32 + 0.5 - c;
            let d = (dx * dx + dy * dy).sqrt() / c;
            let i = ((y * size + x) * 4) as usize;
            let cross = (dx.abs() < c * 0.06 || dy.abs() < c * 0.06) && d < 0.8 && d > 0.2;
            let (col, a): (Color32, f32) = if d > 0.97 {
                (PAGE, 0.0)
            } else if cross {
                (S3, 1.0)
            } else if d > 0.55 && d < 0.68 {
                (S1, 1.0)
            } else if d < 0.12 {
                (S2, 1.0)
            } else {
                (hex(0x181c24), 1.0)
            };
            px[i] = col.r();
            px[i + 1] = col.g();
            px[i + 2] = col.b();
            px[i + 3] = (a * 255.0) as u8;
        }
    }
    px
}
