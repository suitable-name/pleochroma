//! The pictures of the cards and of the "Your design now" tile.
//!
//! A card is usable at once: the pictures start as the solid raster of the stone (table up),
//! tagged "Tracing...", and the traced pictures replace them one by one. One worker thread makes
//! them in order (the base first, then the cards from the first), the newest request cancels the
//! older one, and nothing here blocks the figures. The traced pictures use the preview renderer's
//! own tracer (the CPU one) under the viewport's lighting, taken once when a run starts
//! ([`PictureLight`]) and kept with the result; a face-up picture and a picture tilted to the
//! card's rocked pose are made per card, and the base design at that pose beside it for the hover
//! swap.

use super::{
    run::start_thread,
    state::{About, Status, with_panel},
};
use crate::{
    MainWindow, PathsPictures,
    bridge::{
        StopCheck,
        export_thread::{SceneSnapshot, TrayOptions, batch::render_batch_with_threads},
        pixel_buffer::rgba_image,
        preview_render::{PreviewView, StandIn, preview_distance},
        render_effects::{drawn_material, stone_scene_effects},
        render_thread::{LightStamp, PhysicsColors, RenderContext},
        solve_note::SOLVE_NOTE,
    },
    gui::{
        background::{CancelOnDrop, guarded},
        solid_preview::cut_slider::cut_geometry,
        window_local::window_local,
    },
};
use glam::Vec3;
use pleochroma::{
    color::metrics::{PROFILE_AZIMUTHS_DEG, small_tilt::small_tilt_camera},
    geometry::facet_finishes_with_frosted,
    optics::{
        materials::GemMaterial,
        raytracer::{
            Camera, DEFAULT_FOV_DEG, DEFAULT_MAX_BOUNCES, FrameSolveReport,
            LightingPreset, surface::FacetingMachine, transport::PreparedMaterialError,
        },
    },
    render_setup::StonePose,
    renderer::{
        engine::EngineSpec,
        env_map::{EnvironmentMap, HdrOrientation},
        tonemap::tonemap_to_rgba,
    },
};
use pleochroma_cut_core::{Design, StoneRenderEffects};
use pleochroma_editor::explore_view::{
    figures::{SOLID_EDGE, TRACE_EDGE, TRACE_SPP},
    text::{PICTURE_FAILED_TAG, PICTURE_TRACING_TAG},
};
#[cfg(test)]
use pleochroma_net::scene::effects::EdgeSpec;
use pleochroma_net::scene::effects::SceneEffects;
use pleochroma_solid::preview::StoneGeometryBuf;
use slint::{ComponentHandle, Image, SharedPixelBuffer, SharedString};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

/// The viewport's lighting, as a result's pictures were made under it.
///
/// Taken once when a run starts and kept with the result: the pictures of a restored result keep
/// the light they were made under, and "Refresh Pictures" takes the viewport's light again.
#[derive(Clone)]
pub(super) struct PictureLight {
    light_yaw: f32,
    light_pitch: f32,
    preset: LightingPreset,
    exposure: f32,
    backdrop: f32,
    surface_glare: f32,
    head_shadow_deg: f32,
    stone_shadow: bool,
    tray_reflection: f32,
    env_map: Option<Arc<EnvironmentMap>>,
    hdr_orientation: HdrOrientation,
    /// The user's faceting machine, which the surface finish of a design is traced with.
    machine: FacetingMachine,
    /// The catalogue's physics color data; each picture takes its own material's.
    physics_colors: PhysicsColors,
    /// What tells this light from another one.
    stamp: LightStamp,
}

impl std::fmt::Debug for PictureLight {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PictureLight")
            .field("preset", &self.preset)
            .field("hdr", &self.env_map.is_some())
            .finish_non_exhaustive()
    }
}

