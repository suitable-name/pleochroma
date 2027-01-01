//! The window-free work of the first wizard steps: preparing a view's photos (decode, calibrate,
//! working resolution, masks), the camera and backlight calibration, and the surface map of a
//! view.
//!
//! Everything here runs on a worker thread and returns plain data.

mod masks;

pub use masks::{MaskShares, ViewMasks};

use super::{
    brush,
    filters::load_filter_set,
    raster::{self, Rgba},
};
use glam::DVec2;
use pleochroma::color::led::LedKind;
use pleochroma_cut_core::rough_plan::{
    camera_spectral::{BacklightSpectrum, CameraResponse, MatrixXyzWhite, calibrate_from_filters},
    colour_fit::forward::WhiteFrame,
    locate::{DEFAULT_MARGIN_MM, InclusionShell, RigError, RigProfile, Rigid, Scene},
    photometry::{
        CalibrationBuilder, CalibrationOptions, CameraColour, ConsistencyOptions,
        ConsistencyReport, DEFAULT_WORKING_PX, HdrInput, HdrOptions, InclusionMarker, LinearImage,
        MeshMaskOptions, PhotometryError, PixelMask, ResampleOptions, ResampledImage,
        TransmittanceOptions, ViewCalibration, WorkingGrid, check_view, decode_file, flag,
        merge_hdr_to, mesh_masks_with_holder, stone_region,
    },
    shape::RoughMesh,
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

/// The most white frames, and the most dark frames, of one view.
pub const MAX_FRAMES: usize = 32;

/// The files of one view.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ViewFiles {
    /// The stone photo.
    pub stone: Option<PathBuf>,
    /// White frames (empty rig, backlight on).
    pub white: Vec<PathBuf>,
    /// Dark frames (backlight off).
    pub dark: Vec<PathBuf>,
    /// An optional second, shorter exposure of the stone.
    pub second: Option<PathBuf>,
}

impl ViewFiles {
    /// Whether the view can be prepared: a stone photo and a white frame.
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.stone.is_some() && !self.white.is_empty()
    }

    /// Adds a white frame, or a dark one with `dark`.
    ///
    /// # Errors
    ///
    /// A sentence when the view has [`MAX_FRAMES`] frames of that kind; nothing is added then.
    pub fn add_frame(&mut self, dark: bool, path: PathBuf) -> Result<(), String> {
        let (frames, kind) = if dark {
            (&mut self.dark, "dark")
        } else {
            (&mut self.white, "white")
        };
        if frames.len() >= MAX_FRAMES {
            return Err(format!(
                "This view already has {MAX_FRAMES} {kind} frames. Press Clear to start again."
            ));
        }
        frames.push(path);
        Ok(())
    }
}

/// The mesh, rig and alignment a worker needs, owned so it can move to a thread.
#[derive(Debug, Clone)]
pub struct SceneData {
    /// The scanned rough.
    pub mesh: Arc<RoughMesh>,
    /// The camera rig.
    pub rig: RigProfile,
    /// Mesh to rig.
    pub alignment: Rigid,
    /// The located inclusions as shells (mesh frame).
    pub shells: Vec<InclusionShell>,
    /// The same as spheres for the masks.
    pub markers: Vec<InclusionMarker>,
    /// The holder (dop, mount) as a closed mesh in the rig frame; `None` when the stone stands
    /// free. The masks flag the pixels it covers and the fit treats a ray that reaches it as
    /// dark, so both read this one mesh.
    pub holder: Option<Arc<RoughMesh>>,
}

impl SceneData {
    /// The data of a mesh, rig and alignment; the inclusions come from the mesh.
    #[must_use]
    pub fn new(mesh: Arc<RoughMesh>, rig: RigProfile, alignment: Rigid) -> Self {
        let shells: Vec<InclusionShell> = mesh
            .inclusions()
            .iter()
            .map(|body| InclusionShell {
                points: body.vertices().to_vec(),
                triangles: body.triangles().to_vec(),
                margin_mm: DEFAULT_MARGIN_MM,
            })
            .collect();
        let markers = shells
            .iter()
            .filter_map(InclusionMarker::from_shell)
            .collect();
        Self {
            mesh,
            rig,
            alignment,
            shells,
            markers,
            holder: None,
        }
    }

