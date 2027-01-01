//! Wording of strings, doc comments and documents.

use pleochroma_cut_test_support::app_source::sources;
use pleochroma_rules::{
    Allow, AllowFile, BRITISH_FORM, Breach, DOC_WORDING, FORBIDDEN_NAME, FORBIDDEN_WORDS, Rules,
    WORDING, check_source, uncovered,
};

use super::{KIT_UI, app, breaches_of, known::assert_known, spelling::open_spelling};

const GLOW_STEM: &str = concat!("fluor", "esc");
const LAMP: &str = concat!("uv ", "lamp");
const LAMP_LONG: &str = concat!("ultra", "violet lamp");
const GREEK_RAY: &str = concat!("be", "ta");

/// Where the glow-lamp text is shown: only a physical-color build.
const GATED: &str = "Gated by `PHYSICS_COLOR_UI` (the feature physical-color): the text is offered only in that build.";
/// The Greek-letter ray name of a biaxial stone.
const GREEK: &str =
    "The Greek-letter ray name of a biaxial stone (the middle ray), not a release label.";
/// The source-rule files name the terms covered by their entries.
const NAMES_TERMS: &str = "The rule tests name the terms their entries cover.";

const fn allow(path: &'static str, term: &'static str, reason: &'static str) -> AllowFile {
    AllowFile {
        path,
        rule: WORDING,
        term,
        reason,
    }
}

const fn doc_ray(path: &'static str) -> AllowFile {
    AllowFile { path, rule: DOC_WORDING, term: GREEK_RAY, reason: GREEK }
}

const ALLOWED: &[AllowFile] = &[
    doc_ray("src/gui/color_pattern/session.rs"),
    doc_ray("src/gui/optics/physics_state/readouts.rs"),
    doc_ray("src/gui/optics/physics_state/view_types.rs"),
    doc_ray("src/gui/optics/custom_materials/save.rs"),
    doc_ray("src/gui/editor/manipulate/crystal_axis_overlay.rs"),
    doc_ray("src/gui/editor/manipulate/live_crystal_axis.rs"),
    doc_ray("src/gui/render/crystal_axis_ui.rs"),
    doc_ray("src/gui/material_reference/tests/duplicate.rs"),
    // The lamp presets and the glow readouts of a physical-color build.
    allow("src/gui/optics/offered_lighting.rs", LAMP_LONG, GATED),
    allow("src/gui/optics/physics_state/readouts.rs", GLOW_STEM, GATED),
    // The Greek-letter ray of a biaxial stone.
    allow("src/gui/material_reference/tests/duplicate.rs", GREEK_RAY, GREEK),
    // The rules test of the app names the terms of its own allow lists.
    allow("tests/rules/wording.rs", LAMP, NAMES_TERMS),
    allow("tests/rules/wording.rs", GREEK_RAY, NAMES_TERMS),
    allow("docs/manual/06-materials-and-refractive-index.md", GREEK_RAY, GREEK),
    allow("docs/manual/29-custom-materials-and-color-patterns.md", GREEK_RAY, GREEK),
    allow("docs/special-builds.md", GREEK_RAY, GREEK),
    allow("docs/manual/appendix-a-glossary.md", GREEK_RAY, GREEK),
    allow("docs/manual/appendix-c-render-materials.md", GREEK_RAY, GREEK),
];

const ONLY_WITH_PHYSICAL_COLOR: &str = "Shown only in a physical-color build (or the text's other branch is the plain one): the UV lamps belong to that feature.";
const GREEK_LETTER_RAY: &str =
    "The Greek-letter ray name of a biaxial stone (the middle ray), not a release label.";

