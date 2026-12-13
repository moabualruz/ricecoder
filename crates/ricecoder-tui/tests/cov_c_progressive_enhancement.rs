use ricecoder_tui::progressive_enhancement::{
    FeatureLevel, FeatureToggles, ProgressiveEnhancement, RenderingStrategy,
};
use ricecoder_tui::terminal_state::{
    CapabilityOverrides, ColorSupport, TerminalCapabilities, TerminalType,
};

fn caps(term: TerminalType, color: ColorSupport) -> TerminalCapabilities {
    TerminalCapabilities {
        terminal_type: term,
        color_support: color,
        mouse_support: true,
        sixel_support: false,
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

#[test]
fn feature_level_ordering() {
    assert!(FeatureLevel::Minimal < FeatureLevel::Basic);
    assert!(FeatureLevel::Basic < FeatureLevel::Enhanced);
    assert!(FeatureLevel::Enhanced < FeatureLevel::Full);
}

#[test]
fn default_toggles() {
    let t = FeatureToggles::default();
    assert!(t.mouse_support && t.graphics_support && t.animations);
    assert!(t.unicode_support && t.keyboard_shortcuts);
    assert!(!t.screen_reader && !t.high_contrast);
}

#[test]
fn ssh_caps_level_basic_and_toggles_reduced() {
    let mut c = caps(TerminalType::Kitty, ColorSupport::TrueColor);
    c.is_ssh = true;
    c.sixel_support = true;
    let pe = ProgressiveEnhancement::new(c);
    assert_eq!(pe.feature_level(), FeatureLevel::Basic);
    let t = pe.feature_toggles();
    assert!(!t.graphics_support && !t.animations && !t.lazy_loading);
    assert!(pe.should_use_reduced_mode());
    assert!(pe.get_capability_description().ends_with("(SSH session)"));
}

#[test]
fn kitty_truecolor_is_full_with_graphics() {
    let mut c = caps(TerminalType::Kitty, ColorSupport::TrueColor);
    c.kitty_graphics_support = true;
    let pe = ProgressiveEnhancement::new(c);
    assert_eq!(pe.feature_level(), FeatureLevel::Full);
    assert_eq!(pe.rendering_strategy(), RenderingStrategy::GraphicsProtocol);
    assert!(pe.is_feature_enabled("graphics_support"));
    assert!(pe.is_feature_enabled("animations"));
    assert!(pe.is_feature_enabled("optimistic_updates"));
    assert!(!pe.should_use_reduced_mode());
}

#[test]
fn wezterm_without_truecolor_is_enhanced() {
    let pe = ProgressiveEnhancement::new(caps(TerminalType::WezTerm, ColorSupport::Ansi256));
    assert_eq!(pe.feature_level(), FeatureLevel::Enhanced);
    assert_eq!(pe.rendering_strategy(), RenderingStrategy::AnsiEnhanced);
    assert!(!pe.is_feature_enabled("graphics_support"));
}

#[test]
fn enhanced_strategy_by_color_when_no_graphics() {
    for (color, expected) in [
        (ColorSupport::None, RenderingStrategy::TextOnly),
        (ColorSupport::Ansi16, RenderingStrategy::AnsiBasic),
        (ColorSupport::Ansi256, RenderingStrategy::AnsiEnhanced),
        (ColorSupport::TrueColor, RenderingStrategy::TrueColor),
    ] {
        let mut pe = ProgressiveEnhancement::new(caps(TerminalType::Unknown, color));
        pe.force_feature_level(FeatureLevel::Enhanced);
        assert_eq!(pe.rendering_strategy(), expected);
    }
}

#[test]
fn basic_strategy_by_color() {
    for (color, expected) in [
        (ColorSupport::None, RenderingStrategy::TextOnly),
        (ColorSupport::Ansi16, RenderingStrategy::AnsiBasic),
        (ColorSupport::Ansi256, RenderingStrategy::AnsiEnhanced),
        (ColorSupport::TrueColor, RenderingStrategy::TrueColor),
    ] {
        let mut pe = ProgressiveEnhancement::new(caps(TerminalType::Unknown, color));
        pe.force_feature_level(FeatureLevel::Basic);
        assert_eq!(pe.rendering_strategy(), expected);
    }
}

#[test]
fn iterm_and_windows_terminal_levels() {
    for term in [TerminalType::ITerm2, TerminalType::WindowsTerminal] {
        let pe = ProgressiveEnhancement::new(caps(term.clone(), ColorSupport::TrueColor));
        assert_eq!(pe.feature_level(), FeatureLevel::Enhanced);
        let pe = ProgressiveEnhancement::new(caps(term.clone(), ColorSupport::Ansi256));
        assert_eq!(pe.feature_level(), FeatureLevel::Enhanced);
        let pe = ProgressiveEnhancement::new(caps(term, ColorSupport::Ansi16));
        assert_eq!(pe.feature_level(), FeatureLevel::Basic);
    }
}

#[test]
fn xterm_family_levels() {
    for term in [
        TerminalType::Xterm,
        TerminalType::Alacritty,
        TerminalType::Foot,
    ] {
        let pe = ProgressiveEnhancement::new(caps(term.clone(), ColorSupport::Ansi16));
        assert_eq!(pe.feature_level(), FeatureLevel::Basic);
        let pe = ProgressiveEnhancement::new(caps(term, ColorSupport::None));
        assert_eq!(pe.feature_level(), FeatureLevel::Minimal);
    }
}

#[test]
fn unknown_terminal_levels() {
    let pe = ProgressiveEnhancement::new(caps(TerminalType::Konsole, ColorSupport::Ansi16));
    assert_eq!(pe.feature_level(), FeatureLevel::Basic);
    let pe = ProgressiveEnhancement::new(caps(TerminalType::Konsole, ColorSupport::None));
    assert_eq!(pe.feature_level(), FeatureLevel::Minimal);
    assert_eq!(pe.rendering_strategy(), RenderingStrategy::TextOnly);
}

#[test]
fn minimal_toggles_disable_most_features() {
    let mut c = caps(TerminalType::Unknown, ColorSupport::None);
    c.unicode_support = false;
    let pe = ProgressiveEnhancement::new(c);
    let t = pe.feature_toggles();
    assert!(!t.mouse_support && !t.graphics_support && !t.animations);
    assert!(!t.unicode_support);
    assert!(!t.virtual_scrolling && !t.lazy_loading && !t.optimistic_updates);
    assert!(t.keyboard_shortcuts);
    assert!(pe.should_use_reduced_mode());
}

#[test]
fn basic_toggles_follow_mouse_capability() {
    let mut c = caps(TerminalType::Xterm, ColorSupport::Ansi256);
    c.mouse_support = false;
    let pe = ProgressiveEnhancement::new(c);
    let t = pe.feature_toggles();
    assert!(!t.mouse_support && !t.graphics_support && !t.animations);
    assert!(t.virtual_scrolling && t.lazy_loading && !t.optimistic_updates);
}

#[test]
fn enhanced_graphics_requires_sixel() {
    let mut c = caps(TerminalType::ITerm2, ColorSupport::TrueColor);
    c.iterm2_inline_images_support = true;
    let pe = ProgressiveEnhancement::new(c.clone());
    assert!(!pe.is_feature_enabled("graphics_support"));
    assert_eq!(pe.rendering_strategy(), RenderingStrategy::GraphicsProtocol);
    c.sixel_support = true;
    let pe = ProgressiveEnhancement::new(c);
    assert!(pe.is_feature_enabled("graphics_support"));
}

#[test]
fn is_feature_enabled_covers_all_names_and_unknown() {
    let pe = ProgressiveEnhancement::new(caps(TerminalType::Kitty, ColorSupport::TrueColor));
    for name in [
        "mouse_support",
        "unicode_support",
        "keyboard_shortcuts",
        "virtual_scrolling",
        "lazy_loading",
    ] {
        assert!(pe.is_feature_enabled(name), "{name}");
    }
    for name in ["screen_reader", "high_contrast", "nonsense", ""] {
        assert!(!pe.is_feature_enabled(name), "{name}");
    }
}

#[test]
fn fallback_strategy_tables() {
    let pe = ProgressiveEnhancement::new(caps(TerminalType::Kitty, ColorSupport::TrueColor));
    let images = pe.get_fallback_strategies("images").unwrap();
    assert_eq!(images.len(), 5);
    assert_eq!(images[0], RenderingStrategy::GraphicsProtocol);
    assert_eq!(pe.get_fallback_strategies("ui_elements").unwrap().len(), 4);
    assert_eq!(pe.get_fallback_strategies("text").unwrap().len(), 4);
    assert!(pe.get_fallback_strategies("audio").is_none());
}

#[test]
fn supports_rendering_strategy_matrix() {
    let none = ProgressiveEnhancement::new(caps(TerminalType::Unknown, ColorSupport::None));
    assert!(none.supports_rendering_strategy(RenderingStrategy::TextOnly));
    assert!(!none.supports_rendering_strategy(RenderingStrategy::AnsiBasic));
    assert!(!none.supports_rendering_strategy(RenderingStrategy::AnsiEnhanced));
    assert!(!none.supports_rendering_strategy(RenderingStrategy::TrueColor));
    assert!(!none.supports_rendering_strategy(RenderingStrategy::GraphicsProtocol));

    let c16 = ProgressiveEnhancement::new(caps(TerminalType::Unknown, ColorSupport::Ansi16));
    assert!(c16.supports_rendering_strategy(RenderingStrategy::AnsiBasic));
    assert!(!c16.supports_rendering_strategy(RenderingStrategy::AnsiEnhanced));

    let c256 = ProgressiveEnhancement::new(caps(TerminalType::Unknown, ColorSupport::Ansi256));
    assert!(c256.supports_rendering_strategy(RenderingStrategy::AnsiEnhanced));
    assert!(!c256.supports_rendering_strategy(RenderingStrategy::TrueColor));

    let tc = ProgressiveEnhancement::new(caps(TerminalType::Unknown, ColorSupport::TrueColor));
    assert!(tc.supports_rendering_strategy(RenderingStrategy::TrueColor));
}

#[test]
fn graphics_protocol_support_from_each_flag() {
    type Setter = fn(&mut TerminalCapabilities);
    let setters: [Setter; 7] = [
        |c| c.sixel_support = true,
        |c| c.kitty_graphics_support = true,
        |c| c.iterm2_inline_images_support = true,
        |c| c.wezterm_multiplexer_support = true,
        |c| c.unicode_placeholder_support = true,
        |c| c.block_graphics_support = true,
        |c| c.ansi_art_support = true,
    ];
    for set in setters {
        let mut c = caps(TerminalType::Unknown, ColorSupport::None);
        set(&mut c);
        let pe = ProgressiveEnhancement::new(c);
        assert!(pe.supports_rendering_strategy(RenderingStrategy::GraphicsProtocol));
    }
}

#[test]
fn max_strategy_picks_first_supported() {
    let mut c = caps(TerminalType::Kitty, ColorSupport::TrueColor);
    c.kitty_graphics_support = true;
    let pe = ProgressiveEnhancement::new(c);
    assert_eq!(
        pe.get_max_rendering_strategy("images"),
        RenderingStrategy::GraphicsProtocol
    );
    assert_eq!(
        pe.get_max_rendering_strategy("text"),
        RenderingStrategy::TrueColor
    );

    let pe = ProgressiveEnhancement::new(caps(TerminalType::Xterm, ColorSupport::Ansi256));
    assert_eq!(
        pe.get_max_rendering_strategy("images"),
        RenderingStrategy::AnsiEnhanced
    );
    assert_eq!(
        pe.get_max_rendering_strategy("unknown_feature"),
        RenderingStrategy::TextOnly
    );
}

#[test]
fn fallback_chain_walks_down_supported_strategies() {
    let pe = ProgressiveEnhancement::new(caps(TerminalType::Xterm, ColorSupport::Ansi16));
    assert_eq!(
        pe.get_fallback_strategy("ui_elements", RenderingStrategy::TrueColor),
        Some(RenderingStrategy::AnsiBasic)
    );
    assert_eq!(
        pe.get_fallback_strategy("ui_elements", RenderingStrategy::AnsiBasic),
        Some(RenderingStrategy::TextOnly)
    );
    assert_eq!(
        pe.get_fallback_strategy("ui_elements", RenderingStrategy::TextOnly),
        None
    );
    assert_eq!(
        pe.get_fallback_strategy("ui_elements", RenderingStrategy::GraphicsProtocol),
        None
    );
    assert_eq!(
        pe.get_fallback_strategy("missing", RenderingStrategy::TrueColor),
        None
    );
}

#[test]
fn supported_strategies_are_filtered_in_order() {
    let pe = ProgressiveEnhancement::new(caps(TerminalType::Xterm, ColorSupport::Ansi256));
    assert_eq!(
        pe.get_supported_strategies("images"),
        vec![
            RenderingStrategy::AnsiEnhanced,
            RenderingStrategy::AnsiBasic,
            RenderingStrategy::TextOnly
        ]
    );
    assert_eq!(
        pe.get_supported_strategies("nope"),
        vec![RenderingStrategy::TextOnly]
    );
}

#[test]
fn capability_description_mentions_tmux_and_level() {
    let mut c = caps(TerminalType::Alacritty, ColorSupport::Ansi256);
    c.is_tmux = true;
    let pe = ProgressiveEnhancement::new(c);
    let d = pe.get_capability_description();
    assert!(d.starts_with("Terminal: Alacritty, Colors: Ansi256, Feature Level: Basic"));
    assert!(d.contains("Rendering: AnsiEnhanced"));
    assert!(d.ends_with("(TMUX session)"));
    assert!(!d.contains("SSH"));
}

#[test]
fn force_level_recomputes_toggles_and_strategy() {
    let mut pe = ProgressiveEnhancement::new(caps(TerminalType::Xterm, ColorSupport::Ansi256));
    assert_eq!(pe.feature_level(), FeatureLevel::Basic);
    pe.force_feature_level(FeatureLevel::Full);
    assert_eq!(pe.feature_level(), FeatureLevel::Full);
    assert!(pe.is_feature_enabled("animations"));
    assert_eq!(pe.rendering_strategy(), RenderingStrategy::AnsiEnhanced);
    pe.force_feature_level(FeatureLevel::Minimal);
    assert!(!pe.is_feature_enabled("mouse_support"));
    assert_eq!(pe.rendering_strategy(), RenderingStrategy::TextOnly);
    assert_eq!(pe.capabilities().terminal_type, TerminalType::Xterm);
}

#[test]
fn forced_reduced_graphics_override_triggers_reduced_mode() {
    let mut c = caps(TerminalType::Kitty, ColorSupport::TrueColor);
    c.overrides_applied.force_reduced_graphics = Some(true);
    let pe = ProgressiveEnhancement::new(c);
    assert_eq!(pe.feature_level(), FeatureLevel::Full);
    assert!(pe.should_use_reduced_mode());
}
