use ricecoder_tui::image_widget::{ImageFormat, ImageWidget, RenderMode};
use ricecoder_tui::terminal_state::{
    CapabilityOverrides, ColorSupport, TerminalCapabilities, TerminalType,
};
use tempfile::TempDir;

fn caps(sixel: bool) -> TerminalCapabilities {
    TerminalCapabilities {
        terminal_type: TerminalType::Unknown,
        color_support: ColorSupport::TrueColor,
        mouse_support: true,
        sixel_support: sixel,
        kitty_graphics_support: false,
        iterm2_inline_images_support: false,
        wezterm_multiplexer_support: false,
        unicode_placeholder_support: false,
        block_graphics_support: false,
        ansi_art_support: false,
        unicode_support: true,
        is_ssh: false,
        is_tmux: false,
        tmux_version: None,
        size: (80, 24),
        overrides_applied: CapabilityOverrides::default(),
    }
}

fn png(dir: &TempDir, name: &str, w: u32, h: u32) -> std::path::PathBuf {
    let path = dir.path().join(name);
    image::RgbaImage::from_pixel(w, h, image::Rgba([10, 20, 30, 255]))
        .save(&path)
        .unwrap();
    path
}

#[test]
fn format_from_extension_is_case_insensitive() {
    for (ext, f) in [
        ("png", ImageFormat::Png),
        ("JPG", ImageFormat::Jpeg),
        ("jpeg", ImageFormat::Jpeg),
        ("Gif", ImageFormat::Gif),
        ("webp", ImageFormat::WebP),
        ("svg", ImageFormat::Svg),
    ] {
        assert_eq!(ImageFormat::from_extension(ext), Some(f), "{ext}");
    }
    assert_eq!(ImageFormat::from_extension("bmp"), None);
    assert_eq!(ImageFormat::from_extension(""), None);
}

#[test]
fn format_names() {
    assert_eq!(ImageFormat::Png.name(), "PNG");
    assert_eq!(ImageFormat::Jpeg.name(), "JPEG");
    assert_eq!(ImageFormat::Gif.name(), "GIF");
    assert_eq!(ImageFormat::WebP.name(), "WebP");
    assert_eq!(ImageFormat::Svg.name(), "SVG");
}

#[test]
fn new_widget_defaults_and_render_mode_selection() {
    let w = ImageWidget::new(&caps(true));
    assert_eq!(w.render_mode(), RenderMode::Sixel);
    assert_eq!(
        ImageWidget::new(&caps(false)).render_mode(),
        RenderMode::UnicodeBlocks
    );
    assert!(!w.is_loaded());
    assert_eq!((w.width(), w.height()), (0, 0));
    assert_eq!(w.title(), "Image");
    assert!(w.show_borders());
    assert!(w.maintain_aspect_ratio());
    assert!(w.path().is_none() && w.format().is_none());
    assert!(w.data().is_none());
    assert!(w.protocol().is_none());
}

#[test]
fn setters_roundtrip() {
    let mut w = ImageWidget::new(&caps(false));
    w.set_title("Pic");
    w.set_show_borders(false);
    w.set_maintain_aspect_ratio(false);
    w.set_render_mode(RenderMode::Ascii);
    w.set_dimensions(30, 40);
    assert_eq!(w.title(), "Pic");
    assert!(!w.show_borders());
    assert!(!w.maintain_aspect_ratio());
    assert_eq!(w.render_mode(), RenderMode::Ascii);
    assert_eq!((w.width(), w.height()), (30, 40));
}

#[test]
fn unloaded_widget_outputs() {
    let w = ImageWidget::new(&caps(false));
    assert_eq!(w.get_display_text(), "[No image loaded]");
    assert!(w.get_sixel_data().is_none());
    assert!(w.get_unicode_blocks().is_none());
    assert!(w.get_ascii_art().is_none());
    assert!(w.get_rendered_output().is_none());
}

#[test]
fn load_missing_file_errors() {
    let d = TempDir::new().unwrap();
    let mut w = ImageWidget::new(&caps(false));
    let e = w.load_from_file(d.path().join("none.png")).unwrap_err();
    assert!(e.starts_with("File not found:"), "{e}");
    assert!(!w.is_loaded());
}