impl PictureLight {
    /// The viewport's lighting as the render context holds it now (the way an export captures it).
    #[must_use]
    pub(super) fn capture(ctx: &Mutex<RenderContext>) -> Self {
        let guard = ctx.lock().unwrap_or_else(PoisonError::into_inner);
        Self {
            light_yaw: guard.light_yaw,
            light_pitch: guard.light_pitch,
            preset: guard.lighting_preset,
            exposure: guard.effective_exposure(),
            backdrop: guard.backdrop.resolve(
                guard.lighting_preset,
                guard.light_yaw,
                guard.light_pitch,
            ),
            surface_glare: guard.surface_glare,
            head_shadow_deg: guard.head_shadow_deg,
            stone_shadow: guard.switches.stone_shadow,
            tray_reflection: guard.tray_reflection,
            env_map: guard.env_map.clone(),
            hdr_orientation: if guard.env_map.is_some() {
                guard.hdr_orientation()
            } else {
                HdrOrientation::default()
            },
            machine: guard.faceting_machine,
            physics_colors: guard.physics_colors(),
            stamp: guard.light_stamp(),
        }
    }

    /// Whether `other` is the same light.
    #[must_use]
    pub(super) fn same_as(&self, other: &Self) -> bool {
        self.stamp == other.stamp
    }

    /// The scene of `shown` seen from `(yaw, pitch, distance)` under this light: the effects of
    /// the design ride in with it, as the main render takes them.
    fn scene(
        &self,
        shown: &PicturedStone,
        material: &GemMaterial,
        (yaw, pitch, distance): (f32, f32, f32),
    ) -> SceneSnapshot {
        let (stone, girdle_frosted) = (&shown.stone, shown.girdle_frosted);
        SceneSnapshot {
            camera_roll: 0.0,
            camera_pan: [0.0, 0.0],
            stone_pose: StonePose::IDENTITY,
            engine: EngineSpec::default(),
            optical_diagnostics: None,
            yaw,
            pitch,
            distance,
            light_yaw: self.light_yaw,
            light_pitch: self.light_pitch,
            material: drawn_material(material.clone(), &shown.render_effects),
            lighting_preset: self.preset,
            max_bounces: DEFAULT_MAX_BOUNCES,
            exposure: self.exposure,
            backdrop: self.backdrop,
            surface_glare: self.surface_glare,
            head_shadow_deg: self.head_shadow_deg,
            tray: TrayOptions::of(
                self.stone_shadow,
                self.tray_reflection,
                &stone.planes,
                &stone.tools,
            ),
            active_planes: stone.planes.clone(),
            tools: stone.tools.clone(),
            fluorescence: self.physics_colors.of(&material.name).unwrap_or_default(),
            facet_finishes: facet_finishes_with_frosted(
                &stone.planes,
                girdle_frosted,
                &stone.frosted,
            ),
            env_map: self.env_map.clone(),
            hdr_orientation: self.hdr_orientation,
            effects: shown.effects.clone(),
        }
    }
}

/// A design's stone as a picture traces it: the planes and tools, the girdle finish and the render
/// effects of the design (inclusions, structure, surface finish, abraded edge), derived the way the
/// main render derives them ([`stone_scene_effects`]).
struct PicturedStone {
    stone: StoneGeometryBuf,
    girdle_frosted: bool,
    effects: SceneEffects,
    /// The haze and rounded edges the pictured material takes ([`drawn_material`]).
    render_effects: StoneRenderEffects,
}

/// `design` as a picture traces it under `light`, with `material` before the inclusion choice.
///
/// Solves the design: runs on the pictures' worker thread only. `None` for a design that does not
/// solve (its tile reports a failure, never a blank stone).
fn pictured(
    design: &Design,
    material: &GemMaterial,
    light: &PictureLight,
) -> Option<PicturedStone> {
    let solved = design.solve().ok()?;
    let stone = cut_geometry(design, Some(&solved), None);
    let effects = stone_scene_effects(
        design,
        Some(&solved),
        &stone.planes,
        material,
        &light.machine,
    );
    Some(PicturedStone {
        stone,
        girdle_frosted: design.render_effects.girdle_frosted,
        effects,
        render_effects: design.render_effects,
    })
}

/// Which picture of a slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Which {
    /// The face-up picture.
    Face,
    /// The picture at the rocked pose.
    Rocked,
    /// The base design at the card's rocked pose.
    BaseRocked,
}

impl Which {
    const fn index(self) -> usize {
        match self {
            Self::Face => 0,
            Self::Rocked => 1,
            Self::BaseRocked => 2,
        }
    }
}

/// One tile: the base design's, or the card at an index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Slot {
    /// "Your design now".
    Base,
    /// The card of the path with this id.
    Card(u32),
}

