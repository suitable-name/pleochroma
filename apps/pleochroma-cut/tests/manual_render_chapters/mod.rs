//! The facts of chapters 9 and 10, compared with the screen and the constants.

mod history_and_names;
mod other_lanes;

use pleochroma::renderer::{
    adaptive::TARGET_NOISE_PRESETS,
    path_cache::{EXIT_COLLECTION_NOTE, PathCacheOff},
};
use pleochroma_cut::gui::help::manual;
use pleochroma_cut_test_support::{app_source::source, markdown::Page};
use pleochroma_rules::SlintTree;

use super::{block_texts, manual_design_chapters::conditions_of};

const RENDERING: &str = "09-rendering-and-export";
const REMOTE: &str = "10-remote-worker-setup";

/// The note of a cache that is dropped under exit collection.
const DROPPED: &str = "Path cache off: exit collection, the default estimator, does not use it.";

/// The developer document says which run uses the path cache, in the program's words.
#[test]
fn the_special_builds_document_states_the_command_line_rule() {
    const BRANCHING: &str = "Estimator: branching for this run (the path cache needs it).";
    let section = Page::open("docs/special-builds.md").section("Path Cache");

    let command_line = source("../pleochroma-cli/src/commands/render_job.rs").literals();
    assert!(
        command_line.iter().any(|literal| literal.text == BRANCHING),
        "{BRANCHING}"
    );
    assert_eq!(EXIT_COLLECTION_NOTE, DROPPED);
    let jobs = source("src/gui/render_jobs/execute.rs").code_and_strings();
    assert!(jobs.contains("notes.push(EXIT_COLLECTION_NOTE)"));

    for said in [BRANCHING, DROPPED] {
        assert!(section.contains(&format!("\"{said}\"")), "{said}: {section}");
    }
    for said in [
        "With `--persist-cache` the cache is made, kept and used.",
        "With `--path-cache` alone it is not kept",
    ] {
        assert!(section.contains(said), "{said}: {section}");
    }
    assert!(
        !section.contains("command-line run, is drawn without it"),
        "{section}"
    );
}

/// The developer document lists the reasons of a stone or its light, and no other text.
#[test]
fn the_special_builds_document_lists_every_refusal_of_the_path_cache() {
    let listed = [
        PathCacheOff::ScatteringMedium,
        PathCacheOff::OrientedInclusions,
        PathCacheOff::MaterialLook,
        PathCacheOff::FrostedFacets,
        PathCacheOff::RoughPolish,
        PathCacheOff::AbradedEdges,
        PathCacheOff::ConcaveTiers,
        PathCacheOff::ZonedColor,
        PathCacheOff::StoneShadow,
        PathCacheOff::TrayReflection,
    ];
    let section = Page::open("docs/special-builds.md").section("Path Cache");

    for off in listed {
        let quoted = format!("\"{}\"", off.message());
        assert!(section.contains(&quoted), "{quoted}: {section}");
    }
    for text in section.split("\"Path cache off: ").skip(1) {
        let said = format!(
            "Path cache off: {}",
            text.split('"').next().unwrap_or(text)
        );
        assert!(
            said == DROPPED || listed.iter().any(|off| off.message() == said),
            "{said}"
        );
    }
}

/// The switch that every build has keeps its explanation in a section of its own.
#[test]
fn chapter_nine_explains_instant_lighting_in_a_section_of_its_own() {
    const SWITCH: &str = "Instant Lighting Changes in the Ray-Traced View";
    let dialog = source("ui/components/preferences_dialog.slint").literals();
    assert!(dialog.iter().any(|literal| literal.text == SWITCH), "{SWITCH}");

    let section = Page::topic(&format!("{RENDERING}#instant-lighting-changes"));
    for said in [
        format!("**{SWITCH}**").as_str(),
        "can differ slightly from the Ray-Traced look",
        "Exports are not affected.",
    ] {
        assert!(section.contains(said), "{said}: {section}");
    }
    assert!(!section.contains("as described above"), "{section}");
}