#[test]
fn load_without_extension_or_unsupported_errors() {
    let d = TempDir::new().unwrap();
    let noext = d.path().join("noext");
    std::fs::write(&noext, b"x").unwrap();
    let mut w = ImageWidget::new(&caps(false));
    assert_eq!(w.load_from_file(&noext).unwrap_err(), "No file extension");
    let bmp = d.path().join("a.bmp");
    std::fs::write(&bmp, b"x").unwrap();
    assert_eq!(
        w.load_from_file(&bmp).unwrap_err(),
        "Unsupported image format: bmp"
    );
}

#[test]
fn load_corrupt_image_reports_decode_error() {
    let d = TempDir::new().unwrap();
    let p = d.path().join("bad.png");
    std::fs::write(&p, b"not really a png").unwrap();
    let mut w = ImageWidget::new(&caps(false));
    let e = w.load_from_file(&p).unwrap_err();
    assert!(e.starts_with("Failed to"), "{e}");
    assert!(!w.is_loaded());
}

#[test]
fn load_png_from_file_sets_state_and_dimensions() {
    let d = TempDir::new().unwrap();
    let p = png(&d, "ok.png", 8, 4);
    let mut w = ImageWidget::new(&caps(false));
    w.load_from_file(&p).unwrap();
    assert!(w.is_loaded());
    assert_eq!(w.format(), Some(ImageFormat::Png));
    assert_eq!(w.path(), Some(&p));
    assert!(w.protocol().is_some());
    assert!(w.protocol_mut().is_some());
    assert_eq!((w.width(), w.height()), (8, 4));
    assert_eq!(w.get_display_text(), "[Image: PNG (8x4)]");
    let _ = w.widget();
}

#[test]
fn load_from_data_and_derived_outputs() {
    let d = TempDir::new().unwrap();
    let p = png(&d, "ok.png", 6, 3);
    let bytes = std::fs::read(p).unwrap();
    let mut w = ImageWidget::new(&caps(true));
    w.load_from_data(bytes, ImageFormat::Png).unwrap();
    assert!(w.is_loaded());
    assert_eq!((w.width(), w.height()), (6, 3));
    assert!(w.get_sixel_data().unwrap().contains("PNG (6x3)"));
    assert!(w.get_unicode_blocks().unwrap().contains("PNG (6x3)"));
    assert!(w.get_ascii_art().unwrap().contains("PNG (6x3)"));
    assert_eq!(
        w.get_rendered_output().unwrap(),
        "Image loaded: PNG (6x3) - rendered via ratatui-image"
    );
}

#[test]
fn load_from_bad_data_errors() {
    let mut w = ImageWidget::new(&caps(false));
    let e = w
        .load_from_data(vec![1, 2, 3], ImageFormat::Png)
        .unwrap_err();
    assert!(e.starts_with("Failed to decode image data"), "{e}");
    assert!(!w.is_loaded());
}

#[test]
fn clear_and_add_images_reset_state() {
    let d = TempDir::new().unwrap();
    let bytes = std::fs::read(png(&d, "a.png", 2, 2)).unwrap();
    let mut w = ImageWidget::new(&caps(false));
    w.load_from_data(bytes.clone(), ImageFormat::Png).unwrap();
    w.clear();
    assert!(!w.is_loaded() && w.protocol().is_none() && w.format().is_none());
    assert_eq!((w.width(), w.height()), (0, 0));
    w.load_from_data(bytes, ImageFormat::Png).unwrap();
    w.add_images(vec![]);
    assert!(!w.is_loaded());
}

#[test]
fn scaled_dimensions() {
    let mut w = ImageWidget::new(&caps(false));
    assert_eq!(w.calculate_scaled_dimensions(100, 50), (100, 50));
    w.set_dimensions(200, 100);
    assert_eq!(w.calculate_scaled_dimensions(100, 100), (100, 50));
    assert_eq!(w.calculate_scaled_dimensions(400, 40), (80, 40));
    w.set_maintain_aspect_ratio(false);
    assert_eq!(w.calculate_scaled_dimensions(100, 100), (100, 100));
}
