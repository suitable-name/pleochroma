//! Complete target-side evidence of the figure comparison, without fixture geometry.

use crate::{
    compare::{Deviation, SLACK, compare},
    driver::{RUN_OPT_LEVEL, RUN_TARGET, reference, run_record},
    measure::{PoseProbes, measure_probed},
    schema::{CASE_IDS, Design, FIGURES, Golden, Kind, Material, Reading, TILTS_DEG, ZONES},
};
use pleochroma::{
    cast::f64_to_f32,
    color::metrics::{FACE_GRID, FIGURE_MODEL_VERSION, FigurePoseProbe, STANDARD_HEAD_DEG},
    optics::raytracer::camera::FACE_UP_PITCH,
};
use serde::Serialize;

const CONTROL_FIELD: &str = "brilliance_pct";

#[derive(Serialize)]
struct Settings {
    figure_model: u32,
    grid: u16,
    sky: &'static str,
    head: &'static str,
    head_degrees: f32,
    face_up_yaw_radians: f32,
    face_up_pitch_radians: f32,
    tilt_grid_shifted: bool,
}

impl Settings {
    const fn engine() -> Self {
        Self {
            figure_model: FIGURE_MODEL_VERSION,
            grid: FACE_GRID,
            sky: "standard",
            head: "soft",
            head_degrees: STANDARD_HEAD_DEG,
            face_up_yaw_radians: 0.0,
            face_up_pitch_radians: FACE_UP_PITCH,
            tilt_grid_shifted: false,
        }
    }
}

#[derive(Serialize)]
struct Fixture {
    id: String,
    source: String,
    material: Material,
    facet_planes: usize,
    requires_positive_doubling: bool,
}

impl From<&Design> for Fixture {
    fn from(design: &Design) -> Self {
        let inputs = &design.inputs;
        Self {
            id: inputs.id.clone(),
            source: inputs.source.clone(),
            material: inputs.material.clone(),
            facet_planes: inputs.planes.len(),
            requires_positive_doubling: inputs.birefringent,
        }
    }
}

#[derive(Serialize)]
struct Field {
    name: String,
    unit: &'static str,
    expected: f64,
    observed: f64,
    difference: f64,
    tolerance: f64,
    rounding_slack: f64,
    passes: bool,
}

impl From<&Deviation> for Field {
    fn from(deviation: &Deviation) -> Self {
        let name = deviation.field.as_str();
        let kind = name.split_once("].").map_or(name, |(_, leaf)| leaf);
        let unit = match kind {
            "on_stone" | "samples" => "cells",
            _ if kind.starts_with("zones.") => Kind::Area.unit(),
            _ => FIGURES.iter().find(|(figure, _)| *figure == kind)
                .map_or("unknown", |(_, kind)| kind.unit()),
        };
        Self {
            name: name.to_owned(),
            unit,
            expected: deviation.expected,
            observed: deviation.actual,
            difference: deviation.difference,
            tolerance: deviation.limit,
            rounding_slack: SLACK,
            passes: deviation.passes(),
        }
    }
}

