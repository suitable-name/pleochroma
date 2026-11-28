//! What the timing tools of the colour fit share: the timer, the `MEASURE` line, and a rig scene
//! whose working grid has any size.
//!
//! The scene is the one of the solver's and the zone code's tests (a 10 mm cube, four
//! orthographic cameras, a backlight), except that the working grid is `working_px` pixels across
//! a 12 mm window, so a stone of the product's working size can be built. The wizard works on at
//! most [`DEFAULT_WORKING_PX`](crate::rough_plan::photometry::DEFAULT_WORKING_PX) = 384 pixels
//! along the longer side of the stone's region.

use std::{
    fmt::{Display, Write as _},
    hint::black_box,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

use glam::DVec3;
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
};

use super::{
    ColourRig,
    forward::{
        ForwardInput, ForwardOptions, ForwardRecords, PanelGeom, RigLighting, SpectralModel,
        StoneIndex, SurfaceMap, ViewTraceInput, evaluate, trace_rig,
    },
    solve::{FIT_BASIS_NM, ObservedView, SmoothBasisModel},
    test_rng::Noise,
};
use crate::rough_plan::{
    camera_spectral::{BacklightSpectrum, CameraResponse},
    locate::{Projection, RigProfile, Rigid, ViewPose, box_mesh},
    photometry::WorkingGrid,
    shape::RoughMesh,
};

// ---------------------------------------------------------------------------------------------
// Timing
// ---------------------------------------------------------------------------------------------

/// A call is measured until at least this long has passed.
const MIN_MEASURE: Duration = Duration::from_millis(200);
/// The most repetitions of a measurement.
const MAX_REPS: usize = 2000;
/// A warm-up call this long is the measurement itself (a repetition would double a tool's run).
const HEAVY_WARM_UP: Duration = Duration::from_secs(1);

/// The mean wall time of a call and the result of its last run.
pub struct Timed<R> {
    /// The mean per call, milliseconds.
    pub mean_ms: f64,
    /// The calls the mean is taken over.
    pub reps: usize,
    /// What the last call returned.
    pub last: R,
}

/// Milliseconds of a duration.
pub fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1e3
}

/// Runs `call` once to warm up, then repeatedly until 200 ms have passed (at most 2000 calls),
/// and returns the mean per call. A warm-up call of a second or more is the measurement (one
/// repetition), so a slow call is not run twice.
pub fn time_mean<R>(mut call: impl FnMut() -> R) -> Timed<R> {
    let started = Instant::now();
    let mut last = black_box(call());
    let warm_up = started.elapsed();
    if warm_up >= HEAVY_WARM_UP {
        return Timed {
            mean_ms: ms(warm_up),
            reps: 1,
            last,
        };
    }
    let started = Instant::now();
    let mut reps = 0_usize;
    while reps < MAX_REPS && (reps == 0 || started.elapsed() < MIN_MEASURE) {
        last = black_box(call());
        reps += 1;
    }
    Timed {
        mean_ms: ms(started.elapsed()) / reps as f64,
        reps,
        last,
    }
}

/// One `MEASURE <id> key=value ...` line.
pub struct Measure(String);

impl Measure {
    /// A line for the item `id`.
    pub fn new(id: &str) -> Self {
        Self(format!("MEASURE {id}"))
    }

    /// Adds `key=value` (the value must hold no space).
    #[must_use]
    pub fn with(mut self, key: &str, value: impl Display) -> Self {
        let _ = write!(self.0, " {key}={value}");
        self
    }

    /// Adds a time in milliseconds with three decimals.
    #[must_use]
    pub fn ms(self, key: &str, value: f64) -> Self {
        self.with(key, format!("{value:.3}"))
    }

    /// Adds a number in scientific notation (a difference that may be tiny).
    #[must_use]
    pub fn sci(self, key: &str, value: f64) -> Self {
        self.with(key, format!("{value:.3e}"))
    }

    /// Adds a number with `digits` decimals.
    #[must_use]
    pub fn num(self, key: &str, value: f64, digits: usize) -> Self {
        self.with(key, format!("{value:.digits$}"))
    }

