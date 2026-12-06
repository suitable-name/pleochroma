//! Tests for the wide-gamut color module (`pleochroma::color::space`, `pleochroma::color::gamut`),
//! exercised directly rather than through a render path.

use glam::Vec3;
use pleochroma::{
    color::{
        ColorSpace, HighlightRule, ToneMap, TransferFunction,
        cie1931::cie_1931_cmf,
        gamut::{
            KEEP_COLOR_KNEE, KEEP_COLOR_WHITE, fit_keeping_color, project_to_gamut,
            project_to_gamut_bounded,
        },
    },
    optics::raytracer::{aces_tonemap, xyz_to_srgb_gamma},
};

const ALL_SPACES: [ColorSpace; 4] = [
    ColorSpace::Srgb,
    ColorSpace::DisplayP3,
    ColorSpace::Rec2020,
    ColorSpace::AcesCg,
];

/// Simple max-min saturation metric on an `[u8; 4]` encoded pixel: 0 for a neutral
/// color, approaching 1 for a fully saturated one.
///
/// Only meaningful for comparing two pixels encoded in the **same** [`ColorSpace`]:
/// equal RGB ratios correspond to different chromaticities in different primaries, so
/// this metric cannot be used to compare saturation *across* spaces (see
/// [`uv_chroma_distance_from_white`], which can).
fn u8_saturation(rgb: [u8; 4]) -> f32 {
    let r = f32::from(rgb[0]) / 255.0;
    let g = f32::from(rgb[1]) / 255.0;
    let b = f32::from(rgb[2]) / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    if max <= 0.0 { 0.0 } else { (max - min) / max }
}

/// Inverts a 3x3 matrix, row-major in and out.
///
/// Used to turn a space's `XYZ->RGB` matrix ([`ColorSpace::xyz_to_rgb_matrix`]) back
/// into an `RGB->XYZ` one, so a decoded 8-bit pixel can be checked colorimetrically
/// against the stimulus that produced it.
fn invert_3x3(m: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    // `p * q - r * s`, via `mul_add` -- shared by the determinant and every adjugate
    // entry below.
    fn diff_of_products(p: f32, q: f32, r: f32, s: f32) -> f32 {
        p.mul_add(q, -(r * s))
    }

    let row0 = m[0];
    let row1 = m[1];
    let row2 = m[2];

    let cof00 = diff_of_products(row1[1], row2[2], row1[2], row2[1]);
    let cof01 = diff_of_products(row1[0], row2[2], row1[2], row2[0]);
    let cof02 = diff_of_products(row1[0], row2[1], row1[1], row2[0]);
    let det = row0[0].mul_add(cof00, (-row0[1]).mul_add(cof01, row0[2] * cof02));
    let inv_det = 1.0 / det;

    [
        [
            cof00 * inv_det,
            diff_of_products(row0[2], row2[1], row0[1], row2[2]) * inv_det,
            diff_of_products(row0[1], row1[2], row0[2], row1[1]) * inv_det,
        ],
        [
            -cof01 * inv_det,
            diff_of_products(row0[0], row2[2], row0[2], row2[0]) * inv_det,
            diff_of_products(row0[2], row1[0], row0[0], row1[2]) * inv_det,
        ],
        [
            cof02 * inv_det,
            diff_of_products(row0[1], row2[0], row0[0], row2[1]) * inv_det,
            diff_of_products(row0[0], row1[1], row0[1], row1[0]) * inv_det,
        ],
    ]
}

/// Applies a row-major 3x3 matrix to a vector.
fn matvec(m: [[f32; 3]; 3], v: Vec3) -> Vec3 {
    Vec3::new(
        m[0][2].mul_add(v.z, m[0][0].mul_add(v.x, m[0][1] * v.y)),
        m[1][2].mul_add(v.z, m[1][0].mul_add(v.x, m[1][1] * v.y)),
        m[2][2].mul_add(v.z, m[2][0].mul_add(v.x, m[2][1] * v.y)),
    )
}

/// CIE 1976 `u'v'` chromaticity from CIE XYZ (`u' = 4X / (X+15Y+3Z)`, `v' = 9Y /
/// (X+15Y+3Z)`), perceptually near-uniform and, critically, defined identically
/// regardless of which RGB primaries the XYZ came from -- unlike `(max-min)/max` on
/// encoded RGB, which is only comparable within a single space's own primaries.
fn uv_prime(xyz: Vec3) -> (f32, f32) {
    let denom = 3.0f32.mul_add(xyz.z, 15.0f32.mul_add(xyz.y, xyz.x));
    if denom <= 1e-9 {
        return (0.0, 0.0);
    }
    (4.0 * xyz.x / denom, 9.0 * xyz.y / denom)
}

