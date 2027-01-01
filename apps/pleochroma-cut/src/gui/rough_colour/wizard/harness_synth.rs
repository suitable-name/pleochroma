//! UI harness only (feature `ui-harness`): synthetic photos of the open wizard's rough, made from
//! a known absorption, and read-only accessors of the wizard's state.
//!
//! The Rough Color tutorial drives the real Prepare Photos, Apply Calibration, Start Fit and Accept
//! buttons. Those need photographs, which no video can film, so the harness writes them: the
//! forward model of the fit ([`trace_rig`] and [`evaluate`]) renders the transmittance a stone with
//! a known absorption per zone would show in each of the first views, that picture is placed back
//! into a full camera frame (backlit white around it), and a stone, a white and a dark frame are
//! written as 16-bit sRGB PNG files with a little deterministic noise. The wizard then decodes,
//! calibrates and fits them like any other photos, and the harness judges what it found against
//! the absorption the photos were made from ([`FitReading`]).
//!
//! Nothing here changes the wizard's behaviour; the accessors only read.

use super::{
    fitwork::{SurfaceChoice, surface_map},
    host::{Host, with_host},
    work::{Calibration, SceneData},
    zone_rows,
};
use crate::gui::rough_colour::{mesh_paint::MeshRay, zone_link};
use glam::{DVec2, DVec3};
use pleochroma::{
    cast::{f64_to_f32, f64_to_usize},
    optics::zoning::{ZoneAbsorption, ZonedAbsorption},
};
use pleochroma_cut_core::rough_plan::{
    colour_fit::{
        ColourRig,
        forward::{
            ForwardInput, ForwardOptions, PanelGeom, RigLighting, StoneIndex, ViewPrediction,
            ViewTraceInput, evaluate, trace_rig,
        },
    },
    colour_fit::zones::{ZoneEdit, parameter_value},
    photometry::{DEFAULT_WORKING_PX, WorkingGrid, linear_to_srgb, stone_region},
};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, atomic::AtomicBool},
};

pub use super::fit_bound::{REFERENCE_PATH_MM, Tint, zone_rgb};

/// The level of the empty backlit frame, linear.
const WHITE_LEVEL: f32 = 0.85;

/// The level of the backlight-off frame, linear.
const DARK_LEVEL: f32 = 0.004;

/// The standard deviation of the noise written into every frame, linear.
const NOISE_SIGMA: f32 = 0.003;

/// How much a zone alone must dim some pixel of some view (transmittance) to count as visible.
const VISIBLE_DROP: f32 = 0.02;

/// How far the stone's silhouette is padded in the working grid, as in `work::prepare_view`.
const REGION_MARGIN: f64 = 0.05;

pub use super::state::FitStage;

/// Mounts an isolated coverage page without running its prerequisite jobs.
///
/// The wizard must already be open and idle. The host owns the page while real field callbacks
/// republish the wizard's state. Normal step navigation still checks all its prerequisites.
///
/// # Errors
///
/// The step is invalid, the wizard is closed, or a job is still running.
pub fn show_isolated_step(index: i32) -> Result<(), String> {
    let step = super::steps::Step::from_index(index).ok_or("The wizard has no such step.")?;
    with_host(|host| {
        {
            let mut state = host.state.borrow_mut();
            if state.job.is_some() {
                return Err("The wizard is still running a job.".to_owned());
            }
            state.step = step;
        }
        super::view_model::push_steps(host);
        Ok(())
    })
    .unwrap_or_else(|| Err("The rough color wizard is not open.".to_owned()))
}

/// What the harness reads of the wizard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    /// A step is running.
    pub busy: bool,
    /// How many views are prepared from original photos (not from the plan's cache).
    pub original_views: usize,
    /// Whether a calibration is applied.
    pub calibration_applied: bool,
    /// The zones of the geometry, base included.
    pub zone_count: usize,
    /// The stage of the fit.
    pub fit: FitStage,
    /// The wizard's error line.
    pub error: String,
}

impl Reading {
    /// Whether a fit is shown (stored or not).
    #[must_use]
    pub fn fit_shown(&self) -> bool {
        self.fit != FitStage::Absent
    }

