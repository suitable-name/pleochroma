//! The one sentence of a path: what the move does, its main effect and the
//! largest cost whose figure is worse past its noise band.

use super::{
    NO_GAIN_TEXT, NOTHING_ELSE_TEXT, PERCENT, counted_f64, default_region, factor_percent_is_zero,
    family_title, fired, lower_first, move_phrase, weakness_name, whole,
};
use crate::{
    explore_view::figures::{Direction, FigureSpec, best_gain, cost_spec, target_figure},
    figure_change::signed,
    live_deltas::DeltaTone,
};
use pleochroma_cut_core::explore::{
    Cost, GuardedFigure, MoveFamily, MoveParams, Path, PathFigures, Region, Weakness, WeaknessKind,
    applied_tier_params,
};

/// Below this value, in percent, a window or a dark patch is "closed".
const CLOSED_BELOW_PERCENT: f64 = 1.0;

/// The value stored under `key` in the `extra` of a move's parameters.
fn extra_value(params: &MoveParams, key: &str) -> Option<f64> {
    params
        .extra
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, value)| *value)
}

/// How many facets M1, M4 and M7 add, or `None` when the move gives no count above zero.
///
/// M1 puts the number of facets in `count_change`; M4 and M7 put it in `extra` under "facets"
/// (their `count_change` counts the one tier). A named count that rounds to zero is no count and
/// the index set's length is the fallback; when neither gives a count above zero the move has no
/// usable count.
fn facets_count(params: &MoveParams) -> Option<f64> {
    let named = match params.family {
        MoveFamily::Culet => params
            .count_change
            .filter(|count| *count > 0)
            .map(f64::from),
        _ => extra_value(params, "facets").map(f64::abs),
    };
    let count = named
        .filter(|count| count.round() >= 1.0)
        .unwrap_or(params.index_set.len() as f64);
    (count.round() >= 1.0).then_some(count)
}

/// " at 38.5°" when the move names an angle; the sign of a pavilion angle is not printed.
fn at_angle(params: &MoveParams) -> String {
    params
        .angle_deg
        .map_or_else(String::new, |angle| format!(" at {:.1}\u{b0}", angle.abs()))
}

/// "Adds 10 culet facets at 38.5°", or "Adds star facets" when the move gives no usable count.
fn adds_text(params: &MoveParams, kind: &str) -> String {
    let count = facets_count(params).map_or_else(
        || format!("{kind} facets"),
        |count| counted_f64(count, &format!("{kind} facet"), &format!("{kind} facets")),
    );
    format!("Adds {count}{}", at_angle(params))
}

/// A value rounded to a whole number as text; a value that rounds to zero has no sign.
pub(in crate::explore_view) fn whole_f64(value: f64) -> String {
    let rounded = value.round();
    if rounded == 0.0 {
        "0".to_owned()
    } else {
        format!("{rounded:.0}")
    }
}

/// The percent a factor on tan(angle) raises or lowers, as a whole number.
pub(in crate::explore_view) fn factor_percent(factor: f64) -> String {
    whole_f64(((factor - 1.0) * 100.0).abs())
}

/// The code of the first tier a move names, or a plain word when it names none.
fn first_code(params: &MoveParams) -> String {
    params
        .tier_codes
        .first()
        .cloned()
        .unwrap_or_else(|| "the tier".to_owned())
}

/// A tier is split into two narrower ones.
///
/// On a mirror axis no tier is added and the old tier holds the new facets (`count_change` 0, the
/// facets in `extra` under "`facets_added`"); otherwise a new tier is added (`count_change` 1) and
/// the first code is its own. One added facet reads "1 more facet"; a count that rounds to zero
/// falls to "into two tiers".
fn split_text(params: &MoveParams) -> String {
    let code = first_code(params);
    match extra_value(params, "facets_added") {
        Some(added) if added.abs().round() >= 1.0 => format!(
            "Splits tier {code} into narrower facets, {}{}",
            counted_f64(added, "more facet", "more facets"),
            at_angle(params)
        ),
        _ => format!("Splits tier {code} into two tiers{}", at_angle(params)),
    }
}

