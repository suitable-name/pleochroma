//! What a harness does on a step that only advances with Next.
//!
//! Plain data and no window. The video harness and the UI harness read the same table; the route
//! a row names lives in `harness_routes::reading`.

/// The routes of `harness_routes` that work a reading step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadingRoute {
    /// The Faceting Machine section of Preferences.
    FacetingMachine,
    /// The pavilion's grade to Ground (Fine) and back to Prepolish.
    GroundAndBack,
    /// Drags the picture there and back, then Reseed and Undo.
    TurnAndReseed,
    /// The Doubling over the picture while the axis goes into the table plane.
    ReadDoubling,
    /// The Tourmaline axis lengthwise, then across the width.
    CompareAxisTurns,
    /// The note about the second axis, then Violet Face-Up again.
    ShowSecondAxisNote,
    /// The orientation rule of the Rough Planner, opened and folded.
    ReadRule,
    /// The table of all figures of the layouts, opened and folded.
    ShowAllFigures,
}

impl ReadingRoute {
    /// Whether the route works controls of the side panel, which the floating guide panel can
    /// cover.
    #[must_use]
    pub const fn in_side_panel(self) -> bool {
        match self {
            // Preferences is a dialog, and the Rough Planner a window of its own.
            Self::FacetingMachine | Self::ReadRule | Self::ShowAllFigures => false,
            Self::GroundAndBack
            | Self::TurnAndReseed
            | Self::ReadDoubling
            | Self::CompareAxisTurns
            | Self::ShowSecondAxisNote => true,
        }
    }
}

/// What a harness does on a reading step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    /// Works what the step asks for.
    Do(ReadingRoute),
    /// Only shows the step: there is nothing to work, or a reason not to.
    Look(&'static str),
    /// The video harness has an action of its own for it.
    Filmed,
}

/// One row of [`READING_STEPS`].
#[derive(Clone, Copy, Debug)]
pub struct ReadingStep {
    /// The lesson's id.
    pub lesson: &'static str,
    /// The step's title.
    pub title: &'static str,
    /// What is done on it.
    pub act: Reading,
}

