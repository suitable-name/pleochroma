//! Viewport tests: the raster pipeline on a template design, picking, and the gestures
//! end to end (tap, orbit, pinch, handle drag, slice).

use std::{sync::Arc, time::Duration};

use pleochroma_cut_core::{FreshDesignSpec, MaterialSelection, PreformSpec};
use pleochroma_editor::EditorSession;
use pleochroma_solid::preview::{ViewMode as PipelineMode, view::SOLID_MIN_ASPECT};

use super::{
    Env, JobInputs, Outcome, Pointer, ViewMode, ViewportState,
    frame::{self, FrameKind, RasterWorker},
    gesture::Button,
};

/// The view size every rig starts with (the gesture and slice tests in the sibling files use it).
pub(super) const VIEW: (f32, f32) = (320.0, 200.0);

fn template_session(index: i32) -> EditorSession {
    EditorSession::from_template(
        FreshDesignSpec {
            gear_teeth: 96,
            symmetry_order: 8,
            mirror: true,
            material: MaterialSelection::none(),
            preform: PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        },
        index,
    )
}

/// A viewport, a session and a selection, the way the app holds them.
pub(super) struct Rig {
    pub(super) viewport: ViewportState,
    pub(super) session: EditorSession,
    pub(super) selected: Option<usize>,
    now: Duration,
}

impl Rig {
    pub(super) fn new() -> Self {
        let mut viewport = ViewportState::default();
        viewport.set_view(VIEW.0, VIEW.1, 1.0, false);
        Self {
            viewport,
            session: template_session(1),
            selected: None,
            now: Duration::from_secs(1),
        }
    }

    pub(super) fn inputs(&self) -> JobInputs {
        JobInputs {
            design: Arc::new(self.session.design.clone()),
            generation: self.session.current_generation(),
            solved: Some(self.session.design.solve().expect("the template solves")),
            selected_tier: self.selected,
            multi_selected: self.session.multi_selected.clone(),
            high_contrast: false,
        }
    }

    /// Plans and draws the current state on a fresh worker and lands the frame.
    pub(super) fn render(&mut self) {
        let job = self.viewport.job(1, self.inputs());
        let frame = frame::render(&job).expect("a frame");
        assert_eq!(frame.kind, FrameKind::Image);
        self.viewport.land(frame);
    }