/// Decodes an encoded 8-bit RGB pixel (as produced by [`ColorSpace::encode`]) back to
/// CIE XYZ for `space`: undoes the transfer curve, then `space`'s `RGB->XYZ` matrix
/// (the inverse of [`ColorSpace::xyz_to_rgb_matrix`]).
fn decode_to_xyz(rgb: [u8; 4], space: ColorSpace) -> Vec3 {
    let tf = space.transfer_function();
    let linear = Vec3::new(
        tf.decode(f32::from(rgb[0]) / 255.0),
        tf.decode(f32::from(rgb[1]) / 255.0),
        tf.decode(f32::from(rgb[2]) / 255.0),
    );
    matvec(invert_3x3(space.xyz_to_rgb_matrix()), linear)
}

/// CIE 1976 `u'v'` chromaticity distance of an encoded 8-bit pixel from `space`'s own
/// white point -- a cross-gamut-comparable chroma metric.
///
/// Unlike `(max-min)/max` on the raw 8-bit values (which mixes each space's own,
/// differently-sized primaries into the numerator and denominator), this decodes back
/// to CIE XYZ first, so the same physical distance is measured the same way regardless
/// of which space encoded the pixel. 0 for a pixel exactly at the space's white point,
/// growing with excitation purity.
fn uv_chroma_distance_from_white(rgb: [u8; 4], space: ColorSpace) -> f32 {
    let xyz = decode_to_xyz(rgb, space);
    let (u, v) = uv_prime(xyz);

    let (wx, wy) = space.white_point_xy();
    let white_xyz = Vec3::new(wx / wy, 1.0, (1.0 - wx - wy) / wy);
    let (wu, wv) = uv_prime(white_xyz);

    (u - wu).hypot(v - wv)
}

// ---------------------------------------------------------------------------------
// 1. Neutral D65 grey must round-trip to equal RGB components in every space.
// ---------------------------------------------------------------------------------

/// A neutral grey at each space's own white point (`ColorSpace::white_point_xy`) must encode
/// to R == G == B. A wrong matrix (row swap, sign flip, wrong primary) breaks this at once,
/// so it checks that every matrix agrees with its declared white point.
#[test]
fn neutral_d65_grey_round_trips_to_equal_rgb_components_in_every_space() {
    // A mid-grey neutral stimulus at D65 (Y=0.5, chromaticity at the D65 white point
    // that sRGB/DisplayP3/Rec2020 all share).
    let (wx, wy) = ColorSpace::Srgb.white_point_xy();
    let luminance = 0.5f32;
    let xyz = Vec3::new(
        (wx / wy) * luminance,
        luminance,
        ((1.0 - wx - wy) / wy) * luminance,
    );

    for &space in &[ColorSpace::Srgb, ColorSpace::DisplayP3, ColorSpace::Rec2020] {
        let rgb = space.encode(xyz, ToneMap::None);
        let r = i32::from(rgb[0]);
        let g = i32::from(rgb[1]);
        let b = i32::from(rgb[2]);
        assert!(
            (r - g).abs() <= 1 && (g - b).abs() <= 1,
            "{space:?}: D65 grey should decode to equal channels, got {rgb:?}"
        );
        assert_eq!(rgb[3], 255);
    }

    // ACEScg's own white point is D60, not D65 -- feed it its own neutral so the test
    // is meaningful for that space too (a D65 grey is *not* expected to be neutral in
    // AP1, since AP1's matrix is built around D60).
    let (awx, awy) = ColorSpace::AcesCg.white_point_xy();
    let aces_xyz = Vec3::new(
        (awx / awy) * luminance,
        luminance,
        ((1.0 - awx - awy) / awy) * luminance,
    );
    let rgb = ColorSpace::AcesCg.encode(aces_xyz, ToneMap::None);
    let r = i32::from(rgb[0]);
    let g = i32::from(rgb[1]);
    let b = i32::from(rgb[2]);
    assert!(
        (r - g).abs() <= 1 && (g - b).abs() <= 1,
        "AcesCg: D60 grey should decode to equal channels, got {rgb:?}"
    );
}

/// Same check one level down the stack, in linear space before quantization or any
/// transfer curve is involved -- pins down that it is specifically each matrix that is
/// self-consistent with its own white point, independent of the u8 rounding tolerance
/// used above.
#[test]
fn neutral_white_point_projects_to_equal_linear_rgb_components() {
    for &space in &ALL_SPACES {
        let (wx, wy) = space.white_point_xy();
        let luminance = 1.0f32;
        let xyz = Vec3::new(
            (wx / wy) * luminance,
            luminance,
            ((1.0 - wx - wy) / wy) * luminance,
        );
        let linear = project_to_gamut(xyz, space);
        let mean = (linear.x + linear.y + linear.z) / 3.0;
        assert!(
            (linear.x - mean).abs() < 1e-3
                && (linear.y - mean).abs() < 1e-3
                && (linear.z - mean).abs() < 1e-3,
            "{space:?}: own white point should project to equal linear RGB, got {linear:?}"
        );
    }
}

// ---------------------------------------------------------------------------------
// 2. A saturated monochromatic stimulus (520nm) clamps hard in sRGB and survives with
//    visibly more saturation in Rec.2020 (and Display P3).
// ---------------------------------------------------------------------------------