    /// Whether the fit is stored with the saved plan.
    #[must_use]
    pub fn fit_accepted(&self) -> bool {
        self.fit == FitStage::Accepted
    }
}

/// The wizard's state, or `None` when the wizard was never opened.
#[must_use]
pub fn read() -> Option<Reading> {
    with_host(|host| {
        let state = host.state.borrow();
        Reading {
            busy: state.job.is_some(),
            original_views: state
                .prepared
                .iter()
                .flatten()
                .filter(|view| !view.is_cached())
                .count(),
            calibration_applied: state.calibration.is_some(),
            zone_count: 1 + state.geometry_or_empty().zones.len(),
            fit: FitStage::of(&state),
            error: host.window.get_error_text().to_string(),
        }
    })
}

/// Projects a rig-frame point to the normalized crop of a prepared photo.
#[must_use]
pub fn point_on_photo(view: usize, point: [f64; 3]) -> Option<[f32; 2]> {
    with_host(|host| {
        let state = host.state.borrow();
        let grid = state.prepared.get(view)?.as_ref()?.grid;
        let pose = state.rig()?.views.get(view)?;
        let pixel = pose.project(DVec3::from_array(point))?;
        let (x, y) = grid.working_coordinates(pixel)?;
        Some([
            f64_to_f32(x / grid.width as f64),
            f64_to_f32(y / grid.height as f64),
        ])
    })
    .flatten()
}

/// Where the zoomed Compare pictures are centered, as fractions of the picture; `None` while the
/// wizard is closed or the shown view has no photo.
#[must_use]
pub fn compare_center() -> Option<[f64; 2]> {
    with_host(|host| {
        let state = host.state.borrow();
        state
            .prepared
            .get(state.active_view)
            .and_then(Option::as_ref)
            .map(|_| state.compare_centre)
    })
    .flatten()
}

/// The shown fit next to the absorption the photos were made from.
#[derive(Debug, Clone, PartialEq)]
pub struct FitReading {
    /// The camera color of each zone of `tints`.
    pub known: Vec<[f32; 3]>,
    /// The camera color of each zone the fit found.
    pub fitted: Vec<[f32; 3]>,
    /// The fit's pixel-weighted root mean square whitened residual.
    pub residual_rms: f64,
    /// Whether the fit is stored with the saved plan.
    pub accepted: bool,
}

/// The shown fit as colors, or `None` when no fit is shown or no calibration is applied.
#[must_use]
pub fn fit_reading(tints: &[Tint]) -> Option<FitReading> {
    with_host(|host| {
        let state = host.state.borrow();
        let (output, calibration) = (state.fit_output()?, state.calibration.as_ref()?);
        let zones = &output.zoned;
        let fitted = std::iter::once(&zones.base)
            .chain(zones.zones.iter().map(|zone| &zone.absorption))
            .map(|absorption| zone_rgb(absorption, calibration))
            .collect();
        Some(FitReading {
            known: tints
                .iter()
                .map(|tint| zone_rgb(&tint.absorption(), calibration))
                .collect(),
            fitted,
            residual_rms: output.fit.residual_rms,
            accepted: state.fit_accepted(),
        })
    })
    .flatten()
}

/// The saved plan's zone colors as read by the vault worker.
type StoredZoneRgb = Result<Option<Vec<[f32; 3]>>, String>;