    pub(super) fn step(
        &mut self,
        action: impl FnOnce(&mut ViewportState, &mut Env<'_>) -> Outcome,
    ) -> Outcome {
        let mut env = Env {
            session: &mut self.session,
            selected_tier: &mut self.selected,
            now: self.now,
        };
        action(&mut self.viewport, &mut env)
    }

    pub(super) fn advance(&mut self, millis: u64) {
        self.now += Duration::from_millis(millis);
    }

    pub(super) fn pointer(&mut self, event: Pointer) -> Outcome {
        self.step(|viewport, env| viewport.pointer(event, env))
    }

    pub(super) fn tap(&mut self, x: f32, y: f32) -> Outcome {
        self.pointer(Pointer::Down {
            finger: 1,
            button: Button::Left,
            x,
            y,
        });
        self.advance(80);
        self.pointer(Pointer::Up { finger: 1, x, y })
    }

    /// The index of a tier on the crown with a free angle.
    pub(super) fn crown_tier(&self) -> usize {
        self.session
            .design
            .tiers
            .iter()
            .position(|tier| tier.angle_deg > 20.0 && tier.angle_deg < 60.0)
            .expect("the template has a crown tier")
    }
}

/// The height of the caption ink of a 800 x 800 three-panel Diagram picture drawn for display
/// scale factor `scale`: the rows of non-background pixels below the panels.
fn caption_ink_height(scale: f32) -> u32 {
    let rig = Rig::new();
    rig.viewport.note_scale_factor(scale);
    let mut job = rig.viewport.job(1, rig.inputs());
    assert!(
        (job.display_scale - scale).abs() < 1e-6,
        "the job carries the display scale"
    );
    job.mode = ViewMode::Diagram;
    job.enlarged_panel = -1;
    job.size = (800, 800);
    let frame = frame::render(&job).expect("a frame");
    assert_eq!(frame.size, (800, 800));
    let at = |x: u32, y: u32| {
        let i = (y as usize * 800 + x as usize) * 4;
        [frame.rgba[i], frame.rgba[i + 1], frame.rgba[i + 2]]
    };
    let background = at(0, 799);
    // Only the crown caption's own rectangle (the layout's, one source with the drawing pass)
    // counts: the panel pictures are out of the measure, whatever the scale does to them.
    let crown = frame
        .diagram
        .as_ref()
        .expect("the diagram's layout")
        .layout
        .panels
        .iter()
        .find(|panel| panel.kind == pleochroma_solid::diagram2d::PanelKind::Crown)
        .expect("a crown panel");
    let (left, top, right, bottom) = crown.caption;
    let (left, top) = (left.max(0).cast_unsigned(), top.max(0).cast_unsigned());
    let (right, bottom) = (
        right.min(799).cast_unsigned(),
        bottom.min(799).cast_unsigned(),
    );
    let rows: Vec<u32> = (top..=bottom)
        .filter(|&y| (left..=right).any(|x| at(x, y) != background))
        .collect();
    assert!(!rows.is_empty(), "the captions are drawn at scale {scale}");
    rows.last().copied().unwrap_or(0) - rows.first().copied().unwrap_or(0) + 1
}

/// The text of the mobile picture follows the display scale factor of the job: at 2.0 the
/// capitals of the panel captions are twice as high as at 1.0 (within the anti-aliased edge).
///
/// Fails when the job drops the scale (the picture is drawn at 1.0 on every density).
#[test]
fn a_job_at_scale_2_draws_its_captions_twice_as_high() {
    let (one, two) = (caption_ink_height(1.0), caption_ink_height(2.0));
    assert!(one >= 7, "the capitals are never under 7 px: {one}");
    assert!(
        two.abs_diff(2 * one) <= 2,
        "scale 2.0 gave {two} rows, scale 1.0 gave {one}"
    );
}

#[test]
fn the_raster_size_follows_view_mode_and_caps() {
    let solid = frame::raster_size(ViewMode::Solid, false, (320.0, 200.0), 1.0, 1280);
    assert_eq!(solid, (320, 200));
    // A tall phone view is letterboxed to the minimum aspect.
    let tall = frame::raster_size(ViewMode::Solid, false, (400.0, 400.0), 1.0, 1280);
    assert_eq!(tall.0, 400);
    assert!(tall.1 < tall.0 && tall.0 as f32 / tall.1 as f32 >= SOLID_MIN_ASPECT - 0.02);
    // Density is honored up to 3x and the long edge is capped.
    let dense = frame::raster_size(ViewMode::Solid, false, (800.0, 500.0), 3.0, 1280);
    assert!(dense.0.max(dense.1) <= 1280);
    let phone = frame::raster_size(ViewMode::Solid, false, (390.0, 250.0), 3.0, 1280);
    assert_eq!(phone.0, 1170, "a 3x phone draws at device pixels");
    let tablet = frame::raster_size(ViewMode::Solid, false, (800.0, 500.0), 2.0, 1600);
    assert_eq!(tablet, (1600, 1000));
    // The diagram is drawn wide enough for its labels.
    let diagram = frame::raster_size(ViewMode::Diagram, false, (320.0, 200.0), 1.0, 1280);
    assert!(diagram.0 >= frame::DIAGRAM_MIN_WIDTH);
    let enlarged = frame::raster_size(ViewMode::Diagram, true, (320.0, 200.0), 1.0, 1280);
    assert!(enlarged.0 >= frame::DIAGRAM_MIN_WIDTH_ENLARGED && enlarged.0 < diagram.0);
}

#[test]
fn a_template_renders_a_frame_of_the_requested_size() {
    let mut rig = Rig::new();
    let job = rig.viewport.job(7, rig.inputs());
    assert_eq!(job.size, (320, 200));
    let frame = frame::render(&job).expect("a frame");
    assert_eq!(frame.kind, FrameKind::Image);
    assert_eq!(frame.token, 7);
    assert_eq!(frame.size, (320, 200));
    assert_eq!(frame.rgba.len(), 320 * 200 * 4);
    assert!(frame.has_solid);
    let first = &frame.rgba[0..4];
    assert!(
        frame.rgba.chunks(4).any(|pixel| pixel != first),
        "the picture is not one flat color"
    );
    let pick = frame
        .pick
        .as_ref()
        .expect("a solid frame has a pick buffer");
    assert_eq!((pick.width(), pick.height()), (320, 200));
    assert!(frame.masts.is_some());
    rig.viewport.land(frame);
    assert!(
        rig.viewport
            .frame
            .as_ref()
            .is_some_and(|f| f.rgba.is_empty())
    );
}

#[test]
fn a_design_too_big_to_solve_inline_waits_for_the_solve() {
    let rig = Rig::new();
    let mut inputs = rig.inputs();
    inputs.solved = None;
    let design = Arc::clone(&inputs.design);
    let inline = pleochroma_solid::preview::view::plans_without_solver(&design)
        || pleochroma_editor::solve_policy::should_solve_synchronously_for(
            pleochroma_editor::solve_policy::SolveCostEstimate::of(&design),
            None,
        );
    let job = rig.viewport.job(1, inputs);
    let frame = frame::render(&job).expect("a frame");
    if inline {
        assert_eq!(frame.kind, FrameKind::Image);
    } else {
        // The worker does not solve a big design on its own: the last picture stays up.
        assert_eq!(frame.kind, FrameKind::Waiting);
        assert_eq!(frame.rgba.len(), 0);
        assert_ne!(frame.status.len(), 0);
    }
}

#[test]
fn a_waiting_frame_only_updates_the_status() {
    let mut rig = Rig::new();
    rig.render();
    let shown = rig.viewport.frame.as_ref().map(|frame| frame.size);
    let mut inputs = rig.inputs();
    inputs.solved = None;
    let job = rig.viewport.job(9, inputs);
    let Some(frame) = frame::render(&job) else {
        panic!("a frame");
    };
    let waiting = frame.kind == FrameKind::Waiting;
    let status = frame.status.clone();
    rig.viewport.land(frame);
    if waiting {
        assert_eq!(rig.viewport.status, status);
        assert_eq!(rig.viewport.frame.as_ref().map(|f| f.size), shown);
    }
}

#[test]
fn the_centre_pixel_of_a_top_view_hits_the_table() {
    let mut rig = Rig::new();
    rig.viewport.set_standard_view(1);
    rig.render();
    let facet = rig
        .viewport
        .facet_at(VIEW.0 / 2.0, VIEW.1 / 2.0)
        .expect("a facet at the center");
    let tier = rig
        .viewport
        .tier_of_facet(facet)
        .expect("the facet belongs to a tier");
    assert!(
        rig.session.design.tiers[tier].angle_deg.abs() < 1e-9,
        "the table is the flat tier"
    );
}

#[test]
fn a_second_job_on_the_same_worker_only_reprojects() {
    let rig = Rig::new();
    let mut worker = RasterWorker::new();
    let mut frames = Vec::new();
    let first = rig.viewport.job(1, rig.inputs());
    worker.run(&first, &|| true, &mut |frame| frames.push(frame));
    let mut moved = ViewportState::default();
    moved.set_view(VIEW.0, VIEW.1, 1.0, false);
    moved.orbit(40.0, 10.0);
    let second = moved.job(2, rig.inputs());
    worker.run(&second, &|| true, &mut |frame| frames.push(frame));
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0].generation, frames[1].generation);
    assert_ne!(frames[0].rgba, frames[1].rgba, "the camera moved");
    // Nothing changed: no frame.
    worker.run(&second, &|| true, &mut |frame| frames.push(frame));
    assert_eq!(frames.len(), 2);
}

