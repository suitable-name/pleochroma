//! GPU backend tests of half-space zones and zone partitions (`gpu` feature), the second half of
//! the zoned-stone tests in `zoned_tests`.

use glam::{DVec3, Vec3};

use super::{
    GpuAccumulate,
    tests::{acquire_or_skip, bits},
    zoned_tests::{
        assert_channels_close, assert_close, fixture_seed, kernel_segments, render_cpu, render_gpu,
        totals,
    },
};
use crate::{
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::GemMaterial,
        zoning::{
            MAX_ZONES, Zone, ZoneAbsorption, ZoneFrame, ZoneKernelF32, ZoneShape, ZonedAbsorption,
        },
    },
    renderer::gpu::zoned_cases::{ZONED_PATH_SCALE, ZonedImageCase},
};

/// The segment total of the zone kernel's lengths, which the shaders write as
/// `zone_len_total` (start at slot 0, add slots 1.. in order), is bit for bit the five-term sum
/// `l[0] + l[1] + l[2] + l[3] + l[4]` it replaced, on 64 segments of the dichroic rim fixture.
/// The test needs no device. `MAX_ZONES + 1` is asserted to be 5 so that the literal twin is
/// updated when the zone count moves.
#[test]
fn the_megakernel_zone_copy_total_is_the_slot_order_sum() {
    assert_eq!(MAX_ZONES + 1, 5, "update the literal five-term sum below");
    let case = ZonedImageCase::ALL
        .iter()
        .position(|case| *case == ZonedImageCase::DichroicRim)
        .expect("the dichroic rim is an image case");
    let kernel = ZoneKernelF32::new(&ZonedImageCase::DichroicRim.zoning())
        .expect("the fixture has no mesh shell");
    let mut positive = 0;
    for segment in kernel_segments(fixture_seed(case)).iter().take(64) {
        let from = Vec3::new(segment.from[0], segment.from[1], segment.from[2]);
        let to = Vec3::new(segment.to[0], segment.to[1], segment.to[2]);
        let lengths = kernel.lengths(from, to);
        let in_slot_order = lengths[1..]
            .iter()
            .fold(lengths[0], |total, length| total + length);
        let literal = lengths[0] + lengths[1] + lengths[2] + lengths[3] + lengths[4];
        assert_eq!(in_slot_order.to_bits(), literal.to_bits());
        positive += usize::from(literal > 0.0);
    }
    assert!(
        positive >= 60,
        "only {positive} of 64 segments have a length"
    );
}

/// One zone that covers the whole stone, with the absorption of a plain stone, renders bit
/// for bit like that plain stone on the GPU (the zone lengths are used as fractions of the
/// segment, so a segment inside one zone keeps exactly `path * scale`).
#[test]
fn a_zone_covering_the_whole_stone_renders_bitwise_like_the_unzoned_stone() {
    let Some(backend) =
        acquire_or_skip("a_zone_covering_the_whole_stone_renders_bitwise_like_the_unzoned_stone")
    else {
        return;
    };
    let tensor = AbsorptionTensor::isotropic(vec![AbsorptionBand::new(560.0, 70.0, 0.15)]);
    let plain = GemMaterial::diamond()
        .with_chromophore_absorption(tensor.clone())
        .with_absorption_path_scale(ZONED_PATH_SCALE);
    let covering = GemMaterial::diamond()
        .with_zoning(ZonedAbsorption {
            frame: ZoneFrame::IDENTITY,
            base: ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(Vec::new())),
            zones: vec![Zone {
                // Everything of the stone is on the inner side of this plane.
                shape: ZoneShape::HalfSpace {
                    normal: DVec3::X,
                    offset: -1.0e6,
                },
                absorption: ZoneAbsorption::per_mm(tensor),
            }],
            boundary_softness_mm: 0.0,
            follows_axis: false,
        })
        .with_absorption_path_scale(ZONED_PATH_SCALE);
    let clear = GemMaterial::diamond().with_absorption_path_scale(ZONED_PATH_SCALE);

    let size = (40u32, 40u32);
    let (plain_outcome, plain_image) = render_gpu(&backend, &plain, size, 4);
    let (zoned_outcome, zoned_image) = render_gpu(&backend, &covering, size, 4);
    let (clear_outcome, clear_image) = render_gpu(&backend, &clear, size, 4);
    assert_eq!(plain_outcome, GpuAccumulate::Done);
    assert_eq!(zoned_outcome, GpuAccumulate::Done);
    assert_eq!(clear_outcome, GpuAccumulate::Done);
    assert_ne!(
        bits(&plain_image),
        bits(&clear_image),
        "the probe absorption must be visible, or the comparison proves nothing"
    );
    assert_eq!(bits(&zoned_image), bits(&plain_image));
}