/// Starts reading the current wizard's saved plan off the window thread.
///
/// # Errors
///
/// The wizard is not open, there is no saved plan or calibration, or the read cannot start.
pub fn stored_zone_rgb() -> Result<std::sync::mpsc::Receiver<StoredZoneRgb>, String> {
    with_host(|host| {
        let (plan_id, calibration) = {
            let state = host.state.borrow();
            (
                state.context.as_ref().and_then(|context| context.plan_id),
                state.calibration.clone(),
            )
        };
        let plan_id = plan_id.ok_or("The wizard's plan is not saved.")?;
        let calibration = calibration.ok_or("No calibration is applied.")?;
        let vault = host.link.vault.clone();
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("rough-color-read-back".to_owned())
            .spawn(move || {
                let read = vault
                    .read(|db| crate::gui::rough_colour::store::load_rough_colour_zones(db, plan_id))
                    .map_err(|error| format!("{error:#}"));
                drop(vault);
                let colors = read.map(|stored| {
                    stored.map(|colour| {
                        std::iter::once(&colour.zoned.base)
                            .chain(colour.zoned.zones.iter().map(|zone| &zone.absorption))
                            .map(|absorption| zone_rgb(absorption, &calibration))
                            .collect()
                    })
                });
                let _ = send.send(colors);
            })
            .map_err(|error| format!("Could not start the stored color read: {error}"))?;
        Ok(receive)
    })
    .unwrap_or_else(|| Err("The rough color wizard is not open.".to_owned()))
}

/// What a synthesis needs, copied out of the wizard.
struct Inputs {
    data: Arc<SceneData>,
    calibration: Calibration,
    geometry: ZonedAbsorption,
    setback_mm: f64,
    size_mm: f64,
    /// `(view, stone file, white file)` of every view with both.
    views: Vec<(usize, PathBuf, PathBuf)>,
}

fn read_inputs(host: &Rc<Host>) -> Result<Inputs, String> {
    super::actions::settle_typed(host)?;
    let mut state = host.state.borrow_mut();
    let data = state
        .scene_data()
        .ok_or("The mesh is not aligned to the rig.")?;
    let calibration = state
        .calibration
        .clone()
        .ok_or("No calibration is applied.")?;
    let views: Vec<(usize, PathBuf, PathBuf)> = state
        .files
        .iter()
        .enumerate()
        .filter_map(|(view, files)| {
            Some((view, files.stone.clone()?, files.white.first()?.clone()))
        })
        .collect();
    if views.len() < 2 {
        return Err("The wizard needs a stone photo and a white frame for two views.".to_owned());
    }
    Ok(Inputs {
        data,
        calibration,
        geometry: state.geometry_or_empty(),
        setback_mm: state.inputs.panel_setback_mm,
        size_mm: state.inputs.panel_size_mm,
        views,
    })
}

/// The transmittance the known absorption gives in each requested view, on that view's working
/// grid (the grid `work::prepare_view` will build).
fn truth_predictions(inputs: &Inputs, tints: &[Tint]) -> Result<Vec<ViewPrediction>, String> {
    let rig = &inputs.data.rig;
    let scene = inputs.data.scene().map_err(|e| e.to_string())?;
    let panels: Vec<PanelGeom> = rig
        .views
        .iter()
        .map(|pose| {
            PanelGeom::facing_camera(
                pose,
                pose.position_vec().length() + inputs.setback_mm,
                [inputs.size_mm; 2],
            )
        })
        .collect();
    let lighting = RigLighting::backlight(panels, vec![None; rig.views.len()]);
    let colour_rig = ColourRig::new(rig.clone(), lighting);
    let mut views = Vec::with_capacity(inputs.views.len());
    for (view, _, _) in &inputs.views {
        let region = stone_region(&scene, *view, REGION_MARGIN)
            .ok_or_else(|| format!("The stone is outside the picture of view {}.", view + 1))?;
        let grid = WorkingGrid::fit(region, DEFAULT_WORKING_PX).map_err(|e| e.to_string())?;
        views.push(ViewTraceInput::new(*view, grid));
    }
    let surfaces = surface_map(SurfaceChoice::Polished, None, &[]);
    let (options, index) = (ForwardOptions::default(), StoneIndex::Rig);
    let forward = ForwardInput {
        mesh: &inputs.data.mesh,
        alignment: inputs.data.alignment,
        rig: &colour_rig,
        surfaces: &surfaces,
        index: &index,
        zones: (!inputs.geometry.zones.is_empty()).then_some(&inputs.geometry),
        inclusions: &inputs.data.shells,
        camera: &inputs.calibration.camera,
        backlight: &inputs.calibration.backlight,
        views: &views,
        options: &options,
        cache_dir: None,
    };
    let records = trace_rig(&forward, &AtomicBool::new(false), &mut |_| {})
        .map_err(|e| format!("The synthetic photos could not be traced: {e}"))?;
    let absorptions: Vec<ZoneAbsorption> = tints.iter().map(|tint| tint.absorption()).collect();
    // Each zone must show in at least one view, or its color cannot be fitted from the photos.
    for (zone, absorption) in absorptions.iter().enumerate() {
        let alone = evaluate(&records, &|at, lambda| {
            if at == zone {
                absorption.alpha(lambda, None)
            } else {
                0.0
            }
        });
        let seen = alone.iter().any(|prediction| {
            prediction
                .rgb
                .iter()
                .zip(&prediction.valid)
                .any(|(rgb, valid)| *valid && rgb.iter().any(|v| *v < 1.0 - VISIBLE_DROP))
        });
        if !seen {
            let shown: Vec<String> = inputs
                .views
                .iter()
                .map(|(v, _, _)| (v + 1).to_string())
                .collect();
            return Err(format!(
                "Zone {} of the seeded plan does not show in view(s) {} (it dims no pixel by \
                 {VISIBLE_DROP}), so its color cannot be fitted from these photos.",
                zone + 1,
                shown.join(", ")
            ));
        }
    }
    Ok(evaluate(&records, &|zone, lambda| {
        absorptions
            .get(zone)
            .map_or(0.0, |absorption| absorption.alpha(lambda, None))
    }))
}

