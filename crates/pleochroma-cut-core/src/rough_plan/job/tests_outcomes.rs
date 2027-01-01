//! What a plan job answers when it holds no stone of its own: the locked stones and the reason.

use std::collections::BTreeMap;

use pleochroma_vault::model::{
    solid_extents::{SolidExtents, SolidExtentsSource, StoredSolidExtents},
    solid_hull::SolidHull,
};

use super::{
    run::run_job_with,
    tests::{MemoryStore, SilentHooks, StopHooks, block_job, box_designs, corner_lock, locked_job},
    *,
};
use crate::{
    crystal_axis::{CrystalOrientation, OrientationRule, OrientationRuleKind, RuleStrength},
    rough_plan::{
        PlanHooks, PlanProgress,
        orientation::{RuleChoice, RuleSetting},
    },
};

/// Hooks of a plan whose time limit has passed.
struct TimeUp;

impl PlanHooks for TimeUp {
    fn event(&self, _event: PlanProgress) -> bool {
        false
    }

    fn should_stop(&self) -> bool {
        true
    }

    fn time_stopped(&self) -> bool {
        true
    }

    fn lane_spawn_failed(&self) -> bool {
        false
    }
}

/// One job, its hooks, the search's answer, the reason and `(designs, excluded)`.
type Row = (
    PlanJob,
    &'static dyn PlanHooks,
    Option<Vec<RoughLayout>>,
    Option<LockedOnly>,
    (usize, usize),
);

fn rows() -> [Row; 8] {
    let mut one_slot = locked_job(vec![2, 3]);
    one_slot.settings.max_stones = 1;
    let mut one_design = locked_job(vec![2, 3]);
    one_design.settings.max_designs = 1;
    let nothing: Option<Vec<RoughLayout>> = Some(Vec::new());
    [
        (
            one_slot,
            &SilentHooks,
            nothing.clone(),
            Some(LockedOnly::SlotsUsed),
            (0, 0),
        ),
        (
            one_design,
            &SilentHooks,
            nothing.clone(),
            Some(LockedOnly::DesignsUsed),
            (0, 0),
        ),
        (
            locked_job(vec![9]),
            &SilentHooks,
            nothing.clone(),
            Some(LockedOnly::NoUsableDesign),
            (0, 1),
        ),
        (
            locked_job(vec![2, 3]),
            &SilentHooks,
            nothing.clone(),
            Some(LockedOnly::NothingElseFits),
            (2, 0),
        ),
        (
            locked_job(vec![2, 3]),
            &TimeUp,
            None,
            Some(LockedOnly::StoppedAtLimit),
            (2, 0),
        ),
        (locked_job(vec![2, 3]), &StopHooks, None, None, (2, 0)),
        (
            block_job(vec![2, 3]),
            &SilentHooks,
            nothing.clone(),
            None,
            (2, 0),
        ),
        (block_job(vec![9]), &SilentHooks, nothing, None, (0, 1)),
    ]
}

#[test]
fn a_job_that_holds_only_the_locked_stones_says_why() {
    let mut store = box_designs();
    // Design 9 has a measurement row that cannot be planned with.
    store.stored.insert(
        9,
        StoredSolidExtents {
            extents: store.stored[&1].extents,
            source: SolidExtentsSource::AngleTable,
        },
    );
    for (row, (job, hooks, fit, why, counts)) in (1..).zip(rows()) {
        let run = run_job_with(&job, &store, 1, hooks, &mut |_| fit.clone())
            .expect("the job answers");
        assert_eq!(run.locked_only, why, "row {row}");
        if why.is_some() {
            assert_eq!(run.layouts.len(), 1, "row {row}");
            assert_eq!(run.layouts[0].stones, vec![corner_lock()], "row {row}");
            assert!(run.layouts[0].cut_plan.slabs.is_empty(), "row {row}");
            assert_eq!(run.labels, [""], "row {row}");
        } else {
            assert!(run.layouts.is_empty(), "row {row}");
            assert!(run.labels.is_empty(), "row {row}");
        }
        assert_eq!(run.stopped, row == 5 || row == 6, "row {row}");
        assert_eq!((run.designs, run.skipped.excluded), counts, "row {row}");
    }
}

/// Three designs of one box shape, each with the hull of its eight corners.
fn triplet_boxes() -> MemoryStore {
    let corners: Vec<[f32; 3]> = [-2.0_f32, 2.0]
        .into_iter()
        .flat_map(|x| {
            [-1.5_f32, 1.5]
                .into_iter()
                .flat_map(move |y| [-3.0_f32, 3.0].into_iter().map(move |z| [x, y, z]))
        })
        .collect();
    let row = StoredSolidExtents {
        extents: Some(SolidExtents {
            width_caliper: 4.0,
            length_caliper: 6.0,
            width_axis: 4.0,
            length_axis: 6.0,
            height: 3.0,
            volume: 72.0,
        }),
        source: SolidExtentsSource::DesignFile,
    };
    MemoryStore {
        stored: (1..=3).map(|id| (id, row)).collect(),
        hulls: (1..=3)
            .map(|id| {
                (
                    id,
                    SolidHull {
                        vertices: corners.clone(),
                    },
                )
            })
            .collect(),
        materials: BTreeMap::new(),
    }
}

/// The rule of each outline is the one of its own design: two designs of one shape are twins only
/// under one rule.
#[test]
fn twins_with_different_rules_keep_their_own_outlines_in_a_job() {
    let store = triplet_boxes();
    let own = RuleChoice::Set(OrientationRule {
        kind: OrientationRuleKind::TableAcross,
        tolerance_deg: 10.0,
        strength: RuleStrength::Required,
    });
    for (second, expected) in [(own, vec![1, 2]), (RuleChoice::Ignore, vec![1])] {
        let mut job = block_job(vec![1, 2, 3]);
        job.model.orientation = Some(CrystalOrientation::from_angles(0.0, 0.0, None));
        job.material_name = "Sapphire".to_owned();
        job.overrides.plan.choice = RuleChoice::Ignore;
        job.overrides.set_design(
            2,
            RuleSetting {
                choice: second,
                ..RuleSetting::default()
            },
        );
        let mut seen: Vec<i64> = Vec::new();
        let run = run_job_with(&job, &store, 1, &SilentHooks, &mut |input| {
            seen = input.hulls.iter().map(|hull| hull.entry_id).collect();
            Some(Vec::new())
        })
        .expect("the job answers");
        assert_eq!(seen, expected, "{second:?}");
        assert_eq!(run.skipped.no_outline, 0, "{second:?}");
    }
}
