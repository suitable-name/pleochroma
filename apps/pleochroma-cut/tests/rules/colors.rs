//! Color literals come from tokens unless they depict fixed values as data.

use pleochroma_cut_test_support::app_source::sources;
use pleochroma_rules::{Breach, SourceText, slint_color_literals};

use super::KIT_UI;

const PALETTE: &str = "../../crates/pleochroma-ui-kit/ui/shared/palette.slint";

const DATA_COLORS: &[(&str, &[&str], &str)] = &[
    (
        "ui/components/material_editor/color_presets.slint",
        &[
            "#1e40af", "#1d4ed8", "#be123c", "#e11d48", "#047857", "#059669", "#6b21a8",
            "#7c3aed", "#b45309", "#d97706", "#be185d", "#db2777", "#0891b2", "#06b6d4",
            "#f59e0b",
        ],
        "The preset swatches show the actual colors selected by each recipe.",
    ),
    (
        "ui/components/material_editor/color_picker.slint",
        &[
            "Colors.hsv", "#ffffff", "#ffffff00", "#00000000", "#000000", "#ff0000", "#ffff00",
            "#00ff00", "#00ffff", "#0000ff", "#ff00ff",
        ],
        "The color picker displays the actual values and transparent ends of its input ramps.",
    ),
    (
        "ui/components/material_reference/spectrum_card.slint",
        &[
            "#2a0040", "#5a00a8", "#2d2dff", "#00c8ff", "#00e060", "#a8f000", "#ffd000",
            "#ff4000", "#c00000", "#300000",
        ],
        "the visible spectrum from 380 to 780 nm: a picture of light, not a color of the interface",
    ),
    (
        "../../crates/pleochroma-ui-kit/ui/shared/rig_thumb.slint",
        &[
            "#f4f6fb", "#1a1c22", "#ffffff", "#fff6d8", "#e9f0ff", "#dcebff", "#fff7d6",
            "#ffd59a", "#ffc983", "#0f1116", "#fffbe8", "#2f6bff", "#e9d5ff", "#f3e8ff",
            "#e3e7ef", "#eef1f8", "#f3f6fb", "#e4d3a6", "#c3cfe8", "#b6d0f5", "#8fb4ec",
            "#1a1d24", "#3a2614", "#3a220e", "#121318", "#e2342f", "#a78bfa", "#c4b5fd",
            "#bfc6d3", "#e2e6ef", "#dfe5f0", "#a8946b", "#8fa0c0", "#7aa3e0", "#14161c",
            "#1c140c", "#1c120a", "#0b0c10", "#6d28d9", "#7c3aed", "#6b7280", "#c9cfdc",
            "#aab3c5", "#4a4436", "#3a4250", "#4a6a9a", "#3a5a8a", "#110c08", "#110b06",
            "#08090c", "#27b24a", "#2e1065", "#3b0f7a", "#0b0e15",
        ],
        "Each thumbnail illustrates its lighting rig with fixed image colors.",
    ),
];

fn judge(sources: &[SourceText], data: &[(&str, &[&str], &str)]) -> (Vec<Breach>, Vec<String>) {
    let breaches: Vec<_> = sources.iter().flat_map(slint_color_literals).collect();
    let mut problems = Vec::new();
    for &(path, kept, reason) in data {
        if !sources.iter().any(|source| source.path() == path) {
            problems.push(format!("{path}: no such file"));
            continue;
        }
        if reason.trim().is_empty() {
            problems.push(format!("{path}: no reason"));
        }
        for literal in kept {
            if !breaches.iter().any(|hit| hit.path == path && hit.text == *literal) {
                problems.push(format!("{path} no longer holds {literal}: take it off DATA_COLORS"));
            }
        }
    }
    let open = breaches.into_iter().filter(|hit| {
        !data.iter().any(|&(path, terms, _)| hit.path == path && terms.contains(&hit.text.as_str()))
    }).collect();
    (open, problems)
}

fn slint_sources() -> Vec<SourceText> {
    let mut files = sources("ui", "slint");
    files.extend(sources(KIT_UI, "slint").into_iter().filter(|file| file.path() != PALETTE));
    files
}

