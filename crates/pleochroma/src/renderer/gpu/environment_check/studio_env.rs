//! `sample_studio_environment` ULP-budget self-test: [`build_studio_env_cases`]'s dense
//! direction/pose sweep plus adversarial points, dispatched by [`run_studio_env`].

use glam::Vec3;

use crate::{
    optics::raytracer::{
        DEFAULT_HEAD_SHADOW_COSINES, DEFAULT_HEAD_SHADOW_DEG, LightingModel, LightingPreset,
        ShadowTray, TentParams, head_shadow_cosines,
        sample_studio_environment_with_rig_shadow_tray,
    },
    renderer::gpu::{
        cie_tables::CIE_TABLES_BINDING,
        compute,
        self_check_error::{InCheck, SelfCheck},
    },
};

use super::{
    SHADER_SRC, UlpAccumulator, UlpCheckResult, fibonacci_sphere, is_degenerate_direction,
};

mod sky_axis;

/// One input case for the studio env check.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct StudioEnvCase {
    dir: [f32; 3],
    lambda_nm: f32,
    temp_k: f32,
    spot_mult: f32,
    exposure: f32,
    light_yaw: f32,
    light_pitch: f32,
    model: f32,
    /// The backdrop tray radiance at exposure 1 (`EnvironmentSource::Studio::backdrop`); `0.0`
    /// is As Lit, the preset's own ground. The twin of the CPU `_tray` entry points' `tray`
    /// argument.
    tray: f32,
    /// Nonzero for a case built from a preset where [`LightingPreset::uses_d65`] is true, as in
    /// the `preset.uses_d65()` branch of `sample_studio_environment_with_rig`. See
    /// [`build_studio_env_cases`].
    use_d65: f32,
    /// Unit direction towards the eye for the lit models' head shadow (`[0.0; 3]`
    /// disables it) -- mirrors `sample_studio_environment_observed`'s `observer`.
    observer: [f32; 3],
    _pad2: f32,
    /// Head-shadow cone `[outer, inner]` cosines, evaluated on the CPU by
    /// [`head_shadow_cosines`] of `head_shadow_deg` -- the GPU twin reads only these two.
    head_shadow_outer_cos: f32,
    head_shadow_inner_cos: f32,
    /// The degrees the cosines came from; the shader never reads it, the CPU reference
    /// recomputes the pair from it.
    head_shadow_deg: f32,
    _pad3: f32,
    /// The light tent's per-preset knobs `[walls, cards, spark, ground]`
    /// ([`TentParams::to_array`]); read by the GPU twin for model 2 only, and decoded by
    /// [`preset_for_case`] to tell the tent variants apart.
    tent: [f32; 4],
    /// [`TentParams::flat`] (the fifth tent value); same role as `tent`.
    tent_flat: f32,
    /// The unit zenith of the two viewer lightings (`EnvironmentSource::sky_axis`), at
    /// offsets 100, 104 and 108.
    sky_axis: [f32; 3],
}

impl StudioEnvCase {
    /// This case with a head shadow `deg` degrees wide (`0.0`: off).
    fn with_head_shadow(mut self, deg: f32) -> Self {
        let [outer, inner] = head_shadow_cosines(deg);
        self.head_shadow_outer_cos = outer;
        self.head_shadow_inner_cos = inner;
        self.head_shadow_deg = deg;
        self
    }
}

const _: () = assert!(core::mem::offset_of!(StudioEnvCase, sky_axis) == 100);
const _: () = assert!(size_of::<StudioEnvCase>() == 112);

/// The sky axis of a case that is measured from the table.
const TABLE_UP: [f32; 3] = [0.0, 1.0, 0.0];

/// The light tent's own parameters, for every case that is not a tent variant.
const DEFAULT_TENT: [f32; 4] = TentParams::DEFAULT.to_array();

/// The default head-shadow cone (outer and inner cosines, and degrees) for every case below.
const DEFAULT_SHADOW: (f32, f32, f32) = (
    DEFAULT_HEAD_SHADOW_COSINES[0],
    DEFAULT_HEAD_SHADOW_COSINES[1],
    DEFAULT_HEAD_SHADOW_DEG,
);

