//! Forward validation and schedule export: [`vertex_meet_groups`] is the
//! reverse of the solve direction (given real masts, report which planes
//! actually meet where), and [`build_reconstructed_schedule`] writes a
//! solver's output back into an exportable `.asc` schedule. Grouped together
//! because both consume a solve's *result* rather than participating in
//! producing one.

use super::{MAX_PLANES, SolveStrategy, SolvedTier};
use crate::{
    geometry::{
        brep::GemPolyhedron,
        cuts::gear::{validate_gear, validate_index},
    },
    observation::{Observation, ObservationCoverage, ObservationReason, ObservationStatus},
};
use pleochroma_formats::asc::{AscSchedule, RECONSTRUCTED_MARKER, is_reconstruction_marker};

/// What a header carries that says it is not the first marker of the file.
const NOTE_PREFIX: &str = "MEET SOLVER ";
/// The start and the end of the coverage note an export writes.
const NOTE_HEAD: &str = "MeetPointSolver reconstruction, ";
const NOTE_TAIL: &str = " tiers. Verify before cutting.";
/// The start and the end of the header that labels one estimated tier.
const ESTIMATE_HEAD: &str = "MEET SOLVER tier ";
const ESTIMATE_TAIL: &str = " estimated (fit fallback)";

/// Whether `text` is a decimal count.
fn is_count(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// Whether `note` is a coverage note exactly as an export writes it.
fn is_coverage_note(note: &str) -> bool {
    note.strip_prefix(NOTE_HEAD)
        .and_then(|rest| rest.strip_suffix(NOTE_TAIL))
        .and_then(|rest| rest.split_once(" coverage "))
        .and_then(|(status, counts)| counts.split_once('/').map(|split| (status, split)))
        .is_some_and(|(status, (valid, total))| {
            matches!(status, "measured" | "estimated" | "unavailable")
                && is_count(valid)
                && is_count(total)
        })
}

/// Whether `line` is a header an earlier export wrote, as a whole line.
///
/// A user's header that only resembles one is not, and is kept.
fn is_generated_header(line: &str) -> bool {
    line.strip_prefix(RECONSTRUCTED_MARKER)
        .or_else(|| line.strip_prefix(NOTE_PREFIX))
        .is_some_and(is_coverage_note)
        || line
            .strip_prefix(ESTIMATE_HEAD)
            .and_then(|rest| rest.strip_suffix(ESTIMATE_TAIL))
            .is_some_and(is_count)
}

/// The geometric "meet structure" of an already-solved [`GemPolyhedron`].
///
/// For each vertex, the set of input plane indices that meet there -- derived
/// directly from the solid, independent of any textual meet instruction. The
/// forward-validation counterpart to
/// [`solve_meet_points`](super::solve_meet_points): given a schedule's real (or
/// hand-entered) masts, answers "which facets actually touch where", useful for
/// checking a hand-entered schedule (a facet expected to meet two neighbors
/// that doesn't share a vertex with them here is a real data-entry error).
#[must_use]
pub fn vertex_meet_groups(hull: &GemPolyhedron) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = vec![Vec::new(); hull.vertices.len()];
    for (plane_idx, poly) in hull.facet_polygons.iter().enumerate() {
        for &v in poly {
            groups[v as usize].push(plane_idx);
        }
    }
    groups
}

impl SolvedTier {
    /// Returns the solved mast with its geometric provenance. Legacy failed tiers carry an
    /// ignored numeric placeholder, and an estimated mast carries no vertex measurement.
    #[must_use]
    pub fn mast_observation(&self) -> Observation<f64> {
        let status = if self.strategy == SolveStrategy::Failed {
            ObservationStatus::Failed(ObservationReason::SolverFailed)
        } else if !self.mast.is_finite() {
            ObservationStatus::Failed(ObservationReason::NonFinite)
        } else if self.strategy == SolveStrategy::LeastSquaresFallback {
            ObservationStatus::Estimated(ObservationReason::FitFallback)
        } else {
            ObservationStatus::Measured
        };
        let value = match status {
            ObservationStatus::Measured | ObservationStatus::Estimated(_) => Some(self.mast),
            _ => None,
        };
        let valid = usize::from(status == ObservationStatus::Measured);
        Observation::new(value, ObservationCoverage::new(status, valid, 1))
    }
}

/// A tier whose mast cannot be exported to an ASC schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReconstructionError {
    /// Tier index in schedule order, absent for a schedule-level error.
    pub tier: Option<usize>,
    /// Why the solver had no usable mast.
    pub status: ObservationStatus,
}

impl std::fmt::Display for ReconstructionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(tier) = self.tier {
            write!(
                f,
                "tier {} cannot be reconstructed ({:?})",
                tier + 1,
                self.status
            )
        } else {
            write!(f, "the cutting instructions cannot be reconstructed ({:?})", self.status)
        }
    }
}

