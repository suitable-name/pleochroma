//! [`to_gcs_string`]: `.asc` cutting instructions as a Gem Cut Studio `.gcs` file.

use super::{
    frosting::{FROSTED_VALUE, GcsTierFrosting, frosting_of},
    polytope::{HalfSpace, MERGE_EPS, PolytopeError, polytope_faces},
    tier::normal_from_index_angle,
};
use crate::{
    asc::{AscSchedule, AscTier, DEFAULT_REFRACTIVE_INDEX},
    limits::{MAX_WRITTEN_FACETS, in_range},
    native::design::RiRangeChoice,
};
use std::{
    fmt::{self, Write as _},
    ops::Range,
};

/// Everything that can stop [`to_gcs_string`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum GcsWriteError {
    /// The schedule's gear has zero teeth, so no index maps to an angle.
    ZeroGear,
    /// The schedule has no tiers.
    NoTiers,
    /// A number is `NaN` or infinite.
    NonFinite {
        /// 0-based position of the tier in [`AscSchedule::tiers`], or `None` for a number
        /// of the whole design.
        tier_index: Option<usize>,
        /// Which number: `"angle"`, `"mast"`, `"index"`, `"gear index offset"`,
        /// `"depth"` or `"vertex"`.
        field: &'static str,
    },
    /// A number the file would hold is beyond 1e6 in magnitude, which the `.gcs` reader
    /// refuses.
    TooLarge {
        /// As for [`Self::NonFinite`].
        tier_index: Option<usize>,
        /// As for [`Self::NonFinite`], or `"refractive index"`, `"ri_min"` or `"ri_max"`.
        /// `"depth"` and `"vertex"` are measured after the stone is scaled to
        /// `max(|x|,|y|) = 1`.
        field: &'static str,
    },
    /// The design has more facet planes than the writer solves.
    TooManyFacets {
        /// Facet planes of the design: one per index of every tier, one for a tier without.
        facets: usize,
        /// The most that are written.
        limit: usize,
    },
    /// A tier's angle lies outside `-90..=90` degrees, so its side could not be told apart on
    /// re-import (`+95` would read back as `-85`).
    AngleOutOfRange {
        /// 0-based position of the tier in [`AscSchedule::tiers`].
        tier_index: usize,
    },
    /// The facet planes do not enclose a bounded stone (for example, no girdle).
    Unbounded,
    /// The facet planes have an empty or flat intersection.
    EmptySolid,
}

impl fmt::Display for GcsWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroGear => write!(f, "the index gear has zero teeth"),
            Self::NoTiers => write!(f, "the cutting instructions have no tiers"),
            Self::NonFinite {
                tier_index: Some(tier_index),
                field,
            } => write!(f, "tier #{tier_index}: the {field} is not a finite number"),
            Self::NonFinite {
                tier_index: None,
                field,
            } => write!(f, "the {field} is not a finite number"),
            Self::TooLarge {
                tier_index: Some(tier_index),
                field,
            } => write!(
                f,
                "tier #{tier_index}: the {field} would be beyond 1e6 in magnitude, which a .gcs \
                 file cannot state"
            ),
            Self::TooLarge {
                tier_index: None,
                field,
            } => write!(
                f,
                "the {field} is beyond 1e6 in magnitude, which a .gcs file cannot state"
            ),
            Self::TooManyFacets { facets, limit } => write!(
                f,
                "the design has {facets} facet planes; a .gcs file is written for at most {limit}"
            ),
            Self::AngleOutOfRange { tier_index } => {
                write!(
                    f,
                    "tier #{tier_index} has an angle outside -90..=90 degrees"
                )
            }
            Self::Unbounded => write!(f, "the facet planes do not enclose a bounded stone"),
            Self::EmptySolid => write!(f, "the facet planes enclose no volume"),
        }
    }
}

impl std::error::Error for GcsWriteError {}

