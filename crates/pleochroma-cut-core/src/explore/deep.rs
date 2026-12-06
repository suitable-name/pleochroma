//! The multi-step search: paths of up to `steps` structural moves (plan section 4).
//!
//! A run whose budget has `steps` above 1 comes here from [`super::search`] after stage 1.
//!
//! ```text
//! expand(base) -> carry -> full score -> sense -> expand(each) -> ... -> finalists -> select
//! ```
//!
//! - **Steps.** Step 1 expands the run's base as a run of one step does, with the step-1 numbers of
//!   the budget. Of its kept, robust children the best `carry[0]` go on: each is scored in full,
//!   sensed from those figures as "Explore Further" senses a path, and expanded in step 2 with
//!   `later_seeds_per_family` seeds per family, a probe pool of the best `later_probe_per_design`
//!   children and `later_keep_per_design` kept children over every family. Step 3 onwards carries
//!   `carry[1]`, `carry[2]` and so on.
//! - **Against the base.** Every score is measured against the run's base, never the parent:
//!   [`chain_utility`] is the best path utility over the base's fired weaknesses (or the default
//!   targets of the chain's families when nothing fired), at screening fidelity against the base's
//!   screening score and at full fidelity against its full figures. Inside a design, keep and
//!   refine still rank its children against that design.
//! - **Carry rule** ([`carried`]). A child goes on when its screening chain utility is at least its
//!   parent's minus [`DIP_ALLOWANCE`] (the base counts 0) and at least minus [`ROOT_DIP_FLOOR`].
//!   The best go on, at most [`CARRY_PER_FAMILY`] per last-move family.
//! - **Root guard.** A child of a later design passes the gate against that design, then the root
//!   guard against the run's base, so a chain cannot drift in small steps.
//! - **Screening kind.** A later design and its children are screened with what the base's and the
//!   design's own weaknesses ask for; the base is screened again at that kind to compare with.
//! - **Visited set.** Every stone the run saw (the base, every screened child, every finalist) is
//!   kept by its planes hash; a child that is one of them is not screened and counts as "same as
//!   earlier".
//! - **Seeds.** Step 1 uses the run seed, a later design `splitmix64(run seed ^ its planes hash)`.
//!   The designs of one step are expanded one after another in index order and the items inside a
//!   design use the lanes as a run of one step does, so the result does not depend on the lanes.
//! - **Finalists.** The best children of every step by screening chain utility, as many as the
//!   final scoring budget pays for; carried designs keep their full figures. Guard 8 reads the
//!   base's tier count, and the selection caps chains by their first move and drops a step that
//!   does not pay.
//! - **Cancel.** A cancel stops the expansions; the run selects among the designs that have full
//!   figures (the carried ones and the finished finalists) and says `stopped_early`.
//! - **One place.** Every full score goes through the run's [`FinalScorer`]. At the first
//!   [`super::score::ScoreFailure::Unavailable`] the scorer is given up and everything after is
//!   scored with [`LocalScorer`]; the final stage scores again on this computer every finalist and
//!   ancestor whose figures came from the scorer. The result has one `scored_on`.
//! - **Progress.** Every report carries its step. A design reports its own stages with its own
//!   totals; the full scores of the carried designs report under the step that made them; the
//!   final stage and the choice report under the last step reached.
//!
//! # Start values
//!
//! Every constant is a start value until the owner's calibration sessions.

use super::{
    plan::default_target,
    score::{
        CandidateFacts, FinalScorer, LocalScorer, ScreenKind, candidate_inputs, final_figures,
        screening_inputs,
    },
    search::{
        Collected, Expansion, ExploreRun, Search, dedupe_by_hash, facet_sign, settle_tried,
        splitmix64, touched_blocks, tried_counts,
    },
    select::{Contender, SelectionRules, descriptor, figure_deltas, select_paths},
    sense::MeasuredFigures,
    types::{
        ExploreBudget, ExploreConfig, ExploreResult, ExploreStage, FamilyTried, GatedStone,
        MAX_PATHS, MoveFamily, MoveParams, Path, PathFigures, PathId, PathStep, ScoredOn,
        SenseInputs, TriedSummary, WeaknessKind,
    },
    utility::{Utility, new_facets_too_small, path_utility},
};
use std::collections::{BTreeMap, BTreeSet};

