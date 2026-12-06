//! Timing tool for the stages of the snap to meet points (`Design::snap_depths_to_meets`, the call
//! the verdict's "Snap to Meets" fix makes after `solve` and `cut_meets`).
//!
//! It is ignored by default; run it with
//!
//! ```text
//! cargo test -p pleochroma-cut-core --release --lib -- --ignored timing_snap_stages --nocapture
//! ```
//!
//! The snap walks the cutting order once. For every floating explicit-depth tier it finds the
//! nearest mast ([`super::snap_offset`]), solves the whole design again
//! (`Design::resolve_working`, skipped when `Design::depths_are_all_explicit` holds), rebuilds every tier's facet planes (`CutWalk::refresh_facets`:
//! `owned_planes`, `split_planes`, the shared-solid key) and checks the reach; a tier that misses
//! after all is put back with the same two steps again. The tool runs a copy of that loop with a
//! clock around each stage, checks that the copy gives the very report the real call gives, and
//! prints each stage's time, share and counts on the round brilliant and on the 103-tier design.

use super::{
    CutMeet, CutWalk, DEFAULT_SNAP_MAX_MOVE_FRACTION, MeetConstraint, Reach, SnapMove, SnapReport,
    Target, Targets, TierRef, owned_planes, shared, snap_offset, split_planes,
};
use crate::{
    design::{
        ConstraintTier, Design, ScheduleMeta,
        timing_support::{self, mean_ms},
    },
    preform::PreformSpec,
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_vault::test_designs::{self, TestDesign};
use std::{
    hint::black_box,
    time::{Duration, Instant},
};

/// The `.asc` text of the 103-tier design of the optimizer's cost probe, from the design library
/// (`pleochroma_vault::test_designs`); `None` when the library or the design is missing.
fn crackotto_step() -> Option<String> {
    test_designs::asc(TestDesign::CrackOttoStep)
}

/// The stages of one snap, in the order the loop reaches them.
#[derive(Clone, Copy)]
enum Stage {
    /// `CutWalk::new`: the finished stone's mesh, contacts, anchors and the first shared key.
    WalkNew,
    /// `CutWalk::targets`: the solid of the stone cut before a tier (a build, or a lookup).
    Solids,
    /// `CutWalk::meet_at` with its solid ready: the reach of every facet and the classification.
    Classify,
    /// `snap_offset`: the nearest mast that puts every facet on a target.
    Offset,
    /// The depth written and `Design::solve` again (`resolve_working`).
    Solve,
    /// `owned_planes`: every tier's planes and the schedule they come from.
    Planes,
    /// `split_planes`: the planes sorted into tiers.
    Split,
    /// `shared`: the stone key and its lookup in the kept stones.
    Key,
    /// `CutWalk::reach` of the moved tier on the targets it was moved to.
    Reach,
}

/// How many stages there are.
const STAGE_COUNT: usize = 9;

/// Every stage with its printed name.
const STAGES: [(Stage, &str); STAGE_COUNT] = [
    (Stage::WalkNew, "walk_new"),
    (Stage::Solids, "solids"),
    (Stage::Classify, "classify"),
    (Stage::Offset, "offset"),
    (Stage::Solve, "solve"),
    (Stage::Planes, "owned_planes"),
    (Stage::Split, "split_planes"),
    (Stage::Key, "shared_key"),
    (Stage::Reach, "reach_check"),
];

/// What one stage took and how often it ran.
#[derive(Clone, Copy, Default)]
struct Tally {
    /// The time of all its runs.
    time: Duration,
    /// How many times it ran.
    calls: usize,
}

/// What one staged snap measured.
#[derive(Default)]
struct Profile {
    /// One tally per [`Stage`].
    tallies: [Tally; STAGE_COUNT],
    /// Stone-cut-so-far solids really built.
    solids_built: usize,
    /// Floating tiers the snap tried to move.
    attempts: usize,
    /// Of them, tiers that moved.
    moves: usize,
    /// Of them, tiers put back after the reach check missed.
    reverts: usize,
    /// Whether the whole design is solved again after a move; the real snap decides it once per
    /// call (`Design::depths_are_all_explicit`).
    resolve: bool,
}

impl Profile {
    /// The tally of `stage`.
    fn tally(&self, stage: Stage) -> Tally {
        self.tallies
            .get(stage as usize)
            .copied()
            .unwrap_or_default()
    }

    /// The summed time of `stages`.
    fn time_of(&self, stages: &[Stage]) -> Duration {
        stages.iter().map(|&stage| self.tally(stage).time).sum()
    }
}

/// A staged snap with its report and its wall time.
struct Staged {
    /// What the copy of the loop reports.
    report: SnapReport,
    /// Its stage tallies.
    profile: Profile,
    /// The time of the whole copy, the design clone taken off.
    wall: Duration,
}

/// One design with the solve the snap starts from.
struct Case {
    /// The name printed on every line.
    name: &'static str,
    /// The design.
    design: Design,
    /// Its solve.
    solved: Vec<SolvedTier>,
    /// The finished stone's size.
    size: f64,
}

impl Case {
    /// The furthest the snap may move a tier.
    const fn max_move(&self) -> f64 {
        DEFAULT_SNAP_MAX_MOVE_FRACTION * self.size
    }
}

/// Milliseconds of `time`.
fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1e3
}

