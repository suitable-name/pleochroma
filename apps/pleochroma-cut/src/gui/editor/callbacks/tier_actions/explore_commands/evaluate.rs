//! What the inputs of a command come to: the builders and the whole gate, run on a worker.

use pleochroma::geometry::meet_solver::Block;
use pleochroma_cut_core::{
    Design,
    explore::{
        BaseAnalysis, BuildRefusal, GateRules, MoveFamily, Seed, check_stone,
        moves::{
            break_facets::{self, BreakParams},
            culet::{self, CuletParams},
            merge::{self, MergeParams},
            split::{self, SplitParams, split_index_sets},
        },
    },
};
use pleochroma_editor::view_model::row_format::full_angle_text;

use super::{
    facts::{
        angle_floor, ceil_tenth, corner_label, floor_text, lowest_pavilion_angle, make_unique,
        new_tier_code, read_angle,
    },
    types::{
        ANGLE_NOT_A_NUMBER, Candidate, Choices, Command, Inputs, NO_CORNER_PLACEHOLDER,
        NO_MEET_PLACEHOLDER, NO_TIER_TEXT, Outcome, Ready, Refusal, Verdict,
    },
};

/// The most corners listed under "Meet At".
const MEET_CHOICES: usize = 5;

/// `seed` passed through the whole gate: the gated design, or why not.
fn gated(base: &BaseAnalysis, seed: &Seed, family: MoveFamily) -> Result<Design, Refusal> {
    match check_stone(base, &seed.design, family, GateRules::default()) {
        Ok(stone) => Ok(stone.design),
        Err(failure) => Err(Refusal::of(&BuildRefusal::Gate(failure), &seed.design)),
    }
}

/// The verdict for one built seed.
fn single_verdict(
    base: &BaseAnalysis,
    built: Result<Seed, BuildRefusal>,
    family: MoveFamily,
    words: (String, String),
) -> Verdict {
    match built {
        Err(refusal) => Verdict::Refused(Refusal::of(&refusal, &base.design)),
        Ok(seed) => match gated(base, &seed, family) {
            Ok(design) => Verdict::Ready(Box::new(Ready {
                design,
                history_label: words.0,
                done_text: words.1,
            })),
            Err(refusal) => Verdict::Refused(refusal),
        },
    }
}

/// Builds every corner rank the builder offers, up to [`MEET_CHOICES`].
///
/// A rank with no corner is skipped; any other refusal does not depend on the rank and ends the
/// list. Returns the corners found and, when there are none, why.
fn enumerate(
    mut build_rank: impl FnMut(usize) -> Result<Seed, BuildRefusal>,
) -> (Vec<Candidate>, Option<BuildRefusal>) {
    let mut found: Vec<Candidate> = Vec::new();
    let mut refusal: Option<BuildRefusal> = None;
    for rank in 0..MEET_CHOICES {
        match build_rank(rank) {
            Ok(seed) => {
                let label = corner_label(&seed);
                found.push(Candidate { label, seed });
            }
            Err(BuildRefusal::NoCorner) => {
                refusal.get_or_insert(BuildRefusal::NoCorner);
            }
            Err(other) => {
                refusal = Some(other);
                break;
            }
        }
    }
    (found, refusal)
}

/// The words of the undo step and the toast for a seed of `command`.
fn add_words(command: Command, seed: &Seed) -> (String, String) {
    let code = new_tier_code(seed);
    match command {
        Command::Break => (
            "Add break facets".to_owned(),
            format!("Added break facets as {code}. Undo takes them back."),
        ),
        _ => (
            "Add culet facets".to_owned(),
            format!("Added culet facets as {code}. Undo takes them back."),
        ),
    }
}