/// Compares saturation with the CIE 1976 `u'v'` distance from white, not `u8_saturation`:
/// equal RGB ratios mean different chromaticities in different primaries, so the 8-bit
/// max-min metric is not comparable across spaces (it ranks Display P3 below sRGB for this
/// hue, though P3's gamut contains sRGB's). The `u'v'` distance of the decoded XYZ orders
/// the spaces by gamut width.
#[test]
fn monochromatic_520nm_clamps_harder_in_srgb_than_in_wider_gamuts() {
    let [x, y, z] = cie_1931_cmf(520.0);
    let xyz = Vec3::new(x, y, z);

    // Sanity check: this stimulus really is saturated and out of the sRGB gamut (a
    // chromaticity with y this high, from a Gaussian analytic CMF fit, sits well beyond
    // the sRGB green primary).
    let sum = xyz.x + xyz.y + xyz.z;
    assert!(sum > 0.0, "520nm CMF should be nonzero");

    let srgb_rgb = ColorSpace::Srgb.encode(xyz, ToneMap::None);
    let p3_rgb = ColorSpace::DisplayP3.encode(xyz, ToneMap::None);
    let rec2020_rgb = ColorSpace::Rec2020.encode(xyz, ToneMap::None);

    let srgb_chroma = uv_chroma_distance_from_white(srgb_rgb, ColorSpace::Srgb);
    let p3_chroma = uv_chroma_distance_from_white(p3_rgb, ColorSpace::DisplayP3);
    let rec2020_chroma = uv_chroma_distance_from_white(rec2020_rgb, ColorSpace::Rec2020);

    // sRGB's narrow triangle clamps this stimulus harder than either wider gamut, so its
    // output keeps less u'v' chroma. P3 and Rec.2020 are not ordered against each other here.
    assert!(
        srgb_chroma < p3_chroma,
        "sRGB should retain less u'v' chroma than Display P3 for a 520nm stimulus: srgb={srgb_chroma:.4} p3={p3_chroma:.4} (rgb {srgb_rgb:?} vs {p3_rgb:?})"
    );
    assert!(
        srgb_chroma < rec2020_chroma,
        "sRGB should retain less u'v' chroma than Rec.2020 for a 520nm stimulus: srgb={srgb_chroma:.4} rec2020={rec2020_chroma:.4} (rgb {srgb_rgb:?} vs {rec2020_rgb:?})"
    );

    // In linear RGB the walk toward white stops exactly where the stimulus enters each gamut:
    // the red channel (the one driving it out of gamut) lands on zero in both spaces, and the
    // chroma check above shows the wider gamut got there with the shorter walk.
    let srgb_linear = project_to_gamut(xyz, ColorSpace::Srgb);
    let rec2020_linear = project_to_gamut(xyz, ColorSpace::Rec2020);
    for (name, rgb) in [("sRGB", srgb_linear), ("Rec.2020", rec2020_linear)] {
        assert!(
            (0.0..1e-6).contains(&rgb.x),
            "{name}: the walk should stop with red on the gamut boundary, got {rgb:?}"
        );
    }
}

// ---------------------------------------------------------------------------------
// 3. Every transfer function round-trips: decode(encode(x)) ~= x, including across the
//    piecewise breakpoint.
// ---------------------------------------------------------------------------------

#[test]
fn transfer_functions_round_trip_across_their_full_range() {
    let functions = [
        TransferFunction::Srgb,
        TransferFunction::Rec2020,
        TransferFunction::Linear,
    ];
    for &tf in &functions {
        let mut samples: Vec<f32> = (0..=200).map(|i| i as f32 / 200.0).collect();
        // Explicitly probe right at (and either side of) each curve's piecewise
        // breakpoint, which is where a transcribed transfer function is usually wrong.
        samples.extend_from_slice(&[
            0.003_130_8,
            0.003_1,
            0.003_2,
            0.018_053_97,
            0.018_0,
            0.018_1,
        ]);

        for &x in &samples {
            let encoded = tf.encode(x);
            let decoded = tf.decode(encoded);
            assert!(
                (decoded - x).abs() < 1e-3,
                "{tf:?}: decode(encode({x})) = {decoded}, expected ~= {x} (encoded was {encoded})"
            );
        }
    }
}

#[test]
fn transfer_functions_are_monotonically_increasing() {
    let functions = [
        TransferFunction::Srgb,
        TransferFunction::Rec2020,
        TransferFunction::Linear,
    ];
    for &tf in &functions {
        let mut prev = tf.encode(0.0);
        for i in 1..=100 {
            let x = i as f32 / 100.0;
            let encoded = tf.encode(x);
            assert!(
                encoded >= prev,
                "{tf:?}: encode should be monotonic, got {prev} then {encoded} at x={x}"
            );
            prev = encoded;
        }
    }
}

/// `ACEScg` has no encoding curve: it is scene-linear by design.
#[test]
fn aces_cg_transfer_function_is_identity() {
    let transfer = ColorSpace::AcesCg.transfer_function();
    for i in 0..=10 {
        let x = i as f32 / 10.0;
        assert_eq!(transfer.encode(x), x);
        assert_eq!(transfer.decode(x), x);
        assert_eq!(TransferFunction::Linear.encode(x), x);
        assert_eq!(TransferFunction::Linear.decode(x), x);
    }
}