/// The inputs of the rig's design after one edit of the crown tier's angle.
fn edited_inputs(rig: &Rig) -> JobInputs {
    let mut inputs = rig.inputs();
    let mut design = (*inputs.design).clone();
    design.tiers[rig.crown_tier()].angle_deg += 1.0;
    inputs.solved = design.solve().ok();
    inputs.design = Arc::new(design);
    inputs.generation += 1;
    inputs
}

/// One edit is one plan and one frame: there is no follow-up pass behind a frame that is
/// held over, and a later orbit keeps the status and the held-over flag of the plan.
#[test]
fn an_edit_costs_one_frame_and_an_orbit_keeps_its_status() {
    let mut rig = Rig::new();
    let mut worker = RasterWorker::new();
    let mut frames = Vec::new();
    worker.run(&rig.viewport.job(1, rig.inputs()), &|| true, &mut |f| {
        frames.push(f);
    });
    assert_eq!(frames.len(), 1);

    worker.run(
        &rig.viewport.job(2, edited_inputs(&rig)),
        &|| true,
        &mut |f| {
            frames.push(f);
        },
    );
    assert_eq!(frames.len(), 2, "one edit, one frame: no second pass");
    let planned = frames.pop().expect("the edit's frame");

    rig.viewport.orbit(40.0, 10.0);
    worker.run(
        &rig.viewport.job(3, edited_inputs(&rig)),
        &|| true,
        &mut |f| {
            frames.push(f);
        },
    );
    let orbit = frames.pop().expect("the orbit's frame");
    assert_eq!(
        orbit.status, planned.status,
        "the status stays through an orbit"
    );
    assert_eq!(orbit.held_over, planned.held_over);
}