/// Picks the corner to show among the ones found and gates it.
///
/// With `keep` set only that corner is tried, as the user chose it. Otherwise the corners are tried
/// in order and the first that passes the gate is shown; when none does, the first refusal stands.
fn choose(
    mut out: Outcome,
    base: &BaseAnalysis,
    command: Command,
    found: &[Candidate],
    refusal: Option<&BuildRefusal>,
    keep: Option<usize>,
) -> Outcome {
    if found.is_empty() {
        out.meets_enabled = false;
        out.inputs.meet = 0;
        let (placeholder, reason) = match refusal {
            Some(other) if *other != BuildRefusal::NoCorner => {
                (NO_MEET_PLACEHOLDER, refusal_for(base, other, command))
            }
            _ => (NO_CORNER_PLACEHOLDER, Refusal::no_meet_point(&base.design)),
        };
        placeholder.clone_into(&mut out.meets_placeholder);
        return out.refused(reason);
    }
    out.meets = make_unique(found.iter().map(|one| one.label.clone()).collect());
    out.meets_enabled = true;
    let order: Vec<usize> = keep
        .filter(|&at| at < found.len())
        .map_or_else(|| (0..found.len()).collect(), |at| vec![at]);
    let mut first_failure: Option<(usize, Refusal)> = None;
    for at in order {
        let Some(candidate) = found.get(at) else {
            continue;
        };
        match gated(base, &candidate.seed, command.family()) {
            Ok(design) => {
                let (history_label, done_text) = add_words(command, &candidate.seed);
                out.inputs.meet = at;
                out.verdict = Verdict::Ready(Box::new(Ready {
                    design,
                    history_label,
                    done_text,
                }));
                return out;
            }
            Err(failure) => {
                if first_failure.is_none() {
                    first_failure = Some((at, failure));
                }
            }
        }
    }
    let (at, failure) = first_failure.unwrap_or_else(|| (0, Refusal::no_meet_point(&base.design)));
    out.inputs.meet = at;
    out.refused(failure)
}

/// The popover's sentence for a refusal of the builder of `command`.
fn refusal_for(base: &BaseAnalysis, refusal: &BuildRefusal, command: Command) -> Refusal {
    if *refusal == BuildRefusal::NotApplicable {
        let text = if command == Command::Break {
            "This side has no wide main tier that reaches the girdle."
        } else {
            "This design has no pavilion facets to cut into."
        };
        return Refusal {
            text: text.to_owned(),
            on_angle: false,
            not_applicable: true,
        };
    }
    Refusal::of(refusal, &base.design)
}

/// The outcome of Add Culet Facets and Add Break Facets for `inputs`.
fn evaluate_add(
    base: &BaseAnalysis,
    choices: &Choices,
    inputs: &Inputs,
    keep: Option<usize>,
    command: Command,
) -> Outcome {
    let mut out = Outcome::blank(inputs);
    let crown = command == Command::Break && inputs.side == 1;
    let (block, side) = if crown {
        (Block::Crown, 1)
    } else {
        (Block::Pavilion, 0)
    };
    out.index_labels = choices.labels.get(side).cloned().unwrap_or_default();
    out.angle_hint = if crown {
        "from the horizontal".to_owned()
    } else {
        format!("at least {:.1}\u{b0}", ceil_tenth(angle_floor(base)))
    };
    let Some(angle) = read_angle(&inputs.angle_text) else {
        return out.refused(Refusal::angle(ANGLE_NOT_A_NUMBER));
    };
    if !crown && angle < angle_floor(base) {
        return out.refused(Refusal::angle(floor_text(base)));
    }
    let Some(set) = choices.set(side, inputs.index_set) else {
        return out.refused(Refusal::of(&BuildRefusal::NoIndexSet, &base.design));
    };
    let (found, refusal) = if command == Command::Culet {
        let Some(lowest) = lowest_pavilion_angle(base) else {
            return out.refused(refusal_for(base, &BuildRefusal::NotApplicable, command));
        };
        if angle >= lowest {
            return out.refused(Refusal::angle(format!(
                "The angle must be below {lowest:.2}\u{b0}, the lowest pavilion angle."
            )));
        }
        enumerate(|rank| {
            culet::build(
                base,
                &CuletParams {
                    index_set: set.to_vec(),
                    shallower_by_deg: lowest - angle,
                    corner_rank: rank,
                },
            )
        })
    } else {
        let signed = if crown { angle } else { -angle };
        enumerate(|rank| {
            break_facets::build(
                base,
                &BreakParams {
                    block,
                    index_set: set.to_vec(),
                    angle_deg: signed,
                    corner_rank: rank,
                },
            )
        })
    };
    choose(out, base, command, &found, refusal.as_ref(), keep)
}

/// The line under a split's fields: what the pair of tiers will be.
fn split_note(design: &Design, tier: usize, teeth: i32, code: &str) -> String {
    let word = if teeth == 1 { "tooth" } else { "teeth" };
    match split_index_sets(design, tier, teeth) {
        Some((own, Some(_))) => format!(
            "{code} becomes two tiers of {} facets, {teeth} {word} either side.",
            own.len()
        ),
        Some((own, None)) => format!(
            "{code} stays one tier and holds both sets, {} facets, {teeth} {word} either side.",
            own.len()
        ),
        None => String::new(),
    }
}