/// Hears of the writer's work where it is done, so a test can count it.
pub(super) trait WriteObserver {
    /// A facet plane was expanded from a tier index.
    fn plane(&mut self) {}
    /// A face polygon was clipped by one half-space.
    fn clip(&mut self) {}
    /// The row lookup read the tier of one row.
    fn row_probe(&mut self) {}
}

/// Production writes observe nothing.
impl WriteObserver for () {}

/// [`GcsWriteError::NonFinite`] or [`GcsWriteError::TooLarge`] unless `value` is within the
/// bound the reader applies.
const fn require_in_range(
    tier_index: Option<usize>,
    field: &'static str,
    value: f64,
) -> Result<(), GcsWriteError> {
    if !value.is_finite() {
        Err(GcsWriteError::NonFinite { tier_index, field })
    } else if in_range(value) {
        Ok(())
    } else {
        Err(GcsWriteError::TooLarge { tier_index, field })
    }
}

/// Refuses a design with more than `limit` facet planes before any of them is expanded.
fn require_facet_budget(schedule: &AscSchedule, limit: usize) -> Result<(), GcsWriteError> {
    let facets = schedule
        .tiers
        .iter()
        .try_fold(0_usize, |sum, tier| {
            sum.checked_add(tier.indices.len().max(1))
        })
        .unwrap_or(usize::MAX);
    if facets > limit {
        return Err(GcsWriteError::TooManyFacets { facets, limit });
    }
    Ok(())
}

/// Refuses the numbers of the whole design that the file states as they are.
fn require_design_numbers(
    schedule: &AscSchedule,
    ri_range: RiRangeChoice,
) -> Result<(), GcsWriteError> {
    require_in_range(None, "gear index offset", schedule.gear_index_offset)?;
    // `NaN`, zero and below mean "none" and are written as the default.
    if schedule.refractive_index > 0.0 && !in_range(schedule.refractive_index) {
        return Err(GcsWriteError::TooLarge {
            tier_index: None,
            field: "refractive index",
        });
    }
    if let RiRangeChoice::Designer { low, high } = ri_range
        && low > 0.0
    {
        if !in_range(low) {
            return Err(GcsWriteError::TooLarge {
                tier_index: None,
                field: "ri_min",
            });
        }
        if high.is_some_and(|high| high >= low && !in_range(high)) {
            return Err(GcsWriteError::TooLarge {
                tier_index: None,
                field: "ri_max",
            });
        }
    }
    Ok(())
}

/// One facet plane to write.
pub(super) struct FacetRow {
    pub(super) tier_index: usize,
    pub(super) normal: [f64; 3],
    pub(super) index_angle: f64,
    pub(super) mast: f64,
}

/// The `.gcs` polar angle of an `.asc` tier: the crown angle as is, a pavilion
/// angle (including `-0` culet and `-90` girdle) as `180 + angle`.
fn gcs_angle(tier: &AscTier) -> f64 {
    if tier.angle_deg.is_sign_negative() {
        180.0 + tier.angle_deg
    } else {
        tier.angle_deg
    }
}

