//! Opt-in desktop captures of the same library design, across rig, paper and camera pose.

use crate::{
    ShotSpec,
    config::DEFAULT_RENDER_TIMEOUT_SECS,
    frame::rect_of,
    kit::{Sc, trace_running},
    nav::FVS,
    support::{app::{pump, wait_until}, driving},
};
use pleochroma::{
    optics::raytracer::{LightingPreset, metered_exposure},
    render_setup::Backdrop,
};
use pleochroma_cut::{
    BaselineModel, EditorModel, LibraryModel, MainWindow, PreferencesModel, SettingsModel,
    SolidPreviewModel, SolverState, VerdictModel, ViewportModel, gui,
    harness_routes::control::Control,
    harness_support::{self, optical_pose::{OpticalPass, displayed_optical_pass}},
};
use pleochroma_cut_test_support::screen_rect::Rect;
use slint::{ComponentHandle, LogicalPosition, Model, platform::{PointerEventButton, WindowEvent}};
use std::time::{Duration, Instant};
use uiprobe::{AccessibleRole, screenshot::Shot};

const SIZE: (u32, u32) = (640, 480);
const TAPS: u32 = 4;
const EXPOSURE: f32 = 1.0;
const FIELD_OF_VIEW: f32 = 42.0;
const RAY_ONLY: i32 = 4;
const SOLID_AND_RAY: i32 = 5;
const ANGLE_ERROR: f32 = 0.000_1;
const AXIS_ERROR: f32 = 0.000_002;
// Use the screenshot wait's minimum stable period for admitting a new scene.
const TRANSITION_HOLD: Duration = Duration::from_millis(1500);
const GRADING: &str = "Grading Tray (D65 Hemisphere + Head Shadow)";
const CONTRAST: &str = "Contrast View (ASET-Style)";

#[derive(Clone, Copy)]
enum Pose {
    Top,
    Tilt,
    Orbit,
}

impl Pose {
    const fn angles(self) -> [f32; 2] {
        // The independent targets for exact logical-pixel drags under the documented
        // 0.008 rad/pixel contract. These are about 40° and 55° off the table, respectively.
        match self {
            Self::Top => [0.0, std::f32::consts::FRAC_PI_2],
            Self::Tilt => [0.0, 0.874_796_3],
            Self::Orbit => [0.352, 0.610_796_3],
        }
    }
}

#[derive(Clone, Copy)]
struct Case {
    rig: LightingPreset,
    backdrop: Backdrop,
    pose: Pose,
}

impl Case {
    fn rig_label(self) -> &'static str {
        match self.rig {
            LightingPreset::IsoHemisphere => GRADING,
            LightingPreset::Aset => CONTRAST,
            _ => unreachable!("only the two viewer rigs are in the capture matrix"),
        }
    }

    fn backdrop_label(self) -> &'static str {
        match self.backdrop {
            Backdrop::AsLit => "As Lit",
            Backdrop::White => "White",
            _ => unreachable!("only the two comparison backdrops are in the capture matrix"),
        }
    }
}

macro_rules! optical_shots {
    ($( $name:ident => ($rig:ident, $paper:ident, $pose:ident) ),+ $(,)?) => {
        pub const OPTICAL_SHOTS: &[ShotSpec] = &[$(
            ShotSpec::new(stringify!($name), stringify!($name), $name),
        )+];

        $(
            fn $name(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
                capture(sc, Case {
                    rig: LightingPreset::$rig,
                    backdrop: Backdrop::$paper,
                    pose: Pose::$pose,
                })
            }
        )+
    };
}

