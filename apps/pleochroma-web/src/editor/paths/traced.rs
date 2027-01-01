//! The traced pictures of the Paths cards and the "Your design now" tile in the browser.
//!
//! The desktop (`apps/pleochroma-cut/src/gui/editor/explore/pictures.rs`) replaces the cards'
//! solid stand-ins with pictures traced under the viewport's lighting: the base tile's face-up
//! and rocked pictures first, then the cards' from the first (face-up, rocked, and the base
//! design at the card's rocked pose for the hover swap). The browser makes the same pictures
//! with its render Workers through the still-picture queue ([`crate::render::stills`]), at the
//! editor's `TRACE_EDGE` and `TRACE_SPP`, under the run's picture light (`StoredRun.light`: the
//! live view's `SceneSpec` taken when the run started). Each landed picture replaces its
//! tile's stand-in and drops the "Tracing..." tag once every picture of the tile is in; a design
//! that does not close has no masts, so it has no pictures and its tile keeps the stand-in with
//! the desktop's "Picture unavailable" note. A picture the Workers could not trace settles the
//! same way, keeps its stand-in and makes "Refresh Pictures" available to try again.
//!
//! "Refresh Pictures" takes the 3D view's light again into the run and queues the pictures
//! anew; `can_refresh_pictures` says whether the view's light differs from the run's light.
//! Dismissed cards are skipped when the pictures are queued.

use super::{
    gallery::PictureSet,
    push,
    state::{StoredRun, with_rt},
};
use crate::{
    app::{Ctx, solve::is_solving},
    render::{
        live,
        stills::{self, PicKind, StillRequest, StillTag},
    },
};
use pleochroma::{
    color::metrics::{PROFILE_AZIMUTHS_DEG, small_tilt::small_tilt_camera},
    geometry::{
        GpuFacetPlane, facet_finishes_with_frosted, meet_solver::SolvedTier, tool::ToolPrimitive,
    },
    optics::raytracer::{DEFAULT_POSE, FacetFinish},
};
use pleochroma_cut_core::{AlignedMasts, Design};
use pleochroma_editor::{
    explore_view::{
        RockedPose,
        figures::{TRACE_EDGE, TRACE_SPP},
        rocked_pose, visible_indices,
    },
    solve_policy::design_to_gpu_planes_from_solved,
};
use pleochroma_solid::preview::{
    StoneGeometryBuf,
    camera::{fit_distance_for_view, orbit_distance_bounds, planar_bounding_radius},
};
use pleochroma_web_core::{
    host::WorkerPool,
    jobs::{JobKey, Lane, refusal},
    scene::{
        CameraSpec, FinishSpec, LightingSpec, SceneSpec, planes_to_data, resolve_finishes,
        resolve_scene_material, still_spec, validate_tools,
    },
};
use slint::{Image, Timer, TimerMode};
use std::{cell::RefCell, rc::Rc, time::Duration};

/// How often the light watch compares the 3D view's light with the shown run's picture light.
const LIGHT_WATCH_INTERVAL: Duration = Duration::from_millis(500);

/// What of the view's light the watch compares: the lighting settings, the material name, and
/// whether an HDR map lights the view and which one.
type LightKey = (LightingSpec, String, bool, Option<(usize, usize)>);

/// The light watch: a timer that notices a changed view light while a run is shown, the
/// render pool coming back to the live view, and another job taking or leaving the analysis
/// Worker.
struct Watch {
    timer: Timer,
    holder: Option<JobKey>,
    seen: Option<LightKey>,
    leased: bool,
}

thread_local! {
    static WATCH: RefCell<Watch> = RefCell::new(Watch {
        timer: Timer::default(),
        holder: None,
        seen: None,
        leased: false,
    });
}

/// Starts the light watch: when the 3D view's light changes while a run is shown, the view is
/// pushed again so "Refresh Pictures" appears in the gallery's footer.
pub(super) fn watch_light(ctx: &Ctx) {
    let c = ctx.clone();
    WATCH.with(|watch| {
        let mut watch = watch.borrow_mut();
        watch.seen = light_key(ctx);
        watch
            .timer
            .start(TimerMode::Repeated, LIGHT_WATCH_INTERVAL, move || {
                check_light(&c);
            });
    });
}

