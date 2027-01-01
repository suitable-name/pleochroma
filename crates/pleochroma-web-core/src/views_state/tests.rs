use super::*;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};
use pleochroma_solid::preview::{
    camera::RESET_POSE,
    view::{ReplanBasis, ReplanInputs, plan_job},
};
use std::sync::Arc;

fn tier(name: &str, angle_deg: f64, indices: &[f64], mast: f64) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: indices.to_vec(),
        constraint: MeetConstraint::ScaleReference(mast),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// A pinned round brilliant, every tier a scale reference, so it plans without a solver.
fn pinned_design() -> Design {
    const GIRDLE: [f64; 16] = [
        0.0, 6.0, 12.0, 18.0, 24.0, 30.0, 36.0, 42.0, 48.0, 54.0, 60.0, 66.0, 72.0, 78.0, 84.0,
        90.0,
    ];
    const BREAK: [f64; 16] = [
        95.0, 1.0, 11.0, 13.0, 23.0, 25.0, 35.0, 37.0, 47.0, 49.0, 59.0, 61.0, 71.0, 73.0, 83.0,
        85.0,
    ];
    const MAIN: [f64; 8] = [0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0];
    const STAR: [f64; 8] = [6.0, 18.0, 30.0, 42.0, 54.0, 66.0, 78.0, 90.0];
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            gemcad_version: "GemCad 5.0".to_string(),
            gear_teeth: 96,
            gear_index_offset: 0.0,
            symmetry_order: 8,
            mirror: true,
            refractive_index: 1.54,
            headers: Vec::new(),
            footnotes: Vec::new(),
        },
        vec![
            tier("Table", 0.0, &[], 0.32),
            tier("Star", 15.0, &STAR, 0.45),
            tier("Crown Main", 34.5, &MAIN, 0.59),
            tier("Upper Girdle", 41.0, &BREAK, 0.67),
            tier("Girdle", 90.0, &GIRDLE, 1.0),
            tier("Pavilion Main", -41.0, &MAIN, 0.67),
            tier("Lower Girdle", -42.5, &BREAK, 0.68),
            tier("Culet", -0.0, &[], 0.88),
        ],
    )
}

/// The next Diagram frame of `pipeline`.
fn next_diagram(pipeline: &mut PreviewPipeline) -> DiagramFrame {
    let job = plan_job(ReplanInputs {
        design: Arc::new(pinned_design()),
        generation: 1,
        basis: ReplanBasis::FullSolve,
        camera: RESET_POSE,
        size: (360, 180),
        selected_tier: None,
        custom_materials: &[],
        view_mode: ViewMode::Diagram,
        tint_preform: true,
        enlarged_panel: None,
        cut_steps: None,
    });
    pipeline
        .replan(job)
        .expect("planned")
        .diagram
        .expect("the pinned stone closes")
}

/// A font source whose fonts never open (a damaged font file).
fn damaged_fonts() -> Result<pleochroma_solid::text::Typesetter, pleochroma_solid::text::TextError>
{
    Err(pleochroma_solid::text::TextError::Font(
        "the font file is damaged".to_string(),
    ))
}

/// The status line of the next Diagram frame of `pipeline`, the string the web app shows.
fn diagram_status(pipeline: &mut PreviewPipeline) -> String {
    let job = plan_job(ReplanInputs {
        design: Arc::new(pinned_design()),
        generation: 1,
        basis: ReplanBasis::FullSolve,
        camera: RESET_POSE,
        size: (360, 180),
        selected_tier: None,
        custom_materials: &[],
        view_mode: ViewMode::Diagram,
        tint_preform: true,
        enlarged_panel: None,
        cut_steps: None,
    });
    pipeline.replan(job).expect("planned").status
}

/// A Diagram frame whose fonts do not open
/// carries the text sentence, with the reason, in the status the web views show; the built-in
/// fonts leave the status without it.
///
/// Fails when the pipeline ignores the carried font source or the status drops the sentence.
#[test]
fn a_font_that_does_not_open_shows_its_sentence_in_the_views_status() {
    let mut pipeline = PreviewPipeline::new();
    pipeline.set_font_source(damaged_fonts);
    let status = diagram_status(&mut pipeline);
    assert!(
        status.contains("The labels cannot be drawn")
            && status.contains("the font file is damaged"),
        "{status:?}"
    );
    let healthy = diagram_status(&mut PreviewPipeline::new());
    assert!(!healthy.contains("labels cannot be drawn"), "{healthy:?}");
}

/// A newer frame replaces the held Diagram and hands the old one back: the frame after that is
/// drawn into the old one's buffer. The held frame keeps answering meanwhile.
///
/// Fails when the replaced frame is dropped instead of handed back (the third frame then gets a
/// fresh buffer), or when the held frame is handed back too early.
#[test]
fn a_replaced_diagram_goes_back_to_the_pipeline_and_the_held_one_keeps_answering() {
    let mut pipeline = PreviewPipeline::new();
    let mut held = None;
    let first = next_diagram(&mut pipeline);
    let first_color = first.color().as_ptr();
    keep_diagram(&mut pipeline, &mut held, Some(first));

    let second = next_diagram(&mut pipeline);
    assert_ne!(
        second.color().as_ptr(),
        first_color,
        "the first is still held"
    );
    let expected = second.pick().to_vec();
    keep_diagram(&mut pipeline, &mut held, Some(second));

    let shown = held.as_ref().expect("the second frame is held");
    assert_eq!(
        shown.pick(),
        expected.as_slice(),
        "the held frame is intact"
    );
    assert!(shown.panel_at(120, 90).is_some());
    assert!((0..180).any(|y| (0..360).any(|x| shown.pick_at(x, y).is_some())));

    let third = next_diagram(&mut pipeline);
    assert_eq!(
        third.color().as_ptr(),
        first_color,
        "the replaced first frame's buffer was handed back and reused"
    );
}

