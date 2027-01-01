//! Captions and progress text use three ASCII dots.

use std::path::Path;

use pleochroma_cut_test_support::app_source::{app_root, production_sources, source, sources};
use pleochroma_rules::{Scan, SourceFile, SourceText, production_files};

struct Allowed {
    path: &'static str,
    text: &'static str,
    count: usize,
    reason: &'static str,
}

const ALLOWED: &[Allowed] = &[
    Allowed {
        path: "ui/components/cutting_mode/step_strip.slint",
        text: "…",
        count: 2,
        reason: "Omitted steps at either end of the strip.",
    },
    Allowed {
        path: "ui/components/performance_graph_dialog.slint",
        text: "…",
        count: 3,
        reason: "The other tilt axes have not been measured yet.",
    },
    Allowed {
        path: "apps/pleochroma-web/ui/components/tilt_dialog.slint",
        text: "…",
        count: 3,
        reason: "The other tilt axes have not been measured yet.",
    },
    Allowed {
        path: "apps/pleochroma-web/ui/editor/stone_tab.slint",
        text: "…",
        count: 1,
        reason: "The material row's menu glyph.",
    },
    Allowed {
        path: "apps/pleochroma-web/ui/editor/tier_table_angle_cell.slint",
        text: "…",
        count: 1,
        reason: "The tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-ui-kit/ui/shared/figures.slint",
        text: "…",
        count: 1,
        reason: "The compact strip omits figures beyond the first three.",
    },
    Allowed {
        path: "src/gui/editor/callbacks/tier_actions/explore_commands/facts.rs",
        text: "{text} …",
        count: 1,
        reason: "The card shows only the first tier names.",
    },
    Allowed {
        path: "src/gui/optics/color_variant_store.rs",
        text: "Custom…",
        count: 1,
        reason: "The legacy spelling is reserved at name validation.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/material.rs",
        text: "Custom RI…",
        count: 1,
        reason: "The legacy spelling is reserved at name validation.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/steps.rs",
        text: "If auto-solve already finished, this step completes by itself. A \"no anchor\" message names a block that has no exact scale value: fix it here with the tier form, or with Add Anchor in the row's … menu (Actions for Tier N). A message that there is no solid to draw, or that a tier does not close the stone, names the tier to check: look at its angle and its Meets setting.",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/steps.rs",
        text: "A count means an index is missing or mistyped: compare that tier's Indices with 0, 12, 24, 36, 48, 60, 72, 84, or choose [[Complete Orbit]] in that row's … menu. This step shows the Advanced controls, so the item is there in the Simple interface too.",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/tour.rs",
        text: "Use [[+ Add Tier]] above the table to add a tier, and the … menu on a row to move, copy or delete it.",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/tutorials/viewing/render.rs",
        text: "The Material Menu (the … button on the material card) holds [[RI Override]] and [[New/Edit Material...]], which opens the Material Editor (see the custom materials tutorial).",
        count: 1,
        reason: "The lesson names the material row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/tutorials/viewing/render.rs",
        text: "Open the [[Stone]] tab of the side panel ([[View]] > [[Stone Properties...]], or Ctrl+Alt+1), open the [[Material Menu]] (the … button on the material card) and click [[New/Edit Material...]], which opens the Material Editor.",
        count: 3,
        reason: "The lesson names the material row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/web_offer/data_viewing.rs",
        text: "Read this step, then click the [[Material Menu]] button (…) on the material card in the Stone tab and choose [[New/Edit Material...]]. The [[Gem Material Editor]] opens over the window.",
        count: 1,
        reason: "The lesson names the material row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/web_offer/data_viewing.rs",
        text: "Open the [[Material Menu]] (the … button on the material card) and click [[Material Reference...]] to read the built-in variants of every material under COLOR VARIANTS.",
        count: 1,
        reason: "The lesson names the material row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/tutorials/viewing/render_effects.rs",
        text: "Open the [[Stone]] tab of the side panel ([[View]] > [[Stone Properties...]], or Ctrl+Alt+1). Click the [[Material Menu]] button (…) on the material card, then [[New/Edit Material...]], which opens the Material Editor.",
        count: 1,
        reason: "The lesson names the material row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/tutorials/viewing/color_variants.rs",
        text: "Read this step, then click the [[Material Menu]] button (…) on the material card in the Stone tab and choose [[New/Edit Material...]]. The [[Gem Material Editor]] opens over the window.",
        count: 1,
        reason: "The lesson names the material row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/web_offer/data_tiers.rs",
        text: "Use + Add Tier above the table to add a tier, and the … menu on a row to move, copy or delete it.",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/web_offer/data_tiers.rs",
        text: "Open the Actions for Tier menu (the … button) at the end of the Crown Main row and click Duplicate, or pick the row and press Ctrl+D.",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/web_offer/data_tiers.rs",
        text: "Open the Actions for Tier menu (the … button) at the end of the Table row and click Delete, or pick the row and press Delete.",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/cut_sheet/pdf/column.rs",
        text: "{last}…",
        count: 1,
        reason: "The PDF title is shortened to fit.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/web_offer/data_desktop_ui.rs",
        text: "Open the Actions for Tier menu (the … button) at the end of a tier row, or right-click the row: it offers Adopt. In the Tier tab, a cyan line starting File says stands under Solved.",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/web_offer/data_desktop_ui.rs",
        text: "Adopt in the … menu of a tier row.",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/web_offer/data_desktop_ui.rs",
        text: "Open the Actions for Tier menu (the … button) of one row of the tier table and click Adopt.",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/web_offer/data_desktop_ui.rs",
        text: "no row's … menu offers Adopt any more.",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/web_offer/data_desktop_ui.rs",
        text: "Open the Actions for Tier menu (the … button) at the end of the Upper Girdle row and click Pin.",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/web_offer/data_desktop_ui.rs",
        text: "Open the Actions for Tier menu (the … button) at the end of the Girdle row; it holds Move Up and Move Down.",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/web_offer/data_desktop_ui.rs",
        text: "or with Add Anchor in the row's … menu (Actions for Tier N).",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/web_offer/data_desktop_ui.rs",
        text: "A count means an index is missing or mistyped: compare that tier's Indices with 0, 12, 24, 36, 48, 60, 72, 84, or choose Complete Orbit in that row's … menu. This step shows the Advanced controls, so the item is there in the Simple interface too.",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/tutorials/tiers/meets.rs",
        text: "Open the [[Actions for Tier]] menu (the … button) at the end of a tier row, or right-click the row: it offers [[Adopt]]. In the Tier tab, a cyan line starting File says stands under Solved.",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/tutorials/tiers/meets.rs",
        text: "Adopt in the … menu of a tier row.",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/tutorials/tiers/meets.rs",
        text: "Open the [[Actions for Tier]] menu (the … button) of one row of the tier table and click [[Adopt]].",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/tutorials/tiers/meets.rs",
        text: "no row's … menu offers Adopt any more.",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/tutorials/tiers/meets.rs",
        text: "Open the [[Actions for Tier]] menu (the … button) at the end of the Upper Girdle row and click [[Pin]].",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/tutorials/tiers/editing.rs",
        text: "Open the [[Actions for Tier]] menu (the … button) at the end of the Crown Main row and click [[Duplicate]], or pick the row and press Ctrl+D.",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/tutorials/tiers/editing.rs",
        text: "Open the [[Actions for Tier]] menu (the … button) at the end of the Girdle row; it holds [[Move Up]] and [[Move Down]].",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/tutorials/tiers/editing.rs",
        text: "Open the [[Actions for Tier]] menu (the … button) at the end of the Table row and click [[Delete]], or pick the row and press [[Delete]].",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/guide/tutorials/tiers/series.rs",
        text: "Use Move Up and Move Down in the row's … menu, or Alt+Up and Alt+Down, to move a copy where you want it.",
        count: 1,
        reason: "The lesson names the tier row's menu glyph.",
    },
    Allowed {
        path: "crates/pleochroma-editor/src/help/glossary.rs",
        text: "{cut}…",
        count: 1,
        reason: "The glossary summary omits the end of the definition.",
    },
];

