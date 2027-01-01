//! Camera ray-generation GPU self-test: per-function ULP budget.
//!
//! Dispatches `shaders/camera_ray.wgsl` over a dense, independently-generated grid of
//! `(yaw, pitch, distance, fov_deg, screen_x, screen_y, width, height, jitter_x,
//! jitter_y)` cases -- including adversarial ones -- and compares every output ray's
//! `origin`/`dir` against `optics::raytracer::Camera::new` +
//! `Camera::generate_ray`, called directly (never re-derived) on the CPU.

use crate::{
    optics::raytracer::Camera,
    renderer::{
        buffers::GpuRay,
        gpu::{
            compute,
            self_check_error::{InCheck, SelfCheck},
            ulp::ulp_distance,
        },
    },
};

const SHADER_SRC: &str = include_str!("../shaders/camera_ray.wgsl");

/// Must match `shaders/camera_ray.wgsl`'s `CameraRayCase` field-for-field.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct CameraRayCase {
    /// Camera yaw in radians.
    pub yaw: f32,
    /// Camera pitch in radians.
    pub pitch: f32,
    /// Camera distance from the target.
    pub distance: f32,
    /// Vertical field of view in degrees.
    pub fov_deg: f32,
    /// Screen x.
    pub screen_x: f32,
    /// Screen y.
    pub screen_y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
    /// Jitter x.
    pub jitter_x: f32,
    /// Jitter y.
    pub jitter_y: f32,
    _pad0: f32,
    _pad1: f32,
}

const _: () = assert!(size_of::<CameraRayCase>() == 48);

/// The `(yaw, pitch, distance, fov_deg)` a [`CameraRayCase`] feeds to `Camera::new`, grouped so
/// that [`CameraRayCase::new`] takes two arguments instead of ten.
#[derive(Clone, Copy)]
struct CameraPose {
    yaw: f32,
    pitch: f32,
    distance: f32,
    fov_deg: f32,
}

/// The `(screen_x, screen_y, width, height, jitter_x, jitter_y)` a [`CameraRayCase`] feeds to
/// `Camera::generate_ray`, grouped like [`CameraPose`].
#[derive(Clone, Copy)]
struct ScreenSample {
    screen_x: f32,
    screen_y: f32,
    width: f32,
    height: f32,
    jitter_x: f32,
    jitter_y: f32,
}

impl CameraRayCase {
    #[must_use]
    const fn new(pose: CameraPose, screen: ScreenSample) -> Self {
        Self {
            yaw: pose.yaw,
            pitch: pose.pitch,
            distance: pose.distance,
            fov_deg: pose.fov_deg,
            screen_x: screen.screen_x,
            screen_y: screen.screen_y,
            width: screen.width,
            height: screen.height,
            jitter_x: screen.jitter_x,
            jitter_y: screen.jitter_y,
            _pad0: 0.0,
            _pad1: 0.0,
        }
    }

    /// The exact CPU reference ray for this case -- calls `Camera::new` +
    /// `Camera::generate_ray` directly, never a reimplementation.
    fn cpu_ray(self) -> crate::optics::raytracer::Ray {
        let camera = Camera::new(self.yaw, self.pitch, self.distance, self.fov_deg)
            .expect("a fixed pose is a valid camera");
        camera.generate_ray(
            self.screen_x,
            self.screen_y,
            self.width,
            self.height,
            self.jitter_x,
            self.jitter_y,
        )
    }
}

/// Builds the dense + adversarial case grid.
///
/// Dense: a `9 (yaw) x 9 (pitch) x 3 (distance) x 4 (fov)` pose grid (972 poses), each
/// paired with 5 screen positions (four corners + center of a 64x64 frame) x 3 jitter
/// combinations (`{-0.499, 0.0, 0.499}` on both axes) = 15 ray cases per pose, for
/// 14,580 dense cases.
///
/// Non-square frames (96 x 48, 48 x 96, 128 x 32) are appended too, so the aspect term is tested.
///
/// Adversarial (appended, not sampled from the grid):
/// - `pitch` within `1e-4` of `Camera::new`'s `world_up` branch boundary (`cos_p.abs() <
///   1e-4`) on both sides, at `yaw = 0` and `yaw = PI` -- the branch itself.
/// - `pitch = +-PI/2` exactly (the pole branch, `right` from the yaw tangent) at yaw `0.7`/`-2.0`
///   and the corner pixels.
/// - `jitter_x`/`jitter_y` at the exact extremes the RNG-derived jitter can produce:
///   `-0.5` (`(0 / 10000.0) - 0.5`) and `0.4999` (`(9999 / 10000.0) - 0.5`).
/// - Screen coordinates exactly at the frame edges (`screen_x/y == 0` and `== width -
///   1`) with zero jitter, and exactly at the center pixel with jitter pushing the
///   sample past the pixel's nominal boundary.
/// - A very narrow (`fov_deg = 1.0`) and very wide (`fov_deg = 170.0`) field of view.
#[must_use]
pub fn build_cases() -> Vec<CameraRayCase> {
    let mut cases = dense_cases();
    cases.extend(adversarial_cases());
    cases
}

