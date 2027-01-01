//! The pattern note: one sentence from the sensing of Design Paths, with the action "Explore Paths".
//!
//! The note is informational. It is a reason at [`Level::Good`] ([`ReasonKind::Pattern`]), so it
//! never changes the verdict's level and is never a Check or a Problem. It is built from the
//! weaknesses of a stored sensing result of the current design generation, which a caller hands
//! in ([`VerdictInputs::with_sense`]); the verdict never runs the detectors itself. Without a
//! sensing result, or when none of its weaknesses feeds the note, the verdict has no pattern
//! note.
//!
//! Only the detectors of [`PATTERN_NOTE_KINDS`] feed it, and the note says the sentence of the
//! most severe of them.

use super::{FixAction, Level, Reason, ReasonKind, VerdictInputs, reason};
use crate::figure_limits::{MIN_SHARE_PCT, NEARLY_ALL_PCT};
use pleochroma_cut_core::explore::{Region, Weakness, WeaknessKind, WeaknessValue};

/// The detectors whose weakness can become the note.
pub const PATTERN_NOTE_KINDS: [WeaknessKind; 5] = [
    WeaknessKind::ViewerReflection,
    WeaknessKind::OneNoteCenter,
    WeaknessKind::Static,
    WeaknessKind::CoarseCenter,
    WeaknessKind::WeakSparkle,
];

/// The sentence the headline of a good verdict gets when the pattern note is present.
pub const PATTERN_NOTE_HEADLINE_TAIL: &str = "One note about the pattern.";

/// The shares the sentence can name: the percent and the words that lead the sentence.
const SHARES: [(f32, &str); 11] = [
    (10.0, "About a tenth"),
    (20.0, "About a fifth"),
    (25.0, "About a quarter"),
    (33.0, "About a third"),
    (40.0, "About two fifths"),
    (50.0, "About half"),
    (60.0, "About three fifths"),
    (67.0, "About two thirds"),
    (75.0, "About three quarters"),
    (80.0, "About four fifths"),
    (90.0, "About nine tenths"),
];

/// The note about the pattern, as the verdict takes it in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatternNote {
    /// The detector that fired.
    pub kind: WeaknessKind,
    /// The part of the stone the weakness is about.
    pub region: Region,
    /// The plain sentence.
    pub text: String,
}

/// Whether a weakness of detector `kind` can become the note.
#[must_use]
pub fn feeds_pattern_note(kind: WeaknessKind) -> bool {
    PATTERN_NOTE_KINDS.contains(&kind)
}

/// The note for `weaknesses` (most severe first, as sensing lists them): the sentence of the
/// most severe weakness of a detector that feeds the note, or `None` when there is none.
///
/// A weakness without a finite severity is skipped. A tie goes to the weakness listed first.
#[must_use]
pub fn pattern_note(weaknesses: &[Weakness]) -> Option<PatternNote> {
    weaknesses
        .iter()
        .filter(|weakness| feeds_pattern_note(weakness.kind) && weakness.severity.is_finite())
        .reduce(|best, next| {
            if next.severity.total_cmp(&best.severity).is_gt() {
                next
            } else {
                best
            }
        })
        .and_then(|weakness| {
            sentence_of(weakness).map(|text| PatternNote {
                kind: weakness.kind,
                region: weakness.region,
                text,
            })
        })
}

/// The value of `which` in `weakness`, when the detector measured it.
fn value_of(weakness: &Weakness, which: WeaknessValue) -> Option<f32> {
    weakness
        .values
        .iter()
        .find(|(kind, _)| *kind == which)
        .map(|&(_, value)| value)
}

/// The words that lead a sentence about `percent` of a region, `None` when it is too small to
/// name.
fn share_in_words(percent: f32) -> Option<&'static str> {
    if !percent.is_finite() || percent < MIN_SHARE_PCT {
        return None;
    }
    if percent >= NEARLY_ALL_PCT {
        return Some("Nearly all");
    }
    SHARES
        .iter()
        .min_by(|left, right| {
            (left.0 - percent)
                .abs()
                .total_cmp(&(right.0 - percent).abs())
        })
        .map(|&(_, words)| words)
}

