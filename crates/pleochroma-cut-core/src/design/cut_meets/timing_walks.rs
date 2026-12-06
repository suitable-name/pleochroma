//! Timing tool for the walk over the stone cut so far, which `cut_meets`, `snap_depths_to_meets`,
//! `meet_targets`, `reanchor_meets`, `pick_corners` and `meet_pick_states` each make on their own.
//!
//! It is ignored by default; run it with
//!
//! ```text
//! cargo test -p pleochroma-cut-core --release --lib -- --ignored timing_cut_walk_sequences --nocapture
//! ```
//!
//! On the standard round brilliant (8 tiers) and on the 103-tier "`CrackOtto`-Step" design, both
//! with every tier pinned to its own depth (the way the editor opens a bare `.asc` file) and with
//! one stored pick, it prints the time of one walk, of each call, and of the sequences of calls
//! the cutting sheet and the editor make, with how many walks each sequence builds and what share
//! of its time one shared walk would save.

use super::{CutWalk, DEFAULT_SNAP_MAX_MOVE_FRACTION, MeetTarget};
use crate::{
    design::{
        ConstraintTier, Design, ScheduleMeta, TierRef,
        timing_support::{self, mean_ms},
    },
    preform::PreformSpec,
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_vault::test_designs::{self, TestDesign};
use std::{collections::BTreeSet, hint::black_box};

/// The `.asc` text of the 103-tier design of the optimizer's cost probe, from the design library
/// (`pleochroma_vault::test_designs`); `None` when the library or the design is missing.
fn crackotto_step() -> Option<String> {
    test_designs::asc(TestDesign::CrackOttoStep)
}
/// How many of the last tiers in cutting order are tried for a stored pick.
const PICK_TRIES: usize = 12;
/// How many corners of one tier are tried for a stored pick.
const CORNER_TRIES: usize = 3;
/// The change of one angle, in degrees, that the re-anchor works on.
const ANGLE_CHANGE_DEG: f64 = 0.3;

/// One design with everything the calls need, built once.
struct Case {
    /// The name printed on every line.
    name: &'static str,
    /// The design, with one stored pick when one could be made.
    design: Design,
    /// Its solve.
    solved: Vec<SolvedTier>,
    /// The finished stone's size.
    size: f64,
    /// The tier that carries the stored pick.
    picked: Option<usize>,
    /// The meet targets of `design`, as a retarget records them before it changes an angle.
    targets: Vec<MeetTarget>,
    /// `design` with one angle changed, and its solve: what the re-anchor works on.
    changed: Option<(Design, Vec<SolvedTier>)>,
}

/// One public call that walks the stone.
type Call = fn(&Case);

/// A call with its printed name.
struct CallSpec {
    name: &'static str,
    run: Call,
    /// Whether the call clones the design first, so its clone is taken off the time.
    clones: bool,
}

/// The calls, as the editor makes them.
const CALLS: [CallSpec; 7] = [
    CallSpec {
        name: "cut_meets",
        run: run_cut_meets,
        clones: false,
    },
    CallSpec {
        name: "snap",
        run: run_snap,
        clones: true,
    },
    CallSpec {
        name: "meet_targets",
        run: run_meet_targets,
        clones: false,
    },
    CallSpec {
        name: "reanchor",
        run: run_reanchor,
        clones: true,
    },
    CallSpec {
        name: "pick_corners",
        run: run_pick_corners,
        clones: false,
    },
    CallSpec {
        name: "pick_states",
        run: run_pick_states,
        clones: false,
    },
    CallSpec {
        name: "sheet",
        run: run_sheet,
        clones: false,
    },
];

/// The calls one action makes, by [`CallSpec::name`].
struct Sequence {
    name: &'static str,
    members: &'static [&'static str],
}

/// The actions: the cutting sheet's build (`cutting_sheet/build.rs` works out `cut_meets` when a
/// tier prints a placement); an editor refresh (the sheet, then the verdict's gather
/// (`verdict/gather.rs`: `cut_meets`, then `meet_pick_states`) and the pick panel's corners); the
/// verdict's snap fix (`verdict/snap.rs`: `cut_meets`, then the snap); a retarget that keeps the
/// meets (`retarget/keep_meets.rs`: the targets of the original, the re-anchor, the check).
const SEQUENCES: [Sequence; 4] = [
    Sequence {
        name: "sheet_build",
        members: &["sheet"],
    },
    Sequence {
        name: "editor_refresh",
        members: &["sheet", "cut_meets", "pick_states", "pick_corners"],
    },
    Sequence {
        name: "snap_fix",
        members: &["cut_meets", "snap"],
    },
    Sequence {
        name: "retarget",
        members: &["meet_targets", "reanchor", "cut_meets"],
    },
];