/// The dense `9 x 9 x 3 x 4` pose grid, each paired with 5 screen positions x 3 jitter
/// combinations. See [`adversarial_cases`] for the other half.
fn dense_cases() -> Vec<CameraRayCase> {
    let mut cases = Vec::new();

    let yaws: Vec<f32> = (0..9)
        .map(|i| (i as f32).mul_add(2.0 * std::f32::consts::PI / 8.0, -std::f32::consts::PI))
        .collect();
    let pitches: Vec<f32> = (0..9)
        .map(|i| (i as f32).mul_add(3.10 / 8.0, -1.55))
        .collect();
    let distances = [1.0f32, 3.0, 8.0];
    let fovs = [15.0f32, 45.0, 90.0, 140.0];
    let (width, height) = (64.0f32, 64.0f32);
    let screen_positions = [
        (0.0f32, 0.0f32),
        (63.0, 0.0),
        (0.0, 63.0),
        (63.0, 63.0),
        (32.0, 32.0),
    ];
    let jitters = [(-0.499f32, -0.499f32), (0.0, 0.0), (0.499, 0.499)];

    for &yaw in &yaws {
        for &pitch in &pitches {
            for &distance in &distances {
                for &fov_deg in &fovs {
                    for &(sx, sy) in &screen_positions {
                        for &(jx, jy) in &jitters {
                            cases.push(CameraRayCase::new(
                                CameraPose {
                                    yaw,
                                    pitch,
                                    distance,
                                    fov_deg,
                                },
                                ScreenSample {
                                    screen_x: sx,
                                    screen_y: sy,
                                    width,
                                    height,
                                    jitter_x: jx,
                                    jitter_y: jy,
                                },
                            ));
                        }
                    }
                }
            }
        }
    }

    cases
}

/// The three adversarial case groups appended to the dense grid (see [`build_cases`] for what
/// each targets).
fn adversarial_cases() -> Vec<CameraRayCase> {
    let mut cases = Vec::new();

    // Adversarial: dead-on the world_up branch boundary.
    for &sign in &[1.0f32, -1.0] {
        for &yaw in &[0.0f32, std::f32::consts::PI] {
            for &eps in &[1e-5f32, -1e-5, 9e-5, -9e-5] {
                let pitch = f32::mul_add(sign, std::f32::consts::FRAC_PI_2, eps);
                cases.push(CameraRayCase::new(
                    CameraPose {
                        yaw,
                        pitch,
                        distance: 4.0,
                        fov_deg: 60.0,
                    },
                    ScreenSample {
                        screen_x: 32.0,
                        screen_y: 32.0,
                        width: 64.0,
                        height: 64.0,
                        jitter_x: 0.0,
                        jitter_y: 0.0,
                    },
                ));
            }
        }
    }

    // Adversarial: pitch exactly at the poles with a yaw that makes `right` depend on the yaw
    // tangent, at corner pixels (the centre pixel hides any `right` divergence).
    for &sign in &[1.0f32, -1.0] {
        for &yaw in &[0.7f32, -2.0] {
            for &(sx, sy) in &[(0.0f32, 0.0f32), (63.0, 63.0)] {
                cases.push(CameraRayCase::new(
                    CameraPose {
                        yaw,
                        pitch: sign * std::f32::consts::FRAC_PI_2,
                        distance: 4.0,
                        fov_deg: 60.0,
                    },
                    ScreenSample {
                        screen_x: sx,
                        screen_y: sy,
                        width: 64.0,
                        height: 64.0,
                        jitter_x: 0.0,
                        jitter_y: 0.0,
                    },
                ));
            }
        }
    }

    // Adversarial: exact RNG-derived jitter extremes, at frame edges.
    for &(sx, sy) in &[(0.0f32, 0.0f32), (63.0, 63.0), (32.0, 32.0)] {
        for &(jx, jy) in &[(-0.5f32, -0.5f32), (0.4999, 0.4999), (-0.5, 0.4999)] {
            cases.push(CameraRayCase::new(
                CameraPose {
                    yaw: 0.6,
                    pitch: 0.4,
                    distance: 5.0,
                    fov_deg: 50.0,
                },
                ScreenSample {
                    screen_x: sx,
                    screen_y: sy,
                    width: 64.0,
                    height: 64.0,
                    jitter_x: jx,
                    jitter_y: jy,
                },
            ));
        }
    }

    push_frame_shape_cases(&mut cases);
    cases
}

