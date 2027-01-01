//! Tiled export composition after denoise/tone mapping, with frozen settings and pose.
//!
//! The pass traces 64-row tiles of the output, four samples per pixel. Tiles are
//! independent, so they are traced on every available core; each tile is composited into
//! its own rows of the picture, which makes the result identical to a sequential run.
//! The refusal, the companion text and the composition of a tile are
//! `pleochroma_editor::optical_view::export`, shared with the browser.
use crate::{bridge::export_thread::SceneSnapshot, gui::background::run_parts_reporting};
use pleochroma::{
    color::{
        ColorSpace,
        metrics::{
            MAX_DIAGNOSTIC_PIXELS, OpticalImageError, OpticalImageRequest, evaluate_optical_image,
        },
    },
    geometry::tool::StoneGeometry,
    optics::raytracer::{Camera, DEFAULT_FOV_DEG, EnvironmentSource, FacetFinish},
};
use pleochroma_cut_core::optimize::canonical_environment;
use pleochroma_editor::optical_view::{
    export::{self as shared, CompanionScene, ExportScene, compose_tile_rows, error_text},
    legend::{check_legend_fits, draw_legend},
};
use std::{
    num::NonZeroUsize,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

/// The tallest tile, in output rows (further limited by [`MAX_DIAGNOSTIC_PIXELS`]).
const MAX_TILE_ROWS: usize = 64;

/// The finished beauty picture a diagnostic pass is composited onto.
pub struct Picture<'a> {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The space `rgba` is encoded in; the overlay palette is converted to it.
    pub color_space: ColorSpace,
    /// `width * height * 4` bytes, tone-mapped and encoded. Changed in place.
    pub rgba: &'a mut [u8],
}

/// Why a picture got no diagnostics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiagnosticError {
    /// The scene cannot carry them; the sentence of [`refusal`].
    Refused(&'static str),
    /// The export was cancelled during the pass.
    Cancelled,
    /// The pass failed; the sentence for the cutter.
    Failed(String),
}

/// Why the diagnostics cannot be drawn on a picture of `scene`, or `None` when they can (or
/// when it does not ask for them).
///
/// Check this before any beauty render is queued: [`apply`] checks again before it traces.
#[must_use]
pub fn refusal(scene: &SceneSnapshot) -> Option<&'static str> {
    shared::refusal(&export_scene(scene))
}

/// Why a still of `size` pixels cannot carry the diagnostics of `scene`: [`refusal`], or a
/// picture too small for the whole legend. `None` when it can, or when none are asked for.
///
/// Check this before any beauty render is queued or started.
#[must_use]
pub fn still_refusal(scene: &SceneSnapshot, size: [u32; 2]) -> Option<String> {
    let style = scene.optical_diagnostics?;
    refusal(scene)
        .map(str::to_owned)
        .or_else(|| check_legend_fits(size, style).err())
}

/// What the refusal reads of `scene`.
fn export_scene(scene: &SceneSnapshot) -> ExportScene {
    ExportScene {
        optical_diagnostics: scene.optical_diagnostics,
        lighting_preset: scene.lighting_preset,
        has_hdr: scene.env_map.is_some(),
        has_planes: !scene.active_planes.is_empty(),
        stone_posed: !scene.stone_pose.is_identity(),
    }
}

/// What the companion text reads of `scene`.
fn companion_scene(scene: &SceneSnapshot) -> CompanionScene<'_> {
    CompanionScene {
        optical_diagnostics: scene.optical_diagnostics,
        material_name: &scene.material.name,
        lighting_preset: scene.lighting_preset,
        has_hdr: scene.env_map.is_some(),
        head_shadow_deg: scene.head_shadow_deg,
        distance: scene.distance,
        frosted: scene.facet_finishes.contains(&FacetFinish::Frosted),
        // The passes are traced here, natively, so their energies are computed.
        energy_computed: true,
    }
}

/// Which light the diagnostic classes are scored under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassLight {
    /// The light of the picture the classes are drawn on: the exports, which overlay it.
    Viewed,
    /// The tilt standard ([`canonical_environment`]), whatever the picture shows: the tilt
    /// hover preview, which explains a point of a curve scored under it.
    Standard,
}