fn as_source(file: &SourceFile, path: &str) -> SourceText {
    let text = file.text().unwrap_or_else(|| panic!("{path}: invalid UTF-8"));
    SourceText::new(path, text).unwrap_or_else(|| panic!("{path}: unsupported source"))
}

fn captions_in_production() -> Vec<SourceText> {
    let root = app_root();
    let workspace = root.parent().and_then(Path::parent).expect("the workspace");
    let mut files = sources("ui", "slint");
    files.extend(production_sources());
    for name in [
        "crates/pleochroma-editor",
        "crates/pleochroma-render-jobs",
        "apps/pleochroma-web",
        "crates/pleochroma-web-core",
        "apps/pleochroma-mobile-android",
        "crates/pleochroma-mobile-core",
    ] {
        let rust = production_files(&workspace.join(name), &[])
            .unwrap_or_else(|error| panic!("cannot read {name}: {error}"));
        files.extend(rust.iter().map(|file| {
            as_source(file, &format!("{name}/{}", file.path)).without_test_items(&[])
        }));
    }
    for folder in [
        "apps/pleochroma-web/ui",
        "apps/pleochroma-mobile-android/ui",
        "crates/pleochroma-ui-kit/ui",
    ] {
        let slint = Scan::new(workspace).dir(folder).walk()
            .unwrap_or_else(|error| panic!("cannot read {folder}: {error}"));
        let start = files.len();
        files.extend(
            slint.iter()
                .filter(|file| {
                    Path::new(&file.path)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("slint"))
                })
                .map(|file| as_source(file, &file.path)),
        );
        assert!(files.len() > start, "{folder}: no Slint source");
    }
    files
}

