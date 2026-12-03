//! The walk of the Explore Paths lesson, and the premises it states about its design.

use super::{RICH, Sim, act, events, guide_named, read, template_session, walk};
use crate::{
    explore_view::{
        form::{RunForm, RunSize},
        text::{tried_line, tried_rows},
    },
    guide::{Group, StartingState},
    material_lookup::{EditorMaterialLookup, resolved_gem_material, sized_material_for_optimize},
    optimize_view::default_optimize_material_ri,
    solve_policy::design_to_gpu_planes_from_solved,
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    Design,
    explore::{ExploreHooks, ExploreResult, explore_design_with},
};

/// The id of the lesson.
const LESSON: &str = "optimizing-explore-paths";

#[test]
fn the_explore_paths_lesson_can_be_played() {
    walk(
        LESSON,
        vec![
            // Look at the stone face up.
            read(),
            act(|sim| sim.raise(events::PATHS_SENSED)),
            act(|sim| sim.raise(events::PATHS_FINISHED)),
            act(|sim| sim.raise(events::PATHS_PREVIEWED)),
            // Read the chips, open More, go back to All Paths.
            read(),
            act(|sim| sim.raise(events::PATHS_APPLIED)),
        ],
    );
}

#[test]
fn the_lesson_starts_from_the_rich_teaching_design() {
    let guide = guide_named(LESSON);
    assert_eq!(guide.starting_state, StartingState::Template(RICH));
    let sim = Sim::start(&guide.starting_state);
    // Few tiers keep a Quick run short: fewer than the Standard Round Brilliant's eight.
    let tiers = sim.session.design.tiers.len();
    assert!(
        (1..8).contains(&tiers),
        "the lesson design has {tiers} tiers"
    );
}

#[test]
fn every_step_keeps_the_advanced_tools_and_undo_open() {
    let guide = guide_named(LESSON);
    for step in &guide.steps {
        assert!(
            step.allow.contains(&Group::Advanced) && step.allow.contains(&Group::History),
            "{:?} locks the Paths controls or Undo",
            step.title
        );
    }
}

#[test]
fn the_lesson_names_its_design_in_general_words_only() {
    let guide = guide_named(LESSON);
    for step in &guide.steps {
        let texts = [&step.title, &step.intro, &step.check, &step.why];
        for text in texts.into_iter().chain(&step.actions) {
            assert!(
                !text.contains("Pentalume") && !text.contains("Rich Teaching"),
                "{:?} names a design: {text:?}",
                step.title
            );
        }
    }
}

#[test]
fn each_step_waits_for_its_event_and_the_two_reading_steps_for_next() {
    let guide = guide_named(LESSON);
    assert_eq!(guide.steps.len(), 6);
    let waits: Vec<Vec<&str>> = guide.steps.iter().map(|step| step.goal.events()).collect();
    assert_eq!(
        waits,
        [
            vec![],
            vec![events::PATHS_SENSED],
            vec![events::PATHS_FINISHED],
            vec![events::PATHS_PREVIEWED],
            vec![],
            vec![events::PATHS_APPLIED],
        ]
    );
    let targets: Vec<&str> = guide
        .steps
        .iter()
        .map(|step| step.highlight_target.as_str())
        .collect();
    assert_eq!(
        targets,
        [
            "",
            "paths_mode",
            "paths_explore_button",
            "paths_gallery",
            "paths_gallery",
            "paths_gallery",
        ]
    );
}

/// The design the lesson starts from: the Rich Teaching Design, as the guide's start plan builds it.
fn lesson_design() -> Design {
    template_session(RICH).design
}

/// The material the desktop rates a run in when the design names none.
///
/// The same steps as `start_run` and `sized_material` in the app's Design Paths code: the design's
/// own refractive index fills the selection, the selection resolves with no custom materials, and
/// the material is sized for the solved planes, as Optimize sizes it.
fn app_material(design: &Design) -> GemMaterial {
    let custom: Vec<GemMaterial> = Vec::new();
    let mut selection = design.material.clone();
    let _ = default_optimize_material_ri(design, &mut selection, &custom);
    let gem = resolved_gem_material(&selection, &EditorMaterialLookup::new(&custom));
    let solved = design.solve().expect("the lesson design solves");
    let planes = design_to_gpu_planes_from_solved(design, &solved);
    sized_material_for_optimize(gem, design, &planes)
}

/// One run at `size`, with the form at its defaults (seed, rating range, options), on this thread:
/// no cancel, no progress, the local scorer.
fn run_at(size: RunSize, design: &Design, material: &GemMaterial) -> ExploreResult {
    let form = RunForm::new(size);
    explore_design_with(
        design,
        material,
        &form.config(),
        &form.options(),
        &[],
        &ExploreHooks::none(),
    )
}

/// What a run tried: the summary line, then one line per move family.
fn tried_text(result: &ExploreResult) -> String {
    let mut lines = vec![tried_line(result)];
    lines.extend(
        tried_rows(&result.tried)
            .iter()
            .map(|row| format!("  {}: {}", row.family, row.text)),
    );
    lines.join("\n")
}

/// The weaknesses the base fired, with their kinds and severities.
fn weaknesses_text(result: &ExploreResult) -> String {
    let lines: Vec<String> = result
        .weaknesses
        .iter()
        .map(|weakness| {
            format!(
                "  {:?} ({:?}) severity {:.3}",
                weakness.kind, weakness.region, weakness.severity
            )
        })
        .collect();
    if lines.is_empty() {
        "  none".to_owned()
    } else {
        lines.join("\n")
    }
}

/// The message of a Quick run without a path: everything needed to act, and the Standard run.
fn no_path_message(design: &Design, material: &GemMaterial, quick: &ExploreResult) -> String {
    let standard = run_at(RunSize::Standard, design, material);
    [
        "the Quick run on the lesson design found no path.".to_owned(),
        "weaknesses the base fired:".to_owned(),
        weaknesses_text(quick),
        "Quick tried:".to_owned(),
        tried_text(quick),
        format!(
            "the Standard run found {} paths and tried:",
            standard.paths.len()
        ),
        tried_text(&standard),
        "the lesson Explore Paths needs a path here: pick another design or size for the lesson, or calibrate".to_owned(),
    ]
    .join("\n")
}

/// A Quick run on the lesson design gives at least one path, so the lesson's "first card" exists.
///
/// This is a real search, the same kind as the Quick runs of `explore/tests/golden.rs` (five of
/// them, one per fixture, each run once and shared) and `explore/tests/search.rs` (a Quick run cut
/// down to two seeds, two families and one lane). Those keep their runs short by sharing one run per
/// test file; this test runs once and, unlike `search.rs`, keeps the form's own size and lanes, as
/// the golden runs do. The repo records no measured time for them. The search is deterministic
/// (fixed seed, results by index) and writes no file. Only a failure runs the Standard size too.
#[test]
fn the_lesson_design_gives_a_quick_run_a_path() {
    let design = lesson_design();
    let material = app_material(&design);
    let quick = run_at(RunSize::Quick, &design, &material);
    assert_ne!(
        quick.paths.len(),
        0,
        "{}",
        no_path_message(&design, &material, &quick)
    );
}
