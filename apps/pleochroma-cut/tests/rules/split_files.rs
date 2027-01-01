//! Files that were divided by topic: what must not come back into one of them.

use std::path::Path;

use pleochroma_cut_test_support::app_source;
use pleochroma_rules::{Breach, SourceText};

use crate::hits;

/// A file and the words of a topic that has a file of its own.
const APART: &[(&str, &[&str])] = &[
    (
        "src/gui/remote/orchestrator/tick/poll.rs",
        &[
            "fn asks_coordinator",
            "fn stay_local",
            "fn read_scene",
            "fn land_scene",
        ],
    ),
    (
        "src/bridge/shader_cache.rs",
        &[
            "fn card_text",
            "fn steps",
            "fn record_background",
            "struct Progress",
        ],
    ),
    (
        "src/bridge/shader_cache/progress.rs",
        &["MainWindow", "GpuBackend", "RenderContext"],
    ),
    (
        "src/gui/render/render_body_color.rs",
        &[
            "fn control_view",
            "fn list_view",
            "fn persisted_parts",
            "fn shown_swatch",
        ],
    ),
    (
        "src/gui/render/render_body_color/pick.rs",
        &["MainWindow", "SettingsPersister"],
    ),
    (
        "src/gui/render/render_body_color/control.rs",
        &["MainWindow", "SettingsPersister"],
    ),
    (
        "src/gui/library/local/organize.rs",
        &[
            "fn checked_delete",
            "fn bind_delete",
            "struct DeleteContext",
            "fn delete_question",
        ],
    ),
    (
        "src/gui/render/stone_pose.rs",
        &["fn pose_drag_step", "fn contact_point", "fn pose_chip_text"],
    ),
    (
        "src/gui/render/stone_pose/math.rs",
        &["MainWindow", "RenderContext"],
    ),
    ("ui/models/editor.slint", &["builder_", "builder-"]),
    (
        "ui/components/diagram_list.slint",
        &["component CollapsedLibraryRail"],
    ),
    (
        "ui/components/parameters_panel/stone_tab.slint",
        &[
            "KitFoldCard",
            "StoneColorTile",
            "EditorModel.gem_",
            "ParametersModel.stone_folds",
        ],
    ),
    (
        "ui/components/render_jobs/job_edit_dialog.slint",
        &[
            "JobEditModel.axis_",
            "JobEditModel.ray_fire",
            "JobEditModel.fps_index",
            "component EditField",
        ],
    ),
    (
        "ui/components/material_editor/chromophore_picker.slint",
        &[
            "PhysicscolorModel.growth_on",
            "PhysicscolorModel.add_options",
            "PhysicscolorModel.found",
            "PhysicscolorModel.d65_",
        ],
    ),
    (
        "ui/components/editor_inspector/optimize_tab.slint",
        &[
            "OptimizeModel.range_rows",
            "OptimizeModel.candidate_rows",
            "OptimizeModel.tone_note",
            "CandidateRowView",
        ],
    ),
    (
        "ui/components/editor_inspector/variants_section.slint",
        &[
            "VariantsModel.compare_first",
            "VariantsModel.form_title",
            "VariantsModel.diff_rows",
            "component VariantRowView",
        ],
    ),
    (
        "ui/components/editor_inspector/tier_form_tab.slint",
        &["SliderModel.", "ManipulateModel.", "RelationModel."],
    ),
    (
        "ui/components/editor_inspector/tier_form_tab/angle_rows.slint",
        &["save_form", "TierCommit.save"],
    ),
    (
        "ui/components/editor_inspector/tier_form_tab/meets_rows.slint",
        &["save_form", "TierCommit.save"],
    ),
    (
        "ui/components/editor_inspector/tier_form_details.slint",
        &["save_form", "TierCommit.save"],
    ),
    ("src/gui/render/render_body_color/tests.rs", &["#[test]"]),
    ("src/settings/persist/tests.rs", &["#[test]"]),
    ("src/settings/store/tests.rs", &["#[test]"]),
];

/// The words of `words` that stand in the shipped code of `source`, one breach each.
fn strays(source: &SourceText, words: &[&str]) -> Vec<Breach> {
    hits("SPLIT_TOPIC", source, words)
}

/// The file at `path`, without its test items when it is a shipped module.
fn shipped(path: &str) -> SourceText {
    let source = app_source::source(path);
    let tests = Path::new(path)
        .file_name()
        .is_some_and(|name| name == "tests.rs");
    if path.starts_with("src/") && !tests {
        source.without_test_items(&["ui-harness"])
    } else {
        source
    }
}

#[test]
fn a_topic_with_a_file_of_its_own_stays_out_of_the_root() {
    struct Sample {
        path: &'static str,
        text: &'static str,
        words: &'static [&'static str],
        found: usize,
    }
    let sample = |path, text, words, found| Sample {
        path,
        text,
        words,
        found,
    };
    let samples = [
        sample("a.rs", "fn card_text() {}", &["fn card_text"], 1),
        sample("a.rs", "// fn card_text", &["fn card_text"], 0),
        sample(
            "a.rs",
            "const A: &str = \"fn card_text\";",
            &["fn card_text"],
            0,
        ),
        sample(
            "a.rs",
            "fn card_text() {} fn steps() {}",
            &["fn card_text", "fn steps"],
            2,
        ),
        sample(
            "a.slint",
            "component A { x: SliderModel.angle; }",
            &["SliderModel."],
            1,
        ),
        sample("a.rs", "fn a() {}", &[], 0),
    ];
    for case in samples {
        let source = SourceText::new(case.path, case.text).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(
            strays(&source, case.words).len(),
            case.found,
            "{}",
            case.text
        );
    }

    let breaches: Vec<Breach> = APART
        .iter()
        .flat_map(|&(path, words)| strays(&shipped(path), words))
        .collect();
    assert_eq!(breaches, [] as [Breach; 0]);
}