/// Runs `work` and adds its time to `stage` of `profile`.
fn timed<R>(profile: &mut Profile, stage: Stage, work: impl FnOnce() -> R) -> R {
    let start = Instant::now();
    let out = work();
    if let Some(tally) = profile.tallies.get_mut(stage as usize) {
        tally.time += start.elapsed();
        tally.calls += 1;
    }
    out
}

/// What `CutWalk::meet_at` gives for `position`, with the solid built (and timed) first unless
/// the tier's anchor needs no stone.
fn staged_meet(profile: &mut Profile, walk: &CutWalk, position: usize) -> (CutMeet, Targets) {
    let fixed = walk.order.get(position).is_some_and(|&tier| {
        let anchors = &walk.anchors;
        anchors.sizing_tier == Some(tier)
            || (anchors.girdle_width_tier == Some(tier) && !anchors.is_centerpoint(tier))
    });
    if !fixed {
        let _ = timed(profile, Stage::Solids, || black_box(walk.targets(position)));
        profile.solids_built += timing_support::take_walk_counts().positions.len();
    }
    timed(profile, Stage::Classify, || walk.meet_at(position))
}

/// Writes `mast` as the explicit depth of `tier`, solves again when `resolve` says so (the
/// snap skips it when no depth follows from another tier) and rebuilds the walk's facets: the
/// steps `snap_tier` takes after a move and again after a miss.
fn staged_depth(
    profile: &mut Profile,
    design: &mut Design,
    walk: &mut CutWalk,
    working: &mut [SolvedTier],
    tier: usize,
    mast: f64,
) {
    let resolve = profile.resolve;
    timed(profile, Stage::Solve, || {
        design.set_explicit_depth(working, tier, mast);
        if resolve {
            design.resolve_working(working);
        }
    });
    let owned = timed(profile, Stage::Planes, || owned_planes(design, working));
    let tiers = design.tiers.len();
    let facets = timed(profile, Stage::Split, || {
        split_planes(&owned.planes, &owned.owner, tiers).1
    });
    walk.facets = facets;
    walk.schedule = owned.schedule;
    walk.solids = timed(profile, Stage::Key, || {
        shared(&walk.closing, &walk.facets, &walk.order, walk.size)
    });
}

