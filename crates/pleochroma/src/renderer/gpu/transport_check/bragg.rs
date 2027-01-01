//! Bragg domains: the domain map, the reflection coefficient, the delta tracker, the mosaic
//! mirror and `maybe_scatter_oriented_bragg`.
//!
//! The WGSL twin is `shaders/transport_physics/12_bragg_domains.wgsl`, driven by
//! `shaders/transport_functions/10_bragg.wgsl`. Every expected value is computed by the CPU
//! functions of [`crate::optics::inclusions::domains`], [`crate::optics::inclusions::bragg`] and
//! [`crate::optics::raytracer::scattering::delta_tracking`] in [`cpu_outputs`], never hard-coded.
//! The structure is encoded by [`structure_rows`], the very function the scene upload uses, so
//! the check covers the encoding too.
//!
//! The tracker's decisions (nearest domain, hero acceptance) are discrete, so a one-ULP input
//! difference can flip one. A failure in the `reflect` slot alone points there.

use crate::{
    optics::{
        inclusions::{
            InclusionSet,
            bragg::{BraggParams, BraggStructure, bragg_reflect},
            domains::domain_at,
        },
        polarization::StokesVector,
        raytracer::{
            Ray,
            scattering::{
                delta_tracking::{
                    BRAGG_MOSAIC_U_STREAM, BRAGG_MOSAIC_V_STREAM, BraggEvent, TrackSegment,
                    bragg_reflect_weights, draw, maybe_scatter_oriented_bragg, track_bragg,
                },
                oriented::{OrientedMedium, OrientedSegment},
            },
        },
    },
    renderer::{
        buffers::{structure_lattice, structure_rows},
        gpu::compute,
    },
};
use glam::{Mat3, Vec3};

use super::{InCheck, SHADER_SRC, SelfCheck, UlpAccumulator, UlpCheckResult};

/// Floats the shader writes per case: `[0]` domain on, `[1]` its `lambda_b0`, `[2..5)` its
/// normal, `[5..13)` the coefficient per channel along `dir` in that domain, `[13]` reflect,
/// `[14]` `t_model`, `[15..18)` the tracked domain's normal, `[18..26)` the channel weights,
/// `[26..29)` the mirrored direction, `[29]` scattered, `[30]` bragg, `[31]` `t_free`,
/// `[32..35)` the new direction, `[35..67)` the Stokes vectors, `[67..75)` `path_pdf`,
/// `[75..83)` the zoned reflection weights (`bragg_reflect_weights` of `depth_in`).
const OUT_FLOATS: usize = 83;

/// One input case, byte for byte the shader's `BraggCase` (432 bytes, no padding).
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct BraggCase {
    /// `[domain_seed, rng_seed, bounce, lattice_posed]`.
    header: [u32; 4],
    /// `structure_rows`, row 0: `[cell_size, lambda_low, lambda_high, purity]`.
    row0: [f32; 4],
    /// Row 1: `[coverage, mosaic, kappa, majorant]`.
    row1: [f32; 4],
    /// Row 2: the shared lattice normal, or zero.
    row2: [f32; 4],
    /// The point whose domain is queried.
    p: [f32; 4],
    /// The segment origin (xyz) and the estimator's facet distance (w).
    origin: [f32; 4],
    /// The unit direction (xyz) and the tracked length (w).
    dir: [f32; 4],
    /// `[sigma_hg, g, path_scale, 0]`.
    haze: [f32; 4],
    lambdas: [f32; 8],
    alphas: [f32; 8],
    stokes_in: [[f32; 4]; 8],
    path_pdf_in: [f32; 8],
    /// Synthetic zoned optical depths per channel at the tracked reflection, for
    /// `bragg_reflect_weights`.
    depth_in: [f32; 8],
    /// `structure_lattice`: the columns of `lattice_from_world`, read when `header[3]` is nonzero.
    lattice: [[f32; 4]; 3],
}

const _: () = assert!(size_of::<BraggCase>() == 432);

/// The budget for every compared value.
///
/// The chains are long (a hash-driven domain, a Box-Muller draw, `exp` of a squared offset, a
/// product of up to dozens of ratios), so it is the same 2048 ULP as the oriented check.
const BRAGG_ULP_BUDGET: u32 = 2048;
const BRAGG_ABS_FLOOR: f32 = 1e-4;