#[test]
fn a_superseded_job_is_skipped() {
    let rig = Rig::new();
    let mut worker = RasterWorker::new();
    let mut frames = Vec::new();
    let job = rig.viewport.job(1, rig.inputs());
    worker.run(&job, &|| false, &mut |frame| frames.push(frame));
    assert!(frames.is_empty());
}

#[test]
fn the_diagram_view_renders_a_wide_picture_and_picks() {
    let mut rig = Rig::new();
    rig.viewport.set_mode(ViewMode::Diagram);
    rig.render();
    let frame = rig.viewport.frame.as_ref().expect("a frame");
    assert_eq!(frame.shown, ViewMode::Diagram);
    assert_eq!(Some(frame.size), Some(rig.viewport.raster_size()));
    assert!(frame.diagram.is_some());
    assert!(frame.pick.is_none());
    // Some pixel of the diagram lies on a facet.
    let found = (0..200).step_by(4).any(|y| {
        (0..320)
            .step_by(4)
            .any(|x| rig.viewport.facet_at(x as f32, y as f32).is_some())
    });
    assert!(found, "the diagram has facets to pick");
}

/// Runs one Diagram job of `rig` on `worker` and returns the single frame it emits.
fn diagram_frame(rig: &Rig, worker: &mut RasterWorker, token: u64) -> frame::RasterFrame {
    let job = rig.viewport.job(token, rig.inputs());
    let mut frames = Vec::new();
    worker.run(&job, &|| true, &mut |frame| frames.push(frame));
    assert_eq!(frames.len(), 1, "one frame per changed job");
    frames.remove(0)
}

/// A font source whose fonts never open (a damaged font file).
fn damaged_fonts() -> Result<pleochroma_solid::text::Typesetter, pleochroma_solid::text::TextError>
{
    Err(pleochroma_solid::text::TextError::Font(
        "the font file is damaged".to_string(),
    ))
}