    /// The scene (borrowing).
    ///
    /// # Errors
    ///
    /// The [`RigError`] of an unusable rig or a non-finite alignment.
    pub fn scene(&self) -> Result<Scene<'_>, RigError> {
        Scene::try_new(&self.mesh, &self.rig, self.alignment)
    }
}

/// A view ready for the later steps.
#[derive(Debug, Clone)]
pub struct PreparedView {
    /// The rig view index.
    pub view: usize,
    /// The view's name.
    pub name: String,
    /// The working grid.
    pub grid: WorkingGrid,
    /// The transmittance on the working grid; its mask holds the sampling flags (saturated,
    /// below the noise floor).
    pub observed: ResampledImage,
    /// The flags of the mesh and of the brush, their sum with the sampling flags and its
    /// numbers.
    pub masks: ViewMasks,
    /// The photo as a picture, made at first use.
    picture: OnceLock<Arc<Rgba>>,
    /// The first triangle each working pixel sees, `u32::MAX` for none.
    pub triangles: Vec<u32>,
    /// The checks of the view's frames.
    pub consistency: ConsistencyReport,
    /// The backlight flat field of the view. `None` for a view restored from the plan's cached
    /// working-resolution photo: the white frame is not cached, so such a view cannot be fitted
    /// again until its original photos are loaded and prepared.
    pub white_frame: Option<WhiteFrame>,
    /// The mean corrected white frame color (white minus dark), for the backlight fit. `None`
    /// for a restored view.
    pub white_rgb: Option<[f64; 3]>,
    /// The camera's own color data of the stone photo (a RAW file only). `None` for a view
    /// restored from the plan's cache and for every other source.
    pub camera_colour: Option<CameraColour>,
    /// Whether the scene the mesh masks came from had a holder mesh. The app has no holder
    /// source, so this is `false` for every view it prepares; the mask note then says nothing
    /// about a holder.
    pub holder_source: bool,
}

impl PreparedView {
    /// A view restored from the cached working-resolution photo of a saved plan.
    ///
    /// `image` is what was cached at Accept: its mask already holds every flag (sampling, mesh and
    /// brush), so the mesh and brush masks start empty and [`combined_mask`](Self::combined_mask)
    /// gives the cached mask back. There is no triangle map (no window painting on this view), no
    /// white frame and no consistency findings.
    #[must_use]
    pub fn from_cache(view: usize, name: &str, image: ResampledImage) -> Self {
        let (width, height) = (image.grid.width, image.grid.height);
        let masks = ViewMasks::new(
            &image.mask,
            PixelMask::cleared_like(&image.mask),
            PixelMask::cleared_like(&image.mask),
        );
        Self {
            view,
            name: name.to_owned(),
            grid: image.grid,
            observed: image,
            masks,
            picture: OnceLock::new(),
            triangles: vec![u32::MAX; width * height],
            consistency: ConsistencyReport::default(),
            white_frame: None,
            white_rgb: None,
            camera_colour: None,
            holder_source: false,
        }
    }

    /// Whether this view came from the plan's cache (no original photo behind it).
    #[must_use]
    pub const fn is_cached(&self) -> bool {
        self.white_frame.is_none()
    }

    /// Every flag together: sampling, mesh and brush.
    #[must_use]
    pub const fn combined_mask(&self) -> &PixelMask {
        self.masks.combined()
    }

    /// The share of working pixels without any flag.
    #[must_use]
    pub const fn usable_fraction(&self) -> f64 {
        self.masks.shares().usable
    }

    /// The transmittance photo as a picture. It is made at the first call and kept.
    #[must_use]
    pub fn picture(&self) -> &Arc<Rgba> {
        self.picture.get_or_init(|| {
            Arc::new(raster::linear_image(
                &self.observed.values,
                self.grid.width,
                self.grid.height,
                1.0,
            ))
        })
    }

    /// Whether the view has a holder to name: a holder source, or holder pixels in its mask (a
    /// view restored from a plan). The mask note and the mask legend both list the holder only
    /// then.
    #[must_use]
    pub fn holder_shown(&self) -> bool {
        self.holder_source || self.masks.shares().holder > 0.0
    }