/// ULP budget for `sample_studio_environment`.
///
/// The largest of the environment budgets: it chains `sin`/`cos` (for `StudioRig`'s key, fill
/// and ring directions), `blackbody_spectrum`, `normalize`/`dot`/`cross`, and `powi_u(_, 28)`,
/// `powi_u(_, 18)` and `powi_u(_, 6)`.
///
/// The 28th power multiplies relative error by about 28. A few-ULP disagreement in `key_dot`
/// near `1.0`, which is driver rounding of `sin`/`cos`/`normalize`/`dot`, therefore reaches
/// about 1000 ULP in the radiance (measured up to 1086 ULP). The budget sits well above that.
pub const STUDIO_ENV_ULP_BUDGET: u32 = 8192;

/// Absolute-difference floor for `sample_studio_environment` comparisons.
///
/// Covers the ring-light spark threshold's `> 0.96` branch edge, where radiance is close to the
/// ambient backdrop floor (`~0.005`-`0.03`) on one side and jumps on the other. A real algebra
/// bug (a wrong lobe constant, a dropped `spot_mult` or `exposure` factor, a wrong power)
/// moves radiance by far more than this floor.
pub const STUDIO_ENV_ABS_FLOOR: f32 = 1e-4;

/// Builds the studio env cases for the check.
#[must_use]
pub fn build_studio_env_cases() -> Vec<StudioEnvCase> {
    let mut cases = Vec::new();
    let directions = fibonacci_sphere(256);
    let poses = [(0.3f32, 0.6f32), (0.85, 0.95), (-0.5, 1.2)];
    let exposures = [0.5f32, 1.0, 2.0];
    let lambdas = [400.0f32, 500.0, 560.0, 650.0, 700.0];

    // The studio rig ignores the observer, so only the lit models get the second,
    // shadow-casting one (and the in-cone directions below).
    let lit_observer = Vec3::new(0.2, 0.9, -0.3).normalize();
    let no_observer = [Vec3::ZERO];
    let lit_observers = [Vec3::ZERO, lit_observer];

    // The UV lamps are CPU-only (`scene_routes_to_gpu`): the shader has no Gaussian lamp
    // spectrum, so there is nothing on the GPU to compare against.
    for preset in LightingPreset::ALL
        .into_iter()
        .filter(|preset| !preset.is_uv_lamp())
    {
        let params = preset.params();
        let use_d65 = f32::from(preset.uses_d65());
        let model = preset.model().gpu_id() as f32;
        let observers: &[Vec3] = if preset.model() == LightingModel::Studio {
            &no_observer
        } else {
            &lit_observers
        };
        for &observer in observers {
            for &(light_yaw, light_pitch) in &poses {
                for &exposure in &exposures {
                    for &dir in &directions {
                        for &lambda_nm in &lambdas {
                            cases.push(StudioEnvCase {
                                dir: dir.to_array(),
                                lambda_nm,
                                temp_k: params.temp_k,
                                spot_mult: params.spot_mult,
                                exposure,
                                light_yaw,
                                light_pitch,
                                model,
                                tray: 0.0,
                                use_d65,
                                observer: observer.to_array(),
                                _pad2: 0.0,
                                head_shadow_outer_cos: DEFAULT_SHADOW.0,
                                head_shadow_inner_cos: DEFAULT_SHADOW.1,
                                head_shadow_deg: DEFAULT_SHADOW.2,
                                _pad3: 0.0,
                                tent: params.tent.to_array(),
                                tent_flat: params.tent.flat,
                                sky_axis: TABLE_UP,
                            });
                        }
                    }
                }
            }
        }
        if preset.model() != LightingModel::Studio {
            push_head_shadow_cases(&mut cases, preset, lit_observer);
        }
        if preset == LightingPreset::Aset {
            push_aset_cases(&mut cases);
        }
        if preset == LightingPreset::DaylightSun {
            push_sun_cases(&mut cases);
        }
    }

    // The three poses plus two whose pitch drives the fill softbox's pitch past both ends of its
    // `clamp(0.15, 1.2)` (the poses above give a fill pitch of 0.39, 0.62 and 0.78).
    let adversarial_poses = [poses[0], poses[1], poses[2], (0.3, 0.1), (0.3, 2.0)];
    push_adversarial_rig_cases(&mut cases, &adversarial_poses);
    push_tray_cases(&mut cases);
    push_degenerate_direction_cases(&mut cases);
    // After the degenerate cases, which take the last case before them as a template.
    sky_axis::push_sky_axis_cases(&mut cases);

    cases
}