/// How far the screening chain utility of a carried child may fall below its parent's.
///
/// Start value until the calibration.
pub const DIP_ALLOWANCE: f32 = 0.10;

/// How far below the run's base the screening chain utility of a carried child may be.
///
/// Start value until the calibration.
pub const ROOT_DIP_FLOOR: f32 = 0.25;

/// The most children of one last-move family carried on after one step.
///
/// Start value until the calibration.
pub const CARRY_PER_FAMILY: usize = 2;

// ---------------------------------------------------------------------------------------------
// Chain utility and the carry rule
// ---------------------------------------------------------------------------------------------

/// What a design is worth against the run's base: the weakness it serves best and its utility.
#[derive(Debug, Clone, PartialEq)]
pub struct ChainUtility {
    /// The target with the best utility: the path's `addresses`.
    pub addresses: WeaknessKind,
    /// The path utility for that target, the other fired weaknesses guarded.
    pub utility: Utility,
}

/// The chain utility of `candidate` against `base`, both at one fidelity.
///
/// Every weakness of `fired` (the base's, most severe first) is tried as the target with the others
/// guarded; when nothing fired, the default targets of `families` (the chain's) are tried with
/// nothing guarded. The best [`path_utility`] wins; a tie keeps the earlier target. `None` when
/// there is no target at all.
#[must_use]
pub fn chain_utility(
    base: &SenseInputs,
    candidate: &SenseInputs,
    fired: &[WeaknessKind],
    families: &BTreeSet<MoveFamily>,
) -> Option<ChainUtility> {
    let mut targets: Vec<WeaknessKind> = fired.to_vec();
    if targets.is_empty() {
        for &family in families {
            let target = default_target(family);
            if !targets.contains(&target) {
                targets.push(target);
            }
        }
    }
    let mut best: Option<ChainUtility> = None;
    for target in targets {
        let others: Vec<WeaknessKind> = fired
            .iter()
            .copied()
            .filter(|&kind| kind != target)
            .collect();
        let utility = path_utility(base, candidate, target, &others);
        if best
            .as_ref()
            .is_none_or(|held| utility.utility > held.utility.utility)
        {
            best = Some(ChainUtility {
                addresses: target,
                utility,
            });
        }
    }
    best
}

/// A child as the carry rule sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CarryEntry {
    /// The expansion that made it, counted over the run (the base's is 0).
    pub node: usize,
    /// Its job number in that expansion.
    pub job: usize,
    /// The family of its last move.
    pub family: MoveFamily,
    /// Its screening chain utility.
    pub utility: f32,
    /// Its parent's screening chain utility; 0 for a child of the base.
    pub parent_utility: f32,
}

/// Whether the carry rule admits `entry`: at least its parent's utility minus [`DIP_ALLOWANCE`],
/// and at least minus [`ROOT_DIP_FLOOR`].
#[must_use]
pub const fn admits(entry: &CarryEntry) -> bool {
    entry.utility >= entry.parent_utility - DIP_ALLOWANCE && entry.utility >= -ROOT_DIP_FLOOR
}

/// The places in `entries` of the children carried on, best first.
///
/// The admitted ones ([`admits`]) go by utility descending, ties to the lower node and then the
/// lower job, at most [`CARRY_PER_FAMILY`] per family and at most `count` in all.
#[must_use]
pub fn carried(entries: &[CarryEntry], count: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..entries.len())
        .filter(|&at| admits(&entries[at]))
        .collect();
    order.sort_by(|&a, &b| {
        let (first, second) = (&entries[a], &entries[b]);
        second
            .utility
            .total_cmp(&first.utility)
            .then_with(|| first.node.cmp(&second.node))
            .then_with(|| first.job.cmp(&second.job))
    });
    let mut per_family: BTreeMap<MoveFamily, usize> = BTreeMap::new();
    let mut chosen: Vec<usize> = Vec::new();
    for at in order {
        if chosen.len() >= count {
            break;
        }
        let taken = per_family.entry(entries[at].family).or_insert(0);
        if *taken < CARRY_PER_FAMILY {
            *taken += 1;
            chosen.push(at);
        }
    }
    chosen
}