/// What one tile's pictures are made of.
#[derive(Debug, Clone)]
pub(super) struct PictureJob {
    /// The tile.
    pub slot: Slot,
    /// The design shown (the base design for the base tile).
    pub design: Arc<Design>,
    /// The profile axis of the rocked pose.
    pub axis: u32,
    /// The tilt of the rocked pose in degrees, -10 or 10.
    pub tilt_deg: i32,
}

/// The pictures of one tile on the UI thread.
#[derive(Clone, Default)]
struct PicSet {
    images: [Image; 3],
    traced: [bool; 3],
    /// The pictures whose trace failed.
    failed: [bool; 3],
}

impl PicSet {
    /// Marks every picture that is not traced as failed, so the tile ends in its failure tag (the
    /// worker died before it could say which pictures it had left).
    fn fail_unsettled(&mut self) {
        for at in 0..self.traced.len() {
            if !self.traced[at] {
                self.failed[at] = true;
            }
        }
    }

    /// The tile's pictures; `is_base` marks the base tile, which has no "base at the card's pose"
    /// picture (it is the base), so only its face-up and rocked pictures count as traced.
    fn model(&self, is_base: bool) -> PathsPictures {
        let counted = if is_base { 2 } else { 3 };
        let all = self.traced[..counted].iter().all(|done| *done);
        let settled = (0..counted).all(|at| self.traced[at] || self.failed[at]);
        PathsPictures {
            face: self.images[0].clone(),
            rocked: self.images[1].clone(),
            base_rocked: self.images[2].clone(),
            tag: if all {
                SharedString::new()
            } else if settled {
                SharedString::from(PICTURE_FAILED_TAG)
            } else {
                SharedString::from(PICTURE_TRACING_TAG)
            },
        }
    }
}

/// The pictures kept for the shown result.
#[derive(Default)]
struct Pictures {
    epoch: u64,
    base: PicSet,
    cards: BTreeMap<u32, PicSet>,
    cancel: Option<CancelOnDrop>,
    /// The worker never ran or died: "Refresh Pictures" offers to make them again.
    lost: bool,
}

impl Pictures {
    /// Fails what is not traced, when `epoch` is still the shown result's; `true` when it was.
    fn fail_unsettled(&mut self, epoch: u64) -> bool {
        if self.epoch != epoch {
            return false;
        }
        self.lost = true;
        self.cancel = None;
        self.base.fail_unsettled();
        self.cards.values_mut().for_each(PicSet::fail_unsettled);
        true
    }
}

window_local! {
    /// The pictures of the shown result.
    static PICS: Pictures, holds: |_| false;
}

/// The number of the next set of pictures. It never repeats, so a late picture of an older set,
/// of an earlier window too, is dropped.
static NEXT_PICTURES: AtomicU64 = AtomicU64::new(1);

fn next_pictures() -> u64 {
    NEXT_PICTURES.fetch_add(1, Ordering::Relaxed)
}

/// The base tile's pictures and the cards' (the paths `order` names) as model structs.
#[must_use]
pub(super) fn models(order: &[u32]) -> (PathsPictures, Vec<PathsPictures>) {
    PICS.with(|pics| {
        let cards = order
            .iter()
            .map(|id| {
                pics.cards
                    .get(id)
                    .map_or_else(PathsPictures::default, |set| set.model(false))
            })
            .collect();
        (pics.base.model(true), cards)
    })
}

/// Whether the worker of the shown pictures never ran or died.
#[must_use]
pub(super) fn worker_lost() -> bool {
    PICS.with(|pics| pics.lost)
}

/// Drops every picture and stops the worker.
pub(super) fn clear() {
    PICS.with_mut(|pics| {
        pics.cancel = None;
        pics.epoch = next_pictures();
        pics.base = PicSet::default();
        pics.cards.clear();
        pics.lost = false;
    });
}