/// Every facet plane of `schedule`, tier by tier. A tier with no index gets one
/// facet at tooth 0, as `.asc` does.
///
/// The `.asc` tooth `i` becomes the Gem Cut Studio tooth
/// `t = sign(gear)·(i - offset)` (mod `|gear|`), the reading `GemCAD`'s own
/// `.gem` geometry uses (`phi = 90° - 360°·(i - offset)/gear`): a negative gear
/// reverses the direction, the offset shifts it. `index_angle = 360°·t/|gear|`.
fn facet_rows(
    schedule: &AscSchedule,
    teeth: f64,
    observer: &mut impl WriteObserver,
) -> Result<Vec<FacetRow>, GcsWriteError> {
    let direction = if schedule.gear_teeth < 0 { -1.0 } else { 1.0 };
    let offset = schedule.gear_index_offset;
    let mut rows = Vec::new();
    for (tier_index, tier) in schedule.tiers.iter().enumerate() {
        let angle = gcs_angle(tier);
        let mast = tier.mast.abs();
        let default_index = [teeth];
        let indices = if tier.indices.is_empty() {
            &default_index[..]
        } else {
            &tier.indices[..]
        };
        let at = Some(tier_index);
        require_in_range(at, "angle", angle)?;
        require_in_range(at, "mast", mast)?;
        for &index in indices {
            require_in_range(at, "index", index)?;
        }
        if !(-90.0..=90.0).contains(&tier.angle_deg) {
            return Err(GcsWriteError::AngleOutOfRange { tier_index });
        }
        for &index in indices {
            let tooth = (direction * (index - offset)).rem_euclid(teeth);
            let index_angle = (360.0 * tooth / teeth).rem_euclid(360.0);
            observer.plane();
            rows.push(FacetRow {
                tier_index,
                normal: normal_from_index_angle(angle, index_angle),
                index_angle,
                mast,
            });
        }
    }
    Ok(rows)
}

/// Gem Cut Studio's normalisation: scale `s` so `max(|x|,|y|) = 1` and the z
/// shift `z0` that centres the z-range on 0.
struct Frame {
    scale: f64,
    z_centre: f64,
}

impl Frame {
    fn fit(faces: &[Vec<[f64; 3]>]) -> Result<Self, GcsWriteError> {
        let points = faces.iter().flatten();
        let reach = points
            .clone()
            .map(|p| p[0].abs().max(p[1].abs()))
            .fold(0.0_f64, f64::max);
        let z_min = points.clone().map(|p| p[2]).fold(f64::INFINITY, f64::min);
        let z_max = points.map(|p| p[2]).fold(f64::NEG_INFINITY, f64::max);
        // The clipping counts points a hair outside a plane as inside, so a solid squeezed flat
        // keeps a z extent of rounding size: anything within the merge tolerance is flat.
        if reach <= 0.0 || !reach.is_finite() || z_max - z_min <= MERGE_EPS * reach {
            return Err(GcsWriteError::EmptySolid);
        }
        Ok(Self {
            scale: reach.recip(),
            z_centre: f64::midpoint(z_min, z_max),
        })
    }

    /// A plane `n·x = mast` in the normalised frame: `s·(mast - z0·nz)`.
    fn depth(&self, mast: f64, normal: [f64; 3]) -> f64 {
        self.scale * normal[2].mul_add(-self.z_centre, mast)
    }

    fn point(&self, p: [f64; 3]) -> [f64; 3] {
        [
            self.scale * p[0],
            self.scale * p[1],
            self.scale * (p[2] - self.z_centre),
        ]
    }
}

/// Escapes an attribute value: the five XML specials as named entities and every
/// non-printable or non-ASCII character as a numeric reference, so the output is
/// plain ASCII. A character XML 1.0 forbids even as a reference (a control character
/// other than tab, line feed and carriage return, and U+FFFE and U+FFFF) is written as
/// a space.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            ' '..='~' => out.push(c),
            '\t' | '\n' | '\r' => write!(out, "&#{};", u32::from(c)).unwrap_or_default(),
            '\u{0}'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}' => out.push(' '),
            _ => write!(out, "&#{};", u32::from(c)).unwrap_or_default(),
        }
    }
    out
}

/// Appends one CRLF-terminated line at `depth` levels of 4-space indentation, formatted
/// straight into `out` (no temporary `String` per line).
fn line(out: &mut String, depth: usize, args: fmt::Arguments<'_>) {
    for _ in 0..depth {
        out.push_str("    ");
    }
    // Writing to a `String` cannot fail.
    out.write_fmt(args).unwrap_or_default();
    out.push_str("\r\n");
}

/// A ` frosting="0.5"` attribute when `.0` is set, nothing otherwise.
struct FrostedAttr(bool);

impl fmt::Display for FrostedAttr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0 {
            write!(f, " frosting=\"{FROSTED_VALUE}\"")
        } else {
            Ok(())
        }
    }
}