// ---------------------------------------------------------------------------------------------
// The run
// ---------------------------------------------------------------------------------------------

/// The full figures of a child.
struct Full {
    figures: PathFigures,
    region_lightness: Option<[f32; 3]>,
    /// Whether the run's scorer measured them (and not [`LocalScorer`] after it was given up).
    from_scorer: bool,
}

/// A kept, robust child of the base or of a carried design.
struct Child {
    /// The child it grew from; `None` for a child of the base.
    parent: Option<usize>,
    /// The expansion that made it, counted over the run (the base's is 0).
    node: usize,
    /// Its job number in that expansion.
    job: usize,
    /// The moves of its chain in this run.
    step: usize,
    family: MoveFamily,
    params: MoveParams,
    stone: GatedStone,
    facts: CandidateFacts,
    /// Its screening chain utility.
    screened: f32,
    full: Option<Full>,
}

/// A finalist with its full chain utility and its selection entry.
struct Scored {
    /// The child.
    at: usize,
    score: ChainUtility,
    figures: PathFigures,
    contender: Contender,
}

/// What one step of the run came to.
enum Stepped {
    /// Nothing was carried on: the run ends with the step before.
    Done,
    /// The children the step made.
    Next(Vec<usize>),
    /// The cancel hook stopped the run.
    Cancelled,
}

/// The state of a multi-step run.
struct Chains<'s> {
    root: &'s Search<'s>,
    /// The base's fired weaknesses, most severe first.
    fired: Vec<WeaknessKind>,
    /// Every kept, robust child of every step; a parent comes before its children.
    children: Vec<Child>,
    /// The planes hash of every stone the run saw.
    visited: BTreeSet<u64>,
    /// The base's screening inputs per screening kind (`full_table_up`, `region_lightness`).
    screens: BTreeMap<(bool, bool), SenseInputs>,
    /// The tried summary, summed over the expansions.
    tried: TriedSummary,
    /// The expansions so far.
    expansions: usize,
    /// Whether the run's scorer was given up.
    gave_up: bool,
}

/// The multi-step run of `root`, after its stage 1.
pub(super) fn run(root: &Search<'_>) -> ExploreResult {
    let mut chains = Chains::new(root);
    let Some(mut layer) = chains.first() else {
        return chains.conclude(&[], true, 1);
    };
    let mut last = 1;
    for step in 2..=root.steps {
        match chains.step(step, &layer) {
            Stepped::Done => break,
            Stepped::Next(next) => {
                layer = next;
                last = step;
            }
            Stepped::Cancelled => return chains.stopped(step),
        }
    }
    if root.cancelled() {
        return chains.stopped(last);
    }
    let finalists = chains.finals(last);
    if root.cancelled() {
        return chains.stopped(last);
    }
    chains.conclude(&finalists, false, last)
}

/// `figures` with whether the run's scorer measured them.
fn tagged(
    figures: Vec<Option<MeasuredFigures>>,
    from_scorer: bool,
) -> Vec<Option<(MeasuredFigures, bool)>> {
    figures
        .into_iter()
        .map(|entry| entry.map(|measured| (measured, from_scorer)))
        .collect()
}

/// Measures `stones` in full for step `step` under the one-place rule of the whole run.
///
/// The run's scorer measures until it is unavailable; then it is given up (`gave_up` is set) and
/// this call and every later one measure with [`LocalScorer`]. An entry is `None` for a stone the
/// cancel hook kept from being measured.
fn measure_stones(
    root: &Search<'_>,
    gave_up: &mut bool,
    stones: &[&GatedStone],
    step: usize,
) -> Vec<Option<(MeasuredFigures, bool)>> {
    if *gave_up {
        return tagged(root.final_stage(&LocalScorer, stones, step).0, false);
    }
    let scorer: &dyn FinalScorer = root.run.scorer;
    let (figures, unavailable) = root.final_stage(scorer, stones, step);
    if !unavailable {
        return tagged(figures, true);
    }
    scorer.gave_up();
    *gave_up = true;
    if root.cancelled() {
        return vec![None; stones.len()];
    }
    tagged(root.final_stage(&LocalScorer, stones, step).0, false)
}