/// The reading steps the harnesses have an answer for.
pub const READING_STEPS: &[ReadingStep] = &[
    ReadingStep {
        lesson: "materials-scratch-direction",
        title: "Scratches have a direction",
        act: Reading::Look("explains, names no control"),
    },
    ReadingStep {
        lesson: "materials-scratch-direction",
        title: "Set the Faceting Machine",
        act: Reading::Do(ReadingRoute::FacetingMachine),
    },
    ReadingStep {
        lesson: "materials-scratch-direction",
        title: "Ground facets have no direction",
        act: Reading::Do(ReadingRoute::GroundAndBack),
    },
    ReadingStep {
        lesson: "materials-labradorite-schiller",
        title: "Turn the stone",
        act: Reading::Do(ReadingRoute::TurnAndReseed),
    },
    ReadingStep {
        lesson: "materials-orient-sapphire",
        title: "Read the Doubling",
        act: Reading::Do(ReadingRoute::ReadDoubling),
    },
    ReadingStep {
        lesson: "materials-tourmaline-axis-in-table",
        title: "Compare the two",
        act: Reading::Do(ReadingRoute::CompareAxisTurns),
    },
    ReadingStep {
        lesson: "materials-best-blue-tanzanite",
        title: "Why the Second Axis matters",
        act: Reading::Do(ReadingRoute::ShowSecondAxisNote),
    },
    ReadingStep {
        lesson: "planning-override-orientation",
        title: "Read the rule line",
        act: Reading::Do(ReadingRoute::ReadRule),
    },
    ReadingStep {
        lesson: "library-planner-results",
        title: "Read the Numbers",
        act: Reading::Do(ReadingRoute::ShowAllFigures),
    },
    // Filmed: the video module has an action of its own.
    ReadingStep {
        lesson: "viewing-optical-diagnostics",
        title: "Choose what it shows",
        act: Reading::Filmed,
    },
    ReadingStep {
        lesson: "viewing-optical-diagnostics",
        title: "Turn the stone and look again",
        act: Reading::Filmed,
    },
    ReadingStep {
        lesson: "viewing-optical-diagnostics",
        title: "Export with the legend",
        act: Reading::Filmed,
    },
    ReadingStep {
        lesson: "optimizing-explore-paths",
        title: "Read what it costs",
        act: Reading::Filmed,
    },
    ReadingStep {
        lesson: "materials-scratch-direction",
        title: "Show Surface Finish",
        act: Reading::Filmed,
    },
    ReadingStep {
        lesson: "materials-opal-play-of-color",
        title: "The flashes are on",
        act: Reading::Filmed,
    },
    ReadingStep {
        lesson: "materials-labradorite-schiller",
        title: "The Schiller is on",
        act: Reading::Filmed,
    },
    ReadingStep {
        lesson: "materials-axis-curves",
        title: "Use it on the design",
        act: Reading::Filmed,
    },
    ReadingStep {
        lesson: "materials-color-variants",
        title: "Find it in Color Variants",
        act: Reading::Filmed,
    },
    // Shown without an action.
    ReadingStep {
        lesson: "materials-polish-quality",
        title: "Two kinds of softness",
        act: Reading::Look("explains, names no control"),
    },
    ReadingStep {
        lesson: "materials-silk-sapphire",
        title: "Silk is a set of needles",
        act: Reading::Look("explains, names no control"),
    },
    ReadingStep {
        lesson: "materials-opal-play-of-color",
        title: "Patches of flashing color",
        act: Reading::Look("explains, names no control"),
    },
    ReadingStep {
        lesson: "materials-labradorite-schiller",
        title: "A flash from one direction",
        act: Reading::Look("explains, names no control"),
    },
    ReadingStep {
        lesson: "materials-axis-curves",
        title: "Two rays, two curves",
        act: Reading::Look("explains, names no control"),
    },
    ReadingStep {
        lesson: "materials-axis-curves",
        title: "More in the Material Editor",
        act: Reading::Look("explains, names no control"),
    },
    ReadingStep {
        lesson: "materials-orient-sapphire",
        title: "One special direction",
        act: Reading::Look("explains, names no control"),
    },
    ReadingStep {
        lesson: "materials-tourmaline-axis-in-table",
        title: "Where the axis lies decides the color",
        act: Reading::Look("explains, names no control"),
    },
    ReadingStep {
        lesson: "materials-best-blue-tanzanite",
        title: "Three directions, three colors",
        act: Reading::Look("explains, names no control"),
    },
    ReadingStep {
        lesson: "materials-set-crystal-axis",
        title: "Turn the axis with your hand",
        act: Reading::Look("explains, names no control"),
    },
    ReadingStep {
        lesson: "planning-override-orientation",
        title: "Orient stones to the crystal axis",
        act: Reading::Look("explains, names no control"),
    },
    ReadingStep {
        lesson: "materials-color-variants",
        title: "What a color variant is",
        act: Reading::Look("explains, names no control"),
    },
    ReadingStep {
        lesson: "materials-zone-colors-from-variants",
        title: "A zone color from a variant",
        act: Reading::Look("explains, names no control"),
    },
    ReadingStep {
        lesson: "library-planner-saved-plans",
        title: "Read the Status Chips",
        act: Reading::Look("explains, names no control"),
    },
    ReadingStep {
        lesson: "materials-zone-colors-from-variants",
        title: "Color tiles, From variant and typical zoning",
        act: Reading::Look("names only controls the lesson has worked already"),
    },
    ReadingStep {
        lesson: "materials-silk-sapphire",
        title: "Facets and cabochons",
        act: Reading::Look("the Undo it offers would take away the silk the step talks about"),
    },
    ReadingStep {
        lesson: "library-planner-model-rough",
        title: "Roughs from a Scan",
        act: Reading::Look("needs a scan file of a real rough"),
    },
    ReadingStep {
        lesson: "library-planner-open-in-editor",
        title: "What Arrived",
        act: Reading::Look("the Undo it offers would take away the piece the step describes"),
    },
    ReadingStep {
        lesson: "optimizing-explore-paths",
        title: "A stone with a flat center",
        act: Reading::Look("looks at the stone face up"),
    },
];

/// The row of the step `title` of `lesson`.
#[must_use]
pub fn reading_step(lesson: &str, title: &str) -> Option<&'static ReadingStep> {
    READING_STEPS
        .iter()
        .find(|row| row.lesson == lesson && row.title == title)
}

/// The report's note about a step that is only shown; `step` counts from 0.
#[must_use]
pub fn look_note(lesson: &str, step: usize, why: &str) -> String {
    format!("{lesson} step {}: shown without an action: {why}", step + 1)
}

#[cfg(test)]
mod tests {
    use super::{READING_STEPS, Reading, ReadingRoute, look_note, reading_step};
    use crate::harness_lessons::MODULE_SCRIPTED;
    use pleochroma_editor::guide::GuideCatalog;

