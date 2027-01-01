//! The sensor noise, the accuracy tiers and the rig of the zoning validation with its
//! forward-model setup.

use std::{f64::consts::TAU, sync::atomic::AtomicBool};

use glam::DVec3;
use pleochroma::{optics::materials::GemMaterial, renderer::env_map::rgb_to_spectral_radiance};
use pleochroma_cut_core::rough_plan::{
    camera_spectral::{BacklightSpectrum, CameraResponse, GRID_FIRST_NM, GRID_LEN, GRID_STEP_NM},
    colour_fit::{
        ColourRig,
        forward::{
            ForwardInput, ForwardOptions, ForwardRecords, PanelGeom, RigLighting, StoneIndex,
            ViewTraceInput, trace_rig,
        },
        solve::FitConfig,
    },
    locate::{Projection, RigProfile, Rigid, Scene, ViewPose},
    photometry::WorkingGrid,
};

use super::{ColourCase, GAINS, POSITIONS, Rough, RoughKind, STONE_N, Truth, WHITE_LEVEL, f32_of};

// ---------------------------------------------------------------------------------------------
// Noise and tiers
// ---------------------------------------------------------------------------------------------

/// The sensor noise model of the photometry module: `variance = a + b * signal` in linear signal
/// units (0 to 1), with a white frame at [`WHITE_LEVEL`].
#[derive(Debug, Clone, Copy)]
pub struct NoiseSpec {
    pub a: f64,
    pub b: f64,
}

impl NoiseSpec {
    /// A RAW file of a good sensor: about 50 000 electrons of full well (`b = 1/50000`) and a
    /// read-noise floor `a = 4e-6`.
    pub const RAW: Self = Self { a: 4e-6, b: 2e-5 };

    /// The variance of a signal.
    #[must_use]
    pub const fn signal_variance(&self, signal: f64) -> f64 {
        self.b.mul_add(signal.max(0.0), self.a)
    }

    /// The variance of a transmittance `t` measured against the white level.
    #[must_use]
    pub fn transmittance_variance(&self, t: f64) -> f64 {
        self.signal_variance(WHITE_LEVEL * t) / (WHITE_LEVEL * WHITE_LEVEL)
    }
}

/// The relative error the JPEG round trip may leave in a photo beyond the Gaussian noise.
///
/// It is the flat-field tolerance of
/// `a_flat_field_survives_the_jpeg_round_trip_within_quantisation`, 1.5 8-bit codes through the
/// sRGB curve at its brightest level (1.5 %, the smallest of its levels). It is the JPEG tier's
/// [`Tier::systematic`] figure.
pub const JPEG_SYSTEMATIC: f64 = 0.015;

/// The two accuracy tiers of the validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    /// RAW with a measured sensor response: noise only.
    Raw,
    /// The JPEG fallback: noise plus an 8-bit sRGB JPEG round trip.
    Jpeg,
}

impl Tier {
    /// The CIEDE2000 limit of the tier's face-up color (1.5 RAW, 3.0 JPEG). `recovery.rs`
    /// takes it as the floor of the metamer allowance.
    #[must_use]
    pub const fn face_up_limit(self) -> f64 {
        match self {
            Self::Raw => 1.5,
            Self::Jpeg => 3.0,
        }
    }

    /// The relative systematic error of the tier's photos beyond the Gaussian noise, which the
    /// chi-square budget of `recovery.rs` allows the fit to absorb: 0 for RAW (its photos are
    /// computed from the records the fit evaluates) and [`JPEG_SYSTEMATIC`] for JPEG.
    #[must_use]
    pub const fn systematic(self) -> f64 {
        match self {
            Self::Raw => 0.0,
            Self::Jpeg => JPEG_SYSTEMATIC,
        }
    }

    /// The limit of the leave-one-view-out median: 2.0 for both tiers.
    #[must_use]
    pub const fn lovo_limit(self) -> f64 {
        match self {
            Self::Raw | Self::Jpeg => 2.0,
        }
    }

