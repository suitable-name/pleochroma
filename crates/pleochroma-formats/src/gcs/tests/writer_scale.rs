//! The `.gcs` writer's per-tier row lookup and its facet budget.

use super::octagon_schedule;
use crate::{
    asc::{AscSchedule, AscTier},
    gcs::{
        GcsWriteError, parse_gcs, to_gcs_string,
        write::{FacetRow, WriteObserver, tier_run, write_gcs},
    },
    native::design::RiRangeChoice,
};

/// The writer's work, counted where it is done.
#[derive(Default)]
struct Counted {
    planes: usize,
    clips: usize,
    row_probes: usize,
}

impl WriteObserver for Counted {
    fn plane(&mut self) {
        self.planes += 1;
    }

    fn clip(&mut self) {
        self.clips += 1;
    }

    fn row_probe(&mut self) {
        self.row_probes += 1;
    }
}

/// Writes `schedule` with a budget of `limit` facets, counting the work.
fn counted_write(schedule: &AscSchedule, limit: usize) -> (Result<String, GcsWriteError>, Counted) {
    let mut work = Counted::default();
    let text = write_gcs(schedule, &[], RiRangeChoice::Off, limit, &mut work);
    (text, work)
}

/// A redundant crown tier at `teeth`.
fn outer_tier(k: u32, teeth: Vec<f64>) -> AscTier {
    AscTier::new(
        f64::from(k).mul_add(0.01, 20.0),
        2.0,
        format!("R{k}"),
        teeth,
    )
}

fn row(tier_index: usize) -> FacetRow {
    FacetRow {
        tier_index,
        normal: [0.0, 0.0, 1.0],
        index_angle: 0.0,
        mast: 1.0,
    }
}

/// `write_tiers` takes each tier's rows as the next run after the previous tier, so the
/// lookup reads only that run: it starts at the given row, stops at the first row of another
/// tier, and is empty for a tier with no rows (a scan from row 0 would find the earlier rows).
#[test]
fn the_row_lookup_reads_only_the_run_that_starts_at_the_cursor() {
    let rows = [row(0), row(0), row(2), row(2), row(2), row(3)];
    let run = |start, tier| tier_run(&rows, start, tier, &mut ());
    assert_eq!(run(0, 0), 0..2);
    assert_eq!(run(2, 1), 2..2, "tier 1 has no rows");
    assert_eq!(run(2, 2), 2..5);
    assert_eq!(run(5, 3), 5..6);
    assert_eq!(run(6, 4), 6..6, "a cursor at the end");
    assert_eq!(run(9, 4), 9..9, "a cursor past the end");
}

/// Inside the writer the row lookup reads each row once and, at each tier
/// boundary, the first row of the next tier. Fails when the writer scans all rows per tier
/// (`rows * tiers` probes) or looks rows up without this cursor (no probes).
#[test]
fn the_writer_reads_each_row_once_and_one_more_per_tier_boundary() {
    for extra in [3_u32, 300] {
        let mut schedule = octagon_schedule();
        for k in 0..extra {
            let count = [1_u32, 3, 5][usize::try_from(k % 3).expect("below 3")];
            let teeth = (1..=count).map(|j| f64::from(j * 7)).collect();
            schedule.tiers.push(outer_tier(k, teeth));
        }
        // The octagon: C1, G and P1 with 8 rows each, T with 1, and CU, which states no
        // index, with 1. Each three extra tiers add 1 + 3 + 5.
        let extra_rows = usize::try_from(extra / 3 * 9).expect("small");
        let rows = 26 + extra_rows;
        let tiers = 5 + usize::try_from(extra).expect("small");
        let (text, work) = counted_write(&schedule, 4096);
        assert_eq!(work.row_probes, rows + tiers - 1, "{extra} extra tiers");
        let design = parse_gcs(&text.expect("writable")).expect("parses");
        assert_eq!(design.tiers.len(), tiers);
        for (tier, source) in design.tiers.iter().zip(&schedule.tiers) {
            assert_eq!(tier.name, source.name);
            let expected: &[f64] = if source.indices.is_empty() {
                &[96.0]
            } else {
                &source.indices
            };
            assert_eq!(tier.facets.len(), expected.len(), "{}", tier.name);
            for (facet, &tooth) in tier.facets.iter().zip(expected) {
                assert!((facet.index(96) - tooth).abs() < 1e-9, "{}", tier.name);
            }
        }
    }
}

/// A design over the facet budget is refused before a plane is expanded or
/// clipped, and one at the budget keeps every facet. Fails without the guard, with a guard
/// that counts tiers (6 here) or one that leaves out the facet of an index-less tier.
#[test]
fn a_design_over_the_facet_budget_is_refused_before_any_work() {
    let mut schedule = octagon_schedule();
    schedule
        .tiers
        .push(outer_tier(0, (1..=10).map(|j| f64::from(j * 7)).collect()));
    let (text, work) = counted_write(&schedule, 35);
    assert_eq!(
        text,
        Err(GcsWriteError::TooManyFacets {
            facets: 36,
            limit: 35
        })
    );
    assert_eq!((work.planes, work.clips), (0, 0));
    for limit in [36, 37] {
        let (text, work) = counted_write(&schedule, limit);
        assert_eq!(work.planes, 36);
        assert!(work.clips > 0 && work.clips <= 36 * 35, "{}", work.clips);
        let design = parse_gcs(&text.expect("within the budget")).expect("parses");
        assert_eq!(design.facet_plane_count(), 36);
    }
    // The culet states no index and is one facet: 26 in the plain octagon.
    let (text, _) = counted_write(&octagon_schedule(), 25);
    assert_eq!(
        text,
        Err(GcsWriteError::TooManyFacets {
            facets: 26,
            limit: 25
        })
    );
    assert!(counted_write(&octagon_schedule(), 26).0.is_ok());
    // The public writer applies 4096: 26 of the octagon and 4071 here are one too many.
    let mut schedule = octagon_schedule();
    schedule.tiers.push(outer_tier(0, vec![7.0; 4071]));
    assert_eq!(
        to_gcs_string(&schedule),
        Err(GcsWriteError::TooManyFacets {
            facets: 4097,
            limit: 4096
        })
    );
}

/// A schedule of hundreds of tiers (most of them redundant planes, written as empty
/// facets) writes every tier once, in order, and reads back with the same tier count.
#[test]
fn hundreds_of_tiers_are_written_once_each_in_order() {
    let mut schedule = octagon_schedule();
    let base = schedule.tiers.len();
    for k in 0..400 {
        schedule.tiers.push(AscTier {
            angle_deg: f64::from(k).mul_add(0.01, 20.0),
            mast: 5.0,
            name: format!("R{k}"),
            indices: vec![f64::from(k % 96)],
            ..AscTier::default()
        });
    }
    let text = to_gcs_string(&schedule).expect("writable");
    assert_eq!(text.matches("<tier ").count(), base + 400);
    let names: Vec<&str> = text
        .lines()
        .filter(|l| l.trim_start().starts_with("<tier "))
        .filter_map(|l| l.split("name=\"").nth(1)?.split('"').next())
        .collect();
    assert_eq!(names.len(), base + 400);
    let expected: Vec<String> = schedule
        .tiers
        .iter()
        .map(|tier| tier.name.clone())
        .collect();
    assert_eq!(
        names, expected,
        "every tier is written once, in schedule order"
    );
    let design = parse_gcs(&text).expect("the writer's output parses");
    assert_eq!(design.tiers.len(), base + 400);
}
