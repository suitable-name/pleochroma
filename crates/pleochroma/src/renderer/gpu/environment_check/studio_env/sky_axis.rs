//! The cases of the studio check about the sky axis.
//!
//! The Grading tray and the contrast view measure the height of a direction from the case's
//! sky axis. Each of the two gets directions at fixed heights about three axes, both poles and
//! each side of every blend among them; every other preset gets one case with an oblique axis,
//! which it must ignore. Neighboring cases differ in their axis, so a kernel that reads the
//! axis of the case before fails.

use glam::Vec3;

use crate::optics::raytracer::{LightingPreset, TentParams};

use super::{DEFAULT_SHADOW, StudioEnvCase};

/// The heights about the sky axis: both poles, each side of the horizon blend and of the two
/// zone blends, and the three blend middles.
const HEIGHTS: [f32; 11] = [
    -1.0,
    -0.07,
    0.0,
    0.07,
    0.667,
    std::f32::consts::FRAC_1_SQRT_2,
    0.747,
    0.926,
    0.965_925_8,
    0.996,
    1.0,
];

/// The oblique axis, `(2, 3, 6) / 7`: `4 + 9 + 36 = 49`.
fn oblique() -> Vec3 {
    Vec3::new(2.0, 3.0, 6.0) / 7.0
}

/// The table's zenith, a coordinate permutation of it and the oblique axis.
fn axes() -> [Vec3; 3] {
    [Vec3::Y, Vec3::X, oblique()]
}

/// A case of `preset` along `dir` about `axis`: exposure 1, no observer, the tray `tray`.
fn case(preset: LightingPreset, dir: Vec3, lambda_nm: f32, axis: Vec3, tray: f32) -> StudioEnvCase {
    let params = preset.params();
    let tent: TentParams = params.tent;
    StudioEnvCase {
        dir: dir.to_array(),
        lambda_nm,
        temp_k: params.temp_k,
        spot_mult: params.spot_mult,
        exposure: 1.0,
        light_yaw: 0.3,
        light_pitch: 0.6,
        model: preset.model().gpu_id() as f32,
        tray,
        use_d65: f32::from(preset.uses_d65()),
        observer: [0.0; 3],
        _pad2: 0.0,
        head_shadow_outer_cos: DEFAULT_SHADOW.0,
        head_shadow_inner_cos: DEFAULT_SHADOW.1,
        head_shadow_deg: DEFAULT_SHADOW.2,
        _pad3: 0.0,
        tent: tent.to_array(),
        tent_flat: tent.flat,
        sky_axis: axis.to_array(),
    }
}

