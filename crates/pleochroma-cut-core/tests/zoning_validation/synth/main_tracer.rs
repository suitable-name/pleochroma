//! The main CPU tracer's photos of a cube in a uniform white furnace and the cross-check against
//! the forward model.

use glam::{DVec2, Vec3};
use pleochroma::{
    color::cie1931::CIE_1931_Y_INTEGRAL_5NM,
    geometry::GpuFacetPlane,
    optics::{
        materials::GemMaterial,
        raytracer::{EnvironmentSource, Ray, TraceRay, cie_1931_cmf, hash_u32, trace_spectral_ray},
        zoning::ZonedAbsorption,
    },
    renderer::env_map::{EnvironmentMap, rgb_to_spectral_radiance},
};
use pleochroma_cut_core::rough_plan::{
    camera_spectral::CameraResponse,
    colour_fit::{
        forward::{ForwardRecords, evaluate},
        solve::ObservedView,
    },
};

use super::{
    Light, MM_PER_MODEL_UNIT, RoughKind, STONE_N, Setup, SetupSpec, Spectrum, Truth, f32_of, u32_of,
};

// ---------------------------------------------------------------------------------------------
// Photos from the main CPU tracer (a cube in a uniform white furnace)
// ---------------------------------------------------------------------------------------------

/// Linear sRGB from XYZ (D65), the inverse of the matrix `CameraResponse::from_srgb` is built
/// on, so that this is the camera of the forward model.
const XYZ_TO_SRGB: [[f64; 3]; 3] = [
    [3.240_454_2, -1.537_138_5, -0.498_531_4],
    [-0.969_266_0, 1.876_010_8, 0.041_556_0],
    [0.055_643_4, -0.204_025_9, 1.057_225_2],
];

fn xyz_to_camera_rgb(xyz: [f64; 3]) -> [f64; 3] {
    let mut out = [0.0; 3];
    for (slot, row) in out.iter_mut().zip(&XYZ_TO_SRGB) {
        for (coefficient, component) in row.iter().zip(&xyz) {
            *slot = coefficient.mul_add(*component, *slot);
        }
    }
    out
}

/// The camera RGB of the empty white furnace: the CMF-weighted spectral reconstruction of the
/// environment radiance [1, 1, 1] (the quantity the main tracer's own white-furnace tests
/// compare a clear stone with).
#[must_use]
pub fn furnace_camera_rgb() -> [f64; 3] {
    let mut xyz = [0.0_f64; 3];
    for step in 0..=(780 - 380) {
        let lambda = 380.0_f32 + step as f32;
        let spec = f64::from(rgb_to_spectral_radiance([1.0, 1.0, 1.0], lambda));
        let cmf = cie_1931_cmf(lambda);
        for (k, acc) in xyz.iter_mut().enumerate() {
            *acc = f64::mul_add(f64::from(cmf[k]), spec, *acc);
        }
    }
    let integral = f64::from(CIE_1931_Y_INTEGRAL_5NM);
    xyz_to_camera_rgb([xyz[0] / integral, xyz[1] / integral, xyz[2] / integral])
}

/// The camera RGB of the empty white furnace through `camera` (the response the forward model
/// uses): the trapezoid integral of the camera sensitivity times the environment's spectral
/// radiance, over the Y integral of the CIE table (the normalisation of the main tracer's XYZ).
/// For the sRGB fallback response this is the same quantity as [`furnace_camera_rgb`] up to the
/// quadrature (5 nm trapezoid against 1 nm sum).
#[must_use]
pub fn camera_furnace_rgb(camera: &CameraResponse) -> [f64; 3] {
    let rgb = camera
        .camera_rgb(&|lambda| f64::from(rgb_to_spectral_radiance([1.0, 1.0, 1.0], f32_of(lambda))));
    let integral = f64::from(CIE_1931_Y_INTEGRAL_5NM);
    [rgb[0] / integral, rgb[1] / integral, rgb[2] / integral]
}

/// The bounce limit of the main tracer, and of the forward model when it is compared with it.
///
/// Both trace the same number of bounces, so a pale stone, whose trapped light bounces long, does
/// not lose different shares of its weight at the depth limit.
pub const MAIN_TRACER_DEPTH: u32 = 64;

/// The six planes of the cube with half edge `half` model units (`n . x + d <= 0` inside).
#[must_use]
pub fn cube_planes(half: f32) -> Vec<GpuFacetPlane> {
    let mut planes = Vec::with_capacity(6);
    for axis in 0..3 {
        for sign in [-1.0_f32, 1.0] {
            let mut normal = Vec3::ZERO;
            normal[axis] = sign;
            planes.push(GpuFacetPlane::try_new(normal, -half).expect("a valid cube face"));
        }
    }
    planes
}

