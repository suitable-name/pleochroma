//! The pictures of the cards and of the "Your design now" tile.
//!
//! A card is usable at once: the pictures start as the solid raster of the stone (table up),
//! tagged "Tracing…", and the traced pictures replace them one by one. One worker thread makes
//! them in order (the base first, then the cards from the first), the newest request cancels the
//! older one, and nothing here blocks the figures. The traced pictures use the preview renderer's
//! own tracer (the CPU one) under the viewport's lighting, taken once when a run starts
//! ([`PictureLight`]) and kept with the result; a face-up picture and a picture tilted to the
//! card's rocked pose are made per card, and the base design at that pose beside it for the hover
//! swap.

use crate::{
    MainWindow, PathsPictures,
    bridge::{
        export_thread::{SceneSnapshot, batch::render_batch},
        pixel_buffer::rgba_image,
        preview_render::{PreviewView, render_view_solid_with_tools},
        render_thread::RenderContext,
    },
    gui::solid_preview::cut_slider::cut_geometry,
};
use glam::Vec3;
use pleochroma::{
    color::metrics::{PROFILE_AZIMUTHS_DEG, small_tilt::small_tilt_camera},
    geometry::facet_finishes_with_frosted,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, DEFAULT_FOV_DEG, DEFAULT_MAX_BOUNCES, DEFAULT_POSE, LightingPreset},
    },
    render_setup::StonePose,
    renderer::{
        engine::EngineSpec,
        env_map::{EnvironmentMap, HdrOrientation},
        tonemap::tonemap_to_rgba,
    },
};
use pleochroma_cut_core::Design;
use pleochroma_editor::explore_view::text::PICTURE_TRACING_TAG;
use pleochroma_net::scene::effects::SceneEffects;
use pleochroma_solid::preview::{
    StoneGeometryBuf,
    camera::{fit_distance_for_view, orbit_distance_bounds, planar_bounding_radius},
};
use slint::{ComponentHandle, Image, SharedPixelBuffer, SharedString};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

/// The edge of a traced picture, in pixels.
const TRACE_EDGE: u32 = 256;

/// The edge of the solid raster stand-in, in pixels.
const SOLID_EDGE: u32 = 200;

/// Samples per pixel of a traced card picture. A start value.
const TRACE_SPP: u32 = 24;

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
            stone_shadow: guard.stone_shadow,
            tray_reflection: guard.tray_reflection,
            env_map: guard.env_map.clone(),
            hdr_orientation: if guard.env_map.is_some() {
                guard.hdr_orientation()
            } else {
                HdrOrientation::default()
            },
        }
    }

    /// Whether `other` is the same light.
    #[must_use]
    pub(super) fn same_as(&self, other: &Self) -> bool {
        let numbers = [
            (self.light_yaw, other.light_yaw),
            (self.light_pitch, other.light_pitch),
            (self.exposure, other.exposure),
            (self.backdrop, other.backdrop),
            (self.surface_glare, other.surface_glare),
            (self.head_shadow_deg, other.head_shadow_deg),
            (self.tray_reflection, other.tray_reflection),
        ];
        let same_map = match (&self.env_map, &other.env_map) {
            (None, None) => true,
            (Some(left), Some(right)) => Arc::ptr_eq(left, right),
            _ => false,
        };
        numbers
            .iter()
            .all(|(left, right)| left.to_bits() == right.to_bits())
            && self.preset == other.preset
            && self.stone_shadow == other.stone_shadow
            && self.hdr_orientation == other.hdr_orientation
            && same_map
    }

    /// The scene of `stone` seen from `(yaw, pitch, distance)` under this light.
    fn scene(
        &self,
        stone: &StoneGeometryBuf,
        material: &GemMaterial,
        (yaw, pitch, distance): (f32, f32, f32),
    ) -> SceneSnapshot {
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
            material: material.clone(),
            lighting_preset: self.preset,
            max_bounces: DEFAULT_MAX_BOUNCES,
            exposure: self.exposure,
            backdrop: self.backdrop,
            surface_glare: self.surface_glare,
            head_shadow_deg: self.head_shadow_deg,
            stone_shadow: self.stone_shadow,
            tray_reflection: self.tray_reflection,
            stone_closed: SceneSnapshot::stone_closed_for(
                self.stone_shadow,
                self.tray_reflection,
                &stone.planes,
                &stone.tools,
            ),
            active_planes: stone.planes.clone(),
            tools: stone.tools.clone(),
            fluorescence: Arc::default(),
            facet_finishes: facet_finishes_with_frosted(&stone.planes, false, &stone.frosted),
            env_map: self.env_map.clone(),
            hdr_orientation: self.hdr_orientation,
            effects: SceneEffects::default(),
        }
    }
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
}

