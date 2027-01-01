//! Environment-sampling / CMF-integration GPU self-tests: per-function ULP budgets.
//!
//! Five independent checks, one per ported function, all dispatched from
//! `shaders/environment.wgsl`:
//! - [`cmf::run_cmf`][]: `color::cie1931::cie_1931_cmf`; [`cmf::run_d65`][] checks
//!   `d65_relative_spectral_power` bit for bit. Both read the `cie_tables` uniform binding.
//! - [`blackbody::run_blackbody`][]: `optics::raytracer::blackbody_spectrum`.
//! - [`studio_env::run_studio_env`][]: `optics::raytracer::sample_studio_environment`
//!   (across every [`LightingPreset`](crate::optics::raytracer::LightingPreset)).
//! - [`sun_nee::run_sun_nee`][]: the analytic sun's NEE sampler, pdf and radiance factor
//!   (`DaylightSun`), against `optics::raytracer::environment::rig`'s CPU twins.
//! - [`hdr_env::run_hdr_env_radiance`][]: `hdr_env_radiance_at` against
//!   `renderer::env_map::EnvironmentMap::radiance_at`.
//!
//! Every dense sweep also includes adversarial points: the 380/780 nm band edges, every CMF
//! table node and interpolation midpoint (see [`cmf::build_cmf_lambdas`]), grazing incidence
//! (dot products near 0 and near the ring lights' `0.96` spark threshold), and the `temp_k` and
//! exponent clamp boundaries.

use glam::Vec3;

mod blackbody;
mod cmf;
mod hdr_env;
mod studio_env;
mod sun_nee;
mod tray_mirror;
pub use tray_mirror::{TrayMirrorCase, run_tray_mirror_floor};
mod tray_shadow;
#[cfg(any(test, feature = "stone-shadow"))]
pub use tray_shadow::build_tray_shadow_check_map;
pub use tray_shadow::{TrayShadowCase, run_tray_shadow_lookup};

pub use blackbody::{BLACKBODY_ABS_FLOOR, BLACKBODY_ULP_BUDGET, BlackbodyCase, run_blackbody};
pub use cmf::{CMF_ABS_FLOOR, CMF_ULP_BUDGET, build_cmf_lambdas, run_cmf, run_d65};
pub(crate) use hdr_env::build_hdr_test_map;
pub use hdr_env::{
    HDR_ENV_ABS_FLOOR, HDR_ENV_ULP_BUDGET, HdrEnvCase, build_hdr_env_cases, run_hdr_env_radiance,
    run_hdr_env_zero_width,
};
pub use studio_env::{
    STUDIO_ENV_ABS_FLOOR, STUDIO_ENV_ULP_BUDGET, StudioEnvCase, build_studio_env_cases,
    run_studio_env,
};
pub use sun_nee::{
    SUN_NEE_ABS_FLOOR, SUN_NEE_ULP_BUDGET, SunNeeCase, build_sun_nee_cases, run_sun_nee,
};

/// `shaders/environment.wgsl` with the CIE tables `build.rs` writes in front of it.
const SHADER_SRC: &str = include_str!(concat!(env!("OUT_DIR"), "/environment.generated.wgsl"));

/// A generic "worst single scalar" ULP result, shared by every check in this module.
///
/// Comparisons use the hybrid ULP-OR-absolute-floor rule in
/// [`crate::renderer::gpu::ulp::within_tolerance`]: a comparison whose absolute
/// difference is under `abs_floor` (see each check's own `*_ABS_FLOOR` constant) is
/// exempted from the ULP budget entirely -- ULP is a poor metric exactly where a value
/// crosses zero or is photometrically negligible. `max_ulp`/`argmax` track the worst
/// GENUINE disagreement (i.e. excluding exempted comparisons); `max_raw_ulp` is purely
/// informational and tracks the single largest ULP distance observed across EVERY
/// comparison, exempted or not, so an exempted near-zero case is still visible in a
/// report rather than silently vanishing.
#[derive(Debug, Clone)]
pub struct UlpCheckResult<Case: Clone> {
    /// Short name of the check.
    pub label: &'static str,
    /// Total number of compared values.
    pub total_comparisons: usize,
    /// Maximum tolerated ULP distance.
    pub budget: u32,
    /// Absolute magnitude below which differences are exempt from the ULP budget.
    pub abs_floor: f32,
    /// Largest ULP distance among non-exempt comparisons.
    pub max_ulp: u32,
    /// Largest ULP distance including exempt comparisons.
    pub max_raw_ulp: u32,
    /// Number of comparisons that exceeded the budget.
    pub over_budget_count: usize,
    /// Number of comparisons exempted by the absolute floor.
    pub exempted_count: usize,
    /// Comparison with the largest ULP distance.
    pub argmax: Option<UlpArgmax<Case>>,
}

