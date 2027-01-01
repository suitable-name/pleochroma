//! The step state machine of the Rough color wizard: which of the eight steps can be opened
//! given what the cutter has done so far. Pure data in, pure answers out; the window only
//! mirrors it.

/// The wizard's steps, in the order of the step strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Step {
    /// The capture checklist and the choice of rig.
    Checklist,
    /// The photos of every view.
    Import,
    /// The camera tier and the backlight.
    Calibration,
    /// The pixel masks.
    Masks,
    /// The polished windows and the frosted roughness.
    Surfaces,
    /// The zones and the fit.
    Fit,
    /// Photo, render and difference.
    Compare,
    /// Store the result or export the report.
    Accept,
}

impl Step {
    /// Every step, in order.
    pub const ALL: [Self; 8] = [
        Self::Checklist,
        Self::Import,
        Self::Calibration,
        Self::Masks,
        Self::Surfaces,
        Self::Fit,
        Self::Compare,
        Self::Accept,
    ];

    /// The position in [`Step::ALL`].
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Checklist => 0,
            Self::Import => 1,
            Self::Calibration => 2,
            Self::Masks => 3,
            Self::Surfaces => 4,
            Self::Fit => 5,
            Self::Compare => 6,
            Self::Accept => 7,
        }
    }

    /// The step at `index`, if there is one.
    #[must_use]
    pub fn from_index(index: i32) -> Option<Self> {
        usize::try_from(index)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
    }

    /// The label of the step strip.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Checklist => "Checklist",
            Self::Import => "Photos",
            Self::Calibration => "Calibration",
            Self::Masks => "Masks",
            Self::Surfaces => "Surfaces",
            Self::Fit => "Fit",
            Self::Compare => "Compare",
            Self::Accept => "Accept",
        }
    }

    /// Whether the window shows the photo of the active view in this step.
    #[must_use]
    pub const fn shows_photo(self) -> bool {
        matches!(
            self,
            Self::Calibration | Self::Masks | Self::Surfaces | Self::Fit
        )
    }

    /// The step before this one.
    #[must_use]
    pub fn previous(self) -> Option<Self> {
        self.index()
            .checked_sub(1)
            .and_then(|i| Self::ALL.get(i).copied())
    }
}

/// How far the camera rig and the mesh alignment have come.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RigState {
    /// No camera rig is picked yet.
    #[default]
    Missing,
    /// A camera rig is picked; the mesh is not aligned to it yet (done in the locate window).
    Picked,
    /// The mesh is aligned to the picked rig.
    Aligned,
}

/// Whether a fit has finished and how its result was obtained.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FitState {
    /// No fit has finished yet.
    #[default]
    NotDone,
    /// A fit has finished and its result is shown.
    Shown,
    /// The fit was restored from the saved plan without a render; it can be shown and accepted
    /// without the rig, the alignment or the calibration.
    Restored,
}

/// What has been done so far; the inputs of [`reachable`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StepFacts {
    /// The rig and the alignment.
    pub rig: RigState,
    /// The number of views of the rig.
    pub views_total: usize,
    /// Views with a stone photo and at least one white frame.
    pub with_white_frame: usize,
    /// Views whose transmittance is computed and masked.
    pub prepared_views: usize,
    /// A camera response and a backlight spectrum are in place.
    pub calibration_applied: bool,
    /// The fit.
    pub fit: FitState,
    /// A step runs; it closes no step in `blocker`, but every pill names it as its reason.
    pub busy: bool,
}

/// The fewest views a fit needs (the solver cross-validates by leaving one view out).
pub const MIN_VIEWS: usize = 2;

/// Why a rig with fewer than [`MIN_VIEWS`] views cannot be used.
pub const TOO_FEW_VIEWS: &str = "This rig has fewer than two views. A fit compares the views with each other: pick or create a rig with at least two.";

/// Whether `step` can be opened now.
#[must_use]
pub fn reachable(step: Step, facts: &StepFacts) -> bool {
    blocker(step, facts).is_none()
}