impl std::error::Error for ReconstructionError {}

/// Writes fully solved masts into a reconstructed ASC schedule.
///
/// # Errors
///
/// Rejects a mismatched row count or invalid tier, including a mast based on an estimate.
/// Use [`build_estimated_schedule`] to explicitly export usable estimates.
pub fn build_reconstructed_schedule(
    original: &AscSchedule,
    solved: &[SolvedTier],
) -> Result<AscSchedule, ReconstructionError> {
    reconstruct_schedule(original, solved, false)
}

/// Writes usable solved and estimated masts into a reconstructed ASC schedule.
/// Each estimate is labeled by one-based tier position in the exported headers.
///
/// # Errors
///
/// Rejects a mismatched row count, invalid tier or failed mast before publishing a schedule.
pub fn build_estimated_schedule(
    original: &AscSchedule,
    solved: &[SolvedTier],
) -> Result<AscSchedule, ReconstructionError> {
    reconstruct_schedule(original, solved, true)
}

fn reconstruct_schedule(
    original: &AscSchedule,
    solved: &[SolvedTier],
    allow_estimates: bool,
) -> Result<AscSchedule, ReconstructionError> {
    if original.tiers.len() != solved.len() {
        return Err(ReconstructionError {
            tier: None,
            status: ObservationStatus::Failed(ObservationReason::InvalidInput),
        });
    }

    validate_reconstruction(original)?;
    let mut masts = Vec::with_capacity(solved.len());
    let mut estimates = Vec::new();
    for (index, sol) in solved.iter().enumerate() {
        let observed = sol.mast_observation();
        let error = ReconstructionError {
            tier: Some(index),
            status: observed.coverage.status,
        };
        let mast = observed.value.ok_or(error)?;
        if !observed.coverage.is_measured() {
            if !allow_estimates {
                return Err(error);
            }
            estimates.push(format!("{ESTIMATE_HEAD}{}{ESTIMATE_TAIL}", index + 1));
        }
        masts.push(mast);
    }
    let mut out = original.clone();
    out.headers.retain(|line| !is_generated_header(line));
    for (tier, mast) in out.tiers.iter_mut().zip(masts) {
        tier.mast = mast;
    }

    let total = solved.len();
    let valid = total - estimates.len();
    let status = match (valid, total) {
        (_, 0) => "unavailable",
        _ if valid < total => "estimated",
        _ => "measured",
    };
    let note = format!("{NOTE_HEAD}{status} coverage {valid}/{total}{NOTE_TAIL}");
    if out
        .headers
        .first()
        .is_some_and(|header| is_reconstruction_marker(header))
    {
        out.headers.insert(1, format!("{NOTE_PREFIX}{note}"));
    } else {
        pleochroma_formats::asc::mark_reconstructed(&mut out, &note);
    }
    out.headers.extend(estimates);
    Ok(out)
}

fn validate_reconstruction(schedule: &AscSchedule) -> Result<(), ReconstructionError> {
    let invalid = ObservationStatus::Failed(ObservationReason::InvalidInput);
    if validate_gear(schedule.gear_teeth_abs()).is_err() {
        return Err(ReconstructionError {
            tier: None,
            status: invalid,
        });
    }
    let mut planes = 6usize;
    for (i, tier) in schedule.tiers.iter().enumerate() {
        planes = planes.saturating_add(tier.indices.len().max(1));
        let status =
            if !tier.angle_deg.is_finite() || tier.indices.iter().any(|index| !index.is_finite()) {
                ObservationStatus::Failed(ObservationReason::NonFinite)
            } else if planes > MAX_PLANES
                || tier
                    .indices
                    .iter()
                    .any(|&index| validate_index(index).is_err())
            {
                invalid
            } else {
                continue;
            };
        return Err(ReconstructionError {
            tier: Some(i),
            status,
        });
    }
    Ok(())
}