/// A Diagram picture whose fonts do not open
/// says so on the viewport's status line, with the reason.
///
/// Fails when the worker does not carry the font source into its pipeline, or the viewport drops
/// the frame's text sentence.
#[test]
fn a_font_that_does_not_open_shows_its_sentence_on_the_viewport_status() {
    let mut rig = Rig::new();
    rig.viewport.set_mode(ViewMode::Diagram);
    let mut worker = RasterWorker::new();
    worker.set_font_source(damaged_fonts);
    let frame = diagram_frame(&rig, &mut worker, 1);
    rig.viewport.land(frame);
    assert!(
        rig.viewport.status.contains("The labels cannot be drawn")
            && rig.viewport.status.contains("the font file is damaged"),
        "{:?}",
        rig.viewport.status
    );
    let mut healthy = RasterWorker::new();
    let frame = diagram_frame(&rig, &mut healthy, 2);
    rig.viewport.land(frame);
    assert!(
        !rig.viewport.status.contains("labels cannot be drawn"),
        "the built-in fonts open: {:?}",
        rig.viewport.status
    );
}

/// The replaced frame's diagram goes back to the worker, the diagram on screen never does,
/// and the frame after that is drawn into the first one's buffers.
#[test]
fn a_replaced_diagram_goes_back_to_the_worker_and_the_held_one_keeps_answering() {
    let mut rig = Rig::new();
    rig.viewport.set_mode(ViewMode::Diagram);
    let mut worker = RasterWorker::new();

    let first = diagram_frame(&rig, &mut worker, 1);
    let first_pick = first.diagram.as_ref().expect("a diagram").pick().as_ptr();
    rig.viewport.land(first);
    assert!(
        rig.viewport.take_spent_diagram().is_none(),
        "the diagram on screen is not spent"
    );

    rig.viewport.orbit(40.0, 10.0);
    let second = diagram_frame(&rig, &mut worker, 2);
    let second_pick = second.diagram.as_ref().expect("a diagram").pick().as_ptr();
    assert_ne!(second_pick, first_pick, "the first is still held");
    rig.viewport.land(second);

    // The held frame still answers.
    let held = rig.viewport.frame.as_ref().and_then(|f| f.diagram.as_ref());
    let held = held.expect("the second frame is held");
    assert_eq!(held.pick().as_ptr(), second_pick);
    assert!(held.panel_at(10, 10).is_some());
    assert!(
        // The picture is raster-sized (wide), not the 320 x 200 view: scan all of it.
        (0..held.height()).any(|y| (0..held.width()).any(|x| held.pick_at(x, y).is_some())),
        "the held diagram has facets to pick"
    );

    let spent = rig
        .viewport
        .take_spent_diagram()
        .expect("the first is spent");
    assert_eq!(spent.pick().as_ptr(), first_pick);
    assert!(rig.viewport.take_spent_diagram().is_none(), "taken once");
    worker.recycle_diagram(spent);

    rig.viewport.orbit(40.0, 10.0);
    let third = diagram_frame(&rig, &mut worker, 3);
    assert_eq!(
        third.diagram.as_ref().expect("a diagram").pick().as_ptr(),
        first_pick,
        "the handed-back diagram's buffer was reused"
    );
}

/// The replaced Solid frame's pick buffer goes back to the worker,
/// the one on screen never does, and the frame after that fills the first one's allocation.
///
/// Fails while the viewport drops the replaced frame's pick buffer (every Solid frame then
/// allocates a new one).
#[test]
fn a_replaced_solid_pick_buffer_goes_back_to_the_worker() {
    let mut rig = Rig::new();
    rig.viewport.set_mode(ViewMode::Solid);
    let mut worker = RasterWorker::new();
    let pick_of = |frame: &frame::RasterFrame| {
        frame
            .pick
            .as_ref()
            .expect("a solid pick buffer")
            .pick()
            .as_ptr()
    };

    let first = diagram_frame(&rig, &mut worker, 1);
    let first_pick = pick_of(&first);
    rig.viewport.land(first);
    assert!(
        rig.viewport.take_spent_pick().is_none(),
        "the one on screen is not spent"
    );

    rig.viewport.orbit(40.0, 10.0);
    let second = diagram_frame(&rig, &mut worker, 2);
    assert_ne!(pick_of(&second), first_pick, "the first is still held");
    rig.viewport.land(second);

    let spent = rig.viewport.take_spent_pick().expect("the first is spent");
    assert_eq!(spent.pick().as_ptr(), first_pick);
    assert!(rig.viewport.take_spent_pick().is_none(), "taken once");
    worker.recycle_pick(spent);

    rig.viewport.orbit(40.0, 10.0);
    let third = diagram_frame(&rig, &mut worker, 3);
    assert_eq!(
        pick_of(&third),
        first_pick,
        "the handed-back buffer was filled again"
    );
}