    /// Prints the line.
    pub fn print(self) {
        println!("{}", self.0);
    }
}

// ---------------------------------------------------------------------------------------------
// The scene
// ---------------------------------------------------------------------------------------------

/// Camera positions around the cube (up is +Z; none looks along it).
const POSITIONS: [(f64, f64, f64); 4] = [
    (0.0, -100.0, 0.0),
    (-70.0, -70.0, 30.0),
    (70.0, -70.0, -30.0),
    (0.0, -80.0, 60.0),
];

/// The width of the working window, mm (the cube is 10 mm).
const WINDOW_MM: f64 = 12.0;
/// Image pixels around the working window.
const MARGIN_PX: usize = 16;
/// The standard deviation of the synthetic photos, and their stated variance root.
pub const PHOTO_SIGMA: f64 = 0.005;
/// Camera-ray samples per working pixel of the traces.
pub const SAMPLES: usize = 128;

/// The rig, the stone and the options of a trace; every call builds the input it needs.
pub struct RigScene {
    mesh: RoughMesh,
    rig: ColourRig,
    index: StoneIndex,
    camera: CameraResponse,
    backlight: BacklightSpectrum,
    options: ForwardOptions,
    views: Vec<ViewTraceInput<'static>>,
    /// Working pixels across each view's grid.
    pub working_px: usize,
}

impl RigScene {
    /// A scene with a `working_px` x `working_px` grid per view, `samples` rays per pixel and
    /// `threads` tracer threads (0 means all cores).
    pub fn new(working_px: usize, samples: usize, threads: usize) -> Self {
        let side = u32::try_from(working_px + 2 * MARGIN_PX).expect("a small image");
        let poses: Vec<ViewPose> = POSITIONS
            .iter()
            .map(|&(x, y, z)| {
                ViewPose::look_at(
                    "timing",
                    DVec3::new(x, y, z),
                    DVec3::ZERO,
                    DVec3::Z,
                    Projection::Orthographic {
                        px_per_mm: working_px as f64 / WINDOW_MM,
                    },
                    [side, side],
                )
            })
            .collect();
        let panels: Vec<PanelGeom> = poses
            .iter()
            .map(|pose| PanelGeom::facing_camera(pose, 200.0, [400.0, 400.0]))
            .collect();
        let lighting = RigLighting::backlight(panels, POSITIONS.iter().map(|_| None).collect());
        let mut profile = RigProfile::new("timing rig", poses, 1.6);
        profile.surround_n = 1.0;
        let region = [
            MARGIN_PX,
            MARGIN_PX,
            MARGIN_PX + working_px,
            MARGIN_PX + working_px,
        ];
        let grid = WorkingGrid::fit(region, working_px).expect("a valid region");
        Self {
            mesh: box_mesh(DVec3::splat(5.0)).expect("a cube"),
            rig: ColourRig::new(profile, lighting),
            index: StoneIndex::Rig,
            camera: CameraResponse::from_srgb(),
            backlight: BacklightSpectrum::from_led(
                pleochroma::color::led::LedKind::closest_to_cct(5000.0),
            ),
            options: ForwardOptions {
                samples,
                max_sample_factor: 1,
                threads,
                ..ForwardOptions::default()
            },
            views: (0..POSITIONS.len())
                .map(|v| ViewTraceInput::new(v, grid))
                .collect(),
            working_px,
        }
    }

    /// The tracer's input for `surfaces` and `zones` (no disk cache: every trace is a real one).
    pub fn input<'a>(
        &'a self,
        surfaces: &'a SurfaceMap,
        zones: Option<&'a ZonedAbsorption>,
    ) -> ForwardInput<'a> {
        ForwardInput {
            mesh: &self.mesh,
            alignment: Rigid::IDENTITY,
            rig: &self.rig,
            surfaces,
            index: &self.index,
            zones,
            inclusions: &[],
            camera: &self.camera,
            backlight: &self.backlight,
            views: &self.views,
            options: &self.options,
            cache_dir: None,
        }
    }

    /// Traces the rig.
    pub fn trace(&self, surfaces: &SurfaceMap, zones: Option<&ZonedAbsorption>) -> ForwardRecords {
        trace_rig(
            &self.input(surfaces, zones),
            &AtomicBool::new(false),
            &mut |_| {},
        )
        .expect("the trace runs")
    }
}