/// Describes the supplied parameters as recorded. For a seed this gives the proposed move.
/// Use [`path_sentence`] for the design a path delivers after refinement.
///
/// "Adds 10 culet facets at 38.5°", "Makes the table 15 % smaller", "Raises the crown by 8 %",
/// "Removes tier P3", "Merges C2 and C3". Reads only the fields of [`MoveParams`] that the family
/// documents; a family whose fields are missing, or whose change rounds to zero percent, gets a
/// plain sentence that names the family ("Adds star facets", "Changes the table size", "Changes
/// the crown angles").
#[must_use]
pub fn move_description(params: &MoveParams) -> String {
    match params.family {
        MoveFamily::Culet => adds_text(params, "culet"),
        MoveFamily::Star => adds_text(params, "star"),
        MoveFamily::BreakFacets => adds_text(params, "break"),
        MoveFamily::Split => split_text(params),
        MoveFamily::Table => match params.amount {
            Some(change) if change.round() == 0.0 => "Changes the table size".to_owned(),
            Some(change) if change < 0.0 => {
                format!(
                    "Makes the table {}{PERCENT} smaller",
                    whole_f64(change.abs())
                )
            }
            Some(change) => {
                format!(
                    "Makes the table {}{PERCENT} larger",
                    whole_f64(change.abs())
                )
            }
            None => "Changes the table size".to_owned(),
        },
        MoveFamily::Crown => match params.amount {
            Some(factor) if factor_percent_is_zero(factor) => "Changes the crown angles".to_owned(),
            Some(factor) if factor > 1.0 => {
                format!("Raises the crown by {}{PERCENT}", factor_percent(factor))
            }
            Some(factor) => format!("Lowers the crown by {}{PERCENT}", factor_percent(factor)),
            None => "Changes the crown angles".to_owned(),
        },
        MoveFamily::Pavilion => match params.amount {
            Some(factor) if factor_percent_is_zero(factor) => {
                "Changes the pavilion angles".to_owned()
            }
            Some(factor) if factor > 1.0 => {
                format!(
                    "Deepens the pavilion by {}{PERCENT}",
                    factor_percent(factor)
                )
            }
            Some(factor) => format!(
                "Makes the pavilion {}{PERCENT} shallower",
                factor_percent(factor)
            ),
            None => "Changes the pavilion angles".to_owned(),
        },
        _ => other_description(params),
    }
}

/// Girdle facets added or a tier removed (`count_change` counts tiers, `extra` "facets" facets).
///
/// One facet reads "Adds 1 girdle facet" / "Removes 1 girdle facet"; a facet count that rounds to
/// zero falls to "Changes the girdle facets".
fn girdle_text(params: &MoveParams) -> String {
    let facets = extra_value(params, "facets").map(f64::abs);
    match (params.count_change, facets) {
        (Some(change), Some(count)) if change > 0 && count.round() >= 1.0 => {
            format!(
                "Adds {}",
                counted_f64(count, "girdle facet", "girdle facets")
            )
        }
        (Some(change), Some(count)) if change < 0 && count.round() >= 1.0 => {
            format!(
                "Removes {}",
                counted_f64(count, "girdle facet", "girdle facets")
            )
        }
        (Some(change), None) if change > 0 => "Adds a girdle tier".to_owned(),
        (Some(change), None) if change < 0 => {
            format!("Removes girdle tier {}", first_code(params))
        }
        _ => "Changes the girdle facets".to_owned(),
    }
}