/// Zero and NaN directions on two existing cases (the first and the last) as templates.
///
/// `run_studio_env` compares their is-finite flags instead of ULPs. What the GPU does with them
/// was not known when these were added: the first run decides.
fn push_degenerate_direction_cases(cases: &mut Vec<StudioEnvCase>) {
    let templates = [cases.first().copied(), cases.last().copied()];
    for template in templates.into_iter().flatten() {
        for dir in [Vec3::ZERO, Vec3::new(f32::NAN, 0.0, 1.0)] {
            cases.push(StudioEnvCase {
                dir: dir.to_array(),
                ..template
            });
        }
    }
}

/// Lit-tray cases (`tray > 0`, the backdrop tray radiance at exposure 1): every non-UV
/// preset at directions below the horizon, inside the `|d.y| < 0.05` blend band (both
/// edges and the middle) and above it, for three tray radiances (a dim, a white-paper
/// and a ring-light-bright one), two poses and two exposures, with and without an observer;
/// the ASET tray additionally exercises the D65 table at both ends of its range. Then
/// [`push_tray_observer_dip_cases`] puts the head-shadow cone across the horizon.
///
/// The case directions feed the GPU harness; the operation order mirrors the WGSL twin.
fn push_tray_cases(cases: &mut Vec<StudioEnvCase>) {
    // `d.y` values: well below, just below, the band edges and middle, just above, well above.
    let ys = [
        -0.97f32, -0.7, -0.35, -0.12, -0.06, -0.049, -0.03, 0.0, 0.02, 0.049, 0.06, 0.4, 0.9,
    ];
    let azimuths = [0.7f32, 3.9];
    let trays = [0.05f32, 0.81, 3.2];
    let poses = [(0.3f32, 0.6f32), (0.85, 0.95)];
    let exposures = [0.5f32, 1.5];
    let lambdas = [400.0f32, 450.0, 560.0, 650.0, 700.0];
    let lit_observer = Vec3::new(0.2, 0.9, -0.3).normalize();
    let no_observer = [Vec3::ZERO];
    let lit_observers = [Vec3::ZERO, lit_observer];

    for preset in LightingPreset::ALL
        .into_iter()
        .filter(|preset| !preset.is_uv_lamp())
    {
        let params = preset.params();
        let observers: &[Vec3] = if preset.model() == LightingModel::Studio {
            &no_observer
        } else {
            &lit_observers
        };
        for &observer in observers {
            for &(light_yaw, light_pitch) in &poses {
                for &exposure in &exposures {
                    for &tray in &trays {
                        for &y in &ys {
                            let y_squared = y * y;
                            let r = (1.0 - y_squared).max(0.0).sqrt();
                            for &azimuth in &azimuths {
                                let (sin_a, cos_a) = azimuth.sin_cos();
                                for &lambda_nm in &lambdas {
                                    cases.push(StudioEnvCase {
                                        dir: [r * cos_a, y, r * sin_a],
                                        lambda_nm,
                                        temp_k: params.temp_k,
                                        spot_mult: params.spot_mult,
                                        exposure,
                                        light_yaw,
                                        light_pitch,
                                        model: preset.model().gpu_id() as f32,
                                        tray,
                                        use_d65: f32::from(preset.uses_d65()),
                                        observer: observer.to_array(),
                                        _pad2: 0.0,
                                        head_shadow_outer_cos: DEFAULT_SHADOW.0,
                                        head_shadow_inner_cos: DEFAULT_SHADOW.1,
                                        head_shadow_deg: DEFAULT_SHADOW.2,
                                        _pad3: 0.0,
                                        tent: params.tent.to_array(),
                                        tent_flat: params.tent.flat,
                                        sky_axis: TABLE_UP,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
        if preset.model() != LightingModel::Studio {
            push_tray_observer_dip_cases(cases, preset);
        }
    }
}

/// Head-shadow cone across the horizon, with a tray: the eye sits 8 degrees above the horizon,
/// so the 16 degree cone dips below it, and the directions step down the vertical plane
/// through the eye from inside the cone (above the horizon) to well below the horizon. The
/// lit models multiply the tray by the same `observer_visibility` as the sky; the default
/// and a 25 degree shadow are both covered.
fn push_tray_observer_dip_cases(cases: &mut Vec<StudioEnvCase>, preset: LightingPreset) {
    let params = preset.params();
    let (sin_e, cos_e) = 8.0f32.to_radians().sin_cos();
    let observer = Vec3::new(0.0, sin_e, cos_e);
    for shadow_deg in [DEFAULT_HEAD_SHADOW_DEG, 25.0] {
        for elevation in [8.0f32, 2.0, -2.0, -4.0, -8.0, -12.0, -20.0, -50.0] {
            let (sin_d, cos_d) = elevation.to_radians().sin_cos();
            for lambda_nm in [450.0f32, 560.0, 650.0] {
                cases.push(
                    StudioEnvCase {
                        dir: [0.0, sin_d, cos_d],
                        lambda_nm,
                        temp_k: params.temp_k,
                        spot_mult: params.spot_mult,
                        exposure: 1.0,
                        light_yaw: 0.3,
                        light_pitch: 0.6,
                        model: preset.model().gpu_id() as f32,
                        tray: 0.81,
                        use_d65: f32::from(preset.uses_d65()),
                        observer: observer.to_array(),
                        _pad2: 0.0,
                        head_shadow_outer_cos: DEFAULT_SHADOW.0,
                        head_shadow_inner_cos: DEFAULT_SHADOW.1,
                        head_shadow_deg: DEFAULT_SHADOW.2,
                        _pad3: 0.0,
                        tent: params.tent.to_array(),
                        tent_flat: params.tent.flat,
                        sky_axis: TABLE_UP,
                    }
                    .with_head_shadow(shadow_deg),
                );
            }
        }
    }
}

/// Adversarial rig cases for each pose: exactly on the key light's own axis, and exactly at
/// the ring lights' spark threshold on both sides.
fn push_adversarial_rig_cases(cases: &mut Vec<StudioEnvCase>, poses: &[(f32, f32)]) {
    // Adversarial: exactly on the key light's own axis (peak alignment, `key_dot ==
    // 1.0`), and exactly at the ring lights' `0.96` spark threshold on both sides.
    for &(light_yaw, light_pitch) in poses {
        let rig = crate::optics::studio_rig::StudioRig::new(light_yaw, light_pitch);
        // Daylight's temperature, with `use_d65 = 1.0`.
        for dir in [rig.key_dir, rig.fill_dir].into_iter().chain(rig.ring_dirs) {
            cases.push(StudioEnvCase {
                dir: dir.to_array(),
                lambda_nm: 560.0,
                temp_k: LightingPreset::Daylight.params().temp_k,
                spot_mult: 1.0,
                exposure: 1.0,
                light_yaw,
                light_pitch,
                model: 0.0,
                tray: 0.0,
                use_d65: 1.0,
                observer: [0.0; 3],
                _pad2: 0.0,
                head_shadow_outer_cos: DEFAULT_SHADOW.0,
                head_shadow_inner_cos: DEFAULT_SHADOW.1,
                head_shadow_deg: DEFAULT_SHADOW.2,
                _pad3: 0.0,
                tent: DEFAULT_TENT,
                tent_flat: TentParams::DEFAULT.flat,
                sky_axis: TABLE_UP,
            });
        }
        // Just outside / just inside the ring spark threshold (`dot(dir, ring0) > 0.96`): the
        // direction is `ring0` turned towards a perpendicular, so its dot with `ring0` is
        // exactly the cosine `c` on either side of 0.96. `LightingPreset::RingLights` (not
        // Daylight), so `use_d65 = 0.0` here. The spark tends to 0 at the threshold, so the
        // absolute floor should hold; if it trips, re-measure.
        let ring0 = rig.ring_dirs[0];
        let side = ring0.any_orthonormal_vector();
        for &c in &[0.9599f32, 0.9601] {
            let perturbed = (ring0 * c + side * c.mul_add(-c, 1.0).sqrt()).normalize();
            cases.push(StudioEnvCase {
                dir: perturbed.to_array(),
                lambda_nm: 560.0,
                temp_k: LightingPreset::RingLights.params().temp_k,
                spot_mult: LightingPreset::RingLights.params().spot_mult,
                exposure: 1.0,
                light_yaw,
                light_pitch,
                model: 0.0,
                tray: 0.0,
                use_d65: 0.0,
                observer: [0.0; 3],
                _pad2: 0.0,
                head_shadow_outer_cos: DEFAULT_SHADOW.0,
                head_shadow_inner_cos: DEFAULT_SHADOW.1,
                head_shadow_deg: DEFAULT_SHADOW.2,
                _pad3: 0.0,
                tent: DEFAULT_TENT,
                tent_flat: TentParams::DEFAULT.flat,
                sky_axis: TABLE_UP,
            });
        }
    }
}

/// Adversarial ASET cases for the wavelength dimension: at each zone band's centre and at
/// its half-power points (+-10 nm), plus one wavelength far outside every band, for
/// directions inside each elevation zone and on both sides of the 45 / 75 degree edges.
/// (The ASET model reads the wavelength itself, so the general `lambdas` grid, which misses
/// the band centres, would not pin the band shape.)
fn push_aset_cases(cases: &mut Vec<StudioEnvCase>) {
    let params = LightingPreset::Aset.params();
    let use_d65 = f32::from(LightingPreset::Aset.uses_d65());
    let model = LightingPreset::Aset.model().gpu_id() as f32;
    let elevations = [
        -10.0f32, 0.0, 10.0, 30.0, 43.0, 45.0, 47.0, 60.0, 73.0, 75.0, 77.0, 85.0, 90.0,
    ];
    let lambdas = [
        450.0f32, 460.0, 470.0, 530.0, 540.0, 550.0, 600.0, 610.0, 620.0, 700.0,
    ];
    for elevation in elevations {
        let (sin_e, cos_e) = elevation.to_radians().sin_cos();
        for lambda_nm in lambdas {
            cases.push(StudioEnvCase {
                dir: [cos_e, sin_e, 0.0],
                lambda_nm,
                temp_k: params.temp_k,
                spot_mult: params.spot_mult,
                exposure: 1.0,
                light_yaw: 0.3,
                light_pitch: 0.6,
                model,
                tray: 0.0,
                use_d65,
                observer: [0.0; 3],
                _pad2: 0.0,
                head_shadow_outer_cos: DEFAULT_SHADOW.0,
                head_shadow_inner_cos: DEFAULT_SHADOW.1,
                head_shadow_deg: DEFAULT_SHADOW.2,
                _pad3: 0.0,
                tent: DEFAULT_TENT,
                tent_flat: TentParams::DEFAULT.flat,
                sky_axis: TABLE_UP,
            });
        }
    }
}

/// Adversarial `DaylightSun` cases around the 0.27 degree disc: on the key axis, well inside
/// the disc (0.1 and 0.2 degrees off it), and well outside (0.35, 0.6 and 3 degrees; the
/// disc edge itself is avoided because the `dot >= cos` test may legitimately flip between
/// CPU and GPU rounding there), for the three poses and the unobserved and head-shadowed
/// observers (the sun must ignore the head shadow on both sides). Cloned from the last
/// dense-sweep case of the preset, which already carries every per-preset field, so only
/// the direction, pose and observer are overridden.
fn push_sun_cases(cases: &mut Vec<StudioEnvCase>) {
    let Some(template) = cases.last().copied() else {
        return;
    };
    let poses = [(0.3f32, 0.6f32), (0.85, 0.95), (-0.5, 1.2)];
    let observer_eye = Vec3::new(0.2, 0.9, -0.3).normalize();
    for (light_yaw, light_pitch) in poses {
        let rig = crate::optics::studio_rig::StudioRig::new(light_yaw, light_pitch);
        let perp = rig.key_dir.any_orthonormal_vector();
        for degrees in [0.0f32, 0.1, 0.2, 0.35, 0.6, 3.0] {
            let (sin_a, cos_a) = degrees.to_radians().sin_cos();
            let dir = (rig.key_dir * cos_a + perp * sin_a).normalize();
            for observer in [Vec3::ZERO, observer_eye, rig.key_dir] {
                for lambda_nm in [450.0f32, 560.0, 650.0] {
                    cases.push(StudioEnvCase {
                        dir: dir.to_array(),
                        lambda_nm,
                        exposure: 1.3,
                        light_yaw,
                        light_pitch,
                        observer: observer.to_array(),
                        ..template
                    });
                }
            }
        }
    }
}

/// Adversarial head-shadow cases for one lit preset: at 0, 12, 16, 20, 24 and 28 degrees off
/// the eye, where the 12-20 degree points cross the 14..18 degree fade. Run for the default
/// 16 degree shadow, and for a shadow that is off (`0`) and one 25 degrees wide.
fn push_head_shadow_cases(cases: &mut Vec<StudioEnvCase>, preset: LightingPreset, observer: Vec3) {
    let params = preset.params();
    let perp = observer.cross(Vec3::X).normalize();
    for shadow_deg in [DEFAULT_HEAD_SHADOW_DEG, 0.0, 25.0] {
        for degrees in [0.0f32, 12.0, 16.0, 20.0, 24.0, 28.0] {
            let (sin_a, cos_a) = degrees.to_radians().sin_cos();
            let dir = observer.mul_add(Vec3::splat(cos_a), perp * sin_a);
            cases.push(
                StudioEnvCase {
                    dir: dir.to_array(),
                    lambda_nm: 560.0,
                    temp_k: params.temp_k,
                    spot_mult: params.spot_mult,
                    exposure: 1.0,
                    light_yaw: 0.3,
                    light_pitch: 0.6,
                    model: preset.model().gpu_id() as f32,
                    tray: 0.0,
                    use_d65: f32::from(preset.uses_d65()),
                    observer: observer.to_array(),
                    _pad2: 0.0,
                    head_shadow_outer_cos: DEFAULT_SHADOW.0,
                    head_shadow_inner_cos: DEFAULT_SHADOW.1,
                    head_shadow_deg: DEFAULT_SHADOW.2,
                    _pad3: 0.0,
                    tent: params.tent.to_array(),
                    tent_flat: params.tent.flat,
                    sky_axis: TABLE_UP,
                }
                .with_head_shadow(shadow_deg),
            );
        }
    }
}

/// Runs the `sample_studio_environment` ULP-budget self-test against a live GPU.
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
pub fn run_studio_env(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<StudioEnvCase>> {
    let cases = build_studio_env_cases();
    let total = cases.len();

    let in_buf = compute::upload(
        &ctx.device,
        "studio_env cases",
        &cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "studio_env out",
        total,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "studio_env_main",
        SHADER_SRC,
        "studio_env_main",
    );
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "studio_env bind group",
        &pipeline,
        &[
            (4, &in_buf),
            (5, &out_buf),
            (CIE_TABLES_BINDING, &ctx.cie_tables),
        ],
    );
    let workgroups = u32::try_from(total)
        .expect("a check case count fits u32")
        .div_ceil(64);
    compute::dispatch_and_wait(
        &ctx.device,
        &ctx.queue,
        &pipeline,
        &bind_group,
        (workgroups, 1, 1),
    )
    .in_check("environment_check::studio_env")?;
    let gpu_out: Vec<f32> =
        ctx.checked_readback(&out_buf, total, "environment_check::studio_env")?;

    let mut acc = UlpAccumulator::new(
        "sample_studio_environment",
        STUDIO_ENV_ULP_BUDGET,
        STUDIO_ENV_ABS_FLOOR,
    );
    for (idx, case) in cases.iter().enumerate() {
        let cpu = cpu_radiance(case);
        if is_degenerate_direction(Vec3::from_array(case.dir)) {
            acc.record_degenerate(case, "radiance", cpu, gpu_out[idx]);
        } else {
            acc.record(case, "radiance", cpu, gpu_out[idx]);
        }
    }
    Ok(acc.finish())
}

/// The CPU reference of one case.
fn cpu_radiance(case: &StudioEnvCase) -> f32 {
    let rig = crate::optics::studio_rig::StudioRig::new(case.light_yaw, case.light_pitch);
    sample_studio_environment_with_rig_shadow_tray(
        Vec3::from_array(case.dir),
        case.lambda_nm,
        preset_for_case(case),
        case.exposure,
        &rig,
        Vec3::from_array(case.observer),
        ShadowTray {
            shadow: head_shadow_cosines(case.head_shadow_deg),
            tray: case.tray,
            sky_axis: Vec3::from_array(case.sky_axis),
        },
    )
}

fn preset_for_case(case: &StudioEnvCase) -> LightingPreset {
    // `case.model` holds a small non-negative whole model id (0..=6).
    let model_id = crate::cast::f32_to_u32(case.model);
    match model_id {
        1 => LightingPreset::IsoHemisphere,
        2 => tent_preset_for(case),
        3 => LightingPreset::DaylightDome,
        4 => LightingPreset::Aset,
        5 => LightingPreset::DaylightSun,
        _ => studio_preset_for(case.temp_k, case.use_d65 != 0.0),
    }
}

/// Recovers which light-tent preset a model-2 case came from: the tent variants share the
/// model and differ in their `tent` parameters, `spot_mult` and SPD (`use_d65`), so all of
/// those are matched, bit for bit (the case was built from the preset's own values).
fn tent_preset_for(case: &StudioEnvCase) -> LightingPreset {
    let bits = |values: [f32; 4]| values.map(f32::to_bits);
    LightingPreset::ALL
        .into_iter()
        .find(|p| {
            let params = p.params();
            p.model() == LightingModel::LightTent
                && p.uses_d65() == (case.use_d65 != 0.0)
                && params.spot_mult.to_bits() == case.spot_mult.to_bits()
                && bits(params.tent.to_array()) == bits(case.tent)
                && params.tent.flat.to_bits() == case.tent_flat.to_bits()
        })
        .unwrap_or(LightingPreset::LightTent)
}

/// Recovers which Studio-model preset a case's `temp_k` / `use_d65` came from, so
/// `run_studio_env` can pass the real `LightingPreset` to the CPU reference rather than a
/// reconstructed `(temp_k, spot_mult)` pair. Only presets whose
/// model is `Studio` are candidates: `LightingPreset::ALL` lists the lit presets first and
/// `IsoHemisphere` / `DaylightDome` share Daylight's 6500 K, so a bare temperature match
/// would resolve a model-0 Daylight case to the head-shadowed hemisphere.
fn studio_preset_for(temp_k: f32, use_d65: bool) -> LightingPreset {
    LightingPreset::ALL
        .into_iter()
        .find(|p| {
            p.model() == LightingModel::Studio
                && p.uses_d65() == use_d65
                && (p.params().temp_k - temp_k).abs() < 1e-6
        })
        .unwrap_or(LightingPreset::Daylight)
}