#[test]
fn every_color_of_the_ui_comes_from_a_token() {
    let sample = SourceText::new("a.slint", "background: #fff; color: red;")
        .unwrap_or_else(|| panic!("read sample"));
    let samples = [sample];
    let (open, problems) = judge(&samples, &[("a.slint", &["#fff"], "swatch")]);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(open.iter().map(|hit| hit.text.as_str()).collect::<Vec<_>>(), ["red"]);
    for (entry, expected) in [
        (("a.slint", &["#fff", "#000"][..], "swatch"), "a.slint no longer holds #000: take it off DATA_COLORS"),
        (("a.slint", &["#fff"][..], ""), "a.slint: no reason"),
        (("gone.slint", &["#fff"][..], "swatch"), "gone.slint: no such file"),
    ] {
        assert_eq!(judge(&samples, &[entry]).1, [expected]);
    }

    let forms = SourceText::new(
        "b.slint",
        "dot: Colors.gray;\ndot: Colors.whitesmoke;\nbackground: red;\n\
         c: Colors.orange;\nc: oklch(0.7, 0.1, 40);",
    )
    .unwrap_or_else(|| panic!("read sample"));
    let (open, problems) = judge(&[forms], &[]);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(
        open.iter().map(|hit| (hit.line, hit.text.as_str())).collect::<Vec<_>>(),
        [
            (1, "Colors.gray"),
            (2, "Colors.whitesmoke"),
            (3, "red"),
            (4, "Colors.orange"),
            (5, "oklch("),
        ]
    );

    let files = slint_sources();
    assert!(files.len() > 150, "only {} Slint files were read", files.len());
    for path in [
        "ui/components/color_pattern/parts.slint",
        "ui/models/physics_color.slint",
        "ui/models/rough_plan.slint",
    ] {
        assert!(files.iter().any(|source| source.path() == path), "{path} is not read");
    }
    let (open, problems) = judge(&files, DATA_COLORS);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    let lines: Vec<_> =
        open.iter().map(|hit| format!("{}:{}: {}", hit.path, hit.line, hit.text)).collect();
    assert_eq!(
        lines,
        [] as [String; 0],
        "use a Theme token instead of a color literal:\n{}",
        lines.join("\n")
    );
}

#[test]
fn the_material_reference_and_the_compare_pane_are_scanned() {
    const STRIP: &str = "ui/components/material_reference/spectrum_card.slint";
    const STRIP_COLORS: &[&str] = &[
        "#2a0040", "#5a00a8", "#2d2dff", "#00c8ff", "#00e060", "#a8f000", "#ffd000", "#ff4000",
        "#c00000", "#300000",
    ];
    const REASON: &str =
        "the visible spectrum from 380 to 780 nm: a picture of light, not a color of the interface";
    let entry = DATA_COLORS.iter().find(|(path, ..)| *path == STRIP);
    assert_eq!(entry.map(|&(_, kept, reason)| (kept, reason)), Some((STRIP_COLORS, REASON)));

    let files = slint_sources();
    let text_of = |path: &str| {
        files
            .iter()
            .find(|source| source.path() == path)
            .unwrap_or_else(|| panic!("{path} is not read"))
            .code_and_strings()
    };
    let judged = |path: &str, text: &str| {
        let source = SourceText::new(path, text).unwrap_or_else(|| panic!("read {path}"));
        judge(&[source], DATA_COLORS)
    };
    for path in [
        "ui/components/material_reference/common.slint",
        "ui/components/material_reference/detail_page.slint",
        "ui/components/material_reference/info_cards.slint",
        "ui/components/material_reference/ref_table.slint",
        "ui/components/material_reference/ri_card.slint",
        STRIP,
        "ui/components/optimizer_compare_pane.slint",
    ] {
        let text = text_of(path);
        let probed = format!("{text}\ncomponent Probe inherits Text {{ color: #123456; }}\n");
        assert_eq!(judged(path, &probed).0.len(), judged(path, &text).0.len() + 1, "{path}");
    }

    let text = text_of(STRIP);
    let eleventh = text.replace("#300000 100%", "#300000 100%, #ffffff 100%");
    assert_ne!(eleventh, text);
    assert_eq!(judged(STRIP, &eleventh).0.len(), judged(STRIP, &text).0.len() + 1);
    let without = text.replace("#c00000 80%, ", "");
    assert_ne!(without, text);
    let gone = format!("{STRIP} no longer holds #c00000: take it off DATA_COLORS");
    assert!(judged(STRIP, &without).1.contains(&gone));
}