/// How far the totals of a stone whose half-space zone carries the base's own bands may differ
/// from the unzoned stone, relative, on one device. The zone lengths partition the segment and
/// both alpha paths agree, so only float-order noise remains. That noise is about 1e-9 on
/// either device, and the limit leaves three orders of magnitude of room.
const EQUAL_BANDS_REL_TOL: f64 = 1.0e-6;

/// A half-space whose zone carries the SAME bands as the base renders like the unzoned stone,
/// on the GPU and on the CPU each. It brackets the partition and the alpha paths: the zone
/// lengths must sum to the whole segment and the zoned absorption must agree with the
/// homogeneous one, while any error in WHERE the plane cuts cancels (both sides absorb alike).
/// Together with `a_single_half_space_zone_renders_on_the_gpu_like_on_the_cpu_on_either_side`,
/// which proves the split itself, and the per-segment kernel echo, it guards the zone
/// partition on both devices.
#[test]
fn a_zone_carrying_the_base_bands_renders_like_the_unzoned_stone() {
    let Some(backend) =
        acquire_or_skip("a_zone_carrying_the_base_bands_renders_like_the_unzoned_stone")
    else {
        return;
    };
    let tensor = AbsorptionTensor::isotropic(vec![AbsorptionBand::new(560.0, 70.0, 0.15)]);
    let plain = GemMaterial::diamond()
        .with_chromophore_absorption(tensor.clone())
        .with_absorption_path_scale(ZONED_PATH_SCALE);
    let split = GemMaterial::diamond()
        .with_zoning(ZonedAbsorption {
            frame: ZoneFrame::IDENTITY,
            base: ZoneAbsorption::per_mm(tensor.clone()),
            zones: vec![Zone {
                shape: ZoneShape::HalfSpace {
                    normal: DVec3::X,
                    offset: 0.0,
                },
                absorption: ZoneAbsorption::per_mm(tensor),
            }],
            boundary_softness_mm: 0.0,
            follows_axis: false,
        })
        .with_absorption_path_scale(ZONED_PATH_SCALE);
    let size = (48u32, 48u32);
    let width = size.0;
    let spp = 24;
    let all = 0..width;
    let (plain_outcome, gpu_plain) = render_gpu(&backend, &plain, size, spp);
    let (split_outcome, gpu_split) = render_gpu(&backend, &split, size, spp);
    assert_eq!(plain_outcome, GpuAccumulate::Done);
    assert_eq!(split_outcome, GpuAccumulate::Done);
    let cpu_plain = render_cpu(&plain, size, spp);
    let cpu_split = render_cpu(&split, size, spp);

    let gpu_pair = (
        totals(&gpu_plain, width, &all),
        totals(&gpu_split, width, &all),
    );
    let cpu_pair = (
        totals(&cpu_plain, width, &all),
        totals(&cpu_split, width, &all),
    );
    println!(
        "equal bands totals (X, Y, Z): GPU plain {:?} / split {:?}; CPU plain {:?} / split {:?}",
        gpu_pair.0, gpu_pair.1, cpu_pair.0, cpu_pair.1
    );
    assert_channels_close(
        "equal bands on the GPU",
        ("split", gpu_pair.1),
        ("plain", gpu_pair.0),
        EQUAL_BANDS_REL_TOL,
    );
    assert_channels_close(
        "equal bands on the CPU",
        ("split", cpu_pair.1),
        ("plain", cpu_pair.0),
        EQUAL_BANDS_REL_TOL,
    );
}

