//! Where the Cut slider stands and what it is called, for the desktop and the web alike.
//!
//! The slider walks a design's cutting steps (`Design::preview_steps`): position `0` is the
//! rough (the preform alone, whatever its shape), position `k` the stone after the first `k`
//! steps, and the last position the finished design. Flat and concave tiers each count as one
//! step, in cutting order (`Design::cutting_order`, which ends with the table).
//!
//! The model's `tier_cutoff` is the one source of truth, in these terms:
//! [`MODEL_FINISHED`] (`-1`) for the finished design, [`MODEL_ROUGH`] (`-2`) for the
//! rough, and `n >= 0` for the stone after steps `0..=n`, which the Slice tool reads.
//! [`CutPosition`] decodes it. Everything else here derives from the position and the
//! design, so the label, the slider handle and every redraw agree.
//!
//! Everything here is a pure function of a position and a design: no window, no thread.

use pleochroma_cut_core::{Design, design::TierRef, display_name_for};
use std::num::NonZeroUsize;

/// The Cut slider's `tier_cutoff` for the finished design.
pub const MODEL_FINISHED: i32 = -1;

/// The Cut slider's `tier_cutoff` for the rough, before any tier is cut.
pub const MODEL_ROUGH: i32 = -2;

/// Where the Cut slider sits for a design with a given number of steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CutPosition {
    /// The whole design: the slider at its right end.
    #[default]
    Finished,
    /// The preform alone, before any tier is cut: the slider at its left end.
    Rough,
    /// The stone after this many steps. The count is never `0` (that is [`Self::Rough`]), so
    /// `to_model`, `steps` and the label cannot disagree about it; build it with
    /// [`CutPosition::from_steps`], which also keeps it below the step count.
    After(NonZeroUsize),
}

impl CutPosition {
    /// The position "after `steps` steps" of a design with `step_count` steps: the
    /// rough for none, the finished design for all of them or more.
    #[must_use]
    pub const fn from_steps(steps: usize, step_count: usize) -> Self {
        if steps >= step_count {
            return Self::Finished;
        }
        match NonZeroUsize::new(steps) {
            Some(steps) => Self::After(steps),
            None => Self::Rough,
        }
    }

    /// Decodes the model's `tier_cutoff` for a design with `step_count` steps.
    /// Anything below [`MODEL_ROUGH`] reads as finished, as does a cutoff past the last step
    /// (its tier was removed).
    #[must_use]
    pub fn from_model(tier_cutoff: i32, step_count: usize) -> Self {
        match tier_cutoff {
            MODEL_ROUGH => Self::from_steps(0, step_count),
            through if through >= 0 => usize::try_from(through).map_or(Self::Finished, |through| {
                Self::from_steps(through.saturating_add(1), step_count)
            }),
            _ => Self::Finished,
        }
    }

    /// The value the model's `tier_cutoff` holds for this position.
    #[must_use]
    pub fn to_model(self) -> i32 {
        match self {
            Self::Finished => MODEL_FINISHED,
            Self::Rough => MODEL_ROUGH,
            Self::After(steps) => {
                i32::try_from(steps.get()).map_or(MODEL_FINISHED, |steps| steps.saturating_sub(1))
            }
        }
    }

    /// How many steps are cut: `None` for the finished design (nothing is truncated),
    /// `Some(0)` for the rough.
    #[must_use]
    pub const fn steps(self) -> Option<usize> {
        match self {
            Self::Finished => None,
            Self::Rough => Some(0),
            Self::After(steps) => Some(steps.get()),
        }
    }

    /// The slider handle's value: `0` for the rough up to `step_count` for the finished
    /// design.
    #[must_use]
    pub const fn slider_value(self, step_count: usize) -> f32 {
        match self {
            Self::Finished => step_count as f32,
            Self::Rough => 0.0,
            Self::After(steps) => steps.get() as f32,
        }
    }

