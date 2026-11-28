//! What adopting imported meets does to the depths.
//!
//! An imported design pins every tier to the depth its file recorded and keeps the file's meet
//! instruction aside ([`pleochroma_cut_core::ConstraintTier::imported_meet`]). The two do not
//! always agree: the meet the solver finds for the instruction can land at another depth than
//! the recorded one. Adopt replaces the pinned depth by the meet, so this module says how far
//! each adopted tier moved.
//!
//! [`AdoptionBaseline::capture`] reads the pinned depths before the Adopt edit, and
//! [`AdoptionBaseline::report`] compares them with a solve of the design after it. Each UI calls
//! the first right before it adopts and the second when its own solve has landed, and shows
//! [`AdoptionReport::sentence`].
//!
//! A depth is a mast: how far the facet plane is cut from the stone's center. A smaller mast is
//! a deeper cut.
//!
//! # One fixed depth for every block
//!
//! The solver needs one tier pinned to a depth in every block (crown, pavilion, girdle); a block
//! without one has no solve ([`pleochroma_cut_core::MissingAnchor`]). Adopt trades pinned depths
//! for meets, so it never takes the last one of a block: [`kept_pinned`] names the tiers an
//! Adopt leaves pinned, [`adoptable`] says which tiers can adopt at all, and the report names
//! the tiers that stayed pinned ([`AdoptionReport::kept`]).

use pleochroma::geometry::{
    meet_solver::{Block, MeetConstraint, SolveStrategy, SolvedTier, classify_blocks},
    stone_metrics::measure_solid,
};
use pleochroma_cut_core::{
    ConstraintTier, Design, EditError, EditRefusal, MEET_TOLERANCE_FRACTION, mm_per_unit,
};
use std::collections::BTreeSet;

#[cfg(test)]
mod tests;

/// A move above this fraction of the stone's size makes the report notable
/// ([`AdoptionReport::is_notable`]): 0.01 mm at 10 mm, about what a cutter sees as an open meet.
pub const NOTABLE_SHIFT_FRACTION: f64 = 1e-3;

/// How many moved tiers [`AdoptionReport::sentence`] names before it counts the rest.
const NAMED_SHIFTS: usize = 3;

/// The blocks, in the order a refusal names them.
const BLOCKS: [Block; 3] = [Block::Crown, Block::Pavilion, Block::Girdle];

/// Whether `tier` is pinned to a depth: what gives its block a fixed depth.
const fn is_pinned(tier: &ConstraintTier) -> bool {
    matches!(tier.constraint, MeetConstraint::ScaleReference(_))
}

/// Whether `tier` has a meet its file stated that it does not follow yet.
fn has_meet_to_adopt(tier: &ConstraintTier) -> bool {
    tier.imported_meet
        .as_ref()
        .is_some_and(|stated| *stated != tier.constraint)
}

/// Whether adopting `tier`'s imported meet takes a fixed depth out of its block: the tier is
/// pinned now and the meet it switches to is not a depth.
fn gives_up_depth(tier: &ConstraintTier) -> bool {
    is_pinned(tier)
        && tier
            .imported_meet
            .as_ref()
            .is_some_and(|stated| !matches!(stated, MeetConstraint::ScaleReference(_)))
}

/// Whether the tier at `index` can adopt its imported meet now, with `blocks` the block of
/// every tier of `design` (`classify_blocks`, aligned with `design.tiers`).
///
/// It can when it has a meet to adopt and the switch leaves its block a tier pinned to a depth.
pub(crate) fn can_adopt_in(design: &Design, blocks: &[Block], index: usize) -> bool {
    let (Some(tier), Some(block)) = (design.tiers.get(index), blocks.get(index)) else {
        return false;
    };
    let another_stays = || {
        design
            .tiers
            .iter()
            .zip(blocks)
            .enumerate()
            .any(|(other, (stays, its_block))| {
                other != index && its_block == block && is_pinned(stays)
            })
    };
    has_meet_to_adopt(tier) && (!gives_up_depth(tier) || another_stays())
}