/// The frame-shape adversarial cases (non-square frames and extreme fields of view), appended
/// after the pose and jitter groups of [`adversarial_cases`].
fn push_frame_shape_cases(cases: &mut Vec<CameraRayCase>) {
    // Non-square frames: the aspect term of `generate_ray` is `width / height`, which every
    // square case leaves at 1.
    for &(width, height) in &[(96.0f32, 48.0f32), (48.0, 96.0), (128.0, 32.0)] {
        for &fov_deg in &[30.0f32, 90.0] {
            for &(sx, sy) in &[
                (0.0f32, 0.0f32),
                (width - 1.0, 0.0),
                (0.0, height - 1.0),
                (width - 1.0, height - 1.0),
                (width * 0.5, height * 0.5),
            ] {
                for &(jx, jy) in &[(0.0f32, 0.0f32), (0.4999, -0.5)] {
                    cases.push(CameraRayCase::new(
                        CameraPose {
                            yaw: 0.6,
                            pitch: 0.4,
                            distance: 5.0,
                            fov_deg,
                        },
                        ScreenSample {
                            screen_x: sx,
                            screen_y: sy,
                            width,
                            height,
                            jitter_x: jx,
                            jitter_y: jy,
                        },
                    ));
                }
            }
        }
    }

    // Adversarial: extreme fields of view.
    for &fov_deg in &[1.0f32, 170.0] {
        cases.push(CameraRayCase::new(
            CameraPose {
                yaw: 0.3,
                pitch: 0.2,
                distance: 5.0,
                fov_deg,
            },
            ScreenSample {
                screen_x: 32.0,
                screen_y: 32.0,
                width: 64.0,
                height: 64.0,
                jitter_x: 0.0,
                jitter_y: 0.0,
            },
        ));
    }
}

/// One case's worst-component ULP disagreement, kept only when it's the running argmax.
#[derive(Debug, Clone, Copy)]
pub struct CameraRayUlpArgmax {
    /// Index of the case in the generated list.
    pub case_index: usize,
    /// Input case that produced this result.
    pub case: CameraRayCase,
    /// Name of the compared output component.
    pub component: &'static str,
    /// Value produced by the CPU reference.
    pub cpu: f32,
    /// Value produced by the GPU shader.
    pub gpu: f32,
    /// Distance between the CPU and GPU values in units in the last place.
    pub ulp: u32,
}

/// Outcome of the camera ray check.
#[derive(Debug, Clone, Copy)]
pub struct CameraRayCheckResult {
    /// Total number of cases run.
    pub total_cases: usize,
    /// Maximum tolerated ULP distance (at the scale of each vector, see [`scale_tolerance`]).
    pub budget: u32,
    /// Max ULP among comparisons inside their tolerance whose ULP distance is within the budget.
    pub max_ulp: u32,
    /// Max ULP across EVERY comparison, exempted or not -- purely informational.
    pub max_raw_ulp: u32,
    /// Comparison with the largest ULP distance among the failures.
    pub argmax: Option<CameraRayUlpArgmax>,
    /// Number of comparisons outside their tolerance (or non-finite).
    pub over_budget_count: usize,
    /// Number of comparisons inside their tolerance but past the ULP budget (a value near a
    /// zero crossing, where the ULP distance means nothing).
    pub exempted_count: usize,
    /// Worst absolute difference of any `dir` component (scale 1.0).
    pub max_abs_dir: f32,
    /// Worst absolute difference of any `origin` component.
    pub max_abs_origin: f32,
    /// The camera distance (the scale) of the case that produced [`Self::max_abs_origin`].
    pub max_abs_origin_scale: f32,
    /// Worst ratio of an absolute difference to its tolerance; 1.0 is the limit.
    pub max_tolerance_ratio: f32,
}