    /// One line about the mask: how much is left and what takes the rest.
    ///
    /// The holder share is named only when [`holder_shown`](Self::holder_shown): without a holder
    /// there is nothing to report.
    #[must_use]
    pub fn mask_note(&self) -> String {
        let shares = self.masks.shares();
        let holder = if self.holder_shown() {
            format!(", holder {:.0} %", shares.holder * 100.0)
        } else {
            String::new()
        };
        format!(
            "{}: {:.0} % usable; outside {:.0} %, edge band {:.0} %, saturated {:.0} %, below noise {:.0} %, inclusion {:.0} %{holder}, your brush {:.0} %",
            self.name,
            shares.usable * 100.0,
            shares.outside * 100.0,
            shares.edge * 100.0,
            shares.saturated * 100.0,
            shares.noise * 100.0,
            shares.inclusion * 100.0,
            shares.user * 100.0,
        )
    }

    /// Excludes or restores a patch with the user brush.
    pub fn paint(&mut self, centre: [f64; 2], radius_px: f64, mode: brush::BrushMode) -> usize {
        self.masks
            .paint(&self.observed.mask, centre, radius_px, mode)
    }
}

/// The mesh flags of a view on its working grid: outline, edge band, inclusions, ghosts, holder.
///
/// # Errors
///
/// A sentence: the rig has no such view, the scene is unusable or a mask cannot be computed.
pub fn mesh_flags(
    data: &SceneData,
    view: usize,
    grid: &WorkingGrid,
    edge_band_px: usize,
) -> Result<PixelMask, String> {
    // For a view the rig lacks the mask computation gives no error but a mask with every pixel
    // outside the outline.
    if view >= data.rig.views.len() {
        return Err("the rig has no such view".to_owned());
    }
    let scene = data.scene().map_err(|e| e.to_string())?;
    mesh_masks_with_holder(
        &scene,
        view,
        grid,
        &data.markers,
        &MeshMaskOptions {
            edge_band_px,
            ..MeshMaskOptions::default()
        },
        data.holder.as_deref(),
    )
    .map_err(|e| e.to_string())
}

/// The first triangle each working pixel of `grid` sees in `view`.
#[must_use]
pub fn triangle_map(scene: &Scene<'_>, view: usize, grid: &WorkingGrid) -> Vec<u32> {
    let mut out = vec![u32::MAX; grid.width * grid.height];
    for y in 0..grid.height {
        for x in 0..grid.width {
            let centre: DVec2 = grid.centre(x, y);
            if let Some((origin, dir)) = scene.camera_ray(view, centre)
                && let Some(hit) = scene.mesh().first_hit(origin, dir, 1e-9)
            {
                out[y * grid.width + x] = hit.triangle;
            }
        }
    }
    out
}

/// The stone's exclusion mask at the stone photo's full resolution, for the compression-noise
/// estimate of the transmittance.
///
/// The mesh flags exist only on the working grid, so they are upsampled by nearest neighbour: each
/// full-resolution pixel takes the flags of the working pixel that contains its centre. Pixels
/// outside the grid (the margin around the stone's region) count as outside the outline. Nearest
/// neighbour is enough, because the estimator only needs the flat backlight and the stone's edge
/// kept out.
#[must_use]
pub fn full_resolution_exclusion(
    grid: &WorkingGrid,
    working: &PixelMask,
    stone: &LinearImage,
) -> PixelMask {
    let mut out = stone.clear_mask();
    for y in 0..stone.height {
        for x in 0..stone.width {
            let centre = DVec2::new(x as f64 + 0.5, y as f64 + 0.5);
            let bits = match grid.working_coordinates(centre) {
                Some((wx, wy)) => {
                    let (col_idx, row_idx) = (
                        pleochroma::cast::f64_to_usize(wx),
                        pleochroma::cast::f64_to_usize(wy),
                    );
                    working.get(
                        col_idx.min(working.width().saturating_sub(1)),
                        row_idx.min(working.height().saturating_sub(1)),
                    )
                }
                None => flag::OUTSIDE_OUTLINE,
            };
            if bits != 0 {
                out.set(x, y, bits);
            }
        }
    }
    out
}