/// The two shifts are in `extra`, crown first.
///
/// A shift that rounds to zero is not named (a run restricted to one block shifts one tier).
/// "Shifts C1 by +1.0°"; both named: "Shifts C1 by +1.0° and P1 by −1.0°"; neither: "Shifts the
/// angles of two tiers".
fn pair_text(params: &MoveParams) -> String {
    let shifts =
        extra_value(params, "crown_shift_deg").zip(extra_value(params, "pavilion_shift_deg"));
    let ([crown, pavilion, ..], Some((crown_shift, pavilion_shift))) =
        (params.tier_codes.as_slice(), shifts)
    else {
        return "Shifts the angles of two tiers".to_owned();
    };
    let named: Vec<String> = [(crown, crown_shift), (pavilion, pavilion_shift)]
        .into_iter()
        .filter_map(|(code, shift)| {
            let text = signed(shift, 1);
            (text != "0.0").then(|| format!("{code} by {text}\u{b0}"))
        })
        .collect();
    match named.as_slice() {
        [] => "Shifts the angles of two tiers".to_owned(),
        [one] => format!("Shifts {one}"),
        [first, second, ..] => format!("Shifts {first} and {second}"),
    }
}

/// The description of the families M8 to M12.
fn other_description(params: &MoveParams) -> String {
    match params.family {
        MoveFamily::Girdle => girdle_text(params),
        MoveFamily::Merge => match params.tier_codes.as_slice() {
            [first, second, ..] => format!("Merges {first} and {second}"),
            _ => "Merges two tiers".to_owned(),
        },
        MoveFamily::Remove => format!("Removes tier {}", first_code(params)),
        MoveFamily::Pair => pair_text(params),
        MoveFamily::Turn => params.teeth.map_or_else(
            || format!("Turns the indices of tier {}", first_code(params)),
            |teeth| {
                format!(
                    "Turns tier {} by {} {}",
                    first_code(params),
                    signed(f64::from(teeth), 0),
                    if teeth.unsigned_abs() == 1 {
                        "tooth"
                    } else {
                        "teeth"
                    }
                )
            },
        ),
        other => format!(
            "Changes the design with {}",
            lower_first(family_title(other))
        ),
    }
}

/// The verb of a change in a figure: "shrinks", "grows", "rises" or "drops".
fn change_verb(spec: &FigureSpec) -> &'static str {
    let rose = spec.change() > 0.0;
    match (spec.direction, rose) {
        (Direction::LowerBetter, false) => "shrinks",
        (Direction::LowerBetter, true) => "grows",
        (Direction::HigherBetter | Direction::Neutral, true) => "rises",
        (Direction::HigherBetter | Direction::Neutral, false) => "drops",
    }
}

/// The main effect of a path on the weakness it addresses, in the detector's "after" form.
///
/// "the viewer's reflection in the center shrinks from 37 % to 6 %", "the center now flashes when
/// the stone is rocked", "the window at 10° closes". A change inside the figure's noise band
/// reads "{noun} stays about the same at {value}". Used with the figures worse as well: then the
/// verbs turn ("grows", "drops") and the sentence says what got worse.
#[must_use]
pub fn effect_sentence(
    kind: WeaknessKind,
    region: Region,
    base: &PathFigures,
    path: &PathFigures,
) -> String {
    let Some(spec) = target_figure(kind, region, base, path) else {
        return format!("{} changes", weakness_name(kind, region));
    };
    let better = spec.is_better();
    match kind {
        WeaknessKind::Static if better && region == Region::Face => {
            "the stone now flashes when it is rocked".to_owned()
        }
        WeaknessKind::Static if better => {
            "the center now flashes when the stone is rocked".to_owned()
        }
        WeaknessKind::WeakSparkle if better => {
            "more facets now switch on and off when the stone moves".to_owned()
        }
        WeaknessKind::SmallTiltWindow if better && spec.path < CLOSED_BELOW_PERCENT => {
            format!("{} closes", spec.noun)
        }
        WeaknessKind::DarkPocket if better && spec.path < CLOSED_BELOW_PERCENT => {
            "the dark patch disappears".to_owned()
        }
        _ if spec.is_same() => format!(
            "{} stays about the same at {}",
            spec.noun,
            spec.value_text(spec.path)
        ),
        _ => format!(
            "{} {} from {} to {}",
            spec.noun,
            change_verb(&spec),
            spec.value_text(spec.base),
            spec.value_text(spec.path)
        ),
    }
}