/// The lighting the diagnostic classes are scored under, as `light` says: the standard, or
/// the scene's own HDR map or studio rig.
///
/// The metrics probe at a fixed exposure, so exposure is not part of it. The scene's tray
/// radiance is carried through but never read by the metrics (a window stays a window whatever
/// lies below the stone). An HDR map is turned by the scene's orientation for the render's own
/// camera yaw `cam_yaw`, so the classes are scored under the light the picture shows. The live
/// overlay reads the same scene values in `OpticalSnapshot::environment`.
#[must_use]
pub fn diagnostic_environment(
    scene: &SceneSnapshot,
    cam_yaw: f32,
    light: ClassLight,
) -> EnvironmentSource<'_> {
    if light == ClassLight::Standard {
        return canonical_environment();
    }
    scene.env_map.as_deref().map_or_else(
        || {
            scene
                .lighting_preset
                .studio(1.0, scene.light_yaw, scene.light_pitch)
                .with_backdrop(scene.backdrop)
                .with_surface_glare(scene.surface_glare)
                .with_head_shadow(scene.head_shadow_deg)
        },
        |map| {
            EnvironmentSource::hdr(map)
                .with_hdr_rotation(scene.hdr_orientation.rotation_for(cam_yaw))
        },
    )
}

/// How the pass is cut up and scheduled. The result must not depend on either number.
#[derive(Clone, Copy)]
struct Plan {
    tile_rows: usize,
    workers: usize,
}

/// [`apply`] for a still picture: the finished diagnostic picture also carries the legend of
/// its layers in a corner. A tilt video's frames do not (they share one legend file), so the
/// video export calls [`apply`].
///
/// # Errors
///
/// As [`apply`]; a legend that cannot be drawn is [`DiagnosticError::Failed`].
pub fn apply_still(
    scene: &SceneSnapshot,
    pose: [f32; 2],
    picture: Picture<'_>,
    cancel: &AtomicBool,
    report: &mut dyn FnMut(f32),
) -> Result<Option<String>, DiagnosticError> {
    let Picture {
        width,
        height,
        color_space,
        rgba,
    } = picture;
    let traced = Picture {
        width,
        height,
        color_space,
        rgba: &mut *rgba,
    };
    let metadata = apply(scene, pose, traced, cancel, report)?;
    if let Some(style) = scene.optical_diagnostics {
        draw_legend(rgba, [width, height], style, color_space, true)
            .map_err(DiagnosticError::Failed)?;
    }
    Ok(metadata)
}

/// Returns companion metadata; None means the opt-in was off and bytes were untouched.
///
/// `report` receives the finished fraction (0..=1) of the pass after each tile, on the
/// calling thread.
///
/// # Errors
///
/// [`DiagnosticError::Refused`] as [`refusal`] says, [`DiagnosticError::Cancelled`] when
/// `cancel` was raised during the pass, [`DiagnosticError::Failed`] for invalid dimensions or a
/// failed analysis.
pub fn apply(
    scene: &SceneSnapshot,
    pose: [f32; 2],
    picture: Picture<'_>,
    cancel: &AtomicBool,
    report: &mut dyn FnMut(f32),
) -> Result<Option<String>, DiagnosticError> {
    let workers = thread::available_parallelism().map_or(1, NonZeroUsize::get);
    apply_planned(
        scene,
        pose,
        picture,
        cancel,
        report,
        Plan {
            tile_rows: MAX_TILE_ROWS,
            workers,
        },
    )
}

fn apply_planned(
    scene: &SceneSnapshot,
    pose: [f32; 2],
    picture: Picture<'_>,
    cancel: &AtomicBool,
    report: &mut dyn FnMut(f32),
    plan: Plan,
) -> Result<Option<String>, DiagnosticError> {
    let Some(style) = scene.optical_diagnostics else {
        return Ok(None);
    };
    if let Some(reason) = refusal(scene) {
        return Err(DiagnosticError::Refused(reason));
    }
    let Picture {
        width,
        height,
        color_space,
        rgba,
    } = picture;
    let row_bytes = (width as usize).checked_mul(4);
    if width == 0
        || height == 0
        || row_bytes.and_then(|row| row.checked_mul(height as usize)) != Some(rgba.len())
    {
        return Err(DiagnosticError::Failed(
            "Invalid diagnostic export dimensions".into(),
        ));
    }
    let row_bytes = row_bytes.unwrap_or(4);
    let tile_rows = (MAX_DIAGNOSTIC_PIXELS / (width as usize)).min(plan.tile_rows);
    if tile_rows == 0 {
        return Err(DiagnosticError::Failed(
            "Diagnostic export exceeds tile memory budget".into(),
        ));
    }
    let camera = Camera::new(pose[0], pose[1], scene.distance, DEFAULT_FOV_DEG)
        .map_err(|error| {
            DiagnosticError::Failed(format!(
                "Diagnostic export: the camera is not valid: {error}"
            ))
        })?
        .with_roll(scene.camera_roll)
        .with_pan(scene.camera_pan);
    let environment = diagnostic_environment(scene, pose[0], ClassLight::Viewed);
    let render_tile = |y: usize, tile: &mut [u8]| -> Result<(), DiagnosticError> {
        let rows = tile.len() / row_bytes;
        let request = OpticalImageRequest {
            camera: &camera,
            width,
            height: u32::try_from(rows).map_err(|e| DiagnosticError::Failed(e.to_string()))?,
            samples: 4,
            projection_size: Some([width, height]),
            tile_origin: Some([
                0,
                u32::try_from(y).map_err(|e| DiagnosticError::Failed(e.to_string()))?,
            ]),
            geometry: StoneGeometry {
                planes: &scene.active_planes,
                tools: &scene.tools,
            },
            finishes: &scene.facet_finishes,
            material: &scene.material,
            environment,
            want_fire: style.layers[3],
            want_scintillation: style.scintillation,
            pose: Some([pose[0], pose[1], scene.distance]),
        };
        let map = evaluate_optical_image(&request, || cancel.load(Ordering::Acquire)).map_err(
            |e| match e {
                OpticalImageError::Cancelled => DiagnosticError::Cancelled,
                other => {
                    DiagnosticError::Failed(format!("Diagnostic export: {}", error_text(other)))
                }
            },
        )?;
        compose_tile_rows(tile, &map, style, color_space);
        Ok(())
    };
    let tiles: Vec<(usize, &mut [u8])> = rgba
        .chunks_mut(tile_rows * row_bytes)
        .enumerate()
        .map(|(index, tile)| (index * tile_rows, tile))
        .collect();
    trace_tiles(tiles, plan.workers, &render_tile, report)?;
    Ok(Some(shared::companion_text(
        &companion_scene(scene),
        Some(pose),
        width,
        height,
        style,
    )))
}