/// The wavelength comb of every case but those of [`second_order_structure`], nanometres;
/// channel 0 is the hero, in the middle of the first-order bands of the other structures so that
/// it accepts reflections now and then.
const LAMBDAS: [f32; 8] = [560.0, 440.0, 480.0, 520.0, 600.0, 640.0, 680.0, 720.0];

/// The comb of the [`second_order_structure`] cases: the same eight wavelengths with the hero
/// (channel 0) at 440 nm, on that structure's second-order peak, so the hero accepts the second
/// order on most tentative collisions and the cases reflect by construction.
const SECOND_ORDER_LAMBDAS: [f32; 8] = [440.0, 560.0, 480.0, 520.0, 600.0, 640.0, 680.0, 720.0];

/// The lowest `lambda_range_nm` bound of [`second_order_structure`]: a first-order peak of 880 nm
/// or more.
const SECOND_ORDER_LOW_NM: f32 = 880.0;

/// The relative bandwidth of [`second_order_structure`].
const SECOND_ORDER_PURITY: f32 = 0.08;

/// How many standard deviations (`purity * lambda_b`) of the first order a comb channel must lie
/// from its peak to count as outside the first-order band.
#[cfg(test)]
const FIRST_ORDER_BAND_SIGMAS: f32 = 2.0;

/// The smallest `|cos|` between a ray and the lattice normal of [`second_order_structure`].
///
/// The first order sits at `lambda_b0 * |cos|` with `lambda_b0` at least 880 nm, with a standard
/// deviation of `purity * lambda_b`. The last comb channel (720 nm) lies outside the band of
/// `FIRST_ORDER_BAND_SIGMAS` deviations when `lambda_b0 * |cos| * (1 - 2 * 0.08) > 720`, that
/// is for `|cos| > 720 / (0.84 * 880) = 0.974`; 0.975 is the bound.
#[cfg(test)]
const SECOND_ORDER_MIN_COS: f32 = 0.975;

/// The structure whose reflections are all second order: a dense one (as the third one) with no
/// mosaic and a fixed lattice normal along +Z, whose peak lies at 880 to 900 nm, inside the
/// range the model clamps to (350 to 900 nm). Rays within `SECOND_ORDER_MIN_COS` of the normal
/// (see [`build_cases`]) keep the first-order peak (`lambda_b0 * |cos|`) above every comb
/// channel by more than two standard deviations, while the second order (`lambda_b / 2`, 429 to
/// 450 nm, counted from 380 nm on) lies on the 440 nm channel. Its cases trace the comb
/// [`SECOND_ORDER_LAMBDAS`], whose hero is that channel, so the dense cells (peak reflectance 0.9
/// over 0.05 model units) reflect the hero on most of the tentative collisions.
fn second_order_structure() -> BraggStructure {
    BraggStructure::new(BraggParams {
        seed: 4242,
        cell_size: 0.05,
        lambda_range_nm: (SECOND_ORDER_LOW_NM, 900.0),
        purity: SECOND_ORDER_PURITY,
        coverage: 1.0,
        peak_reflectance: 0.9,
        mosaic: 0.0,
        normal: Vec3::Z,
    })
}

/// Whether `structure` is [`second_order_structure`].
fn is_second_order_structure(structure: &BraggStructure) -> bool {
    structure.lambda_low_nm >= SECOND_ORDER_LOW_NM
}

/// The structures under test: an opal-like one (random normals), a labradorite-like one (one
/// shared normal), a wide, dense one with no mosaic whose range reaches the first order of the
/// whole comb, the opal-like and labradorite-like ones turned in the world (posed lattices), and
/// [`second_order_structure`], the one whose reflections are second order (its peak lies above
/// the comb).
fn structures() -> Vec<BraggStructure> {
    let opal = BraggStructure::new(BraggParams {
        seed: 12345,
        cell_size: 0.2,
        lambda_range_nm: (440.0, 680.0),
        purity: 0.05,
        coverage: 0.8,
        peak_reflectance: 0.6,
        mosaic: 0.03,
        normal: Vec3::ZERO,
    });
    let labradorite = BraggStructure::new(BraggParams {
        seed: 777,
        cell_size: 0.5,
        lambda_range_nm: (470.0, 740.0),
        purity: 0.06,
        coverage: 0.9,
        peak_reflectance: 0.5,
        mosaic: 0.10,
        normal: Vec3::new(0.3, 0.5, 0.8),
    });
    let pose = Mat3::from_rotation_y(0.9) * Mat3::from_rotation_x(1.2) * Mat3::from_rotation_y(0.3);
    vec![
        opal,
        labradorite,
        BraggStructure::new(BraggParams {
            seed: 99,
            cell_size: 0.05,
            lambda_range_nm: (400.0, 850.0),
            purity: 0.1,
            coverage: 1.0,
            peak_reflectance: 0.9,
            mosaic: 0.0,
            normal: Vec3::ZERO,
        }),
        opal.rotated(pose),
        labradorite.rotated(pose),
        second_order_structure(),
    ]
}

