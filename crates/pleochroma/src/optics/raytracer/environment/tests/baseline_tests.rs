//! The studio rig's golden-bits regression pin: 64 directions x 3 wavelengths per preset,
//! compared with the bit patterns recorded in `tests_baseline_bits.txt`.

use super::*;
use std::hint::black_box;

/// Largest tolerated ULP distance of a [`SENSITIVE`] sample. Every other sample is an exact
/// pin. The baseline values are positive and finite, so the signed difference of their `u32`
/// bit patterns is the ULP distance.
const MAX_ULP_DIFF: i64 = 2;

/// Which light lobe of the studio rig a [`Sensitive`] direction sits on, with the power the
/// lobe raises the dot product to.
#[derive(Clone, Copy)]
enum Lobe {
    Key,
    Fill,
}

/// A baseline direction that is compared within [`MAX_ULP_DIFF`] instead of bit for bit, on
/// the presets lit by the studio rig only.
#[derive(Clone, Copy)]
struct Sensitive {
    direction: usize,
    lobe: Lobe,
}

/// The approved platform-sensitive directions. Each carries a high power of a dot product as a
/// main part of its value (the fill softbox, `dot^18`; the key softbox, `dot^28`), so the
/// rounding of that dot product is multiplied by the exponent, and a reassociated `powi`
/// differs by a few ULP. `the_tolerated_directions_sit_on_a_powered_lobe` checks this from the
/// rig's geometry. Adding a row here needs the owner's approval.
const SENSITIVE: [Sensitive; 4] = [
    Sensitive {
        direction: 28,
        lobe: Lobe::Fill,
    },
    Sensitive {
        direction: 29,
        lobe: Lobe::Key,
    },
    Sensitive {
        direction: 38,
        lobe: Lobe::Fill,
    },
    Sensitive {
        direction: 46,
        lobe: Lobe::Fill,
    },
];

/// The baseline order of the presets, the order the table was recorded in (the declaration
/// order), not the combo order of `LightingPreset::ALL`.
const BASELINE_ORDER: [LightingPreset; 9] = [
    LightingPreset::Daylight,
    LightingPreset::Incandescent,
    LightingPreset::RingLights,
    LightingPreset::DarkSpotlight,
    LightingPreset::IsoHemisphere,
    LightingPreset::LightTent,
    LightingPreset::DaylightDome,
    LightingPreset::UvLamp365,
    LightingPreset::UvLamp395,
];

/// The light pose the table was recorded at.
const EXPOSURE: f32 = 1.2;
const LIGHT_YAW: f32 = 0.4;
const LIGHT_PITCH: f32 = 0.35;

/// The `k`-th of the 64 sampled directions.
fn direction(k: usize) -> Vec3 {
    let phi = (k as f32 + 0.5) * (std::f32::consts::PI * (3.0 - 5.0f32.sqrt()));
    let y = (k as f32 + 0.5).mul_add(-(2.0 / 64.0), 1.0);
    let r = y.mul_add(-y, 1.0).max(0.0).sqrt();
    Vec3::new(r * phi.cos(), y, r * phi.sin())
}

/// The ULP distance allowed for direction `k` of `preset` under the exceptions `sensitive`.
fn allowed_ulp(sensitive: &[Sensitive], preset: LightingPreset, k: usize) -> i64 {
    let listed = sensitive.iter().any(|entry| entry.direction == k);
    if listed && preset.model() == LightingModel::Studio {
        MAX_ULP_DIFF
    } else {
        0
    }
}

/// The first sample of the studio pin that misses `table` under the exceptions `sensitive`,
/// as a sentence.
fn first_mismatch(table: &[Vec<u32>], sensitive: &[Sensitive]) -> Option<String> {
    for (preset_idx, &preset) in BASELINE_ORDER.iter().enumerate() {
        let mut idx = 0;
        for k in 0..64 {
            for &lambda in &baseline_lambdas(preset) {
                // `black_box` keeps the call at run time, as in a render; the table
                // pins that path.
                let val = sample_studio_environment(
                    black_box(direction(k)),
                    black_box(lambda),
                    black_box(preset),
                    black_box(EXPOSURE),
                    black_box(LIGHT_YAW),
                    black_box(LIGHT_PITCH),
                );
                let got_bits = val.to_bits();
                let expected_bits = table[preset_idx][idx];
                let ulp_diff = (i64::from(got_bits) - i64::from(expected_bits)).abs();
                let allowed = allowed_ulp(sensitive, preset, k);
                if ulp_diff > allowed {
                    return Some(format!(
                        "{preset:?}: divergence at dir {k}, lambda {lambda}: got {val} (bits \
                         {got_bits}), expected bits {expected_bits} ({ulp_diff} ULP away, \
                         allowed {allowed})"
                    ));
                }
                idx += 1;
            }
        }
    }
    None
}