/// Why `step` cannot be opened now, in a sentence for a tooltip; `None` when it can.
#[must_use]
pub fn blocker(step: Step, facts: &StepFacts) -> Option<&'static str> {
    match step {
        Step::Checklist => None,
        Step::Import => match facts.rig {
            RigState::Missing => Some("Pick a camera rig first."),
            _ if facts.views_total < MIN_VIEWS => Some(TOO_FEW_VIEWS),
            RigState::Picked => {
                Some("Align the mesh to the rig first (Locate Inclusion from Photos, step 2).")
            }
            RigState::Aligned => None,
        },
        Step::Calibration => blocker(Step::Import, facts).or_else(|| {
            (facts.with_white_frame < MIN_VIEWS)
                .then_some("Load a stone photo and a white frame for at least two views first.")
        }),
        Step::Masks => blocker(Step::Calibration, facts).or_else(|| {
            (facts.prepared_views < MIN_VIEWS)
                .then_some("Prepare the photos first (Photos step).")
        }),
        Step::Surfaces => blocker(Step::Masks, facts),
        Step::Fit => blocker(Step::Surfaces, facts).or(if facts.calibration_applied {
            None
        } else {
            Some("Apply the calibration first.")
        }),
        Step::Compare | Step::Accept => match facts.fit {
            FitState::Restored => None,
            FitState::Shown => blocker(Step::Fit, facts),
            FitState::NotDone => blocker(Step::Fit, facts).or(Some("Run the fit first.")),
        },
    }
}

/// Why the step strip shows `step` as closed, `""` when it is open. While a step runs, every
/// step is closed.
#[must_use]
pub fn closed_reason(step: Step, facts: &StepFacts) -> &'static str {
    if facts.busy {
        "A step is running. Wait for it or press Cancel."
    } else {
        blocker(step, facts).unwrap_or("")
    }
}

/// The reachability of every step, for the step strip.
#[must_use]
pub fn reachable_all(facts: &StepFacts) -> [bool; 8] {
    let mut out = [false; 8];
    for step in Step::ALL {
        out[step.index()] = reachable(step, facts);
    }
    out
}

/// The step the Next button goes to from `current`, if it can go there.
#[must_use]
pub fn next_step(current: Step, facts: &StepFacts) -> Option<Step> {
    Step::ALL
        .get(current.index() + 1)
        .copied()
        .filter(|&next| reachable(next, facts))
}

/// The step to show when the facts change under the current one (a photo was replaced, the rig
/// changed): the current step if it is still reachable, else the last reachable step before it.
#[must_use]
pub fn settle(current: Step, facts: &StepFacts) -> Step {
    let mut step = current;
    while !reachable(step, facts) {
        match step.previous() {
            Some(previous) => step = previous,
            None => break,
        }
    }
    step
}

#[cfg(test)]
mod tests {
    use super::*;

    fn done() -> StepFacts {
        StepFacts {
            rig: RigState::Aligned,
            views_total: 8,
            with_white_frame: 8,
            prepared_views: 8,
            calibration_applied: true,
            fit: FitState::Shown,
            busy: false,
        }
    }

    #[test]
    fn nothing_done_opens_only_the_checklist() {
        let reach = reachable_all(&StepFacts::default());
        assert_eq!(
            reach,
            [true, false, false, false, false, false, false, false]
        );
    }

    #[test]
    fn a_rig_without_alignment_blocks_the_photos() {
        let facts = StepFacts {
            rig: RigState::Picked,
            views_total: 8,
            ..StepFacts::default()
        };
        assert!(!reachable(Step::Import, &facts));
        assert!(blocker(Step::Import, &facts).unwrap().contains("Align"));
        let aligned = StepFacts {
            rig: RigState::Aligned,
            ..facts
        };
        assert!(reachable(Step::Import, &aligned));
        assert!(!reachable(Step::Calibration, &aligned));
    }