/// Starts the pictures of a result: `jobs` in the order given (the base tile first).
pub(super) fn start(
    ui: &MainWindow,
    material: &Arc<GemMaterial>,
    light: &PictureLight,
    base: &Arc<Design>,
    jobs: Vec<PictureJob>,
) {
    clear();
    let cancel = CancelOnDrop::new();
    let stop = cancel.shared();
    let epoch = PICS.with_mut(|pics| {
        pics.cards = jobs
            .iter()
            .filter_map(|job| match job.slot {
                Slot::Card(id) => Some((id, PicSet::default())),
                Slot::Base => None,
            })
            .collect();
        pics.cancel = Some(cancel);
        pics.epoch
    });
    let (ui_weak, material, base) = (ui.as_weak(), Arc::clone(material), Arc::clone(base));
    let light = light.clone();
    let spawned = start_thread("paths-pictures", move || {
        // What the traced pictures lost to failed field solves, for the panel's status.
        let lost = RefCell::new(FrameSolveReport::default());
        let deliver = |slot: Slot, which: Which, rgba: Vec<u8>, edge: u32, traced: bool| {
            let _ = ui_weak.upgrade_in_event_loop(move |ui| {
                land(&ui, epoch, slot, which, &rgba, edge, traced);
            });
        };
        let failed = |slot: Slot, which: Which| {
            let _ = ui_weak.upgrade_in_event_loop(move |ui| {
                land_failed(&ui, epoch, slot, which);
            });
        };
        // A panic ends every tile that is still tracing in its
        // failure tag instead of leaving "Tracing..." for good.
        let made = guarded("paths-pictures", || {
            make_pictures(
                &base,
                &jobs,
                (&stop, &lost, &render_batch_with_threads),
                (&deliver, &failed),
                (&material, &light),
            );
        });
        if made.is_err() {
            let _ = ui_weak.upgrade_in_event_loop(move |ui| worker_gone(&ui, epoch));
        }
        if !lost.borrow().is_clean() {
            let _ = ui_weak.upgrade_in_event_loop(move |ui| land_lost_light(&ui, epoch));
        }
    });
    if let Err(error) = spawned {
        tracing::warn!("The pictures of the paths could not be started: {error}");
        // No worker, no pictures: the tiles say so.
        worker_gone(ui, epoch);
    }
}

/// The worker of the pictures of `epoch` never ran or died: what it had not traced has failed,
/// and "Refresh Pictures" is offered.
fn worker_gone(ui: &MainWindow, epoch: u64) {
    if PICS.with_mut(|pics| pics.fail_unsettled(epoch)) {
        if let Some(deps) = super::deps() {
            super::actions::mark_light_difference(&deps);
        }
        super::view::push_all(ui);
    }
}