/// The sentence of `weakness`, `None` for a detector that does not feed the note.
fn sentence_of(weakness: &Weakness) -> Option<String> {
    match weakness.kind {
        WeaknessKind::ViewerReflection => {
            let (part, share) = if weakness.region == Region::Face {
                ("stone", WeaknessValue::FaceObserverPct)
            } else {
                ("center", WeaknessValue::CenterObserverPct)
            };
            let lead = value_of(weakness, share)
                .and_then(share_in_words)
                .unwrap_or("Part");
            Some(format!(
                "{lead} of the {part} mirrors the viewer, so it goes dark when you look straight down."
            ))
        }
        WeaknessKind::OneNoteCenter => Some(
            "The center returns light from one direction only. It is bright, but there is little contrast between its facets."
                .to_string(),
        ),
        WeaknessKind::Static => {
            let part = if weakness.region == Region::Face {
                "face"
            } else {
                "center"
            };
            Some(format!("The {part} changes little when the stone is rocked."))
        }
        WeaknessKind::CoarseCenter => Some(
            "The center shows a few large reflections where the rest of the stone shows many small ones."
                .to_string(),
        ),
        WeaknessKind::WeakSparkle => {
            Some("Few facets switch on and off when the stone moves.".to_string())
        }
        WeaknessKind::SmallTiltWindow
        | WeaknessKind::DarkPocket
        | WeaknessKind::LowContrast
        | WeaknessKind::WeakFire
        | WeaknessKind::YieldOrDepth
        | WeaknessKind::Cuttability
        | WeaknessKind::DarkCenter => None,
    }
}

/// The reason a note gives: always [`Level::Good`], with the fix [`FixAction::ExplorePaths`].
pub(super) fn reason_of(note: &PatternNote) -> Reason {
    let mut found = reason(ReasonKind::Pattern, Level::Good, note.text.clone());
    found.fix = Some(FixAction::ExplorePaths);
    found
}

impl VerdictInputs {
    /// These inputs with the pattern note filled in (a stored sensing of this design arrived).
    /// The inputs are taken by value and returned, so a builder chain does not clone them.
    #[must_use]
    pub fn with_pattern(mut self, pattern: Option<PatternNote>) -> Self {
        self.pattern = pattern;
        self
    }