fn build_cases() -> Vec<(BraggCase, BraggStructure)> {
    let points = [
        Vec3::new(0.13, -0.27, 0.41),
        Vec3::new(-1.02, 0.55, 0.07),
        Vec3::new(0.9, 0.9, -0.9),
        Vec3::new(-0.31, -0.62, -1.4),
        Vec3::new(2.2, -1.7, 0.3),
        Vec3::new(0.0, 0.0, 0.0),
    ];
    let dirs = [
        Vec3::Z,
        Vec3::new(0.3, 0.9, 0.1).normalize(),
        Vec3::new(-0.6, 0.2, 0.77).normalize(),
        Vec3::new(0.8, -0.1, 0.2).normalize(),
    ];
    // Rays near the lattice normal of the second-order structure (all within
    // `SECOND_ORDER_MIN_COS` of +Z).
    let near_normal_dirs = [
        Vec3::Z,
        Vec3::new(0.1, 0.05, 1.0).normalize(),
        Vec3::new(-0.12, 0.08, 0.99).normalize(),
        Vec3::new(0.15, -0.1, 1.0).normalize(),
    ];
    // (rng_seed, bounce).
    let draws = [(0u32, 0u32), (7, 3), (0xDEAD_BEEF, 5)];
    // (sigma_hg, g, path_scale).
    let hazes = [(0.0f32, 0.0f32, 1.0f32), (0.3, 0.4, 2.5)];
    let alphas: [f32; 8] = std::array::from_fn(|k| 0.05f32.mul_add(k as f32, 0.02));
    let stokes: [[f32; 4]; 8] = std::array::from_fn(|k| {
        [
            (k as f32).mul_add(0.1, 1.0),
            0.05 * k as f32,
            -0.03 * k as f32,
            0.02 * k as f32,
        ]
    });
    let pdf: [f32; 8] = std::array::from_fn(|k| 0.05f32.mul_add(k as f32, 0.5));

    let mut cases = Vec::new();
    for structure in structures() {
        let rows = structure_rows(&structure);
        // Zero for an unposed structure, as the scene upload leaves it.
        let lattice = if structure.is_posed() {
            structure_lattice(&structure)
        } else {
            [[0.0; 4]; 3]
        };
        let (structure_dirs, lambdas): (&[Vec3], _) = if is_second_order_structure(&structure) {
            (&near_normal_dirs, SECOND_ORDER_LAMBDAS)
        } else {
            (&dirs, LAMBDAS)
        };
        for (pi, &p) in points.iter().enumerate() {
            for &dir in structure_dirs {
                for &(seed, bounce) in &draws {
                    for &(sigma_hg, g, path_scale) in &hazes {
                        // Two depth sets: one with the hero (channel 0) the LEAST absorbed, so
                        // every `depth_k - depth_hero` is positive and `bragg_reflect_weights4`
                        // sees exp of a negative argument, and one with the hero the DEEPEST, so
                        // it sees exp of a positive argument (a channel less absorbed than the
                        // hero, the case the zoned route feeds when the hero sits in an
                        // absorbing band).
                        for hero_deepest in [false, true] {
                            let origin = points[(pi + 2) % points.len()];
                            cases.push((
                                BraggCase {
                                    header: [
                                        structure.seed,
                                        seed,
                                        bounce,
                                        u32::from(structure.is_posed()),
                                    ],
                                    row0: rows[0],
                                    row1: rows[1],
                                    row2: rows[2],
                                    p: [p.x, p.y, p.z, 0.0],
                                    origin: [origin.x, origin.y, origin.z, 1.5],
                                    dir: [dir.x, dir.y, dir.z, 1.2],
                                    haze: [sigma_hg, g, path_scale, 0.0],
                                    lambdas,
                                    alphas,
                                    stokes_in: stokes,
                                    path_pdf_in: pdf,
                                    depth_in: std::array::from_fn(|k| {
                                        // A second synthetic coefficient set, so the channel
                                        // differences are not those of `alphas` alone.
                                        let rank = if hero_deepest { 7 - k } else { k };
                                        0.07f32.mul_add(rank as f32, alphas[k]) * 1.2
                                    }),
                                    lattice,
                                },
                                structure,
                            ));
                        }
                    }
                }
            }
        }
    }
    cases
}