/// The Slint strings of `ui` that carry a term of the wording rule on purpose.
const UI_WORDING_ALLOW: &[Allow] = &[
    Allow {
        path: "ui/components/parameters_panel/lighting_tab.slint",
        rule: WORDING,
        text: "? \"Change the lighting rig: lit models, studio rigs, the contrast view or a UV lamp (CPU only).\"",
        reason: ONLY_WITH_PHYSICAL_COLOR,
    },
    Allow {
        path: "ui/components/material_editor/crystal_classification.slint",
        rule: WORDING,
        text: "accessible-label: \"Biaxial Index Difference, Beta Minus Alpha\";",
        reason: GREEK_LETTER_RAY,
    },
    Allow {
        path: "ui/components/material_editor/axis_curves.slint",
        rule: WORDING,
        text: "tooltip: \"Which ray this curve describes. The main curve above stays the ordinary ray of a uniaxial stone, or the beta ray of a biaxial one.\";",
        reason: GREEK_LETTER_RAY,
    },
    Allow {
        path: "ui/components/material_editor/chromophore_picker/color_readout.slint",
        rule: WORDING,
        text: "hint: \"The color the recipe gives, in daylight (D65) and in warm lamp light (3200 K). A doubly refracting stone shows a different color for each ray: o is the ordinary ray, e the extraordinary one, beta the middle ray of a biaxial stone.\";",
        reason: GREEK_LETTER_RAY,
    },
    Allow {
        path: "ui/components/material_editor/chromophore_picker/color_readout.slint",
        rule: WORDING,
        text: "if PhysicscolorModel.has_beta : Swatch { swatch: PhysicscolorModel.d65_beta; caption: \"\\u{3b2}\"; reader: \"Daylight, Beta Ray\"; }",
        reason: GREEK_LETTER_RAY,
    },
    Allow {
        path: "ui/components/material_editor/chromophore_picker/color_readout.slint",
        rule: WORDING,
        text: "if PhysicscolorModel.has_beta : Swatch { swatch: PhysicscolorModel.a_beta; caption: \"\\u{3b2}\"; reader: \"Lamp Light, Beta Ray\"; }",
        reason: GREEK_LETTER_RAY,
    },
];

pub fn open_wording() -> Vec<Breach> {
    let hits: Vec<_> = app().breaches.iter()
        .filter(|hit| matches!(hit.rule, WORDING | DOC_WORDING)).cloned().collect();
    let (open, problems) = uncovered(&hits, UI_WORDING_ALLOW, ALLOWED);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    open
}

/// Whether `text` names a line of a Rust or Slint file.
fn cites_a_line(text: &str) -> bool {
    [".rs:", ".slint:"].iter().any(|end| {
        text.match_indices(end).any(|(at, found)| {
            text[at + found.len()..].starts_with(|digit: char| digit.is_ascii_digit())
        })
    })
}

/// A cited line number goes wrong with the next edit of the file it points into.
#[test]
fn no_reason_points_at_a_line_of_another_file() {
    for (text, expected) in [
        (concat!("src/a.rs:", "54, X"), true),
        ("src/a.rs: the text", false),
        (concat!("a.slint:", "7"), true),
        ("see 10:30", false),
        ("", false),
    ] {
        assert_eq!(cites_a_line(text), expected, "{text}");
    }
    let cited: Vec<String> = sources("tests/rules", "rs")
        .iter()
        .flat_map(|source| {
            source
                .literals()
                .into_iter()
                .filter(|literal| cites_a_line(&literal.text))
                .map(move |literal| format!("{}: {}", source.path(), literal.text))
        })
        .collect();
    assert_eq!(cited, [] as [String; 0]);
}

#[test]
fn a_forbidden_slint_string_is_a_wording_breach() {
    for word in FORBIDDEN_WORDS {
        let string = format!("Text {{ text: \"{word}\"; }}\n");
        assert!(breaches_of("ui/a.slint", string.as_bytes()).iter().any(|hit| hit.rule == WORDING));
        let comment = format!("// {word}\n");
        assert!(breaches_of("ui/a.slint", comment.as_bytes()).iter().all(|hit| hit.rule != WORDING));
    }
}

/// The breaches of one rule in one sample file.
fn breaches_under(rule: &str, path: &str, text: &str) -> Vec<Breach> {
    breaches_of(path, text.as_bytes())
        .into_iter()
        .filter(|hit| hit.rule == rule)
        .collect()
}

#[test]
fn the_documents_are_held_to_the_rules_for_what_a_user_reads() {
    const BEHAVIOUR: &str = concat!("behavi", "our");
    const NAME: &str = concat!("girdle ", "diameter");
    const DOCUMENTS: [&str; 3] = ["README.md", "docs/a.md", "docs/manual/a.md"];
    let wrapped = concat!("the gir", "dle\ndiam", "eter");
    for path in DOCUMENTS {
        for word in FORBIDDEN_WORDS {
            let page = format!("The {word} of it.");
            assert!(!breaches_under(WORDING, path, &page).is_empty(), "{path}: {page}");
        }

        let british = breaches_under(BRITISH_FORM, path, &format!("The console {BEHAVIOUR}."));
        assert_eq!(british.len(), 1, "{path}: {british:?}");
        assert_eq!(british[0].words, [BEHAVIOUR], "{path}");

        let named = breaches_under(FORBIDDEN_NAME, path, wrapped);
        assert_eq!(named.len(), 1, "{path}: {named:?}");
        assert!(named[0].text.ends_with("(say: girdle width)"), "{}", named[0].text);

        for quoted in [
            format!("`{BEHAVIOUR}`"),
            format!("[x](a-{BEHAVIOUR}.md)"),
            format!("[x](a {BEHAVIOUR} b)"),
        ] {
            let found = breaches_under(BRITISH_FORM, path, &quoted);
            assert_eq!(found, [] as [Breach; 0], "{path}: {quoted}");
        }
    }

    let strings = [
        (FORBIDDEN_WORDS[0], WORDING),
        (BEHAVIOUR, BRITISH_FORM),
        (NAME, FORBIDDEN_NAME),
    ];
    for (string, rule) in strings {
        let slint = format!("Text {{ text: \"{string}\"; }}");
        for (path, text) in [
            ("src/a.rs", &format!("const A: &str = \"{string}\";")),
            ("ui/a.slint", &slint),
            ("../../crates/pleochroma-ui-kit/ui/a.slint", &slint),
        ] {
            let found = breaches_under(rule, path, text);
            assert_eq!(found.len(), 1, "{path}: {text}: {found:?}");
        }
    }
}