/// Renders one tile: its first row index and its rows of the picture.
///
/// The explicit lifetime lets the renderer borrow the scene and the cancel flag. A bare
/// `dyn Trait` here would default to `'static`.
type TileRenderer<'a> = dyn Fn(usize, &mut [u8]) -> Result<(), DiagnosticError> + Sync + 'a;

/// Runs `render_tile` for every tile on up to `workers` threads, reporting the finished
/// fraction on the calling thread. A failed tile stops the others; a cancelled one does not,
/// because the cancel flag ends every other tile by itself and a real failure among them is
/// still heard. The answer is the first failure in the order of the tiles, else
/// [`DiagnosticError::Cancelled`] when a tile was cancelled. Helpers the system refuses change
/// nothing but the time: the calling thread traces what is left.
fn trace_tiles(
    tiles: Vec<(usize, &mut [u8])>,
    workers: usize,
    render_tile: &TileRenderer<'_>,
    report: &mut dyn FnMut(f32),
) -> Result<(), DiagnosticError> {
    let tile_count = tiles.len();
    let tiles: Vec<_> = tiles.into_iter().map(Mutex::new).collect();
    let failed = AtomicBool::new(false);
    let trace = |n: usize| {
        if failed.load(Ordering::Acquire) {
            return Ok(());
        }
        let mut tile = tiles[n].lock().unwrap_or_else(PoisonError::into_inner);
        let (y, rows) = &mut *tile;
        let rendered = render_tile(*y, rows);
        drop(tile);
        rendered.inspect_err(|error| {
            if matches!(error, DiagnosticError::Failed(_)) {
                failed.store(true, Ordering::Release);
            }
        })
    };
    let mut progress = |done: usize| {
        if !failed.load(Ordering::Acquire) {
            report(done as f32 / tile_count as f32);
        }
    };
    let results = run_parts_reporting("optical-tiles", tile_count, workers, trace, &mut progress)
        .map_err(|text| {
            DiagnosticError::Failed(format!(
                "Diagnostic export: the analysis stopped because of an internal error ({text})"
            ))
        })?;
    let mut cancelled = false;
    for result in results {
        match result {
            Err(DiagnosticError::Cancelled) => cancelled = true,
            other => other?,
        }
    }
    if cancelled {
        Err(DiagnosticError::Cancelled)
    } else {
        Ok(())
    }
}

/// The one legend file of a tilt video, written beside its frames: the same text as a still's
/// companion file, with the pose line saying the pose varies, then `sweep`. `None` when the
/// scene asks for no diagnostics.
///
/// The text describes the frames; it does not identify them: two stones of the same material
/// and settings have the same legend. Which frames of a folder may be kept is decided by the
/// revision of the job (`gui::render_jobs`).
#[must_use]
pub fn sweep_legend(scene: &SceneSnapshot, width: u32, height: u32, sweep: &str) -> Option<String> {
    shared::sweep_legend(&companion_scene(scene), width, height, sweep)
}

#[cfg(test)]
mod tests_viewed;

#[cfg(test)]
mod tests;