/// The cost of a path with the largest cost above its free band, when there is one.
#[must_use]
pub fn largest_cost(costs: &[Cost]) -> Option<&Cost> {
    costs
        .iter()
        .filter(|cost| cost.cost > 0.0)
        .max_by(|left, right| left.cost.total_cmp(&right.cost))
}

/// The costs of a path above the free band, the largest cost first; a tie keeps the earlier one.
pub(in crate::explore_view) fn costs_by_size(costs: &[Cost]) -> Vec<&Cost> {
    let mut ordered: Vec<&Cost> = costs.iter().filter(|cost| cost.cost > 0.0).collect();
    ordered.sort_by(|left, right| right.cost.total_cmp(&left.cost));
    ordered
}

/// A size in points as words: "1 point", "0.8 points", "2 points".
fn points_text(magnitude: f32) -> String {
    let rounded = (magnitude * 10.0).round() / 10.0;
    if (rounded - 1.0).abs() < 0.05 {
        "1 point".to_owned()
    } else if (rounded - rounded.round()).abs() < 0.05 {
        format!("{rounded:.0} points")
    } else {
        format!("{rounded:.1} points")
    }
}

/// What a worse figure of a guarded figure reads as, in a path's sentence.
///
/// "brilliance −7 points", "yield −0.7 points", "12 more facets to cut", and for another weakness
/// that got worse its own sentence ("the sparkle drops from 37 % to 6 %", or "the static stone
/// gets worse" when the figure is not worse past its noise band). `weaknesses` are the weaknesses
/// that fired on the base; the region of another weakness is taken from them.
///
/// [`path_sentence`] prints the phrase only for a cost whose figure ([`cost_spec`]) is worse past
/// its noise band.
#[must_use]
pub fn cost_phrase(
    cost: &Cost,
    weaknesses: &[Weakness],
    base: &PathFigures,
    path: &PathFigures,
) -> String {
    let size = cost.worsening.abs();
    match cost.figure {
        GuardedFigure::TableUpBrilliance => format!("brilliance \u{2212}{}", points_text(size)),
        GuardedFigure::TableUpWindowing => format!("windowing +{}", points_text(size)),
        GuardedFigure::RatedTiltBrilliance => {
            format!("tilted brilliance \u{2212}{}", points_text(size))
        }
        GuardedFigure::RatedTiltWindowing => format!("tilted windowing +{}", points_text(size)),
        GuardedFigure::Yield => yield_cost(base, path),
        GuardedFigure::FacetCount => {
            let count = whole(size);
            if count == "1" {
                "1 more facet to cut".to_owned()
            } else {
                format!("{count} more facets to cut")
            }
        }
        GuardedFigure::OtherWeakness(kind) => {
            let region = fired(weaknesses, kind)
                .map_or_else(|| default_region(kind), |weakness| weakness.region);
            other_weakness_cost(kind, region, base, path)
        }
    }
}

/// The yield cost of a path, in points of the preform: "yield −0.7 points".
///
/// The number is the change of the yield figure the chip shows, not the relative worsening the
/// core guards on. Without both yields the sentence says "the yield drops".
fn yield_cost(base: &PathFigures, path: &PathFigures) -> String {
    if base.shape.volumetric_yield.is_none() || path.shape.volumetric_yield.is_none() {
        return "the yield drops".to_owned();
    }
    target_figure(WeaknessKind::YieldOrDepth, Region::Face, base, path).map_or_else(
        || "the yield drops".to_owned(),
        |spec| {
            format!(
                "yield \u{2212}{}",
                points_text(pleochroma::cast::f64_to_f32(spec.change().abs()))
            )
        },
    )
}

/// What got worse in another weakness, as the cost of a path.
///
/// `region` is the region the weakness fired at. The numbers are printed only when the figure is
/// worse past its noise band: "the sparkle drops from 37 % to 6 %". Otherwise the sentence is
/// plain: "the static stone gets worse". Another weakness's cost is charged for a fired weakness,
/// so the figure can stay inside its band or even improve; the sentence never reads as a gain, and
/// [`path_sentence`] prints no phrase at all for such a cost.
fn other_weakness_cost(
    kind: WeaknessKind,
    region: Region,
    base: &PathFigures,
    path: &PathFigures,
) -> String {
    match target_figure(kind, region, base, path) {
        Some(spec) if spec.tone() == DeltaTone::Worse => format!(
            "{} {} from {} to {}",
            spec.noun,
            change_verb(&spec),
            spec.value_text(spec.base),
            spec.value_text(spec.path)
        ),
        _ => format!("the {} gets worse", weakness_name(kind, region)),
    }
}