/// For every tier of `design`, whether its own Adopt can switch it now: it has a meet its file
/// stated that it does not follow yet, and it is not the last tier of its block that is pinned
/// to a depth.
///
/// The tier table offers Adopt on exactly these rows.
#[must_use]
pub fn adoptable(design: &Design) -> Vec<bool> {
    let blocks = classify_blocks(&design.meet_tier_inputs());
    (0..design.tiers.len())
        .map(|index| can_adopt_in(design, &blocks, index))
        .collect()
}

/// The tiers an Adopt of `only` (`None`: every tier) leaves pinned although they have a meet to
/// adopt, each with its block, in tier order.
///
/// Where the Adopt would switch every pinned tier of a block, the first of them in tier order
/// stays pinned: the block keeps one fixed depth and the design keeps its solve. A block that has
/// no pinned tier before the Adopt keeps nothing, because the Adopt does not make it worse.
#[must_use]
pub fn kept_pinned(design: &Design, only: Option<&BTreeSet<usize>>) -> Vec<(usize, Block)> {
    let blocks = classify_blocks(&design.meet_tier_inputs());
    let switches = |index: usize, tier: &ConstraintTier| {
        only.is_none_or(|set| set.contains(&index))
            && has_meet_to_adopt(tier)
            && gives_up_depth(tier)
    };
    let mut kept = Vec::new();
    for block in BLOCKS {
        let mut first_switching = None;
        let mut another_stays = false;
        for (index, (tier, its_block)) in design.tiers.iter().zip(&blocks).enumerate() {
            if *its_block != block || !is_pinned(tier) {
                continue;
            }
            if switches(index, tier) {
                first_switching = first_switching.or(Some(index));
            } else {
                another_stays = true;
            }
        }
        if !another_stays && let Some(index) = first_switching {
            kept.push((index, block));
        }
    }
    kept.sort_unstable_by_key(|&(index, _)| index);
    kept
}

/// The refusal of an Adopt that switches nothing because every tier it was to switch is one of
/// `kept` ([`kept_pinned`]), `None` when `kept` is empty. Its sentence names the tiers and says
/// why they stay pinned.
#[must_use]
pub fn refusal(design: &Design, kept: &[(usize, Block)]) -> Option<EditError> {
    let &(first, block) = kept.first()?;
    let labels: Vec<String> = kept
        .iter()
        .map(|&(index, _)| {
            design
                .tiers
                .get(index)
                .map_or_else(|| label("", index), |tier| label(&tier.name, index))
        })
        .collect();
    let sentence = if let [only] = labels.as_slice() {
        let word = block_word(block);
        format!(
            "{only} stays pinned: it is the only fixed depth of the {word}, and every block \
             needs one. To adopt it, pin another {word} tier to a depth first."
        )
    } else {
        format!(
            "Nothing is adopted: {} are the only fixed depths of their blocks, and every block \
             needs one.",
            listed(&labels)
        )
    };
    Some(
        EditError::at(first, design.tiers.len())
            .because(EditRefusal::LastFixedDepth)
            .with_detail(sentence),
    )
}

/// A block as a word inside a sentence.
const fn block_word(block: Block) -> &'static str {
    match block {
        Block::Crown => "crown",
        Block::Pavilion => "pavilion",
        Block::Girdle => "girdle",
    }
}

/// `names` as a list in a sentence: `P1`, `P1 and G1`, `P1, G1 and C1`.
fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// One tier about to be adopted that is pinned to a depth.
#[derive(Debug, Clone, PartialEq)]
struct PinnedTier {
    /// The tier's position in `design.tiers`.
    index: usize,
    /// The tier's name, to tell that the position still holds the same tier afterwards.
    name: String,
    /// The pinned depth, in design (mast) units.
    mast: f64,
}

