//! The structure of the render controls that keeps a small window usable and a gate in place.
//!
//! Each rule takes a Slint source and gives one sentence per breach, also for a block that is
//! not there, so that samples can stand in for the files.

use pleochroma::renderer::path_cache::EXIT_COLLECTION_NOTE;
use pleochroma_cut_test_support::app_source::{holds_tokens, production_sources, source};
use pleochroma_rules::{SlintTree, SourceText};

/// The texts of the preview offer that scroll with its body.
const SCROLLED: [&str; 3] = [
    "Picture Quality",
    "Remember My Choice",
    "Quick draws a fast solid picture",
];

/// The files whose Export button and progress line follow an export from its preparation on.
const WHOLE_EXPORT: [&str; 2] = [
    "ui/components/gem_viewport/toolbar_actions.slint",
    "ui/models/export_run.slint",
];

/// Whether `id` is an element, not a handler, a function or a `global`.
fn is_element(tree: &SlintTree, id: usize) -> bool {
    !tree.blocks()[id].kind.is_empty()
}

/// The first element of `kind`.
fn of_kind(tree: &SlintTree, kind: &str) -> Option<usize> {
    tree.blocks().iter().position(|block| block.kind == kind)
}

/// The value of the binding `name` of `id`, with names written with `-`.
fn value(tree: &SlintTree, id: usize, name: &str) -> Option<String> {
    tree.bindings(id)
        .into_iter()
        .find(|found| found.name == name)
        .map(|found| found.value.replace('_', "-"))
}

/// The elements whose `text` holds `needle`.
fn with_text(tree: &SlintTree, needle: &str) -> Vec<usize> {
    (0..tree.blocks().len())
        .filter(|&id| is_element(tree, id))
        .filter(|&id| {
            tree.bindings(id)
                .iter()
                .any(|found| found.name == "text" && found.value.contains(needle))
        })
        .collect()
}

/// The open script section scrolls in a bounded area and the list of jobs keeps its room.
fn script_section_scrolls(source: &SourceText) -> Vec<String> {
    let tree = SlintTree::new(source);
    let mut found = Vec::new();
    let scroll = (0..tree.blocks().len())
        .find(|&id| is_element(&tree, id) && tree.blocks()[id].name == "script-scroll");
    if let Some(scroll) = scroll {
        if tree.blocks()[scroll].kind != "ScrollView" {
            found.push("script-scroll is not a ScrollView".to_owned());
        }
        if !tree
            .descendants(scroll)
            .into_iter()
            .any(|id| tree.blocks()[id].kind == "ScriptExportSection")
        {
            found.push("ScriptExportSection is not inside script-scroll".to_owned());
        }
        if !value(&tree, scroll, "height").is_some_and(|height| height.starts_with("min(")) {
            found.push("the height of script-scroll has no upper limit".to_owned());
        }
    } else {
        found.push("script-scroll is not there".to_owned());
    }
    if of_kind(&tree, "ListView").is_none_or(|list| value(&tree, list, "min-height").is_none()) {
        found.push("a list of jobs with a min-height is not there".to_owned());
    }
    found
}

/// The quality block, the import note and the remember box scroll; the buttons stay fixed.
fn preview_offer_scrolls(source: &SourceText) -> Vec<String> {
    let tree = SlintTree::new(source);
    let Some(scroll) = of_kind(&tree, "ScrollView") else {
        return vec!["the ScrollView of the offer is not there".to_owned()];
    };
    let inside = tree.descendants(scroll);
    let mut found = Vec::new();
    for needle in SCROLLED {
        let blocks = with_text(&tree, needle);
        if blocks.is_empty() {
            found.push(format!("\"{needle}\" is not there"));
        } else if blocks.iter().any(|id| !inside.contains(id)) {
            found.push(format!("\"{needle}\" does not scroll with the body"));
        }
    }
    if inside.iter().any(|&id| tree.blocks()[id].kind == "TipButton") {
        found.push("a TipButton scrolls with the body".to_owned());
    }
    found
}

/// The Tilt Video entry shows in both interfaces and is off with a reason during a lesson.
fn tilt_video_entry_is_locked(source: &SourceText) -> Vec<String> {
    let tree = SlintTree::new(source);
    let Some(&entry) = with_text(&tree, "Tilt Video").first() else {
        return vec!["the entry \"Tilt Video...\" is not there".to_owned()];
    };
    let mut found = Vec::new();
    if std::iter::once(entry)
        .chain(tree.ancestors(entry))
        .filter_map(|id| tree.condition(id))
        .any(|condition| condition.replace('_', "-").contains("shows-advanced"))
    {
        found.push("the entry \"Tilt Video...\" is left out of the Simple interface".to_owned());
    }
    if !value(&tree, entry, "enabled")
        .is_some_and(|enabled| holds_tokens(&enabled, "GuideModel.allows-advanced()"))
    {
        found.push("the entry \"Tilt Video...\" is not off during a lesson".to_owned());
    }
    if !["hint", "reason"].into_iter().any(|name| {
        value(&tree, entry, name)
            .is_some_and(|text| holds_tokens(&text, "GuideModel.locked-hint"))
    }) {
        found.push("the entry \"Tilt Video...\" does not say why it is off".to_owned());
    }
    found
}