    #[test]
    fn calibration_needs_stone_and_white_frames_in_two_views() {
        let mut facts = StepFacts {
            rig: RigState::Aligned,
            views_total: 8,
            with_white_frame: 1,
            ..StepFacts::default()
        };
        assert!(!reachable(Step::Calibration, &facts));
        facts.with_white_frame = 2;
        assert!(reachable(Step::Calibration, &facts));
    }

    #[test]
    fn masks_and_surfaces_need_prepared_views_but_not_the_calibration() {
        let mut facts = StepFacts {
            rig: RigState::Aligned,
            views_total: 8,
            with_white_frame: 8,
            ..StepFacts::default()
        };
        assert!(!reachable(Step::Masks, &facts));
        facts.prepared_views = 8;
        assert!(reachable(Step::Masks, &facts));
        assert!(reachable(Step::Surfaces, &facts));
        assert!(!reachable(Step::Fit, &facts));
        facts.calibration_applied = true;
        assert!(reachable(Step::Fit, &facts));
        assert!(!reachable(Step::Compare, &facts));
        assert!(!reachable(Step::Accept, &facts));
    }

    #[test]
    fn a_finished_fit_opens_everything() {
        assert_eq!(reachable_all(&done()), [true; 8]);
        assert!(Step::ALL.iter().all(|&s| blocker(s, &done()).is_none()));
    }

    #[test]
    fn a_running_step_closes_no_step_by_itself() {
        let facts = StepFacts {
            busy: true,
            ..done()
        };
        assert_eq!(reachable_all(&facts), [true; 8]);
        assert_eq!(settle(Step::Accept, &facts), Step::Accept);
    }

    #[test]
    fn a_restored_fit_opens_compare_and_accept_without_the_rig_or_the_calibration() {
        let facts = StepFacts {
            fit: FitState::Restored,
            ..StepFacts::default()
        };
        assert!(reachable(Step::Compare, &facts));
        assert!(reachable(Step::Accept, &facts));
        assert!(
            !reachable(Step::Fit, &facts),
            "a new fit still needs its inputs"
        );
        assert!(!reachable(Step::Import, &facts));
        // Without a restored fit the old chain applies.
        let fresh = StepFacts {
            fit: FitState::Shown,
            ..StepFacts::default()
        };
        assert!(!reachable(Step::Accept, &fresh));
    }

    #[test]
    fn a_rig_with_two_views_needs_both() {
        let mut facts = StepFacts {
            rig: RigState::Aligned,
            views_total: 2,
            with_white_frame: 1,
            ..StepFacts::default()
        };
        assert!(!reachable(Step::Calibration, &facts));
        facts.with_white_frame = 2;
        assert!(reachable(Step::Calibration, &facts));
        facts.prepared_views = 1;
        assert_eq!(
            blocker(Step::Masks, &facts),
            Some("Prepare the photos first (Photos step).")
        );
        facts.prepared_views = 2;
        assert_eq!(blocker(Step::Masks, &facts), None);
    }

    #[test]
    fn a_rig_with_one_view_is_refused_on_the_first_step() {
        assert_eq!(
            TOO_FEW_VIEWS,
            "This rig has fewer than two views. A fit compares the views with each other: pick or create a rig with at least two."
        );
        let of = |n: usize| StepFacts {
            views_total: n,
            with_white_frame: n,
            prepared_views: n,
            ..done()
        };
        for n in [0, 1] {
            assert_eq!(blocker(Step::Import, &of(n)), Some(TOO_FEW_VIEWS), "{n}");
            assert_eq!(
                reachable_all(&of(n)),
                [true, false, false, false, false, false, false, false],
                "{n}"
            );
        }
        assert_eq!(blocker(Step::Import, &of(2)), None);
        assert_eq!(reachable_all(&of(2)), [true; 8]);
        let missing = StepFacts {
            rig: RigState::Missing,
            ..of(1)
        };
        assert_eq!(
            blocker(Step::Import, &missing),
            Some("Pick a camera rig first.")
        );
        let picked = StepFacts {
            rig: RigState::Picked,
            ..of(1)
        };
        assert_eq!(blocker(Step::Import, &picked), Some(TOO_FEW_VIEWS));
        let restored = StepFacts {
            fit: FitState::Restored,
            ..of(1)
        };
        assert!(reachable(Step::Compare, &restored));
        assert!(reachable(Step::Accept, &restored));
    }