/// What one call cost and built.
struct Stat {
    name: &'static str,
    ms: f64,
    reps: u32,
    walks: usize,
    /// The cutting position of each solid the call built.
    positions: Vec<usize>,
}

/// The time of the parts of a walk.
struct Basics {
    /// One `CutWalk::new`.
    new_ms: f64,
    /// One solid for every tier cut after the first.
    all_solids_ms: f64,
    /// How many solids that is.
    solids: usize,
    /// The mean time of one solid.
    per_solid_ms: f64,
}

fn run_cut_meets(case: &Case) {
    let _ = black_box(case.design.cut_meets(&case.solved));
}

fn run_snap(case: &Case) {
    let mut design = case.design.clone();
    let max_move = DEFAULT_SNAP_MAX_MOVE_FRACTION * case.size;
    let _ = black_box(design.snap_depths_to_meets(&case.solved, max_move));
}

fn run_meet_targets(case: &Case) {
    let _ = black_box(case.design.meet_targets(&case.solved));
}

fn run_reanchor(case: &Case) {
    let (design, solved) = case
        .changed
        .as_ref()
        .map_or((&case.design, &case.solved), |(design, solved)| {
            (design, solved)
        });
    let mut design = design.clone();
    let _ = black_box(design.reanchor_meets(&case.targets, solved));
}

fn run_pick_corners(case: &Case) {
    if let Some(tier) = case.picked {
        let _ = black_box(case.design.pick_corners(&case.solved, tier));
    }
}

fn run_pick_states(case: &Case) {
    let _ = black_box(case.design.meet_pick_states(&case.solved));
}

fn run_sheet(case: &Case) {
    let _ = black_box(
        case.design
            .try_cutting_sheet(&case.solved)
            .expect("the solve has one entry per tier"),
    );
}

fn run_clone(case: &Case) {
    let _ = black_box(case.design.clone());
}

/// The standard round brilliant, every tier pinned.
fn brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// The 103-tier design as a bare `.asc` file opens in the editor: every tier pinned. `None`
/// without the design.
fn large_pinned() -> Option<Design> {
    let text = crackotto_step()?;
    let schedule = pleochroma_formats::asc::parse_asc(&text).expect("the fixture parses");
    Some(Design::from_asc_schedule(
        PreformSpec::block(2.0, 1.0, 2.0),
        &schedule,
    ))
}

/// The last `count` flat tiers in cutting order, last first.
fn late_tiers(design: &Design, count: usize) -> Vec<usize> {
    design
        .cutting_order()
        .into_iter()
        .rev()
        .filter_map(|tier_ref| match tier_ref {
            TierRef::Flat(tier) => Some(tier),
            TierRef::Concave(_) => None,
        })
        .take(count)
        .collect()
}

/// Stores a pick on the first of `candidates` that takes one, and solves again. The tier it
/// stored it on, when there is one.
fn add_pick(
    design: &mut Design,
    solved: &mut Vec<SolvedTier>,
    candidates: &[usize],
) -> Option<usize> {
    for &tier in candidates {
        if design.meet_pick_blocked(tier).is_some() {
            continue;
        }
        let Some(corners) = design.pick_corners(solved.as_slice(), tier) else {
            continue;
        };
        for corner in corners.into_iter().take(CORNER_TRIES) {
            let Some(edit) = design.meet_pick_edit(tier, &corner) else {
                continue;
            };
            let mut trial = design.clone();
            if trial.apply_edit(edit).is_err() {
                continue;
            }
            let Ok(fresh) = trial.solve() else {
                continue;
            };
            *design = trial;
            *solved = fresh;
            return Some(tier);
        }
    }
    None
}

/// `design` with the angle of its first tier that has a slanted facet changed, and its solve.
fn changed_copy(design: &Design) -> Option<(Design, Vec<SolvedTier>)> {
    let tier = design
        .tiers
        .iter()
        .position(|tier| (5.0..80.0).contains(&tier.angle_deg.abs()) && !tier.indices.is_empty())?;
    let mut edited = design.clone();
    edited.tiers.get_mut(tier)?.angle_deg += ANGLE_CHANGE_DEG;
    let solved = edited.solve().ok()?;
    Some((edited, solved))
}