/// A running RI range batch counts among the batches that suspend the live tracer.
fn ri_batch_suspends_the_tracer(source: &SourceText) -> Vec<String> {
    let tree = SlintTree::new(source);
    let values: Vec<String> = (0..tree.blocks().len())
        .filter(|&id| is_element(&tree, id))
        .filter_map(|id| value(&tree, id, "batch-suspends-tracer"))
        .collect();
    if values.is_empty() {
        return vec!["batch-suspends-tracer is not there".to_owned()];
    }
    if values
        .iter()
        .all(|read| holds_tokens(read, "RiBatchModel.running"))
    {
        Vec::new()
    } else {
        vec!["batch-suspends-tracer does not read RiBatchModel.running".to_owned()]
    }
}

/// The diagnostics option is locked during an export and a long status scrolls.
fn export_dialog_locks_and_scrolls(source: &SourceText) -> Vec<String> {
    let tree = SlintTree::new(source);
    let mut found = Vec::new();
    let options = with_text(&tree, "Include Optical Diagnostics");
    if options.is_empty() {
        found.push("the option \"Include Optical Diagnostics\" is not there".to_owned());
    } else if !options.iter().all(|&id| {
        value(&tree, id, "enabled")
            .is_some_and(|enabled| holds_tokens(&enabled, "!ExportModel.settings-locked"))
    }) {
        found.push("the diagnostics option stays editable during an export".to_owned());
    }
    let strip = tree
        .blocks()
        .iter()
        .position(|block| block.component.as_deref() == Some("MessageStrip"));
    if let Some(strip) = strip {
        if !value(&tree, strip, "height").is_some_and(|height| height.starts_with("min(")) {
            found.push("the height of MessageStrip has no upper limit".to_owned());
        }
    } else {
        found.push("the component MessageStrip is not there".to_owned());
    }
    found
}

/// The Export button and the progress line count the preparation of a still export.
fn export_follows_the_preparation(source: &SourceText) -> Vec<String> {
    let code = source.code();
    let mut found = Vec::new();
    if holds_tokens(&code, "ExportModel.is_exporting") {
        found.push("ExportModel.is_exporting leaves out the preparation".to_owned());
    }
    if !holds_tokens(&code, "ExportModel.still_active") {
        found.push("ExportModel.still_active is not there".to_owned());
    }
    found
}

#[test]
fn an_open_script_section_scrolls_and_leaves_the_queue_room() {
    let panel = source("ui/components/render_jobs/jobs_panel.slint");
    assert_eq!(script_section_scrolls(&panel), [] as [String; 0]);
}

#[test]
fn the_preview_offer_scrolls_its_quality_block_with_the_body() {
    let dialog = source("ui/components/preview_batch_dialog.slint");
    assert_eq!(preview_offer_scrolls(&dialog), [] as [String; 0]);
}

#[test]
fn the_tilt_video_entry_follows_the_lock_of_a_lesson() {
    let menus = source("ui/components/gem_viewport/view_menus.slint");
    assert_eq!(tilt_video_entry_is_locked(&menus), [] as [String; 0]);
}

#[test]
fn the_ri_batch_counts_as_a_batch_that_suspends_the_tracer() {
    for path in [
        "ui/components/gem_viewport/status_pill.slint",
        "ui/components/solid_viewport/toolbar.slint",
    ] {
        let found = ri_batch_suspends_the_tracer(&source(path));
        assert_eq!(found, [] as [String; 0], "{path}");
    }
}

#[test]
fn the_export_dialog_locks_the_diagnostics_option_and_scrolls_a_long_status() {
    let dialog = source("ui/components/export_dialog.slint");
    assert_eq!(export_dialog_locks_and_scrolls(&dialog), [] as [String; 0]);
    for path in WHOLE_EXPORT {
        let found = export_follows_the_preparation(&source(path));
        assert_eq!(found, [] as [String; 0], "{path}");
    }
}

fn sample(text: &str) -> SourceText {
    SourceText::new("sample.slint", text).unwrap_or_else(|| panic!("read sample"))
}