/// What traces a CPU batch: [`render_batch_with_threads`], which the tests replace.
type BatchTracer<'t> = &'t dyn Fn(
    (u32, u32),
    u32,
    u32,
    &Camera,
    &SceneSnapshot,
    &mut [Vec3],
    (usize, StopCheck<'_>),
) -> Result<FrameSolveReport, PreparedMaterialError>;

/// [`make_all`] with the pictures' own solver and trace, as the worker of [`start`] runs it:
/// `cancel` ends the run, `tracer` traces and `lost` collects what the traces lost.
fn make_pictures(
    base: &Design,
    jobs: &[PictureJob],
    (cancel, lost, tracer): (&AtomicBool, &RefCell<FrameSolveReport>, BatchTracer<'_>),
    sinks: (Deliver<'_>, Failed<'_>),
    (material, light): (&GemMaterial, &PictureLight),
) {
    let solve = |design: &Design| pictured(design, material, light);
    let trace_at = |shown: &PicturedStone, axis, tilt| {
        trace(shown, material, light, (axis, tilt), (cancel, tracer)).map(|(rgba, report)| {
            lost.borrow_mut().merge(report);
            rgba
        })
    };
    let makers = Makers {
        solve: &solve,
        trace: &trace_at,
    };
    make_all(base, jobs, cancel, sinks, &makers);
}

/// Says in the panel's status box that the traced pictures of this result lost light.
fn land_lost_light(ui: &MainWindow, epoch: u64) {
    if PICS.with(|pics| pics.epoch != epoch) {
        return;
    }
    with_panel(|panel| {
        panel.status = Some(Status {
            text: format!("{SOLVE_NOTE}."),
            about: About::Pictures,
        });
    });
    super::view::push_all(ui);
}

/// Makes the solid stand-ins of every tile, then the traced pictures one by one.
///
/// Each design is solved once, and the geometry made for its stand-in is
/// the one its trace uses; the stand-in pixels come straight from the rasterizer (no PNG round
/// trip); cancellation is checked before every design and after every trace; a trace that fails
/// is reported to `failed` instead of being skipped silently.
fn make_all(
    base: &Design,
    jobs: &[PictureJob],
    cancel: &AtomicBool,
    (deliver, failed): (Deliver<'_>, Failed<'_>),
    makers: &Makers<'_>,
) {
    // The base design is solved once; its tile and every card's "base at this pose" reuse it.
    let base_shown = (makers.solve)(base);
    let base_solid = base_shown
        .as_ref()
        .and_then(|shown| solid_rgba(&shown.stone));
    let mut own_shown: Vec<Option<PicturedStone>> = Vec::with_capacity(jobs.len());
    for job in jobs {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let own = match job.slot {
            Slot::Base => None,
            Slot::Card(_) => (makers.solve)(&job.design),
        };
        let solid = match job.slot {
            Slot::Base => base_solid.clone(),
            Slot::Card(_) => own
                .as_ref()
                .and_then(|shown| solid_rgba(&shown.stone))
                .or_else(|| base_solid.clone()),
        };
        for which in [Which::Face, Which::Rocked] {
            if let Some(rgba) = &solid {
                deliver(job.slot, which, rgba.clone(), SOLID_EDGE, false);
            }
        }
        if let (Slot::Card(_), Some(rgba)) = (job.slot, &base_solid) {
            deliver(job.slot, Which::BaseRocked, rgba.clone(), SOLID_EDGE, false);
        }
        own_shown.push(own);
    }
    let mut base_poses: BTreeMap<(u32, i32), Vec<u8>> = BTreeMap::new();
    for (job, own) in jobs.iter().zip(&own_shown) {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let shown = match job.slot {
            Slot::Base => base_shown.as_ref(),
            Slot::Card(_) => own.as_ref(),
        };
        let Some(shown) = shown else {
            // A design that does not solve has no picture: its tile says so.
            for which in pictures_of(job.slot) {
                failed(job.slot, *which);
            }
            continue;
        };
        let pose = (job.axis, job.tilt_deg);
        let faces = [(Which::Face, (0, 0)), (Which::Rocked, pose)];
        for (which, (axis, tilt)) in faces {
            match (makers.trace)(shown, axis, tilt) {
                Some(rgba) => deliver(job.slot, which, rgba, TRACE_EDGE, true),
                // A cancelled trace has no picture and has not failed.
                None if cancel.load(Ordering::Relaxed) => return,
                None => failed(job.slot, which),
            }
        }
        if matches!(job.slot, Slot::Card(_)) {
            if !base_poses.contains_key(&pose)
                && let Some(base_shown) = &base_shown
                && let Some(rgba) = (makers.trace)(base_shown, pose.0, pose.1)
            {
                base_poses.insert(pose, rgba);
            }
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            match base_poses.get(&pose) {
                Some(rgba) => deliver(job.slot, Which::BaseRocked, rgba.clone(), TRACE_EDGE, true),
                None => failed(job.slot, Which::BaseRocked),
            }
        }
    }
}

/// What delivers a picture to the UI thread: the tile, which picture, the RGBA bytes, their edge
/// and whether they are traced (else a solid stand-in).
type Deliver<'a> = &'a dyn Fn(Slot, Which, Vec<u8>, u32, bool);

/// What reports a picture that could not be made.
type Failed<'a> = &'a dyn Fn(Slot, Which);

/// What traces a stone at a profile axis and a tilt; `None` when the trace fails.
type Tracer<'a> = &'a dyn Fn(&PicturedStone, u32, i32) -> Option<Vec<u8>>;

/// What [`make_all`] solves and traces with; the worker passes the real ones, the tests count and
/// break them.
struct Makers<'a> {
    /// Solves a design for its picture; `None` when it does not solve.
    solve: &'a dyn Fn(&Design) -> Option<PicturedStone>,
    /// Traces a stone at a profile axis and a tilt; `None` when the trace fails.
    trace: Tracer<'a>,
}

/// The pictures a tile has: the base tile has no "base at the card's pose".
const fn pictures_of(slot: Slot) -> &'static [Which] {
    match slot {
        Slot::Base => &[Which::Face, Which::Rocked],
        Slot::Card(_) => &[Which::Face, Which::Rocked, Which::BaseRocked],
    }
}