/// The main effect of a path whose addressed weakness did not fire on the base: the figure the
/// path improved most, worded like the default of [`effect_sentence`], or [`NO_GAIN_TEXT`] when no
/// figure improved.
fn gain_sentence(base: &PathFigures, path: &PathFigures) -> String {
    best_gain(base, path).map_or_else(
        || NO_GAIN_TEXT.to_owned(),
        |spec| {
            format!(
                "{} {} from {} to {}",
                spec.noun,
                change_verb(&spec),
                spec.value_text(spec.base),
                spec.value_text(spec.path)
            )
        },
    )
}

/// Older paths can still carry the seed angle. Resolve absolute angles and facet counts
/// against the design Apply uses, omitting numbers if the tier cannot be identified.
/// Changes relative to the base (e.g. pair shifts) come from the search, which has both designs.
fn applied_description(path: &Path) -> String {
    if path.family != path.params.family {
        return "Changes the design".to_owned();
    }
    let fallback = match path.family {
        MoveFamily::Culet => "Adds culet facets",
        MoveFamily::Star => "Adds star facets",
        MoveFamily::BreakFacets => "Adds break facets",
        MoveFamily::Split => "Splits a tier into narrower facets",
        _ => return move_description(&path.params),
    };
    applied_tier_params(&path.params, &path.design)
        .as_ref()
        .map_or_else(|| fallback.to_owned(), move_description)
}

/// The one sentence of a path: what changes, the main effect, the largest cost.
///
/// `<What changes>: <main effect>; <largest cost or "nothing else changes much">.` For example
/// "Adds 10 culet facets at 38.5°: the center now flashes when the stone is rocked; brilliance
/// −3 points."
///
/// The main effect is about the weakness the path addresses when that weakness is in `weaknesses`
/// (the weaknesses that fired on the base), at the region the result gives it. A path whose
/// target did not fire names the figure it improved most, or "the figures stay about the same"
/// when none improved.
///
/// The cost is the largest cost of the path whose figure (from [`cost_spec`]) is worse past its
/// noise band, so the sentence and the card's cost chip agree; when no cost qualifies the
/// sentence ends with "nothing else changes much".
///
/// A single step names a tier's angle only when it can be read from the delivered design.
/// A path of several steps names its steps instead: "3 steps: culet facets, smaller table,
/// deeper pavilion: <effect>; <cost>."
#[must_use]
pub fn path_sentence(path: &Path, weaknesses: &[Weakness]) -> String {
    let effect = fired(weaknesses, path.addresses).map_or_else(
        || gain_sentence(&path.base_figures, &path.figures),
        |weakness| {
            effect_sentence(
                path.addresses,
                weakness.region,
                &path.base_figures,
                &path.figures,
            )
        },
    );
    let cost = costs_by_size(&path.costs)
        .into_iter()
        .find_map(|cost| {
            let spec = cost_spec(cost.figure, weaknesses, &path.base_figures, &path.figures)?;
            if spec.tone() == DeltaTone::Worse {
                Some(cost_phrase(
                    cost,
                    weaknesses,
                    &path.base_figures,
                    &path.figures,
                ))
            } else {
                None
            }
        })
        .unwrap_or_else(|| NOTHING_ELSE_TEXT.to_owned());
    let what = if path.steps.len() > 1 {
        let phrases: Vec<String> = path
            .steps
            .iter()
            .map(|step| move_phrase(&step.params))
            .collect();
        format!("{} steps: {}", path.steps.len(), phrases.join(", "))
    } else {
        applied_description(path)
    };
    format!("{what}: {effect}; {cost}.")
}