/// `Design::snap_tier` with a clock around each stage.
fn staged_tier(
    profile: &mut Profile,
    design: &mut Design,
    walk: &mut CutWalk,
    working: &mut [SolvedTier],
    tier: usize,
    targets: &[Target],
    max_move: f64,
) -> Option<SnapMove> {
    let MeetConstraint::ScaleReference(old_mast) = design.tiers.get(tier)?.constraint else {
        return None;
    };
    if design.tier_target(tier).is_some() {
        return None;
    }
    let offset = timed(profile, Stage::Offset, || {
        snap_offset(walk.facets.get(tier)?, targets, walk.tolerance(), max_move)
    })?;
    let new_mast = offset.copysign(old_mast);
    staged_depth(profile, design, walk, working, tier, new_mast);
    if let Reach::Meets(meets) = timed(profile, Stage::Reach, || walk.reach(tier, targets)) {
        return Some(SnapMove {
            tier,
            old_mast,
            new_mast,
            meets,
        });
    }
    profile.reverts += 1;
    staged_depth(profile, design, walk, working, tier, old_mast);
    None
}

/// `Design::snap_depths_to_meets` with a clock around each stage: the same loop, the same calls.
fn staged_snap(
    design: &mut Design,
    solved: &[SolvedTier],
    max_move: f64,
) -> Option<(SnapReport, Profile)> {
    let mut profile = Profile::default();
    let mut walk = timed(&mut profile, Stage::WalkNew, || {
        CutWalk::new(design, solved)
    })?;
    profile.resolve = !design.depths_are_all_explicit(solved);
    let mut working = solved.to_vec();
    let mut report = SnapReport::default();
    let order = walk.order.clone();
    for (position, &tier) in order.iter().enumerate() {
        let (meet, targets) = staged_meet(&mut profile, &walk, position);
        if !matches!(meet, CutMeet::Floats { .. }) {
            continue;
        }
        profile.attempts += 1;
        let moved = staged_tier(
            &mut profile,
            design,
            &mut walk,
            &mut working,
            tier,
            &targets,
            max_move,
        );
        if moved.is_none() {
            report.still_floating.push(tier);
        } else {
            profile.moves += 1;
        }
        report.moved.extend(moved);
    }
    Some((report, profile))
}