    /// The position a slider handle value stands for: rounded to the nearest step.
    #[must_use]
    pub fn from_slider_value(value: f32, step_count: usize) -> Self {
        // Rounded in integers (saturating, NaN is 0); `from_steps` clamps to the step count.
        let rounded = crate::stroke::round_to_i32(value.max(0.0));
        Self::from_steps(usize::try_from(rounded).unwrap_or(0), step_count)
    }
}

/// What the slider calls `step`.
///
/// The tier's code as the cutting sheet's label column shows it (`G1`, `P2`, `C3`, `T`, a
/// concave tier's `P4`), spelled by `display_name_for` like every other place that names a
/// tier: the code alone for an unnamed, old-style (`123`/`ABC`) or code-named tier, the name
/// when it already starts with the code (`P1 Main`), else `C2 (Crown Main)`. A tier the design
/// does not have reads "tier N" for flat and concave tiers alike.
#[must_use]
pub fn step_name(design: &Design, step: TierRef) -> String {
    let codes = design.tier_codes();
    let (code, name, index) = match step {
        TierRef::Flat(index) => (
            codes.flat.get(index).map(|label| label.code.as_str()),
            design.tiers.get(index).map(|tier| tier.name.trim()),
            index,
        ),
        TierRef::Concave(index) => (
            codes.concave.get(index).map(|label| label.code.as_str()),
            design.concave_tiers.get(index).map(|tier| tier.name.trim()),
            index,
        ),
    };
    match (code.filter(|code| !code.is_empty()), name) {
        (Some(code), Some(name)) => display_name_for(code, name),
        _ => format!("tier {}", index.saturating_add(1)),
    }
}