/// The comparison with the largest error in the ulp check.
#[derive(Debug, Clone)]
pub struct UlpArgmax<Case: Clone> {
    /// Input case that produced this result.
    pub case: Case,
    /// Name of the compared output component.
    pub component: &'static str,
    /// Value produced by the CPU reference.
    pub cpu: f32,
    /// Value produced by the GPU shader.
    pub gpu: f32,
    /// Distance between the CPU and GPU values in units in the last place.
    pub ulp: u32,
}

impl<Case: Clone> UlpCheckResult<Case> {
    /// Whether every compared value stayed within its budget.
    #[must_use]
    pub const fn passed(&self) -> bool {
        self.over_budget_count == 0
    }
}

/// Accumulates one [`UlpCheckResult`] over many [`Self::record`] calls -- shared by
/// every check submodule below.
struct UlpAccumulator<Case: Clone> {
    label: &'static str,
    budget: u32,
    abs_floor: f32,
    total: usize,
    max_ulp: u32,
    max_raw_ulp: u32,
    over_budget: usize,
    exempted: usize,
    argmax: Option<UlpArgmax<Case>>,
}

impl<Case: Clone> UlpAccumulator<Case> {
    const fn new(label: &'static str, budget: u32, abs_floor: f32) -> Self {
        Self {
            label,
            budget,
            abs_floor,
            total: 0,
            max_ulp: 0,
            max_raw_ulp: 0,
            over_budget: 0,
            exempted: 0,
            argmax: None,
        }
    }

    fn record(&mut self, case: &Case, component: &'static str, cpu: f32, gpu: f32) {
        self.total += 1;
        let ulp = crate::renderer::gpu::ulp::ulp_distance(cpu, gpu);
        if ulp > self.max_raw_ulp {
            self.max_raw_ulp = ulp;
        }
        let within =
            crate::renderer::gpu::ulp::within_tolerance(cpu, gpu, self.budget, self.abs_floor);
        if within && ulp > self.budget {
            // Would have failed on ULP alone but was rescued by the absolute floor.
            self.exempted += 1;
            return;
        }
        // Every non-exempt comparison feeds `max_ulp` (its documented meaning); on a FAIL
        // the argmax is still the worst over-budget comparison.
        if !within {
            self.over_budget += 1;
        }
        if ulp > self.max_ulp {
            self.max_ulp = ulp;
            self.argmax = Some(UlpArgmax {
                case: case.clone(),
                component,
                cpu,
                gpu,
                ulp,
            });
        }
    }

    /// [`Self::record`] for a degenerate input (a zero or NaN direction): the is-finite flag of
    /// each side is compared exactly (0 against 0 on agreement, else 0 against 1), because the
    /// ULP distance of a NaN is the maximum; the values themselves are compared in ULPs only
    /// where both sides are finite.
    fn record_degenerate(&mut self, case: &Case, component: &'static str, cpu: f32, gpu: f32) {
        let mismatch = if cpu.is_finite() == gpu.is_finite() {
            0.0
        } else {
            1.0
        };
        self.record(case, "finite flag", 0.0, mismatch);
        if cpu.is_finite() && gpu.is_finite() {
            self.record(case, component, cpu, gpu);
        }
    }

    fn finish(self) -> UlpCheckResult<Case> {
        UlpCheckResult {
            label: self.label,
            total_comparisons: self.total,
            budget: self.budget,
            abs_floor: self.abs_floor,
            max_ulp: self.max_ulp,
            max_raw_ulp: self.max_raw_ulp,
            over_budget_count: self.over_budget,
            exempted_count: self.exempted,
            argmax: self.argmax,
        }
    }
}

/// True for a direction the lookups must survive but never normalise: zero or non-finite.
fn is_degenerate_direction(dir: Vec3) -> bool {
    dir == Vec3::ZERO || !dir.is_finite()
}

/// The part of the tray-shadow WGSL that precedes `fn ts_environment(`.
///
/// The tray checks append their own `ts_environment` after it, so the production text must hold
/// the anchor exactly once.
///
/// # Panics
///
/// Panics when the anchor `fn ts_environment(` moved or doubled in the production text.
fn tray_lookup_prefix() -> &'static str {
    use crate::renderer::gpu::frame::tray_shadow_source::TRAY_SHADOW_WGSL;
    assert_eq!(
        TRAY_SHADOW_WGSL.matches("fn ts_environment(").count(),
        1,
        "anchor `fn ts_environment(` moved or doubled"
    );
    TRAY_SHADOW_WGSL
        .split_once("fn ts_environment(")
        .expect("the anchor was counted above")
        .0
}