impl CameraRayCheckResult {
    /// Whether every compared value stayed within its budget.
    #[must_use]
    pub const fn passed(&self) -> bool {
        self.over_budget_count == 0
    }
}

/// ULP budget for every component of the ported `Camera::new`/`Camera::generate_ray`
/// pipeline.
///
/// Covers both `origin` (a single `f32 * f32` multiply chain with no trig re-entry) and
/// `dir`, which chains `cos`/`sin`/`tan`/`normalize`/`cross` through several
/// intermediate roundings.
///
/// Driver float noise (`fma` and transcendental lowering differ from the CPU's libm) is 1-2 ULP
/// per operation, and a chain such as `cos`, `sin`, `tan`, two `normalize`s and two `cross`es
/// accumulates a handful more. 64 ULP absorbs that across the whole `Camera::new` ->
/// `generate_ray` chain on another GPU or driver. It stays far below the 8,552,444 ULP that a
/// deliberately wrong formula produces (see `rng_check::FLOAT_ULP_BUDGET` for the same
/// calibration approach).
pub const CAMERA_RAY_ULP_BUDGET: u32 = 64;

/// The absolute tolerance of one component of a vector whose components are of order `scale`:
/// [`CAMERA_RAY_ULP_BUDGET`] ULP of `scale` (the spacing just below it).
///
/// Derivation: a unit-scale sine or cosine is wrong by a few ULP of one, and the origin is that
/// unit-scale value times the camera distance, so its error is the same few ULP times the
/// distance. The tolerance therefore grows with the scale and is the same number of ULP for
/// every vector. A component near a trig zero-crossing (`sin(PI)` is 8.7e-8, not 0) has an
/// ULP distance of millions, but its absolute error stays under this tolerance; a real algebra
/// bug is thousands of ULP at the vector's own scale. Direction components use scale `1.0`;
/// origin components use the camera distance.
#[must_use]
pub fn scale_tolerance(scale: f32) -> f32 {
    CAMERA_RAY_ULP_BUDGET as f32 * (scale - scale.next_down())
}

/// Whether one CPU and GPU component agree within [`scale_tolerance`] of `scale`. A value that
/// is not finite on either side never agrees.
#[must_use]
pub fn component_agrees(cpu: f32, gpu: f32, scale: f32) -> bool {
    cpu.is_finite() && gpu.is_finite() && (cpu - gpu).abs() <= scale_tolerance(scale)
}

/// Runs the camera ray-generation self-test against a live GPU.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when the dispatch or the readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// On `wgpu` API misuse (see [`crate::renderer::gpu::layout_check::run`]'s doc comment for the
/// same rationale).
pub fn run(ctx: &crate::renderer::gpu::GpuContext) -> SelfCheck<CameraRayCheckResult> {
    let cases = build_cases();
    let total = cases.len();

    let cases_buf = compute::upload(
        &ctx.device,
        "camera_ray cases",
        &cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<GpuRay>(
        &ctx.device,
        "camera_ray output",
        total,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );

    let pipeline = compute::create_compute_pipeline(&ctx.device, "camera_ray", SHADER_SRC, "main");
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "camera_ray bind group",
        &pipeline,
        &[(0, &cases_buf), (1, &out_buf)],
    );

    let workgroups = u32::try_from(total).expect("a few cases").div_ceil(64);
    compute::dispatch_and_wait(
        &ctx.device,
        &ctx.queue,
        &pipeline,
        &bind_group,
        (workgroups, 1, 1),
    )
    .in_check("camera_check::run")?;

    let gpu_rays: Vec<GpuRay> = ctx.checked_readback(&out_buf, total, "camera_check::run")?;

    Ok(compare_rays(&cases, &gpu_rays))
}