/// The CPU's answer for `case` on `structure`, in the shader's output layout.
fn cpu_outputs(structure: &BraggStructure, case: &BraggCase) -> [f32; OUT_FLOATS] {
    let p = Vec3::new(case.p[0], case.p[1], case.p[2]);
    let origin = Vec3::new(case.origin[0], case.origin[1], case.origin[2]);
    let dir = Vec3::new(case.dir[0], case.dir[1], case.dir[2]);
    let (rng_seed, bounce) = (case.header[1], case.header[2]);

    let mut out = [0.0f32; OUT_FLOATS];
    let domain = domain_at(structure, p);
    out[0] = f32::from(u8::from(domain.active));
    out[1] = domain.lambda_b0_nm;
    out[2..5].copy_from_slice(&domain.normal.to_array());
    let cos_theta = dir.dot(domain.normal).abs();
    for (k, slot) in out[5..13].iter_mut().enumerate() {
        *slot = structure.sigma(&domain, cos_theta, case.lambdas[k]);
    }

    let track = track_bragg(
        structure,
        &TrackSegment {
            origin,
            dir,
            t_max_model: case.dir[3],
            lambdas: &case.lambdas,
            hero_idx: 0,
            rng_seed,
            bounce,
        },
    );
    if let BraggEvent::Reflect { t_model, domain } = track.event {
        out[13] = 1.0;
        out[14] = t_model;
        out[15..18].copy_from_slice(&domain.normal.to_array());
    }
    out[18..26].copy_from_slice(&track.null_weight);

    let u1 = draw(rng_seed, bounce, BRAGG_MOSAIC_U_STREAM, 0);
    let u2 = draw(rng_seed, bounce, BRAGG_MOSAIC_V_STREAM, 0);
    let mut mirrored = bragg_reflect(dir, domain.normal, structure.mosaic, u1, u2);
    if mirrored == Vec3::ZERO {
        mirrored = dir;
    }
    out[26..29].copy_from_slice(&mirrored.to_array());

    let set = InclusionSet::EMPTY;
    let medium = OrientedMedium {
        set: &set,
        sigma_hg_model: case.haze[0],
        g: case.haze[1],
        lambdas: &case.lambdas,
        hero_idx: 0,
        path_scale: case.haze[2],
    };
    let mut stokes: [StokesVector; 8] = std::array::from_fn(|k| {
        StokesVector::new(
            case.stokes_in[k][0],
            case.stokes_in[k][1],
            case.stokes_in[k][2],
            case.stokes_in[k][3],
        )
    });
    let mut path_pdf = case.path_pdf_in;
    let event = maybe_scatter_oriented_bragg(
        OrientedSegment {
            medium: &medium,
            ray: Ray { origin, dir },
            hit_t: case.origin[3],
            rng_seed,
            bounce,
        },
        structure,
        &case.alphas,
        &mut stokes,
        &mut path_pdf,
    );
    if let Some(found) = event {
        out[29] = 1.0;
        out[30] = f32::from(u8::from(found.bragg));
        out[31] = found.scatter.t_free_model;
        out[32..35].copy_from_slice(&found.scatter.new_dir.to_array());
    }
    for (k, s) in stokes.iter().enumerate() {
        out[35 + k * 4..39 + k * 4].copy_from_slice(&[s.i, s.q, s.u, s.v]);
    }
    out[67..75].copy_from_slice(&path_pdf);
    out[75..83].copy_from_slice(&bragg_reflect_weights(
        &case.depth_in,
        0,
        &track.null_weight,
    ));
    out
}

