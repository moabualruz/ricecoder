use ratatui::{buffer::Buffer, layout::Rect, widgets::Widget};
use ricecoder_tui::banner::{BannerArea, BannerComponent, BannerComponentConfig, BannerSize};
use ricecoder_tui::layout::Rect as LayoutRect;
use tempfile::TempDir;

fn branding(compact: &str, medium: &str, full: &str) -> TempDir {
    let d = TempDir::new().unwrap();
    std::fs::write(d.path().join("Ascii1.txt"), compact).unwrap();
    std::fs::write(d.path().join("Ascii3.txt"), medium).unwrap();
    std::fs::write(d.path().join("Ascii2.txt"), full).unwrap();
    d
}

fn empty_branding() -> TempDir {
    TempDir::new().unwrap()
}

fn cfg(dir: &TempDir) -> BannerComponentConfig {
    BannerComponentConfig {
        branding_dir: Some(dir.path().to_path_buf()),
        ..BannerComponentConfig::default()
    }
}

fn rows(buf: &Buffer, area: Rect) -> Vec<String> {
    (area.y..area.y + area.height)
        .map(|y| {
            (area.x..area.x + area.width)
                .map(|x| buf[(x, y)].symbol().to_string())
                .collect()
        })
        .collect()
}

#[test]
fn size_min_heights_and_tagline() {
    assert_eq!(BannerSize::TAGLINE, "r[ Plan. Think. Code");
    assert_eq!(BannerSize::Text.min_height(), 1);
    assert_eq!(BannerSize::Compact.min_height(), 18);
    assert_eq!(BannerSize::Medium.min_height(), 31);
    assert_eq!(BannerSize::Full.min_height(), 23);
}

#[test]
fn size_from_available_height_thresholds() {
    for (h, s) in [
        (0, BannerSize::Text),
        (17, BannerSize::Text),
        (18, BannerSize::Compact),
        (22, BannerSize::Compact),
        (23, BannerSize::Full),
        (30, BannerSize::Full),
        (31, BannerSize::Medium),
        (200, BannerSize::Medium),
    ] {
        assert_eq!(BannerSize::from_available_height(h), s, "{h}");
    }
}

#[test]
fn default_config_values() {
    let c = BannerComponentConfig::default();
    assert!(c.enabled && c.show_border);
    assert_eq!(c.height, 20);
    assert_eq!(c.fallback_text, "RiceCoder");
    assert_eq!(c.size, BannerSize::Medium);
    assert!(c.svg_path.is_none() && c.branding_dir.is_none());
}

#[test]
fn render_banner_uses_size_specific_ascii() {
    let d = branding("COMPACT", "MEDIUM", "FULL");
    let mut b = BannerComponent::new(cfg(&d));
    assert_eq!(b.render_banner(), "MEDIUM");
    b.set_size(BannerSize::Compact);
    assert_eq!(b.render_banner(), "COMPACT");
    b.set_size(BannerSize::Full);
    assert_eq!(b.render_banner(), "FULL");
    b.set_size(BannerSize::Text);
    assert_eq!(b.render_banner(), "r[ Plan. Think. Code");
}

#[test]
fn render_banner_falls_back_to_plain_text_without_ascii() {
    let d = empty_branding();
    let mut b = BannerComponent::new(cfg(&d));
    assert_eq!(b.render_banner(), "=== RiceCoder ===");
    b.set_fallback_text("Other".to_string());
    assert_eq!(b.render_banner(), "=== Other ===");
}

#[test]
fn disabled_banner_renders_nothing_and_has_zero_height() {
    let d = empty_branding();
    let mut b = BannerComponent::new(BannerComponentConfig {
        enabled: false,
        ..cfg(&d)
    });
    assert!(!b.is_enabled());
    assert_eq!(b.height(), 0);
    assert_eq!(b.render_banner(), "");
    let area = Rect::new(0, 0, 10, 3);
    let mut buf = Buffer::empty(area);
    (&mut b).render(area, &mut buf);
    assert_eq!(buf, Buffer::empty(area));
    b.set_enabled(true);
    assert!(b.is_enabled());
    assert_eq!(b.height(), 20);
}

#[test]
fn cache_is_invalidated_by_mutators() {
    let d = branding("c", "first", "f");
    let mut b = BannerComponent::new(cfg(&d));
    assert_eq!(b.render_banner(), "first");
    std::fs::write(d.path().join("Ascii3.txt"), "second").unwrap();
    assert_eq!(b.render_banner(), "first");
    b.clear_cache();
    assert_eq!(b.render_banner(), "first");
    b.load_ascii_fallbacks(d.path());
    assert_eq!(b.render_banner(), "second");
    std::fs::write(d.path().join("Ascii3.txt"), "third").unwrap();
    b.set_svg_path(None);
    b.load_ascii_fallbacks(d.path());
    assert_eq!(b.render_banner(), "third");
}

#[test]
fn cached_output_survives_until_changed() {
    let d = branding("c", "m", "f");
    let mut b = BannerComponent::new(cfg(&d));
    let first = b.render_banner();
    std::fs::remove_file(d.path().join("Ascii3.txt")).unwrap();
    assert_eq!(b.render_banner(), first);
    b.set_enabled(false);
    assert_eq!(b.render_banner(), "");
    b.set_enabled(true);
    assert_eq!(b.render_banner(), "m");
}