/// The truth as a material of the main tracer: a non-dispersive stone of [`STONE_N`] with the
/// zoned absorption (a uniform stone is a zoned one without shaped zones), per mm, with
/// [`MM_PER_MODEL_UNIT`] millimetres per model unit.
#[must_use]
pub fn main_material(truth: &Truth) -> GemMaterial {
    let zoning = truth
        .geometry
        .clone()
        .unwrap_or_else(|| ZonedAbsorption::new(truth.zone(0).clone()));
    GemMaterial::new_custom(
        "validation stone",
        f32_of(STONE_N),
        0.0,
        0.0,
        [0.0, 0.0, 0.0],
    )
    .with_zoning(zoning)
    .with_absorption_path_scale(MM_PER_MODEL_UNIT)
}

/// The three channels and their mean on the same path. The channels share
/// the path, so treating them as independent loses their covariance.
fn with_mean([r, g, b]: [f64; 3]) -> [f64; 4] {
    [r, g, b, (r + g + b) / 3.0]
}

/// First and second moments of the furnace observations. The main tracer
/// contributes one draw at a time. A forward record represents all samples
/// in a cluster, with its weight normalized by the number of draws.
#[derive(Default)]
struct Moments {
    first: [f64; 4],
    second: [f64; 4],
}

impl Moments {
    fn add(&mut self, rgb: [f64; 3], weight: f64) {
        for (c, x) in with_mean(rgb).into_iter().enumerate() {
            self.first[c] = weight.mul_add(x, self.first[c]);
            self.second[c] = x.mul_add(weight * x, self.second[c]);
        }
    }

    fn variance_of_mean(&self, n: f64, normalization: f64) -> [f64; 4] {
        std::array::from_fn(|c| {
            let mean = self.first[c] / normalization;
            mean.mul_add(-mean, self.second[c] / normalization).max(0.0) / (n - 1.0).max(1.0)
        })
    }
}

/// Four equally likely rays, two reflected, two attenuated to a quarter.
/// Their clear weights are identical. The sample variance of their mean
/// is 4 * (3/8)^2 / (4 * 3), including for the shared RGB mean.
#[test]
fn absorbed_paths_have_variance_even_when_the_clear_furnace_is_constant() {
    let mut forward = Moments::default();
    forward.add([1.0; 3], 0.5);
    forward.add([0.25; 3], 0.5);
    let mut main = Moments::default();
    for x in [1.0, 0.25, 0.25, 1.0] {
        main.add([x; 3], 1.0);
    }
    for variance in [
        forward.variance_of_mean(4.0, 1.0),
        main.variance_of_mean(4.0, 4.0),
    ] {
        assert_eq!(variance.map(f64::to_bits), [(3.0_f64 / 64.0).to_bits(); 4]);
    }
}

/// Here the index is constant, the polished furnace has unit exit weights,
/// and each stored path applies to all wavelengths. Evaluate each such
/// path before squaring it. Compression discards within-cluster variation,
/// so this is an estimate on the same records as the forward prediction.
fn forward_moments(records: &ForwardRecords, truth: &Truth, slot: usize, p: usize) -> Moments {
    let view = &records.views[slot];
    assert_eq!(records.spectral.traced_bins, 1);
    let mut moments = Moments::default();
    for path in view.pixel_records(p, 0, 1).iter() {
        let mut rgb = [0.0; 3];
        for point in &records.spectral.eval_points {
            let depth: f64 = path.lengths[..records.n_zones]
                .iter()
                .enumerate()
                .map(|(zone, length)| f64::from(*length) * truth.alpha(zone, point.lambda_nm))
                .sum();
            let transmittance = (-depth).exp();
            for (value, weight) in rgb.iter_mut().zip(point.weight) {
                *value = weight.mul_add(transmittance, *value);
            }
        }
        moments.add(rgb, f64::from(path.weight));
    }
    moments
}

/// The main tracer's image of one view on the working grid: the camera RGB relative to the empty
/// furnace, its mean over the samples and the variance of that mean.
#[derive(Debug, Clone)]
pub struct MainView {
    pub view: usize,
    pub width: usize,
    pub height: usize,
    pub mean: Vec<[f64; 3]>,
    variance_of_mean: Vec<[f64; 4]>,
    reductions: Vec<Reduction>,
}