/// The slider's label for `position`: "Rough", "After <tier> (k of N)" or "Finished".
///
/// The tier is written as [`step_name`] gives it, `After C2 Crown Main (6 of 8)`. A position at
/// or past the design's last step reads "Finished".
#[must_use]
pub fn cut_label(design: &Design, position: CutPosition) -> String {
    match position {
        CutPosition::Finished => "Finished".to_string(),
        CutPosition::Rough => "Rough".to_string(),
        CutPosition::After(steps) => {
            let order = design.preview_steps();
            let steps = steps.get();
            // `from_steps` never builds an `After` at or past the step count, but the label
            // agrees with it anyway: the last step is the finished design.
            if steps >= order.len() {
                return "Finished".to_string();
            }
            order.get(steps.saturating_sub(1)).map_or_else(
                || "Finished".to_string(),
                |&step| {
                    format!(
                        "After {} ({steps} of {})",
                        step_name(design, step),
                        order.len()
                    )
                },
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta, compute_tier_labels};

    /// `After(n)` for `n >= 1`, whatever the step count (a position past the last step is
    /// still constructible: a stale value from elsewhere).
    fn after(steps: usize) -> CutPosition {
        CutPosition::After(NonZeroUsize::new(steps).expect("after needs at least one step"))
    }

    fn round_brilliant() -> Design {
        Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        )
    }

    #[test]
    fn the_model_encoding_round_trips_for_every_position() {
        for step_count in [1_usize, 2, 7, 12] {
            let mut positions = vec![CutPosition::Rough, CutPosition::Finished];
            positions.extend((1..step_count).map(after));
            for position in positions {
                assert_eq!(
                    CutPosition::from_model(position.to_model(), step_count),
                    position,
                    "{position:?} of {step_count}"
                );
            }
        }
    }

    #[test]
    fn the_model_values_mean_what_the_slice_tool_reads() {
        // `-1` is the whole design, `n >= 0` is "through step n": the Slice tool's
        // `cut_hides_tier` compares exactly that.
        assert_eq!(CutPosition::from_model(-1, 8), CutPosition::Finished);
        assert_eq!(CutPosition::from_model(-2, 8), CutPosition::Rough);
        assert_eq!(CutPosition::from_model(0, 8), after(1));
        assert_eq!(CutPosition::from_model(5, 8), after(6));
        assert_eq!(after(6).to_model(), 5);
    }

    #[test]
    fn a_cutoff_past_the_last_step_or_below_rough_is_finished() {
        assert_eq!(CutPosition::from_model(7, 8), CutPosition::Finished);
        assert_eq!(CutPosition::from_model(99, 8), CutPosition::Finished);
        assert_eq!(CutPosition::from_model(-3, 8), CutPosition::Finished);
        assert_eq!(CutPosition::from_model(i32::MIN, 8), CutPosition::Finished);
    }

    #[test]
    fn a_design_without_steps_has_only_a_finished_position() {
        assert_eq!(
            CutPosition::from_model(MODEL_ROUGH, 0),
            CutPosition::Finished
        );
        assert_eq!(CutPosition::from_model(0, 0), CutPosition::Finished);
        assert_eq!(CutPosition::from_steps(0, 0), CutPosition::Finished);
    }

    #[test]
    fn steps_are_none_for_finished_and_zero_for_the_rough() {
        assert_eq!(CutPosition::Finished.steps(), None);
        assert_eq!(CutPosition::Rough.steps(), Some(0));
        assert_eq!(after(4).steps(), Some(4));
    }

    #[test]
    fn the_slider_spans_rough_to_finished_in_whole_steps() {
        let count = 8;
        assert_eq!(CutPosition::Rough.slider_value(count), 0.0);
        assert_eq!(after(3).slider_value(count), 3.0);
        assert_eq!(CutPosition::Finished.slider_value(count), 8.0);
        for step in 0..=count {
            let value = CutPosition::from_steps(step, count).slider_value(count);
            assert_eq!(
                CutPosition::from_slider_value(value, count),
                CutPosition::from_steps(step, count)
            );
        }
    }

    #[test]
    fn a_slider_value_rounds_to_the_nearest_step_and_clamps() {
        assert_eq!(CutPosition::from_slider_value(2.4, 8), after(2));
        assert_eq!(CutPosition::from_slider_value(2.6, 8), after(3));
        assert_eq!(CutPosition::from_slider_value(-3.0, 8), CutPosition::Rough);
        assert_eq!(CutPosition::from_slider_value(0.4, 8), CutPosition::Rough);
        assert_eq!(
            CutPosition::from_slider_value(7.6, 8),
            CutPosition::Finished
        );
        assert_eq!(
            CutPosition::from_slider_value(50.0, 8),
            CutPosition::Finished
        );
        assert_eq!(
            CutPosition::from_slider_value(f32::NAN, 8),
            CutPosition::Rough
        );
    }

    #[test]
    fn labels_name_the_last_cut_tier_and_count_the_steps() {
        let design = round_brilliant();
        let count = design.preview_step_count();
        assert_eq!(cut_label(&design, CutPosition::Rough), "Rough");
        assert_eq!(cut_label(&design, CutPosition::Finished), "Finished");
        // The fixture is stored top-down, the slider walks the cutting order: the girdle is
        // the first step, the upper girdle the last but one (the table is last).
        let order = design.preview_steps();
        let first = step_name(&design, order[0]);
        assert_eq!(first, "G1 (Girdle)");
        assert_eq!(cut_label(&design, after(1)), "After G1 (Girdle) (1 of 8)");
        let last_but_one = step_name(&design, order[count - 2]);
        assert_eq!(last_but_one, "C3 (Upper Girdle)");
        assert_eq!(
            cut_label(&design, after(count - 1)),
            format!("After {last_but_one} ({} of {count})", count - 1)
        );
    }

    #[test]
    fn a_position_past_the_last_step_reads_finished() {
        let design = round_brilliant();
        assert_eq!(cut_label(&design, after(999)), "Finished");
    }

    /// `After(0)` cannot be written; the zero step is the rough, and the
    /// model value, the step count and the label of every position agree.
    #[test]
    fn zero_steps_is_the_rough_and_every_view_of_a_position_agrees() {
        assert_eq!(NonZeroUsize::new(0), None);
        assert_eq!(CutPosition::from_steps(0, 8), CutPosition::Rough);
        let design = round_brilliant();
        let count = design.preview_step_count();
        for steps in 0..=count + 1 {
            let position = CutPosition::from_steps(steps, count);
            let model = position.to_model();
            assert_eq!(CutPosition::from_model(model, count), position);
            match position {
                CutPosition::Rough => {
                    assert_eq!((steps, model), (0, MODEL_ROUGH));
                    assert_eq!(cut_label(&design, position), "Rough");
                }
                CutPosition::Finished => {
                    assert!(steps >= count);
                    assert_eq!((model, position.steps()), (MODEL_FINISHED, None));
                    assert_eq!(cut_label(&design, position), "Finished");
                }
                CutPosition::After(_) => {
                    assert_eq!(position.steps(), Some(steps));
                    assert_eq!(model, i32::try_from(steps).unwrap_or(0) - 1);
                    assert!(
                        cut_label(&design, position).ends_with(&format!("({steps} of {count})"))
                    );
                }
            }
        }
    }

    #[test]
    fn an_unnamed_or_legacy_named_tier_reads_as_its_canonical_code() {
        let mut design = round_brilliant();
        let named = design.tiers[2].name.clone();
        let code = compute_tier_labels(&design.tiers)[2].code.clone();
        assert_eq!(code, "C2", "the crown main is the second crown tier cut");
        assert_eq!(
            step_name(&design, TierRef::Flat(2)),
            display_name_for(&code, &named),
            "the name is spelled as every other place spells it"
        );
        for unnamed in ["", "  ", "123", "c2"] {
            design.tiers[2].name = unnamed.to_string();
            let code = compute_tier_labels(&design.tiers)[2].code.clone();
            assert!(!code.is_empty(), "a tier always has a canonical code");
            assert_eq!(
                step_name(&design, TierRef::Flat(2)),
                code,
                "name {unnamed:?}"
            );
        }
    }

    /// The table's code is `T`; the slider names it with its own name after it. The table is
    /// the last step, so no "After" label ever names it (the last position is "Finished").
    #[test]
    fn the_table_reads_as_t_and_its_name() {
        let design = round_brilliant();
        assert_eq!(step_name(&design, TierRef::Flat(0)), "T (Table)");
        let count = design.preview_step_count();
        assert_eq!(design.preview_steps()[count - 1], TierRef::Flat(0));
        assert_eq!(cut_label(&design, after(count)), "Finished");
    }

    /// A flat and a concave tier the design does not have read the same way.
    #[test]
    fn a_missing_tier_has_a_positional_name_for_flat_and_concave_alike() {
        let design = round_brilliant();
        assert_eq!(step_name(&design, TierRef::Flat(99)), "tier 100");
        assert_eq!(step_name(&design, TierRef::Concave(0)), "tier 1");
    }

    /// A tier named after its code (`P1 Main`) is not written twice.
    #[test]
    fn a_name_that_starts_with_the_code_is_not_prefixed_again() {
        let mut design = round_brilliant();
        let code = compute_tier_labels(&design.tiers)[2].code.clone();
        design.tiers[2].name = format!("{code} Main");
        let step = design
            .preview_steps()
            .iter()
            .position(|&s| s == TierRef::Flat(2));
        let step = step.expect("the tier is a step") + 1;
        assert_eq!(
            cut_label(&design, after(step)),
            format!(
                "After {code} Main ({step} of {})",
                design.preview_step_count()
            )
        );
    }

    #[test]
    fn concave_steps_count_and_are_labelled_in_cutting_order() {
        let design = Design::concave_fixture();
        let count = design.preview_step_count();
        assert_eq!(count, design.tiers.len() + design.concave_tiers.len());
        // Cutting order: three flat pavilion/girdle tiers, the groove, two crowns, the dimple.
        assert_eq!(
            cut_label(&design, after(4)),
            format!("After P3 (Groove) (4 of {count})"),
            "the groove continues the P count of the two flat pavilion tiers"
        );
        assert_eq!(
            cut_label(&design, after(count - 1)),
            format!(
                "After {} ({} of {count})",
                step_name(&design, TierRef::Flat(4)),
                count - 1
            )
        );
    }
}