impl<'s> Chains<'s> {
    /// The state before step 1.
    fn new(root: &'s Search<'s>) -> Self {
        Self {
            root,
            fired: root
                .sense
                .weaknesses
                .iter()
                .map(|weakness| weakness.kind)
                .collect(),
            children: Vec::new(),
            visited: BTreeSet::from([root.base.planes_hash]),
            screens: BTreeMap::new(),
            tried: TriedSummary::default(),
            expansions: 0,
            gave_up: false,
        }
    }

    /// Step 1: the expansion of the base. `None` when the run was cancelled.
    fn first(&mut self) -> Option<Vec<usize>> {
        let root = self.root;
        let expansion = root.expand(&mut self.visited);
        self.tried = tried_counts(&expansion.state);
        self.expansions = 1;
        if expansion.cancelled {
            return None;
        }
        let screen = self.screen_at(root.kind)?;
        Some(self.take(None, 0, 1, expansion, &screen))
    }

    /// Step `step`: carries the best of `layer` (the children of the step before) on, scores them
    /// in full and expands each.
    fn step(&mut self, step: usize, layer: &[usize]) -> Stepped {
        let root = self.root;
        let count = root
            .run
            .config
            .budget
            .carry
            .get(step - 2)
            .copied()
            .unwrap_or(0);
        let carried = self.carry(layer, count);
        if carried.is_empty() {
            return Stepped::Done;
        }
        self.score(&carried, step - 1);
        if root.cancelled() {
            return Stepped::Cancelled;
        }
        let mut next = Vec::new();
        for at in carried {
            next.extend(self.expand_node(at, step));
            if root.cancelled() {
                return Stepped::Cancelled;
            }
        }
        Stepped::Next(next)
    }

    /// The children of `layer` the carry rule takes, `count` at most, in index order.
    fn carry(&self, layer: &[usize], count: usize) -> Vec<usize> {
        let entries: Vec<CarryEntry> = layer
            .iter()
            .map(|&at| {
                let child = &self.children[at];
                CarryEntry {
                    node: child.node,
                    job: child.job,
                    family: child.family,
                    utility: child.screened,
                    parent_utility: child
                        .parent
                        .map_or(0.0, |parent| self.children[parent].screened),
                }
            })
            .collect();
        let mut chosen: Vec<usize> = carried(&entries, count)
            .into_iter()
            .map(|place| layer[place])
            .collect();
        chosen.sort_unstable();
        chosen
    }

    /// Expands the carried child `at` in step `step`: senses it from its full figures and runs
    /// stages 2 to 6 on it with its own optimizer seed and the later-step seed count. The result
    /// is the new children; none when the run was cancelled.
    fn expand_node(&mut self, at: usize, step: usize) -> Vec<usize> {
        let root = self.root;
        let child = &self.children[at];
        let Some(full) = child.full.as_ref() else {
            return Vec::new();
        };
        let config = ExploreConfig {
            seed: splitmix64(root.run.config.seed ^ child.stone.gated.planes_hash),
            budget: ExploreBudget {
                seeds_per_family: root.run.config.budget.later_seeds_per_family,
                ..root.run.config.budget
            },
            ..*root.run.config
        };
        let run = ExploreRun {
            config: &config,
            options: root.run.options,
            extra: root.run.extra,
            hooks: root.run.hooks,
            scorer: root.run.scorer,
        };
        let girdle = self
            .families_of(at)
            .iter()
            .any(|family| family.changes_outline());
        let Some(node) = Search::begin_node(root, &run, &child.stone, &full.figures, girdle, step)
        else {
            return Vec::new();
        };
        let expansion = node.expand(&mut self.visited);
        let number = self.expansions;
        self.expansions += 1;
        self.add_tried(&expansion.state);
        if expansion.cancelled {
            return Vec::new();
        }
        let Some(screen) = self.screen_at(node.kind) else {
            return Vec::new();
        };
        self.take(Some(at), number, step, expansion, &screen)
    }