/// The outbox is one slot: a second spent diagram before the first was taken replaces it.
#[test]
fn the_spent_diagram_slot_never_grows() {
    let mut rig = Rig::new();
    rig.viewport.set_mode(ViewMode::Diagram);
    let mut worker = RasterWorker::new();
    let mut picks = Vec::new();
    for token in 1..=3 {
        rig.viewport.orbit(20.0, 5.0);
        let frame = diagram_frame(&rig, &mut worker, token);
        picks.push(frame.diagram.as_ref().expect("a diagram").pick().as_ptr());
        rig.viewport.land(frame);
    }
    let spent = rig.viewport.take_spent_diagram().expect("one is spent");
    assert_eq!(
        spent.pick().as_ptr(),
        picks[1],
        "the newer spent diagram won"
    );
    assert!(rig.viewport.take_spent_diagram().is_none());
    let held = rig.viewport.frame.as_ref().and_then(|f| f.diagram.as_ref());
    assert_eq!(held.expect("held").pick().as_ptr(), picks[2]);
}

fn key_of(rig: &Rig, solved: bool) -> super::FrameKey {
    rig.viewport.frame_key(
        rig.session.current_generation(),
        solved,
        rig.selected,
        &rig.session.multi_selected,
    )
}

#[test]
fn the_frame_key_tracks_what_the_picture_depends_on() {
    let mut rig = Rig::new();
    let key = key_of(&rig, false);
    assert_eq!(key, key_of(&rig, false));
    assert_ne!(
        key,
        key_of(&rig, true),
        "a landed solve needs a new picture"
    );
    rig.viewport.orbit(10.0, 0.0);
    let orbited = key_of(&rig, false);
    assert_ne!(key, orbited);
    rig.viewport.set_mode(ViewMode::Diagram);
    assert_ne!(orbited, key_of(&rig, false));
    rig.viewport.set_view(500.0, 300.0, 1.0, false);
    let resized = key_of(&rig, false);
    rig.selected = Some(0);
    assert_ne!(resized, key_of(&rig, false));
}