impl MainView {
    /// The view as solver input (the variance floored).
    #[must_use]
    pub fn observed(&self) -> ObservedView {
        ObservedView {
            view: self.view,
            width: self.width,
            height: self.height,
            values: self
                .mean
                .iter()
                .map(|m| [f32_of(m[0]), f32_of(m[1]), f32_of(m[2])])
                .collect(),
            variance: self
                .variance_of_mean
                .iter()
                .map(|v| {
                    [
                        f32_of(v[0].max(1e-6)),
                        f32_of(v[1].max(1e-6)),
                        f32_of(v[2].max(1e-6)),
                    ]
                })
                .collect(),
        }
    }
}

/// Renders the cube of `setup` with the main CPU tracer: for every working pixel of every view
/// `spp` rays spread over the pixel footprint (as the forward model does) of the orthographic
/// camera, in a uniform white furnace.
///
/// # Panics
///
/// When the setup is not the unit cube (`scale` 1) of the main tracer's reach.
#[must_use]
pub fn render_main(setup: &Setup, spp: u32, salt: u32) -> Vec<MainView> {
    render_furnace(setup, spp, salt, None)
}

fn render_furnace(
    setup: &Setup,
    spp: u32,
    salt: u32,
    control: Option<&FurnaceControl>,
) -> Vec<MainView> {
    assert!(
        setup.rough.kind.main_tracer_can_render() && (setup.spec.scale - 1.0).abs() < 1e-12,
        "the main tracer renders the unit cube only"
    );
    let half_units = 5.0 / MM_PER_MODEL_UNIT;
    let planes = cube_planes(half_units);
    let material = main_material(&setup.truth);
    let environment = EnvironmentMap::uniform(64, 32, [1.0, 1.0, 1.0]);
    // The reference is the empty furnace seen through the same camera response the forward
    // model weighs its wavelengths with, not a separate CMF reconstruction.
    let reference = camera_furnace_rgb(&setup.camera);
    let to_units = f64::from(MM_PER_MODEL_UNIT).recip();
    let mut out = Vec::with_capacity(setup.views.len());
    for (slot, view) in setup.views.iter().enumerate() {
        let pose = &setup.rig.rig.views[view.view];
        let (width, height) = (view.grid.width, view.grid.height);
        let mut mean = vec![[0.0_f64; 3]; width * height];
        let mut variance_of_mean = vec![[0.0_f64; 4]; width * height];
        let mut reductions = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let pixel = y * width + x;
                // The forward model averages over the whole working-pixel footprint, so the main
                // tracer must as well: a centre ray alone sees a zone boundary that cuts a pixel
                // as all-or-nothing (a 1.7 percent bias of the bicolor cross-check). The rays
                // are low-discrepancy points with a per-pixel shift, deterministic.
                let [u0, v0, u1, v1] = view.grid.footprint(x, y);
                let pixel_id = u32_of(slot * width * height + pixel);
                let shift_x = f64::from(hash_u32(pixel_id ^ 0x9E37_79B9)) / 4_294_967_296.0;
                let shift_y = f64::from(hash_u32(pixel_id ^ 0x85EB_CA6B)) / 4_294_967_296.0;
                let mut moments = Moments::default();
                let mut residual = Residual::default();
                for s in 0..spp {
                    let draw = f64::from(s) + 1.0;
                    let fx = 0.754_877_666_246_692_7f64.mul_add(draw, shift_x).fract();
                    let fy = 0.569_840_290_998_053_3f64.mul_add(draw, shift_y).fract();
                    let at = DVec2::new(fx.mul_add(u1 - u0, u0), fy.mul_add(v1 - v0, v0));
                    let (origin, direction) = pose.pixel_ray(at);
                    let ray = Ray {
                        origin: (origin * to_units).as_vec3(),
                        dir: direction.as_vec3(),
                    };
                    let seed = hash_u32(pixel_id ^ hash_u32(s ^ salt));
                    let hero = (hash_u32(seed) as f32) / 4_294_967_295.0;
                    let xyz = trace_spectral_ray(
                        TraceRay {
                            initial_ray: ray,
                            max_bounces: MAIN_TRACER_DEPTH,
                            environment: EnvironmentSource::hdr(&environment),
                            rng_seed: seed,
                            hero_rand: hero,
                        },
                        &planes,
                        &material,
                        None,
                    );
                    let rgb =
                        xyz_to_camera_rgb([f64::from(xyz.x), f64::from(xyz.y), f64::from(xyz.z)]);
                    let normalized = std::array::from_fn(|c| rgb[c] / reference[c]);
                    moments.add(normalized, 1.0);
                    if let Some(control) = control {
                        let correction = control.main_draw((slot, pixel), (fx, fy), seed);
                        residual.add(with_mean(normalized)[3], correction);
                    }
                }
                let n = f64::from(spp);
                mean[pixel] = std::array::from_fn(|c| moments.first[c] / n);
                variance_of_mean[pixel] = moments.variance_of_mean(n, n);
                if control.is_some() {
                    reductions.push(residual.finish(n));
                }
            }
        }
        out.push(MainView {
            view: view.view,
            width,
            height,
            mean,
            variance_of_mean,
            reductions,
        });
    }
    out
}