/// The transmittance at full-resolution pixel `(x, y)`: the prediction under it, or the empty
/// backlight (1) outside the working grid and where the prediction has no record.
fn transmittance_at(prediction: &ViewPrediction, x: usize, y: usize) -> [f32; 3] {
    let centre = DVec2::new(x as f64 + 0.5, y as f64 + 0.5);
    prediction
        .grid
        .working_coordinates(centre)
        .and_then(|(wx, wy)| {
            let at = f64_to_usize(wy) * prediction.grid.width + f64_to_usize(wx);
            prediction
                .valid
                .get(at)
                .copied()
                .unwrap_or(false)
                .then(|| prediction.rgb.get(at).copied())
                .flatten()
        })
        .map_or([1.0; 3], |rgb| rgb.map(|value| value.clamp(0.0, 1.0)))
}

/// A deterministic value in `[-1, 1)` for a pixel, channel and frame (splitmix64).
fn noise(frame: u64, pixel: usize, channel: usize) -> f32 {
    let mut z = frame
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add((pixel as u64).wrapping_mul(3).wrapping_add(channel as u64))
        .wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    ((z >> 40) as f32 / 8_388_608.0) - 1.0
}

/// The 16-bit sRGB code of a linear level.
fn code(level: f32) -> u16 {
    pleochroma::cast::f32_to_u16((linear_to_srgb(level.clamp(0.0, 1.0)) * 65535.0).round())
}

/// Writes `samples` (interleaved RGB, 16 bit) as a PNG.
fn save(path: &Path, size: [u32; 2], samples: Vec<u16>) -> Result<(), String> {
    image::ImageBuffer::<image::Rgb<u16>, Vec<u16>>::from_raw(size[0], size[1], samples)
        .ok_or("A synthetic frame has the wrong sample count.")?
        .save(path)
        .map_err(|error| format!("Cannot write {}: {error}", path.display()))
}

/// Writes the stone, white and dark frames of one view.
fn write_view(
    prediction: &ViewPrediction,
    size: [u32; 2],
    files: (&Path, &Path, &Path),
    view: usize,
) -> Result<(), String> {
    let (width, height) = (size[0] as usize, size[1] as usize);
    let seed = view as u64 * 3;
    let mut frames = [(); 3].map(|()| Vec::with_capacity(width * height * 3));
    for y in 0..height {
        for x in 0..width {
            let pixel = y * width + x;
            let transmittance = transmittance_at(prediction, x, y);
            for (channel, level) in transmittance.iter().enumerate() {
                let wobble = |frame: u64| NOISE_SIGMA * 1.732 * noise(seed + frame, pixel, channel);
                let stone = (WHITE_LEVEL - DARK_LEVEL).mul_add(*level, DARK_LEVEL) + wobble(0);
                frames[0].push(code(stone));
                frames[1].push(code(WHITE_LEVEL + wobble(1)));
                frames[2].push(code(DARK_LEVEL + wobble(2)));
            }
        }
    }
    let [stone, white, dark] = frames;
    save(files.0, size, stone)?;
    save(files.1, size, white)?;
    save(files.2, size, dark)
}

