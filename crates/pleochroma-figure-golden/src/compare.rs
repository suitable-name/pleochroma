//! The comparator: two records, field by field, each difference against the bound of its kind.
//!
//! It reads no file and asks no platform for anything, so it runs the same everywhere.
//!
//! The zone shares are blended: a cell adds fractions to several zones. They are compared by
//! the change of the weighted contributions on the same mask, the sum over the cells of the
//! absolute difference of what each cell adds, so that cells that move against each other
//! count although the share does not change.

use crate::schema::{
    Design, FIGURES, Golden, Kind, Reading, TiltPoint, ZONES, share_of_cells, two_cells, validate,
};

/// Room for the rounding of a percentage held in `f32`.
pub(crate) const SLACK: f64 = 1.0e-4;

/// One field of one stone, compared.
#[derive(Clone, Debug, PartialEq)]
pub struct Deviation {
    /// The stone's id.
    pub design: String,
    /// The field, as `brilliance_pct`, `zones.red_pct` or `tilt[45/-30].windowing_pct`.
    pub field: String,
    /// The value of the run.
    pub actual: f64,
    /// The recorded value.
    pub expected: f64,
    /// How far apart they count as: for a zone, the change of the contributions.
    pub difference: f64,
    /// The bound.
    pub limit: f64,
}

impl Deviation {
    /// Whether the difference is within the bound.
    #[must_use]
    pub fn passes(&self) -> bool {
        self.difference <= self.limit + SLACK
    }

    /// The sentence of a report.
    #[must_use]
    pub fn line(&self) -> String {
        format!(
            "{} {}: actual {:.6}, expected {:.6}, difference {:.6}, limit {:.6}",
            self.design, self.field, self.actual, self.expected, self.difference, self.limit
        )
    }
}

/// What a comparison found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Comparison {
    /// What keeps the two records from being compared field by field, or a record from being
    /// one at all.
    pub problems: Vec<String>,
    /// Every field compared.
    pub deviations: Vec<Deviation>,
}

impl Comparison {
    /// The fields beyond their bounds.
    #[must_use]
    pub fn failures(&self) -> Vec<&Deviation> {
        self.deviations.iter().filter(|d| !d.passes()).collect()
    }

    /// Whether nothing is wrong and something was compared.
    #[must_use]
    pub fn passes(&self) -> bool {
        self.problems.is_empty() && !self.deviations.is_empty() && self.failures().is_empty()
    }

    /// The largest difference of each figure relative to its bound, over all stones.
    #[must_use]
    pub fn largest(&self) -> Vec<(String, &Deviation)> {
        let mut found: Vec<(String, &Deviation)> = Vec::new();
        for deviation in &self.deviations {
            // A tilt field names its pose first; the figure is what follows.
            let figure = deviation.field.split_once("].").map_or_else(
                || deviation.field.clone(),
                |(_, name)| format!("tilt.{name}"),
            );
            let ratio = |d: &Deviation| d.difference / d.limit;
            match found.iter_mut().find(|(name, _)| *name == figure) {
                Some(entry) if ratio(deviation) > ratio(entry.1) => entry.1 = deviation,
                Some(_) => {}
                None => found.push((figure, deviation)),
            }
        }
        found
    }
}

/// Compares the record of a run, `actual`, with the recorded one, `expected`.
#[must_use]
pub fn compare(expected: &Golden, actual: &Golden) -> Comparison {
    let mut out = Comparison {
        problems: validate("expected", expected),
        deviations: Vec::new(),
    };
    out.problems.extend(validate("actual", actual));
    if expected.grid != actual.grid {
        out.problems
            .push(format!("grid: {} against {}", actual.grid, expected.grid));
    }
    if !out.problems.is_empty() {
        return out;
    }
    for design in &actual.designs {
        let id = &design.inputs.id;
        if !expected.designs.iter().any(|d| d.inputs.id == *id) {
            out.problems.push(format!("{id}: not in the record"));
        }
    }
    for design in &expected.designs {
        let id = &design.inputs.id;
        match actual.designs.iter().find(|d| d.inputs.id == *id) {
            Some(found) => compare_design(design, found, &mut out),
            None => out.problems.push(format!("{id}: missing from the run")),
        }
    }
    out
}