/// The mean relative radiance of a stone in the white furnace, once by the forward model and
/// once by the main CPU tracer, over the same pixels (those the forward model keeps).
#[derive(Debug, Clone, Copy)]
pub struct Agreement {
    pub forward: f64,
    pub main: f64,
    /// Unadjusted forward and main means and standard errors for failure reports.
    pub raw: Option<[f64; 4]>,
    /// Standard error estimated with the actual absorption on the recorded paths.
    pub forward_se: f64,
    /// The Monte-Carlo standard error of `main`: the root of the summed per-pixel variances of
    /// the mean, over the number of pixels.
    pub main_se: f64,
}

impl Agreement {
    /// `|forward - main| / main`.
    #[must_use]
    pub fn relative_difference(&self) -> f64 {
        (self.forward - self.main).abs() / self.main.abs().max(1e-12)
    }

    /// `|forward - main|` in units of the combined standard error: within 2 the difference is
    /// compatible with Monte-Carlo noise (raise the samples), beyond 2 it is a bias.
    #[must_use]
    pub fn z_score(&self) -> f64 {
        (self.forward - self.main).abs() / self.forward_se.hypot(self.main_se).max(1e-12)
    }
}

/// The furnace cross-check of the unit cube for `truth` (three views, 10 x 10 working pixels).
#[must_use]
pub fn furnace_agreement(truth: &Truth, forward_samples: usize, main_spp: u32) -> Agreement {
    whole_image(truth, forward_samples, main_spp)[3]
}

fn whole_image(truth: &Truth, forward_samples: usize, main_spp: u32) -> [Agreement; 4] {
    furnace_groups(truth, forward_samples, main_spp, Grouping::Whole)[0]
        .expect("the forward model kept no pixel")
}

/// The furnace cross-check per image quadrant: for every view slot and every quadrant of
/// its working grid (split at `width / 2` and `height / 2`, numbered 0 to 3 row by row), the
/// channel-mean [`Agreement`] over the quadrant's valid pixels, as `(slot, quadrant, agreement)`.
/// A quadrant without a valid pixel is left out. The whole-image mean of [`furnace_agreement`]
/// cannot see a zone on the wrong side of its plane or a mirrored view; the quadrants can.
#[must_use]
pub fn furnace_agreement_blocks(
    truth: &Truth,
    forward_samples: usize,
    main_spp: u32,
) -> Vec<(usize, usize, Agreement)> {
    furnace_groups(truth, forward_samples, main_spp, Grouping::Quadrants)
        .into_iter()
        .enumerate()
        .filter_map(|(group, channels)| channels.map(|c| (group / 4, group % 4, c[3])))
        .collect()
}

/// [`furnace_agreement`] per camera channel (red, green, blue): a calibration offset that depends
/// on the color of the stone (the camera response, the light spectrum, the wavelength grid) shows
/// here while the channel mean may still agree.
#[must_use]
pub fn furnace_agreement_rgb(
    truth: &Truth,
    forward_samples: usize,
    main_spp: u32,
) -> [Agreement; 3] {
    let [red, green, blue, _] = whole_image(truth, forward_samples, main_spp);
    [red, green, blue]
}

#[derive(Clone, Copy)]
enum Grouping {
    Whole,
    Quadrants,
}

impl Grouping {
    fn index(self, slot: usize, pixel: usize, width: usize, height: usize) -> usize {
        match self {
            Self::Whole => 0,
            Self::Quadrants => {
                4 * slot
                    + 2 * usize::from(pixel / width >= height / 2)
                    + usize::from(pixel % width >= width / 2)
            }
        }
    }
}

#[test]
fn the_whole_image_includes_all_twelve_quadrants_of_the_three_views() {
    for slot in 0..3 {
        for (quadrant, pixel) in [0, 5, 50, 55].into_iter().enumerate() {
            assert_eq!(Grouping::Whole.index(slot, pixel, 10, 10), 0);
            assert_eq!(
                Grouping::Quadrants.index(slot, pixel, 10, 10),
                4 * slot + quadrant
            );
        }
    }
}