/// The `<info>` element from the schedule's headers and footnotes: H1 → `title`,
/// H2 → `header2`, the rest joined by `"; "` → `header3`; F1..F3 → `footer1..3`,
/// the rest joined → `footer4`.
///
/// `ri_range` adds `ri_min` and `ri_max` for [`RiRangeChoice::Designer`] only: an estimate
/// is Pleochroma's own tracing and never goes into a file another program reads.
fn info_line(schedule: &AscSchedule, ri_range: RiRangeChoice) -> String {
    let joined = |items: &[String]| Some(items.join("; ")).filter(|s| !s.is_empty());
    let headers = &schedule.headers;
    let footnotes = &schedule.footnotes;
    let (ri_min, ri_max) = match ri_range {
        // The reader takes a low end only above 0 and a high end only from the low end up, so
        // anything else would come back as a different range.
        RiRangeChoice::Designer { low, high } if low.is_finite() && low > 0.0 => (
            Some(low.to_string()),
            high.filter(|high| high.is_finite() && *high >= low)
                .map(|high| high.to_string()),
        ),
        _ => (None, None),
    };
    let fields = [
        ("title", Some(headers.first().cloned().unwrap_or_default())),
        ("header2", headers.get(1).cloned()),
        ("header3", joined(headers.get(2..).unwrap_or_default())),
        ("ri_min", ri_min),
        ("ri_max", ri_max),
        ("footer1", footnotes.first().cloned()),
        ("footer2", footnotes.get(1).cloned()),
        ("footer3", footnotes.get(2).cloned()),
        ("footer4", joined(footnotes.get(3..).unwrap_or_default())),
    ];
    let mut text = String::from("<info");
    for (key, value) in fields {
        if let Some(value) = value {
            text.push(' ');
            text.push_str(key);
            text.push_str("=\"");
            text.push_str(&escape(&value));
            text.push('"');
        }
    }
    text.push_str("/>");
    text
}

/// The run of rows of `tier_index` that starts at `start`. `facet_rows` emits the rows tier
/// by tier, so a tier's rows are contiguous and the scan reads only that run (an empty run at
/// `start` for a tier with no rows), never the rows before it.
pub(super) fn tier_run(
    rows: &[FacetRow],
    start: usize,
    tier_index: usize,
    observer: &mut impl WriteObserver,
) -> Range<usize> {
    let len = rows
        .get(start..)
        .unwrap_or_default()
        .iter()
        .take_while(|row| {
            observer.row_probe();
            row.tier_index == tier_index
        })
        .count();
    start..start + len
}

/// Appends the `<tier>` blocks.
///
/// A tier named as a whole in `frosting` gets the tier-level `frosting` attribute (GCS 1.1's
/// "Frosted" toggle). Facet slots named there get the facet-level attribute. Other tiers get
/// no `frosting` attribute.
fn write_tiers(
    out: &mut String,
    schedule: &AscSchedule,
    rows: &[FacetRow],
    faces: &[Vec<[f64; 3]>],
    frame: &Frame,
    frosting: &[(usize, GcsTierFrosting)],
    observer: &mut impl WriteObserver,
) -> Result<(), GcsWriteError> {
    let mut next_row = 0usize;
    for (tier_index, tier) in schedule.tiers.iter().enumerate() {
        let run = tier_run(rows, next_row, tier_index, observer);
        let (first_row, last_row) = (run.start, run.end);
        next_row = last_row;
        let depth = rows
            .get(run)
            .and_then(<[FacetRow]>::first)
            .map_or(0.0, |row| frame.depth(row.mast, row.normal));
        require_in_range(Some(tier_index), "depth", depth)?;
        let how = frosting_of(frosting, tier_index);
        let tier_frosting = FrostedAttr(matches!(how, Some(GcsTierFrosting::Whole)));
        line(
            out,
            1,
            format_args!(
                "<tier angle=\"{}\" depth=\"{depth}\" name=\"{}\" instructions=\"{}\" visible=\"true\" guide=\"false\"{tier_frosting}>",
                gcs_angle(tier),
                escape(&tier.name),
                escape(&tier.notes),
            ),
        );
        for (slot, k) in (first_row..last_row).enumerate() {
            let [nx, ny, nz] = rows[k].normal;
            let facet_frosting = FrostedAttr(
                matches!(how, Some(GcsTierFrosting::Facets(slots)) if slots.contains(&slot)),
            );
            line(
                out,
                2,
                format_args!(
                    "<facet nx=\"{nx}\" ny=\"{ny}\" nz=\"{nz}\" index_angle=\"{}\"{facet_frosting}>",
                    rows[k].index_angle
                ),
            );
            for &p in &faces[k] {
                let [x, y, z] = frame.point(p);
                for coordinate in [x, y, z] {
                    require_in_range(Some(tier_index), "vertex", coordinate)?;
                }
                line(
                    out,
                    3,
                    format_args!("<vertex x=\"{x}\" y=\"{y}\" z=\"{z}\"/>"),
                );
            }
            line(out, 2, format_args!("</facet>"));
        }
        line(out, 1, format_args!("</tier>"));
    }
    Ok(())
}