/// The solid raster of `stone`, table up, as RGBA bytes; `None` when it does not close.
fn solid_rgba(stone: &StoneGeometryBuf) -> Option<Vec<u8>> {
    let rgba = StandIn::new(&stone.planes, &stone.tools, SOLID_EDGE)
        .and_then(|mut stand_in| stand_in.rgba(PreviewView::Top))
        .inspect_err(|error| tracing::warn!("A path's solid stand-in was not drawn: {error}"))
    .ok()?;
    (rgba.len() == (SOLID_EDGE * SOLID_EDGE * 4) as usize).then_some(rgba)
}

/// The camera `(yaw, pitch)` of a pose: the profile axis' azimuth, tilted `tilt_deg` from table up,
/// exactly as the tilt profile poses the stone at that azimuth and tilt (`small_tilt_camera`).
#[must_use]
pub(super) fn pose_camera(axis: u32, tilt_deg: i32) -> (f32, f32) {
    let azimuth = usize::try_from(axis)
        .ok()
        .and_then(|index| PROFILE_AZIMUTHS_DEG.get(index))
        .copied()
        .unwrap_or(0.0);
    small_tilt_camera(azimuth, tilt_deg as f32)
}

/// The traced picture of `stone` at a pose under `light`, as RGBA bytes; `None` when the pose
/// does not make a camera, or `cancel` was raised before the trace ended (it is read before
/// every sample).
fn trace(
    shown: &PicturedStone,
    material: &GemMaterial,
    light: &PictureLight,
    (axis, tilt_deg): (u32, i32),
    (cancel, tracer): (&AtomicBool, BatchTracer<'_>),
) -> Option<(Vec<u8>, FrameSolveReport)> {
    let (yaw, pitch) = pose_camera(axis, tilt_deg);
    let distance = preview_distance(&shown.stone.planes);
    let scene = light.scene(shown, material, (yaw, pitch, distance));
    let camera = Camera::new(yaw, pitch, distance, DEFAULT_FOV_DEG).ok()?;
    let edge = TRACE_EDGE as usize;
    let mut accum = vec![Vec3::ZERO; edge * edge];
    // A material the preparation refuses has no picture.
    let threads = std::thread::available_parallelism().map_or(8, std::num::NonZero::get);
    let stop = || cancel.load(Ordering::Relaxed);
    let lost = tracer(
        (TRACE_EDGE, TRACE_EDGE),
        TRACE_SPP,
        0,
        &camera,
        &scene,
        &mut accum,
        (threads, &stop),
    )
    .ok()?;
    if stop() {
        return None;
    }
    Some((tonemap_to_rgba(&accum, 1.0 / TRACE_SPP as f32), lost))
}

/// A picture could not be traced: the tile keeps its stand-in and says so.
fn land_failed(ui: &MainWindow, epoch: u64, slot: Slot, which: Which) {
    let marked = PICS.with_mut(|pics| {
        if pics.epoch != epoch {
            return false;
        }
        let set = match slot {
            Slot::Base => Some(&mut pics.base),
            Slot::Card(id) => pics.cards.get_mut(&id),
        };
        set.is_some_and(|set| {
            set.failed[which.index()] = true;
            true
        })
    });
    if marked {
        super::view::push_pictures(ui);
    }
}

/// A picture arrives: keeps it when it answers the current result, and shows it.
fn land(
    ui: &MainWindow,
    epoch: u64,
    slot: Slot,
    which: Which,
    rgba: &[u8],
    edge: u32,
    traced: bool,
) {
    let expected = (edge as usize) * (edge as usize) * 4;
    if rgba.len() != expected {
        return;
    }
    let image = rgba_image(SharedPixelBuffer::clone_from_slice(rgba, edge, edge));
    let kept = PICS.with_mut(|pics| {
        if pics.epoch != epoch {
            return false;
        }
        let set = match slot {
            Slot::Base => Some(&mut pics.base),
            Slot::Card(id) => pics.cards.get_mut(&id),
        };
        let Some(set) = set else {
            return false;
        };
        // A solid stand-in never replaces a traced picture.
        if set.traced[which.index()] && !traced {
            return false;
        }
        set.images[which.index()] = image;
        set.traced[which.index()] = traced;
        true
    });
    if kept {
        super::view::push_pictures(ui);
    }
}

#[cfg(test)]
mod tests;