/// The pinned depths of the tiers an Adopt is about to switch to their imported meets.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AdoptionBaseline {
    /// The tiers pinned to a depth, in tier order.
    pinned: Vec<PinnedTier>,
    /// How many of the tiers to adopt are not pinned to a depth of their own: another meet or
    /// an authored target sets their depth, so there is no number to compare.
    unpinned: usize,
    /// The positions the Adopt leaves pinned although they have a meet to adopt: each is the
    /// one fixed depth its block keeps ([`kept_pinned`]).
    kept: Vec<usize>,
}

impl AdoptionBaseline {
    /// Reads `design` before an Adopt. `only` restricts it to those tier positions ("Adopt
    /// Sel.", or one row's Adopt); `None` takes every tier ("Adopt All").
    ///
    /// A tier counts when it has an imported meet that it has not adopted yet. One that
    /// already follows its imported meet does not move, so it is left out. The tiers the Adopt
    /// leaves pinned ([`kept_pinned`]) are noted, so the report can name them.
    #[must_use]
    pub fn capture(design: &Design, only: Option<&BTreeSet<usize>>) -> Self {
        let mut baseline = Self {
            kept: kept_pinned(design, only)
                .into_iter()
                .map(|(index, _)| index)
                .collect(),
            ..Self::default()
        };
        for (index, tier) in design.tiers.iter().enumerate() {
            if only.is_some_and(|set| !set.contains(&index)) {
                continue;
            }
            let Some(stated) = &tier.imported_meet else {
                continue;
            };
            if *stated == tier.constraint {
                continue;
            }
            match &tier.constraint {
                MeetConstraint::ScaleReference(mast) if design.tier_target(index).is_none() => {
                    baseline.pinned.push(PinnedTier {
                        index,
                        name: tier.name.clone(),
                        mast: *mast,
                    });
                }
                _ => baseline.unpinned += 1,
            }
        }
        baseline
    }

    /// [`Self::capture`] for the one tier at `index` (a row's own Adopt).
    #[must_use]
    pub fn capture_one(design: &Design, index: usize) -> Self {
        Self::capture(design, Some(&BTreeSet::from([index])))
    }

    /// Whether there is no tier to adopt at all.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.pinned.is_empty() && self.unpinned == 0
    }

    /// Compares the pinned depths with `solved`, a solve of `design` as it is after the Adopt.
    ///
    /// `None` when `solved` is not aligned with `design.tiers`, or when there is nothing to
    /// say: no captured tier is adopted in `design` (the Adopt was undone, or the tiers were
    /// removed or renamed since).
    ///
    /// Lengths are in millimetres when the design's girdle diameter gives a scale, otherwise
    /// a percentage of the stone's size (its largest extent). Measures the solid once.
    #[must_use]
    pub fn report(&self, design: &Design, solved: &[SolvedTier]) -> Option<AdoptionReport> {
        if solved.len() != design.tiers.len() {
            return None;
        }
        let metrics = measure_solid(&design.planes_from_solved(solved));
        let size = metrics
            .as_ref()
            .map(|measured| measured.length_axis.max(measured.total_height));
        let scale = design
            .girdle_diameter_mm
            .zip(metrics.as_ref())
            .and_then(|(girdle_mm, measured)| mm_per_unit(girdle_mm, measured.width_axis));
        self.report_at(design, solved, size, scale)
    }

    /// [`Self::report`] with the stone's `size` and the millimetres per design unit given.
    ///
    /// Without a usable `size` (the stone does not close) the largest pinned depth stands in:
    /// a depth is about half the stone.
    fn report_at(
        &self,
        design: &Design,
        solved: &[SolvedTier],
        size: Option<f64>,
        mm_per_unit: Option<f64>,
    ) -> Option<AdoptionReport> {
        let mut shifts = Vec::new();
        let mut unsolved = 0;
        let mut kept = Vec::new();
        for pinned in &self.pinned {
            let (Some(tier), Some(now)) =
                (design.tiers.get(pinned.index), solved.get(pinned.index))
            else {
                continue;
            };
            if tier.name != pinned.name {
                continue;
            }
            if is_pinned(tier) {
                // Still pinned: the Adopt left it as its block's fixed depth, or it was undone.
                if self.kept.contains(&pinned.index) {
                    kept.push(label(&pinned.name, pinned.index));
                }
                continue;
            }
            let estimated = matches!(
                now.strategy,
                SolveStrategy::LeastSquaresFallback | SolveStrategy::Failed
            );
            if estimated || !now.mast.is_finite() {
                unsolved += 1;
                continue;
            }
            shifts.push(AdoptionShift {
                tier: pinned.index,
                label: label(&pinned.name, pinned.index),
                shift: now.mast - pinned.mast,
            });
        }
        if shifts.is_empty() && unsolved == 0 {
            return None;
        }
        let size = size
            .filter(|size| size.is_finite() && *size > 0.0)
            .unwrap_or_else(|| {
                2.0 * self
                    .pinned
                    .iter()
                    .map(|pinned| pinned.mast.abs())
                    .fold(0.0, f64::max)
            });
        shifts.sort_by(|a, b| {
            b.shift
                .abs()
                .total_cmp(&a.shift.abs())
                .then(a.tier.cmp(&b.tier))
        });
        Some(AdoptionReport {
            shifts,
            unsolved,
            unpinned: self.unpinned,
            kept,
            size,
            mm_per_unit,
        })
    }
}