/// Decodes the photos of `paths` one after the other and hands each to `add`; only one is in
/// memory at a time.
fn read_frames(
    paths: &[PathBuf],
    mut add: impl FnMut(LinearImage) -> Result<(), PhotometryError>,
) -> Result<(), String> {
    for path in paths {
        decode_file(path)
            .and_then(&mut add)
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

/// The calibration of a view from the files of its white and dark frames.
fn calibrate_view(files: &ViewFiles) -> Result<ViewCalibration, String> {
    let mut builder =
        CalibrationBuilder::new(CalibrationOptions::default()).map_err(|e| e.to_string())?;
    read_frames(&files.white, |frame| builder.add_white(frame))?;
    read_frames(&files.dark, |frame| builder.add_dark(frame))?;
    builder.finish().map_err(|e| e.to_string())
}

/// Prepares one view: decodes the photos, calibrates, resamples to the working grid and
/// computes the masks.
///
/// # Errors
///
/// A sentence naming the view and what failed.
pub fn prepare_view(
    view: usize,
    name: &str,
    files: &ViewFiles,
    data: &SceneData,
    edge_band_px: usize,
) -> Result<PreparedView, String> {
    let fail = |e: &dyn std::fmt::Display| format!("{name}: {e}");
    let stone_path = files
        .stone
        .as_ref()
        .ok_or_else(|| format!("{name}: no stone photo."))?;
    // The frames come first: each is freed once it is counted, before the stone photo is made.
    let calibration = calibrate_view(files).map_err(|e| fail(&e))?;
    let stone = decode_file(stone_path).map_err(|e| fail(&e))?;
    let camera_colour = stone.colour.clone();
    let consistency = check_view(
        &stone,
        calibration.white_frames(),
        calibration.dark_frames(),
        &ConsistencyOptions::default(),
    );
    let white_rgb = calibration.mean_signal_rgb();
    // A black channel would make the flat field meaningless; refuse rather than substitute a
    // reference.
    if !white_rgb.iter().all(|v| *v > 0.0) {
        return Err(fail(
            &"the white frame is black in at least one color channel (check the exposure and that the backlight was on)",
        ));
    }
    let white_frame =
        WhiteFrame::from_calibration(&calibration, white_rgb, 512).map_err(|e| fail(&e))?;

    let (stone, extra) = if let Some(second_path) = &files.second {
        let second = decode_file(second_path).map_err(|e| fail(&e))?;
        // The merge is in the units of the stone photo (input 0), the exposure the white frames
        // were shot at, so the transmittance divides like by like whichever photo is longer.
        let merged = merge_hdr_to(
            &[
                HdrInput {
                    image: &stone,
                    exposure: None,
                },
                HdrInput {
                    image: &second,
                    exposure: None,
                },
            ],
            calibration.noise(),
            &HdrOptions::default(),
            0,
        )
        .map_err(|e| fail(&e))?;
        (merged.image, Some(merged.mask))
    } else {
        (stone, None)
    };
    // The geometry comes first: the stone's silhouette (outline, edge band, inclusions) is needed
    // for the transmittance, whose compression-noise estimate must not see the flat backlight
    // around the stone (it would drive the robust spread toward zero).
    let scene = data.scene().map_err(|e| fail(&e))?;
    let region = stone_region(&scene, view, 0.05)
        .ok_or_else(|| fail(&"the stone is outside this camera's picture"))?;
    let grid = WorkingGrid::fit(region, DEFAULT_WORKING_PX).map_err(|e| fail(&e))?;
    let auto_mask = mesh_flags(data, view, &grid, edge_band_px).map_err(|e| fail(&e))?;
    let exclusion = full_resolution_exclusion(&grid, &auto_mask, &stone);
    let mut transmittance = calibration
        .transmittance_masked(&stone, &TransmittanceOptions::default(), Some(&exclusion))
        .map_err(|e| fail(&e))?;
    if let Some(extra) = &extra {
        let _ = transmittance.mask.merge(extra);
    }
    drop(stone);
    let observed = transmittance
        .to_working(&grid, &ResampleOptions::default())
        .map_err(|e| fail(&e))?;
    let triangles = triangle_map(&scene, view, &grid);
    let user_mask = PixelMask::cleared_like(&auto_mask);
    let prepared = PreparedView {
        view,
        name: name.to_owned(),
        masks: ViewMasks::new(&observed.mask, auto_mask, user_mask),
        picture: OnceLock::new(),
        grid,
        observed,
        triangles,
        consistency,
        white_frame: Some(white_frame),
        white_rgb: Some(white_rgb),
        camera_colour,
        holder_source: data.holder.is_some(),
    };
    // The worker pays for the picture, not the window.
    let _ = prepared.picture();
    Ok(prepared)
}

// --- Calibration -----------------------------------------------------------------------------

/// How the camera's spectral sensitivities are known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CameraChoice {
    /// The sRGB matrix (least certain).
    Fallback,
    /// Measured curves, a `wavelength, r, g, b` file; `None` until one is chosen.
    Curves(Option<PathBuf>),
    /// A reference filter set, see `filters`; `None` until one is chosen.
    Filters(Option<PathBuf>),
}

impl CameraChoice {
    /// The entry of the camera list that stands for this choice.
    #[must_use]
    pub const fn list_index(&self) -> i32 {
        match self {
            Self::Fallback => 0,
            Self::Curves(_) => 1,
            Self::Filters(_) => 2,
        }
    }

    /// The choice of entry `index` with `file`; an unknown index is the first entry, which
    /// takes no file.
    #[must_use]
    pub fn from_list(index: i32, file: Option<PathBuf>) -> Self {
        match index {
            1 => Self::Curves(file),
            2 => Self::Filters(file),
            _ => Self::Fallback,
        }
    }

    /// The chosen file, if the choice takes one and has it.
    #[must_use]
    pub fn file(&self) -> Option<&Path> {
        match self {
            Self::Fallback => None,
            Self::Curves(file) | Self::Filters(file) => file.as_deref(),
        }
    }
}

/// How the backlight spectrum is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BacklightChoice {
    /// The closest CIE LED kind to the white frame, with a fitted tilt.
    Auto,
    /// A CIE LED kind.
    Led(LedKind),
    /// A measured `wavelength, power` file; `None` until one is chosen.
    Csv(Option<PathBuf>),
}