    /// The working grid size: the JPEG variant needs a few 8 x 8 blocks.
    #[must_use]
    pub const fn grid_px(self) -> usize {
        match self {
            Self::Raw => 10,
            Self::Jpeg => 16,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The rig and the forward-model setup
// ---------------------------------------------------------------------------------------------

/// Where the light comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Light {
    /// A diffuse panel behind each view (the real rig).
    Backlight,
    /// A uniform all-round surround (the furnace; the main tracer's scene).
    Surround,
}

/// Which spectrum the backlight and the camera see.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spectrum {
    /// A 5000 K CIE LED illuminant over 400 to 700 nm in 8 bins of 8 evaluation points (4.7
    /// nm). The table is verified against the CIE's 1 nm file (`pleochroma::color::led`).
    Led,
    /// The spectrum of the main tracer's white environment over 380 to 780 nm in 40 bins of 4
    /// evaluation points (2.5 nm), so that forward and main tracer weigh every wavelength alike.
    /// The midpoint rule's error for a 23 nm sigma band is nil at any spacing used here
    /// (aliasing `2 exp(-2 pi^2 sigma^2 / h^2)`, see `forward/mod.rs` "Spectral quadrature"),
    /// so a persistent cross-check bias is a transport question, not a quadrature one.
    EnvironmentWhite,
}

/// The knobs of a [`Setup`].
#[derive(Debug, Clone)]
pub struct SetupSpec {
    pub rough: RoughKind,
    pub colour: ColourCase,
    /// The position of the bicolor boundary, mm.
    pub offset_mm: f64,
    /// Number of views (the first four are [`POSITIONS`], more are a ring).
    pub views: usize,
    /// Explicit camera positions; replaces `views` when set.
    pub positions: Option<Vec<(f64, f64, f64)>>,
    /// Maximum working-grid size (pixels across).
    pub grid_px: usize,
    /// Camera-ray samples per pixel.
    pub samples: usize,
    pub threads: usize,
    /// Scale of the rough and the holder (1: 10 mm cube).
    pub scale: f64,
    /// The subdivision of the irregular stone's mesh: 2 gives 320 triangles, 6 gives 81,920 (a
    /// scan may have up to 200,000).
    pub mesh_levels: u32,
    pub px_per_mm: f64,
    pub image_px: u32,
    /// The stone region of the photo that is traced, `[x0, y0, x1, y1]`.
    pub window: [usize; 4],
    pub light: Light,
    pub spectrum: Spectrum,
    pub max_depth: usize,
    /// Trace the dispersion of corundum instead of the rig's constant index.
    pub dispersion: bool,
    pub seed: u64,
}

impl Default for SetupSpec {
    fn default() -> Self {
        Self {
            rough: RoughKind::Cube,
            colour: ColourCase::UniformSaturated,
            offset_mm: 0.3,
            views: 4,
            positions: None,
            grid_px: 10,
            samples: 64,
            threads: 2,
            scale: 1.0,
            mesh_levels: 2,
            px_per_mm: 10.0,
            image_px: 200,
            window: [60, 60, 140, 140],
            light: Light::Backlight,
            spectrum: Spectrum::Led,
            max_depth: 16,
            dispersion: false,
            seed: 0,
        }
    }
}

/// The largest `mesh_levels` of a [`SetupSpec`]: 81,920 triangles (a scan has up to 200,000).
pub const MAX_MESH_LEVELS: u32 = 6;

impl SetupSpec {
    /// Whether the spec can be built and traced: at least one view, sample and working pixel, a
    /// finite positive scale and camera scale, a mesh of at most [`MAX_MESH_LEVELS`], and a
    /// window with a positive area. A bad value is named instead of ending in a division by zero
    /// (a mean over no views) or a panic deep in the tracer.
    ///
    /// # Errors
    ///
    /// The first setting that is out of range, as a sentence.
    pub fn validate(&self) -> Result<(), String> {
        let views = self.positions.as_ref().map_or(self.views, Vec::len);
        if views == 0 {
            return Err("at least one view is needed".to_owned());
        }
        if self.samples == 0 || self.grid_px == 0 {
            return Err("at least one sample and one working pixel are needed".to_owned());
        }
        if !(self.scale.is_finite() && self.scale > 0.0) {
            return Err(format!("the scale must be positive, got {}", self.scale));
        }
        if !(self.px_per_mm.is_finite() && self.px_per_mm > 0.0) {
            return Err(format!("px/mm must be positive, got {}", self.px_per_mm));
        }
        if self.mesh_levels > MAX_MESH_LEVELS {
            return Err(format!(
                "the mesh levels are at most {MAX_MESH_LEVELS}, got {}",
                self.mesh_levels
            ));
        }
        let [x0, y0, x1, y1] = self.window;
        if x1 <= x0 || y1 <= y0 {
            return Err("the window has no area".to_owned());
        }
        Ok(())
    }
}

/// Camera positions for `n` views: the four of [`POSITIONS`] for `n <= 4`, otherwise a ring at
/// alternating elevations (100 mm from the origin, never along Z).
#[must_use]
pub fn view_positions(n: usize) -> Vec<(f64, f64, f64)> {
    if n <= POSITIONS.len() {
        return POSITIONS[..n].to_vec();
    }
    (0..n)
        .map(|i| {
            let azimuth = TAU * i as f64 / n as f64;
            let elevation: f64 = if i % 2 == 0 { 0.45 } else { -0.35 };
            (
                100.0 * elevation.cos() * azimuth.cos(),
                100.0 * elevation.cos() * azimuth.sin(),
                100.0 * elevation.sin(),
            )
        })
        .collect()
}

/// An orthographic camera at `position` looking at the origin, Z up.
#[must_use]
pub fn ortho_pose(position: DVec3, px_per_mm: f64, image_px: u32) -> ViewPose {
    ViewPose::look_at(
        "validation",
        position,
        DVec3::ZERO,
        DVec3::Z,
        Projection::Orthographic { px_per_mm },
        [image_px, image_px],
    )
}

/// The rg grid of the spectrum of the main tracer's white environment (radiance [1, 1, 1]).
#[must_use]
pub fn environment_white_grid() -> [f64; GRID_LEN] {
    let mut grid = [0.0; GRID_LEN];
    for (i, slot) in grid.iter_mut().enumerate() {
        let lambda = GRID_STEP_NM.mul_add(i as f64, GRID_FIRST_NM);
        *slot = f64::from(rgb_to_spectral_radiance([1.0, 1.0, 1.0], f32_of(lambda))).max(0.0);
    }
    grid
}

/// Everything [`trace_rig`] needs, owned.
pub struct Setup {
    pub spec: SetupSpec,
    pub rough: Rough,
    pub truth: Truth,
    pub rig: ColourRig,
    pub index: StoneIndex,
    pub camera: CameraResponse,
    pub backlight: BacklightSpectrum,
    pub options: ForwardOptions,
    pub views: Vec<ViewTraceInput<'static>>,
}

impl Setup {
    /// The setup of `spec` with the truth of its color case.
    #[must_use]
    pub fn new(spec: &SetupSpec) -> Self {
        Self::with_truth(spec, Truth::new(spec.colour, spec.offset_mm))
    }