/// Accumulate either all views together or each quadrant of each view,
/// using the same valid pixels and sampling statistics for both comparisons.
fn furnace_groups(
    truth: &Truth,
    forward_samples: usize,
    main_spp: u32,
    grouping: Grouping,
) -> Vec<Option<[Agreement; 4]>> {
    let spec = SetupSpec {
        rough: RoughKind::Cube,
        views: 3,
        grid_px: 10,
        samples: forward_samples,
        light: Light::Surround,
        spectrum: Spectrum::EnvironmentWhite,
        max_depth: MAIN_TRACER_DEPTH as usize,
        ..SetupSpec::default()
    };
    let setup = Setup::with_truth(&spec, truth.clone());
    let records = setup.trace();
    let alpha = |zone: usize, lambda: f64| truth.alpha(zone, lambda);
    let predictions = evaluate(&records, &alpha);
    let control =
        matches!(grouping, Grouping::Quadrants).then(|| FurnaceControl::new(&records, truth));
    let main = render_furnace(&setup, main_spp, 0xA11C_E000, control.as_ref());
    let count = match grouping {
        Grouping::Whole => 1,
        Grouping::Quadrants => 4 * predictions.len(),
    };
    let mut sums = vec![GroupSums::default(); count];
    for (slot, pred) in predictions.iter().enumerate() {
        let (width, height) = (pred.grid.width, pred.grid.height);
        for p in 0..pred.rgb.len() {
            if !pred.valid[p] {
                continue;
            }
            let moments = forward_moments(&records, truth, slot, p);
            let variance = moments.variance_of_mean(f64::from(records.views[slot].samples[p]), 1.0);
            let forward = with_mean(pred.rgb[p].map(f64::from));
            let reference = with_mean(main[slot].mean[p]);
            let group = &mut sums[grouping.index(slot, p, width, height)];
            for c in 0..4 {
                group.forward[c] += forward[c];
                group.main[c] += reference[c];
                group.var_forward[c] += variance[c];
                group.var_main[c] += main[slot].variance_of_mean[p][c];
            }
            if let Some(control) = &control {
                let f = control.forward_pixel(&setup, &records, slot, p, forward[3], &moments);
                let m = main[slot].reductions[p];
                group.reduced_forward.correction += f.correction;
                group.reduced_forward.variance += f.variance;
                group.reduced_main.correction += m.correction;
                group.reduced_main.variance += m.variance;
            }
            group.count += 1;
        }
    }
    if control.is_some() {
        for (index, group) in sums.iter_mut().enumerate() {
            group.apply_control(index);
        }
    }
    sums.iter().map(GroupSums::agreements).collect()
}

/// The running sums of one pixel group of [`furnace_groups`].
#[derive(Clone, Default)]
struct GroupSums {
    forward: [f64; 4],
    main: [f64; 4],
    var_forward: [f64; 4],
    var_main: [f64; 4],
    raw: Option<[f64; 4]>,
    reduced_forward: Reduction,
    reduced_main: Reduction,
    count: usize,
}

impl GroupSums {
    fn apply_control(&mut self, index: usize) {
        let raw = self.agreements().expect("nonempty quadrant")[3];
        self.raw = Some([raw.forward, raw.main, raw.forward_se, raw.main_se]);
        // Both actual samplers must correlate with their predicted branch.
        // An unrelated draw stream would add variance instead of removing it.
        assert!(
            self.reduced_forward.variance < self.var_forward[3],
            "forward group {index}: {raw:?}"
        );
        assert!(
            self.reduced_main.variance < self.var_main[3],
            "main group {index}: {raw:?}"
        );
        self.forward[3] -= self.reduced_forward.correction;
        self.main[3] -= self.reduced_main.correction;
        self.var_forward[3] = self.reduced_forward.variance;
        self.var_main[3] = self.reduced_main.variance;
    }

    /// The per-channel agreements of the group; `None` for a group without a valid pixel.
    fn agreements(&self) -> Option<[Agreement; 4]> {
        if self.count == 0 {
            return None;
        }
        let n = self.count as f64;
        Some([0, 1, 2, 3].map(|c| Agreement {
            forward: self.forward[c] / n,
            raw: if c == 3 { self.raw } else { None },
            main: self.main[c] / n,
            forward_se: self.var_forward[c].sqrt() / n,
            main_se: self.var_main[c].sqrt() / n,
        }))
    }
}

mod furnace_control;
use furnace_control::{FurnaceControl, Reduction, Residual};