/// One tick of the light watch: pushes the view when the view's light changed or the render
/// pool came back to the live view, and a run is shown, so `can_refresh_pictures` follows the
/// viewport.
fn check_light(ctx: &Ctx) {
    watch_holder(ctx);
    let leased = stills::pool_leased();
    let mut update = WATCH.with(|watch| {
        let mut watch = watch.borrow_mut();
        let released = watch.leased && !leased;
        watch.leased = leased;
        released
    });
    if let Some(key) = light_key(ctx) {
        update |= WATCH.with(|watch| {
            let mut watch = watch.borrow_mut();
            let changed = watch.seen.as_ref() != Some(&key);
            if changed {
                watch.seen = Some(key);
            }
            changed
        });
    }
    if update && with_rt(|rt| !rt.levels.is_empty()) {
        push::push_all(ctx);
    }
    // Pictures that waited for a light start once it can be had.
    let waiting = with_rt(|rt| rt.pictures.as_ref().is_some_and(|set| set.waiting));
    if waiting && !stills::pool_leased() && ctx.state.try_borrow().is_ok() {
        start_pictures(ctx);
    }
}

/// Records the job the view being pushed saw on the analysis Worker, so that a job which ends
/// before the next tick is noticed too.
pub(super) fn note_holder(holder: Option<JobKey>) {
    WATCH.with(|watch| watch.borrow_mut().holder = holder);
}

/// Pushes the view when the job holding the analysis Worker changes: "Explore Paths" is
/// disabled while another one holds it, and nothing else tells the view that it has ended.
fn watch_holder(ctx: &Ctx) {
    let holder = crate::workers::existing().and_then(|pool| pool.job_holder(Lane::Analysis));
    let before = WATCH.with(|watch| std::mem::replace(&mut watch.borrow_mut().holder, holder));
    if before == holder {
        return;
    }
    // The refusal of a press made while that job held the Worker does not apply any more.
    if let Some(before) = before {
        with_rt(|rt| {
            if rt.status == refusal(before) {
                rt.status.clear();
                rt.status_tone = 0;
            }
        });
    }
    push::push_all(ctx);
}

/// The view's light as the watch compares it; `None` while the state is lent out.
fn light_key(ctx: &Ctx) -> Option<LightKey> {
    let app = ctx.state.try_borrow().ok()?;
    let hdr = app
        .hdr
        .as_ref()
        .filter(|_| app.settings.light.use_hdr)
        .map(|hdr| (hdr.bytes.as_ptr() as usize, hdr.bytes.len()));
    Some((
        app.settings.lighting_spec(),
        app.settings.material.clone(),
        app.settings.light.use_hdr,
        hdr,
    ))
}

/// The light the 3D view would render now, as `live::live_geometry` builds it; `None` while
/// the view has no render Workers or nothing to render, or while a borrower holds the render
/// pool (building the light syncs the HDR map on the render Workers, never done under a
/// borrower's scene).
pub(super) fn live_light(ctx: &Ctx) -> Option<SceneSpec> {
    if stills::pool_leased() || ctx.state.try_borrow().is_err() {
        return None;
    }
    let pool = crate::workers::existing()?;
    live::live_geometry(ctx, &pool)
        .ok()
        .map(|(spec, _tools)| spec)
}

/// Whether the 3D view's light differs from the one `run`'s pictures are made under.
///
/// The light is the lighting settings (preset, exposure, light direction, backdrop, glare,
/// head shadow, HDR turn) and the HDR map.
pub(super) fn light_differs(run: &StoredRun, live_now: Option<&SceneSpec>) -> bool {
    let Some(live_now) = live_now else {
        return false;
    };
    run.light
        .borrow()
        .as_ref()
        .is_some_and(|light| light.lighting != live_now.lighting || light.hdr_id != live_now.hdr_id)
}

/// The run of the shown level.
fn shown_run() -> Option<Rc<StoredRun>> {
    with_rt(|rt| rt.levels.last().map(|level| Rc::clone(&level.run)))
}

/// Whether the pictures of a run can be traced now.
enum RunLight {
    /// Under this light.
    Ready(Box<SceneSpec>),
    /// Not now, but soon: the state is lent out, an export holds the pool or the design is
    /// being solved. The light watch starts the pictures once it can.
    Wait,
    /// Never: no light can be taken, or the run's HDR map is gone.
    Gone,
}