/// Appends the sky-axis cases.
pub(super) fn push_sky_axis_cases(cases: &mut Vec<StudioEnvCase>) {
    // The wavelengths of the three zone bands' centres; the tray reads one wavelength at which
    // its spectrum is 1.
    let lightings: [(LightingPreset, &[f32]); 2] = [
        (LightingPreset::IsoHemisphere, &[560.0]),
        (LightingPreset::Aset, &[460.0, 540.0, 610.0]),
    ];
    for (preset, lambdas) in lightings {
        for &lambda_nm in lambdas {
            for height in HEIGHTS {
                for axis in axes() {
                    let square = height * height;
                    let across = (1.0 - square).max(0.0).sqrt();
                    let dir = axis * height + axis.any_orthonormal_vector() * across;
                    cases.push(case(preset, dir, lambda_nm, axis, 0.0));
                }
            }
        }
    }
    // Below the table's horizon and above the oblique axis's: a lighting that read the oblique
    // axis would light this direction as sky.
    let dir = Vec3::new(0.6, -0.48, 0.64);
    for preset in LightingPreset::ALL.into_iter().filter(|preset| {
        !preset.is_uv_lamp()
            && !matches!(preset, LightingPreset::IsoHemisphere | LightingPreset::Aset)
    }) {
        cases.push(case(preset, dir, 560.0, oblique(), 0.81));
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{SHADER_SRC, TABLE_UP, build_studio_env_cases, cpu_radiance},
        *,
    };

    /// The radiance of one row: height, the Grading tray at 560 nm, then the contrast view at
    /// 460, 540 and 610 nm.
    ///
    /// The tray's dome is the horizon blend of the height (`0.0`, `0.5` in the middle, `1.0`)
    /// times a spectrum that is 1 at 560 nm. The contrast view is green below 45 degrees, red
    /// up to 75 and blue above, each zone blended and at its own band's centre worth its gain:
    /// blue 16, green 5, red 8; the other two bands there are below `1e-14`. At the middle of a
    /// blend each side counts half.
    const ROWS: [(f32, [f32; 4]); 11] = [
        (-1.0, [0.0, 0.0, 0.0, 0.0]),
        (-0.07, [0.0, 0.0, 0.0, 0.0]),
        (0.0, [0.5, 0.0, 2.5, 0.0]),
        (0.07, [1.0, 0.0, 5.0, 0.0]),
        (0.667, [1.0, 0.0, 5.0, 0.0]),
        (std::f32::consts::FRAC_1_SQRT_2, [1.0, 0.0, 2.5, 4.0]),
        (0.747, [1.0, 0.0, 0.0, 8.0]),
        (0.926, [1.0, 0.0, 0.0, 8.0]),
        (0.965_925_8, [1.0, 8.0, 0.0, 4.0]),
        (0.996, [1.0, 16.0, 0.0, 0.0]),
        (1.0, [1.0, 16.0, 0.0, 0.0]),
    ];

    fn sky_cases() -> Vec<StudioEnvCase> {
        let mut cases = Vec::new();
        push_sky_axis_cases(&mut cases);
        cases
    }

    /// The column of `ROWS` a case of one of the two lightings reads.
    fn column(case: &StudioEnvCase) -> Option<usize> {
        if case.model.to_bits() == 1.0_f32.to_bits() {
            return Some(0);
        }
        if case.model.to_bits() != 4.0_f32.to_bits() {
            return None;
        }
        [460.0_f32, 540.0, 610.0]
            .iter()
            .position(|nm| nm.to_bits() == case.lambda_nm.to_bits())
            .map(|at| at + 1)
    }

    /// The CPU reference the GPU cases are held to gives the hand-worked radiance
    /// at every height about every axis. Fails if a case's axis does not reach the reference
    /// or a direction is not at the height its row names.
    #[test]
    fn the_sky_axis_cases_hold_the_hand_worked_radiance() {
        let mut checked = 0;
        for case in sky_cases() {
            let Some(column) = column(&case) else {
                continue;
            };
            let height = Vec3::from_array(case.dir).dot(Vec3::from_array(case.sky_axis));
            let row = ROWS
                .iter()
                .find(|row| (row.0 - height).abs() < 1e-4)
                .unwrap_or_else(|| panic!("no row for the height {height}"));
            let got = cpu_radiance(&case);
            let want = row.1[column];
            assert!(
                (got - want).abs() < 2e-3,
                "model {} at {} nm, height {height}, axis {:?}: {got} against {want}",
                case.model,
                case.lambda_nm,
                case.sky_axis
            );
            checked += 1;
        }
        // Eleven heights about three axes, at one wavelength and at three.
        assert_eq!(checked, 11 * 3 * 4);
    }

    /// Each lighting that follows the viewer has all three axes, every other
    /// preset one oblique case whose value the axis does not change, the check's list ends
    /// with these cases, and reading the axis of the case before changes many values.
    #[test]
    fn the_sky_axis_cases_cover_the_axes_and_catch_a_shifted_read() {
        let cases = sky_cases();
        let all = build_studio_env_cases();
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&all[all.len() - cases.len()..]),
            bytemuck::cast_slice::<_, u8>(&cases)
        );
        for model in [1.0_f32, 4.0] {
            for axis in axes() {
                let found = cases
                    .iter()
                    .filter(|case| case.model.to_bits() == model.to_bits())
                    .any(|case| case.sky_axis == axis.to_array());
                assert!(found, "model {model} has no case about {axis}");
            }
        }
        let others: Vec<&StudioEnvCase> =
            cases.iter().filter(|case| column(case).is_none()).collect();
        let presets = LightingPreset::ALL
            .into_iter()
            .filter(|preset| !preset.is_uv_lamp())
            .count();
        assert_eq!(others.len(), presets - 2);
        for case in others {
            let mut table_up = *case;
            table_up.sky_axis = TABLE_UP;
            assert_eq!(
                cpu_radiance(case).to_bits(),
                cpu_radiance(&table_up).to_bits(),
                "model {} reads the axis",
                case.model
            );
        }
        let shifted = cases
            .windows(2)
            .filter(|pair| column(&pair[1]).is_some())
            .filter(|pair| {
                let mut stale = pair[1];
                stale.sky_axis = pair[0].sky_axis;
                (cpu_radiance(&stale) - cpu_radiance(&pair[1])).abs() > 0.1
            })
            .count();
        assert!(
            shifted > 20,
            "only {shifted} cases see the axis before them"
        );
    }

    /// The kernel's case struct has the host's stride, with the axis at 100, 104 and 108.
    #[test]
    fn the_shader_case_struct_has_the_hosts_axis_offsets() {
        let module = naga::front::wgsl::parse_str(SHADER_SRC).expect("the unit parses");
        let (members, span) = module
            .types
            .iter()
            .find_map(|(_, ty)| match &ty.inner {
                naga::TypeInner::Struct { members, span }
                    if ty.name.as_deref() == Some("StudioEnvCase") =>
                {
                    Some((members, *span))
                }
                _ => None,
            })
            .expect("the case struct");
        assert_eq!(span as usize, size_of::<StudioEnvCase>());
        assert_eq!(span, 112);
        for (name, offset) in [
            ("sky_axis_x", 100),
            ("sky_axis_y", 104),
            ("sky_axis_z", 108),
        ] {
            let member = members
                .iter()
                .find(|member| member.name.as_deref() == Some(name))
                .unwrap_or_else(|| panic!("no member {name}"));
            assert_eq!(member.offset, offset, "{name}");
        }
    }
}
