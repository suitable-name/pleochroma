//! Guards the color rules of the Slint UI (`ui/`; see `ui/README.md`, "Colors and high
//! contrast"):
//!
//! - every color token in `theme.slint` has a normal and a high-contrast value, except the
//!   few data colors that are the same in both palettes;
//! - the tokens in `NORMAL_PINS` keep their normal value, so a change of the normal look is a
//!   decision and not an accident;
//! - the high-contrast pairs those tokens form (text on its fill, ink on an accent, a series
//!   color on its pill) meet their WCAG contrast ratios.
//!
//! The source rule for new literals lives with the whole-app rules.
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// Color tokens whose value is deliberately the same in both palettes: white on a dark
/// fill, and the data colors (a chart series, the Compare overlay's red and green).
const CONSTANT_TOKENS: &[&str] = &[
    "text-on-primary",
    "chart-extinction",
    "compare-removed",
    "compare-added",
    "aset-red",
    "aset-green",
    "aset-blue",
    "swatch-white",
    "swatch-black",
    "swatch-gray",
    "swatch-paper",
    "picture-mark", // a mark over a picture of any color; its shadow sets it off
    "qr-veil", // the same translucent white over a black and white code in both palettes
];

/// The normal-palette value of these tokens. A token that is not here may change freely.
const NORMAL_PINS: &[(&str, &str)] = &[
    ("surface-chip", "#131b2e"),
    ("surface-chip-off", "#334155"),
    ("tint-cyan", "#0284c733"),
    ("tint-amber", "#d9770633"),
    ("tint-red", "#b91c1c33"),
    ("tint-purple", "#a855f733"),
    ("tint-neutral", "#33415577"),
    ("surface-graph", "#0f1523"),
    ("surface-graph-popup", "#0f1523ee"),
    ("chart-bg", "#050811"),
    ("chart-border", "#1e293b"),
    ("chart-grid", "#1e293b44"),
    ("chart-grid-mid", "#1e293b66"),
    ("chart-guide", "#33415577"),
    ("chart-crosshair", "#94a3b877"),
    ("chart-extinction", "#ef4444"),
    ("notice-surface", "#7c2d1233"),
    ("notice-accent", "#ea580c"),
    ("notice-accent-hover", "#f97316"),
    ("notice-text", "#fdba74"),
    ("badge-amber-bg", "#78350f"),
    ("badge-emerald-bg", "#065f46"),
    ("badge-purple-bg", "#4c1d95"),
    ("badge-amber-text", "#fde68a"),
    ("badge-purple-text", "#e9d5ff"),
    ("badge-orange-bg", "#7c2d12"),
    ("badge-orange-text", "#fed7aa"),
    ("glass-bg", "#0b0e15d0"),
    ("glass-edge", "#ffffff14"),
    ("chip-edge", "#ffffff22"),
    ("swatch-empty", "#888888"),
    ("viewport-bg", "#080a0f"),
    ("hud-surface", "#0f172aee"),
    ("hint-surface", "#1e293bdd"),
    ("hint-text", "#cbd5e1"),
    ("scrim-light", "#00000055"),
    ("shadow-heavy", "#000000ee"),
    ("shadow-medium", "#000000aa"),
    ("toggle-knob", "#ffffff"),
    ("brand-mark-bg", "#1e3a8a"),
    ("compare-removed", "#ef4444"),
    ("compare-added", "#22c55e"),
    ("aset-red", "#ef4444"),
    ("aset-green", "#22c55e"),
    ("aset-blue", "#6f7dff"),
    ("aset-dark", "#56627a"),
    ("swatch-clear", "#e2e8f0"),
    ("swatch-clear-off", "#94a3b844"),
    ("swatch-keep", "#94a3b822"),
    ("swatch-gray", "#808080"),
    ("swatch-paper", "#f5f5f5"),
];

/// What a translucent surface is laid over when its contrast is measured.
#[derive(Clone, Copy)]
enum Under {
    Black,
    White,
    Token(&'static str),
}

/// One token of `theme.slint` with both of its values as `[red, green, blue, alpha]`, each
/// channel `0.0..=255.0`.
struct Token {
    high_contrast: [f64; 4],
    normal: [f64; 4],
}

/// The shared kit's folder, `crates/pleochroma-ui-kit/ui`: the theme, the palette and the kit
/// widgets live there, and the files at the same paths under this crate's `ui/` re-export them.
fn kit_ui_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/pleochroma-ui-kit/ui")
}