/// The case for `design`; `None` when it does not solve or its stone does not close.
fn build_case(name: &'static str, mut design: Design) -> Option<Case> {
    let mut solved = design.solve().ok()?;
    design.cut_meets(&solved)?;
    let candidates = late_tiers(&design, PICK_TRIES);
    let picked = add_pick(&mut design, &mut solved, &candidates);
    let size = design.cut_meets(&solved)?.size;
    let targets = design.meet_targets(&solved)?;
    let changed = changed_copy(&design).filter(|(edited, edited_solved)| {
        edited
            .clone()
            .reanchor_meets(&targets, edited_solved)
            .is_some()
    });
    Some(Case {
        name,
        design,
        solved,
        size,
        picked,
        targets,
        changed,
    })
}

/// The time of `CutWalk::new` and of the solids `cut_meets` builds on top of it.
fn walk_basics(case: &Case) -> Option<Basics> {
    let walk = CutWalk::new(&case.design, &case.solved)?;
    let positions = walk.order.len();
    let (new_ms, _) =
        mean_ms(|| CutWalk::new(&case.design, &case.solved).map(|made| made.order.len()));
    // A cold walk each time: the store emptied, and a walk that holds no solid yet. The walk's
    // own `CutWalk::new` is taken off, as before.
    let (cold_ms, _) = mean_ms(|| {
        timing_support::clear_solid_store();
        CutWalk::new(&case.design, &case.solved).map(|fresh| {
            (0..positions)
                .map(|position| fresh.targets(position).len())
                .sum::<usize>()
        })
    });
    let all_solids_ms = (cold_ms - new_ms).max(0.0);
    let solids = positions.saturating_sub(1);
    Some(Basics {
        new_ms,
        all_solids_ms,
        solids,
        per_solid_ms: all_solids_ms / solids.max(1) as f64,
    })
}

/// What `call` builds (one counted run from an empty store), and its mean time less `clone_ms`,
/// each repetition starting from an empty store: the cost of a cold call.
fn measure(case: &Case, spec: &CallSpec, clone_ms: f64) -> Stat {
    timing_support::clear_solid_store();
    timing_support::reset_walk_counts();
    (spec.run)(case);
    let counts = timing_support::take_walk_counts();
    let (ms, reps) = mean_ms(|| {
        timing_support::clear_solid_store();
        (spec.run)(case);
    });
    timing_support::reset_walk_counts();
    Stat {
        name: spec.name,
        ms: (ms - if spec.clones { clone_ms } else { 0.0 }).max(0.0),
        reps,
        walks: counts.walks,
        positions: counts.positions,
    }
}

fn print_header() {
    println!(
        "MEASURE columns (CB-9): the walk over the stone cut so far. case lines: walk_new_ms = \
         one CutWalk::new (the finished stone), all_solids_ms = one solid for every tier after \
         the first (what cut_meets adds to the walk), per_solid_ms = their mean, \
         one_full_walk_ms = both, clone_ms = one design clone. call lines: ms = the mean of one \
         public call (snap and reanchor less the clone), walks = CutWalk::new built, solids = \
         stone-cut-so-far solids built, distinct_solids = different cutting positions among \
         them. seq lines: the calls of one action; sequence_ms = their sum, walks and solids \
         added, saved_new = share of sequence_ms that one shared CutWalk::new would save, \
         saved_cached = share a shared walk would save that also keeps the solid of each \
         cutting position (an upper bound for snap and reanchor, which move the stone). Every \
         call and sequence below starts from an empty store of shared solids, so ms is the cost \
         of a cold call. shared lines (case, seq): shared_ms = the measured time of the \
         sequence's calls run one after the other on one stone from an empty store (clones \
         taken off), solids_built = the solids that run really built."
    );
}

fn report_case(case: &Case) {
    let name = case.name;
    let tiers = case.design.tiers.len();
    let picked = case
        .picked
        .map_or_else(|| "none".to_owned(), |tier| tier.to_string());
    let changed = case.changed.is_some();
    let (clone_ms, _) = mean_ms(|| run_clone(case));
    let Some(basics) = walk_basics(case) else {
        println!("MEASURE CB-9 case={name} tiers={tiers} skipped=the_walk_does_not_close");
        return;
    };
    let Basics {
        new_ms,
        all_solids_ms,
        solids,
        per_solid_ms,
    } = basics;
    let full_ms = new_ms + all_solids_ms;
    println!(
        "MEASURE CB-9 case={name} tiers={tiers} picked_tier={picked} \
         reanchor_on_changed_angle={changed} walk_new_ms={new_ms:.3} \
         all_solids_ms={all_solids_ms:.3} solids={solids} per_solid_ms={per_solid_ms:.3} \
         one_full_walk_ms={full_ms:.3} clone_ms={clone_ms:.3}"
    );
    let stats: Vec<Stat> = CALLS
        .iter()
        .map(|spec| measure(case, spec, clone_ms))
        .collect();
    for stat in &stats {
        report_call(case, stat);
    }
    for sequence in &SEQUENCES {
        report_sequence(case, &basics, sequence, &stats);
        report_shared(case, sequence, clone_ms);
    }
}