    /// The setup of `spec` with this truth.
    ///
    /// # Panics
    ///
    /// When the spec cannot be built (a degenerate window or a missing spectrum).
    #[must_use]
    pub fn with_truth(spec: &SetupSpec, truth: Truth) -> Self {
        let rough = Rough::build(spec.rough, spec.scale, spec.mesh_levels);
        let positions = spec
            .positions
            .clone()
            .unwrap_or_else(|| view_positions(spec.views));
        let poses: Vec<ViewPose> = positions
            .iter()
            .map(|&(x, y, z)| ortho_pose(DVec3::new(x, y, z), spec.px_per_mm, spec.image_px))
            .collect();
        let lighting = match spec.light {
            Light::Backlight => {
                let panels: Vec<PanelGeom> = poses
                    .iter()
                    .map(|pose| PanelGeom::facing_camera(pose, 200.0, [400.0, 400.0]))
                    .collect();
                RigLighting::backlight(panels, (0..poses.len()).map(|_| None).collect())
            }
            Light::Surround => RigLighting::uniform_surround(),
        };
        let lighting = match &rough.holder {
            Some(holder) => lighting.with_holder(holder.clone()),
            None => lighting,
        };
        let view_count = poses.len();
        let mut profile = RigProfile::new("validation rig", poses, STONE_N);
        profile.surround_n = rough.surround_n;

        let (backlight, range, bins, sub) = match spec.spectrum {
            Spectrum::Led => (
                BacklightSpectrum::from_led(pleochroma::color::led::LedKind::closest_to_cct(
                    5000.0,
                )),
                [400.0, 700.0],
                8,
                8,
            ),
            Spectrum::EnvironmentWhite => (
                BacklightSpectrum::from_grid(&environment_white_grid())
                    .expect("the white environment spectrum"),
                [380.0, 780.0],
                40,
                4,
            ),
        };
        let index = if spec.dispersion {
            StoneIndex::from_material(&GemMaterial::ruby())
        } else {
            StoneIndex::Rig
        };
        let grid = WorkingGrid::fit(spec.window, spec.grid_px).expect("a valid window");
        Self {
            spec: spec.clone(),
            rough,
            truth,
            rig: ColourRig::new(profile, lighting),
            index,
            camera: CameraResponse::from_srgb(),
            backlight,
            options: ForwardOptions {
                samples: spec.samples,
                max_sample_factor: 1,
                threads: spec.threads,
                max_depth: spec.max_depth,
                lambda_range_nm: range,
                bins,
                spectral_sub: sub,
                seed: spec.seed,
                ..ForwardOptions::default()
            },
            views: (0..view_count)
                .map(|v| ViewTraceInput::new(v, grid))
                .collect(),
        }
    }