/// Writes `schedule` as a Gem Cut Studio `.gcs` file.
///
/// The `.asc` tooth is written as `index_angle` on both sides, so a crown facet and a
/// pavilion facet of one tooth sit at mirrored azimuths. `GemCAD`'s `.gem` planes put
/// them at the same azimuth (see the `gem` module). The readings agree when every
/// tier's teeth are mirrored about tooth 0, as in every corpus file, and differ
/// otherwise. The side rule is the manual's: "pav vs crown has opposite index
/// ordering" (p. 59).
///
/// Format per the Gem Cut Studio User's Manual v1.1.0 pp. 58-61; conventions per
/// the files Gem Cut Studio 1.1 writes.
///
/// The output has `version="1000"`, CRLF line endings, no XML declaration and only
/// ASCII (anything else as `&#N;`). Geometry is solved here: every facet polygon is
/// a face of the convex polytope `∩ {n_k·x <= |mast_k|}`, and the stone is then
/// normalised as GCS does (scaled so `max(|x|,|y|) = 1`, z-range centred on 0), with
/// each tier's `depth` in that frame. `index_angle` follows the side rule (crown
/// `90° + phi`, pavilion and girdle `270° - phi`), and a negative gear or a gear
/// offset is folded into the tooth as `GemCAD`'s `.gem` geometry does.
///
/// `<index>` gets `base="0"`, `symmetry` = the schedule's symmetry order (at least 1)
/// and `mirror="0"` (UI state only); `<render>` the schedule's refractive index (1.54
/// when it has none) with the manual's example defaults; `<info>` the headers and
/// footnotes.
///
/// Every plane of the schedule is written as a `<facet>`. A plane that does not bound the stone
/// (a redundant plane) is written with no `<vertex>` children, so the file keeps the facet count
/// of the design.
///
/// # Errors
///
/// [`GcsWriteError`] for a zero gear, no tiers, more than 4096 facet planes, a non-finite
/// value, a number the file would hold beyond 1e6 in magnitude (the refractive index, and the
/// depths and vertices of the scaled stone, included), a tier angle outside `-90..=90`
/// degrees, or planes that do not enclose a bounded, non-empty stone.
pub fn to_gcs_string(schedule: &AscSchedule) -> Result<String, GcsWriteError> {
    to_gcs_string_with_frosting(schedule, &[])
}