#[test]
fn the_wording_and_spelling_rules_hold_for_strings_documents_and_the_kit() {
    let sample = format!("/// The {GLOW_STEM}ence of a stone.\nconst A: &str = \"{LAMP}\";\n");
    let raw = check_source("a.rs", sample.as_bytes(), &Rules::DEFAULT);
    assert!(raw.iter().filter(|hit| hit.rule == WORDING).count() >= 2, "{raw:?}");
    let hits = breaches_of("a.rs", sample.as_bytes());
    assert!(hits.iter().any(|hit| hit.rule == DOC_WORDING && hit.line == 1));
    assert!(hits.iter().any(|hit| hit.rule == WORDING && hit.line == 2));
    let wording = open_wording();
    let spelling = open_spelling();
    for rule in [WORDING, DOC_WORDING] {
        assert_known(rule, &wording);
    }
    assert_known(pleochroma_rules::SPELLING, &spelling);
    assert!(!wording.iter().chain(&spelling).any(|hit| hit.path.starts_with(KIT_UI)));
}

#[test]
fn library_request_errors_use_one_sentence_builder() {
    use pleochroma_cut_test_support::app_source::source;

    const REMOTE: &str = "src/gui/library/remote.rs";
    const SEARCH: &str = "src/gui/library/search/remote_search.rs";
    const DETAIL: &str = "src/gui/library/detail/remote_load.rs";
    const ATTACHMENTS: &str = "src/gui/library/detail/attachments.rs";
    let code = |path: &str, item: &str| {
        super::settle::body(&source(path), item)
            .unwrap_or_else(|| panic!("{path}: missing {item}"))
            .split_whitespace()
            .collect::<String>()
    };

    let ask = code(REMOTE, "fn ask_remote");
    assert!(ask.contains("remote_refusal(&error,client_refusal)"));
    assert!(code(REMOTE, "fn load_filter_options_and_initial_list_remote(").contains("ask_remote("));
    assert!(code(SEARCH, "fn refresh_diagram_list_remote(").contains("ask_remote("));

    for (path, item) in [
        (REMOTE, "fn land_filter_options("),
        (SEARCH, "fn land_remote("),
        (DETAIL, "fn without_design("),
        (ATTACHMENTS, "fn read_remote_attachment("),
        (ATTACHMENTS, "fn land_export("),
    ] {
        let body = code(path, item);
        assert!(
            !body.contains("format!(") && !body.contains(".to_string()"),
            "{path}: {item} words a remote request error independently"
        );
    }

    assert!(code(REMOTE, "fn land_filter_options(").contains("lost.sentence(NOT_LOADED)"));
    assert!(code(SEARCH, "fn land_remote(").contains("lost.sentence("));
    assert!(code(DETAIL, "fn load_diagram_detail_remote(").contains("refusal_sentence("));
    assert!(code(DETAIL, "fn without_design(").contains("client_refusal(&e)"));
    assert!(code(DETAIL, "fn fetch_design_file(").contains("design_file_refusal("));
    assert!(code(DETAIL, "fn design_file_refusal(").contains("client_refusal(error)"));
    assert!(code(ATTACHMENTS, "fn read_and_write(").contains("ExportFailure::Read"));
    assert!(code(ATTACHMENTS, "fn land_export(").contains("ExportFailure::sentence"));
    let sentence = code(ATTACHMENTS, "fn sentence(");
    assert!(sentence.contains("downcast_ref::<LibraryClientError>()"));
    assert!(sentence.contains("client_refusal"));
}