impl PicSet {
    /// The tile's pictures; `is_base` marks the base tile, which has no "base at the card's pose"
    /// picture (it is the base), so only its face-up and rocked pictures count as traced.
    fn model(&self, is_base: bool) -> PathsPictures {
        let counted = if is_base {
            &self.traced[..Which::BaseRocked.index()]
        } else {
            &self.traced[..]
        };
        let all = counted.iter().all(|done| *done);
        PathsPictures {
            face: self.images[0].clone(),
            rocked: self.images[1].clone(),
            base_rocked: self.images[2].clone(),
            tag: if all {
                SharedString::new()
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
    cancel: Option<Arc<AtomicBool>>,
}

thread_local! {
    static PICS: RefCell<Pictures> = RefCell::new(Pictures::default());
}

/// The base tile's pictures and the cards' (the paths `order` names) as model structs.
#[must_use]
pub(super) fn models(order: &[u32]) -> (PathsPictures, Vec<PathsPictures>) {
    PICS.with(|cell| {
        let pics = cell.borrow();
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

/// Drops every picture and stops the worker.
pub(super) fn clear() {
    PICS.with(|cell| {
        let mut pics = cell.borrow_mut();
        if let Some(cancel) = pics.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        pics.epoch = pics.epoch.wrapping_add(1);
        pics.base = PicSet::default();
        pics.cards.clear();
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
    let cancel = Arc::new(AtomicBool::new(false));
    let epoch = PICS.with(|cell| {
        let mut pics = cell.borrow_mut();
        pics.cards = jobs
            .iter()
            .filter_map(|job| match job.slot {
                Slot::Card(id) => Some((id, PicSet::default())),
                Slot::Base => None,
            })
            .collect();
        pics.cancel = Some(Arc::clone(&cancel));
        pics.epoch
    });
    let (ui_weak, material, base) = (ui.as_weak(), Arc::clone(material), Arc::clone(base));
    let light = light.clone();
    let spawned = thread::Builder::new()
        .name("paths-pictures".to_owned())
        .spawn(move || {
            let deliver = |slot: Slot, which: Which, rgba: Vec<u8>, edge: u32, traced: bool| {
                let _ = ui_weak.upgrade_in_event_loop(move |ui| {
                    land(&ui, epoch, slot, which, &rgba, edge, traced);
                });
            };
            make_all(&material, &light, &base, &jobs, &cancel, &deliver);
        });
    if spawned.is_err() {
        tracing::warn!("The pictures of the paths could not be started.");
    }
}

/// Makes the solid stand-ins of every tile, then the traced pictures one by one.
fn make_all(
    material: &GemMaterial,
    light: &PictureLight,
    base: &Design,
    jobs: &[PictureJob],
    cancel: &AtomicBool,
    deliver: &dyn Fn(Slot, Which, Vec<u8>, u32, bool),
) {
    let base_stone = cut_geometry(base, None, None);
    let base_solid = solid_rgba(&base_stone);
    for job in jobs {
        let stone = cut_geometry(&job.design, None, None);
        let solid = solid_rgba(&stone).or_else(|| base_solid.clone());
        for which in [Which::Face, Which::Rocked] {
            if let Some(rgba) = &solid {
                deliver(job.slot, which, rgba.clone(), SOLID_EDGE, false);
            }
        }
        if let (Slot::Card(_), Some(rgba)) = (job.slot, &base_solid) {
            deliver(job.slot, Which::BaseRocked, rgba.clone(), SOLID_EDGE, false);
        }
    }
    let mut base_poses: BTreeMap<(u32, i32), Vec<u8>> = BTreeMap::new();
    for job in jobs {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let stone = cut_geometry(&job.design, None, None);
        let pose = (job.axis, job.tilt_deg);
        let faces = [(Which::Face, (0, 0)), (Which::Rocked, pose)];
        for (which, (axis, tilt)) in faces {
            let rgba = trace(&stone, material, light, axis, tilt);
            deliver(job.slot, which, rgba, TRACE_EDGE, true);
        }
        if matches!(job.slot, Slot::Card(_)) {
            let rgba = base_poses
                .entry(pose)
                .or_insert_with(|| trace(&base_stone, material, light, pose.0, pose.1))
                .clone();
            deliver(job.slot, Which::BaseRocked, rgba, TRACE_EDGE, true);
        }
    }
}

/// The solid raster of `stone`, table up, as RGBA bytes; `None` when it does not close.
fn solid_rgba(stone: &StoneGeometryBuf) -> Option<Vec<u8>> {
    let png =
        render_view_solid_with_tools(&stone.planes, &stone.tools, SOLID_EDGE, PreviewView::Top)?;
    let decoded = image::load_from_memory(&png).ok()?.to_rgba8();
    (decoded.dimensions() == (SOLID_EDGE, SOLID_EDGE)).then(|| decoded.into_raw())
}

/// The camera distance that fits the stone, as the catalogue previews fit it.
fn distance_of(stone: &StoneGeometryBuf) -> f32 {
    planar_bounding_radius(stone).map_or(DEFAULT_POSE.distance, |radius| {
        let (nearest, _) = orbit_distance_bounds(radius);
        fit_distance_for_view(radius, 1.0).max(nearest)
    })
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

/// The traced picture of `stone` at a pose under `light`, as RGBA bytes.
fn trace(
    stone: &StoneGeometryBuf,
    material: &GemMaterial,
    light: &PictureLight,
    axis: u32,
    tilt_deg: i32,
) -> Vec<u8> {
    let (yaw, pitch) = pose_camera(axis, tilt_deg);
    let distance = distance_of(stone);
    let scene = light.scene(stone, material, (yaw, pitch, distance));
    let camera = Camera::new(yaw, pitch, distance, DEFAULT_FOV_DEG);
    let edge = TRACE_EDGE as usize;
    let mut accum = vec![Vec3::ZERO; edge * edge];
    render_batch(
        TRACE_EDGE, TRACE_EDGE, TRACE_SPP, 0, &camera, &scene, &mut accum,
    );
    tonemap_to_rgba(&accum, 1.0 / TRACE_SPP as f32)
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
    let kept = PICS.with(|cell| {
        let mut pics = cell.borrow_mut();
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
mod tests {
    use super::*;

    #[test]
    fn base_tile_tag_clears_without_a_base_rocked_picture() {
        let mut set = PicSet::default();
        assert_eq!(set.model(true).tag.as_str(), PICTURE_TRACING_TAG);
        set.traced[Which::Face.index()] = true;
        set.traced[Which::Rocked.index()] = true;
        assert!(set.model(true).tag.is_empty());
    }

    #[test]
    fn card_tag_waits_for_all_three_pictures() {
        let mut set = PicSet::default();
        set.traced[Which::Face.index()] = true;
        set.traced[Which::Rocked.index()] = true;
        assert_eq!(set.model(false).tag.as_str(), PICTURE_TRACING_TAG);
        set.traced[Which::BaseRocked.index()] = true;
        assert!(set.model(false).tag.is_empty());
    }
}