/// sRGB and Rec.2020 are different curves, not one shared power function: a single flat
/// gamma for both would fail this.
#[test]
fn srgb_and_rec2020_transfer_functions_differ_in_the_upper_range() {
    let x = 0.5f32;
    let srgb = TransferFunction::Srgb.encode(x);
    let rec2020 = TransferFunction::Rec2020.encode(x);
    assert!(
        (srgb - rec2020).abs() > 1e-3,
        "sRGB and Rec.2020 curves should differ at x=0.5: srgb={srgb} rec2020={rec2020}"
    );
}

// ---------------------------------------------------------------------------------
// 4. The sRGB path matches the existing `xyz_to_srgb_gamma` reference for in-gamut
//    inputs, modulo the deliberate true-curve-vs-1/2.2-gamma difference.
// ---------------------------------------------------------------------------------

/// `xyz_to_srgb_gamma` (in `optics::raytracer`) is the reference this module's pipeline
/// matches for in-gamut inputs: same gamut mapping (a no-op here) and same ACES tonemap,
/// differing only in the transfer curve -- sRGB's piecewise curve here, a flat 1/2.2 gamma
/// there. That difference is `encode_srgb(x) - x^(1/2.2)`: largest near x ~= 0.00216 (about
/// 9/255 levels) and under 2/255 across 0.1-0.9. A tolerance of 10 u8 levels covers it and
/// still catches a broken matrix or tonemap, which differ by far more.
#[test]
fn srgb_encode_matches_xyz_to_srgb_gamma_reference_within_the_known_gamma_curve_difference() {
    // A handful of in-gamut XYZ samples spanning shadow/midtone/highlight luminance, all
    // chosen to land inside the sRGB gamut so the gamut-mapping step is a no-op on both
    // sides and only the transfer curve differs.
    let (wx, wy) = ColorSpace::Srgb.white_point_xy();
    let neutral_at = |luminance: f32| {
        Vec3::new(
            (wx / wy) * luminance,
            luminance,
            ((1.0 - wx - wy) / wy) * luminance,
        )
    };

    let samples = [
        neutral_at(0.02),
        neutral_at(0.1),
        neutral_at(0.18),
        neutral_at(0.5),
        neutral_at(0.9),
        // A desaturated warm tone, still in-gamut.
        Vec3::new(0.5, 0.45, 0.35),
    ];

    for xyz in samples {
        let reference = xyz_to_srgb_gamma(xyz);
        let candidate = ColorSpace::Srgb.encode(xyz, ToneMap::AcesFilmic { exposure: 1.0 });

        // The curve difference is under 2/255 only from Y = 0.1 up, so the tighter bound
        // applies there.
        let tolerance = if xyz.y >= 0.1 { 2 } else { 10 };
        for ch in 0..3 {
            let diff = i32::from(reference[ch]) - i32::from(candidate[ch]);
            assert!(
                diff.abs() <= tolerance,
                "channel {ch} differs by more than the known gamma-curve tolerance for xyz={xyz:?}: \
                 reference={reference:?} candidate={candidate:?}"
            );
        }
        assert_eq!(
            reference[3], candidate[3],
            "alpha should always be 255 on both paths"
        );
    }
}

// ---------------------------------------------------------------------------------
// 5. Extreme inputs: all channels finite and within 0..=255.
// ---------------------------------------------------------------------------------

#[test]
fn encode_handles_extreme_and_out_of_gamut_inputs_without_panicking() {
    let (wx, wy) = ColorSpace::Srgb.white_point_xy();
    let extreme_inputs = [
        Vec3::ZERO,
        Vec3::new(1e-8, 1e-8, 1e-8),
        Vec3::new(1000.0, 1000.0, 1000.0),
        Vec3::new(1e6, 1e6, 1e6),
        Vec3::new((wx / wy) * 1e6, 1e6, ((1.0 - wx - wy) / wy) * 1e6),
        // Deeply out-of-gamut, at very high luminance.
        {
            let [x, y, z] = cie_1931_cmf(520.0);
            Vec3::new(x, y, z) * 1e5
        },
        Vec3::new(f32::NAN, 1.0, 1.0),
        Vec3::new(f32::INFINITY, 1.0, 1.0),
        Vec3::new(-1.0, 0.5, 0.2),
    ];

    for &space in &ALL_SPACES {
        for &xyz in &extreme_inputs {
            let rgb = space.encode(xyz, ToneMap::AcesFilmic { exposure: 1.0 });
            for &channel in &rgb[..3] {
                // `u8` is in range by type; the loop checks that every input encodes.
                let _: u8 = channel;
            }
            assert_eq!(rgb[3], 255);

            let rgb_none = space.encode(xyz, ToneMap::None);
            assert_eq!(rgb_none[3], 255);
        }
    }
}