/// The light `run`'s pictures are traced under; a run whose light was not taken when it started
/// takes the view's now.
///
/// Under a borrower's lease the HDR map on the render Workers is left alone: the run's light was
/// checked when its pictures last started.
fn run_light(ctx: &Ctx, pool: &WorkerPool, run: &StoredRun) -> RunLight {
    let leased = stills::pool_leased();
    let readable = ctx.state.try_borrow().is_ok();
    let live_now = if leased || !readable {
        None
    } else {
        live::live_geometry(ctx, pool)
            .ok()
            .map(|(spec, _tools)| spec)
    };
    let stored = run.light.borrow().clone();
    let Some(light) = stored else {
        if let Some(light) = live_now {
            *run.light.borrow_mut() = Some(light.clone());
            return RunLight::Ready(Box::new(light));
        }
        return if leased || !readable || is_solving(ctx) {
            RunLight::Wait
        } else {
            RunLight::Gone
        };
    };
    // A map lights the run: it must be the one the render Workers hold.
    if light.hdr_id.is_none() || leased || live_now.is_some_and(|spec| spec.hdr_id == light.hdr_id)
    {
        RunLight::Ready(Box::new(light))
    } else if !readable || is_solving(ctx) {
        RunLight::Wait
    } else {
        RunLight::Gone
    }
}

/// Marks whether the pictures of the run `run_id` wait for a light.
fn set_waiting(run_id: u64, waiting: bool) {
    with_rt(|rt| {
        if let Some(set) = rt.pictures.as_mut().filter(|set| set.run_id == run_id) {
            set.waiting = waiting;
        }
    });
}

/// Settles every picture of the run `run_id` that has not landed as not made: the stand-ins
/// stay and "Refresh Pictures" is offered.
fn settle_unmade(ctx: &Ctx, run_id: u64) {
    with_rt(|rt| {
        if let Some(set) = rt.pictures.as_mut().filter(|set| set.run_id == run_id) {
            set.render_failed_all();
        }
    });
    push::push_all(ctx);
}

/// Queues the missing pictures of the shown run under its picture light.
///
/// The base tile's face-up and rocked pictures come first, then the shown cards' from the
/// first. A design without masts has no pictures; dismissed cards are skipped. When no light
/// can be had, the pictures either wait for it or are settled as not made ([`RunLight`]).
pub(super) fn start_pictures(ctx: &Ctx) {
    let Some(run) = shown_run() else {
        return;
    };
    set_waiting(run.id, false);
    let Ok(pool) = live::ensure_pool(ctx) else {
        settle_unmade(ctx, run.id);
        return;
    };
    match run_light(ctx, &pool, &run) {
        RunLight::Ready(light) => queue_pictures(ctx, &run, &light),
        RunLight::Wait => set_waiting(run.id, true),
        RunLight::Gone => settle_unmade(ctx, run.id),
    }
}

/// Hands the missing pictures of `run` under `light` to the still queue.
fn queue_pictures(ctx: &Ctx, run: &Rc<StoredRun>, light: &SceneSpec) {
    let (requests, failed) = with_rt(|rt| {
        let level = rt.levels.last()?;
        if level.run.id != run.id {
            return None;
        }
        let visible = visible_indices(&level.run.result, &level.dismissed);
        let set = rt.pictures.as_mut().filter(|set| set.run_id == run.id)?;
        Some(missing_requests(set, run, &visible, light))
    })
    .unwrap_or_default();
    if failed {
        push::push_all(ctx);
    }
    if requests.is_empty() {
        return;
    }
    let c = ctx.clone();
    let run_id = run.id;
    stills::queue(
        ctx,
        requests,
        Rc::new(move |tag: StillTag, image: Option<Image>| land(&c, run_id, tag, image)),
    );
}

/// The still requests of the pictures of `run` that `set` does not have yet.
///
/// In the desktop's order: the base tile's face-up and rocked pictures, then for each shown
/// card (from the first) its face-up, rocked and the base design at its rocked pose.
fn missing_requests(
    set: &mut PictureSet,
    run: &StoredRun,
    visible: &[usize],
    light: &SceneSpec,
) -> (Vec<StillRequest>, bool) {
    let mut requests = Vec::new();
    let base_masts = run.base_masts.as_deref();
    let mut failed = push_base(&mut requests, set, run, base_masts, light);
    for &index in visible {
        failed |= push_card(&mut requests, set, run, index, base_masts, light);
    }
    (requests, failed)
}

