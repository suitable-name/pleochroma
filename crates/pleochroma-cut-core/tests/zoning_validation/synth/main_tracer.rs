//! The main CPU tracer's photos of a cube in a uniform white furnace and the cross-check against
//! the forward model.

use glam::{DVec2, Vec3};
use pleochroma::{
    color::cie1931::CIE_1931_Y_INTEGRAL_5NM,
    geometry::GpuFacetPlane,
    optics::{
        materials::GemMaterial,
        raytracer::{EnvironmentSource, Ray, cie_1931_cmf, hash_u32, trace_spectral_ray},
        zoning::ZonedAbsorption,
    },
    renderer::env_map::{EnvironmentMap, rgb_to_spectral_radiance},
};
use pleochroma_cut_core::rough_plan::{
    camera_spectral::CameraResponse,
    colour_fit::{forward::evaluate, solve::ObservedView},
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
            planes.push(GpuFacetPlane::new(normal, -half));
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

/// The main tracer's image of one view on the working grid: the camera RGB relative to the empty
/// furnace, its mean over the samples and the variance of that mean.
#[derive(Debug, Clone)]
pub struct MainView {
    pub view: usize,
    pub width: usize,
    pub height: usize,
    pub mean: Vec<[f64; 3]>,
    pub variance_of_mean: Vec<[f64; 3]>,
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
        let mut variance_of_mean = vec![[0.0_f64; 3]; width * height];
        for y in 0..height {
            for x in 0..width {
                let pixel = y * width + x;
                // The forward model averages over the whole working-pixel footprint, so the main
                // tracer must as well: a centre ray alone sees a zone boundary that cuts a pixel
                // as all-or-nothing (a 1.7 percent bias of the bicolour cross-check). The rays
                // are low-discrepancy points with a per-pixel shift, deterministic.
                let [u0, v0, u1, v1] = view.grid.footprint(x, y);
                let pixel_id = u32_of(slot * width * height + pixel);
                let shift_x = f64::from(hash_u32(pixel_id ^ 0x9E37_79B9)) / 4_294_967_296.0;
                let shift_y = f64::from(hash_u32(pixel_id ^ 0x85EB_CA6B)) / 4_294_967_296.0;
                let (mut sum, mut sum_sq) = ([0.0_f64; 3], [0.0_f64; 3]);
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
                        ray,
                        &planes,
                        &material,
                        MAIN_TRACER_DEPTH,
                        EnvironmentSource::hdr(&environment),
                        seed,
                        hero,
                        None,
                    );
                    let rgb =
                        xyz_to_camera_rgb([f64::from(xyz.x), f64::from(xyz.y), f64::from(xyz.z)]);
                    for c in 0..3 {
                        let relative = rgb[c] / reference[c];
                        sum[c] += relative;
                        sum_sq[c] = relative.mul_add(relative, sum_sq[c]);
                    }
                }
                let spp_f = f64::from(spp);
                for c in 0..3 {
                    let m = sum[c] / spp_f;
                    mean[pixel][c] = m;
                    let sample_var = f64::mul_add(m, -m, sum_sq[c] / spp_f).max(0.0) * spp_f
                        / (spp_f - 1.0).max(1.0);
                    variance_of_mean[pixel][c] = sample_var / spp_f;
                }
            }
        }
        out.push(MainView {
            view: view.view,
            width,
            height,
            mean,
            variance_of_mean,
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
    /// The Monte-Carlo standard error of `forward`: the records' relative error of the
    /// clear-stone transmittance (the sum of the weights, which adaptive sampling converges on)
    /// times the prediction. For an absorbing stone the relative error grows with optical depth,
    /// so this is a lower bound: a z-score with it can only overstate a bias, never hide one.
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
    let channels = furnace_agreement_rgb(truth, forward_samples, main_spp);
    let mean = |f: fn(&Agreement) -> f64| channels.iter().map(f).sum::<f64>() / 3.0;
    let error =
        |f: fn(&Agreement) -> f64| channels.iter().map(|a| f(a) * f(a)).sum::<f64>().sqrt() / 3.0;
    Agreement {
        forward: mean(|a| a.forward),
        main: mean(|a| a.main),
        forward_se: error(|a| a.forward_se),
        main_se: error(|a| a.main_se),
    }
}

/// [`furnace_agreement`] per camera channel (red, green, blue): a calibration offset that depends
/// on the colour of the stone (the camera response, the light spectrum, the wavelength grid) shows
/// here while the channel mean may still agree.
#[must_use]
pub fn furnace_agreement_rgb(
    truth: &Truth,
    forward_samples: usize,
    main_spp: u32,
) -> [Agreement; 3] {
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
    let main = render_main(&setup, main_spp, 0xA11C_E000);
    let (mut sum_forward, mut sum_main, mut count) = ([0.0_f64; 3], [0.0_f64; 3], 0_usize);
    let (mut var_forward, mut var_main) = ([0.0_f64; 3], [0.0_f64; 3]);
    for (slot, pred) in predictions.iter().enumerate() {
        let view = &records.views[slot];
        for p in 0..pred.rgb.len() {
            if !pred.valid[p] {
                continue;
            }
            let mc_mean = f64::from(view.mc_mean_clear[p]);
            let relative = if mc_mean > 1e-6 {
                f64::from(view.mc_variance_clear[p]).sqrt() / mc_mean
            } else {
                0.0
            };
            for c in 0..3 {
                sum_forward[c] += f64::from(pred.rgb[p][c]);
                sum_main[c] += main[slot].mean[p][c];
                let forward_error = relative * f64::from(pred.rgb[p][c]);
                var_forward[c] = f64::mul_add(forward_error, forward_error, var_forward[c]);
                var_main[c] += main[slot].variance_of_mean[p][c];
            }
            count += 1;
        }
    }
    assert!(count > 0, "the forward model kept no pixel");
    let n = count as f64;
    [0, 1, 2].map(|c| Agreement {
        forward: sum_forward[c] / n,
        main: sum_main[c] / n,
        forward_se: var_forward[c].sqrt() / n,
        main_se: var_main[c].sqrt() / n,
    })
}