optical_shots! {
    optical_fvs_grading_as_lit_top   => (IsoHemisphere, AsLit, Top),
    optical_fvs_grading_as_lit_tilt  => (IsoHemisphere, AsLit, Tilt),
    optical_fvs_grading_as_lit_orbit => (IsoHemisphere, AsLit, Orbit),
    optical_fvs_grading_white_top    => (IsoHemisphere, White, Top),
    optical_fvs_grading_white_tilt   => (IsoHemisphere, White, Tilt),
    optical_fvs_grading_white_orbit  => (IsoHemisphere, White, Orbit),
    optical_fvs_contrast_as_lit_top   => (Aset, AsLit, Top),
    optical_fvs_contrast_as_lit_tilt  => (Aset, AsLit, Tilt),
    optical_fvs_contrast_as_lit_orbit => (Aset, AsLit, Orbit),
    optical_fvs_contrast_white_top    => (Aset, White, Top),
    optical_fvs_contrast_white_tilt   => (Aset, White, Tilt),
    optical_fvs_contrast_white_orbit  => (Aset, White, Orbit),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fixture {
    entry: i32,
    revision: (u64, u64),
}

impl Fixture {
    fn current(ui: &MainWindow) -> Result<Self, String> {
        let library = ui.global::<LibraryModel>();
        let title = library.get_current_detail().title;
        let owner = ui.global::<ViewportModel>().get_view_owner();
        let entry = library.get_selected_entry_id();
        let editor_entry = harness_support::editor_source_entry_id();
        if !title.eq_ignore_ascii_case(FVS) || owner != 1 || entry < 0
            || editor_entry != Some(i64::from(entry))
        {
            return Err(format!(
                "expected editor-owned {FVS:?}; selected {title:?}, owner {owner}, entry {entry}, editor entry {editor_entry:?}"
            ));
        }
        let revision = harness_support::design_revision()
            .ok_or_else(|| format!("{FVS:?} has no open design revision"))?;
        Ok(Self { entry, revision })
    }
}

fn configure_trace(ui: &MainWindow) {
    let settings = ui.global::<SettingsModel>();
    // Use the smallest standard resolution and deterministic four-tap Whitted sampling.
    // The usual settings callbacks apply these choices to the render context.
    settings.set_resolution_index(0);
    settings.invoke_resolution_changed(640, 480);
    settings.set_live_compute_target_index(0);
    settings.invoke_live_compute_target_changed(0);
    settings.set_local_compute_target_index(0);
    settings.invoke_local_compute_target_changed(0);
    settings.invoke_ray_taps_selected(4);
    settings.invoke_ray_fire_selected(false);
    settings.invoke_exposure_changed(EXPOSURE);
    let prefs = ui.global::<PreferencesModel>();
    prefs.set_instant_lighting(false);
    prefs.invoke_instant_lighting_changed(false);
}

fn choose_rig(sc: &Sc<'_, '_>, case: Case) -> Result<(), String> {
    let gallery = Control::named("Lighting Rig").inside_component("LightingTab");
    driving::scroll_to(sc.ctx.app, "DesignPanel", gallery)?;
    let opened = driving::press(sc.ctx.app, gallery)?;
    let target = Control::named(case.rig_label())
        .role(AccessibleRole::RadioButton)
        .inside_component("RigGallery");
    let shown = Sc::wait(15, || !target.find_all(&sc.view()).is_empty());
    opened.judge(shown);
    if !shown {
        return Err(format!("the rig gallery did not offer {:?}", case.rig_label()));
    }
    let choice = driving::press(sc.ctx.app, target)?;
    let selected = Sc::wait(15, || {
        target.find_all(&sc.view()).is_empty() && rig_selected(&sc.ui(), case)
    });
    choice.judge(selected);
    if !selected {
        return Err(format!("the rig gallery did not select {:?}", case.rig_label()));
    }
    Ok(())
}

fn rig_selected(ui: &MainWindow, case: Case) -> bool {
    let viewport = ui.global::<ViewportModel>();
    usize::try_from(viewport.get_selected_lighting_index())
        .ok()
        .and_then(|index| viewport.get_lighting_rigs().row_data(index))
        .is_some_and(|row| row.full_name == case.rig_label())
        && !ui.global::<SettingsModel>().get_env_map_loaded()
}

fn choose_backdrop(sc: &Sc<'_, '_>, case: Case) -> Result<(), String> {
    let target = Control::named(case.backdrop_label())
        .role(AccessibleRole::RadioButton)
        .inside_component("LightingTab");
    driving::scroll_to(sc.ctx.app, "DesignPanel", target)?;
    let choice = driving::press(sc.ctx.app, target)?;
    let selected = sc.ui().global::<SettingsModel>().get_backdrop_index() == case.backdrop.index();
    choice.judge(selected);
    if !selected {
        return Err(format!("the Backdrop row did not select {:?}", case.backdrop_label()));
    }
    Ok(())
}

fn orbit(sc: &Sc<'_, '_>, dx: f32, dy: f32) -> Result<(), String> {
    let viewport = rect_of(&sc.view(), "SolidViewportView")?;
    let (x, y) = (
        0.70_f32.mul_add(viewport.w, viewport.x),
        0.54_f32.mul_add(viewport.h, viewport.y),
    );
    let (x, y) = (x.round(), y.round());
    let start = LogicalPosition::new(x, y);
    let end = LogicalPosition::new(x + dx, y + dy);
    if !viewport.holds(Rect { x: end.x - 1.0, y: end.y - 1.0, w: 2.0, h: 2.0 }) {
        return Err("the orbit drag would leave the viewport".to_owned());
    }
    let ui = sc.ui();
    let window = ui.window();
    window.dispatch_event(WindowEvent::PointerMoved { position: start });
    window.dispatch_event(WindowEvent::PointerPressed { position: start, button: PointerEventButton::Left });
    window.dispatch_event(WindowEvent::PointerMoved { position: end });
    window.dispatch_event(WindowEvent::PointerReleased { position: end, button: PointerEventButton::Left });
    leave_viewport(&ui);
    Ok(())
}

fn leave_viewport(ui: &MainWindow) {
    ui.window().dispatch_event(WindowEvent::PointerExited);
    pump(0);
}

fn require_no_facet_hover(text: &str) -> Result<(), String> {
    if !text.is_empty() {
        return Err("the viewport still shows a facet hover readout".to_owned());
    }
    Ok(())
}

fn close(got: f32, wanted: f32, error: f32) -> bool {
    (got - wanted).abs() <= error
}

fn pose_matches(angles: [f32; 2], pose: Pose) -> bool {
    angles.into_iter().zip(pose.angles()).all(|(got, wanted)| close(got, wanted, ANGLE_ERROR))
}

fn camera_is(pose: Pose) -> bool {
    let (yaw, pitch, _) = harness_support::camera_pose();
    pose_matches([yaw, pitch], pose)
}

fn set_pose(sc: &Sc<'_, '_>, pose: Pose) -> Result<(), String> {
    let top = Control::named("Top").inside_component("GemViewportToolbarActions");
    let pressed = driving::press(sc.ctx.app, top)?;
    let table_up = camera_is(Pose::Top);
    pressed.judge(table_up);
    if !table_up {
        return Err(format!("Top produced camera {:?}", harness_support::camera_pose()));
    }
    if matches!(pose, Pose::Tilt | Pose::Orbit) {
        orbit(sc, 0.0, -87.0)?;
        if !camera_is(Pose::Tilt) {
            return Err(format!("the 40\u{b0} orbit produced camera {:?}", harness_support::camera_pose()));
        }
    }
    Ok(())
}

fn select_ray(sc: &Sc<'_, '_>) -> Result<(), String> {
    let ui = sc.ui();
    let mode = || ui.global::<SolidPreviewModel>().get_view_mode();
    let ray = Control::named("Ray-Traced").inside_component("SolidViewportToolbar");
    let traced = driving::press(sc.ctx.app, ray)?;
    traced.judge(mode() == SOLID_AND_RAY);
    if mode() != SOLID_AND_RAY {
        return Err(format!("Ray-Traced did not join the Solid view, mode {}", mode()));
    }
    let solid = Control::named("Solid").inside_component("SolidViewportToolbar");
    let remove_edges = driving::press(sc.ctx.app, solid)?;
    remove_edges.judge(mode() == RAY_ONLY);
    if mode() != RAY_ONLY {
        return Err(format!("Solid did not leave the Ray-Traced view, mode {}", mode()));
    }
    Ok(())
}

/// The axis that points from the model toward a viewer at the observed orbit angles.
fn expected_axis([yaw, pitch]: [f32; 2]) -> [f32; 3] {
    let (sin_yaw, cos_yaw) = yaw.sin_cos();
    let (sin_pitch, cos_pitch) = pitch.sin_cos();
    [cos_pitch * sin_yaw, sin_pitch, cos_pitch * cos_yaw]
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TraceInputs {
    angles: [f32; 2],
    distance: f32,
    pan: [f32; 2],
    light: [f32; 2],
}

impl TraceInputs {
    fn current() -> Self {
        let (yaw, pitch, distance) = harness_support::camera_pose();
        let [pan_x, pan_y] = harness_support::camera_pan();
        Self {
            angles: [yaw, pitch],
            distance,
            pan: [pan_x, pan_y - harness_support::camera_frame_shift()],
            light: harness_support::light_pose().into(),
        }
    }
}

fn verify_pass(pass: OpticalPass, case: Case, inputs: TraceInputs) -> Result<(), String> {
    if !pass.local_cpu_ray || pass.fire || pass.samples != TAPS || pass.size != SIZE {
        return Err(format!("want local CPU Ray-Traced with {TAPS} taps at {SIZE:?} and Fire off, got {pass:?}"));
    }
    if !pose_matches(inputs.angles, case.pose) || !pose_matches(pass.angles, case.pose) {
        return Err(format!("wrong camera angles: view {:?}, pass {:?}", inputs.angles, pass.angles));
    }
    let [distance, roll, pan_x, pan_y] = pass.framing;
    let observed_pan = [pan_x, pan_y];
    if !close(pass.field_of_view, FIELD_OF_VIEW, ANGLE_ERROR)
        || distance.to_bits() != inputs.distance.to_bits()
        || !inputs.distance.is_finite()
        || inputs.distance <= 0.0
        || roll != 0.0
        || pan_x != 0.0
        || !pan_y.is_finite()
        || observed_pan.map(f32::to_bits) != inputs.pan.map(f32::to_bits)
    {
        return Err(format!("wrong traced camera framing: view {inputs:?}, pass {pass:?}"));
    }
    let expected = expected_axis(pass.angles);
    let axes_match = pass.axes.into_iter().all(|axis| {
        axis.into_iter()
            .zip(expected)
            .all(|(got, wanted)| close(got, wanted, AXIS_ERROR))
    });
    if !axes_match {
        return Err(format!("expected both traced sky axes to be {expected:?}, got {:?}", pass.axes));
    }
    let Some((rig, radiance, exposure)) = pass.studio else {
        return Err("the frame used an HDR map instead of the selected studio rig".to_owned());
    };
    let [yaw, pitch] = inputs.light;
    let wanted_radiance = case.backdrop.resolve(case.rig, yaw, pitch);
    let wanted_exposure = metered_exposure(EXPOSURE, case.rig, yaw, pitch);
    if rig != case.rig
        || pass.light_angles.map(f32::to_bits) != inputs.light.map(f32::to_bits)
        || radiance.to_bits() != wanted_radiance.to_bits()
        || exposure.to_bits() != wanted_exposure.to_bits()
    {
        return Err(format!(
            "wrong studio light or tray: wanted {:?}, {:?}, radiance {wanted_radiance}, exposure {wanted_exposure}; got {pass:?}",
            case.rig, case.backdrop,
        ));
    }
    Ok(())
}

// The same strict check used on the screenshot must distinguish each mismatch on a valid pass.
fn check_controls(pass: OpticalPass, case: Case, inputs: TraceInputs) -> Result<(), String> {
    let prior = match case.pose {
        Pose::Top | Pose::Orbit => Pose::Tilt,
        Pose::Tilt => Pose::Top,
    };
    let prior_axis = expected_axis(prior.angles());
    let other_paper = if case.backdrop == Backdrop::White { Backdrop::AsLit } else { Backdrop::White };
    let [yaw, pitch] = inputs.light;
    let wrong_paper = pass.studio.map(|(rig, _, exposure)| (rig, other_paper.resolve(rig, yaw, pitch), exposure));
    let wrong_rig = pass.studio.map(|(_, radiance, exposure)| {
        let rig = if case.rig == LightingPreset::IsoHemisphere { LightingPreset::Aset } else { LightingPreset::IsoHemisphere };
        (rig, radiance, exposure)
    });
    let [distance, roll, pan_x, pan_y] = pass.framing;
    let mismatches = [
        ("prior pose", OpticalPass { angles: prior.angles(), ..pass }),
        ("wrong distance", OpticalPass { framing: [inputs.distance.next_up(), roll, pan_x, pan_y], ..pass }),
        ("wrong framing shift", OpticalPass { framing: [distance, roll, pan_x, inputs.pan[1].next_up()], ..pass }),
        ("unturned engine sky", OpticalPass { axes: [prior_axis, pass.axes[1]], ..pass }),
        ("unturned view sky", OpticalPass { axes: [pass.axes[0], prior_axis], ..pass }),
        ("other backdrop", OpticalPass { studio: wrong_paper, ..pass }),
        ("other rig", OpticalPass { studio: wrong_rig, ..pass }),
        ("other engine or fallback", OpticalPass { local_cpu_ray: false, ..pass }),
    ];
    for (name, changed) in mismatches {
        if verify_pass(changed, case, inputs).is_ok() {
            return Err(format!("the optical proof accepted the control with {name}"));
        }
    }
    if pass.shows(pass.scene, pass.scene.wrapping_add(1), pass.scene, pass.samples) {
        return Err("the optical proof accepted an earlier pass on the screen".to_owned());
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Measurements {
    solved: bool,
    rating: bool,
    verdict: bool,
}

impl Measurements {
    fn read(ui: &MainWindow, fixture: Fixture) -> Self {
        let baseline = ui.global::<BaselineModel>();
        let rating = gui::harness_baseline_design_score(fixture.revision.1)
            .is_some_and(|(_, score)| score.is_some());
        let verdict = ui.global::<VerdictModel>();
        let editor = ui.global::<EditorModel>();
        Self {
            solved: !editor.get_solve_running() && editor.get_solve_state() == SolverState::Solved,
            rating: rating && gui::harness_baseline_at_rest() && !baseline.get_stale()
                && !baseline.get_card_copy().is_empty(),
            verdict: !verdict.get_stale() && !verdict.get_busy() && matches!(verdict.get_level(), 0..=2),
        }
    }

    const fn ready(self) -> bool {
        self.solved && self.rating && self.verdict
    }
}

fn read_layout(sc: &Sc<'_, '_>, solid: &SolidPreviewModel<'_>) -> Result<(Rect, [f32; 2]), String> {
    let view = sc.view();
    let bounds = rect_of(&view, "SolidViewportView")?;
    let (width, height) = view.size;
    let reported = [solid.get_viewport_width(), solid.get_viewport_height()];
    let covers = [solid.get_frame_top_cover(), solid.get_frame_bottom_cover()];
    if ![bounds.x, bounds.y, bounds.w, bounds.h].into_iter().all(f32::is_finite)
        || bounds.x < 0.0 || bounds.y < 0.0 || bounds.w <= 0.0 || bounds.h <= 0.0
        || bounds.right() > width || bounds.bottom() > height
        || reported.map(f32::to_bits) != [bounds.w, bounds.h].map(f32::to_bits)
        || covers.into_iter().any(|cover| !cover.is_finite() || cover < 0.0)
    {
        return Err(format!("unsettled viewport {bounds:?} in {width} x {height}, reported {reported:?}, covers {covers:?}"));
    }
    Ok((bounds, covers))
}

fn wait_measured_layout(sc: &Sc<'_, '_>, fixture: Fixture, mode: i32) -> Result<(), String> {
    let ui = sc.ui();
    let solid = ui.global::<SolidPreviewModel>();
    let bound = sc.cfg.render_timeout.min(Duration::from_secs(DEFAULT_RENDER_TIMEOUT_SECS));
    let mut last = String::new();
    if wait_until(bound, || {
        let attempt = (|| {
            if Fixture::current(&ui)? != fixture || solid.get_view_mode() != mode {
                return Err("the editor no longer holds the expected design and mode".to_owned());
            }
            let measurements = Measurements::read(&ui, fixture);
            if !measurements.ready() {
                return Err(format!("the current editor measurements are pending: {measurements:?}"));
            }
            read_layout(sc, &solid)?;
            harness_support::solid_view_unsettled().map_or(Ok(()), Err)
        })();
        if let Err(why) = attempt {
            last = why;
            return false;
        }
        true
    }) {
        return Ok(());
    }
    Err(format!("the measured editor layout did not arrive in mode {mode}: {last}"))
}

fn transition_facts(sc: &Sc<'_, '_>, fixture: Fixture) -> String {
    let ui = sc.ui();
    let solid = ui.global::<SolidPreviewModel>();
    let settings = ui.global::<SettingsModel>();
    let viewport = ui.global::<ViewportModel>();
    let measures = Measurements::read(&ui, fixture);
    let inputs = TraceInputs::current();
    let scenes = harness_support::picture_scenes();
    let frame = harness_support::verdicts::accepted_live_frame();
    let actual = viewport.get_render_image().size();
    format!(
        "scene/visible {scenes:?}, receipt {frame:?}, mode {}, image {}x{} configured {}x{}, layout {:?}, input {inputs:?}, measurements {measures:?}, resize work {:?}",
        solid.get_view_mode(), actual.width, actual.height, settings.get_resolution_width(),
        settings.get_resolution_height(), read_layout(sc, &solid), harness_support::solid_view_unsettled(),
    )
}

fn reports_transition(case: Case) -> bool {
    matches!(case.pose, Pose::Top) && case.rig == LightingPreset::IsoHemisphere
        && case.backdrop == Backdrop::AsLit
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct OnScreen {
    proof: (OpticalPass, usize),
    generation: usize,
    inputs: TraceInputs,
    viewport: Rect,
    covers: [f32; 2],
    interacting: bool,
}

#[derive(Clone, Copy)]
struct BeforeTrace {
    frame: usize,
    scene: Option<u64>,
}

impl BeforeTrace {
    fn accepts(self, view: OnScreen) -> bool {
        !view.interacting
            && view.proof.1 > self.frame
            && view.generation == view.proof.1
            && self.scene.is_none_or(|scene| view.proof.0.scene > scene)
    }
}

#[derive(Default)]
struct Admission {
    held: Option<(OnScreen, Duration)>,
}

impl Admission {
    fn observe(&mut self, now: Duration, before: BeforeTrace, view: Option<OnScreen>) -> bool {
        let Some(view) = view.filter(|observed| before.accepts(*observed)) else {
            self.held = None;
            return false;
        };
        if let Some((held, since)) = self.held
            && view == held
        {
            return now.saturating_sub(since) >= TRANSITION_HOLD;
        }
        self.held = Some((view, now));
        false
    }
}

fn read_on_screen(sc: &Sc<'_, '_>, case: Case, fixture: Fixture) -> Result<OnScreen, String> {
    let ui = sc.ui();
    let viewport = ui.global::<ViewportModel>();
    let settings = ui.global::<SettingsModel>();
    let solid = ui.global::<SolidPreviewModel>();
    if Fixture::current(&ui)? != fixture
        || !rig_selected(&ui, case)
        || settings.get_backdrop_index() != case.backdrop.index()
        || solid.get_view_mode() != RAY_ONLY
    {
        return Err("the same design, rig, backdrop and Ray-Traced view were not held".to_owned());
    }
    let stage = viewport.get_render_progress_stage();
    let done = viewport.get_render_samples_done();
    let target = viewport.get_render_samples_target();
    if settings.get_live_compute_effective_index() != 0
        || !viewport.get_has_render()
        || !viewport.get_trace_refusal().is_empty()
        || stage != "Complete"
        || [done, target].map(|count| u32::try_from(count).ok()) != [Some(TAPS); 2]
    {
        return Err(format!("the local traced picture is at {stage:?}, {done}/{target} taps, scene {:?}", harness_support::picture_scenes()));
    }
    let picture = viewport.get_render_image().size();
    let proof = displayed_optical_pass()
        .ok_or_else(|| "the viewport does not show a current accepted optical pass".to_owned())?;
    if (picture.width, picture.height) != proof.0.size {
        return Err(format!("the accepted image has mismatched size {picture:?}"));
    }
    let inputs = TraceInputs::current();
    verify_pass(proof.0, case, inputs)?;
    let measurements = Measurements::read(&ui, fixture);
    if !measurements.ready() {
        return Err(format!("the current editor measurements are pending: {measurements:?}"));
    }
    let (bounds, covers) = read_layout(sc, &solid)?;
    require_no_facet_hover(solid.get_hover_text().as_str())?;
    if let Some(why) = harness_support::solid_view_unsettled() {
        return Err(why);
    }
    // A held camera, light or stone-pose gesture hides the progress readout even
    // when it still holds the previous frame's completed sample count.
    let interacting = !viewport.get_render_progress_visible() || trace_running(&ui);
    Ok(OnScreen {
        proof,
        generation: harness_support::render_generation(),
        inputs,
        viewport: bounds,
        covers,
        interacting,
    })
}

fn check_admission_controls(view: OnScreen, before: BeforeTrace) -> Result<(), String> {
    require_no_facet_hover("")?;
    if require_no_facet_hover("C1").is_ok() {
        return Err("the optical proof accepted a lingering facet hover".to_owned());
    }
    let complete = Measurements { solved: true, rating: true, verdict: true };
    if !complete.ready()
        || (Measurements { solved: false, ..complete }).ready()
        || (Measurements { rating: false, ..complete }).ready()
        || (Measurements { verdict: false, ..complete }).ready()
    {
        return Err("editor readiness accepted an unsettled solve, measurement or verdict".to_owned());
    }
    let changed = OnScreen { covers: [view.covers[0].next_up(), view.covers[1]], ..view };
    let mut layout_watch = Admission::default();
    if layout_watch.observe(Duration::ZERO, before, Some(view))
        || layout_watch.observe(TRANSITION_HOLD, before, Some(changed))
        || !layout_watch.observe(TRANSITION_HOLD * 2, before, Some(changed))
    {
        return Err("the transition hold did not restart on a changed cover".to_owned());
    }
    let zero = Duration::ZERO;
    let short = TRANSITION_HOLD
        .checked_sub(Duration::from_millis(1))
        .ok_or("the transition hold is too short for the early-admission control")?;
    let stale = BeforeTrace { frame: view.proof.1, ..before };
    let earlier_scene = BeforeTrace { scene: Some(view.proof.0.scene), ..before };
    let moving = OnScreen { interacting: true, ..view };
    let mismatched = OnScreen { generation: view.generation.wrapping_add(1), ..view };
    for (name, mark, observed) in [
        ("old frame", stale, view),
        ("old scene", earlier_scene, view),
        ("interaction", before, moving),
        ("different generation", before, mismatched),
    ] {
        let mut watch = Admission::default();
        if watch.observe(zero, mark, Some(observed))
            || watch.observe(TRANSITION_HOLD, mark, Some(observed))
        {
            return Err(format!("the transition admitted {name}"));
        }
    }

    let mut watch = Admission::default();
    let (pass, frame) = view.proof;
    let replacement = OnScreen {
        proof: (OpticalPass { scene: pass.scene.wrapping_add(1), ..pass }, frame.wrapping_add(1)),
        generation: view.generation.wrapping_add(1),
        ..view
    };
    if watch.observe(zero, before, Some(view))
        || watch.observe(short, before, Some(view))
        || watch.observe(short, before, Some(moving))
        || watch.observe(TRANSITION_HOLD, before, Some(view))
        || watch.observe(TRANSITION_HOLD * 2, before, Some(replacement))
        || watch.observe(TRANSITION_HOLD * 2 + short, before, Some(replacement))
        || !watch.observe(TRANSITION_HOLD * 3, before, Some(replacement))
    {
        return Err("the transition hold did not restart after motion or a changed scene, or finish on a stable one".to_owned());
    }
    Ok(())
}

fn admit_trace(
    sc: &Sc<'_, '_>, case: Case, fixture: Fixture, before: BeforeTrace,
) -> Result<OnScreen, String> {
    let bound = sc.cfg.render_timeout.min(Duration::from_secs(DEFAULT_RENDER_TIMEOUT_SECS));
    let started = Instant::now();
    let mut watch = Admission::default();
    let mut admitted = None;
    let mut last = String::new();
    if wait_until(bound, || {
        let view = match read_on_screen(sc, case, fixture) {
            Ok(view) => {
                last = format!("scene {}, presentation {}, generation {}, interacting {}",
                    view.proof.0.scene, view.proof.1, view.generation, view.interacting);
                Some(view)
            }
            Err(reason) => {
                last = reason;
                None
            }
        };
        let now = started.elapsed();
        if now < bound && watch.observe(now, before, view) {
            admitted = view;
        }
        admitted.is_some()
    }) {
        let view = admitted.ok_or("the settled transition has no admitted frame")?;
        check_admission_controls(view, before)?;
        return Ok(view);
    }
    Err(format!(
        "no stable completed local frame newer than scene {:?}, presentation {} within {bound:?}: {last}",
        before.scene, before.frame,
    ))
}

fn settle_trace(
    sc: &Sc<'_, '_>, case: Case, fixture: Fixture, before: BeforeTrace,
) -> Result<OnScreen, String> {
    let observed = reports_transition(case).then(harness_support::observe_solid_images);
    let start = observed.as_ref().map(|_| transition_facts(sc, fixture));
    let mut locked = None;
    let result = (|| {
        let admitted = admit_trace(sc, case, fixture, before)?;
        locked = observed.as_ref().map(|_| transition_facts(sc, fixture));
        sc.wait_live()?;
        require_admitted(sc, case, fixture, admitted)?;
        Ok(admitted)
    })();
    result.map_err(|why| match (start, observed) {
        (Some(start), Some(solid)) => format!(
            "{why}; transition start: {start}; admitted: {locked:?}; failure: {}; solid deliveries: {}",
            transition_facts(sc, fixture), solid.describe_since(0),
        ),
        _ => why,
    })
}

fn require_admitted(
    sc: &Sc<'_, '_>, case: Case, fixture: Fixture, admitted: OnScreen,
) -> Result<(), String> {
    let current = read_on_screen(sc, case, fixture)?;
    if current != admitted {
        return Err(format!("the settled Ray-Traced view changed after admission: {admitted:?} to {current:?}"));
    }
    Ok(())
}

fn orbit_from_traced_tilt(
    sc: &mut Sc<'_, '_>, case: Case, fixture: Fixture, earlier: BeforeTrace,
) -> Result<BeforeTrace, String> {
    let first = Case { pose: Pose::Tilt, ..case };
    let admitted = settle_trace(sc, first, fixture, earlier)?;
    let (observed, frame) = admitted.proof;
    let inputs = admitted.inputs;
    check_controls(observed, first, inputs)?;
    sc.note(format!(
        "First orbit: verified the 40\u{b0} tilt at scene {}, accepted frame {frame}; camera {:?}; axes {:?}",
        observed.scene, inputs, observed.axes,
    ));

    orbit(sc, -44.0, -33.0)?;
    if !camera_is(Pose::Orbit) {
        return Err(format!("the second orbit produced camera {:?}", harness_support::camera_pose()));
    }
    Ok(BeforeTrace { frame, scene: Some(observed.scene) })
}

fn start_ray(sc: &Sc<'_, '_>, fixture: Fixture, case: Case) -> Result<(), String> {
    let offered = reports_transition(case).then(|| transition_facts(sc, fixture));
    let result = (|| {
        wait_measured_layout(sc, fixture, 0)?;
        sc.settle_picture()?;
        select_ray(sc)?;
        wait_measured_layout(sc, fixture, RAY_ONLY)?;
        // Fit reads the measured overlay covers at the traced aspect and keeps the orbit.
        let ui = sc.ui();
        ui.global::<ViewportModel>().invoke_set_view(5);
        leave_viewport(&ui);
        Ok(())
    })();
    result.map_err(|why| match offered {
        Some(offered) => format!(
            "{why}; before selecting Ray-Traced: {offered}; on failure: {}", transition_facts(sc, fixture),
        ),
        None => why,
    })
}

fn capture(sc: &mut Sc<'_, '_>, case: Case) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    let fixture = Fixture::current(&sc.ui())?;
    configure_trace(&sc.ui());
    sc.show_panel(2);
    choose_rig(sc, case)?;
    choose_backdrop(sc, case)?;
    sc.ctx.app.clear_notice();
    set_pose(sc, case.pose)?;
    let untraced = BeforeTrace { frame: harness_support::render_generation(), scene: None };
    start_ray(sc, fixture, case)?;
    let before = if matches!(case.pose, Pose::Orbit) {
        orbit_from_traced_tilt(sc, case, fixture, untraced)?
    } else {
        untraced
    };
    let admitted = settle_trace(sc, case, fixture, before)?;
    let proof = admitted.proof;
    let viewport = admitted.viewport;
    check_controls(proof.0, case, admitted.inputs)?;
    let shot = sc.snap_main()?;
    require_admitted(sc, case, fixture, admitted)?;
    sc.note(format!(
        "{FVS} (library entry {}, design revision {:?}); {} with {}; \
         local CPU Ray-Traced, accepted frame {}; viewport {viewport:?}; {:?}",
        fixture.entry, fixture.revision, case.rig_label(), case.backdrop_label(), proof.1, proof.0,
    ));
    Ok(shot)
}