/// The developer document names the choices, the note and the flags as the program writes them.
#[test]
fn the_special_builds_document_names_the_controls_and_the_note() {
    const NOTE: &str = "Adaptive sampling off: this build has no adaptive sampling.";
    let section = Page::open("docs/special-builds.md").section("Adaptive Sampling");

    let labels = TARGET_NOISE_PRESETS.map(|(label, _)| label);
    let combo = block_texts(
        "ui/components/export_dialog/adaptive_sampling.slint",
        &["ComboBox", "FollowCombo"],
        "model",
    );
    assert_eq!(combo, labels);
    for label in labels {
        assert!(section.contains(&format!("**{label}**")), "{label}");
    }

    let notes = source("src/bridge/export_thread/worker/taps.rs").literals();
    assert!(notes.iter().any(|literal| literal.text == NOTE), "{NOTE}");
    assert!(section.contains(NOTE), "{section}");

    let parsers = source("../pleochroma-cli/src/args/parsers/render_job.rs").literals();
    for flag in [
        "--adaptive",
        "--target-noise",
        "--min-spp",
        "--noise-metric",
        "--gpu-convergence",
    ] {
        assert!(parsers.iter().any(|literal| literal.text == flag), "{flag}");
        assert!(section.contains(&format!("`{flag}`")), "{flag}");
    }

    assert!(section.contains(
        "With Local + Remote or Remote Only a worker that has the feature traces a share of every pass."
    ));
    assert!(!section.contains("this computer only"), "{section}");
    assert!(
        section.contains("no **Adaptive Sampling in the Viewport** switch in Preferences"),
        "{section}"
    );
}

/// Nothing stands behind the pointer to the next chapters.
#[test]
fn the_two_chapters_end_with_next_steps() {
    for stem in [RENDERING, REMOTE] {
        let chapter = manual::chapters()
            .iter()
            .find(|chapter| chapter.stem == stem)
            .expect("a chapter of the manual");
        let titles: Vec<&str> = chapter
            .parsed
            .sections
            .iter()
            .filter(|section| section.level == 2)
            .map(|section| section.title.as_str())
            .collect();
        assert_eq!(titles.last(), Some(&"Next Steps"), "{stem}: {titles:?}");
        if stem == RENDERING {
            let diagnostics = titles
                .iter()
                .filter(|title| **title == "Optical Diagnostics")
                .count();
            assert_eq!(diagnostics, 1, "{titles:?}");
        }
    }
}

/// The conditions over each use of the component `kind` in `path`, joined, with `-` for `_`.
fn gates_of(path: &str, kind: &str) -> Vec<String> {
    let tree = SlintTree::new(&source(path));
    (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].kind == kind)
        .map(|id| {
            std::iter::once(id)
                .chain(tree.ancestors(id))
                .filter_map(|id| tree.condition(id))
                .collect::<Vec<_>>()
                .join(" && ")
                .replace('_', "-")
        })
        .collect()
}

/// A control of a dialog, and the section of the manual that names it.
struct Marked {
    file: &'static str,
    name: &'static str,
    topic: &'static str,
}

const fn marked(file: &'static str, name: &'static str, topic: &'static str) -> Marked {
    Marked { file, name, topic }
}

const SETUP: &str = "10-remote-worker-setup#setting-up-the-remote-coordinator";
const BATCHES: &str = "10-remote-worker-setup#library-batches-on-the-coordinator";
const DIALOG: &str = "remote_worker_dialog.slint";

/// The controls found by the text they draw.
const TEXTS: &[Marked] = &[
    marked(
        "export_dialog.slint",
        "Color Space",
        "09-rendering-and-export#color-space",
    ),
    marked(
        "export_dialog/samples_and_presets.slint",
        "Also Render With Saved Lighting",
        "09-rendering-and-export#also-render-with-saved-lighting",
    ),
    marked(DIALOG, "Live Transfer", SETUP),
    marked(DIALOG, "Cadence (ms)", SETUP),
    marked(DIALOG, "Preview Scale", SETUP),
    marked(DIALOG, "Export Transfer (Default)", SETUP),
    marked(DIALOG, "Remote Lanes for Batches", BATCHES),
    marked(DIALOG, "Pictures per Preview Request", BATCHES),
];

