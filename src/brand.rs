use eframe::egui::{ColorImage, IconData, TextureHandle, TextureOptions};
use std::sync::{Arc, OnceLock};

pub fn icon() -> Arc<IconData> {
    static ICON: OnceLock<Arc<IconData>> = OnceLock::new();
    ICON.get_or_init(|| {
        let decoder = png::Decoder::new(std::io::Cursor::new(include_bytes!(
            "../assets/flydiff-256.png"
        )));
        let mut reader = decoder.read_info().expect("embedded FlyDiff icon header");
        let mut rgba = vec![0; reader.output_buffer_size().expect("icon dimensions")];
        let frame = reader
            .next_frame(&mut rgba)
            .expect("embedded FlyDiff icon pixels");
        assert_eq!(frame.color_type, png::ColorType::Rgba);
        rgba.truncate(frame.buffer_size());
        Arc::new(IconData {
            rgba,
            width: frame.width,
            height: frame.height,
        })
    })
    .clone()
}
pub fn texture(ctx: &eframe::egui::Context) -> TextureHandle {
    let icon = icon();
    ctx.load_texture(
        "flydiff-logo",
        ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba),
        TextureOptions::LINEAR,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_icon_is_rgba_with_transparency_and_the_theme_green() {
        let icon = icon();
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
        assert_eq!(&icon.rgba[0..4], &[0, 0, 0, 0]);
        assert!(icon.rgba.as_chunks::<4>().0.contains(&[15, 115, 80, 255]));
    }
}