/// The toast after a split: how many tiers came out of it.
pub(super) fn split_done_text(code: &str, survivors: usize) -> String {
    if survivors >= 2 {
        format!("Split {code} into two tiers. Undo takes it back.")
    } else {
        format!("Split {code}; it stays one tier. Undo takes it back.")
    }
}

/// The note under a split's fields and the words of its undo step and toast.
///
/// The toast names the tiers that survive, as the note does; both come
/// from the same `split_index_sets` answer.
pub(super) fn split_texts(
    design: &Design,
    tier: usize,
    teeth: i32,
    code: &str,
) -> (String, (String, String)) {
    let survivors = split_index_sets(design, tier, teeth)
        .map_or(1, |(_, second)| 1 + usize::from(second.is_some()));
    (
        split_note(design, tier, teeth, code),
        (format!("Split {code}"), split_done_text(code, survivors)),
    )
}

/// How far a typed angle turns the pair away from the tier's own angle, in degrees of steepness. The
/// number of the untouched field gives 0, so a split keeps the angle bit for bit.
pub(super) fn split_offset(old_deg: f64, typed: f64) -> f64 {
    match read_angle(&full_angle_text(old_deg)) {
        Some(own) if own.to_bits() == typed.to_bits() => 0.0,
        _ => typed - old_deg.abs(),
    }
}

/// The outcome of Split Tier for `inputs`.
pub(super) fn evaluate_split(base: &BaseAnalysis, tier: usize, inputs: &Inputs) -> Outcome {
    let mut out = Outcome::blank(inputs);
    "for both new tiers".clone_into(&mut out.angle_hint);
    let Some(old) = base.design.tiers.get(tier) else {
        return out.refused(Refusal::general(NO_TIER_TEXT));
    };
    if base.block_of(tier) != Some(Block::Pavilion) {
        return out.refused(Refusal::general("Only a pavilion tier can be split."));
    }
    let code = base.code_of(tier).unwrap_or("The tier").to_owned();
    let Some(angle) = read_angle(&inputs.angle_text) else {
        return out.refused(Refusal::angle(ANGLE_NOT_A_NUMBER));
    };
    let offset = split_offset(old.angle_deg, angle);
    if offset != 0.0 && angle < angle_floor(base) {
        return out.refused(Refusal::angle(floor_text(base)));
    }
    let params = SplitParams {
        tier,
        teeth: inputs.teeth,
        angle_offset_deg: offset,
    };
    let (note, words) = split_texts(&base.design, tier, inputs.teeth, &code);
    out.note = note;
    out.verdict = single_verdict(base, split::build(base, &params), MoveFamily::Split, words);
    out
}

/// The line under the merge list: what the merged tier will be.
fn merge_note(base: &BaseAnalysis, seed: &Seed, tier: usize, partner: usize) -> String {
    let kept = base.code_of(tier).unwrap_or("The tier");
    let merged = base.code_of(partner).unwrap_or("the other tier");
    let angle = seed.params.angle_deg.map_or(0.0, f64::abs);
    format!(
        "{kept} and {merged} become one tier of {} facets at {angle:.2}\u{b0}.",
        seed.params.index_set.len()
    )
}

/// The outcome of Merge with for `inputs`.
fn evaluate_merge(base: &BaseAnalysis, tier: usize, choices: &Choices, inputs: &Inputs) -> Outcome {
    let mut out = Outcome::blank(inputs);
    let Some(&partner) = choices.partners.get(inputs.partner) else {
        return out.refused(Refusal::of(&BuildRefusal::NoMergePartner, &base.design));
    };
    let built = merge::build(base, &MergeParams { tier, partner });
    if let Ok(seed) = &built {
        out.note = merge_note(base, seed, tier, partner);
    }
    let kept = base.code_of(tier).unwrap_or("the tier");
    let merged = base.code_of(partner).unwrap_or("the other tier");
    let words = (
        format!("Merge {kept} with {merged}"),
        format!("Merged {merged} into {kept}. Undo takes it back."),
    );
    out.verdict = single_verdict(base, built, MoveFamily::Merge, words);
    out
}

/// The outcome of `command` for `inputs`.
pub(super) fn evaluate(
    base: &BaseAnalysis,
    command: Command,
    tier: usize,
    choices: &Choices,
    inputs: &Inputs,
    keep: Option<usize>,
) -> Outcome {
    match command {
        Command::Culet | Command::Break => evaluate_add(base, choices, inputs, keep, command),
        Command::Split => evaluate_split(base, tier, inputs),
        Command::Merge => evaluate_merge(base, tier, choices, inputs),
    }
}