    /// Adds the counts of one expansion to the tried summary. A family one expansion tried turns
    /// an entry another one skipped into a tried entry.
    fn add_tried(&mut self, state: &Collected) {
        let counts = tried_counts(state);
        for (sum, more) in self.tried.families.iter_mut().zip(counts.families) {
            if more.not_tried.is_some() {
                continue;
            }
            if sum.not_tried.is_some() {
                *sum = FamilyTried::tried(sum.family);
            }
            sum.seeds += more.seeds;
            for (kind, count) in more.gate_failures {
                *sum.gate_failures.entry(kind).or_insert(0) += count;
            }
            sum.too_sensitive += more.too_sensitive;
            sum.same_as_earlier += more.same_as_earlier;
        }
    }

    /// The base's screening inputs at `kind`, screened once per kind. `None` when the run was
    /// cancelled.
    fn screen_at(&mut self, kind: ScreenKind) -> Option<SenseInputs> {
        let key = (kind.full_table_up, kind.region_lightness);
        if let Some(inputs) = self.screens.get(&key) {
            return Some(inputs.clone());
        }
        let inputs = self.root.base_screen_as(kind)?;
        self.screens.insert(key, inputs.clone());
        Some(inputs)
    }

    /// Adds the finalists of `expansion` (of `parent`, in expansion `node` of step `step`) as
    /// children, with their screening chain utility against `screen`, the base's screening at
    /// their kind. The result is their indices.
    fn take(
        &mut self,
        parent: Option<usize>,
        node: usize,
        step: usize,
        expansion: Expansion,
        screen: &SenseInputs,
    ) -> Vec<usize> {
        let root = self.root;
        let before = parent.map_or_default(|at| self.families_of(at));
        let Expansion {
            state, finalists, ..
        } = expansion;
        let mut taken = Vec::new();
        for finalist in finalists {
            let job = &state.jobs[finalist.job];
            let mut families = before.clone();
            families.insert(job.family);
            let inputs = screening_inputs(
                &root.sense.inputs,
                &finalist.stone.gated.meets,
                &finalist.facts,
                &finalist.screen,
                root.range,
            );
            let Some(score) = chain_utility(screen, &inputs, &self.fired, &families) else {
                continue;
            };
            taken.push(self.children.len());
            self.children.push(Child {
                parent,
                node,
                job: finalist.job,
                step,
                family: job.family,
                params: job.seed.params.clone(),
                stone: finalist.stone,
                facts: finalist.facts,
                screened: score.utility.utility,
                full: None,
            });
        }
        taken
    }