/// What a person reads for a tier: its name, or `Tier N` for an unnamed one.
fn label(name: &str, index: usize) -> String {
    let name = name.trim();
    if name.is_empty() {
        format!("Tier {}", index + 1)
    } else {
        name.to_string()
    }
}

/// How far one adopted tier's meet lands from the depth it was pinned to.
#[derive(Debug, Clone, PartialEq)]
pub struct AdoptionShift {
    /// The tier's position in `design.tiers`.
    pub tier: usize,
    /// The tier's name, or `Tier N`.
    pub label: String,
    /// The solved depth minus the pinned depth, in design (mast) units. Negative is a deeper
    /// cut.
    pub shift: f64,
}

/// What an Adopt did to the depths of the tiers it switched.
#[derive(Debug, Clone, PartialEq)]
pub struct AdoptionReport {
    /// Every compared tier, the largest move first (ties in tier order).
    pub shifts: Vec<AdoptionShift>,
    /// Adopted tiers whose solved depth is an estimate or a placeholder, so nothing is compared.
    pub unsolved: usize,
    /// Adopted tiers that were not pinned to a depth of their own before.
    pub unpinned: usize,
    /// The tiers the Adopt left pinned although they have a meet to adopt, by name (or
    /// `Tier N`), in tier order: each is the one fixed depth its block keeps.
    pub kept: Vec<String>,
    /// The stone's size (its largest extent), in design units: what a move is a percentage of
    /// when there are no millimetres.
    pub size: f64,
    /// Millimetres per design unit, when the design's girdle diameter gives a scale.
    pub mm_per_unit: Option<f64>,
}

impl AdoptionReport {
    /// A move up to this is no move: the tolerance a meet has
    /// ([`MEET_TOLERANCE_FRACTION`] of the stone's size), which the rounding of a file's
    /// five-decimal depths stays within.
    const fn tolerance(&self) -> f64 {
        MEET_TOLERANCE_FRACTION * self.size
    }

    /// The tiers whose meet lands off the pinned depth, the largest move first.
    #[must_use]
    pub fn off(&self) -> Vec<&AdoptionShift> {
        let tolerance = self.tolerance();
        self.shifts
            .iter()
            .filter(|shift| shift.shift.abs() > tolerance)
            .collect()
    }