impl BacklightChoice {
    /// The entry of the backlight list that stands for this choice.
    #[must_use]
    pub const fn list_index(&self) -> i32 {
        match self {
            Self::Auto => 0,
            Self::Led(_) => 1,
            Self::Csv(_) => 2,
        }
    }

    /// The choice of entry `index`, with `led` or `file` where the entry takes one; an unknown
    /// index is the first entry.
    #[must_use]
    pub fn from_list(index: i32, led: LedKind, file: Option<PathBuf>) -> Self {
        match index {
            1 => Self::Led(led),
            2 => Self::Csv(file),
            _ => Self::Auto,
        }
    }

    /// The chosen file, if the choice takes one and has it.
    #[must_use]
    pub fn file(&self) -> Option<&Path> {
        match self {
            Self::Auto | Self::Led(_) => None,
            Self::Csv(file) => file.as_deref(),
        }
    }
}

/// A camera choice that has every file it needs.
#[derive(Clone, Copy)]
enum CameraSource<'a> {
    Fallback,
    Curves(&'a Path),
    Filters(&'a Path),
}

/// A backlight choice that has every file it needs.
#[derive(Clone, Copy)]
enum LightSource<'a> {
    Auto,
    Led(LedKind),
    Csv(&'a Path),
}

/// The two choices with their files, or the sentence that names the missing one, the camera
/// file first.
fn sources<'a>(
    camera: &'a CameraChoice,
    light: &'a BacklightChoice,
) -> Result<(CameraSource<'a>, LightSource<'a>), &'static str> {
    let camera = match camera {
        CameraChoice::Fallback => CameraSource::Fallback,
        CameraChoice::Curves(Some(path)) => CameraSource::Curves(path),
        CameraChoice::Filters(Some(path)) => CameraSource::Filters(path),
        CameraChoice::Curves(None) | CameraChoice::Filters(None) => {
            return Err("Choose the camera file first (Choose File... under CAMERA).");
        }
    };
    let light = match light {
        BacklightChoice::Auto => LightSource::Auto,
        BacklightChoice::Led(kind) => LightSource::Led(*kind),
        BacklightChoice::Csv(Some(path)) => LightSource::Csv(path),
        BacklightChoice::Csv(None) => {
            return Err("Choose the backlight file first (Choose File... under BACKLIGHT).");
        }
    };
    Ok((camera, light))
}

/// The sentence for a choice that still needs its file, or `None` when nothing is missing.
#[must_use]
pub fn missing_file(camera: &CameraChoice, light: &BacklightChoice) -> Option<&'static str> {
    sources(camera, light).err()
}

/// The calibration in effect.
#[derive(Debug, Clone)]
pub struct Calibration {
    /// The camera response.
    pub camera: CameraResponse,
    /// The backlight spectrum.
    pub backlight: BacklightSpectrum,
    /// What was done, one line each.
    pub notes: Vec<String>,
    /// The sentences about filter spectra that cover only part of the range (also in `notes`):
    /// the saved report states them too. Empty for complete spectra.
    pub coverage_notes: Vec<String>,
}