/// Starts a drag of the planner's view on the selected zone and moves its first number by 0.1.
/// The drag stays under way until [`end_zone_drag`].
///
/// # Errors
///
/// No zone is selected, or the wizard refuses the move.
pub fn drag_selected_zone() -> Result<(), String> {
    zone_link::drag_begin()?;
    let edit = with_host(|host| {
        let state = host.state.borrow();
        let zone = state.selected_zone;
        let shape = zone
            .checked_sub(1)
            .and_then(|index| state.geometry.as_ref()?.zones.get(index))
            .map(|entry| &entry.shape)?;
        let parameter = *zone_rows::scalar_parameters(shape).first()?;
        let value = parameter_value(shape, parameter)?;
        Some(ZoneEdit::SetParameter {
            zone,
            parameter,
            value: value + 0.1,
        })
    })
    .flatten()
    .ok_or("No zone is selected.")?;
    zone_link::drag_to(&edit)
}

/// Ends the drag of [`drag_selected_zone`]; returns whether the zones changed.
#[must_use]
pub fn end_zone_drag() -> bool {
    zone_link::drag_end()
}

/// A click of the window brush (`paint`) or the eraser on the top of the rough, from the
/// planner's view. Returns whether the wizard used it.
#[must_use]
pub fn paint_window(paint: bool) -> bool {
    let ray = with_host(|host| {
        let bounds = host
            .state
            .borrow()
            .context
            .as_ref()
            .map(|context| context.mesh.bounds());
        let (lo, hi) = bounds?;
        let centre = (lo + hi) * 0.5;
        host.window.set_paint_mode(if paint { 1 } else { 2 });
        Some(MeshRay {
            origin: DVec3::new(centre.x, centre.y, hi.z + 10.0),
            dir: DVec3::NEG_Z,
        })
    })
    .flatten();
    ray.is_some_and(|ray| zone_link::mesh_click(&ray).is_used())
}

/// The number of zones the wizard's geometry has, base included: how many [`Tint`]s
/// [`synthesize_photos`] needs.
#[must_use]
pub fn zone_count() -> Option<usize> {
    read().map(|reading| reading.zone_count)
}

/// Overwrites the stone and white files of every view that has both with synthetic photos.
///
/// The photos show a stone made of `tints` (one per zone, base first); a dark frame is written
/// next to each stone photo and registered with the view. Prepare Photos reads them next.
///
/// # Errors
///
/// The wizard is not open or has no calibration, `tints` does not match the zones, a view's
/// stone is outside its camera picture, the trace fails or a file cannot be written.
pub fn synthesize_photos(tints: &[Tint]) -> Result<(), String> {
    with_host(|host| {
        let inputs = read_inputs(host)?;
        let zones = 1 + inputs.geometry.zones.len();
        if tints.len() != zones {
            return Err(format!(
                "The wizard has {zones} zone(s), {} tint(s) were given.",
                tints.len()
            ));
        }
        let predictions = truth_predictions(&inputs, tints)?;
        let mut darks = Vec::new();
        for ((view, stone, white), prediction) in inputs.views.iter().zip(&predictions) {
            let size = inputs
                .data
                .rig
                .views
                .get(*view)
                .map(|pose| pose.image_size)
                .ok_or("The rig has no such view.")?;
            let dark = stone.with_file_name(format!("view-{}-dark.png", view + 1));
            write_view(prediction, size, (stone, white, &dark), *view)?;
            darks.push((*view, dark));
        }
        let mut state = host.state.borrow_mut();
        for (view, dark) in darks {
            if let Some(files) = state.files.get_mut(view) {
                files.dark = vec![dark];
            }
        }
        Ok(())
    })
    .unwrap_or_else(|| Err("The rough color wizard is not open.".to_owned()))
}