/// The shared kit's folder exists, so `read_ui` never falls back to this
/// crate's re-export file by accident of a missing sibling crate.
#[test]
fn the_shared_kit_folder_this_contract_reads_exists() {
    assert!(
        kit_ui_dir().is_dir(),
        "workspace prerequisite missing: {}",
        kit_ui_dir().display()
    );
}

/// The source of `ui/<relative>`: the kit's file when the kit holds that path, this crate's own
/// otherwise.
fn read_ui(relative: &str) -> String {
    let in_kit = kit_ui_dir().join(relative);
    let path = if in_kit.is_file() {
        in_kit
    } else {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("ui")
            .join(relative)
    };
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

/// `#rrggbb` or `#rrggbbaa` as channels; a missing alpha is opaque.
fn parse_hex(literal: &str) -> Option<[f64; 4]> {
    let digits = literal.strip_prefix('#')?;
    if !matches!(digits.len(), 6 | 8) {
        return None;
    }
    let mut channels = [255.0; 4];
    for (slot, index) in channels.iter_mut().zip(0..digits.len() / 2) {
        let pair = digits.get(index * 2..index * 2 + 2)?;
        *slot = f64::from(u8::from_str_radix(pair, 16).ok()?);
    }
    Some(channels)
}

/// The `name: value` pairs of the `out property <color>` lines of Slint `source`.
fn colour_properties(source: &str) -> Vec<(String, String)> {
    source
        .lines()
        .filter_map(|line| {
            let rest = line.trim().strip_prefix("out property <color> ")?;
            let (name, value) = rest
                .split_once(':')
                .unwrap_or_else(|| panic!("no value in `{line}`"));
            Some((
                name.trim().to_string(),
                value.trim().trim_end_matches(';').trim().to_string(),
            ))
        })
        .collect()
}

/// The base palette reference and any alpha replacement, rounded by Slint itself.
fn split_opacity(value: &str) -> (&str, Option<f64>) {
    let Some((base, suffix)) = value.split_once(".with-alpha(") else {
        return (value, None);
    };
    let alpha: f32 = suffix
        .strip_suffix(')')
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("invalid opacity in `{value}`"));
    assert!((0.0..=1.0).contains(&alpha), "{value}");
    (
        base,
        Some(f64::from(slint::Color::default().with_alpha(alpha).alpha())),
    )
}

/// Every color token of `theme.slint`, by name. `theme.slint` forwards each token from the
/// shared `PleoPalette` (`crates/pleochroma-ui-kit/ui/shared/palette.slint`), which holds the values: a forwarded token
/// is read from there. A token that is not a `root.high-contrast ? <hc> : <normal>` pair must be
/// one of [`CONSTANT_TOKENS`].
fn theme_tokens() -> BTreeMap<String, Token> {
    let palette_source = read_ui("shared/palette.slint");
    let palette: BTreeMap<String, String> =
        colour_properties(&palette_source).into_iter().collect();
    let mut tokens = BTreeMap::new();
    for (name, declared) in colour_properties(&read_ui("theme.slint")) {
        let name = name.as_str();
        let (base, opacity) = split_opacity(&declared);
        let value = base.strip_prefix("PleoPalette.").map_or(base, |forwarded| {
            palette
                .get(forwarded)
                .unwrap_or_else(|| panic!("token `{name}` forwards `{forwarded}`, not in palette"))
                .as_str()
        });
        let parse = |text: &str| {
            let mut channels = parse_hex(text.trim())
                .unwrap_or_else(|| panic!("`{text}` of token `{name}` is not a hex color"));
            if let Some(alpha) = opacity {
                channels[3] = alpha;
            }
            channels
        };
        let token = if value.starts_with("root.high-contrast ?") {
            let pair = value.trim_start_matches("root.high-contrast ?");
            let (high_contrast, normal) = pair
                .split_once(" : ")
                .unwrap_or_else(|| panic!("token `{name}` has no normal value"));
            Token {
                high_contrast: parse(high_contrast),
                normal: parse(normal),
            }
        } else {
            assert!(
                CONSTANT_TOKENS.contains(&name),
                "token `{name}` has no high-contrast value: write it as \
                 `root.high-contrast ? <hc> : <normal>`"
            );
            Token {
                high_contrast: parse(value),
                normal: parse(value),
            }
        };
        tokens.insert(name.to_string(), token);
    }
    tokens
}

