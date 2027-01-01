//! What the measured levels of an anchor say against its test.

use super::{Anchor, HIGH_CAP, SEEDS, SIGMA};

/// Bias, noise and worst run of the relative error at one cap and sample count.
#[derive(Clone, Copy)]
pub(super) struct Level {
    /// Bounce cap of every run at this level.
    pub(super) max_bounces: u32,
    /// Samples per pixel of every run at this level.
    pub(super) spp: u32,
    /// Mean signed relative error over the seeds, per XYZ component.
    pub(super) bias: [f32; 3],
    /// Sample standard deviation of the signed relative error, per component.
    pub(super) noise: [f32; 3],
    /// Largest absolute relative error of any single run, per component.
    pub(super) worst: [f32; 3],
    /// Mean truncated share the concave anchor added back over the seeds; zero for the others.
    pub(super) truncated: f64,
}

/// The level of the signed relative errors of the seeds. A non-finite error gives a
/// non-finite bias, which [`check`] refuses.
pub(super) fn summarise(
    errors: &[[f32; 3]; SEEDS],
    truncated: f64,
    max_bounces: u32,
    spp: u32,
) -> Level {
    let n = SEEDS as f32;
    let mut level = Level {
        max_bounces,
        spp,
        bias: [0.0; 3],
        noise: [0.0; 3],
        worst: [0.0; 3],
        truncated,
    };
    for c in 0..3 {
        let mean = errors.iter().map(|e| e[c]).sum::<f32>() / n;
        let variance = errors
            .iter()
            .map(|e| e[c] - mean)
            .fold(0.0f32, |acc, d| d.mul_add(d, acc))
            / (n - 1.0);
        level.bias[c] = mean;
        level.noise[c] = variance.sqrt();
        level.worst[c] = errors.iter().map(|e| e[c].abs()).fold(0.0, f32::max);
    }
    level
}

/// The measurements of one level that no statistic can be read from: a value that is not
/// finite, or a negative noise. `place` names the level.
fn invalid_measurements(name: &str, place: &str, level: &Level) -> Vec<String> {
    let at = format!("at cap {} and {} spp", level.max_bounces, level.spp);
    let mut findings = Vec::new();
    for c in 0..3 {
        for (quantity, value, valid) in [
            ("bias", level.bias[c], level.bias[c].is_finite()),
            (
                "noise",
                level.noise[c],
                level.noise[c].is_finite() && level.noise[c] >= 0.0,
            ),
            ("worst run", level.worst[c], level.worst[c].is_finite()),
        ] {
            if !valid {
                findings.push(format!(
                    "{name}: invalid measurement in {place}: {quantity} of component {c} is \
                     {value} {at}"
                ));
            }
        }
    }
    if !level.truncated.is_finite() {
        findings.push(format!(
            "{name}: invalid measurement in {place}: truncated share is {} {at}",
            level.truncated
        ));
    }
    findings
}

/// The bias findings of an anchor: at the high-cap level always, and at every ladder level too
/// when the anchor's own cap is the high cap (those levels then carry no truncation loss and
/// the deepest one has the smallest standard error). The first ladder level repeats the high
/// level in that case and is read once.
pub(super) fn bias_findings(
    name: &str,
    own_cap: u32,
    levels: &[Level],
    high: &Level,
) -> Vec<String> {
    let read: Vec<&Level> = if own_cap == HIGH_CAP {
        levels.iter().collect()
    } else {
        vec![high]
    };
    let mut findings = Vec::new();
    for level in read {
        for c in 0..3 {
            let standard_error = level.noise[c] / (SEEDS as f32).sqrt();
            if level.bias[c].abs() > SIGMA * standard_error {
                findings.push(format!(
                    "{name}: component {c} bias {:+.4} at cap {} and {} spp exceeds {SIGMA} \
                     standard errors ({standard_error:.4}): an energy error beyond the \
                     truncation loss",
                    level.bias[c], level.max_bounces, level.spp
                ));
            }
        }
    }
    findings
}

/// Records what the levels of `anchor` say against its test: a measurement that is not a
/// number, an energy error at the high cap beyond the noise, noise that does not fall with the
/// square root of the sample count, or a tolerance below what the measurements need.
///
/// Every level and the high-cap reference are validated first; with an invalid one no
/// statistic is read, because a comparison with `NaN` would pass.
pub(super) fn check(anchor: &Anchor, levels: &[Level], high: &Level, findings: &mut Vec<String>) {
    let mut invalid: Vec<String> = levels
        .iter()
        .enumerate()
        .flat_map(|(index, level)| {
            invalid_measurements(anchor.name, &format!("ladder level {index}"), level)
        })
        .collect();
    invalid.extend(invalid_measurements(
        anchor.name,
        "the high-cap reference",
        high,
    ));
    if !invalid.is_empty() {
        findings.append(&mut invalid);
        return;
    }
    let own = &levels[0];
    let deepest = levels.last().expect("a level");
    findings.extend(bias_findings(anchor.name, anchor.max_bounces, levels, high));
    for c in 0..3 {
        // Sixteen times the samples should divide the noise by four; the ratio of two
        // estimated standard deviations scatters by about a quarter of itself, so the
        // window is wide, and a broken law would still show as a ratio near one.
        let ratio = own.noise[c] / deepest.noise[c].max(1e-9);
        if !(1.5..=10.0).contains(&ratio) {
            findings.push(format!(
                "{}: component {c} noise ratio {ratio:.2} between {} and {} spp is not near the \
                 expected 4",
                anchor.name, own.spp, deepest.spp
            ));
        }
    }
    if let Err(message) = tolerance_verdict(anchor.tolerance, justified_tolerance(own)) {
        findings.push(format!("{}: {message}", anchor.name));
    }
}

/// `value` rounded up to the next 0.005.
pub(super) fn round_up(value: f32) -> f32 {
    (value / 0.005).ceil() * 0.005
}

/// The tolerance the measurements at the anchor's own settings justify: the largest
/// `|bias| + SIGMA * noise` over the components, rounded up to the next 0.005.
pub(super) fn justified_tolerance(own: &Level) -> f32 {
    round_up(
        (0..3)
            .map(|c| SIGMA.mul_add(own.noise[c], own.bias[c].abs()))
            .fold(0.0, f32::max),
    )
}

/// How many times the justified floor a tolerance may be. The tolerances are four sigma of the
/// noise rounded up to a step of 0.005, so three times leaves room for the rounding at the
/// smallest value (0.010) and still catches a tolerance that was never derived.
const TOLERANCE_HEADROOM: f32 = 3.0;

/// Relative slack on both bounds of [`tolerance_verdict`], for the rounding of a decimal
/// literal against a computed bound.
const BOUND_SLACK: f32 = 1.0e-4;

/// Whether `tolerance` lies between the floor `justified` and
/// [`TOLERANCE_HEADROOM`] times it. A NaN tolerance is rejected.
pub(super) fn tolerance_verdict(tolerance: f32, justified: f32) -> Result<(), String> {
    let low = justified * (1.0 - BOUND_SLACK);
    let high = TOLERANCE_HEADROOM * justified * (1.0 + BOUND_SLACK);
    if (low..=high).contains(&tolerance) {
        return Ok(());
    }
    Err(format!(
        "tolerance {tolerance:.4} must lie within [{justified:.4}, {:.4}], from the floor the \
         measurements justify up to {TOLERANCE_HEADROOM} times it",
        TOLERANCE_HEADROOM * justified
    ))
}