#[derive(Serialize)]
struct Case {
    fixture: Fixture,
    fields: Vec<Field>,
    table_up: Pose,
    tilt: Vec<Pose>,
    /// Weighted zone observations in the comparator's order, with off-stone cells left null.
    zone_names: [&'static str; 5],
    expected_zone_weights: Vec<Option<[f32; 5]>>,
    observed_zone_weights: Vec<Option<[f32; 5]>>,
}

#[derive(Clone, Copy, Serialize)]
struct PoseLocation {
    axis_index: usize,
    tilt_index: usize,
    azimuth_degrees: f32,
    tilt_degrees: f32,
}

#[derive(Serialize)]
struct Pose {
    tilt: Option<PoseLocation>,
    /// The reviewed reference only has a cell mask at table-up. Save a native run's
    /// tilted masks for an exact comparison with other targets.
    expected_mask: Option<String>,
    observed_mask: String,
    mask_matches_reference: Option<bool>,
    classes: Vec<ClassEvidence>,
    problems: Vec<String>,
}

#[derive(Serialize)]
struct ClassEvidence {
    name: &'static str,
    expected_cells: Option<u32>,
    observed_cells: u32,
    difference_cells: Option<u32>,
    tolerance_cells: Option<u32>,
    passes: Option<bool>,
}

/// The complete evidence of one run, including failed fields and unavailable cases.
#[derive(Serialize)]
pub struct RunEvidence {
    evidence_format: u32,
    reference_format: u32,
    reference_target: String,
    reference_model: u32,
    reference_grid: u16,
    run_target: &'static str,
    optimization_level: &'static str,
    settings: Settings,
    expected_case_ids: [&'static str; 6],
    executed_case_ids: Vec<String>,
    numeric_fields_compared: usize,
    cases: Vec<Case>,
    problems: Vec<String>,
    passes: bool,
}

impl RunEvidence {
    /// Every required case executed and all checked evidence agreed.
    #[must_use]
    pub const fn passes(&self) -> bool {
        self.passes
    }
}

/// Measures the recorded fixtures and retains all checked observations.
///
/// # Errors
///
/// The embedded reference cannot be read or fails the fixture requirements. Measurement or
/// comparison failures are retained in the returned report so it can still be saved.
pub fn run_evidence(text: &str) -> Result<RunEvidence, String> {
    let recorded = reference(text)?;
    let mut actual = run_record();
    let mut probes = Vec::new();
    let mut problems = Vec::new();
    for case in &recorded.designs {
        match measure_probed(&case.inputs) {
            Ok((reading, case_probes)) => {
                actual.designs.push(Design { inputs: case.inputs.clone(), reading });
                probes.push(case_probes);
            }
            Err(error) => problems.push(error),
        }
    }
    let comparison = compare(&recorded, &actual);
    let mut cases = Vec::new();
    for (observed, probes) in actual.designs.iter().zip(probes) {
        let id = observed.inputs.id.as_str();
        let Some(expected) = recorded.designs.iter().find(|case| case.inputs.id == id) else {
            problems.push(format!("{id}: no reference for this measured case"));
            continue;
        };
        let fields = comparison.deviations.iter().filter(|field| field.design == id)
            .map(Field::from).collect();
        cases.push(case_evidence(expected, observed, probes, fields));
    }
    let all_cases_present = cases.len() == CASE_IDS.len();
    let all_cases_pass = cases.iter().all(Case::passes);
    let comparison_passes = comparison.passes();
    let no_measurement_problems = problems.is_empty();
    let passes = all_cases_present && all_cases_pass && comparison_passes && no_measurement_problems;
    problems.extend(comparison.problems);
    Ok(RunEvidence {
        evidence_format: 1,
        reference_format: recorded.format,
        reference_target: recorded.target,
        reference_model: recorded.model,
        reference_grid: recorded.grid,
        run_target: RUN_TARGET,
        optimization_level: RUN_OPT_LEVEL,
        settings: Settings::engine(),
        expected_case_ids: CASE_IDS,
        executed_case_ids: actual.designs.into_iter().map(|case| case.inputs.id).collect(),
        numeric_fields_compared: comparison.deviations.len(),
        cases,
        problems,
        passes,
    })
}

impl Case {
    fn passes(&self) -> bool {
        self.fields.len() == 2 + FIGURES.len() + ZONES.len() + self.tilt.len() * 5
            && self.table_up.mask_matches_reference == Some(true)
            && std::iter::once(&self.table_up).chain(&self.tilt)
                .all(|pose| pose.problems.is_empty()
                    && pose.classes.iter().all(|class| class.passes != Some(false)))
    }
}

fn case_evidence(
    expected: &Design,
    observed: &Design,
    probes: PoseProbes,
    fields: Vec<Field>,
) -> Case {
    let want = &expected.reading;
    let got = &observed.reading;
    let face = Pose::read(
        None,
        Some(mask_text(want.cells.iter().map(Option::is_some))),
        probes.table_up,
        got.samples,
        expected_counts(table_percentages(want), want.samples),
        table_percentages(got),
    );
    let tilt = want.tilt.iter().zip(&got.tilt).zip(probes.tilt).enumerate()
        .map(|(index, ((want, got), probe))| {
            let at = PoseLocation {
                axis_index: index / TILTS_DEG.len(),
                tilt_index: index % TILTS_DEG.len(),
                azimuth_degrees: got.azimuth_deg,
                tilt_degrees: got.tilt_deg,
            };
            let percentages = |window, extinct| [None, Some(window), Some(extinct), None];
            let counts = expected_counts(
                percentages(want.windowing_pct, want.extinction_pct), want.samples
            );
            Pose::read(
                Some(at), None, probe, got.samples, counts,
                percentages(got.windowing_pct, got.extinction_pct),
            )
        })
        .collect();
    Case {
        fixture: Fixture::from(expected),
        fields,
        table_up: face,
        tilt,
        zone_names: ZONES,
        expected_zone_weights: want.cells.clone(),
        observed_zone_weights: got.cells.clone(),
    }
}

fn mask_text(bits: impl IntoIterator<Item = bool>) -> String {
    bits.into_iter().map(|hit| if hit { '1' } else { '0' }).collect()
}

const CLASSES: [&str; 4] = ["lit", "window", "extinct", "extinct_by_head"];

fn table_percentages(reading: &Reading) -> [Option<f32>; 4] {
    ["lit_pct", "windowing_pct", "extinction_pct", "extinct_by_head_pct"].map(|name| {
        reading.figures.iter().find(|figure| figure.name == name).map(|figure| figure.value)
    })
}

fn percentage(cells: u32, total: u32) -> f32 {
    f64_to_f32(100.0 * f64::from(cells) / f64::from(total))
}

fn expected_counts(values: [Option<f32>; 4], total: u32) -> Result<[Option<u32>; 4], String> {
    if total == 0 || total > u32::from(FACE_GRID).pow(2) {
        return Err(format!("invalid sample count {total}"));
    }
    let mut counts = [None; 4];
    for (at, (name, value)) in CLASSES.into_iter().zip(values).enumerate() {
        let Some(value) = value else { continue };
        let mut candidates = (0..=total).filter(|&count| percentage(count, total).to_bits() == value.to_bits());
        let Some(count) = candidates.next() else {
            return Err(format!("{name}: percentage {value} does not round-trip to a cell count"));
        };
        if candidates.next().is_some() {
            return Err(format!("{name}: percentage {value} does not name one cell count"));
        }
        counts[at] = Some(count);
    }
    if let [lit, Some(window), Some(extinct), by_head] = counts {
        let remaining = total.checked_sub(window + extinct)
            .ok_or_else(|| "reference window and extinct counts exceed the hit count".to_owned())?;
        if lit.is_some_and(|lit| lit != remaining) || by_head.is_some_and(|n| n > extinct) {
            return Err("reference class counts disagree with the hit count".to_owned());
        }
        counts[0] = Some(remaining);
    }
    Ok(counts)
}

impl Pose {
    fn read(
        tilt: Option<PoseLocation>,
        expected_mask: Option<String>,
        probe: FigurePoseProbe,
        samples: u32,
        expected_classes: Result<[Option<u32>; 4], String>,
        percentages: [Option<f32>; 4],
    ) -> Self {
        let mut problems = Vec::new();
        let expected_classes = expected_classes.unwrap_or_else(|why| {
            problems.push(format!("reference: {why}"));
            [None; 4]
        });
        let cells = usize::from(FACE_GRID).pow(2);
        let hits = probe.mask.iter().filter(|&&hit| hit).count();
        let [lit, window, extinct, by_head] = probe.classes;
        if samples == 0 || probe.mask.len() != cells || u32::try_from(hits).ok() != Some(samples)
            || lit + window + extinct != samples || by_head > extinct
        {
            problems.push("raw classes and hit mask do not agree with the reported sample count".to_owned());
        }
        let mut classes = Vec::new();
        for (((name, observed), expected), pct) in CLASSES.into_iter()
            .zip(probe.classes).zip(expected_classes).zip(percentages)
        {
            if samples > 0 && pct.is_some_and(|pct| percentage(observed, samples).to_bits() != pct.to_bits()) {
                problems.push(format!("{name}: the raw count does not reproduce the observed percentage"));
            }
            let difference = expected.map(|expected| expected.abs_diff(observed));
            classes.push(ClassEvidence {
                name, expected_cells: expected, observed_cells: observed,
                difference_cells: difference, tolerance_cells: expected.map(|_| 2),
                passes: difference.map(|difference| difference <= 2),
            });
        }
        let observed_mask = mask_text(probe.mask);
        let mask_matches_reference = expected_mask.as_ref().map(|want| *want == observed_mask);
        Self { tilt, expected_mask, observed_mask, mask_matches_reference, classes, problems }
    }
}

/// A separately selected deliberate failure of one reviewed fixture.
#[derive(Serialize)]
pub struct ControlEvidence {
    run_target: &'static str,
    optimization_level: &'static str,
    reference_target: String,
    fixture: Fixture,
    field: Field,
    structurally_clean: bool,
    unmodified_passes: bool,
    failures: usize,
}

/// Raises one reviewed Brilliance by one point and requires that field alone to fail.
///
/// # Errors
///
/// The reference or case is invalid, an unmodified case fails, or the changed value does not
/// produce exactly the intended failure with no structural problem.
pub fn control_evidence(text: &str, id: &str) -> Result<ControlEvidence, String> {
    let recorded = reference(text)?;
    let case = recorded.designs.iter().find(|case| case.inputs.id == id)
        .ok_or_else(|| format!("{id}: no such control fixture"))?;
    let expected = Golden { designs: vec![case.clone()], ..recorded };
    let unchanged = compare(&expected, &expected);
    if !unchanged.passes() {
        return Err(format!("{id}: unmodified control did not pass"));
    }
    let mut changed = expected.clone();
    let figure = changed.designs.iter_mut().flat_map(|case| &mut case.reading.figures)
        .find(|figure| figure.name == CONTROL_FIELD)
        .ok_or_else(|| format!("{id}: control field {CONTROL_FIELD} is missing"))?;
    figure.value += 1.0;
    let result = compare(&expected, &changed);
    if !result.problems.is_empty() {
        return Err(format!("{id}: perturbed control had structural problems: {}", result.problems.join("; ")));
    }
    match result.failures().as_slice() {
        [only] if only.design == id && only.field == CONTROL_FIELD => Ok(ControlEvidence {
            run_target: RUN_TARGET,
            optimization_level: RUN_OPT_LEVEL,
            reference_target: expected.target.clone(),
            fixture: Fixture::from(&expected.designs[0]),
            field: Field::from(*only),
            structurally_clean: true,
            unmodified_passes: true,
            failures: 1,
        }),
        others => Err(format!("{id}: expected only {CONTROL_FIELD} to fail, got {:?}", others
            .iter().map(|field| field.field.as_str()).collect::<Vec<_>>())),
    }
}

#[cfg(test)]
mod tests {
    use super::{Deviation, FACE_GRID, Field, FigurePoseProbe, Pose, expected_counts, percentage};