/// `top` (with its alpha) laid over the opaque color `under`.
fn over(top: [f64; 4], under: [f64; 3]) -> [f64; 3] {
    let alpha = top[3] / 255.0;
    [0, 1, 2].map(|index| top[index].mul_add(alpha, under[index] * (1.0 - alpha)))
}

/// WCAG relative luminance of an opaque color.
fn luminance(colour: [f64; 3]) -> f64 {
    let linear = colour.map(|channel| {
        let level = channel / 255.0;
        if level <= 0.04 {
            level / 12.92
        } else {
            ((level + 0.055) / 1.055).powf(2.4)
        }
    });
    0.0722_f64.mul_add(linear[2], 0.7152_f64.mul_add(linear[1], 0.2126 * linear[0]))
}

/// WCAG contrast ratio of two opaque colors, `1.0..=21.0`.
fn contrast(first: [f64; 3], second: [f64; 3]) -> f64 {
    let (one, other) = (luminance(first), luminance(second));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

#[test]
fn every_colour_token_has_a_high_contrast_value() {
    let tokens = theme_tokens();
    assert!(
        tokens.len() >= 80,
        "only {} color tokens were read from theme.slint",
        tokens.len()
    );
    for name in CONSTANT_TOKENS {
        let token = tokens
            .get(*name)
            .unwrap_or_else(|| panic!("constant token `{name}` is gone from theme.slint"));
        assert_eq!(
            token.high_contrast, token.normal,
            "`{name}` is a data color and must be the same in both palettes"
        );
    }
}

#[test]
fn the_pinned_tokens_keep_their_normal_value() {
    let tokens = theme_tokens();
    for (name, literal) in NORMAL_PINS {
        let token = tokens
            .get(*name)
            .unwrap_or_else(|| panic!("token `{name}` is missing from theme.slint"));
        assert_eq!(
            Some(token.normal),
            parse_hex(literal),
            "the normal value of `{name}` moved away from {literal}"
        );
    }
}

#[test]
fn the_expired_qr_code_veil_keeps_the_white_swatch_at_93_percent() {
    let tokens = theme_tokens();
    let mut veil = tokens["swatch-white"].normal;
    veil[3] = f64::from(slint::Color::default().with_alpha(0.93).alpha());
    assert_eq!(tokens["qr-veil"].normal, veil);
    assert_eq!(tokens["qr-veil"].high_contrast, veil);
}

#[test]
fn high_contrast_pairs_meet_their_ratios() {
    use Under::{Black, Token as OnToken, White};
    // (text or border, surface it sits on, what a translucent surface is laid over, least ratio)
    let pairs = [
        ("notice-text", "notice-surface", Black, 7.0),
        ("text-on-accent", "notice-accent", Black, 7.0),
        ("text-on-accent", "notice-accent-hover", Black, 7.0),
        ("notice-accent", "notice-surface", Black, 3.0),
        ("badge-orange-text", "badge-orange-bg", Black, 7.0),
        ("badge-amber-text", "badge-amber-bg", Black, 7.0),
        ("badge-purple-text", "badge-purple-bg", Black, 7.0),
        ("accent-amber", "badge-amber-bg", Black, 4.5),
        ("accent-emerald", "badge-emerald-bg", Black, 4.5),
        ("accent-purple", "badge-purple-bg", Black, 4.5),
        ("chart-extinction", "surface-chip", Black, 4.5),
        ("chart-extinction", "chart-bg", Black, 4.5),
        ("chart-head-shadow", "chart-bg", Black, 4.5),
        // The six segments of the bar "Where the light goes" on the figures card.
        ("accent-emerald", "glass-bg", Black, 3.0),
        ("accent-cyan", "glass-bg", Black, 3.0),
        ("chart-head-shadow", "glass-bg", Black, 3.0),
        ("accent-amber", "glass-bg", Black, 3.0),
        ("aset-dark", "glass-bg", Black, 3.0),
        ("swatch-empty", "glass-bg", Black, 3.0),
        ("chart-open-sky", "chart-bg", Black, 4.5),
        ("chart-even-sky", "chart-bg", Black, 4.5),
        ("chart-fading-sky", "chart-bg", Black, 4.5),
        ("aset-blue", "surface-chip", Black, 4.5),
        // The Dark zone segment against the near-black cards (3.66:1 on `surface-chip`).
        ("aset-dark", "bg-card", Black, 3.0),
        ("aset-dark", "surface-chip", Black, 3.0),
        ("aset-dark", "surface-dialog", Black, 3.0),
        (
            "chart-extinction",
            "tint-red",
            OnToken("surface-sunken"),
            4.5,
        ),
        ("accent-cyan", "tint-cyan", OnToken("surface-sunken"), 7.0),
        ("accent-amber", "tint-amber", OnToken("surface-sunken"), 7.0),
        (
            "accent-purple",
            "tint-purple",
            OnToken("surface-sunken"),
            4.5,
        ),
        (
            "text-primary",
            "tint-neutral",
            OnToken("surface-sunken"),
            7.0,
        ),
        // The darkest part of a QR code gives the lowest contrast with the two dialogs' ink.
        ("text-on-accent", "qr-veil", Black, 7.0),
        ("bg-darkest", "qr-veil", Black, 7.0),
        ("hint-text", "hint-surface", White, 12.0),
        ("text-muted", "hud-surface", White, 7.0),
        ("toggle-knob", "border-dialog", Black, 7.0),
        ("toggle-knob", "accent-cyan", Black, 7.0),
        ("toggle-knob", "accent-emerald", Black, 7.0),
        ("toggle-knob", "accent-amber", Black, 7.0),
        ("text-muted", "surface-chip-off", Black, 7.0),
        ("text-secondary", "surface-chip", Black, 7.0),
        ("accent-cyan", "brand-mark-bg", Black, 4.5),
        ("chart-border", "chart-bg", Black, 3.0),
        ("chart-crosshair", "chart-bg", Black, 7.0),
        ("chart-guide", "chart-bg", Black, 2.5),
        ("chart-grid-mid", "chart-bg", Black, 2.5),
        ("chart-grid", "chart-bg", Black, 1.5),
        ("text-on-accent", "swatch-clear", Black, 7.0),
        (
            "text-secondary",
            "swatch-clear-off",
            OnToken("surface-dialog"),
            7.0,
        ),
        (
            "text-secondary",
            "swatch-keep",
            OnToken("surface-dialog"),
            7.0,
        ),
    ];
    check_ratios(&pairs);
}

fn check_ratios(pairs: &[(&str, &str, Under, f64)]) {
    use Under::{Black, Token as OnToken, White};
    let tokens = theme_tokens();
    let high_contrast = |name: &str| {
        tokens
            .get(name)
            .unwrap_or_else(|| panic!("token `{name}` is missing from theme.slint"))
            .high_contrast
    };
    let mut failures = Vec::new();
    for &(foreground, surface, under, least) in pairs {
        let base = match under {
            Black => [0.0; 3],
            White => [255.0; 3],
            OnToken(name) => {
                let colour = high_contrast(name);
                [colour[0], colour[1], colour[2]]
            }
        };
        let surface_colour = over(high_contrast(surface), base);
        let foreground_colour = over(high_contrast(foreground), surface_colour);
        let ratio = contrast(foreground_colour, surface_colour);
        if ratio < least {
            failures.push(format!(
                "{foreground} on {surface}: {ratio:.2}:1, wanted {least}:1"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "high-contrast pairs below their ratio:\n{}",
        failures.join("\n")
    );
}

#[test]
fn hex_parsing_reads_both_forms() {
    assert_eq!(parse_hex("#102030"), Some([16.0, 32.0, 48.0, 255.0]));
    assert_eq!(parse_hex("#10203040"), Some([16.0, 32.0, 48.0, 64.0]));
    assert_eq!(parse_hex("#102"), None);
    assert_eq!(parse_hex("102030"), None);
    assert_eq!(parse_hex("#10203g"), None);
}

#[test]
fn contrast_matches_the_wcag_extremes() {
    assert!((contrast([0.0; 3], [255.0; 3]) - 21.0).abs() < 1e-3);
    assert!((contrast([90.0; 3], [90.0; 3]) - 1.0).abs() < 1e-9);
}

#[test]
fn a_translucent_colour_is_blended_over_what_is_under_it() {
    assert_eq!(over([255.0, 0.0, 0.0, 255.0], [10.0; 3]), [255.0, 0.0, 0.0]);
    let half = over([200.0, 100.0, 0.0, 51.0], [0.0; 3]);
    assert!((half[0] - 40.0).abs() < 1e-9 && (half[1] - 20.0).abs() < 1e-9);
}