/// Compares one stone.
fn compare_design(expected: &Design, actual: &Design, out: &mut Comparison) {
    let id = expected.inputs.id.as_str();
    if expected.inputs != actual.inputs {
        out.problems.push(format!("{id}: inputs differ"));
        return;
    }
    let (want, got) = (&expected.reading, &actual.reading);
    let mut push = |field: String, actual: f64, expected: f64, difference: f64, limit: f64| {
        out.deviations.push(Deviation {
            design: id.to_owned(),
            field,
            actual,
            expected,
            difference,
            limit,
        });
    };
    for (field, a, e) in [
        ("on_stone", got.on_stone, want.on_stone),
        ("samples", got.samples, want.samples),
    ] {
        let (a, e) = (f64::from(a), f64::from(e));
        push(field.to_owned(), a, e, (a - e).abs(), 0.0);
    }
    for (name, kind) in FIGURES {
        let value = |reading: &Reading| {
            // Both records passed `validate`: every figure is there once.
            reading
                .figures
                .iter()
                .find(|f| f.name == name)
                .map_or(f64::NAN, |f| f64::from(f.value))
        };
        let (a, e) = (value(got), value(want));
        push(
            name.to_owned(),
            a,
            e,
            (a - e).abs(),
            kind.limit(want.samples),
        );
    }
    let same_mask = want
        .cells
        .iter()
        .map(Option::is_some)
        .eq(got.cells.iter().map(Option::is_some));
    if !same_mask {
        out.problems
            .push(format!("{id}: zones.mask: not the recorded mask"));
        return;
    }
    compare_zones(id, want, got, out);
    compare_tilt(id, &want.tilt, &got.tilt, out);
}

/// The change of each zone's contributions against two cells.
fn compare_zones(id: &str, want: &Reading, got: &Reading, out: &mut Comparison) {
    for (zone, name) in ZONES.iter().enumerate() {
        let change: f64 = want
            .cells
            .iter()
            .zip(&got.cells)
            .filter_map(|(e, a)| Some((f64::from((*e)?[zone]) - f64::from((*a)?[zone])).abs()))
            .sum();
        out.deviations.push(Deviation {
            design: id.to_owned(),
            field: format!("zones.{name}"),
            actual: share_of_cells(got, zone),
            expected: share_of_cells(want, zone),
            difference: 100.0 * change / f64::from(want.samples.max(1)),
            limit: two_cells(want.samples),
        });
    }
}

/// Compares the tilt points, which `validate` has found in the same order.
fn compare_tilt(id: &str, want: &[TiltPoint], got: &[TiltPoint], out: &mut Comparison) {
    for (e, a) in want.iter().zip(got) {
        let pose = format!("tilt[{}/{}]", e.azimuth_deg, e.tilt_deg);
        let cells = [
            ("on_stone", a.on_stone, e.on_stone),
            ("samples", a.samples, e.samples),
        ];
        let counts = cells.map(|(name, a, e)| (name, f64::from(a), f64::from(e), 0.0));
        let figures = [
            (
                "brilliance_pct",
                a.brilliance_pct,
                e.brilliance_pct,
                Kind::Energy,
            ),
            (
                "windowing_pct",
                a.windowing_pct,
                e.windowing_pct,
                Kind::Area,
            ),
            (
                "extinction_pct",
                a.extinction_pct,
                e.extinction_pct,
                Kind::Area,
            ),
        ]
        .map(|(name, a, b, kind)| (name, f64::from(a), f64::from(b), kind.limit(e.samples)));
        for (name, actual, expected, limit) in counts.into_iter().chain(figures) {
            out.deviations.push(Deviation {
                design: id.to_owned(),
                field: format!("{pose}.{name}"),
                actual,
                expected,
                difference: (actual - expected).abs(),
                limit,
            });
        }
    }
}