    #[test]
    fn next_goes_one_step_when_it_is_reachable() {
        let facts = done();
        assert_eq!(next_step(Step::Checklist, &facts), Some(Step::Import));
        assert_eq!(next_step(Step::Accept, &facts), None);
        assert_eq!(next_step(Step::Checklist, &StepFacts::default()), None);
    }

    #[test]
    fn settle_falls_back_to_the_last_reachable_step() {
        let mut facts = done();
        facts.fit = FitState::NotDone;
        assert_eq!(settle(Step::Compare, &facts), Step::Fit);
        facts.calibration_applied = false;
        assert_eq!(settle(Step::Compare, &facts), Step::Surfaces);
        assert_eq!(
            settle(Step::Checklist, &StepFacts::default()),
            Step::Checklist
        );
        facts.rig = RigState::Picked;
        assert_eq!(settle(Step::Fit, &facts), Step::Checklist);
    }

    #[test]
    fn a_closed_step_says_what_is_missing() {
        const RUNNING: &str = "A step is running. Wait for it or press Cancel.";
        let aligned = StepFacts {
            rig: RigState::Aligned,
            views_total: 8,
            ..StepFacts::default()
        };
        let rows = [
            (StepFacts::default(), Step::Import, "Pick a camera rig first."),
            (StepFacts::default(), Step::Checklist, ""),
            (
                StepFacts {
                    rig: RigState::Picked,
                    ..aligned
                },
                Step::Import,
                "Align the mesh to the rig first (Locate Inclusion from Photos, step 2).",
            ),
            (
                StepFacts {
                    with_white_frame: 1,
                    ..aligned
                },
                Step::Calibration,
                "Load a stone photo and a white frame for at least two views first.",
            ),
            (
                StepFacts {
                    with_white_frame: 8,
                    ..aligned
                },
                Step::Masks,
                "Prepare the photos first (Photos step).",
            ),
            (
                StepFacts {
                    with_white_frame: 8,
                    prepared_views: 8,
                    ..aligned
                },
                Step::Fit,
                "Apply the calibration first.",
            ),
            (
                StepFacts {
                    fit: FitState::NotDone,
                    ..done()
                },
                Step::Compare,
                "Run the fit first.",
            ),
        ];
        for (facts, step, reason) in rows {
            assert_eq!(closed_reason(step, &facts), reason, "{step:?}");
            let busy = StepFacts {
                busy: true,
                ..facts
            };
            for step in Step::ALL {
                assert_eq!(closed_reason(step, &busy), RUNNING, "{step:?}");
            }
        }
        for step in Step::ALL {
            assert_eq!(closed_reason(step, &done()), "", "{step:?}");
        }
        let busy = StepFacts {
            busy: true,
            ..done()
        };
        assert_eq!(settle(Step::Fit, &busy), Step::Fit);
    }

    /// The number of a step's page in the window file is the number of the step.
    #[test]
    fn the_accept_step_is_the_eighth() {
        assert_eq!(Step::Accept.index(), 7);
        assert_eq!(Step::from_index(7), Some(Step::Accept));
        assert_eq!(Step::Fit.index(), 5);
        assert_eq!(Step::from_index(8), None);
        assert_eq!(Step::from_index(-1), None);
    }

    #[test]
    fn indices_round_trip() {
        for (i, step) in Step::ALL.iter().enumerate() {
            assert_eq!(step.index(), i);
            assert_eq!(Step::from_index(i32::try_from(i).unwrap()), Some(*step));
        }
        assert_eq!(Step::from_index(-1), None);
        assert_eq!(Step::from_index(8), None);
        assert_eq!(Step::Checklist.previous(), None);
        assert_eq!(Step::Import.previous(), Some(Step::Checklist));
    }
}