/// Compares every GPU ray with the CPU reference of its case; each component is judged by
/// [`component_agrees`] at its own scale (the camera distance for `origin`, `1.0` for `dir`).
fn compare_rays(cases: &[CameraRayCase], gpu_rays: &[GpuRay]) -> CameraRayCheckResult {
    let mut result = CameraRayCheckResult {
        total_cases: cases.len(),
        budget: CAMERA_RAY_ULP_BUDGET,
        max_ulp: 0,
        max_raw_ulp: 0,
        argmax: None,
        over_budget_count: 0,
        exempted_count: 0,
        max_abs_dir: 0.0,
        max_abs_origin: 0.0,
        max_abs_origin_scale: 0.0,
        max_tolerance_ratio: 0.0,
    };
    let mut worst_failing_ulp = 0u32;

    for (idx, (&case, gpu_ray)) in cases.iter().zip(gpu_rays.iter()).enumerate() {
        let cpu_ray = case.cpu_ray();
        let components: [(&'static str, f32, f32, f32); 6] = [
            (
                "origin.x",
                cpu_ray.origin.x,
                gpu_ray.origin[0],
                case.distance,
            ),
            (
                "origin.y",
                cpu_ray.origin.y,
                gpu_ray.origin[1],
                case.distance,
            ),
            (
                "origin.z",
                cpu_ray.origin.z,
                gpu_ray.origin[2],
                case.distance,
            ),
            ("dir.x", cpu_ray.dir.x, gpu_ray.dir[0], 1.0),
            ("dir.y", cpu_ray.dir.y, gpu_ray.dir[1], 1.0),
            ("dir.z", cpu_ray.dir.z, gpu_ray.dir[2], 1.0),
        ];
        for (component, cpu, gpu, scale) in components {
            let ulp = ulp_distance(cpu, gpu);
            result.max_raw_ulp = result.max_raw_ulp.max(ulp);
            let diff = (cpu - gpu).abs();
            if diff.is_finite() {
                if component.starts_with("dir") {
                    result.max_abs_dir = result.max_abs_dir.max(diff);
                } else if diff > result.max_abs_origin {
                    result.max_abs_origin = diff;
                    result.max_abs_origin_scale = scale;
                }
                result.max_tolerance_ratio = result
                    .max_tolerance_ratio
                    .max(diff / scale_tolerance(scale));
            }
            if component_agrees(cpu, gpu, scale) {
                if ulp > CAMERA_RAY_ULP_BUDGET {
                    result.exempted_count += 1;
                } else {
                    result.max_ulp = result.max_ulp.max(ulp);
                }
            } else {
                result.over_budget_count += 1;
                if ulp >= worst_failing_ulp {
                    worst_failing_ulp = ulp;
                    result.max_ulp = result.max_ulp.max(ulp);
                    result.argmax = Some(CameraRayUlpArgmax {
                        case_index: idx,
                        case,
                        component,
                        cpu,
                        gpu,
                        ulp,
                    });
                }
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The camera cases include non-square frames (the aspect term), and the
    /// tolerance is `CAMERA_RAY_ULP_BUDGET` ULP of the vector's own scale: a sine error of
    /// 7e-7 times a distance of 8 passes, 4e-5 fails, a direction component 4e-6 off fails, and
    /// the tolerance at the unit scale is exactly 64 ULP of 0.75.
    #[test]
    fn the_camera_check_has_non_square_cases_and_a_floor_that_leaves_the_budget_in_charge() {
        let cases = build_cases();
        assert!(cases.iter().any(|case| case.width > case.height));
        assert!(cases.iter().any(|case| case.width < case.height));
        // (a) origin at distance 8.
        assert!(component_agrees(0.0, 7e-7, 8.0));
        assert!(!component_agrees(0.0, 4e-5, 8.0));
        // (b) at scale 1 a difference of 4e-6 fails.
        assert!(!component_agrees(0.0, 4e-6, 1.0));
        // (c) 64 ULP exactly at 0.75 for dir.
        let ulp_at_three_quarters = 0.75_f32 - 0.75_f32.next_down();
        assert_eq!(
            scale_tolerance(1.0).to_bits(),
            (f32::from(u16::try_from(CAMERA_RAY_ULP_BUDGET).expect("small"))
                * ulp_at_three_quarters)
                .to_bits()
        );
        // A value that is not finite on either side never agrees.
        assert!(!component_agrees(f32::NAN, 0.0, 1.0));
        assert!(!component_agrees(0.0, f32::INFINITY, 8.0));
    }
}