    /// These inputs with the note of a stored sensing result of this design generation, or
    /// without a note for `None` or a result that has no weakness that feeds it.
    #[must_use]
    pub fn with_sense(self, sense: Option<&pleochroma_cut_core::explore::SenseResult>) -> Self {
        let pattern = sense.and_then(|result| pattern_note(&result.weaknesses));
        self.with_pattern(pattern)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::verdict::{
        AxisFact, AxisMeasured, SolveFacts, Verdict, VerdictInputs, evaluate, headline_for,
        plan_fix,
    };
    use pleochroma_cut_core::{Design, PreformSpec};

    fn weakness(
        kind: WeaknessKind,
        region: Region,
        severity: f32,
        values: &[(WeaknessValue, f32)],
    ) -> Weakness {
        Weakness {
            kind,
            region,
            severity,
            values: values.to_vec(),
        }
    }

    fn center(kind: WeaknessKind, severity: f32) -> Weakness {
        weakness(kind, Region::Center, severity, &[])
    }

    fn closed() -> VerdictInputs {
        VerdictInputs {
            solve: SolveFacts::Closed,
            ..VerdictInputs::default()
        }
    }

    fn note_of_kind(kind: WeaknessKind) -> PatternNote {
        pattern_note(&[center(kind, 0.5)]).expect("the detector feeds the note")
    }

    #[test]
    fn the_note_shows_for_each_detector_of_the_list_and_for_no_other() {
        for kind in WeaknessKind::ALL {
            let note = pattern_note(&[center(kind, 0.5)]);
            assert_eq!(
                note.is_some(),
                PATTERN_NOTE_KINDS.contains(&kind),
                "{kind:?}"
            );
            assert_eq!(feeds_pattern_note(kind), note.is_some(), "{kind:?}");
        }
        assert_eq!(PATTERN_NOTE_KINDS.len(), 5);
    }

    #[test]
    fn each_detector_says_its_own_sentence() {
        let mirror = weakness(
            WeaknessKind::ViewerReflection,
            Region::Center,
            0.5,
            &[(WeaknessValue::CenterObserverPct, 25.0)],
        );
        assert_eq!(
            pattern_note(&[mirror]).expect("a note").text,
            "About a quarter of the center mirrors the viewer, so it goes dark when you look straight down."
        );
        assert_eq!(
            note_of_kind(WeaknessKind::OneNoteCenter).text,
            "The center returns light from one direction only. It is bright, but there is little contrast between its facets."
        );
        assert_eq!(
            note_of_kind(WeaknessKind::Static).text,
            "The center changes little when the stone is rocked."
        );
        assert_eq!(
            note_of_kind(WeaknessKind::CoarseCenter).text,
            "The center shows a few large reflections where the rest of the stone shows many small ones."
        );
        assert_eq!(
            note_of_kind(WeaknessKind::WeakSparkle).text,
            "Few facets switch on and off when the stone moves."
        );
    }

    #[test]
    fn a_static_face_says_face_and_a_missing_share_says_part() {
        let face = weakness(WeaknessKind::Static, Region::Face, 0.4, &[]);
        assert_eq!(
            pattern_note(&[face]).expect("a note").text,
            "The face changes little when the stone is rocked."
        );
        assert_eq!(
            note_of_kind(WeaknessKind::ViewerReflection).text,
            "Part of the center mirrors the viewer, so it goes dark when you look straight down."
        );
    }

    #[test]
    fn a_share_is_said_in_the_nearest_words() {
        assert_eq!(share_in_words(21.0), Some("About a fifth"));
        assert_eq!(share_in_words(31.0), Some("About a third"));
        assert_eq!(share_in_words(52.0), Some("About half"));
        assert_eq!(share_in_words(97.0), Some("Nearly all"));
        assert_eq!(share_in_words(2.0), None);
        assert_eq!(share_in_words(f32::NAN), None);
    }

    /// A share under 7.5 % is not put into words and one from 95 % on is "Nearly all";
    /// each limit just below, on and just above it.
    #[test]
    fn the_share_limits_sit_on_seven_and_a_half_and_ninety_five() {
        assert_eq!(share_in_words(7.5_f32.next_down()), None);
        assert_eq!(share_in_words(7.5), Some("About a tenth"));
        assert_eq!(share_in_words(7.5_f32.next_up()), Some("About a tenth"));
        assert_eq!(
            share_in_words(95.0_f32.next_down()),
            Some("About nine tenths")
        );
        assert_eq!(share_in_words(95.0), Some("Nearly all"));
        assert_eq!(share_in_words(95.0_f32.next_up()), Some("Nearly all"));
    }

    #[test]
    fn the_most_severe_weakness_that_feeds_the_note_wins() {
        let list = [
            center(WeaknessKind::Cuttability, 0.99),
            center(WeaknessKind::CoarseCenter, 0.3),
            center(WeaknessKind::OneNoteCenter, 0.6),
            center(WeaknessKind::WeakSparkle, 0.6),
        ];
        let note = pattern_note(&list).expect("a note");
        assert_eq!(note.kind, WeaknessKind::OneNoteCenter);
        assert_eq!(note.region, Region::Center);
        assert_eq!(pattern_note(&[]), None);
        assert_eq!(
            pattern_note(&[
                center(WeaknessKind::DarkPocket, 0.9),
                center(WeaknessKind::WeakFire, 0.8)
            ]),
            None
        );
    }

    #[test]
    fn a_weakness_without_a_finite_severity_never_becomes_the_note() {
        let nan_first = [
            center(WeaknessKind::Static, f32::NAN),
            center(WeaknessKind::OneNoteCenter, 0.2),
        ];
        let note = pattern_note(&nan_first).expect("a note");
        assert_eq!(note.kind, WeaknessKind::OneNoteCenter);
        // A finite weakness still wins over a later non-finite one, and non-finite ones alone
        // give no note at all.
        let non_finite_later = [
            center(WeaknessKind::CoarseCenter, 0.4),
            center(WeaknessKind::Static, f32::INFINITY),
            center(WeaknessKind::ViewerReflection, f32::NEG_INFINITY),
        ];
        assert_eq!(
            pattern_note(&non_finite_later).expect("a note").kind,
            WeaknessKind::CoarseCenter
        );
        assert_eq!(
            pattern_note(&[center(WeaknessKind::Static, f32::NAN)]),
            None
        );
    }

    #[test]
    fn no_sensing_adds_no_note_and_changes_nothing() {
        let base = closed();
        let plain = evaluate(&base);
        assert_eq!(evaluate(&base.clone().with_sense(None)), plain);
        assert_eq!(evaluate(&base.clone().with_pattern(None)), plain);
        let unrelated = pattern_note(&[center(WeaknessKind::DarkPocket, 0.9)]);
        assert_eq!(evaluate(&base.with_pattern(unrelated)), plain);
        assert!(plain.reasons.iter().all(|r| r.kind != ReasonKind::Pattern));
    }

    #[test]
    fn the_note_is_good_level_and_carries_the_fix() {
        let verdict = evaluate(&closed().with_pattern(Some(note_of_kind(WeaknessKind::Static))));
        assert_eq!(verdict.level, Level::Good);
        let [note] = verdict.reasons.as_slice() else {
            panic!("one note expected, got {:?}", verdict.reasons);
        };
        assert_eq!(note.kind, ReasonKind::Pattern);
        assert_eq!(note.level, Level::Good);
        assert_eq!(note.fix, Some(FixAction::ExplorePaths));
        assert_eq!(note.tier, None);
        assert_eq!(note.confirm, None);
    }

    #[test]
    fn the_note_never_changes_readiness() {
        let note = Some(note_of_kind(WeaknessKind::OneNoteCenter));
        let checked = VerdictInputs {
            missing_table: true,
            ..closed()
        };
        let plain = evaluate(&checked);
        let with_note = evaluate(&checked.with_pattern(note.clone()));
        assert_eq!(with_note.level, plain.level);
        assert_eq!(with_note.level, Level::Check);
        assert_eq!(with_note.headline, plain.headline);
        assert_eq!(with_note.headline, "Check 1 thing.");
        assert_eq!(with_note.reasons.len(), plain.reasons.len() + 1);
        assert_eq!(with_note.reasons[0], plain.reasons[0]);

        let broken = VerdictInputs {
            solve: SolveFacts::NotClosed("a gap".into()),
            ..VerdictInputs::default()
        };
        let plain = evaluate(&broken);
        let with_note = evaluate(&broken.with_pattern(note));
        assert_eq!(with_note.level, Level::Problem);
        assert_eq!(with_note.headline, plain.headline);
    }

    #[test]
    fn a_good_verdict_gets_the_one_sentence() {
        let verdict = evaluate(&closed().with_pattern(Some(note_of_kind(WeaknessKind::Static))));
        assert_eq!(
            verdict.headline,
            "Looks good: closes, no warnings. One note about the pattern."
        );
        let reasons = verdict.reasons;
        assert_eq!(
            headline_for(Level::Good, &reasons, true),
            "Looks good: closes, no warnings, little windowing. One note about the pattern."
        );
        assert_eq!(
            headline_for(Level::Good, &[], true),
            "Looks good: closes, no warnings, little windowing."
        );
        assert!(PATTERN_NOTE_HEADLINE_TAIL.ends_with('.'));
    }

    #[test]
    fn the_pattern_note_comes_before_the_axis_note() {
        let axis = AxisFact {
            material: "Sapphire".into(),
            rule: "Table Across".into(),
            tolerance_deg: 10.0,
            deviation_deg: 40.0,
            tilt_deg: 40.0,
            measured: AxisMeasured::CrystalAxis,
        };
        let inputs = closed()
            .with_axis(Some(axis))
            .with_pattern(Some(note_of_kind(WeaknessKind::Static)));
        let kinds: Vec<ReasonKind> = evaluate(&inputs).reasons.iter().map(|r| r.kind).collect();
        assert_eq!(kinds, [ReasonKind::Pattern, ReasonKind::CrystalAxis]);
    }

    #[test]
    fn the_action_can_be_taken_off_while_the_guide_locks_advanced() {
        let verdict = evaluate(&closed().with_pattern(Some(note_of_kind(WeaknessKind::Static))));
        let locked: Verdict = verdict.clone().without_pattern_action();
        assert_eq!(locked.reasons.len(), verdict.reasons.len());
        assert_eq!(locked.reasons[0].text, verdict.reasons[0].text);
        assert_eq!(locked.reasons[0].fix, None);
        assert_eq!(locked.level, verdict.level);
        assert_eq!(locked.headline, verdict.headline);
    }

    #[test]
    fn explore_paths_has_its_words_and_plans_no_edit() {
        let action = FixAction::ExplorePaths;
        assert_eq!(action.label(), "Explore Paths");
        assert!(action.opens_paths());
        assert!(!action.asks_after_planning());
        assert!(!FixAction::AddTable.opens_paths());
        assert!(!FixAction::SnapToMeets.opens_paths());
        let design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62);
        assert!(plan_fix(&design, &action, 1.62).is_err());
    }
}