#[test]
fn set_theme_colors_clears_cache() {
    let d = branding("c", "one", "f");
    let mut b = BannerComponent::new(cfg(&d));
    assert_eq!(b.render_banner(), "one");
    std::fs::write(d.path().join("Ascii3.txt"), "two").unwrap();
    b.load_ascii_fallbacks(d.path());
    b.set_theme_colors(ricecoder_images::ThemeColors {
        primary: (255, 255, 255),
        secondary: (0, 0, 0),
        accent: (255, 0, 0),
    });
    assert_eq!(b.render_banner(), "two");
}

#[test]
fn size_mutators_adjust_height() {
    let d = empty_branding();
    let mut b = BannerComponent::new(cfg(&d));
    assert_eq!(b.size(), BannerSize::Medium);
    b.set_text_mode();
    assert_eq!(b.size(), BannerSize::Text);
    assert_eq!(b.height(), 1);
    b.auto_size(25);
    assert_eq!(b.size(), BannerSize::Full);
    assert_eq!(b.height(), 23);
    b.auto_size(19);
    assert_eq!(b.size(), BannerSize::Compact);
    assert_eq!(b.height(), 18);
}

#[test]
fn update_config_replaces_settings_and_reloads_branding() {
    let d1 = branding("c1", "m1", "f1");
    let d2 = branding("c2", "m2", "f2");
    let mut b = BannerComponent::new(cfg(&d1));
    assert_eq!(b.render_banner(), "m1");
    b.update_config(BannerComponentConfig {
        height: 7,
        size: BannerSize::Full,
        ..cfg(&d2)
    });
    assert_eq!(b.height(), 7);
    assert_eq!(b.size(), BannerSize::Full);
    assert_eq!(b.render_banner(), "f2");
}

#[test]
fn widget_renders_title_and_art_inside_border() {
    let d = branding("c", "ABC\nDEF", "f");
    let mut b = BannerComponent::new(cfg(&d));
    let area = Rect::new(0, 0, 14, 5);
    let mut buf = Buffer::empty(area);
    (&mut b).render(area, &mut buf);
    let r = rows(&buf, area);
    assert!(r[0].starts_with("┌RiceCoder"), "{:?}", r[0]);
    assert!(r[1].starts_with("│ABC"), "{:?}", r[1]);
    assert!(r[2].starts_with("│DEF"), "{:?}", r[2]);
    assert!(r[4].starts_with('└'));
}

#[test]
fn widget_truncates_long_ascii_lines() {
    let d = branding("c", "0123456789ABCDEFGHIJ", "f");
    let mut b = BannerComponent::new(cfg(&d));
    let area = Rect::new(0, 0, 8, 3);
    let mut buf = Buffer::empty(area);
    (&mut b).render(area, &mut buf);
    let r = rows(&buf, area);
    assert_eq!(r[1], "│012345│");
}

#[test]
fn widget_handles_multibyte_art_wider_than_area() {
    let d = branding("c", "██████████", "f");
    let mut b = BannerComponent::new(cfg(&d));
    let area = Rect::new(0, 0, 7, 3);
    let mut buf = Buffer::empty(area);
    (&mut b).render(area, &mut buf);
    let r = rows(&buf, area);
    assert!(r[1].starts_with("│█"), "{:?}", r[1]);
}

#[test]
fn widget_zero_height_area_is_noop() {
    let d = empty_branding();
    let mut b = BannerComponent::new(cfg(&d));
    let area = Rect::new(0, 0, 10, 0);
    let mut buf = Buffer::empty(area);
    (&mut b).render(area, &mut buf);
    assert_eq!(buf, Buffer::empty(area));
}

#[test]
fn banner_area_calculation() {
    let d = empty_branding();
    let a = BannerArea::new(BannerComponentConfig {
        height: 6,
        ..cfg(&d)
    });
    let term = LayoutRect::new(2, 3, 80, 24);
    let banner = a.calculate_area(term).unwrap();
    assert_eq!(
        (banner.x, banner.y, banner.width, banner.height),
        (2, 3, 80, 6)
    );
    let rest = a.remaining_area(term);
    assert_eq!((rest.x, rest.y, rest.width, rest.height), (2, 9, 80, 18));

    let tiny = LayoutRect::new(0, 0, 80, 4);
    assert_eq!(a.calculate_area(tiny).unwrap().height, 4);
    assert_eq!(a.remaining_area(tiny).height, 0);
    assert!(a.calculate_area(LayoutRect::new(0, 0, 80, 0)).is_none());
}

#[test]
fn banner_area_disabled_leaves_terminal_untouched() {
    let d = empty_branding();
    let mut a = BannerArea::new(BannerComponentConfig {
        enabled: false,
        ..cfg(&d)
    });
    let term = LayoutRect::new(0, 0, 80, 24);
    assert!(a.calculate_area(term).is_none());
    let rest = a.remaining_area(term);
    assert_eq!((rest.x, rest.y, rest.width, rest.height), (0, 0, 80, 24));
    assert!(!a.component().is_enabled());

    a.update_config(BannerComponentConfig {
        height: 5,
        ..cfg(&d)
    });
    assert_eq!(a.calculate_area(term).unwrap().height, 5);
    assert!(a.component().is_enabled());
    a.component_mut().set_enabled(false);
    assert!(!a.component().is_enabled());
}