/// A clear base with one absorbing half-space zone renders on the GPU like on the CPU, on the
/// +X side and on the -X side of the plane separately: whole-image and per-half channel
/// totals agree within `ZONED_GPU_VS_CPU_MEAN_REL_TOL`. It proves the split itself on each
/// side (a wrong side or a wrong cut moves the absorbed light between the halves), which the
/// equal-bands test above cancels by construction.
#[test]
fn a_single_half_space_zone_renders_on_the_gpu_like_on_the_cpu_on_either_side() {
    let test = "a_single_half_space_zone_renders_on_the_gpu_like_on_the_cpu_on_either_side";
    let Some(backend) = acquire_or_skip(test) else {
        return;
    };
    let size = (48u32, 48u32);
    let width = size.0;
    let spp = 24;
    let all = 0..width;
    let left = 0..width / 2;
    let right = width / 2..width;
    for (label, normal) in [("+X", DVec3::X), ("-X", -DVec3::X)] {
        let material = GemMaterial::diamond()
            .with_zoning(ZonedAbsorption {
                frame: ZoneFrame::IDENTITY,
                base: ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(Vec::new())),
                zones: vec![Zone {
                    shape: ZoneShape::HalfSpace {
                        normal,
                        offset: 0.0,
                    },
                    absorption: ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![
                        AbsorptionBand::new(560.0, 70.0, 0.3),
                    ])),
                }],
                boundary_softness_mm: 0.0,
                follows_axis: false,
            })
            .with_absorption_path_scale(ZONED_PATH_SCALE);
        let (outcome, gpu) = render_gpu(&backend, &material, size, spp);
        assert_eq!(outcome, GpuAccumulate::Done, "zone on {label}");
        let cpu = render_cpu(&material, size, spp);

        let gpu_all = totals(&gpu, width, &all);
        let cpu_all = totals(&cpu, width, &all);
        let gpu_left = totals(&gpu, width, &left);
        let cpu_left = totals(&cpu, width, &left);
        let gpu_right = totals(&gpu, width, &right);
        let cpu_right = totals(&cpu, width, &right);
        println!(
            "single half-space zone on {label} (X, Y, Z): GPU {gpu_all:?} vs CPU {cpu_all:?} \
             (left half GPU {gpu_left:?} CPU {cpu_left:?}; right half GPU {gpu_right:?} \
             CPU {cpu_right:?})"
        );
        assert_close(&format!("zone on {label}"), gpu_all, cpu_all);
        assert_close(&format!("zone on {label} (left half)"), gpu_left, cpu_left);
        assert_close(
            &format!("zone on {label} (right half)"),
            gpu_right,
            cpu_right,
        );
    }
}

/// A mesh-shell zone declines the GPU (`gpu_supported` is false), leaving the caller buffer
/// untouched and the backend healthy, so the CPU tracer renders it.
#[test]
fn a_mesh_shell_zone_declines_the_gpu() {
    let Some(backend) = acquire_or_skip("a_mesh_shell_zone_declines_the_gpu") else {
        return;
    };
    let mesh = Zone {
        shape: ZoneShape::MeshShell {
            vertices: vec![
                [-1.0, -1.0, -1.0],
                [1.0, -1.0, -1.0],
                [-1.0, 1.0, -1.0],
                [-1.0, -1.0, 1.0],
            ],
            triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        },
        absorption: ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
            560.0, 70.0, 0.15,
        )])),
    };
    let material = GemMaterial::diamond()
        .with_zoning(ZonedAbsorption {
            frame: ZoneFrame::IDENTITY,
            base: ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(Vec::new())),
            zones: vec![mesh],
            boundary_softness_mm: 0.0,
            follows_axis: false,
        })
        .with_absorption_path_scale(ZONED_PATH_SCALE);
    assert!(!material.gpu_supported());
    let (outcome, accum) = render_gpu(&backend, &material, (16, 16), 2);
    assert!(outcome.is_declined(), "{outcome:?}");
    assert!(accum.iter().all(|p| *p == Vec3::ZERO));
    assert!(!backend.is_lost(), "a decline is not a device loss");
}