/// Runs the calls of `sequence` one after the other on one stone, starting from an empty store.
fn run_sequence(case: &Case, sequence: &Sequence) {
    for member in sequence.members {
        if let Some(spec) = CALLS.iter().find(|spec| spec.name == *member) {
            (spec.run)(case);
        }
    }
}

/// The measured time of `sequence` with the solids shared between its calls, and how many solids
/// it built: one counted run and a timed loop, each repetition from an empty store.
fn report_shared(case: &Case, sequence: &Sequence, clone_ms: f64) {
    timing_support::clear_solid_store();
    timing_support::reset_walk_counts();
    run_sequence(case, sequence);
    let counts = timing_support::take_walk_counts();
    let (ms, _) = mean_ms(|| {
        timing_support::clear_solid_store();
        run_sequence(case, sequence);
    });
    timing_support::reset_walk_counts();
    let clones = sequence
        .members
        .iter()
        .filter(|member| {
            CALLS
                .iter()
                .any(|spec| spec.name == **member && spec.clones)
        })
        .count();
    let shared_ms = (clones as f64).mul_add(-clone_ms, ms).max(0.0);
    let name = case.name;
    let seq = sequence.name;
    let solids_built = counts.positions.len();
    println!(
        "MEASURE CB-9 case={name} seq={seq} shared_ms={shared_ms:.3} \
         solids_built={solids_built}"
    );
}

fn report_call(case: &Case, stat: &Stat) {
    let name = case.name;
    let tiers = case.design.tiers.len();
    let call = stat.name;
    let ms = stat.ms;
    let reps = stat.reps;
    let walks = stat.walks;
    let solids = stat.positions.len();
    let distinct = stat.positions.iter().collect::<BTreeSet<_>>().len();
    println!(
        "MEASURE CB-9 case={name} tiers={tiers} call={call} ms={ms:.3} reps={reps} \
         walks={walks} solids={solids} distinct_solids={distinct}"
    );
}

fn report_sequence(case: &Case, basics: &Basics, sequence: &Sequence, stats: &[Stat]) {
    let members: Vec<&Stat> = sequence
        .members
        .iter()
        .filter_map(|member| stats.iter().find(|stat| stat.name == *member))
        .collect();
    let walks: usize = members.iter().map(|stat| stat.walks).sum();
    let positions: Vec<usize> = members
        .iter()
        .flat_map(|stat| stat.positions.iter().copied())
        .collect();
    let distinct = positions.iter().collect::<BTreeSet<_>>().len();
    let sequence_ms: f64 = members.iter().map(|stat| stat.ms).sum();
    let saved_new_ms = walks.saturating_sub(1) as f64 * basics.new_ms;
    let repeated = positions.len().saturating_sub(distinct) as f64;
    let saved_cached_ms = repeated.mul_add(basics.per_solid_ms, saved_new_ms);
    let share = |saved_ms: f64| {
        if sequence_ms > 0.0 {
            (saved_ms / sequence_ms).min(1.0)
        } else {
            0.0
        }
    };
    let (saved_new, saved_cached) = (share(saved_new_ms), share(saved_cached_ms));
    let name = case.name;
    let tiers = case.design.tiers.len();
    let seq = sequence.name;
    let solids = positions.len();
    println!(
        "MEASURE CB-9 case={name} tiers={tiers} seq={seq} walks={walks} solids={solids} \
         distinct_solids={distinct} sequence_ms={sequence_ms:.3} \
         saved_new={saved_new:.3} saved_cached={saved_cached:.3}"
    );
}

/// Times the walk, each call that makes one, and the sequences of calls an action makes, on the
/// round brilliant and on the 103-tier design.
#[test]
#[ignore = "timing tool: measures the walk over the cut stone made by cut_meets, snap, reanchor, \
            pick_corners and meet_pick_states; run with --release -- --ignored --nocapture"]
fn timing_cut_walk_sequences() {
    print_header();
    for (name, design) in [
        ("round_brilliant", Some(brilliant())),
        ("tiers_103_pinned", large_pinned()),
    ] {
        let Some(design) = design else {
            continue;
        };
        match build_case(name, design) {
            Some(case) => report_case(&case),
            None => println!("MEASURE CB-9 case={name} skipped=no_closed_stone_or_no_targets"),
        }
    }
}