    /// Whether the report deserves a warning rather than a plain notice: a tier moved by more
    /// than [`NOTABLE_SHIFT_FRACTION`] of the stone's size, or a tier has no exact solve.
    #[must_use]
    pub fn is_notable(&self) -> bool {
        let limit = NOTABLE_SHIFT_FRACTION * self.size;
        self.unsolved > 0 || self.shifts.iter().any(|shift| shift.shift.abs() > limit)
    }

    /// A move as text: `0.31 mm deeper`, or `0.40 % of the stone's size shallower` without a
    /// scale.
    fn shift_text(&self, shift: f64) -> String {
        let direction = if shift < 0.0 { "deeper" } else { "shallower" };
        let amount = shift.abs();
        match self.mm_per_unit {
            Some(scale) => format!("{} mm {direction}", figure(amount * scale)),
            None if self.size > 0.0 => format!(
                "{} % of the stone's size {direction}",
                figure(100.0 * amount / self.size)
            ),
            None => format!("{amount:.4} in mast units {direction}"),
        }
    }

    /// The report in words, ready for a toast.
    ///
    /// One adopted tier reads `P3's meet lands 0.31 mm deeper than its pinned depth.`; several
    /// read `2 of 12 meets land off their pinned depths: P3 0.31 mm deeper, C2 0.050 mm
    /// shallower.`, naming at most three and counting the rest. A sentence each follows for
    /// tiers without an exact solve, for tiers that were not pinned, and for the tiers that
    /// stayed pinned as the fixed depth of their block (`P1 stays pinned, because every block
    /// needs one fixed depth.`).
    #[must_use]
    pub fn sentence(&self) -> String {
        let mut sentences: Vec<String> = Vec::new();
        let off = self.off();
        if let [only] = self.shifts.as_slice() {
            sentences.push(if off.is_empty() {
                format!("{}'s meet lands on its pinned depth.", only.label)
            } else {
                format!(
                    "{}'s meet lands {} than its pinned depth.",
                    only.label,
                    self.shift_text(only.shift)
                )
            });
        } else if !self.shifts.is_empty() {
            sentences.push(if off.is_empty() {
                format!(
                    "All {} meets land on their pinned depths.",
                    self.shifts.len()
                )
            } else {
                let named: Vec<String> = off
                    .iter()
                    .take(NAMED_SHIFTS)
                    .map(|shift| format!("{} {}", shift.label, self.shift_text(shift.shift)))
                    .collect();
                let rest = off.len().saturating_sub(NAMED_SHIFTS);
                let more = if rest > 0 {
                    format!(" and {rest} more")
                } else {
                    String::new()
                };
                format!(
                    "{} of {} meets land off their pinned depths: {}{more}.",
                    off.len(),
                    self.shifts.len(),
                    named.join(", ")
                )
            });
        }
        match self.unsolved {
            0 => {}
            1 => sentences.push(
                "1 adopted tier has no exact solve, so its depth is not compared.".to_string(),
            ),
            count => sentences.push(format!(
                "{count} adopted tiers have no exact solve, so their depths are not compared."
            )),
        }
        match self.unpinned {
            0 => {}
            1 => sentences.push(
                "1 adopted tier was not pinned to a depth, so it has nothing to compare."
                    .to_string(),
            ),
            count => sentences.push(format!(
                "{count} adopted tiers were not pinned to a depth, so they have nothing to \
                 compare."
            )),
        }
        match self.kept.as_slice() {
            [] => {}
            [only] => sentences.push(format!(
                "{only} stays pinned, because every block needs one fixed depth."
            )),
            several => sentences.push(format!(
                "{} stay pinned, because every block needs one fixed depth.",
                listed(several)
            )),
        }
        sentences.join(" ")
    }
}

/// A figure with the digits it needs: two decimals from 0.1 up, three below.
fn figure(value: f64) -> String {
    if value < 0.1 {
        format!("{value:.3}")
    } else {
        format!("{value:.2}")
    }
}