/// [`to_gcs_string`] for a design that has frosted tiers or facets.
///
/// `frosting` (what [`super::gcs_frosting`] reads, by tier position and facet slot) is written
/// as Gem Cut Studio's `frosting` attributes, `0.5` as GCS 1.1 writes it. `.asc` has no
/// notation for frosting, so the schedule itself cannot carry it; a position past the
/// schedule's tiers or a slot past a tier's facets names nothing and is ignored.
///
/// With an empty `frosting` the text is exactly [`to_gcs_string`]'s.
///
/// # Errors
///
/// The same as [`to_gcs_string`].
pub fn to_gcs_string_with_frosting(
    schedule: &AscSchedule,
    frosting: &[(usize, GcsTierFrosting)],
) -> Result<String, GcsWriteError> {
    to_gcs_string_with_ri_range(schedule, frosting, RiRangeChoice::Off)
}

/// [`to_gcs_string_with_frosting`] for a design whose designer stated a refractive-index range.
///
/// Only [`RiRangeChoice::Designer`] is written, as the `<info>` attributes `ri_min` and (when
/// stated) `ri_max`. `Off` and `Estimate` write nothing: an estimate is never put into a `.gcs`.
/// With `Off` the text is exactly [`to_gcs_string_with_frosting`]'s.
///
/// # Errors
///
/// The same as [`to_gcs_string`].
pub fn to_gcs_string_with_ri_range(
    schedule: &AscSchedule,
    frosting: &[(usize, GcsTierFrosting)],
    ri_range: RiRangeChoice,
) -> Result<String, GcsWriteError> {
    write_gcs(schedule, frosting, ri_range, MAX_WRITTEN_FACETS, &mut ())
}

/// [`to_gcs_string_with_ri_range`] with the facet budget and the work observer given.
pub(super) fn write_gcs(
    schedule: &AscSchedule,
    frosting: &[(usize, GcsTierFrosting)],
    ri_range: RiRangeChoice,
    facet_limit: usize,
    observer: &mut impl WriteObserver,
) -> Result<String, GcsWriteError> {
    let gear = schedule.gear_teeth_abs();
    if gear == 0 {
        return Err(GcsWriteError::ZeroGear);
    }
    if schedule.tiers.is_empty() {
        return Err(GcsWriteError::NoTiers);
    }
    require_facet_budget(schedule, facet_limit)?;
    require_design_numbers(schedule, ri_range)?;
    let rows = facet_rows(schedule, f64::from(gear), observer)?;
    let half_spaces: Vec<HalfSpace> = rows
        .iter()
        .map(|r| HalfSpace {
            normal: r.normal,
            offset: r.mast,
        })
        .collect();
    let faces = polytope_faces(&half_spaces, observer).map_err(|e| match e {
        PolytopeError::Unbounded => GcsWriteError::Unbounded,
        PolytopeError::Empty => GcsWriteError::EmptySolid,
    })?;
    let frame = Frame::fit(&faces)?;
    let refractive_index = Some(schedule.refractive_index)
        .filter(|ri| ri.is_finite() && *ri > 0.0)
        .unwrap_or(DEFAULT_REFRACTIVE_INDEX);

    let mut out = String::new();
    line(&mut out, 0, format_args!("<GemCutStudio version=\"1000\">"));
    line(
        &mut out,
        1,
        format_args!(
            "<index gear=\"{gear}\" base=\"0\" symmetry=\"{}\" mirror=\"0\"/>",
            schedule.symmetry_order.max(1)
        ),
    );
    write_tiers(
        &mut out, schedule, &rows, &faces, &frame, frosting, observer,
    )?;
    line(
        &mut out,
        1,
        format_args!(
            "<render material=\"(from file)\" refractive_index=\"{refractive_index}\" dispersion=\"0\" clarity=\"100\" density=\"1\" lighting_model=\"Random\">"
        ),
    );
    line(
        &mut out,
        2,
        format_args!("<color r=\"1\" g=\"1\" b=\"1\"/>"),
    );
    line(&mut out, 1, format_args!("</render>"));
    line(
        &mut out,
        1,
        format_args!("{}", info_line(schedule, ri_range)),
    );
    line(&mut out, 0, format_args!("</GemCutStudio>"));
    Ok(out)
}
