use eframe::egui::{self, Color32, Stroke, Vec2};
pub const CONTROL_HEIGHT: f32 = 28.0;
#[derive(Clone, Copy)]
pub struct Palette {
    pub background: Color32,
    pub panel: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub alternate: Color32,
    pub removed: Color32,
    pub added: Color32,
    pub removed_inline: Color32,
    pub added_inline: Color32,
    pub selection: Color32,
    pub warning: Color32,
    pub error: Color32,
}
impl Palette {
    pub fn new(light: bool) -> Self {
        if light {
            Self {
                background: Color32::from_rgb(247, 250, 247),
                panel: Color32::WHITE,
                text: Color32::from_rgb(24, 45, 34),
                muted: Color32::from_rgb(46, 77, 58),
                accent: Color32::from_rgb(15, 115, 80),
                alternate: Color32::from_rgb(237, 244, 239),
                removed: Color32::from_rgb(255, 237, 239),
                added: Color32::from_rgb(231, 247, 237),
                removed_inline: Color32::from_rgb(253, 195, 204),
                added_inline: Color32::from_rgb(171, 226, 192),
                selection: Color32::from_rgba_unmultiplied(15, 115, 80, 55),
                warning: Color32::from_rgb(137, 84, 10),
                error: Color32::from_rgb(170, 36, 53),
            }
        } else {
            Self {
                background: Color32::from_rgb(16, 27, 22),
                panel: Color32::from_rgb(23, 37, 29),
                text: Color32::from_rgb(223, 238, 228),
                muted: Color32::from_rgb(172, 203, 181),
                accent: Color32::from_rgb(115, 221, 179),
                alternate: Color32::from_rgb(20, 33, 25),
                removed: Color32::from_rgb(56, 35, 41),
                added: Color32::from_rgb(26, 51, 43),
                removed_inline: Color32::from_rgb(109, 48, 60),
                added_inline: Color32::from_rgb(37, 94, 67),
                selection: Color32::from_rgba_unmultiplied(115, 221, 179, 65),
                warning: Color32::from_rgb(240, 192, 113),
                error: Color32::from_rgb(255, 145, 157),
            }
        }
    }
}
pub fn apply(ctx: &egui::Context, light: bool) {
    ctx.set_theme(if light {
        egui::Theme::Light
    } else {
        egui::Theme::Dark
    });
    let colors = Palette::new(light);
    let mut visuals = if light {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    visuals.panel_fill = colors.background;
    visuals.window_fill = colors.panel;
    visuals.override_text_color = Some(colors.text);
    visuals.weak_text_color = Some(colors.muted);
    visuals.hyperlink_color = colors.accent;
    visuals.faint_bg_color = colors.alternate;
    visuals.extreme_bg_color = colors.panel;
    visuals.text_edit_bg_color = Some(colors.panel);
    visuals.code_bg_color = colors.alternate;
    visuals.warn_fg_color = colors.warning;
    visuals.error_fg_color = colors.error;
    visuals.selection.bg_fill = colors.selection;
    visuals.selection.stroke = Stroke::new(1.0_f32, colors.accent);
    ctx.set_visuals(visuals);
    ctx.style_mut(|style| {
        style.spacing.interact_size.y = CONTROL_HEIGHT;
        style.spacing.button_padding = Vec2::new(10.0, 5.0);
        style.spacing.item_spacing = Vec2::new(8.0, 7.0);
        style
            .text_styles
            .insert(egui::TextStyle::Small, egui::FontId::proportional(11.0));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subtitles_and_weak_text_have_strong_contrast_in_both_themes() {
        fn luminance(color: Color32) -> f64 {
            let linear = |value: u8| {
                let value = f64::from(value) / 255.0;
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
        }
        let ctx = egui::Context::default();
        for light in [true, false] {
            apply(&ctx, light);
            let colors = Palette::new(light);
            assert_eq!(ctx.style().visuals.weak_text_color, Some(colors.muted));
            for background in [
                colors.background,
                colors.panel,
                colors.alternate,
                colors.added,
                colors.removed,
            ] {
                let (a, b) = (luminance(colors.muted), luminance(background));
                assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 7.0);
            }
            assert_eq!(ctx.style().text_styles[&egui::TextStyle::Small].size, 11.0);
        }
    }
    #[test]
    fn buttons_and_adjacent_text_inputs_have_equal_height_in_both_themes() {
        let ctx = egui::Context::default();
        for light in [false, true] {
            apply(&ctx, light);
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        let input = ui.add(
                            egui::TextEdit::singleline(&mut String::new())
                                .min_size(Vec2::new(0.0, CONTROL_HEIGHT))
                                .vertical_align(egui::Align::Center),
                        );
                        let button = ui.button("Browse");
                        assert_eq!(input.rect.height(), CONTROL_HEIGHT);
                        assert_eq!(input.rect.height(), button.rect.height());
                        assert_eq!(input.rect.center().y, button.rect.center().y);
                    });
                });
            });
        }
    }
}
