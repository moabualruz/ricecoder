//! Tests for features driven by environment variables.
//!
//! Every test holds the `env` serial lock and restores the variables it touched.

use ricecoder_cli::{
    AccessibilityFeatures, AccessibilitySettings, BrandingManager, KeyboardShortcuts,
};
use serial_test::serial;

struct EnvGuard(Vec<(&'static str, Option<String>)>);

impl EnvGuard {
    fn set(vars: &[(&'static str, Option<&str>)]) -> Self {
        let saved = vars
            .iter()
            .map(|(k, _)| (*k, std::env::var(k).ok()))
            .collect();
        for (k, v) in vars {
            match v {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
        EnvGuard(saved)
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (k, v) in &self.0 {
            match v {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
    }
}

#[test]
#[serial(env)]
fn accessibility_flags_accept_true_and_one_only() {
    for (value, expected) in [
        ("true", true),
        ("TRUE", true),
        ("1", true),
        ("0", false),
        ("false", false),
        ("yes", false),
    ] {
        let _g = EnvGuard::set(&[
            ("RICECODER_SCREEN_READER", Some(value)),
            ("RICECODER_HIGH_CONTRAST", Some(value)),
            ("RICECODER_REDUCED_MOTION", Some(value)),
        ]);
        assert_eq!(
            AccessibilityFeatures::screen_reader_enabled(),
            expected,
            "{value}"
        );
        assert_eq!(
            AccessibilityFeatures::high_contrast_enabled(),
            expected,
            "{value}"
        );
        assert_eq!(
            AccessibilityFeatures::reduced_motion_enabled(),
            expected,
            "{value}"
        );
    }
}

#[test]
#[serial(env)]
fn accessibility_flags_default_to_off_when_unset() {
    let _g = EnvGuard::set(&[
        ("RICECODER_SCREEN_READER", None),
        ("RICECODER_HIGH_CONTRAST", None),
        ("RICECODER_REDUCED_MOTION", None),
    ]);
    let s = AccessibilitySettings::from_env();
    assert!(!s.screen_reader && !s.high_contrast && !s.reduced_motion);
    AccessibilityFeatures::print_settings();
}

#[test]
#[serial(env)]
fn settings_reflect_individual_variables() {
    let _g = EnvGuard::set(&[
        ("RICECODER_SCREEN_READER", Some("1")),
        ("RICECODER_HIGH_CONTRAST", None),
        ("RICECODER_REDUCED_MOTION", Some("true")),
    ]);
    let s = AccessibilityFeatures::get_settings();
    assert!(s.screen_reader);
    assert!(!s.high_contrast);
    assert!(s.reduced_motion);
    AccessibilityFeatures::print_settings();
}

#[test]
fn default_settings_are_all_off() {
    let s = AccessibilitySettings::default();
    assert!(!s.screen_reader && !s.high_contrast && !s.reduced_motion);
}

#[test]
fn shortcuts_are_grouped_by_category() {
    let all = KeyboardShortcuts::all();
    assert!(all.len() >= 20);
    let nav = KeyboardShortcuts::by_category("Navigation");
    assert!(nav.contains(&("Tab", "Move to next field")));
    assert!(nav
        .iter()
        .all(|(k, _)| all.iter().any(|(c, k2, _)| *c == "Navigation" && k2 == k)));
    assert!(KeyboardShortcuts::by_category("Chat").contains(&("Enter", "Send message")));
    assert!(KeyboardShortcuts::by_category("Nope").is_empty());
}

#[test]
fn printing_helpers_do_not_panic() {
    KeyboardShortcuts::print_all();
    KeyboardShortcuts::print_category("Editing");
    KeyboardShortcuts::print_category("Unknown");
    AccessibilityFeatures::print_guide();
}

#[test]
#[serial(env)]
fn unicode_support_follows_lang() {
    let _g = EnvGuard::set(&[("LANG", Some("en_US.UTF-8"))]);
    assert!(BrandingManager::supports_unicode());
    drop(_g);
    let _g = EnvGuard::set(&[("LANG", Some("C"))]);
    assert!(!BrandingManager::supports_unicode());
    drop(_g);
    let _g = EnvGuard::set(&[("LANG", Some("en_US.utf8"))]);
    assert!(BrandingManager::supports_unicode());
    drop(_g);
    let _g = EnvGuard::set(&[("LANG", None), ("LC_ALL", Some("C"))]);
    assert!(!BrandingManager::supports_unicode());
    drop(_g);
    let _g = EnvGuard::set(&[("LANG", None), ("LC_ALL", None)]);
    assert!(BrandingManager::supports_unicode());
}

#[test]
#[serial(env)]
fn image_support_follows_term() {
    for (term, expected) in [("xterm-kitty", true), ("iterm2", true), ("xterm", false)] {
        let _g = EnvGuard::set(&[("TERM", Some(term))]);
        assert_eq!(BrandingManager::supports_images(), expected, "{term}");
    }
    let _g = EnvGuard::set(&[("TERM", None)]);
    assert!(!BrandingManager::supports_images());
}

#[test]
#[serial(env)]
fn capabilities_combine_detectors() {
    let _g = EnvGuard::set(&[("LANG", Some("en_US.UTF-8")), ("TERM", Some("xterm-kitty"))]);
    let caps = BrandingManager::detect_terminal_capabilities();
    assert!(caps.supports_unicode && caps.supports_images);
    assert_eq!(caps.width, BrandingManager::get_terminal_width());
    assert_eq!(caps.height, BrandingManager::get_terminal_height());
    assert!(caps.width > 0 && caps.height > 0);
}

#[test]
fn logo_is_loaded_with_fallback_and_banners_render() {
    let default = BrandingManager::default_ascii_logo();
    assert!(default.contains("RiceCoder"));
    let logo = BrandingManager::load_ascii_logo().unwrap();
    assert!(!logo.trim().is_empty());
    BrandingManager::display_startup_banner().unwrap();
    BrandingManager::display_version_banner("1.2.3").unwrap();
}
