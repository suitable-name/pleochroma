//! Illuminant-dependent color shift tests.
//!
//! Ruby and alexandrite must render measurably redder under warm incandescent light than
//! under D65 daylight, driven by their narrow chromophore transmission windows.

use glam::Vec3;
use pleochroma::{
    geometry::{GpuFacetPlane, cuts::StandardGemCuts},
    optics::{
        materials::GemMaterial,
        raytracer::{LightingPreset, Ray},
    },
};

use crate::fixtures::fixed_ray_mean_xyz;

/// Returns the CIE xy chromaticity of `material` under `lighting_preset`, averaged over
/// `samples` spectral samples through the same fixed ray.
///
/// Averaging suppresses Monte Carlo noise, so the comparison isolates the illuminant-driven
/// shift rather than sampling variance. Callers compare two illuminants with one `seed_salt`,
/// so the two runs draw the same seeds.
fn render_chromaticity_under_preset(
    material: &GemMaterial,
    planes: &[GpuFacetPlane],
    ray: Ray,
    lighting_preset: LightingPreset,
    samples: u32,
    seed_salt: u32,
) -> (f32, f32) {
    let xyz_avg = fixed_ray_mean_xyz(material, planes, ray, lighting_preset, samples, seed_salt);
    let sum = xyz_avg.x + xyz_avg.y + xyz_avg.z;
    (xyz_avg.x / sum, xyz_avg.y / sum)
}

/// The physical floor of the shift in x.
const SHIFT_FLOOR: f32 = 0.003;
/// Half the floor: how far a shift may move from its measured value (the runs are
/// deterministic, so the band only covers libm differences between platforms).
const SHIFT_BAND: f32 = 0.0015;
/// Dx of the ruby shift, measured on Linux (paired seeds,
/// the shipped material data): +0.010455, 3.5 times the floor.
const RUBY_SHIFT_MEASURED: f32 = 0.010_455;
/// Dx of the alexandrite shift, measured on Linux (paired
/// seeds, the shipped material data): +0.010062, 3.4 times the floor.
const ALEXANDRITE_SHIFT_MEASURED: f32 = 0.010_062;

/// Whether the shift `dx` is the `measured` value within [`SHIFT_BAND`] and
/// above the physical floor. An unmeasured (non-finite) pin never passes.
fn shift_verdict(dx: f32, measured: f32) -> Result<(), String> {
    if !measured.is_finite() {
        return Err(format!("the shift was never measured: {measured}"));
    }
    if dx.is_nan() || dx <= SHIFT_FLOOR {
        return Err(format!(
            "dx = {dx:+.6} is not above the floor {SHIFT_FLOOR:+.3}"
        ));
    }
    if (dx - measured).abs() > SHIFT_BAND {
        return Err(format!(
            "dx = {dx:+.6} is not within {SHIFT_BAND} of the measured {measured:+.6}"
        ));
    }
    Ok(())
}

/// The shift verdict rejects an unmeasured pin, a shift at the floor and a
/// shift outside the band, and both pins are measured values at least twice the floor.
#[test]
fn the_illuminant_shifts_are_pinned_to_their_measured_values() {
    assert!(shift_verdict(0.0100, 0.0100).is_ok());
    assert!(shift_verdict(0.0114, 0.0100).is_ok(), "inside the band");
    assert!(shift_verdict(0.0120, 0.0100).is_err(), "above the band");
    assert!(shift_verdict(0.0080, 0.0100).is_err(), "below the band");
    assert!(
        shift_verdict(0.0029, 0.0030).is_err(),
        "the floor holds even when the pin is at it"
    );
    assert!(shift_verdict(0.0100, f32::NAN).is_err(), "never measured");
    for (name, pin) in [
        ("ruby", RUBY_SHIFT_MEASURED),
        ("alexandrite", ALEXANDRITE_SHIFT_MEASURED),
    ] {
        assert!(
            pin.is_finite() && pin >= 2.0 * SHIFT_FLOOR,
            "the {name} shift pin {pin} was never measured, or is under twice the floor"
        );
    }
}

/// The +0.003 floor of the two shift tests is a chromophore effect, not an
/// illuminant or sampling artifact. A colorless, non-dispersive stone sits on the same
/// chromaticity under D65 and incandescent light (the premise `white_point.rs` pins), so with
/// the paired seeds the harness uses it must give a shift below that floor; if it did not,
/// the ruby and alexandrite verdicts would measure the harness.
#[test]
fn a_colorless_stone_shows_no_illuminant_shift_with_paired_seeds() {
    const SAMPLES: u32 = 192;
    const FLOOR: f32 = 0.003;

    let planes = StandardGemCuts::emerald_cut();
    let clear = GemMaterial::new_custom("illuminant control", 1.5, 0.0, 0.0, [0.0, 0.0, 0.0]);
    let ray = Ray {
        origin: Vec3::new(0.0, 2.5, 0.0),
        dir: Vec3::new(0.0, -1.0, 0.0),
    };
    let (x_d65, _) = render_chromaticity_under_preset(
        &clear,
        &planes,
        ray,
        LightingPreset::Daylight,
        SAMPLES,
        0xA5A5_0005,
    );
    let (x_inc, _) = render_chromaticity_under_preset(
        &clear,
        &planes,
        ray,
        LightingPreset::Incandescent,
        SAMPLES,
        0xA5A5_0005,
    );
    assert!(
        (x_inc - x_d65).abs() < FLOOR,
        "a colorless stone shifted by dx = {:+.4} between D65 ({x_d65:.4}) and incandescent \
         ({x_inc:.4}); the shift tests' floor {FLOOR} would measure the harness",
        x_inc - x_d65
    );
}