/// The controls that are components of their own.
const COMPONENTS: &[Marked] = &[
    marked(
        "export_dialog.slint",
        "ExportComputeAndBounces",
        "09-rendering-and-export#compute",
    ),
    marked(
        "export_dialog.slint",
        "ExportComputeAndBounces",
        "09-rendering-and-export#transfer",
    ),
    marked(
        "export_dialog.slint",
        "ExportComputeAndBounces",
        "09-rendering-and-export#max-ray-bounces",
    ),
    marked(
        "parameters_panel/render_output_tab.slint",
        "MotionPreviewPicker",
        "09-rendering-and-export#how-the-picture-settles-while-you-work",
    ),
    marked(
        "parameters_panel/render_output_tab.slint",
        "LiveComputePicker",
        "10-remote-worker-setup#transfer-full-data-or-final-picture",
    ),
];

/// Every control the two chapters mark is hidden in the Simple interface, and its section says so.
#[test]
fn the_dialogs_of_chapters_nine_and_ten_hide_what_the_manual_marks() {
    const GATE: &str = "GuideModel.shows-advanced()";
    const NOTE: &str = "Some advanced settings are in use. Switch to Advanced to see them.";

    for row in TEXTS {
        let lists = conditions_of(&format!("ui/components/{}", row.file), row.name);
        assert!(!lists.is_empty(), "{}", row.name);
        for list in lists {
            assert!(
                list.iter().any(|condition| condition.contains(GATE)),
                "{}: {list:?}",
                row.name
            );
        }
    }
    for row in COMPONENTS {
        let gates = gates_of(&format!("ui/components/{}", row.file), row.name);
        assert!(!gates.is_empty(), "{}", row.name);
        for gate in gates {
            assert!(gate.contains(GATE), "{}: {gate}", row.name);
        }
    }
    for row in TEXTS.iter().chain(COMPONENTS) {
        let section = Page::topic(row.topic);
        assert!(section.contains("Advanced interface"), "{}: {section}", row.topic);
    }

    let opening = Page::topic(&format!("{RENDERING}#opening-the-export-dialog"));
    let note = source("ui/components/advanced_note.slint").literals();
    assert!(note.iter().any(|literal| literal.text == NOTE), "{NOTE}");
    for said in ["**Tilt Video...**, **Cutting Sheet (PDF)...**", NOTE] {
        assert!(opening.contains(said), "{said}: {opening}");
    }
    assert!(!Page::topic(RENDERING).contains("Motion Preview Resolution"));
}

/// The two counts the chapter names bring up the warning, and the quote is the text of the dialog.
#[test]
fn the_sample_warning_starts_where_the_manual_says() {
    const WARNING: &str =
        "Very high sample counts can take hours to render, especially at large output sizes.";
    let shown = conditions_of(
        "ui/components/export_dialog/samples_and_presets.slint",
        WARNING,
    );
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert!(
        shown[0].iter().any(|condition| condition
            .ends_with(">= SettingsModel.export-samples-max-exponent - 1")),
        "{shown:?}"
    );
    let limits = source("src/settings/model/output_settings.rs").code();
    assert!(limits.contains("EXPORT_SAMPLES_EXPONENT_RANGE: (u32, u32) = (3, 15);"));
    let counts = [15_u32 - 1, 15].map(|exponent| (1_u32 << exponent).to_string());
    assert_eq!(counts, ["16384", "32768"]);

    let section = Page::topic(&format!("{RENDERING}#sample-count"));
    let quoted = format!(
        "At {} and {} samples the dialog warns: \"{WARNING}\"",
        counts[0], counts[1]
    );
    for said in [quoted.as_str(), "from 8 up to 32768 samples per pixel"] {
        assert!(section.contains(said), "{said}: {section}");
    }
    assert!(!section.contains("16384/32768"), "{section}");
}