#[test]
fn a_pin_does_not_depend_on_letters_or_indents() {
    let plain = r#"export component ExportMenu inherits KitMenu {
    KitMenuItem {
        text: "Tilt Video...";
        reason: GuideModel.locked_hint;
        enabled: GuideModel.allows_advanced();
    }
}"#;
    let entry = "    KitMenuItem {\n        text: \"Tilt";
    let lock = "enabled: GuideModel.allows_advanced();";
    let samples = [
        plain.to_owned(),
        plain.replace(entry, &format!("    Text {{ text: \"… “\"; }}\n{entry}")),
        plain.replace(entry, &format!("    Text {{ text: \"a {{ b\"; }}\n{entry}")),
        plain.replace(lock, "enabled:\n            GuideModel.allows_advanced();"),
    ];
    for text in samples {
        let found = tilt_video_entry_is_locked(&sample(&text));
        assert_eq!(found, [] as [String; 0], "{text}");
    }
    let broken = [
        plain.replace(lock, "enabled: true;"),
        plain.replace(
            "    KitMenuItem {",
            "    if GuideModel.shows_advanced(): KitMenuItem {",
        ),
    ];
    for text in broken {
        let found = tilt_video_entry_is_locked(&sample(&text));
        assert_eq!(found.len(), 1, "{text}: {found:?}");
        assert!(found[0].contains("Tilt Video"), "{found:?}");
    }
    let gone = plain.replace("Tilt Video...", "Picture...");
    let found = tilt_video_entry_is_locked(&sample(&gone));
    assert_eq!(found, ["the entry \"Tilt Video...\" is not there"]);
}

/// A rule with a source it accepts, one with a part missing and one with the block missing.
struct RuleSamples {
    rule: fn(&SourceText) -> Vec<String>,
    whole: &'static str,
    part_missing: (&'static str, &'static str),
    block_missing: &'static str,
}

#[test]
fn each_rule_reports_a_missing_part_and_a_missing_block() {
    let cases = [
        RuleSamples {
            rule: script_section_scrolls,
            whole: "ListView { min-height: 70px; } script_scroll := ScrollView { \
                    height: min(a, b); ScriptExportSection { } }",
            part_missing: ("ScriptExportSection { }", ""),
            block_missing: "ListView { min-height: 70px; }",
        },
        RuleSamples {
            rule: preview_offer_scrolls,
            whole: "ScrollView { Text { text: \"Picture Quality\"; } \
                    CheckBox { text: \"Remember My Choice\"; } \
                    Text { text: \"Quick draws a fast solid picture\"; } } TipButton { }",
            part_missing: ("TipButton { }", "ScrollView { } Text { text: \"Picture Quality\"; }"),
            block_missing: "TipButton { }",
        },
        RuleSamples {
            rule: ri_batch_suspends_the_tracer,
            whole: "Rectangle { property <bool> batch_suspends_tracer: a || RiBatchModel.running; }",
            part_missing: (" || RiBatchModel.running", ""),
            block_missing: "Rectangle { }",
        },
        RuleSamples {
            rule: export_dialog_locks_and_scrolls,
            whole: "component MessageStrip inherits ScrollView { height: min(a, 56px); } \
                    CheckBox { enabled: !ExportModel.settings_locked; \
                    text: \"Include Optical Diagnostics\"; }",
            part_missing: ("!ExportModel.settings_locked", "true"),
            block_missing: "Rectangle { }",
        },
        RuleSamples {
            rule: export_follows_the_preparation,
            whole: "Text { visible: ExportModel.still_active || TiltVideoExportModel.is_exporting; }",
            part_missing: ("TiltVideoExportModel", "ExportModel"),
            block_missing: "Text { }",
        },
    ];
    for case in cases {
        let found = (case.rule)(&sample(case.whole));
        assert_eq!(found, [] as [String; 0], "{}", case.whole);
        let (from, to) = case.part_missing;
        let broken = case.whole.replace(from, to);
        assert_ne!(broken, case.whole);
        assert_ne!((case.rule)(&sample(&broken)), [] as [String; 0], "{broken}");
        let gone = case.block_missing;
        assert_ne!((case.rule)(&sample(gone)), [] as [String; 0], "{gone}");
    }
}

#[test]
fn one_file_holds_the_sentence() {
    let needle = concat!("Path cache off: ", "exit collection");
    assert!(EXIT_COLLECTION_NOTE.contains(needle), "{EXIT_COLLECTION_NOTE}");
    let holders: Vec<String> = production_sources()
        .iter()
        .filter(|file| {
            file.literals()
                .iter()
                .any(|literal| literal.text.contains(needle))
        })
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(holders, [] as [String; 0]);
}
