use super::*;

#[derive(Clone, Debug, PartialEq)]
struct SampleExtensionTheme {
    tint: Hsla,
    radius: f32,
}

#[test]
fn dark_theme_inverts_grayscale_ramp_and_lifts_dark_chromatic_colors() {
    let light = RichTheme::light();
    let dark = RichTheme::dark();

    assert!(!light.is_dark());
    assert!(dark.is_dark());

    // Grayscale tones invert monotonically across dark theme lightness.
    let black = dark.resolve_text_color(RgbaColor::rgb(0x00, 0x00, 0x00));
    let dark_gray = dark.resolve_text_color(RgbaColor::rgb(0x33, 0x33, 0x33));
    let mid_gray = dark.resolve_text_color(RgbaColor::rgb(0x80, 0x80, 0x80));
    let light_gray = dark.resolve_text_color(RgbaColor::rgb(0xdd, 0xdd, 0xdd));
    let white = dark.resolve_text_color(RgbaColor::rgb(0xff, 0xff, 0xff));
    assert!(black.l > dark_gray.l);
    assert!(dark_gray.l > mid_gray.l);
    assert!(mid_gray.l > light_gray.l);
    assert!(light_gray.l > white.l);

    // Dark chromatic text lifts lightness in dark mode while preserving hue and literal light mode.
    let deep_green = RgbaColor::rgb(0x16, 0x65, 0x34);
    let light_green = light.resolve_text_color(deep_green);
    let dark_green = dark.resolve_text_color(deep_green);
    assert!((light_green.h - dark_green.h).abs() < 0.01);
    assert!(light_green.l < 0.35);
    assert!(dark_green.l >= 0.58);
}

#[test]
fn paper_and_ui_tokens_are_decoupled_and_gpui_theme_syncs_all_domains() {
    let mut base = GpuiBaseTheme::default();
    base.tokens.typography.sans = SharedString::from("Inter");
    base.tokens.typography.mono = SharedString::from("JetBrains Mono");
    base.tokens.typography.xs.size = px(11.0);
    base.tokens.typography.sm.size = px(13.0);
    base.tokens.spacing.xs = px(5.0);
    base.tokens.spacing.sm = px(9.0);
    base.tokens.spacing.md = px(14.0);
    base.tokens.radius.sm = px(2.0);
    base.tokens.radius.md = px(7.0);
    base.tokens.radius.lg = px(11.0);
    base.tokens.radius.full = px(512.0);
    base.tokens.colors.destructive = rgba_to_hsla(RgbaColor::rgb(0xde, 0x22, 0x33));
    base.tokens.colors.ring = rgba_to_hsla(RgbaColor::rgb(0x11, 0x66, 0xee));

    let mut theme = RichTheme::from_gpui_theme(&base);
    assert_eq!(theme.ui.font_family.as_ref(), "Inter");
    assert_eq!(theme.ui.mono_font_family.as_ref(), "JetBrains Mono");
    assert_eq!(theme.ui.text_xs, 11.0);
    assert_eq!(theme.ui.text_sm, 13.0);
    assert_eq!(theme.ui.spacing_xs, 5.0);
    assert_eq!(theme.ui.spacing_sm, 9.0);
    assert_eq!(theme.ui.spacing_md, 14.0);
    assert_eq!(theme.paper.radius, 2.0);
    assert_eq!(theme.ui.card_radius, 7.0);
    assert_eq!(theme.ui.popover_radius, 11.0);
    assert_eq!(theme.ui.pill_radius, 512.0);
    assert_eq!(theme.ui.danger_foreground, base.tokens.colors.destructive);
    assert_eq!(theme.ui.focus_ring, base.tokens.colors.ring);
    assert_eq!(
        theme.canvas.search_match_background,
        base.tokens.colors.ring.alpha(0.25)
    );
    assert_eq!(
        theme.canvas.search_active_match_background,
        base.tokens.colors.ring.alpha(0.55)
    );
    assert_eq!(
        theme.blocks.smart_chips.person.border,
        base.tokens.colors.ring
    );
    assert!(theme.paper.shadow.is_empty());
    assert!(theme.ui.popover_shadow.is_empty());

    let original_popover_border = theme.ui.popover_border;
    theme.paper.border = gpui_kit::transparent_black();
    assert_eq!(theme.ui.popover_border, original_popover_border);
}

#[test]
fn typed_extension_themes_roundtrip_and_compare_by_value() {
    let sample = SampleExtensionTheme {
        tint: rgba_to_hsla(RgbaColor::rgb(0x22, 0x88, 0x44)),
        radius: 6.0,
    };
    let first = RichTheme::light().with_extension_theme(sample.clone());
    let second = RichTheme::light().with_extension_theme(sample.clone());
    let different = RichTheme::light().with_extension_theme(SampleExtensionTheme {
        tint: sample.tint,
        radius: 10.0,
    });

    assert_eq!(
        first.extension_theme::<SampleExtensionTheme>(),
        Some(&sample)
    );
    assert_eq!(first, second);
    assert_ne!(first, different);

    let mut cleared = first;
    assert!(cleared.remove_extension_theme::<SampleExtensionTheme>());
    assert_eq!(cleared.extension_theme::<SampleExtensionTheme>(), None);
    assert_eq!(cleared, RichTheme::light());
}