#[test]
fn camera_pills_reset_the_pan() {
    let mut vp = ViewportState::default();
    vp.set_view(VIEW.0, VIEW.1, 1.0, false);
    vp.solid_view = vp.solid_view.panned(30.0, 10.0);
    vp.set_standard_view(1);
    assert_eq!(vp.solid_view, super::ViewTransform::IDENTITY);
    assert!((vp.camera.pitch - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    vp.set_standard_view(super::RESET_VIEW);
    assert_eq!(vp.camera, super::RESET_POSE);
}

#[test]
fn view_mode_indices_round_trip() {
    assert_eq!(
        ViewMode::from_index(ViewMode::Diagram.index()),
        ViewMode::Diagram
    );
    assert_eq!(
        ViewMode::from_index(ViewMode::Solid.index()),
        ViewMode::Solid
    );
    assert_eq!(ViewMode::from_index(7), ViewMode::Solid);
    assert_eq!(ViewMode::Solid.pipeline_mode(), PipelineMode::Solid);
    assert_eq!(ViewMode::Diagram.pipeline_mode(), PipelineMode::Diagram);
    // The Render mode is the third segment and shares the Solid raster.
    assert_eq!(
        ViewMode::from_index(ViewMode::Render.index()),
        ViewMode::Render
    );
    assert_eq!(ViewMode::Render.index(), 2);
    assert_eq!(ViewMode::Render.pipeline_mode(), PipelineMode::Solid);
    assert_eq!(ViewMode::Render.raster_mode(), ViewMode::Solid);
    assert_eq!(ViewMode::Diagram.raster_mode(), ViewMode::Diagram);
    assert!(ViewMode::Render.is_render() && !ViewMode::Solid.is_render());
}

#[test]
fn the_render_mode_draws_the_solid_raster_size() {
    let solid = frame::raster_size(ViewMode::Solid, false, (390.0, 250.0), 3.0, 1280);
    let render = frame::raster_size(ViewMode::Render, false, (390.0, 250.0), 3.0, 1280);
    assert_eq!(solid, render);
}

#[test]
fn a_late_scale_factor_changes_the_raster_size() {
    let mut vp = ViewportState::default();
    vp.set_view(390.0, 250.0, 1.0, true);
    assert_eq!(vp.raster_size().0, 390);
    // The window reports its real scale after the first layout.
    assert!(vp.note_scale_factor(3.0));
    assert_eq!(
        vp.raster_size().0,
        1170,
        "a 3x phone draws at device pixels"
    );
    assert!(
        !vp.note_scale_factor(3.0),
        "an unchanged scale changes nothing"
    );
    // A nonsense scale reads as 1.
    assert!(vp.note_scale_factor(f32::NAN));
    assert_eq!(vp.raster_size().0, 390);
}

#[test]
fn taps_select_nothing_in_the_render_mode_and_two_fingers_do_not_pan() {
    let mut rig = Rig::new();
    rig.render();
    let tier = rig.crown_tier();
    rig.selected = Some(tier);
    rig.viewport.set_mode(ViewMode::Render);
    let outcome = rig.tap(160.0, 100.0);
    assert_eq!(outcome.select, None);
    assert_eq!(rig.selected, Some(tier), "the selection is left alone");
    let before = rig.viewport.solid_view;
    rig.viewport.pan(30.0, 20.0);
    assert_eq!(rig.viewport.solid_view, before);
    // The camera still moves.
    let camera = rig.viewport.camera;
    rig.viewport.orbit(40.0, 10.0);
    assert_ne!(rig.viewport.camera, camera);
    // No handles are drawn over the render.
    assert!(!rig.viewport.handle_overlay(rig.selected).visible);
}

#[test]
fn handle_scale_follows_the_settings() {
    let vp = ViewportState::default();
    vp.set_options(true, true, true, 1280);
    assert!((vp.options.get().handle_scale - super::LARGE_HANDLE_SCALE_COMPACT).abs() < 1e-6);
    vp.set_options(true, false, false, 960);
    assert!((vp.options.get().handle_scale - super::LARGE_HANDLE_SCALE).abs() < 1e-6);
    assert!(!vp.options.get().snap);
    assert_eq!(vp.options.get().max_edge, 960);
    vp.set_options(false, true, true, 1280);
    assert!((vp.options.get().handle_scale - 1.0).abs() < 1e-6);
}

#[test]
fn the_raster_cap_follows_the_window_class_and_battery_saver() {
    assert_eq!(frame::max_edge_for(true, false), 1280);
    assert_eq!(frame::max_edge_for(false, false), 1600);
    assert_eq!(frame::max_edge_for(true, true), 960);
    assert_eq!(frame::max_edge_for(false, true), 960);
}

#[test]
fn a_lower_raster_cap_shrinks_the_raster() {
    let mut vp = ViewportState::default();
    vp.set_view(1200.0, 800.0, 2.0, false);
    let full = vp.raster_size();
    vp.set_options(false, false, true, 640);
    let capped = vp.raster_size();
    assert!(capped.0.max(capped.1) <= 640);
    assert!(full.0.max(full.1) > capped.0.max(capped.1));
}

fn zoomed_view() -> super::ViewTransform {
    super::ViewTransform {
        zoom: 3.0,
        pan_x: 12.0,
        pan_y: -8.0,
    }
}

#[test]
fn a_compact_window_always_draws_one_diagram_panel() {
    let vp = ViewportState::default();
    vp.set_options(false, false, true, 1280);
    assert_eq!(vp.panel(), -1, "a wide window draws all three panels");
    assert!(!vp.options.get().single_panel);
    vp.set_options(false, true, true, 1280);
    assert_eq!(vp.panel(), 0, "a compact window starts on the Crown");
    assert!(vp.options.get().single_panel);
}

#[test]
fn set_diagram_panel_accepts_only_the_three_panels() {
    let mut vp = ViewportState::default();
    vp.set_options(false, true, true, 1280);
    assert!(!vp.set_diagram_panel(-1));
    assert!(!vp.set_diagram_panel(3));
    assert_eq!(vp.panel(), 0);
    assert!(!vp.set_diagram_panel(0), "the Crown is already drawn");
    assert!(vp.set_diagram_panel(2));
    assert_eq!(vp.panel(), 2);
    assert!(!vp.set_diagram_panel(2), "the same panel changes nothing");
    assert!(vp.set_diagram_panel(1));
    assert_eq!(vp.panel(), 1);
}

#[test]
fn set_diagram_panel_resets_the_pan_and_closes_the_info_card() {
    let mut vp = ViewportState::default();
    vp.set_options(false, true, true, 1280);
    vp.diagram_view = zoomed_view();
    vp.info = Some("facet".to_owned());
    vp.info_facet = Some(4);
    let revision = vp.revision;
    assert!(vp.set_diagram_panel(1));
    assert_eq!(vp.diagram_view, super::ViewTransform::IDENTITY);
    assert!(vp.info.is_none());
    assert!(vp.info_facet.is_none());
    assert!(vp.revision > revision, "the picture owes a new job");
    // A refused panel leaves the card and the pan alone.
    vp.diagram_view = zoomed_view();
    vp.info = Some("facet".to_owned());
    assert!(!vp.set_diagram_panel(7));
    assert_eq!(vp.diagram_view, zoomed_view());
    assert!(vp.info.is_some());
}

#[test]
fn a_double_tap_on_a_compact_diagram_fits_without_enlarging() {
    let mut vp = ViewportState::default();
    vp.set_options(false, true, true, 1280);
    vp.set_mode(ViewMode::Diagram);
    assert!(vp.set_diagram_panel(2));
    vp.diagram_view = zoomed_view();
    vp.double_tap(100.0, 100.0);
    assert_eq!(vp.diagram_view, super::ViewTransform::IDENTITY);
    assert_eq!(vp.panel(), 2, "the chosen panel stays");
    vp.double_tap(100.0, 100.0);
    assert_eq!(vp.panel(), 2, "a second double tap does not toggle it away");
}

#[test]
fn a_double_tap_on_a_compact_diagram_with_no_choice_stays_on_the_crown() {
    let mut vp = ViewportState::default();
    vp.set_options(false, true, true, 1280);
    vp.set_mode(ViewMode::Diagram);
    vp.double_tap(10.0, 10.0);
    assert_eq!(vp.panel(), 0);
}

#[test]
fn a_double_tap_on_a_wide_diagram_restores_an_enlarged_panel() {
    let mut vp = ViewportState::default();
    vp.set_options(false, false, true, 1280);
    vp.set_mode(ViewMode::Diagram);
    vp.enlarged_panel = 1;
    vp.diagram_view = zoomed_view();
    vp.double_tap(100.0, 100.0);
    assert_eq!(vp.panel(), -1, "the three panels are back");
    assert_eq!(vp.diagram_view, super::ViewTransform::IDENTITY);
    // With no picture there is no panel under the tap to enlarge.
    vp.double_tap(100.0, 100.0);
    assert_eq!(vp.panel(), -1);
}