/// Component names for the output slots, for the failure report.
const fn slot_name(slot: usize) -> &'static str {
    match slot {
        0 => "domain_on",
        1 => "domain_lambda_b0",
        2..=4 => "domain_normal",
        5..=12 => "sigma",
        13 => "reflect",
        14 => "t_model",
        15..=17 => "track_normal",
        18..=25 => "channel_weight",
        26..=28 => "mirrored_dir",
        29 => "scattered",
        30 => "bragg",
        31 => "t_free",
        32..=34 => "new_dir",
        35..=66 => "stokes",
        67..=74 => "path_pdf",
        75..=82 => "zoned_reflect_weight",
        _ => "out_of_range",
    }
}

/// Runs the Bragg-domain check against the CPU reference.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when the dispatch or the readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// If the number of cases does not fit in `u32`, which the fixed case table never reaches.
pub fn run_bragg(ctx: &crate::renderer::gpu::GpuContext) -> SelfCheck<UlpCheckResult<BraggCase>> {
    let built = build_cases();
    let cases: Vec<BraggCase> = built.iter().map(|(case, _)| *case).collect();
    let total = cases.len();
    let in_buf = compute::upload(&ctx.device, "bragg in", &cases, wgpu::BufferUsages::STORAGE);
    let out_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "bragg out",
        total * OUT_FLOATS,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline =
        compute::create_compute_pipeline(&ctx.device, "bragg_main", SHADER_SRC, "bragg_main");
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "bragg bind group",
        &pipeline,
        &[(130, &in_buf), (131, &out_buf)],
    );
    let workgroups = u32::try_from(total)
        .expect("the dispatched case count fits in u32")
        .div_ceil(64);
    compute::dispatch_and_wait(
        &ctx.device,
        &ctx.queue,
        &pipeline,
        &bind_group,
        (workgroups, 1, 1),
    )
    .in_check("bragg::run")?;
    let gpu_out: Vec<f32> = ctx.checked_readback(&out_buf, total * OUT_FLOATS, "bragg::run")?;

    let mut acc = UlpAccumulator::new(
        "bragg domains (domain map, sigma, delta tracker, mosaic mirror, maybe_scatter_oriented_bragg)",
        BRAGG_ULP_BUDGET,
        BRAGG_ABS_FLOOR,
    );
    for (idx, (case, structure)) in built.iter().enumerate() {
        let cpu = cpu_outputs(structure, case);
        let base = idx * OUT_FLOATS;
        for (slot, &expected) in cpu.iter().enumerate() {
            acc.record(case, slot_name(slot), expected, gpu_out[base + slot]);
        }
    }
    Ok(acc.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{optics::materials::GemMaterial, renderer::buffers::GpuInclusionBlock};

    /// A material with a structure encodes its flag, seed and rows; one without stays all zero.
    #[test]
    fn the_scene_upload_encodes_the_structure_rows() {
        for structure in structures() {
            let material = GemMaterial::diamond().with_structure(structure);
            let block = GpuInclusionBlock::encode(&material);
            assert_eq!(
                block.header,
                [0, 1, structure.seed, u32::from(structure.is_posed())]
            );
            let expected_lattice = if structure.is_posed() {
                structure_lattice(&structure)
            } else {
                [[0.0; 4]; 3]
            };
            assert_eq!(block.lattice, expected_lattice);
            assert_eq!(block.structure, structure_rows(&structure));
            assert_eq!(block.structure[0][0], structure.cell_size);
            assert_eq!(block.structure[1][2], structure.kappa());
            assert_eq!(block.structure[1][3], structure.majorant());
            assert_eq!(
                Vec3::new(
                    block.structure[2][0],
                    block.structure[2][1],
                    block.structure[2][2]
                ),
                structure.normal
            );
        }
        let plain = GpuInclusionBlock::encode(&GemMaterial::diamond());
        assert_eq!(plain, GpuInclusionBlock::default());
    }

    /// The posed structures are in the case table, carry the flag and the lattice columns, and
    /// the CPU reference reaches reflections through them.
    #[test]
    fn the_case_table_holds_posed_structures() {
        let (mut posed_cases, mut posed_reflections) = (0, 0);
        for (case, structure) in build_cases() {
            assert_eq!(case.header[3], u32::from(structure.is_posed()));
            if structure.is_posed() {
                assert_ne!(case.lattice, [[0.0; 4]; 3]);
                posed_cases += 1;
                if cpu_outputs(&structure, &case)[30] == 1.0 {
                    posed_reflections += 1;
                }
            } else {
                assert_eq!(case.lattice, [[0.0; 4]; 3]);
            }
        }
        assert!(posed_cases > 0, "no posed structure in the case table");
        assert!(
            posed_reflections > 0,
            "no Bragg reflection through a posed structure"
        );
    }

    /// The shader clamps its tentative-collision cap to the CPU's floor of 1024, so a case whose
    /// CPU cap is above it would compare a longer CPU loop with the clamped GPU one. No case of
    /// the table is, which keeps the bank a comparison of equal loops.
    #[test]
    fn no_case_needs_more_tentative_collisions_than_the_gpu_follows() {
        use crate::optics::raytracer::scattering::delta_tracking::{
            MAX_TENTATIVE_COLLISIONS, tentative_collision_cap,
        };
        for (case, structure) in build_cases() {
            let cap = tentative_collision_cap(structure.majorant(), case.dir[3]);
            assert!(
                cap <= MAX_TENTATIVE_COLLISIONS,
                "cap {cap} for majorant {} over length {}",
                structure.majorant(),
                case.dir[3]
            );
        }
    }

    /// Every case of [`second_order_structure`] sits near its lattice normal, so the first
    /// order lies more than two standard deviations above every comb channel (computed from the
    /// model's own wavelength and width) and any reflection is the second order, whose strongest
    /// channel is the hero (440 nm, [`SECOND_ORDER_LAMBDAS`]). The hero sits on that peak, so at
    /// least half of the cases reflect: every case without haze follows the whole 1.5-unit
    /// segment, about 69 tentative collisions at the majorant of 46 per unit, each accepted with
    /// a probability near 0.3.
    #[test]
    fn the_case_table_reaches_the_second_order() {
        use crate::optics::inclusions::bragg::{MIN_SECOND_ORDER_NM, bragg_wavelength_nm};

        let mut cases = 0;
        let mut reflected = 0;
        for (case, structure) in build_cases() {
            if !is_second_order_structure(&structure) {
                continue;
            }
            cases += 1;
            let p = Vec3::new(case.p[0], case.p[1], case.p[2]);
            let dir = Vec3::new(case.dir[0], case.dir[1], case.dir[2]);
            let domain = domain_at(&structure, p);
            assert!(domain.active, "a domain of the dense structure is clear");
            let cos_theta = dir.dot(domain.normal).abs();
            assert!(cos_theta >= SECOND_ORDER_MIN_COS, "|cos| {cos_theta}");
            let lambda_b = bragg_wavelength_nm(domain.lambda_b0_nm, cos_theta);
            let width = structure.purity * lambda_b;
            assert_eq!(
                case.lambdas, SECOND_ORDER_LAMBDAS,
                "the second-order cases trace their comb"
            );
            for lambda in case.lambdas {
                assert!(
                    (lambda - lambda_b).abs() > FIRST_ORDER_BAND_SIGMAS * width,
                    "channel {lambda} nm lies in the first-order band of {lambda_b} nm"
                );
            }
            assert!(0.5 * lambda_b >= MIN_SECOND_ORDER_NM, "no second order");
            let out = cpu_outputs(&structure, &case);
            let strongest = out[5..13]
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .map(|(channel, _)| channel);
            assert_eq!(
                strongest,
                Some(0),
                "the hero (440 nm) channel is not the strongest"
            );
            if out[30] == 1.0 {
                reflected += 1;
            }
        }
        assert!(cases > 0, "the second-order structure has no case");
        assert!(
            2 * reflected >= cases,
            "{reflected} second-order reflections in {cases} cases, fewer than half"
        );
    }

    /// The case table reaches both outcomes of the estimator: reflections and passes (the
    /// second order is asserted by `the_case_table_reaches_the_second_order`).
    #[test]
    fn the_case_table_covers_reflections_and_passes() {
        let (mut reflected, mut passed) = (0, 0);
        for (case, structure) in build_cases() {
            let out = cpu_outputs(&structure, &case);
            if out[30] == 1.0 {
                reflected += 1;
            } else {
                passed += 1;
            }
        }
        assert!(reflected > 0, "no Bragg reflection in the case table");
        assert!(passed > 0, "no pass in the case table");
    }
}