    /// The input of the forward tracer.
    #[must_use]
    pub fn input(&self) -> ForwardInput<'_> {
        ForwardInput {
            mesh: &self.rough.mesh,
            alignment: Rigid::IDENTITY,
            rig: &self.rig,
            surfaces: &self.rough.surfaces,
            index: &self.index,
            zones: self.truth.geometry.as_ref(),
            inclusions: &[],
            camera: &self.camera,
            backlight: &self.backlight,
            views: &self.views,
            options: &self.options,
            cache_dir: None,
        }
    }

    /// The scene of the `locate` module (for marks, overlays and suggestions).
    ///
    /// # Panics
    ///
    /// When the synthetic rig is not usable.
    #[must_use]
    pub fn scene(&self) -> Scene<'_> {
        Scene::try_new(&self.rough.mesh, &self.rig.rig, Rigid::IDENTITY)
            .expect("the synthetic rig is usable")
    }

    /// Traces the rig.
    ///
    /// # Panics
    ///
    /// When the trace fails.
    #[must_use]
    pub fn trace(&self) -> ForwardRecords {
        trace_rig(&self.input(), &AtomicBool::new(false), &mut |_| {}).expect("the trace runs")
    }
}

/// The solver settings that keep the tests quick (the bench uses `FitConfig::default()`).
///
/// The priors, the host and the common gain are the shipped defaults: model B alone (`host_id`
/// `None`; a chromophore model next to it would double the solve time), the Gaussian-process
/// smoothness and L1 magnitude priors, the gain split and `fix_common_gain` (the white frames fix
/// the common exposure). A test must not fit with a setting the application does not use.
#[must_use]
pub fn quick_fit_config(threads: usize) -> FitConfig {
    FitConfig {
        host_id: None,
        seeds: 4,
        stage1_iterations: 10,
        finalists: 1,
        threads,
        ..FitConfig::default()
    }
}

/// The natural logarithm of the synthetic photos' per-view gains, in the order of the records.
#[must_use]
pub fn truth_log_gains(views: usize) -> Vec<f64> {
    (0..views)
        .map(|slot| GAINS[slot % GAINS.len()].ln())
        .collect()
}