/// Very high luminance should tone-map toward white, not collapse to black -- guards
/// against a division-by-zero/NaN bug in the luminance-rescale step silently producing
/// `[0, 0, 0, 255]` for bright input instead of a saturated near-white pixel.
#[test]
fn very_high_luminance_tone_maps_toward_white_not_black() {
    let (wx, wy) = ColorSpace::Srgb.white_point_xy();
    let luminance = 1e6f32;
    let xyz = Vec3::new(
        (wx / wy) * luminance,
        luminance,
        ((1.0 - wx - wy) / wy) * luminance,
    );

    for &space in &[ColorSpace::Srgb, ColorSpace::DisplayP3, ColorSpace::Rec2020] {
        let rgb = space.encode(xyz, ToneMap::AcesFilmic { exposure: 1.0 });
        assert!(
            rgb[0] > 200 && rgb[1] > 200 && rgb[2] > 200,
            "{space:?}: very high luminance should tone-map toward white, got {rgb:?}"
        );
    }
}

/// A zero (or effectively zero) radiance sample must encode to opaque black, matching
/// `xyz_to_srgb_gamma`'s own `sum <= 1e-6` short-circuit.
#[test]
fn zero_radiance_encodes_to_opaque_black() {
    for &space in &ALL_SPACES {
        assert_eq!(
            space.encode(Vec3::ZERO, ToneMap::AcesFilmic { exposure: 1.0 }),
            [0, 0, 0, 255]
        );
        assert_eq!(
            space.encode(Vec3::new(f32::NAN, 0.0, 0.0), ToneMap::None),
            [0, 0, 0, 255]
        );
    }
}

// ---------------------------------------------------------------------------------
// 6. `project_to_srgb` / `project_to_gamut` sanity: in-gamut colors pass through
//    unchanged, and out-of-gamut colors are actually gamut-mapped, not passed through.
// ---------------------------------------------------------------------------------

#[test]
fn project_to_gamut_passes_in_gamut_colors_through_unchanged() {
    // A color comfortably inside every gamut here (a warm, fairly desaturated tone).
    let xyz = Vec3::new(0.4, 0.38, 0.3);
    for &space in &ALL_SPACES {
        let mapped = project_to_gamut(xyz, space);
        let direct = space.xyz_to_linear(xyz);
        assert!(
            (mapped - direct).length() < 1e-5,
            "{space:?}: in-gamut color should pass through project_to_gamut unchanged, got {mapped:?} vs direct {direct:?}"
        );
        assert!(mapped.x >= 0.0 && mapped.y >= 0.0 && mapped.z >= 0.0);
    }
}

#[test]
fn project_to_srgb_actually_compresses_out_of_gamut_colors() {
    let [x, y, z] = cie_1931_cmf(520.0);
    let xyz = Vec3::new(x, y, z);
    let mapped = pleochroma::color::gamut::project_to_srgb(xyz);

    // `project_to_srgb` must actually gamut-map out-of-gamut input rather than pass it
    // through unchanged, so the result must differ from a naive passthrough and must
    // have every channel non-negative.
    assert!(
        mapped.x >= 0.0 && mapped.y >= 0.0 && mapped.z >= 0.0,
        "gamut-mapped result must be non-negative, got {mapped:?}"
    );
    let naive = ColorSpace::Srgb.xyz_to_linear(xyz);
    assert!(
        naive.x < 0.0 || naive.y < 0.0 || naive.z < 0.0,
        "test setup: 520nm should be out of sRGB gamut before mapping"
    );
    assert!(
        (mapped - naive).length() > 1e-3,
        "project_to_srgb should not just pass the un-mapped linear RGB through"
    );
}

// ---------------------------------------------------------------------------------
// 7. a bright, saturated highlight that clips after ACES tone mapping must
//    desaturate toward white, not have exactly one channel hard-capped at 1.0 while
//    the others hold still.
// ---------------------------------------------------------------------------------

/// A saturated, over-bright stimulus must desaturate toward white when it clips, not have one
/// channel hard-capped at 1.0. Hard-clamping each channel after the luminance-only ACES scale
/// would reintroduce the per-channel clipping that design avoids; the production path uses
/// [`pleochroma::color::gamut::project_to_gamut_bounded`] instead, which gives lower max-min
/// saturation for the same input.
#[test]
fn aces_highlight_clipping_desaturates_instead_of_clamping_one_channel() {
    let [x, y, z] = cie_1931_cmf(600.0); // saturated orange-red
    let xyz = Vec3::new(x, y, z) * 6.0; // bright enough to clip after tone mapping

    // Reference: the naive hard-clamp scheme, kept here only as a comparison point.
    let linear_rgb = project_to_gamut(xyz, ColorSpace::Srgb);
    let luminance = xyz.y.max(0.0);
    let y_tm = pleochroma::optics::raytracer::aces_tonemap(luminance);
    let scale = y_tm / luminance.max(1e-5);
    let old_toned = linear_rgb * scale;
    assert!(
        old_toned.x > 1.0 || old_toned.y > 1.0 || old_toned.z > 1.0,
        "test setup: chosen stimulus should clip at least one channel under the old \
         scheme, got {old_toned:?}"
    );
    let old_clamped = old_toned.clamp(Vec3::ZERO, Vec3::ONE);
    let old_sat = (old_clamped.max_element() - old_clamped.min_element())
        / old_clamped.max_element().max(1e-6);
    // The projected color has a zero channel, so the hard-clamp scheme is fully saturated;
    // the comparison below is against that fixed value.
    assert!(
        old_sat > 0.999,
        "test setup: the hard-clamp scheme should leave a zero channel (saturation {old_sat})"
    );

    // The whitening rule is the one this test is about; the process default may differ.
    let new_rgb = ColorSpace::Srgb.encode_with(
        xyz,
        ToneMap::AcesFilmic { exposure: 1.0 },
        HighlightRule::Whiten,
    );
    let new_sat = u8_saturation(new_rgb);

    assert!(
        new_sat < old_sat - 0.02,
        "Fix 1 should desaturate a clipped highlight rather than hard-clamp it: old \
         (per-channel clamp) saturation={old_sat:.4}, new (gamut-projected) \
         saturation={new_sat:.4} (old_clamped={old_clamped:?}, new={new_rgb:?})"
    );
}