fn violations(files: &[SourceText], allowed: &[Allowed]) -> Vec<String> {
    let mut hits = vec![0; allowed.len()];
    let mut found = Vec::new();
    for file in files {
        for literal in file.literals() {
            if literal.import || !literal.text.contains('\u{2026}') {
                continue;
            }
            if let Some(at) = allowed.iter().position(|entry| {
                entry.path == file.path() && entry.text == literal.text
            }) {
                hits[at] += 1;
            } else {
                found.push(format!("{}:{}: {}", file.path(), literal.line, literal.text));
            }
        }
    }
    for (entry, seen) in allowed.iter().zip(hits) {
        if entry.count != seen {
            found.push(format!(
                "{}: expected {} uses of {:?}, found {seen}. {}",
                entry.path, entry.count, entry.text, entry.reason
            ));
        }
    }
    found
}

#[test]
fn every_caption_writes_its_dots_one_way() {
    let found = violations(&captions_in_production(), ALLOWED);
    assert_eq!(found, [] as [String; 0], "{}", found.join("\n"));

    // Rust character literals are outside SourceText::literals. Search uses this character
    // for the two real cut ends of a help snippet.
    let help_search = source("src/gui/help/search.rs").code_and_strings();
    assert!(help_search.contains(r"sample.insert(0, '\u{2026}')"));
    assert!(help_search.contains(r"sample.push('\u{2026}')"));
}

#[test]
fn caption_rule_rejects_single_character_dots_and_unused_exceptions() {
    let sample = |path, text| SourceText::new(path, text).expect("a Slint sample");
    let file = "sample.slint";
    let good = sample(file, r#"Text { text: "Open..."; }"#);
    let unicode = sample(file, "\nText { text: \"Open…\"; }");
    let escaped = sample(file, concat!("\n\n", r#"Text { text: "Solving\u{2026}"; }"#));
    let diagnostic = |sample: &SourceText, caption| {
        let line = sample
            .text()
            .lines()
            .position(|line| line.starts_with("Text {"))
            .expect("the sample control") + 1;
        format!("{}:{line}: {caption}", sample.path())
    };
    let expected = [diagnostic(&unicode, "Open…"), diagnostic(&escaped, "Solving…")];
    assert_eq!(
        violations(std::slice::from_ref(&good), &[]),
        [] as [String; 0]
    );
    assert_eq!(violations(&[unicode, escaped], &[]), expected);

    let allowed = [Allowed { path: file, text: "…", count: 1, reason: "An omitted cell." }];
    let omitted = sample(file, r#"Text { text: "…"; }"#);
    assert_eq!(
        violations(std::slice::from_ref(&omitted), &allowed),
        [] as [String; 0]
    );
    assert_eq!(
        violations(&[good], &allowed),
        ["sample.slint: expected 1 uses of \"…\", found 0. An omitted cell."]
    );
    let elsewhere = sample("other.slint", "\n\n\nText { text: \"…\"; }");
    let expected = diagnostic(&elsewhere, "…");
    let found = violations(&[omitted, elsewhere], &allowed);
    assert_eq!(found, [expected]);
}