    #[test]
    fn every_reading_step_of_a_module_lesson_is_worked_or_explained() {
        let catalog = GuideCatalog::new();
        let mut silent = Vec::new();
        for (id, _) in MODULE_SCRIPTED {
            let guide = catalog.get(id).expect("a lesson of the registry");
            for step in guide.steps.iter().filter(|step| step.is_manual()) {
                if reading_step(id, &step.title).is_none() {
                    silent.push(format!("{id}: {}", step.title));
                }
            }
        }
        assert_eq!(silent, [] as [String; 0]);
        let outside: Vec<_> = READING_STEPS
            .iter()
            .filter(|row| !MODULE_SCRIPTED.iter().any(|(id, _)| *id == row.lesson))
            .map(|row| (row.lesson, row.title))
            .collect();
        assert_eq!(outside, [] as [(&str, &str); 0]);

        let worked = READING_STEPS
            .iter()
            .filter(|row| matches!(row.act, Reading::Do(_)))
            .count();
        let filmed = READING_STEPS
            .iter()
            .filter(|row| row.act == Reading::Filmed)
            .count();
        let reasons: Vec<&str> = READING_STEPS
            .iter()
            .filter_map(|row| match row.act {
                Reading::Look(why) => Some(why),
                Reading::Do(_) | Reading::Filmed => None,
            })
            .collect();
        assert_eq!(
            (READING_STEPS.len(), worked, filmed, reasons.len()),
            (37, 8, 9, 20)
        );
        assert!(reasons.iter().all(|why| !why.is_empty()), "{reasons:?}");
    }

    #[test]
    fn the_steps_that_ask_for_something_are_worked() {
        let mut worked: Vec<_> = READING_STEPS
            .iter()
            .filter_map(|row| match row.act {
                Reading::Do(route) => Some((row.lesson, row.title, route, route.in_side_panel())),
                Reading::Look(_) | Reading::Filmed => None,
            })
            .collect();
        worked.sort_unstable_by_key(|row| (row.0, row.1));
        let mut expected = [
            (
                "materials-scratch-direction",
                "Set the Faceting Machine",
                ReadingRoute::FacetingMachine,
                false,
            ),
            (
                "materials-scratch-direction",
                "Ground facets have no direction",
                ReadingRoute::GroundAndBack,
                true,
            ),
            (
                "materials-labradorite-schiller",
                "Turn the stone",
                ReadingRoute::TurnAndReseed,
                true,
            ),
            (
                "materials-orient-sapphire",
                "Read the Doubling",
                ReadingRoute::ReadDoubling,
                true,
            ),
            (
                "materials-tourmaline-axis-in-table",
                "Compare the two",
                ReadingRoute::CompareAxisTurns,
                true,
            ),
            (
                "materials-best-blue-tanzanite",
                "Why the Second Axis matters",
                ReadingRoute::ShowSecondAxisNote,
                true,
            ),
            (
                "planning-override-orientation",
                "Read the rule line",
                ReadingRoute::ReadRule,
                false,
            ),
            (
                "library-planner-results",
                "Read the Numbers",
                ReadingRoute::ShowAllFigures,
                false,
            ),
        ];
        expected.sort_unstable_by_key(|row| (row.0, row.1));
        assert_eq!(worked, expected);
    }

    #[test]
    fn a_reading_step_is_known_by_lesson_and_title() {
        let catalog = GuideCatalog::new();
        for row in READING_STEPS {
            let named: Vec<_> = catalog
                .get(row.lesson)
                .into_iter()
                .flat_map(|guide| guide.steps.iter())
                .filter(|step| step.title == row.title)
                .collect();
            assert_eq!(named.len(), 1, "{} {:?}", row.lesson, row.title);
            assert!(
                named.iter().all(|step| step.is_manual()),
                "{} {:?} does not only advance with Next",
                row.lesson,
                row.title
            );
        }

        let mut pairs: Vec<_> = READING_STEPS
            .iter()
            .map(|row| (row.lesson, row.title))
            .collect();
        pairs.sort_unstable();
        pairs.dedup();
        assert_eq!(pairs.len(), READING_STEPS.len(), "a step stands twice");

        for (lesson, title) in [
            ("materials-scratch-direction", "Polish the pavilion"),
            ("materials-scratch-direction", "No such step"),
            ("no-such-lesson", "Set the Faceting Machine"),
        ] {
            assert!(reading_step(lesson, title).is_none(), "{lesson} {title}");
        }
    }

    #[test]
    fn the_scratch_lesson_sets_the_faceting_machine() {
        let act = reading_step("materials-scratch-direction", "Set the Faceting Machine")
            .map(|row| row.act);
        assert_eq!(act, Some(Reading::Do(ReadingRoute::FacetingMachine)));
        assert!(!ReadingRoute::FacetingMachine.in_side_panel());
        assert_eq!(
            look_note("materials-silk-sapphire", 7, "needs a scan"),
            "materials-silk-sapphire step 8: shown without an action: needs a scan"
        );
    }
}