    #[test]
    fn fields_keep_full_numbers_units_and_the_effective_bound() {
        let deviation = Deviation {
            design: "roof".to_owned(),
            field: "tilt[45/-30].windowing_pct".to_owned(),
            actual: 31.123_456_789_123_45,
            expected: 31.012_345_678_912_34,
            difference: 0.111_111_110_211_11,
            limit: 0.111_111_110_111_11,
        };
        let row: serde_json::Value = serde_json::from_str(
            &serde_json::to_string(&Field::from(&deviation)).expect("encode a field")
        ).expect("read the portable field");
        for (key, value) in [
            ("expected", deviation.expected), ("observed", deviation.actual),
            ("difference", deviation.difference), ("tolerance", deviation.limit),
            ("rounding_slack", super::SLACK),
        ] {
            assert_eq!(row[key].as_f64().map(f64::to_bits), Some(value.to_bits()), "{key}");
        }
        assert_eq!(row["unit"], "percent of cells");
        assert_eq!(row["passes"].as_bool(), Some(deviation.passes()));
    }

    #[test]
    fn a_fraction_must_round_trip_to_one_cell_count() {
        let pct = |n| percentage(n, 137);
        assert_eq!(
            expected_counts([Some(pct(42)), Some(pct(58)), Some(pct(37)), Some(pct(9))], 137),
            Ok([Some(42), Some(58), Some(37), Some(9)]),
        );
        assert_eq!(
            expected_counts([None, Some(pct(58)), Some(pct(37)), None], 137),
            Ok([Some(42), Some(58), Some(37), None]),
        );
        assert!(expected_counts([None, Some(12.345), None, None], 137)
            .expect_err("not a class percentage").contains("window"));
        assert!(expected_counts([None, Some(100.0), Some(100.0), None], 137).is_err());
    }

    #[test]
    fn a_pose_preserves_mask_order_and_fails_a_changed_class_at_its_bound() {
        let cells = usize::from(FACE_GRID).pow(2);
        let mut mask = vec![false; cells];
        mask[0..8].fill(true);
        mask.swap(0, 9);
        let probe = FigurePoseProbe { mask, classes: [3, 5, 0, 0] };
        let pose = Pose::read(
            None, None, probe, 8, Ok([Some(6), Some(2), Some(0), None]),
            [Some(37.5), Some(62.5), Some(0.0), Some(0.0)],
        );
        assert_eq!(pose.problems, Vec::<String>::new());
        assert_eq!(&pose.observed_mask[..10], "0111111101");
        assert!(pose.expected_mask.is_none());
        assert_eq!(pose.classes[0].difference_cells, Some(3));
        assert_eq!(pose.classes[0].passes, Some(false));
        assert_eq!(pose.classes[2].passes, Some(true));
        assert_eq!(pose.classes[3].passes, None);
    }
}
