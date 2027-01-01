//! The absorption-band pairs of `gpu_host`: a stone without bands
//! against the same stone with eight idle bands per axis, one pair per engine.

use divan::Bencher;
use glam::DVec3;
use pleochroma::{
    optics::{
        GemMaterial,
        absorption::{AbsorptionBand, AbsorptionTensor},
        zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
    },
    renderer::gpu::frame::{classify_material, material_class},
};

use super::{Engine, FrameCase, WavefrontCase, material, run_frames, run_wavefront};

/// Millimetres per model unit of the zoned sapphire: a 7 mm stone of the cuts' 2 model units.
const ZONED_MM_PER_UNIT: f32 = 3.5;

/// The strength of an idle band: zero, which `encode_bands` uploads unchanged, so the kernel
/// evaluates the band (one `exp`) and adds nothing.
const IDLE_STRENGTH: f32 = 0.0;

/// The width of an idle band in cm^-1 (full width at half maximum), as the built-in sapphire's
/// first band.
const IDLE_FWHM_CM_INV: f32 = 4_878.0;

/// `count` energy-domain bands of strength zero with centres spread from 420 to 700 nm.
///
/// They are built with `AbsorptionBand::energy` like the built-in sapphire's bands. A band of
/// strength zero is uploaded as it is (`encode_bands` copies every band and the count), so the
/// kernel evaluates it and its coefficient is zero. `count` is at most 8, the GPU's capacity.
fn idle_bands(count: usize) -> Vec<AbsorptionBand> {
    let count = u8::try_from(count).expect("the band count fits a byte");
    let span = f32::from(count.saturating_sub(1).max(1));
    (0..count)
        .map(|index| {
            AbsorptionBand::energy(
                f32::from(index).mul_add(280.0 / span, 420.0),
                IDLE_FWHM_CM_INV,
                IDLE_STRENGTH,
            )
        })
        .collect()
}

/// The built-in sapphire with `count` idle bands on the ordinary and on the extraordinary ray.
///
/// `count == 0` leaves both lists empty. The result is the plain uniaxial stone whatever `count`.
fn sapphire_with_bands(count: usize) -> GemMaterial {
    let mut material = material("Sapphire", material_class::UNIAXIAL);
    material.absorption.o_ray = idle_bands(count);
    material.absorption.e_ray = idle_bands(count);
    material
}

/// A sapphire with three color zones, built as the CPU bench builds its zoned stone, with the
/// absorption lists of both shaped zones replaced by `count` idle bands per axis.
///
/// The base zone keeps the built-in sapphire's own bands. Zone 1 is a slab across the X axis and
/// zone 2 the half space `y >= 1 mm`; the material is per millimetre with
/// `absorption_path_scale` set to [`ZONED_MM_PER_UNIT`].
fn zoned_sapphire_with_zone_bands(count: usize) -> GemMaterial {
    let sapphire = GemMaterial::by_name("Sapphire").expect("the stone is a built-in material");
    let per_mm =
        |tensor: AbsorptionTensor| ZoneAbsorption::per_mm(tensor.scaled(1.0 / ZONED_MM_PER_UNIT));
    let mut zoning = ZonedAbsorption::new(per_mm(sapphire.absorption.clone()));
    zoning.zones.push(Zone {
        shape: ZoneShape::Slab {
            normal: DVec3::X,
            offset_min: -1.0,
            offset_max: 1.0,
        },
        absorption: ZoneAbsorption::per_mm(AbsorptionTensor::uniaxial(Vec::new(), Vec::new())),
    });
    zoning.zones.push(Zone {
        shape: ZoneShape::HalfSpace {
            normal: DVec3::Y,
            offset: 1.0,
        },
        absorption: per_mm(
            GemMaterial::by_name("Ruby")
                .expect("the stone is a built-in material")
                .absorption,
        ),
    });
    for zone in &mut zoning.zones {
        zone.absorption.tensor.o_ray = idle_bands(count);
        zone.absorption.tensor.e_ray = idle_bands(count);
    }
    let mut material = sapphire.with_zoning(zoning);
    material.absorption_path_scale = ZONED_MM_PER_UNIT;
    material
}

/// Asserts that the stones `none` and `idle` compile the same pipeline.
fn assert_same_class(what: &str, none: &GemMaterial, idle: &GemMaterial) {
    assert_eq!(
        classify_material(none),
        classify_material(idle),
        "{what}: the band-free and the idle-band stone must compile the same pipeline"
    );
}

/// The sapphire with `count` idle bands (0 or 8), after checking the pair has one class.
fn checked_band_stone(count: usize) -> GemMaterial {
    assert_same_class("bands", &sapphire_with_bands(0), &sapphire_with_bands(8));
    sapphire_with_bands(count)
}

/// The zoned sapphire with `count` idle bands (0 or 8) per axis in both shaped zones, after
/// checking the pair has one class.
fn checked_zone_stone(count: usize) -> GemMaterial {
    assert_same_class(
        "zones",
        &zoned_sapphire_with_zone_bands(0),
        &zoned_sapphire_with_zone_bands(8),
    );
    zoned_sapphire_with_zone_bands(count)
}

/// The event wavefront case of the band pairs: 256x192 pixels, 2 samples, 12 bounces.
fn event_pair_case(material: GemMaterial) -> WavefrontCase {
    WavefrontCase {
        max_bounces: 12,
        ..WavefrontCase::new(material)
    }
}