/// The camera response of the matrix a RAW file carries (camera-native pixels to XYZ), or `None`
/// when the file has no usable matrix.
fn raw_matrix_response(colour: Option<&CameraColour>) -> Option<CameraResponse> {
    let colour = colour?;
    let matrix: [[f64; 3]; 3] = std::array::from_fn(|row| {
        std::array::from_fn(|column| f64::from(colour.camera_to_xyz[row][column]))
    });
    CameraResponse::from_camera_to_xyz(matrix, MatrixXyzWhite::Native).ok()
}

/// Builds the camera response and the backlight.
///
/// `raw_colour` is the camera's own color data of a RAW stone photo: without measured curves
/// or a filter set the response then comes from that matrix, because the pixels of a RAW photo
/// are camera-native and the sRGB matrix does not describe them.
///
/// # Errors
///
/// A sentence about the file or the numbers that failed.
pub fn build_calibration(
    camera: &CameraChoice,
    light: &BacklightChoice,
    white_rgb: [f64; 3],
    raw_colour: Option<&CameraColour>,
) -> Result<Calibration, String> {
    let (camera, light) = sources(camera, light).map_err(str::to_owned)?;
    let mut notes = Vec::new();
    let read = |p: &Path| {
        std::fs::read_to_string(p).map_err(|e| format!("Could not read {}: {e}", p.display()))
    };
    let raw_response = match camera {
        CameraSource::Curves(_) => None,
        _ => raw_matrix_response(raw_colour),
    };
    let base = match camera {
        CameraSource::Curves(path) => {
            CameraResponse::from_csv(&read(path)?).map_err(|e| format!("Camera curves: {e}"))?
        }
        _ => raw_response
            .as_ref()
            .map_or_else(CameraResponse::from_srgb, Clone::clone),
    };
    let backlight = match light {
        LightSource::Led(kind) => {
            notes.push(format!("Backlight: {}.", kind.name()));
            BacklightSpectrum::from_led(kind)
        }
        LightSource::Csv(path) => {
            notes.push(format!("Backlight: measured spectrum {}.", path.display()));
            BacklightSpectrum::from_csv(&read(path)?).map_err(|e| format!("Backlight: {e}"))?
        }
        LightSource::Auto => {
            let fit = BacklightSpectrum::closest_to_white_frame(white_rgb, &base)
                .map_err(|e| format!("Backlight from the white frame: {e}"))?;
            notes.push(format!(
                "Backlight: closest CIE LED is {} with a fitted tilt (slope {:.2}, curvature {:.2}); chromaticity distance {:.3}, remaining log channel ratio error {:.4}.",
                fit.kind.name(),
                fit.tilt.slope,
                fit.tilt.curvature,
                fit.chromaticity_distance,
                fit.residual
            ));
            fit.backlight
        }
    };
    let mut coverage_notes = Vec::new();
    let camera = match camera {
        CameraSource::Filters(path) => {
            let loaded = load_filter_set(path)?;
            let (response, report) = calibrate_from_filters(&loaded.filters, backlight.spd())
                .map_err(|e| format!("Camera calibration: {e}"))?;
            notes.push(format!(
                "Camera: calibrated from {} filters, residual rms {:.4}, effective degrees of freedom {:.1}, condition {:.1e}.",
                report.filter_count, report.residual_rms, report.effective_dof, report.condition_estimate
            ));
            coverage_notes = loaded.coverage_notes();
            notes.extend(coverage_notes.iter().cloned());
            response
        }
        CameraSource::Curves(path) => {
            notes.push(format!("Camera: measured curves from {}.", path.display()));
            base
        }
        CameraSource::Fallback => {
            notes.push(if raw_response.is_some() {
                "Camera: the color matrix stored in the RAW file. Colors are less certain; load curves or a filter set for better ones."
            } else {
                "Camera: sRGB matrix fallback. Colors are less certain; load curves or a filter set for better ones."
            }
            .to_owned());
            base
        }
    };
    notes.push(format!("Camera response tier: {}.", camera.tier().label()));
    Ok(Calibration {
        camera,
        backlight,
        notes,
        coverage_notes,
    })
}

#[cfg(test)]
mod tests;