/// Presets in the baseline table, one row each, in the order listed here: Daylight,
/// Incandescent, `RingLights`, `DarkSpotlight`, `IsoHemisphere`, `LightTent`, `DaylightDome`,
/// `UvLamp365`, `UvLamp395`. The line-lamp rows are recorded at the lamp lines (see
/// [`baseline_lambdas`]), since a lamp line is exactly zero at 450-650 nm. `IsoHemisphere`'s
/// lower hemisphere is legitimately full of exact `0` bit patterns (see
/// `iso_hemisphere_is_one_above_and_zero_below`).
///
/// The table lives in `tests_baseline_bits.txt`, read at run time: one row per preset, rows
/// separated by a `---` line, each row the 192 bit patterns (64 directions x 3 wavelengths)
/// as printed.
fn baseline_bits() -> Vec<Vec<u32>> {
    include_str!("../tests_baseline_bits.txt")
        .split("---")
        .map(|row| {
            row.split(',')
                .map(str::trim)
                .filter(|cell| !cell.is_empty())
                .map(|cell| cell.parse().expect("a baseline bit pattern"))
                .collect()
        })
        .collect()
}

/// The three wavelengths [`studio_presets_are_unchanged_by_the_split`] samples for `preset`:
/// 450/550/650 nm for every visible-light preset, and for a line lamp the lamp line and two
/// points on its flanks, since a lamp line is exactly zero at visible wavelengths.
///
/// The studio pin samples 64 directions x these 3 wavelengths and compares each bit pattern
/// with [`baseline_bits`], exactly except for the [`SENSITIVE`] directions. Regenerate the
/// table only from this test's own output (print the bits temporarily, run with
/// `--nocapture`), and diff it against the old table first. The test profile is optimised
/// (`opt-level = 3`) so the table reproduces.
pub(super) fn baseline_lambdas(preset: LightingPreset) -> [f32; 3] {
    preset
        .uv_line()
        .map_or([450.0, 550.0, 650.0], |(centre, _)| {
            [centre - 8.0, centre, centre + 12.0]
        })
}

/// Pins the studio presets (the light tent's row included) to [`baseline_bits`], bit
/// for bit except the approved sensitive directions; a changed tent literal moves a bit
/// pattern and fails. Regeneration notes are on [`baseline_lambdas`].
#[test]
fn studio_presets_are_unchanged_by_the_split() {
    let baseline = baseline_bits();
    assert_eq!(baseline.len(), BASELINE_ORDER.len());
    assert!(baseline.iter().all(|row| row.len() == 192));
    assert_eq!(first_mismatch(&baseline, &SENSITIVE), None);
}

/// c2b4e7ac: the policy on the real table. A one-bit change of an exact light-tent value or of
/// a sensitive direction on a preset without the studio rig is a mismatch. A sensitive sample
/// may differ by [`MAX_ULP_DIFF`] and no more, and without its exception it is still checked,
/// bit for bit. Allowing two ULP everywhere, or skipping the listed samples, fails.
#[test]
fn the_pin_is_exact_outside_the_sensitive_directions() {
    let baseline = baseline_bits();
    let row_of = |wanted: LightingPreset| {
        BASELINE_ORDER
            .iter()
            .position(|&preset| preset == wanted)
            .expect("a baseline preset")
    };
    let changed = |preset: LightingPreset, k: usize, ulp: u32, sensitive: &[Sensitive]| {
        let mut table = baseline.clone();
        table[row_of(preset)][3 * k + 1] += ulp;
        first_mismatch(&table, sensitive).is_some()
    };
    let tent = LightingPreset::LightTent;
    assert!(changed(tent, 0, 1, &SENSITIVE), "an exact tent value");
    assert!(
        changed(tent, 29, 1, &SENSITIVE),
        "no exception off the studio rig"
    );
    let studio = LightingPreset::Daylight;
    assert!(changed(studio, 0, 1, &SENSITIVE), "an exact studio value");
    // The measured value itself may already sit 1 or 2 ULP off its pin, so the edges of the
    // allowance are tested on the rule, and the far side of it on the table.
    assert_eq!(allowed_ulp(&SENSITIVE, studio, 29), MAX_ULP_DIFF);
    assert_eq!(allowed_ulp(&SENSITIVE, studio, 30), 0);
    assert_eq!(allowed_ulp(&SENSITIVE, tent, 29), 0);
    assert_eq!(allowed_ulp(&[], studio, 29), 0);
    assert!(
        changed(studio, 29, 5, &SENSITIVE),
        "just past any allowance"
    );
    assert!(changed(studio, 29, 3, &[]), "checked without its exception");
}

/// c2b4e7ac: the evidence for each exception, from the rig's own geometry: the direction lies
/// on the named lobe, that lobe is at least a tenth of a percent of the key's full scale, and
/// one ULP of its dot product already moves the power by more than [`MAX_ULP_DIFF`] ULP.
#[test]
fn the_tolerated_directions_sit_on_a_powered_lobe() {
    let rig = crate::optics::studio_rig::StudioRig::new(LIGHT_YAW, LIGHT_PITCH);
    for entry in SENSITIVE {
        let (axis, power, scale) = match entry.lobe {
            Lobe::Key => (rig.key_dir, 28, 12.0_f32),
            Lobe::Fill => (rig.fill_dir, 18, 4.5),
        };
        let dot = direction(entry.direction).normalize().dot(axis);
        let k = entry.direction;
        assert!(dot > 0.0, "direction {k} is off its lobe: {dot}");
        let lobe = dot.powi(power) * scale;
        assert!(lobe > 0.012, "direction {k}: the lobe {lobe} is negligible");
        let moved = dot.next_down().powi(power).to_bits();
        let ulp = i64::from(dot.powi(power).to_bits()) - i64::from(moved);
        assert!(ulp > MAX_ULP_DIFF, "direction {k}: {ulp} ULP");
    }
}