/// Real ruby renders noticeably REDDER under warm incandescent (3200 K) light than under
/// daylight (D65). Tungsten emits little blue, where ruby's narrower transmission window sits
/// (the Cr3+ bands at 410 nm and 550 nm, cited on the Ruby entry in
/// `GemMaterial::all_materials`).
/// Daylight's stronger blue lets more of that window through, so its color sits slightly
/// further toward blue. A model of broad fixed lobes has no such narrow window and cannot
/// reproduce the shift, so this test checks banded absorption beyond a bare R > B comparison.
#[test]
fn ruby_shifts_redder_under_incandescent_than_d65() {
    const SAMPLES: u32 = 192;

    let planes = StandardGemCuts::emerald_cut();
    let ruby = GemMaterial::ruby();
    let ray = Ray {
        origin: Vec3::new(0.0, 2.5, 0.0),
        dir: Vec3::new(0.0, -1.0, 0.0),
    };

    let (x_d65, y_d65) = render_chromaticity_under_preset(
        &ruby,
        &planes,
        ray,
        LightingPreset::Daylight,
        SAMPLES,
        0xA5A5_0001,
    );
    let (x_inc, y_inc) = render_chromaticity_under_preset(
        &ruby,
        &planes,
        ray,
        LightingPreset::Incandescent,
        SAMPLES,
        0xA5A5_0001,
    );

    let dx = x_inc - x_d65;
    println!(
        "[ruby illuminant shift] D65 chroma=({x_d65:.4}, {y_d65:.4})  Incandescent chroma=({x_inc:.4}, {y_inc:.4})  dx={dx:+.6}"
    );

    if let Err(message) = shift_verdict(dx, RUBY_SHIFT_MEASURED) {
        panic!(
            "Ruby's CIE x-chromaticity under Incandescent (3200K) ({x_inc:.4}) must be \
             measurably higher (redder) than under D65 Daylight ({x_d65:.4}) -- the \
             narrow-window Cr3+ band model should reproduce this well-known illuminant-dependent \
             color shift: {message}"
        );
    }
}

/// Alexandrite's defining color change (daylight green, incandescent red) comes from the same
/// narrow-window mechanism as ruby's shift: two Cr3+ bands straddle the ~580 nm and 415 nm
/// Neuhaus critical values (see the Alexandrite entry in `GemMaterial::all_materials`). The
/// trichroic absorption adds direction dependence on top of the illuminant dependence. At the
/// face-up view the ray runs down `c_axis`, mixing the alpha and beta principal spectra, and
/// this test checks that the illuminant dependence survives.
///
/// Both illuminants are traced with the same seeds, so the sampling noise of the two runs is
/// correlated and mostly cancels in dx. The run is deterministic (fixed salt, 192 samples), and
/// dx must stay within [`SHIFT_BAND`] of [`ALEXANDRITE_SHIFT_MEASURED`], +0.010062 as measured with
/// the shipped material data.
#[test]
fn alexandrite_shifts_redder_under_incandescent_than_d65() {
    const SAMPLES: u32 = 192;

    let planes = StandardGemCuts::emerald_cut();
    let alexandrite =
        GemMaterial::by_name("Alexandrite").expect("Alexandrite must be a built-in material");
    let ray = Ray {
        origin: Vec3::new(0.0, 2.5, 0.0),
        dir: Vec3::new(0.0, -1.0, 0.0),
    };

    let (x_d65, y_d65) = render_chromaticity_under_preset(
        &alexandrite,
        &planes,
        ray,
        LightingPreset::Daylight,
        SAMPLES,
        0xA5A5_0003,
    );
    let (x_inc, y_inc) = render_chromaticity_under_preset(
        &alexandrite,
        &planes,
        ray,
        LightingPreset::Incandescent,
        SAMPLES,
        0xA5A5_0003,
    );

    let dx = x_inc - x_d65;
    println!(
        "[alexandrite illuminant shift] D65 chroma=({x_d65:.4}, {y_d65:.4})  Incandescent chroma=({x_inc:.4}, {y_inc:.4})  dx={dx:+.6}"
    );

    if let Err(message) = shift_verdict(dx, ALEXANDRITE_SHIFT_MEASURED) {
        panic!(
            "Alexandrite's CIE x-chromaticity under Incandescent (3200K) ({x_inc:.4}) must be \
             measurably higher (redder) than under D65 Daylight ({x_d65:.4}) -- the defining \
             daylight-green / incandescent-red color change must survive the trichroic \
             absorption data: {message}"
        );
    }
}