    /// Scores in full, for step `step`, every child of `indices` that has no full figures yet.
    fn score(&mut self, indices: &[usize], step: usize) {
        let missing: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|&at| self.children[at].full.is_none())
            .collect();
        self.measure(&missing, step);
    }

    /// Measures `items` in full for step `step` (see [`measure_stones`]) and stores their figures.
    /// Two children of one stone are measured once.
    fn measure(&mut self, items: &[usize], step: usize) {
        if items.is_empty() {
            return;
        }
        let children = &self.children;
        let (unique, alias) = dedupe_by_hash(items, |at| children[at].stone.gated.planes_hash);
        let stones: Vec<&GatedStone> = unique.iter().map(|&at| &children[at].stone).collect();
        let measured = measure_stones(self.root, &mut self.gave_up, &stones, step);
        for (&at, &place) in items.iter().zip(&alias) {
            if let Some(Some((result, from_scorer))) = measured.get(place) {
                let child = &mut self.children[at];
                let (figures, region_lightness) = final_figures(result.clone(), &child.facts);
                child.full = Some(Full {
                    figures,
                    region_lightness,
                    from_scorer: *from_scorer,
                });
            }
        }
    }

    /// The final stage, reported under step `step`: the best children of every step by screening
    /// chain utility, as many as the final scoring budget pays for, in index order, each with full
    /// figures. After the scorer was given up, every one of them and of their ancestors whose
    /// figures came from it is measured again on this computer.
    fn finals(&mut self, step: usize) -> Vec<usize> {
        let children = &self.children;
        let mut ranked: Vec<usize> = (0..children.len()).collect();
        ranked.sort_by(|&a, &b| {
            children[b]
                .screened
                .total_cmp(&children[a].screened)
                .then_with(|| a.cmp(&b))
        });
        ranked.truncate(self.root.finalist_cap());
        ranked.sort_unstable();
        self.score(&ranked, step);
        if self.gave_up && !self.root.cancelled() {
            let mut again: Vec<usize> = ranked
                .iter()
                .flat_map(|&at| self.lineage(at))
                .filter(|&link| {
                    self.children[link]
                        .full
                        .as_ref()
                        .is_some_and(|full| full.from_scorer)
                })
                .collect();
            again.sort_unstable();
            again.dedup();
            self.measure(&again, step);
        }
        ranked
    }

    /// The result of a cancelled run, reported under step `step`: the selection among every child
    /// with full figures.
    fn stopped(self, step: usize) -> ExploreResult {
        let candidates: Vec<usize> = (0..self.children.len())
            .filter(|&at| self.children[at].full.is_some())
            .collect();
        self.conclude(&candidates, true, step)
    }

    /// Selects among `candidates` and builds the result, the choice reported under step `step`.
    fn conclude(mut self, candidates: &[usize], stopped: bool, step: usize) -> ExploreResult {
        let root = self.root;
        root.progress_at(step, ExploreStage::Choosing, None, 0, 1);
        let evaluated = self.contenders(candidates);
        let contenders: Vec<Contender> = evaluated
            .iter()
            .map(|item| item.contender.clone())
            .collect();
        let rules = SelectionRules {
            max_paths: root.run.config.max_paths.clamp(1, MAX_PATHS),
            nothing_fired: self.fired.is_empty(),
            weakness_order: &self.fired,
        };
        let paths: Vec<Path> = select_paths(&contenders, &rules)
            .into_iter()
            .enumerate()
            .map(|(place, picked)| {
                let id = PathId(u32::try_from(place).unwrap_or(u32::MAX));
                self.make_path(&evaluated[picked], id)
            })
            .collect();
        root.progress_at(step, ExploreStage::Choosing, None, 1, 1);
        settle_tried(&mut self.tried, &paths);
        let scored_on = if self.gave_up {
            ScoredOn::ThisComputer
        } else {
            root.run.scorer.place()
        };
        let stopped_early = stopped || root.cancelled();
        root.result(self.tried, paths, stopped_early, scored_on)
    }

    /// The selection entries of the usable `candidates` (ascending), each with the contenders among
    /// its ancestors as its prefixes.
    fn contenders(&self, candidates: &[usize]) -> Vec<Scored> {
        let mut evaluated: Vec<Scored> = Vec::new();
        let mut place_of: BTreeMap<usize, usize> = BTreeMap::new();
        for &at in candidates {
            if !self.usable(at) {
                continue;
            }
            let Some(mut item) = self.evaluate(at) else {
                continue;
            };
            item.contender.prefixes = self
                .lineage(at)
                .into_iter()
                .filter_map(|link| {
                    place_of
                        .get(&link)
                        .map(|&place| (place, self.children[link].step))
                })
                .collect();
            place_of.insert(at, evaluated.len());
            evaluated.push(item);
        }
        evaluated
    }

    /// Whether the child `at` can be shown: it and every ancestor have full figures, none of them
    /// from a scorer that was given up.
    fn usable(&self, at: usize) -> bool {
        self.lineage(at).into_iter().all(|link| {
            self.children[link]
                .full
                .as_ref()
                .is_some_and(|full| !(self.gave_up && full.from_scorer))
        })
    }

    /// The full chain utility of the child `at`; `None` without full figures.
    fn full_score(&self, at: usize) -> Option<ChainUtility> {
        let root = self.root;
        let child = &self.children[at];
        let full = child.full.as_ref()?;
        let inputs = candidate_inputs(
            &root.sense.inputs,
            &child.stone.gated.meets,
            &child.facts,
            full.figures.clone(),
            full.region_lightness,
        );
        chain_utility(
            &root.sense.inputs,
            &inputs,
            &self.fired,
            &self.families_of(at),
        )
    }

    /// The full chain utility, guards and selection entry of the child `at`; `None` without full
    /// figures or when guard 8 drops it against the base's tier count.
    fn evaluate(&self, at: usize) -> Option<Scored> {
        let root = self.root;
        let child = &self.children[at];
        let full = child.full.as_ref()?;
        if new_facets_too_small(root.base.tier_count(), &full.figures.shape) {
            return None;
        }
        let score = self.full_score(at)?;
        let families = self.families_of(at);
        let base = &root.sense.inputs.figures;
        let vector = descriptor(
            &families,
            touched_blocks(&root.base, &child.stone.design),
            facet_sign(base.shape.facet_count, full.figures.shape.facet_count),
            figure_deltas(base, &full.figures),
        );
        let contender = Contender {
            family: child.family,
            lead_family: self.lead_family(at),
            chain_families: families,
            steps: child.step,
            prefixes: Vec::new(),
            target: score.addresses,
            utility: score.utility.utility,
            gain: score.utility.gain,
            guards: score.utility.guards.clone(),
            descriptor: vector,
            planes_hash: child.stone.gated.planes_hash,
        };
        Some(Scored {
            at,
            score,
            figures: full.figures.clone(),
            contender,
        })
    }

    /// The step of a path that the child `at` stands for: its full chain utility and figures, or
    /// its screening chain utility when it has no full figures.
    fn path_step(&self, at: usize) -> PathStep {
        let child = &self.children[at];
        let score = self.full_score(at);
        PathStep {
            family: child.family,
            params: child.params.clone(),
            design: child.stone.design.clone(),
            utility: score
                .as_ref()
                .map_or(child.screened, |score| score.utility.utility),
            full_figures: score.is_some(),
            figures: child
                .full
                .as_ref()
                .filter(|_| score.is_some())
                .map(|full| full.figures.clone()),
        }
    }

    /// The path of a selected finalist.
    fn make_path(&self, item: &Scored, id: PathId) -> Path {
        let root = self.root;
        let child = &self.children[item.at];
        let steps: Vec<PathStep> = self
            .lineage(item.at)
            .into_iter()
            .map(|at| self.path_step(at))
            .collect();
        let mut chain = root.prefix.clone();
        chain.extend(steps.iter().map(|step| step.params.clone()));
        let mut gated = child.stone.gated.clone();
        gated.shape = child.facts.shape;
        Path {
            id,
            parent: root.parent,
            family: child.family,
            params: child.params.clone(),
            chain,
            steps,
            design: child.stone.design.clone(),
            addresses: item.score.addresses,
            figures: item.figures.clone(),
            base_figures: root.sense.inputs.figures.clone(),
            gated,
            utility: item.score.utility.utility,
            costs: item.score.utility.costs.clone(),
        }
    }

    /// The child `at` and its ancestors, the child of the base first.
    fn lineage(&self, at: usize) -> Vec<usize> {
        let mut lineage = vec![at];
        let mut next = self.children[at].parent;
        while let Some(parent) = next {
            lineage.push(parent);
            next = self.children[parent].parent;
        }
        lineage.reverse();
        lineage
    }

    /// The families of the moves of the child `at`'s chain in this run.
    fn families_of(&self, at: usize) -> BTreeSet<MoveFamily> {
        self.lineage(at)
            .into_iter()
            .map(|link| self.children[link].family)
            .collect()
    }

    /// The family of the first move of the child `at`'s chain in this run.
    fn lead_family(&self, at: usize) -> MoveFamily {
        let mut first = at;
        while let Some(parent) = self.children[first].parent {
            first = parent;
        }
        self.children[first].family
    }
}