/// Adds the base tile's missing pictures: face-up, then rocked at `RockedPose::FIRST`.
///
/// `true` when a picture could not be built and the tile was settled as failed.
fn push_base(
    requests: &mut Vec<StillRequest>,
    set: &mut PictureSet,
    run: &StoredRun,
    base_masts: Option<&[SolvedTier]>,
    light: &SceneSpec,
) -> bool {
    let missing = set.base_missing();
    let first = RockedPose::FIRST;
    let mut failed = false;
    for (which, pose) in [
        (PicKind::FaceUp, (0, 0)),
        (PicKind::Rocked, (first.axis, first.tilt_deg)),
    ] {
        let slot = kind_index(which);
        if !missing[slot] {
            continue;
        }
        match still_request(StillTag::Base(which), &run.design, base_masts, pose, light) {
            Some(request) => requests.push(request),
            None => failed |= set.fail_base(slot),
        }
    }
    failed
}

/// Adds the missing pictures of the card of the path at `index`: face-up, rocked at the
/// path's `rocked_pose`, then the base design at the same rocked pose.
///
/// `true` when a picture could not be built and the tile was settled as failed.
fn push_card(
    requests: &mut Vec<StillRequest>,
    set: &mut PictureSet,
    run: &StoredRun,
    index: usize,
    base_masts: Option<&[SolvedTier]>,
    light: &SceneSpec,
) -> bool {
    let Some(path) = run.result.paths.get(index) else {
        return false;
    };
    let missing = set.card_missing(index);
    if !missing.contains(&true) {
        return false;
    }
    let own_masts = run.path_masts.get(index).and_then(Option::as_deref);
    let pose = rocked_pose(&path.base_figures, &path.figures);
    let card_pose = (pose.axis, pose.tilt_deg);
    let base_design: &Design = &run.design;
    let plans = [
        (PicKind::FaceUp, &path.design, own_masts, (0, 0)),
        (PicKind::Rocked, &path.design, own_masts, card_pose),
        (PicKind::BaseRocked, base_design, base_masts, card_pose),
    ];
    let mut failed = false;
    for (which, design, masts, camera) in plans {
        let slot = kind_index(which);
        if !missing[slot] {
            continue;
        }
        match still_request(StillTag::Card(path.id, which), design, masts, camera, light) {
            Some(request) => requests.push(request),
            None => failed |= set.fail_card(index, slot),
        }
    }
    failed
}

/// The index of `kind` in a tile's picture slots (face-up, rocked, base at the rocked pose).
const fn kind_index(kind: PicKind) -> usize {
    match kind {
        PicKind::FaceUp => 0,
        PicKind::Rocked => 1,
        PicKind::BaseRocked => 2,
    }
}

/// The still request of `design` (solved as `masts`) seen from the profile pose `(axis,
/// tilt_deg)`.
///
/// The camera is the axis' azimuth tilted by the angle from table up (`small_tilt_camera`),
/// fitted to the stone, and the picture is `TRACE_EDGE` square at `TRACE_SPP` under `light`.
/// `None` when the design has no usable masts or its stone does not close.
fn still_request(
    tag: StillTag,
    design: &Design,
    masts: Option<&[SolvedTier]>,
    (axis, tilt_deg): (u32, i32),
    light: &SceneSpec,
) -> Option<StillRequest> {
    let masts = masts.filter(|masts| !masts.is_empty() && masts.len() == design.tiers.len())?;
    let planes = design_to_gpu_planes_from_solved(design, masts);
    if planes.is_empty() {
        return None;
    }
    let (yaw, pitch) = pose_camera(axis, tilt_deg);
    let pose = CameraSpec {
        yaw,
        pitch,
        distance: distance_of(&planes),
    };
    if pose.camera().is_err() {
        return None;
    }
    let mut spec = still_spec(light, planes_to_data(&planes), pose, TRACE_EDGE);
    spec.finishes = finish_spec(design, &planes, masts);
    let tools = design_tools(design, masts);
    // A scene the render Workers would refuse never reaches the queue: the request's tile
    // settles as failed instead of holding the pool's lease on a scene that cannot build.
    if resolve_scene_material(&spec.material, &planes).is_err()
        || resolve_finishes(&spec.finishes, &planes).is_err()
        || validate_tools(&tools).is_err()
    {
        return None;
    }
    Some(StillRequest {
        tag,
        spec,
        tools,
        spp: TRACE_SPP,
    })
}

