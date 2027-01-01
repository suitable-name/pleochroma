//! The shared fixed-width face and the worker surfaces that consume kit colors.

use super::{Breach, SLINT_COLOR, SLINT_FONT, assert_samples, breach, font_breaches, slint_views};

pub const KIT: &str = "crates/pleochroma-ui-kit/ui/theme.slint";

/// The kit is the one place a font literal is expected. Check the property
/// itself, including both branches, so a comment or another literal cannot
/// stand in for the fallback.
pub fn kit_font(path: &str, plain: &str) -> Option<Breach> {
    if path != KIT {
        return None;
    }
    let mut quoted = false;
    let compact: String = plain
        .chars()
        .filter(|&ch| {
            if ch == '"' {
                quoted = !quoted;
            }
            quoted || !ch.is_whitespace()
        })
        .collect();
    let mut bindings = compact.split("property<string>font-mono:").skip(1);
    let value = bindings
        .next()
        .and_then(|tail| tail.split_once(';'))
        .map(|(value, _)| value);
    let valid = matches!(
        value,
        Some(
            "\"monospace\""
                | "Platform.os==OperatingSystemType.windows?\"Consolas\":\"monospace\""
                | "Platform.os==OperatingSystemType.windows?\"Consolas\":(Platform.os==OperatingSystemType.macos?\"Menlo\":\"monospace\")"
        )
    );
    if valid && bindings.next().is_none() {
        return None;
    }
    let (index, line) = plain
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains("font-mono"))
        .unwrap_or((0, "missing font-mono"));
    Some(breach(path, index + 1, SLINT_FONT, line))
}

/// A warning, a status or a QR overlay has a shared fill and outline.
/// Look through line breaks between the method name and the argument.
pub fn surface_breaches(path: &str, text: &str) -> Vec<Breach> {
    if !matches!(
        path,
        "ui/frame.slint" | "ui/wizard.slint" | "ui/pair_dialog.slint"
    ) {
        return vec![];
    }
    let code = slint_views(text).code;
    code.match_indices("with-alpha")
        .filter_map(|(at, name)| {
            if !code[at + name.len()..].trim_start().starts_with('(') {
                return None;
            }
            let line = code[..at].bytes().filter(|&b| b == b'\n').count();
            Some(breach(
                path,
                line + 1,
                SLINT_COLOR,
                text.lines().nth(line).unwrap_or(name),
            ))
        })
        .collect()
}

#[test]
fn the_kit_fixed_width_font_is_portable() {
    assert_samples(
        "kit font",
        font_breaches,
        &[
            (KIT, "out property <string> font-mono: \"Consolas\";"),
            (
                KIT,
                "property<string> font-mono: \"Consolas\"; // \"monospace\"",
            ),
            (
                KIT,
                "property<string> font-mono: Platform.os == OperatingSystemType.windows ? \"monospace\" : \"Consolas\";",
            ),
            (
                KIT,
                "property<string> font-mono: Platform.os == OperatingSystemType.windows ? \"Consolas\" : \"Arial\";",
            ),
            (
                KIT,
                "property<string> font-mono: Platform.os == OperatingSystemType.windows ? \"Consolas\" : (Platform.os == OperatingSystemType.macos ? \"Menlo\" : \"Consolas\");",
            ),
            (KIT, "// property<string> font-mono: \"monospace\";"),
        ],
        &[
            (KIT, "out property <string> font-mono: \"monospace\";"),
            (
                KIT,
                "property <string> font-mono: Platform.os == OperatingSystemType.windows ? \"Consolas\" :\n\"monospace\";",
            ),
            (
                KIT,
                "property <string> font-mono: Platform.os == OperatingSystemType.windows ? \"Consolas\" : (Platform.os == OperatingSystemType.macos ? \"Menlo\" : \"monospace\");",
            ),
        ],
    );
}

#[test]
fn dialog_shell_and_wizard_use_the_shared_surfaces() {
    for path in ["ui/frame.slint", "ui/wizard.slint", "ui/pair_dialog.slint"] {
        assert_samples(
            "shared surface",
            surface_breaches,
            &[
                (path, "background: Theme.swatch-white.with-alpha(0.93);"),
                (path, "background: Theme.accent-cyan.with-alpha\n(0.14);"),
                (path, "border-color: root.c.with-alpha(0.45);"),
            ],
            &[
                (path, "background: Theme.qr-veil; // with-alpha(0.93)"),
                (path, "background: Theme.danger-surface;"),
                (path, "text: \"with-alpha(0.1)\";"),
            ],
        );
    }
}