// ---------------------------------------------------------------------------------
// 8. The keep-color highlight rule (`HighlightRule::KeepColor`): an over-bright body
//    color keeps its chromaticity and is dimmed; only light above diffuse white whitens.
// ---------------------------------------------------------------------------------

/// A deep red (linear sRGB `(1.0, 0.05, 0.12)`, `Y` about 0.26 at `R = 1`) at luminance `y`.
fn deep_red_at(y: f32) -> Vec3 {
    let xyz = matvec(
        invert_3x3(ColorSpace::Srgb.xyz_to_rgb_matrix()),
        Vec3::new(1.0, 0.05, 0.12),
    );
    xyz * (y / xyz.y)
}

/// The luminance `Y` of linear sRGB `rgb`.
fn srgb_luminance(rgb: Vec3) -> f32 {
    matvec(invert_3x3(ColorSpace::Srgb.xyz_to_rgb_matrix()), rgb).y
}

#[test]
fn keep_color_dims_a_bright_red_instead_of_turning_it_pink() {
    // Luminance 0.45: below KEEP_COLOR_KNEE.
    let xyz = deep_red_at(0.45);
    let input_uv = uv_prime(xyz);

    let kept = fit_keeping_color(xyz, ColorSpace::Srgb);
    assert!(
        (kept.max_element() - 1.0).abs() < 1e-4,
        "the largest channel lands on 1.0: {kept:?}"
    );
    assert!(kept.min_element() >= 0.0, "{kept:?}");
    let kept_uv = uv_prime(matvec(
        invert_3x3(ColorSpace::Srgb.xyz_to_rgb_matrix()),
        kept,
    ));
    let drift = (kept_uv.0 - input_uv.0).hypot(kept_uv.1 - input_uv.1);
    assert!(drift < 2e-4, "the chromaticity is kept, drift {drift}");
    assert!(
        srgb_luminance(kept) < 0.45,
        "the color is dimmed, not whitened: Y {}",
        srgb_luminance(kept)
    );

    let whitened = project_to_gamut_bounded(xyz, ColorSpace::Srgb, 1.0);
    let whitened_uv = uv_prime(matvec(
        invert_3x3(ColorSpace::Srgb.xyz_to_rgb_matrix()),
        whitened,
    ));
    let walked = (whitened_uv.0 - input_uv.0).hypot(whitened_uv.1 - input_uv.1);
    assert!(
        walked > 0.02,
        "the whiten rule walks this red far toward white ({walked}), the reason for the rule"
    );
}

#[test]
fn keep_color_passes_colors_that_fit_through_unchanged() {
    for xyz in [
        deep_red_at(0.2),
        Vec3::new(0.3, 0.4, 0.5),
        Vec3::new(0.05, 0.03, 0.4),
    ] {
        assert_eq!(
            fit_keeping_color(xyz, ColorSpace::Srgb),
            project_to_gamut(xyz, ColorSpace::Srgb),
            "{xyz:?}"
        );
    }
}

/// Brighter light never shows darker, and from [`KEEP_COLOR_WHITE`] on the luminance is kept,
/// as the whiten rule keeps it.
#[test]
fn keep_color_is_monotonic_and_keeps_the_luminance_of_light_above_white() {
    let mut previous = 0.0f32;
    // Y from 0.25 to 1.0 in hundredths.
    for hundredths in 25..=100u8 {
        let y = f32::from(hundredths) / 100.0;
        let rgb = fit_keeping_color(deep_red_at(y), ColorSpace::Srgb);
        assert!(
            rgb.max_element() <= 1.0 + 1e-4,
            "Y {y}: every channel fits, {rgb:?}"
        );
        let shown = srgb_luminance(rgb);
        assert!(
            shown >= previous - 1e-4,
            "Y {y}: shown luminance {shown} fell below {previous}"
        );
        previous = shown;
        if y < KEEP_COLOR_KNEE {
            // The red's own ceiling: Y about 0.257 at R = 1.
            assert!(
                shown < 0.27,
                "Y {y}: below the knee the red is dimmed to what fits, shown {shown}"
            );
        }
        if y >= KEEP_COLOR_WHITE {
            assert!(
                (shown - y).abs() < 5e-3,
                "Y {y}: light above white keeps its luminance, shown {shown}"
            );
        }
    }
}