/// One staged snap from an empty store of shared solids.
fn run_staged(case: &Case) -> Option<Staged> {
    timing_support::clear_solid_store();
    timing_support::reset_walk_counts();
    let mut design = case.design.clone();
    let start = Instant::now();
    let (report, profile) = staged_snap(&mut design, &case.solved, case.max_move())?;
    let wall = start.elapsed();
    timing_support::reset_walk_counts();
    Some(Staged {
        report,
        profile,
        wall,
    })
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

/// The case for `design`; `None` when it does not solve or its stone does not close.
fn build_case(name: &'static str, design: Design) -> Option<Case> {
    let solved = design.solve().ok()?;
    let size = design.cut_meets(&solved)?.size;
    Some(Case {
        name,
        design,
        solved,
        size,
    })
}

/// What the parts of the verdict's fix cost on their own, in milliseconds.
#[derive(Clone, Copy)]
struct Baseline {
    /// One clone of the design.
    design_clone: f64,
    /// One `Design::solve`.
    solve: f64,
    /// One cold `Design::cut_meets`.
    cut_meets: f64,
    /// One `CutWalk::new`.
    walk_new: f64,
    /// One solid for every tier after the first, from an empty store.
    all_solids: f64,
    /// The real `snap_depths_to_meets` from an empty store, the clone taken off.
    snap: f64,
    /// `solve`, `cut_meets` and the snap one after the other (the fix up to its judging).
    fix_core: f64,
}

/// The time of the calls the fix makes, each from an empty store.
fn baseline(case: &Case) -> Baseline {
    let (clone_ms, _) = mean_ms(|| case.design.clone());
    let (solve_ms, _) = mean_ms(|| case.design.solve());
    let (cut_meets_ms, _) = mean_ms(|| {
        timing_support::clear_solid_store();
        case.design.cut_meets(&case.solved)
    });
    let (walk_new_ms, _) = mean_ms(|| CutWalk::new(&case.design, &case.solved).map(|w| w.size));
    let (cold_ms, _) = mean_ms(|| {
        timing_support::clear_solid_store();
        CutWalk::new(&case.design, &case.solved).map(|walk| {
            (0..walk.order.len())
                .map(|position| walk.targets(position).len())
                .sum::<usize>()
        })
    });
    let (snap_total_ms, _) = mean_ms(|| {
        timing_support::clear_solid_store();
        let mut design = case.design.clone();
        design.snap_depths_to_meets(&case.solved, case.max_move())
    });
    let (fix_total_ms, _) = mean_ms(|| {
        timing_support::clear_solid_store();
        let solved = case.design.solve().ok();
        let meets = solved.as_ref().and_then(|s| case.design.cut_meets(s));
        let mut design = case.design.clone();
        let snapped = solved.map(|s| design.snap_depths_to_meets(&s, case.max_move()));
        (meets.is_some(), snapped)
    });
    timing_support::reset_walk_counts();
    Baseline {
        design_clone: clone_ms,
        solve: solve_ms,
        cut_meets: cut_meets_ms,
        walk_new: walk_new_ms,
        all_solids: (cold_ms - walk_new_ms).max(0.0),
        snap: (snap_total_ms - clone_ms).max(0.0),
        fix_core: (fix_total_ms - clone_ms).max(0.0),
    }
}

/// Prints what the columns mean.
fn print_header() {
    println!(
        "MEASURE columns (SNAP): the stages of Design::snap_depths_to_meets, the call of the \
         verdict's Snap to Meets fix. case lines: snap_ms = the real call from an empty store of \
         shared solids (design clone taken off), fix_core_ms = solve + cut_meets + snap run one \
         after the other as the fix runs them (its judge_snap, two stone analyses in the editor \
         crate, is not in this tool), solve_ms = one Design::solve, cut_meets_ms = one cold \
         cut_meets, walk_new_ms = one CutWalk::new, all_solids_ms = one solid for every tier after \
         the first (a full walk of the stone), staged_ms = the loop copied with a clock around \
         each stage, same_report = the copy moved the very tiers to the very masts the real call \
         did. stage lines: ms = time of the stage over the whole snap, share = ms over staged_ms, \
         calls = how often it ran, ms_per_call, solids = stone-cut-so-far solids built in it. The \
         quad line holds the factors of the square: attempts (floating tiers tried, grows with \
         the tier count) times per_attempt_ms (the stages every attempt repeats: offset, solve, \
         owned_planes, split_planes, shared_key, reach_check; each grows with the tier count), \
         their product_ms, its share of staged_ms, and solve_alone_ms (one solve of all tiers) \
         times attempts as solve_x_attempts_ms."
    );
}

/// The case, baseline and counts line.
fn print_case(case: &Case, base: &Baseline, staged: &Staged, same_report: bool) {
    let name = case.name;
    let tiers = case.design.tiers.len();
    let staged_ms = ms(staged.wall);
    let Baseline {
        design_clone: clone_ms,
        solve: solve_ms,
        cut_meets: cut_meets_ms,
        walk_new: walk_new_ms,
        all_solids: all_solids_ms,
        snap: snap_ms,
        fix_core: fix_core_ms,
    } = *base;
    println!(
        "MEASURE SNAP case={name} tiers={tiers} snap_ms={snap_ms:.3} fix_core_ms={fix_core_ms:.3} \
         solve_ms={solve_ms:.3} cut_meets_ms={cut_meets_ms:.3} walk_new_ms={walk_new_ms:.3} \
         all_solids_ms={all_solids_ms:.3} clone_ms={clone_ms:.3} staged_ms={staged_ms:.3} \
         same_report={same_report}"
    );
}

/// One line per stage, and the line of the time the stages leave out.
fn print_stages(case: &Case, staged: &Staged) {
    let name = case.name;
    let staged_ms = ms(staged.wall);
    let share = |part_ms: f64| {
        if staged_ms > 0.0 {
            part_ms / staged_ms
        } else {
            0.0
        }
    };
    let mut counted = 0.0;
    for (stage, label) in STAGES {
        let tally = staged.profile.tally(stage);
        let took_ms = ms(tally.time);
        counted += took_ms;
        let per_call = took_ms / tally.calls.max(1) as f64;
        let calls = tally.calls;
        let solids = if matches!(stage, Stage::Solids) {
            staged.profile.solids_built
        } else {
            0
        };
        let stage_share = share(took_ms);
        println!(
            "MEASURE SNAP case={name} stage={label} ms={took_ms:.3} share={stage_share:.3} \
             calls={calls} ms_per_call={per_call:.3} solids={solids}"
        );
    }
    let other_ms = (staged_ms - counted).max(0.0);
    let other_share = share(other_ms);
    println!("MEASURE SNAP case={name} stage=other ms={other_ms:.3} share={other_share:.3}");
}

/// The factors of the quadratic term.
fn print_quadratic(case: &Case, base: &Baseline, staged: &Staged) {
    let name = case.name;
    let tiers = case.design.tiers.len();
    let profile = &staged.profile;
    let attempts = profile.attempts;
    let repeated = profile.time_of(&[
        Stage::Offset,
        Stage::Solve,
        Stage::Planes,
        Stage::Split,
        Stage::Key,
        Stage::Reach,
    ]);
    let per_attempt_ms = ms(repeated) / attempts.max(1) as f64;
    let product_ms = per_attempt_ms * attempts as f64;
    let staged_ms = ms(staged.wall);
    let share = if staged_ms > 0.0 {
        product_ms / staged_ms
    } else {
        0.0
    };
    let solve_x_attempts_ms = base.solve * attempts as f64;
    let (moves, reverts) = (profile.moves, profile.reverts);
    let solves = profile.tally(Stage::Solve).calls;
    let solids = profile.solids_built;
    let positions = case
        .design
        .cutting_order()
        .iter()
        .filter(|tier_ref| matches!(tier_ref, TierRef::Flat(_)))
        .count();
    println!(
        "MEASURE SNAP case={name} quad tiers={tiers} attempts={attempts} moves={moves} \
         reverts={reverts} solves={solves} walks=1 solids_built={solids} positions={positions} \
         per_attempt_ms={per_attempt_ms:.3} product_ms={product_ms:.3} \
         product_share={share:.3} solve_alone_ms={:.3} solve_x_attempts_ms={solve_x_attempts_ms:.3}",
        base.solve
    );
}

/// Measures one case and prints its lines.
fn report_case(case: &Case) {
    let base = baseline(case);
    // One run to warm the caches, then the run that is printed.
    let _ = run_staged(case);
    let Some(staged) = run_staged(case) else {
        println!(
            "MEASURE SNAP case={} skipped=the_walk_does_not_close",
            case.name
        );
        return;
    };
    timing_support::clear_solid_store();
    let mut real = case.design.clone();
    let real_report = real.snap_depths_to_meets(&case.solved, case.max_move());
    let same_report = real_report.as_ref() == Some(&staged.report);
    print_case(case, &base, &staged, same_report);
    print_stages(case, &staged);
    print_quadratic(case, &base, &staged);
}

/// Times the stages of the snap to meet points on the round brilliant and on the 103-tier design.
#[test]
#[ignore = "timing tool: measures the stages of snap_depths_to_meets (the Snap to Meets fix); run \
            with --release -- --ignored --nocapture"]
fn timing_snap_stages() {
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
            None => println!("MEASURE SNAP case={name} skipped=no_closed_stone"),
        }
    }
}