// ---------------------------------------------------------------------------------------------
// Zonings and photos
// ---------------------------------------------------------------------------------------------

/// A zone absorption whose bands do not matter (the geometry is what the tracer reads).
fn placeholder(peak: f32) -> ZoneAbsorption {
    ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
        550.0, 40.0, peak,
    )]))
}

/// The base zone plus the half space `x >= offset`: one free boundary parameter.
pub fn bicolour(offset: f64) -> ZonedAbsorption {
    let mut zoned = ZonedAbsorption::new(placeholder(0.1));
    zoned.zones.push(Zone {
        shape: ZoneShape::HalfSpace {
            normal: DVec3::X,
            offset,
        },
        absorption: placeholder(0.3),
    });
    zoned
}

/// The bicolour plus the slab `offset_min <= z <= offset_max`: three free boundary parameters.
pub fn banded(offset: f64, offset_min: f64, offset_max: f64) -> ZonedAbsorption {
    let mut zoned = bicolour(offset);
    zoned.zones.push(Zone {
        shape: ZoneShape::Slab {
            normal: DVec3::Z,
            offset_min,
            offset_max,
        },
        absorption: placeholder(0.2),
    });
    zoned
}

/// Log-linear amplitudes about `a0` per mm at 540 nm, with the log-slope `slope` per 40 nm, on
/// the bands of the fit basis.
fn log_linear(a0: f64, slope: f64) -> Vec<f64> {
    FIT_BASIS_NM
        .iter()
        .map(|&(centre, _)| a0.ln() + slope * (f64::from(centre) - 540.0) / 40.0)
        .collect()
}

/// The smooth-basis truth of `zones` zones (at most 3): amplitude and log-slope per zone.
pub fn smooth_truth(zones: usize) -> Box<dyn Fn(usize, f64) -> f64> {
    const SHAPES: [(f64, f64); 3] = [(0.03, 0.2), (0.12, -0.2), (0.06, 0.0)];
    let model = SmoothBasisModel::new(zones);
    let mut params = Vec::new();
    for &(a0, slope) in SHAPES.iter().take(zones) {
        params.extend(log_linear(a0, slope));
    }
    Box::new(move |zone, lambda| model.alpha(zone, lambda, &params))
}

/// Photos of `records` for the absorption `alpha(zone, lambda)`: gain 1, noise [`PHOTO_SIGMA`]
/// (also the stated variance), seeded.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the synthetic photos are stored as f32 like real observations; values are in the normal float range"
)]
pub fn synthetic_photos(
    records: &ForwardRecords,
    alpha: &dyn Fn(usize, f64) -> f64,
) -> Vec<ObservedView> {
    evaluate(records, alpha)
        .iter()
        .enumerate()
        .map(|(slot, prediction)| {
            let mut noise = Noise(
                7_u64
                    .wrapping_mul(0x1000_0001)
                    .wrapping_add(slot as u64 + 1),
            );
            let values: Vec<[f32; 3]> = prediction
                .rgb
                .iter()
                .zip(&prediction.valid)
                .map(|(rgb, &valid)| {
                    if valid {
                        rgb.map(|c| PHOTO_SIGMA.mul_add(noise.gaussian(), f64::from(c)) as f32)
                    } else {
                        [0.0; 3]
                    }
                })
                .collect();
            let variance = vec![[(PHOTO_SIGMA * PHOTO_SIGMA) as f32; 3]; values.len()];
            ObservedView {
                view: prediction.view,
                width: prediction.grid.width,
                height: prediction.grid.height,
                values,
                variance,
            }
        })
        .collect()
}
