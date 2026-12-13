use std::sync::Mutex;

use ricecoder_tui::style::*;

static ENV_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn from_hex_parses_and_roundtrips() {
    let c = Color::from_hex("#1a2B3c").unwrap();
    assert_eq!(c, Color::new(0x1a, 0x2b, 0x3c));
    assert_eq!(c.to_hex(), "#1a2b3c");
}

#[test]
fn from_hex_rejects_bad_input() {
    assert!(Color::from_hex("123456").is_none());
    assert!(Color::from_hex("#12345").is_none());
    assert!(Color::from_hex("#1234567").is_none());
    assert!(Color::from_hex("#gg0000").is_none());
    assert!(Color::from_hex("").is_none());
}

#[test]
fn from_hex_rejects_multibyte_without_panicking() {
    assert!(Color::from_hex("#1é234").is_none());
}

#[test]
fn to_ratatui_is_rgb() {
    assert_eq!(
        Color::new(1, 2, 3).to_ratatui(),
        ratatui::style::Color::Rgb(1, 2, 3)
    );
}

#[test]
fn luminance_extremes() {
    assert!(Color::new(0, 0, 0).luminance().abs() < 1e-6);
    assert!((Color::new(255, 255, 255).luminance() - 1.0).abs() < 1e-3);
    let dark_branch = Color::new(5, 5, 5).luminance();
    assert!((dark_branch - 5.0 / 255.0 / 12.92).abs() < 1e-6);
}

#[test]
fn contrast_black_white_is_21() {
    let b = Color::new(0, 0, 0);
    let w = Color::new(255, 255, 255);
    assert!((b.contrast_ratio(&w) - 21.0).abs() < 0.01);
    assert!((w.contrast_ratio(&b) - 21.0).abs() < 0.01);
    assert!(b.meets_wcag_aa(&w));
    assert!(b.meets_wcag_aaa(&w));
}

#[test]
fn wcag_thresholds_distinguish_levels() {
    let white = Color::new(255, 255, 255);
    let grey = Color::new(118, 118, 118);
    assert!(grey.meets_wcag_aa(&white));
    assert!(!grey.meets_wcag_aaa(&white));
    let light = Color::new(200, 200, 200);
    assert!(!light.meets_wcag_aa(&white));
    assert!((white.contrast_ratio(&white) - 1.0).abs() < 1e-6);
}

#[test]
fn adapt_by_support_level() {
    let c = Color::new(200, 100, 50);
    assert_eq!(c.adapt(ColorSupport::TrueColor), c);
    assert_eq!(c.adapt(ColorSupport::Color256), Color::new(153, 51, 0));
    assert_eq!(c.adapt(ColorSupport::Color16), Color::new(255, 0, 0));
}

#[test]
fn ansi256_quantizes_to_cube() {
    assert_eq!(Color::new(0, 0, 0).to_ansi256(), Color::new(0, 0, 0));
    assert_eq!(
        Color::new(255, 255, 255).to_ansi256(),
        Color::new(255, 255, 255)
    );
}

#[test]
fn ansi16_mapping_branches() {
    assert_eq!(Color::new(10, 10, 10).to_ansi16(), Color::new(0, 0, 0));
    assert_eq!(
        Color::new(250, 250, 250).to_ansi16(),
        Color::new(255, 255, 255)
    );
    assert_eq!(Color::new(200, 50, 50).to_ansi16(), Color::new(255, 0, 0));
    assert_eq!(Color::new(50, 200, 50).to_ansi16(), Color::new(0, 255, 0));
    assert_eq!(Color::new(50, 50, 200).to_ansi16(), Color::new(0, 0, 255));
    assert_eq!(
        Color::new(200, 200, 50).to_ansi16(),
        Color::new(255, 255, 0)
    );
    assert_eq!(
        Color::new(200, 50, 200).to_ansi16(),
        Color::new(255, 0, 255)
    );
    assert_eq!(
        Color::new(50, 200, 200).to_ansi16(),
        Color::new(0, 255, 255)
    );
    assert_eq!(
        Color::new(100, 100, 100).to_ansi16(),
        Color::new(0, 255, 255)
    );
}

#[test]
fn text_style_builder() {
    let s = TextStyle::new();
    assert!(s.fg.is_none() && s.bg.is_none());
    assert!(!s.bold && !s.italic && !s.underline);
    let s = TextStyle::new()
        .fg(Color::new(1, 1, 1))
        .bg(Color::new(2, 2, 2))
        .bold()
        .italic()
        .underline();
    assert_eq!(s.fg, Some(Color::new(1, 1, 1)));
    assert_eq!(s.bg, Some(Color::new(2, 2, 2)));
    assert!(s.bold && s.italic && s.underline);
}

#[test]
fn progress_indicator_updates_and_clamps() {
    let mut p = ProgressIndicator::new(4);
    assert_eq!(p.progress, 0);
    assert_eq!(p.bar(4), "[    ]");
    p.update(2);
    assert_eq!(p.current, 2);
    assert_eq!(p.progress, 50);
    assert_eq!(p.bar(10), "[=====     ]");
    p.update(99);
    assert_eq!(p.current, 4);
    assert_eq!(p.progress, 100);
    assert_eq!(p.bar(3), "[===]");
}

#[test]
fn progress_indicator_zero_total_is_zero_percent() {
    let mut p = ProgressIndicator::new(0);
    p.update(5);
    assert_eq!(p.current, 0);
    assert_eq!(p.progress, 0);
}

#[test]
fn detect_color_support_follows_env() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let old_ct = std::env::var("COLORTERM").ok();
    let old_t = std::env::var("TERM").ok();

    std::env::set_var("COLORTERM", "truecolor");
    assert_eq!(detect_color_support(), ColorSupport::TrueColor);
    std::env::set_var("COLORTERM", "24bit");
    assert_eq!(detect_color_support(), ColorSupport::TrueColor);

    std::env::set_var("COLORTERM", "other");
    std::env::set_var("TERM", "xterm-256color");
    assert_eq!(detect_color_support(), ColorSupport::Color256);
    std::env::set_var("TERM", "xterm-color");
    assert_eq!(detect_color_support(), ColorSupport::Color16);
    std::env::set_var("TERM", "dumb");
    assert_eq!(detect_color_support(), ColorSupport::Color256);
    std::env::remove_var("TERM");
    assert_eq!(detect_color_support(), ColorSupport::Color256);

    match old_ct {
        Some(v) => std::env::set_var("COLORTERM", v),
        None => std::env::remove_var("COLORTERM"),
    }
    match old_t {
        Some(v) => std::env::set_var("TERM", v),
        None => std::env::remove_var("TERM"),
    }
}
