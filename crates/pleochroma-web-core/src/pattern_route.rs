//! What the page does after one Color Pattern editor outcome, as a list of effects.
//!
//! `PatternSession::apply` answers an `Outcome`; the page turns it into work: raise the
//! outcome's guide event, store a validated pattern at the session's target (the custom
//! material library for a material target, one design edit for the stone target), raise
//! `PATTERN_SAVED` only after that store succeeded, and show the saved toast. The rule is pure
//! so it is tested natively; the page's callbacks run the effects in order.

use pleochroma_editor::{
    color_pattern::session::{Outcome, PatternTarget},
    guide::viewing_events::PATTERN_SAVED,
};

/// One piece of work the page does for an outcome, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Store the saved pattern in the custom material library.
    StoreMaterialPattern,
    /// Apply the saved pattern to the open design as one undo step.
    DesignEdit,
    /// Raise a guide viewing event.
    Raise(&'static str),
    /// Show the toast that says where the pattern was stored.
    Toast,
}

/// The effects of `outcome` for a session whose save target is `target`.
///
/// The outcome's own event comes first. A validated pattern (`outcome.save`) is stored at the
/// target (`StoreMaterialPattern` for a material, `DesignEdit` for the stone), and only then are
/// `PATTERN_SAVED` and the save's own event (`outcome.save_event`) raised and the toast shown,
/// so a failed store never claims success.
#[must_use]
pub fn route(outcome: &Outcome, target: &PatternTarget) -> Vec<Effect> {
    let mut effects = Vec::new();
    if let Some(event) = outcome.event {
        effects.push(Effect::Raise(event));
    }
    if outcome.save.is_some() {
        effects.push(match target {
            PatternTarget::Material { .. } => Effect::StoreMaterialPattern,
            PatternTarget::Stone => Effect::DesignEdit,
        });
        effects.push(Effect::Raise(PATTERN_SAVED));
        if let Some(event) = outcome.save_event {
            effects.push(Effect::Raise(event));
        }
        effects.push(Effect::Toast);
    }
    effects
}

#[cfg(test)]
mod tests {
    use pleochroma::optics::materials::{GemMaterial, variants::TensorRank};
    use pleochroma_cut_core::material::pattern::{ColorPattern, PatternAxis, TemplateId, template};
    use pleochroma_editor::color_pattern::session::{
        PatternAction, PatternContext, PatternSession,
    };

    use super::*;

    /// A solved pattern: every color of the Uniform template carries one deep band row.
    fn solved_uniform() -> ColorPattern {
        let mut pattern = template(TemplateId::Uniform, PatternAxis::TABLE_NORMAL);
        for at in pattern.unsolved_colors() {
            assert!(pattern.set_color_bands(at, vec![[500.0, 30.0, 2.0]]));
        }
        pattern
    }

    fn context<'a>(
        host: &'a GemMaterial,
        presets: &'a [(String, ColorPattern)],
    ) -> PatternContext<'a> {
        PatternContext {
            host,
            rank: TensorRank::Isotropic,
            user_variants: &[],
            presets,
            unreadable: &[],
            stone_width_mm: 7.0,
            own: None,
        }
    }

    /// A Save outcome stores the pattern at the session's target first, then raises
    /// `PATTERN_SAVED`, then shows the toast; the store effect depends on the target.
    #[test]
    fn a_save_outcome_goes_to_the_targets_store_and_raises_saved_after_it() {
        let host = GemMaterial::diamond();
        let presets = [];
        let ctx = context(&host, &presets);
        for (target, store) in [
            (
                PatternTarget::Material {
                    name: "Diamond".to_owned(),
                },
                Effect::StoreMaterialPattern,
            ),
            (PatternTarget::Stone, Effect::DesignEdit),
        ] {
            let mut session = PatternSession::new(solved_uniform(), target.clone(), false, &ctx);
            let outcome = session.apply(PatternAction::Save, &ctx, 1_000.0);
            assert!(
                outcome.save.is_some(),
                "the solved pattern saves at {target:?}"
            );
            assert_eq!(
                route(&outcome, &target),
                vec![store, Effect::Raise(PATTERN_SAVED), Effect::Toast],
                "the save reaches the {target:?} store before PATTERN_SAVED and the toast"
            );
        }
    }

    /// The save's own event follows `PATTERN_SAVED`, after the store. Fails when it
    /// is dropped or raised before the store.
    #[test]
    fn the_saves_own_event_is_raised_after_the_store() {
        let outcome = Outcome {
            changed: false,
            ends_pick: false,
            needs_colors: Vec::new(),
            message: None,
            event: None,
            save_event: Some("pattern_watermelon_saved"),
            close: None,
            save: Some(solved_uniform()),
        };
        let target = PatternTarget::Material {
            name: "Diamond".to_owned(),
        };
        assert_eq!(
            route(&outcome, &target),
            vec![
                Effect::StoreMaterialPattern,
                Effect::Raise(PATTERN_SAVED),
                Effect::Raise("pattern_watermelon_saved"),
                Effect::Toast,
            ]
        );
    }

    /// An outcome without a save stores nothing and raises only its own event.
    #[test]
    fn an_outcome_without_a_save_raises_only_its_event() {
        let outcome = Outcome {
            changed: true,
            ends_pick: false,
            needs_colors: Vec::new(),
            message: None,
            event: Some("pattern_template_picked"),
            save_event: None,
            close: None,
            save: None,
        };
        assert_eq!(
            route(&outcome, &PatternTarget::Stone),
            vec![Effect::Raise("pattern_template_picked")]
        );
    }
}