/// A newer Solid pick buffer replaces the held one and hands the
/// old one back, so the next Solid frame fills its allocation; the held buffer keeps answering.
///
/// Fails when the replaced pick buffer is dropped instead of handed back.
#[test]
fn a_replaced_solid_pick_buffer_goes_back_to_the_pipeline() {
    let mut pipeline = PreviewPipeline::new();
    let mut held = None;
    let first = solid_pick(&mut pipeline, 1);
    let first_pointer = first.pick().as_ptr();
    keep_pick(&mut pipeline, &mut held, first);
    let second = solid_pick(&mut pipeline, 2);
    assert_ne!(
        second.pick().as_ptr(),
        first_pointer,
        "the first is still held"
    );
    let expected = second.pick().to_vec();
    keep_pick(&mut pipeline, &mut held, second);
    let shown = held.as_ref().expect("the second buffer is held");
    assert_eq!(
        shown.pick(),
        expected.as_slice(),
        "the held buffer is intact"
    );
    let third = solid_pick(&mut pipeline, 3);
    assert_eq!(
        third.pick().as_ptr(),
        first_pointer,
        "the replaced first buffer was handed back and filled again"
    );
}

/// The pick buffer of the next Solid frame of `pipeline` (generation `generation`).
fn solid_pick(pipeline: &mut PreviewPipeline, generation: u64) -> PickBuffer {
    let job = plan_job(ReplanInputs {
        design: Arc::new(pinned_design()),
        generation,
        basis: ReplanBasis::FullSolve,
        camera: RESET_POSE,
        size: (64, 48),
        selected_tier: None,
        custom_materials: &[],
        view_mode: ViewMode::Solid,
        tint_preform: true,
        enlarged_panel: None,
        cut_steps: None,
    });
    pipeline.replan(job).expect("planned").pick
}

/// The header tabs: Solid (1) and Diagram (2) have a view mode, the Render tab and any other
/// tab have none.
#[test]
fn only_the_solid_and_diagram_tabs_have_a_view_mode() {
    assert_eq!(view_mode_for_tab(1), Some(ViewMode::Solid));
    assert_eq!(view_mode_for_tab(2), Some(ViewMode::Diagram));
    assert_eq!(view_mode_for_tab(0), None);
    assert_eq!(view_mode_for_tab(3), None);
}

/// A camera or size move is a reproject, a design or selection change is a replan.
#[test]
fn seen_tells_a_replan_from_a_reproject() {
    let before = Seen {
        generation: 1,
        solve: (None, None),
        selected_tier: None,
        multi_selected: std::collections::BTreeSet::new(),
        custom_materials: 0,
        tint_preform: true,
        tier_cutoff: -1,
        cut_steps: None,
        enlarged_panel: None,
        view_mode: ViewMode::Solid,
        camera: RESET_POSE,
        size: (10, 10),
        high_contrast: false,
    };
    let moved = Seen {
        size: (20, 10),
        ..before.clone()
    };
    assert!(moved.needs_reproject(&before) && !moved.needs_replan(&before));
    let edited = Seen {
        generation: 2,
        ..before.clone()
    };
    assert!(edited.needs_replan(&before) && !edited.needs_reproject(&before));
}

/// Switching High Contrast changes the Solid picture's style, which only a replan draws: a
/// change of `high_contrast` alone asks for a replan, not a reproject.
///
/// Fails when `needs_replan` stops comparing the theme flag.
#[test]
fn a_theme_change_replans() {
    let plain = Seen {
        generation: 1,
        solve: (None, None),
        selected_tier: None,
        multi_selected: std::collections::BTreeSet::new(),
        custom_materials: 0,
        tint_preform: true,
        tier_cutoff: -1,
        cut_steps: None,
        enlarged_panel: None,
        view_mode: ViewMode::Solid,
        camera: RESET_POSE,
        size: (10, 10),
        high_contrast: false,
    };
    let high = Seen {
        high_contrast: true,
        ..plain.clone()
    };
    assert!(
        high.needs_replan(&plain),
        "turning High Contrast on replans the frame in the new palette"
    );
    assert!(
        !high.needs_reproject(&plain),
        "the camera and size did not move"
    );
    assert!(
        plain.needs_replan(&high),
        "turning High Contrast off replans too"
    );
}

/// A Design Paths preview announces itself once: the rule the page's refresh calls on its
/// candidate returns `true` for the first shown frame and `false` for the frames after it.
///
/// Fails when the announcement repeats on later frames or the Paths preview stays quiet.
#[test]
fn a_paths_preview_announces_only_its_first_frame() {
    let notice = PreviewNotice::PathsPreviewed;
    let mut announced = false;
    assert!(notice.first_frame_raises(&mut announced));
    assert!(announced, "the frame counts as shown");
    assert!(!notice.first_frame_raises(&mut announced));
}

/// A Trials row preview is quiet: drawing its first frame and the frames after it never
/// raises `PATHS_PREVIEWED`.
///
/// Fails when a quiet candidate announces itself.
#[test]
fn a_trial_preview_never_raises_paths_previewed() {
    let notice = PreviewNotice::Quiet;
    let mut announced = false;
    assert!(!notice.first_frame_raises(&mut announced));
    assert!(!notice.first_frame_raises(&mut announced));
}