#[cfg(test)]
mod export_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertex_meet_groups_reports_at_least_three_planes_per_vertex() {
        let planes = crate::geometry::cuts::StandardGemCuts::standard_round_brilliant();
        let hull =
            GemPolyhedron::from_planes(planes).expect("standard round brilliant must reconstruct");
        let groups = vertex_meet_groups(&hull);
        assert_eq!(groups.len(), hull.vertices.len());
        for g in &groups {
            assert!(
                g.len() >= 3,
                "every vertex of a valid polyhedron must be formed by at least 3 planes, got {}",
                g.len()
            );
        }
    }

    #[test]
    fn build_reconstructed_schedule_marks_output_and_writes_solved_masts() {
        use pleochroma_formats::asc::{parse_asc, to_asc_string};

        let original = parse_asc(
            "GemCad 5.0\ng 4 0.0\ny 1 n\nI 1.72\nH Test\n\
             a 90.000000 1.0 0 1 2 3\n\
             a 0.000000 0.0 n T\n",
        )
        .expect("must parse");

        let solved = vec![
            SolvedTier {
                mast: 1.0,
                strategy: SolveStrategy::ScaleReference,
                detail: "given".into(),
            },
            SolvedTier {
                mast: 0.6,
                strategy: SolveStrategy::DependencyOrder,
                detail: "vertex incidence".into(),
            },
        ];

        let reconstructed =
            build_reconstructed_schedule(&original, &solved).expect("both masts are usable");
        assert!((reconstructed.tiers[0].mast - 1.0).abs() < 1e-9);
        assert!((reconstructed.tiers[1].mast - 0.6).abs() < 1e-9);
        assert!(reconstructed.headers[0].starts_with("RECONSTRUCTED"));

        // Must still round-trip through the .asc writer/reader.
        let text =
            to_asc_string(&reconstructed).expect("reconstructed schedule must itself serialize");
        let reparsed = parse_asc(&text).expect("reconstructed schedule must itself parse");
        assert_eq!(reparsed, reconstructed);
    }

    #[test]
    fn reconstruction_round_trips_zero_and_estimate_and_rejects_failure() {
        use pleochroma_formats::asc::{parse_asc, to_asc_string};

        let original = parse_asc("g 4 0.0\ny 1 n\nI 1.72\na 0.0 0.0 n T\n").expect("schedule");
        let zero = SolvedTier::given(0.0);
        let reconstructed = build_reconstructed_schedule(&original, std::slice::from_ref(&zero))
            .expect("zero is a usable mast");
        assert_eq!(reconstructed.tiers[0].mast.to_bits(), 0.0_f64.to_bits());
        assert!(
            reconstructed
                .headers
                .iter()
                .any(|line| line.contains("measured coverage 1/1"))
        );
        let estimate = SolvedTier {
            strategy: SolveStrategy::LeastSquaresFallback,
            ..zero.clone()
        };
        let refused = build_reconstructed_schedule(&original, std::slice::from_ref(&estimate))
            .expect_err("strict reconstruction refuses estimates");
        assert_eq!(
            refused.status,
            ObservationStatus::Estimated(ObservationReason::FitFallback)
        );
        let reconstructed = build_estimated_schedule(&original, &[estimate])
            .expect("explicitly requested estimates may be exported");
        let exported = to_asc_string(&reconstructed).expect("serializes");
        let reparsed = parse_asc(&exported).expect("parses");
        assert!(
            reparsed
                .headers
                .iter()
                .any(|line| line.contains("estimated coverage 0/1"))
        );
        assert!(
            reparsed
                .headers
                .iter()
                .any(|line| line.contains("tier 1 estimated (fit fallback)"))
        );
        assert_eq!(
            build_reconstructed_schedule(
                &original,
                &[SolvedTier {
                    strategy: SolveStrategy::Failed,
                    ..zero.clone()
                }]
            )
            .expect_err("finite placeholder must not export")
            .status,
            ObservationStatus::Failed(ObservationReason::SolverFailed),
        );
        assert_eq!(
            build_reconstructed_schedule(
                &original,
                &[SolvedTier {
                    mast: f64::NAN,
                    ..zero
                }]
            )
            .expect_err("nonfinite mast must not export")
            .status,
            ObservationStatus::Failed(ObservationReason::NonFinite),
        );
    }

    #[test]
    fn both_exports_reject_invalid_geometry_or_placeholder_masts_in_mixed_rows() {
        use super::super::{MeetConstraint, meet_tier_inputs_from_asc, solve_meet_points};
        use pleochroma_formats::asc::{parse_asc, to_asc_string};

        type Export = fn(&AscSchedule, &[SolvedTier]) -> Result<AscSchedule, ReconstructionError>;

        let original = parse_asc(
            "g 4 0.0\ny 1 n\nI 1.72\na 90.0 1.0 0 1 2 3\na 45.0 0.0 0.5\na 0.0 0.0 n T\n",
        )
        .expect("three-tier schedule");
        let mut solved = [
            SolvedTier::given(1.0),
            SolvedTier {
                mast: 0.5,
                strategy: SolveStrategy::LeastSquaresFallback,
                detail: String::new(),
            },
            SolvedTier::given(0.6),
        ];
        let estimated = build_estimated_schedule(&original, &solved).expect("mixed estimate path");
        let parsed =
            parse_asc(&to_asc_string(&estimated).expect("serializes")).expect("round trip");
        assert_eq!(
            parsed
                .headers
                .iter()
                .filter(|header| header.contains("estimated (fit fallback)"))
                .count(),
            1
        );
        assert!(
            parsed
                .headers
                .iter()
                .any(|header| header.contains("tier 2 estimated (fit fallback)"))
        );
        assert!(
            parsed
                .headers
                .iter()
                .any(|header| header.contains("estimated coverage 2/3"))
        );
        assert!(build_reconstructed_schedule(&original, &solved).is_err());
        solved[1].strategy = SolveStrategy::DependencyOrder;
        let rebuilt =
            build_reconstructed_schedule(&parsed, &solved).expect("all masts now measured");
        assert!(
            rebuilt
                .headers
                .iter()
                .any(|header| header.contains("measured coverage 3/3"))
        );
        assert!(
            !rebuilt
                .headers
                .iter()
                .any(|header| header.contains("estimated"))
        );

        let mut inputs = meet_tier_inputs_from_asc(&original);
        inputs[0].constraint = MeetConstraint::ScaleReference(1.0);
        inputs[1].constraint = MeetConstraint::ScaleReference(f64::INFINITY);
        inputs[2].constraint = MeetConstraint::ScaleReference(0.6);
        let refused = solve_meet_points(4, &inputs);
        assert_eq!(refused[0].mast.to_bits(), 1.0_f64.to_bits());
        assert_eq!(refused[2].mast.to_bits(), 0.6_f64.to_bits());
        assert!(refused[1].mast.is_finite() && refused[1].mast_observation().value.is_none());

        for export in [
            build_reconstructed_schedule as Export,
            build_estimated_schedule,
        ] {
            for invalid in [f64::INFINITY, f64::NAN] {
                solved[1].mast = invalid;
                assert_eq!(
                    export(&original, &solved).unwrap_err().status,
                    ObservationStatus::Failed(ObservationReason::NonFinite),
                );
            }
            assert_eq!(export(&original, &refused).unwrap_err().tier, Some(1));
            solved[1].mast = 0.5;
            let mut invalid_angle = original.clone();
            invalid_angle.tiers[1].angle_deg = f64::NAN;
            assert_eq!(export(&invalid_angle, &solved).unwrap_err().tier, Some(1));
            let mut capped = original.clone();
            capped.tiers[0].indices = vec![0.0; MAX_PLANES];
            assert_eq!(export(&capped, &solved).unwrap_err().tier, Some(0));
        }

        let mut unsupplied_tier = inputs.remove(1);
        unsupplied_tier.constraint = MeetConstraint::MeetExisting;
        let unsupplied = solve_meet_points(4, &[unsupplied_tier]);
        assert_eq!(unsupplied[0].strategy, SolveStrategy::Failed);
        assert!(unsupplied[0].mast_observation().value.is_none());
    }

    #[test]
    fn coverage_survives_existing_reconstruction_markers_and_repeated_export() {
        use pleochroma_formats::asc::{parse_asc, to_asc_string};

        let original = parse_asc(
            "g 4 0.0\ny 1 n\nI 1.72\nH RECONSTRUCTED hand measured\nH Original notes\na 0.0 0.0 n T\n",
        ).expect("already marked schedule");
        let estimated = SolvedTier {
            mast: 0.5,
            strategy: SolveStrategy::LeastSquaresFallback,
            detail: String::new(),
        };
        let first = build_estimated_schedule(&original, &[estimated]).expect("estimate export");
        let text = to_asc_string(&first).expect("serializes");
        let parsed = parse_asc(&text).expect("reparses");
        assert_eq!(parsed.headers[0], "RECONSTRUCTED hand measured");
        assert!(
            parsed
                .headers
                .iter()
                .any(|header| header.contains("estimated coverage 0/1"))
        );
        let measured = build_reconstructed_schedule(&parsed, &[SolvedTier::given(0.6)])
            .expect("measured replacement");
        assert_eq!(measured.headers[0], "RECONSTRUCTED hand measured");
        assert!(
            measured
                .headers
                .iter()
                .any(|header| header == "Original notes")
        );
        assert!(
            measured
                .headers
                .iter()
                .any(|header| header.contains("measured coverage 1/1"))
        );
        assert!(
            !measured
                .headers
                .iter()
                .any(|header| header.contains("estimated"))
        );
    }

    #[test]
    fn both_exports_reject_missing_and_excess_rows() {
        let original = pleochroma_formats::asc::parse_asc(
            "GemCad 5.0\ng 4 0.0\ny 1 n\nI 1.72\nH Test\na 90.000000 1.0 0 1 2 3\n",
        )
        .expect("must parse");
        let two = [SolvedTier::given(1.0), SolvedTier::given(0.5)];
        for rows in [&[][..], &two[..]] {
            let expected = ReconstructionError {
                tier: None,
                status: ObservationStatus::Failed(ObservationReason::InvalidInput),
            };
            assert_eq!(build_reconstructed_schedule(&original, rows), Err(expected));
            assert_eq!(build_estimated_schedule(&original, rows), Err(expected));
        }
    }
}