/// The megakernel on a sapphire without absorption bands (160x120, 4 samples, 12 bounces).
///
/// The reference of `bands_megakernel_idle8`: the same image, no bands to
/// evaluate. The megakernel hoists the per-ray constants once per ray.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn bands_megakernel_none(bencher: Bencher) {
    run_frames(
        bencher,
        "bands_megakernel_none",
        &FrameCase::new(checked_band_stone(0), Engine::Megakernel).wavefront(),
    );
}

/// The megakernel on a sapphire with eight idle bands per axis (160x120, 4 samples, 12 bounces).
///
/// Its pair is `bands_megakernel_none`: the difference is the cost of the band
/// evaluation with the hoist once per ray, to compare with the wavefront pairs.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn bands_megakernel_idle8(bencher: Bencher) {
    run_frames(
        bencher,
        "bands_megakernel_idle8",
        &FrameCase::new(checked_band_stone(8), Engine::Megakernel).wavefront(),
    );
}

/// The sorted wavefront on a sapphire without absorption bands (160x120, 4 samples, 12 bounces).
///
/// The reference of `bands_sorted_idle8`. A device that declines the sorted
/// engine times the megakernel instead.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn bands_sorted_none(bencher: Bencher) {
    run_frames(
        bencher,
        "bands_sorted_none",
        &FrameCase::new(checked_band_stone(0), Engine::Sorted).wavefront(),
    );
}

/// The sorted wavefront on a sapphire with eight idle bands per axis (160x120, 4 samples, 12
/// bounces).
///
/// Its pair is `bands_sorted_none`: the difference is the cost of the band
/// evaluation with the hoist in several kernels of every bounce.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn bands_sorted_idle8(bencher: Bencher) {
    run_frames(
        bencher,
        "bands_sorted_idle8",
        &FrameCase::new(checked_band_stone(8), Engine::Sorted).wavefront(),
    );
}

/// The legacy wavefront on a sapphire without absorption bands (160x120, 4 samples, 12 bounces).
///
/// The reference of `bands_legacy_idle8`.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn bands_legacy_none(bencher: Bencher) {
    run_frames(
        bencher,
        "bands_legacy_none",
        &FrameCase::new(checked_band_stone(0), Engine::LegacyWavefront).wavefront(),
    );
}

/// The legacy wavefront on a sapphire with eight idle bands per axis (160x120, 4 samples, 12
/// bounces).
///
/// Its pair is `bands_legacy_none`: the difference is the cost of the band
/// evaluation in the legacy bounce kernels.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn bands_legacy_idle8(bencher: Bencher) {
    run_frames(
        bencher,
        "bands_legacy_idle8",
        &FrameCase::new(checked_band_stone(8), Engine::LegacyWavefront).wavefront(),
    );
}

/// The event wavefront on a sapphire without absorption bands (256x192, 2 samples, 12 bounces).
///
/// The reference of `bands_event_idle8`.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn bands_event_none(bencher: Bencher) {
    run_wavefront(
        bencher,
        "bands_event_none",
        &event_pair_case(checked_band_stone(0)),
    );
}

/// The event wavefront on a sapphire with eight idle bands per axis (256x192, 2 samples, 12
/// bounces).
///
/// Its pair is `bands_event_none`: the difference is the cost of the band
/// evaluation in the event wavefront's kernels.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn bands_event_idle8(bencher: Bencher) {
    run_wavefront(
        bencher,
        "bands_event_idle8",
        &event_pair_case(checked_band_stone(8)),
    );
}

/// The megakernel on the zoned sapphire whose two shaped zones have no absorption bands (the base
/// zone keeps the sapphire bands; 160x120, 4 samples, 12 bounces).
///
/// The reference of `zones_megakernel_idle8`: the same image, no bands of the
/// shaped zones to evaluate on the interior segments.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn zones_megakernel_none(bencher: Bencher) {
    run_frames(
        bencher,
        "zones_megakernel_none",
        &FrameCase::new(checked_zone_stone(0), Engine::Megakernel).wavefront(),
    );
}

/// The megakernel on the zoned sapphire with eight idle bands per axis in both shaped zones
/// (160x120, 4 samples, 12 bounces).
///
/// Its pair is `zones_megakernel_none`: the difference is the cost of the zone
/// band evaluation on every interior segment.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn zones_megakernel_idle8(bencher: Bencher) {
    run_frames(
        bencher,
        "zones_megakernel_idle8",
        &FrameCase::new(checked_zone_stone(8), Engine::Megakernel).wavefront(),
    );
}

/// The event wavefront on the zoned sapphire whose two shaped zones have no absorption bands
/// (256x192, 2 samples, 12 bounces).
///
/// The reference of `zones_event_idle8`.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn zones_event_none(bencher: Bencher) {
    run_wavefront(
        bencher,
        "zones_event_none",
        &event_pair_case(checked_zone_stone(0)),
    );
}

/// The event wavefront on the zoned sapphire with eight idle bands per axis in both shaped zones
/// (256x192, 2 samples, 12 bounces).
///
/// Its pair is `zones_event_none`: the difference is the cost of the zone band
/// evaluation in the event wavefront's kernels.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn zones_event_idle8(bencher: Bencher) {
    run_wavefront(
        bencher,
        "zones_event_idle8",
        &event_pair_case(checked_zone_stone(8)),
    );
}