#[test]
fn encode_keeps_a_bright_red_saturated_only_under_keep_color() {
    // ACES maps 0.35 to about 0.49: a bright body color, below the knee.
    let xyz = deep_red_at(0.35);
    let tonemap = ToneMap::AcesFilmic { exposure: 1.0 };
    let whitened = ColorSpace::Srgb.encode_with(xyz, tonemap, HighlightRule::Whiten);
    let kept = ColorSpace::Srgb.encode_with(xyz, tonemap, HighlightRule::KeepColor);
    let whitened_chroma = uv_chroma_distance_from_white(whitened, ColorSpace::Srgb);
    let kept_chroma = uv_chroma_distance_from_white(kept, ColorSpace::Srgb);
    assert!(
        kept_chroma > whitened_chroma + 0.05,
        "keep-color {kept:?} (chroma {kept_chroma}) against whiten {whitened:?} \
         (chroma {whitened_chroma})"
    );
    assert!(
        u8_saturation(kept) > u8_saturation(whitened),
        "{kept:?} {whitened:?}"
    );
}

#[test]
fn encode_uses_the_keep_color_rule_unless_told_otherwise() {
    // No test in this binary sets the process-wide rule.
    assert_eq!(
        pleochroma::color::highlight_rule(),
        HighlightRule::KeepColor
    );
    assert_eq!(HighlightRule::default(), HighlightRule::KeepColor);
    let tonemap = ToneMap::AcesFilmic { exposure: 1.0 };
    for xyz in [
        deep_red_at(0.35),
        deep_red_at(0.9),
        Vec3::new(0.3, 0.4, 0.5),
    ] {
        assert_eq!(
            ColorSpace::Srgb.encode(xyz, tonemap),
            ColorSpace::Srgb.encode_with(xyz, tonemap, HighlightRule::KeepColor),
            "{xyz:?}"
        );
    }
    for rule in [HighlightRule::Whiten, HighlightRule::KeepColor] {
        assert_eq!(HighlightRule::from_cli_word(rule.cli_word()), Some(rule));
    }
    assert_eq!(
        HighlightRule::from_cli_word(" Keep-Color "),
        Some(HighlightRule::KeepColor)
    );
    assert_eq!(HighlightRule::from_cli_word("pink"), None);
}

// ---------------------------------------------------------------------------------
// Known-value anchors (independent of round-trip and monotonicity checks above).
// ---------------------------------------------------------------------------------

#[test]
fn srgb_transfer_function_matches_known_values() {
    let encoded = TransferFunction::Srgb.encode(0.5);
    assert!(
        (encoded - 0.7354).abs() < 1e-3,
        "sRGB encode(0.5) should be 0.7354 (got {encoded})"
    );
    let decoded = TransferFunction::Srgb.decode(0.5);
    assert!(
        (decoded - 0.2140).abs() < 1e-3,
        "sRGB decode(0.5) should be 0.2140 (got {decoded})"
    );
}

#[test]
fn rec2020_transfer_function_matches_known_value() {
    let encoded = TransferFunction::Rec2020.encode(0.5);
    assert!(
        (encoded - 0.7054).abs() < 1e-3,
        "Rec.2020 encode(0.5) should be 0.7054 (got {encoded})"
    );
}

#[test]
fn aces_tonemap_matches_known_value_at_middle_grey() {
    let mapped = aces_tonemap(0.18);
    assert!(
        (mapped - 0.2669).abs() < 1e-3,
        "ACES (Narkowicz) at 0.18 should be 0.2669 (got {mapped})"
    );
}

#[test]
fn every_space_maps_its_own_white_to_unit_linear_rgb() {
    for &space in &ALL_SPACES {
        let (wx, wy) = space.white_point_xy();
        let white_xyz = Vec3::new(wx / wy, 1.0, (1.0 - wx - wy) / wy);
        let rgb = space.xyz_to_linear(white_xyz);
        for (channel, value) in rgb.to_array().into_iter().enumerate() {
            assert!(
                (value - 1.0).abs() < 3e-3,
                "{space:?}: white (Y = 1) should map to linear RGB (1, 1, 1), channel {channel} is {value}"
            );
        }

        // Equivalently, the inverse matrix's middle row (the Y row) sums to 1.
        let inverse = invert_3x3(space.xyz_to_rgb_matrix());
        let y_row_sum: f32 = inverse[1].iter().sum();
        assert!(
            (y_row_sum - 1.0).abs() < 3e-3,
            "{space:?}: RGB(1, 1, 1) should have Y = 1 (got {y_row_sum})"
        );
    }
}