/// Fibonacci-sphere direction sampling shared by [`studio_env::build_studio_env_cases`]
/// and [`hdr_env::build_hdr_env_cases`]: an even, deterministic spread of `n` unit
/// directions.
fn fibonacci_sphere(n: usize) -> Vec<Vec3> {
    let golden_angle = std::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
    (0..n)
        .map(|i| {
            let y = 1.0 - 2.0 * (i as f32) / ((n - 1).max(1) as f32);
            let radius = y.mul_add(-y, 1.0).max(0.0).sqrt();
            let theta = golden_angle * i as f32;
            Vec3::new(theta.cos() * radius, y, theta.sin() * radius)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::SHADER_SRC;

    /// The checked environment shader holds only functions a production kernel also has.
    /// The white-balance quadrature kernel (`white_balance_main`) had no production counterpart
    /// (production receives `params.white_balance` from the host) and is gone, with its check;
    /// the module lists the five checks that remain.
    #[test]
    fn the_environment_checks_have_no_kernel_without_a_production_counterpart() {
        assert!(!SHADER_SRC.contains("white_balance_main"));
        assert!(!SHADER_SRC.contains("fn white_balance"));
        let entry_points = SHADER_SRC.matches("@compute").count();
        assert_eq!(entry_points, 5, "one entry point per environment check");
    }

    /// The header of `environment.wgsl` names the kernels the unit holds and no other. It
    /// names each of the five entry points (read from the source, `environment_b.wgsl` being the
    /// rest of the unit), names no `_main` kernel the unit lacks, and says nothing of the
    /// white-balance kernel and its CPU function that the shader does not have. The earlier test
    /// read the code only, so a stale header passed.
    #[test]
    fn the_environment_shader_header_names_only_the_kernels_it_holds() {
        let file = include_str!("../../shaders/environment.wgsl");
        let source = format!(
            "{file}{}{}",
            include_str!("../../shaders/environment_sun.wgsl"),
            include_str!("../../shaders/environment_b.wgsl")
        );
        let header_lines: Vec<&str> = file
            .lines()
            .take_while(|line| line.starts_with("//"))
            .collect();
        assert!(
            header_lines.len() >= 3,
            "the header has {} lines",
            header_lines.len()
        );
        let header = header_lines.join("\n");

        let entry_points: Vec<&str> = source
            .split("@compute")
            .skip(1)
            .map(|after| {
                let name = after
                    .split_once("fn ")
                    .and_then(|(_, rest)| rest.split_once('('))
                    .map(|(name, _)| name.trim());
                name.expect("an entry point is followed by its fn")
            })
            .collect();
        assert_eq!(entry_points.len(), 5, "{entry_points:?}");
        for name in &entry_points {
            assert!(
                header.contains(&format!("`{name}`")),
                "the header does not name the entry point `{name}`"
            );
        }
        for (at, quoted) in header.split('`').enumerate() {
            if at % 2 == 1 && quoted.ends_with("_main") {
                assert!(
                    entry_points.contains(&quoted),
                    "the header names the kernel `{quoted}`, which the unit lacks"
                );
            }
        }

        assert!(!header.contains("white-balance kernels"));
        assert!(!header.contains("compute_illuminant_white_balance"));
        let code: String = source
            .lines()
            .map(|line| line.split("//").next().unwrap_or_default())
            .collect::<Vec<_>>()
            .join("\n");
        if !code.contains("white_balance") {
            let lower = header.to_lowercase();
            assert!(
                !lower.contains("white balance") && !lower.contains("white-balance"),
                "the header names a white balance the code does not use"
            );
        }
    }

    /// The module doc counts the checks it lists ("Five independent checks" above five
    /// bullets) and does not name a preset count, which went stale.
    #[test]
    fn the_module_doc_counts_the_checks_it_lists() {
        let source = include_str!("mod.rs");
        let header: Vec<&str> = source
            .lines()
            .take_while(|line| line.starts_with("//!"))
            .collect();
        let bullets = header
            .iter()
            .filter(|line| line.starts_with("//! - ["))
            .count();
        let text = header.join("\n");
        assert_eq!(bullets, 5, "the doc lists five checks");
        assert!(text.contains("Five independent checks"), "{text}");
        assert!(!text.contains("all four"), "{text}");
    }
}
