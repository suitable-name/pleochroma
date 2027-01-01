//! What adopting imported meets does to the depths.
//!
//! An imported design pins every tier to the depth its file recorded and keeps the file's meet
//! instruction aside ([`pleochroma_cut_core::ConstraintTier::imported_meet`]). The two do not
//! always agree: the meet the solver finds for the instruction can land at another depth than
//! the recorded one. Adopt replaces the whole rule, including targets and picked corners.
//! Only a previous numeric mast gives a signed movement to compare.
//!
//! [`AdoptionBaseline::capture`] records the offered tiers before the edit, and
//! [`AdoptionBaseline::report`] compares the tiers that switched. Each UI calls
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
//! Adopt leaves pinned, [`adopt_all_targets`] names the rows an Adopt All switches, [`adoptable`]
//! says which tiers can adopt at all, and the report names the tiers that stayed pinned
//! ([`AdoptionReport::kept`]).

use crate::{
    depth_rule::{DepthSource, depth_source, fixes_depth},
    tier_label::{flat_labels, message_label_in},
};
use pleochroma::{
    geometry::{
        meet_solver::{Block, MeetConstraint, SolveStrategy, SolvedTier, classify_blocks},
        stone_metrics::measure_solid,
    },
    render_setup::anchor_width_of,
};
use pleochroma_cut_core::{
    ConstraintTier, Design, EditError, EditRefusal, MEET_TOLERANCE_FRACTION, TierId, mm_per_unit,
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

/// The stated rule the tier does not yet follow. Replacing a target or
/// a picked corner counts even when the underlying constraint is identical.
pub(crate) fn unadopted_meet(design: &Design, index: usize) -> Option<&MeetConstraint> {
    let tier = design.tiers.get(index)?;
    tier.imported_meet.as_ref().filter(|stated| {
        **stated != tier.constraint
            || matches!(depth_source(design, index), Some(DepthSource::Target(_)))
            || design.tier_meet_pick(index).is_some()
    })
}

/// Whether this single-row switch leaves a fixed depth in its block.
pub(crate) fn can_adopt_in(design: &Design, blocks: &[Block], index: usize) -> bool {
    let (Some(stated), Some(block)) = (unadopted_meet(design, index), blocks.get(index)) else {
        return false;
    };
    matches!(stated, MeetConstraint::ScaleReference(_))
        || !fixes_depth(design, index)
        || blocks.iter().enumerate().any(|(other, its_block)| {
            other != index && its_block == block && fixes_depth(design, other)
        })
}

/// For every tier of `design`, whether its own Adopt can switch it now: it has a meet its file
/// stated that it does not follow yet, and the change does not take away the
/// last fixed depth of its block.
///
/// The tier table offers Adopt on exactly these rows.
#[must_use]
pub fn adoptable(design: &Design) -> Vec<bool> {
    let blocks = classify_blocks(&design.meet_tier_inputs());
    (0..design.tiers.len())
        .map(|index| can_adopt_in(design, &blocks, index))
        .collect()
}

/// The rows "Adopt all" switches on `design`, in tier order.
///
/// Every tier in `only` (`None`: every tier) that still has an imported meet it does not
/// follow and is not one of the tiers the Adopt leaves pinned ([`kept_pinned`]). The session's
/// Adopt All builds its edits from these rows, so a lesson that judges whether Adopt All has
/// work left counts the same tiers.
#[must_use]
pub fn adopt_all_targets(design: &Design, only: Option<&BTreeSet<usize>>) -> Vec<usize> {
    let kept = kept_pinned(design, only);
    (0..design.tiers.len())
        .filter(|&index| only.is_none_or(|set| set.contains(&index)))
        .filter(|&index| unadopted_meet(design, index).is_some())
        .filter(|&index| !kept.iter().any(|&(stays, _)| stays == index))
        .collect()
}

/// The tiers an Adopt of `only` (`None`: every tier) leaves pinned although they have a meet to
/// adopt, each with its block, in tier order.
///
/// A target or a scale fixes depth, including a new scale supplied by the Adopt.
/// When a block would lose its last fixed depth, it keeps the first such tier.
#[must_use]
pub fn kept_pinned(design: &Design, only: Option<&BTreeSet<usize>>) -> Vec<(usize, Block)> {
    let blocks = classify_blocks(&design.meet_tier_inputs());
    let mut kept = Vec::new();
    for block in BLOCKS {
        let mut first_switching = None;
        let mut another_stays = false;
        for (index, its_block) in blocks.iter().enumerate() {
            if *its_block != block {
                continue;
            }
            let stated = only
                .is_none_or(|set| set.contains(&index))
                .then(|| unadopted_meet(design, index))
                .flatten();
            let fixed = fixes_depth(design, index);
            if stated.map_or(fixed, |rule| {
                matches!(rule, MeetConstraint::ScaleReference(_))
            }) {
                another_stays = true;
                break;
            }
            if fixed {
                first_switching = first_switching.or(Some(index));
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
    let codes = flat_labels(&design.tiers);
    let labels: Vec<String> = kept
        .iter()
        .map(|&(index, _)| message_label_in(design, &codes, index))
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

/// The identity, old depth source and intended rule of an offered tier.
#[derive(Debug, Clone, PartialEq)]
struct OfferedTier {
    index: usize,
    id: Option<TierId>,
    // A manually assembled schedule can lack IDs. Require the exact row there,
    // allowing only the intended change of constraint.
    unidentified: Option<Box<ConstraintTier>>,
    name: String,
    prior: DepthSource,
    stated: MeetConstraint,
    kept: bool,
}

impl OfferedTier {
    fn position(&self, design: &Design) -> Option<usize> {
        if let Some(id) = self.id {
            return if design.tier_id_at(self.index) == Some(id) {
                Some(self.index)
            } else {
                design.index_of_tier_id(id)
            };
        }
        let original = self.unidentified.as_deref()?;
        let current = design.tiers.get(self.index)?;
        let mut expected = original.clone();
        expected.constraint.clone_from(&self.stated);
        (design.tier_id_at(self.index).is_none() && (current == original || *current == expected))
            .then_some(self.index)
    }
}

/// The tiers in scope for Adopt, including any fixed depths the block keeps.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AdoptionBaseline {
    offered: Vec<OfferedTier>,
}

impl AdoptionBaseline {
    /// Captures tiers with an outstanding stated instruction. `only` restricts
    /// the offer to one row or the selected rows. `None` takes every tier.
    #[must_use]
    pub fn capture(design: &Design, only: Option<&BTreeSet<usize>>) -> Self {
        let kept = kept_pinned(design, only);
        let offered = design
            .tiers
            .iter()
            .enumerate()
            .filter(|(index, _)| only.is_none_or(|set| set.contains(index)))
            .filter_map(|(index, tier)| {
                let stated = unadopted_meet(design, index)?.clone();
                let id = design.tier_id_at(index);
                Some(OfferedTier {
                    index,
                    id,
                    unidentified: id.is_none().then(|| Box::new(tier.clone())),
                    name: tier.name.clone(),
                    prior: depth_source(design, index)?,
                    stated,
                    kept: kept.iter().any(|&(at, _)| index == at),
                })
            })
            .collect();
        Self { offered }
    }

    /// [`Self::capture`] for the one tier at `index` (a row's own Adopt).
    #[must_use]
    pub fn capture_one(design: &Design, index: usize) -> Self {
        Self::capture(design, Some(&BTreeSet::from([index])))
    }

    /// Whether there is no tier to adopt at all.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.offered.is_empty()
    }

    /// Compares the tiers that now follow their stated rule. Pass an empty
    /// slice without a solve. Without a usable solve, including a failed row
    /// or too many planes, explicit scales compare directly, while meets
    /// without an exact depth count as unsolved. A misaligned solve is rejected.
    ///
    /// Reports kept anchors even when nothing switched. Returns `None` when
    /// no adopted or kept tier remains. Measures the solid once for the size
    /// and the scale in millimetres, when a girdle width is available.
    #[must_use]
    pub fn report(&self, design: &Design, solved: &[SolvedTier]) -> Option<AdoptionReport> {
        if !solved.is_empty() && solved.len() != design.tiers.len() {
            return None;
        }
        if solved.is_empty() || !crate::solve_policy::usable_geometry(design, solved) {
            return self.report_at(design, &[], None, None);
        }
        let masts = pleochroma_cut_core::AlignedMasts::new(design, solved)?;
        let metrics = measure_solid(&design.planes_from_aligned(&masts));
        let size = metrics
            .as_ref()
            .map(|measured| measured.length_axis.max(measured.total_height));
        let scale = design
            .girdle_diameter_mm
            .zip(metrics.as_ref().and_then(anchor_width_of))
            .and_then(|(girdle_mm, width)| mm_per_unit(girdle_mm, width));
        self.report_at(design, solved, size, scale)
    }

    /// [`Self::report`] with the stone's `size` and the millimetres per design unit given.
    ///
    /// A missing size leaves movement in mast units.
    fn report_at(
        &self,
        design: &Design,
        solved: &[SolvedTier],
        size: Option<f64>,
        mm_per_unit: Option<f64>,
    ) -> Option<AdoptionReport> {
        let codes = flat_labels(&design.tiers);
        let mut shifts = Vec::new();
        let mut unsolved = 0;
        let mut kept = Vec::new();
        let mut unpinned = 0;
        for offered in &self.offered {
            let Some(index) = offered.position(design) else {
                continue;
            };
            let Some(tier) = design.tiers.get(index) else {
                continue;
            };
            if tier.name != offered.name || tier.imported_meet.as_ref() != Some(&offered.stated) {
                continue;
            }
            if unadopted_meet(design, index).is_some() {
                if offered.kept && depth_source(design, index) == Some(offered.prior) {
                    kept.push(message_label_in(design, &codes, index));
                }
                continue;
            }
            let DepthSource::Depth(mast) = offered.prior else {
                unpinned += 1;
                continue;
            };
            if !mast.is_finite() {
                unpinned += 1;
                continue;
            }
            let now = match offered.stated {
                MeetConstraint::ScaleReference(depth) => Some(depth),
                _ => solved
                    .get(index)
                    .filter(|row| {
                        !matches!(
                            row.strategy,
                            SolveStrategy::LeastSquaresFallback | SolveStrategy::Failed
                        )
                    })
                    .map(|row| row.mast),
            };
            let Some(shift) = now
                .map(|depth| depth - mast)
                .filter(|delta| delta.is_finite())
            else {
                unsolved += 1;
                continue;
            };
            shifts.push(AdoptionShift {
                tier: index,
                label: message_label_in(design, &codes, index),
                shift,
            });
        }
        if shifts.is_empty() && unsolved == 0 && unpinned == 0 && kept.is_empty() {
            return None;
        }
        let size = size
            .filter(|size| size.is_finite() && *size > 0.0)
            .unwrap_or(0.0);
        shifts.sort_by(|a, b| {
            b.shift
                .abs()
                .total_cmp(&a.shift.abs())
                .then(a.tier.cmp(&b.tier))
        });
        Some(AdoptionReport {
            shifts,
            unsolved,
            unpinned,
            kept,
            size,
            mm_per_unit: mm_per_unit.filter(|scale| scale.is_finite() && *scale > 0.0),
        })
    }
}

/// How far one adopted tier's meet lands from the depth it was pinned to.
#[derive(Debug, Clone, PartialEq)]
pub struct AdoptionShift {
    /// The tier's position in `design.tiers`.
    pub tier: usize,
    /// The tier's name in a message: its own name, or `tier N (code)` for an unnamed or
    /// old-style tier (the tier table's Name column rule).
    pub label: String,
    /// The adopted depth minus the pinned depth, in design (mast) units. Negative is a deeper
    /// cut.
    pub shift: f64,
}

/// What an Adopt did to the depths of the tiers it switched.
#[derive(Debug, Clone, PartialEq)]
pub struct AdoptionReport {
    /// Every compared tier, the largest move first (ties in tier order).
    pub shifts: Vec<AdoptionShift>,
    /// Adopted tiers without an exact solve or a finite depth difference.
    pub unsolved: usize,
    /// Adopted tiers whose previous rule supplied no comparable numeric mast.
    pub unpinned: usize,
    /// The tiers the Adopt left pinned although they have a meet to adopt, by their message
    /// name (own name, or `tier N (code)` for an unnamed or old-style tier), in tier order:
    /// each is the one fixed depth its block keeps.
    pub kept: Vec<String>,
    /// The stone's measured size (its largest extent), in design units: what a move is a percentage of
    /// when there are no millimetres. Zero when no size could be measured.
    pub size: f64,
    /// Millimetres per design unit, when the design's girdle width gives a scale.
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
    /// Without a measured size, show every nonzero movement.
    #[must_use]
    pub fn off(&self) -> Vec<&AdoptionShift> {
        let tolerance = self.tolerance();
        self.shifts
            .iter()
            .filter(|shift| shift.shift.abs() > tolerance)
            .collect()
    }

    /// Whether the report deserves a warning rather than a plain notice: a tier moved by more
    /// than [`NOTABLE_SHIFT_FRACTION`] of the measured size, or a tier lacks a usable
    /// result. Without an extent there is no relative threshold.
    #[must_use]
    pub fn is_notable(&self) -> bool {
        let limit = NOTABLE_SHIFT_FRACTION * self.size;
        self.unsolved > 0
            || (self.size > 0.0 && self.shifts.iter().any(|shift| shift.shift.abs() > limit))
    }

    /// A move as text: `0.31 mm deeper`, or `0.40 % of the stone's size shallower` without a
    /// scale.
    fn shift_text(&self, shift: f64) -> String {
        let direction = if shift < 0.0 { "deeper" } else { "shallower" };
        let amount = shift.abs();
        if let Some(scale) = self.mm_per_unit {
            let mm = amount * scale;
            if mm.is_finite() && mm >= 0.0005 {
                return format!("{} mm {direction}", figure(mm));
            }
        } else if self.size > 0.0 {
            let percent = amount / self.size * 100.0;
            if percent.is_finite() && percent >= 0.0005 {
                return format!("{} % of the stone's size {direction}", figure(percent));
            }
        }
        if amount < 0.000_05 {
            format!("{amount:e} in mast units {direction}")
        } else {
            format!("{amount:.4} in mast units {direction}")
        }
    }

    /// The report in words, ready for a toast.
    ///
    /// One adopted tier reads `P3's meet lands 0.31 mm deeper than its pinned depth.`; several
    /// read `2 of 12 meets land off their pinned depths: P3 0.31 mm deeper, C2 0.050 mm
    /// shallower.`, naming at most three and counting the rest. A sentence each follows for
    /// tiers without an exact solve, for tiers without a previous numeric mast, and for tiers that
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
            1 => sentences.push("1 adopted tier had no numeric mast to compare.".to_string()),
            count => sentences.push(format!(
                "{count} adopted tiers had no numeric mast to compare."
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