/// Each space's published primaries land on one channel of its linear RGB.
///
/// A primary at `Y = 1` projects to a linear RGB whose own channel is the dominant one (above
/// 1, since a primary is one channel of a unit-luminance white) and whose other two channels
/// are zero. The primaries are the ones the matrix doc in `ColorSpace::xyz_to_rgb_matrix`
/// names.
#[test]
fn every_space_maps_its_published_primaries_onto_one_channel() {
    // The matrices carry seven digits and the primaries three decimals; a primary's other
    // channels are zero to well under this.
    const OFF_CHANNEL_TOLERANCE: f32 = 1e-3;
    // (space, [R, G, B] primary xy)
    let published: [(ColorSpace, [(f32, f32); 3]); 4] = [
        (
            ColorSpace::Srgb,
            [(0.640, 0.330), (0.300, 0.600), (0.150, 0.060)],
        ),
        (
            ColorSpace::DisplayP3,
            [(0.680, 0.320), (0.265, 0.690), (0.150, 0.060)],
        ),
        (
            ColorSpace::Rec2020,
            [(0.708, 0.292), (0.170, 0.797), (0.131, 0.046)],
        ),
        (
            ColorSpace::AcesCg,
            [(0.713, 0.293), (0.165, 0.830), (0.128, 0.044)],
        ),
    ];
    for (space, primaries) in published {
        for (channel, (x, y)) in primaries.into_iter().enumerate() {
            let rgb = space.xyz_to_linear(xyz_from_xy(x, y, 1.0)).to_array();
            assert!(
                rgb[channel] > 1.0,
                "{space:?}: primary {channel} should dominate its own channel, got {rgb:?}"
            );
            for (other, value) in rgb.into_iter().enumerate() {
                if other != channel {
                    assert!(
                        value.abs() < OFF_CHANNEL_TOLERANCE,
                        "{space:?}: primary {channel} leaks {value} into channel {other}"
                    );
                }
            }
        }
    }
}

/// A zero exposure encodes to black, and an infinite one to finite, in-range values.
#[test]
fn degenerate_aces_exposures_encode_to_black_or_finite_values() {
    let xyz = xyz_from_xy(0.3127, 0.3290, 0.5);
    for &space in &ALL_SPACES {
        assert_eq!(
            space.encode(xyz, ToneMap::AcesFilmic { exposure: 0.0 }),
            [0, 0, 0, 255],
            "{space:?}: zero exposure"
        );
        let infinite = ToneMap::AcesFilmic {
            exposure: f32::INFINITY,
        };
        assert_eq!(space.encode(xyz, infinite)[3], 255);
        let unquantized = space.encode_unquantized_with(xyz, infinite, HighlightRule::Whiten);
        for value in unquantized {
            assert!(
                value.is_finite() && (0.0..=1.0).contains(&value),
                "{space:?}: infinite exposure gave {unquantized:?}"
            );
        }
    }
}

/// CIE XYZ of chromaticity `(x, y)` at luminance `big_y`.
fn xyz_from_xy(x: f32, y: f32, big_y: f32) -> Vec3 {
    Vec3::new(x / y * big_y, big_y, (1.0 - x - y) / y * big_y)
}

/// A green outside sRGB (an emerald body color seen through a softly shaded tray) swept in
/// small chromaticity steps: the gamut walk must follow it smoothly. A walk searched in whole
/// steps toward white jumps at each step boundary, by about 0.024 in red here, which shows as
/// contour bands across a deeply colored stone.
#[test]
fn the_gamut_walk_follows_a_smooth_chromaticity_ramp_without_steps() {
    for (big_y, max) in [(0.4, f32::INFINITY), (0.8, 1.0)] {
        let mut previous: Option<Vec3> = None;
        for step in 0..=400u16 {
            let x = 0.04f32.mul_add(f32::from(step) / 400.0, 0.18);
            let rgb = project_to_gamut_bounded(xyz_from_xy(x, 0.70, big_y), ColorSpace::Srgb, max);
            if let Some(before) = previous {
                let jump = (rgb - before).abs().max_element();
                assert!(jump < 1e-3, "Y {big_y}, x {x}: the walk jumped by {jump}");
            }
            previous = Some(rgb);
        }
    }
}

/// The walk stops exactly where the color enters the gamut: the limiting channel lands on its
/// bound instead of a step past it.
#[test]
fn the_gamut_walk_stops_on_the_gamut_boundary() {
    for x in [0.16f32, 0.18, 0.20, 0.22] {
        let rgb = project_to_gamut(xyz_from_xy(x, 0.70, 0.4), ColorSpace::Srgb);
        assert!(rgb.min_element() >= 0.0, "x {x}: {rgb:?}");
        assert!(
            rgb.min_element() < 1e-5,
            "x {x}: the walk went past the boundary, {rgb:?}"
        );
    }
    let capped = project_to_gamut_bounded(xyz_from_xy(0.20, 0.70, 0.8), ColorSpace::Srgb, 1.0);
    assert!(capped.max_element() <= 1.0, "{capped:?}");
    assert!(
        capped.min_element() < 1e-5 || capped.max_element() > 1.0 - 1e-5,
        "a bound is met exactly: {capped:?}"
    );
}