/// The camera `(yaw, pitch)` of a profile pose: the profile axis' azimuth tilted `tilt_deg`
/// from table up, as the tilt profile poses the stone.
fn pose_camera(axis: u32, tilt_deg: i32) -> (f32, f32) {
    let azimuth = usize::try_from(axis)
        .ok()
        .and_then(|index| PROFILE_AZIMUTHS_DEG.get(index))
        .copied()
        .unwrap_or(0.0);
    small_tilt_camera(azimuth, tilt_deg as f32)
}

/// The camera distance that fits the stone, as the desktop's pictures fit it.
fn distance_of(planes: &[GpuFacetPlane]) -> f32 {
    let stone = StoneGeometryBuf::planes_only(planes.to_vec());
    planar_bounding_radius(&stone).map_or(DEFAULT_POSE.distance, |radius| {
        let (nearest, _) = orbit_distance_bounds(radius);
        fit_distance_for_view(radius, 1.0).max(nearest)
    })
}

/// The facet finishes of `design`'s stone (solved as `masts`): the frosted girdle band, and
/// each tier the design frosts.
fn finish_spec(design: &Design, planes: &[GpuFacetPlane], masts: &[SolvedTier]) -> FinishSpec {
    let frosted = design.frosted_planes_from_solved(masts);
    if !frosted.is_empty() {
        let finishes =
            facet_finishes_with_frosted(planes, design.render_effects.girdle_frosted, &frosted);
        if !finishes.is_empty() {
            return FinishSpec::PerFacet(
                finishes
                    .iter()
                    .map(|finish| *finish == FacetFinish::Frosted)
                    .collect(),
            );
        }
    }
    if design.render_effects.girdle_frosted {
        FinishSpec::FrostedGirdle
    } else {
        FinishSpec::AllPolished
    }
}

/// The concave tools cut out of `design`'s stone (solved as `masts`), as the live view cuts
/// its own; empty for a stone without concave tiers.
fn design_tools(design: &Design, masts: &[SolvedTier]) -> Vec<ToolPrimitive> {
    if design.concave_tiers.is_empty() {
        return Vec::new();
    }
    let Some(aligned) = AlignedMasts::new(design, masts) else {
        return Vec::new();
    };
    design.tools_for_scoring(&design.planes_from_aligned(&aligned))
}

/// "Refresh Pictures": makes the shown run's pictures again under the 3D view's light now,
/// and the run keeps that light. The figures and the run are not touched.
pub(super) fn refresh(ctx: &Ctx) {
    let Some(run) = shown_run() else {
        return;
    };
    // A queue in flight is dropped first, so the pool is free to build the view's light.
    stills::cancel_all(ctx);
    // No light to take (the pool is leased by an export, or the view has no light now).
    let Some(spec) = live_light(ctx) else {
        return;
    };
    *run.light.borrow_mut() = Some(spec);
    // The tiles go back to their solid stand-ins; the queue traces the pictures anew.
    with_rt(|rt| rt.pictures = None);
    push::push_all(ctx);
    start_pictures(ctx);
}

/// A still request of the run `run_id` ended: the picture takes the place of the stand-in of its
/// tile, or `None` (it could not be traced) settles the tile as failed and leaves the stand-in.
/// The view is pushed when the tile changed; a request of a run that is no longer shown is
/// dropped.
fn land(ctx: &Ctx, run_id: u64, tag: StillTag, image: Option<Image>) {
    let changed = with_rt(|rt| {
        let Some(level) = rt.levels.last().filter(|level| level.run.id == run_id) else {
            return false;
        };
        let path_index = match tag {
            StillTag::Card(id, _) => level.run.result.paths.iter().position(|path| path.id == id),
            StillTag::Base(_) | StillTag::Detail(_, _) => None,
        };
        let Some(set) = rt.pictures.as_mut().filter(|set| set.run_id == run_id) else {
            return false;
        };
        match (tag, image) {
            (StillTag::Base(kind), Some(image)) => set.set_base_picture(kind, image),
            (StillTag::Base(kind), None) => set.render_failed_base(kind_index(kind)),
            (StillTag::Card(_, kind), Some(image)) => {
                path_index.is_some_and(|index| set.set_card_picture(index, kind, image))
            }
            (StillTag::Card(_, kind), None) => {
                path_index.is_some_and(|index| set.render_failed_card(index, kind_index(kind)))
            }
            // The detail page's traced maps are not part of the card pictures.
            (StillTag::Detail(_, _), _) => false,
        }
    });
    if changed {
        push::push_all(ctx);
    }
}
