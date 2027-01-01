//! The welcome tour: a short, static guide of reading steps that points at the main
//! parts of the window. Shown once to a new user and on request afterwards
//! (Edit > Preferences... > "Show the Welcome Tour Again").

use super::{Guide, GuideCategory, GuideStep, StartingState};

/// The tour's guide id; progress is saved under it.
pub const WELCOME_TOUR_ID: &str = "welcome-tour";

/// The welcome tour. Every step is a reading step (Next), nothing is locked, and no
/// design is needed: it only points.
#[must_use]
pub fn welcome_tour_guide() -> Guide {
    Guide::new(
        WELCOME_TOUR_ID,
        "Welcome Tour",
        "A two-minute look at the library, the editor, the picture and the help.",
        GuideCategory::GettingStarted,
    )
    .starting(StartingState::CurrentDesign)
    .with_steps([
        welcome_step(),
        library_step(),
        command_bar_step(),
        tier_table_step(),
        inspector_step(),
        picture_step(),
        simple_and_advanced_step(),
        help_and_command_palette_step(),
    ])
}

fn welcome_step() -> GuideStep {
    GuideStep::new(
        "Welcome to Pleochroma Cut",
        "Design a faceted gem, check that it closes, and see how it performs.",
    )
    .actions([
        "Read each step, then click [[Next]].",
        "Close this panel at any time with the cross at its top right.",
    ])
    .why("You can run this tour again from Edit > Preferences..., with [[Show the Welcome Tour Again]] under Tutorials.")
}

fn library_step() -> GuideStep {
    GuideStep::new(
        "The library",
        "The panel on the left lists the designs you have imported.",
    )
    .actions([
        "Type in the search box at the top of the window to find a design by name.",
        "Click a design in the list to see its picture and numbers. It opens in the editor at once when nothing would be lost.",
        "[[File]] > [[Load Selected]] on the command bar opens the selected design on demand, and asks first when the design on screen has unsaved changes.",
    ])
    .why("The [[Import]] button in the top bar adds your own .psdd, .asc, .gem and .gcs files, or a whole folder of them, to the library.")
}

fn command_bar_step() -> GuideStep {
    GuideStep::new(
        "The command bar",
        "The row of buttons above the picture holds the actions you use most.",
    )
    .actions([
        "[[Undo]] and [[Redo]] step through your changes. [[Solve]] works out the depth of every tier.",
        "The [[File]] menu at the right holds [[New Design...]], [[Open...]], [[Load Selected]], [[Save]] and the exports.",
    ])
    .highlight("solve_button")
}

fn tier_table_step() -> GuideStep {
    GuideStep::new(
        "The tier table",
        "A design is a list of tiers. Each row is one tier of facets.",
    )
    .actions([
        "Click a row to select it.",
        "Read across a row: its name, angle, index positions and what it meets.",
        "Use [[+ Add Tier]] above the table to add a tier, and the \u{2026} menu on a row to move, copy or delete it.",
    ])
    .highlight("tier_table")
}

fn inspector_step() -> GuideStep {
    GuideStep::new(
        "The inspector",
        "The panel beside the table edits the tier you selected.",
    )
    .actions([
        "The inspector's [[Tier]] tab changes one tier's angle, indices and name.",
        "The other tabs hold the rough ([[Preform]]), [[Optimize]] and the [[History]] of your edits.",
        "The cutting order is on the [[Cutting Instructions]] tab of the design header.",
    ])
    .highlight("inspector_tier")
}

fn picture_step() -> GuideStep {
    GuideStep::new(
        "The picture",
        "The picture in the middle shows the stone as you build it.",
    )
    .actions([
        "Drag in the picture to turn the stone.",
        "The buttons choose [[Solid]], [[Path-Traced]], [[Ray-Traced]] or [[Diagram]]. Keep [[Solid]] selected with either tracer to see facet edges over the picture.",
        "Press 1 to 5 to switch the view from the keyboard: [[Solid]], [[Path-Traced]], [[Solid]] and [[Path-Traced]], [[Diagram]] and [[Ray-Traced]].",
        "The side panel beside the picture has four tabs: [[Tiers]] for the design, and [[Stone]], [[Lighting]] and [[Render]] for how the picture looks.",
    ])
}

fn simple_and_advanced_step() -> GuideStep {
    GuideStep::new(
        "Simple and Advanced",
        "One switch decides how many controls the whole app shows.",
    )
    .actions([
        "Find the [[Simple]] | [[Advanced]] switch in the top bar, next to the logo.",
        "[[Simple]] shows what most designs need. [[Advanced]] shows everything.",
    ])
    .why("You can change it at any time. Your designs are not affected.")
}

fn help_and_command_palette_step() -> GuideStep {
    GuideStep::new(
        "Help and the command palette",
        "Everything you need to learn more is a click or a keystroke away.",
    )
    .actions([
        "[[Help]] > [[Tutorials...]] lists short guided lessons, one for each tool.",
        "[[Help]] > [[User Manual]] opens the full manual inside the app.",
        "Press Ctrl+K to search the commands of the page on screen by name and run one.",
    ])
    .why("That is the whole tour. Click Finish, then try a tutorial or start a design.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guide::{ALL_GROUPS, Goal, Group, HIGHLIGHT_TARGETS, StepField};

    #[test]
    fn the_tour_keeps_its_original_steps_and_settings() {
        let tour = welcome_tour_guide();
        assert_eq!(tour.starting_state, StartingState::CurrentDesign);
        let steps: Vec<_> = tour
            .steps
            .iter()
            .map(|step| (step.title.as_str(), step.highlight_target.as_str()))
            .collect();
        assert_eq!(
            steps,
            [
                ("Welcome to Pleochroma Cut", ""),
                ("The library", ""),
                ("The command bar", "solve_button"),
                ("The tier table", "tier_table"),
                ("The inspector", "inspector_tier"),
                ("The picture", ""),
                ("Simple and Advanced", ""),
                ("Help and the command palette", ""),
            ],
        );
        // The word for the place is "the picture".
        assert!(!tour.summary.contains("viewport"), "{}", tour.summary);
        for step in &tour.steps {
            for field in std::iter::once(StepField::Title).chain(step.fields()) {
                let text = step.text(field);
                assert!(!text.contains("viewport"), "{:?}: {text}", step.title);
            }
        }

        let allowed = [
            Group::NewDesign,
            Group::TierForm,
            Group::TierTable,
            Group::DesignSettings,
            Group::Solve,
            Group::PreformTab,
            Group::Advanced,
            Group::ViewTabs,
            Group::FileOps,
            Group::History,
        ];
        for step in &tour.steps {
            assert!(matches!(step.goal, Goal::Manual), "{:?}", step.title);
            assert_eq!(step.allow, allowed, "{:?}", step.title);
        }
    }

    #[test]
    fn the_tour_is_fit_to_run_and_has_only_reading_steps() {
        let tour = welcome_tour_guide();
        assert_eq!(tour.problem(), None);
        assert!(tour.steps.len() >= 6, "a tour covers the main window");
        assert!(tour.steps.iter().all(GuideStep::is_manual));
        assert!(matches!(tour.starting_state, StartingState::CurrentDesign));
        assert!(
            tour.steps
                .iter()
                .all(|step| matches!(step.goal, Goal::Manual)),
            "every step waits for Next"
        );
    }

    #[test]
    fn the_tour_locks_nothing() {
        let tour = welcome_tour_guide();
        for step in &tour.steps {
            for group in ALL_GROUPS {
                assert!(
                    step.allow.contains(group),
                    "{:?} locks {group:?}",
                    step.title
                );
            }
        }
    }

    /// The tour is shown on first run, in the Simple interface, whose inspector has the Tier,
    /// Preform, Optimize and History tabs. The Schedule tab is retired, so no tour line names
    /// it: the cut order is on the Cutting Instructions page.
    #[test]
    fn the_tour_names_the_tabs_the_simple_interface_shows() {
        let tour = welcome_tour_guide();
        let inspector = tour
            .steps
            .iter()
            .find(|step| step.title == "The inspector")
            .expect("the tour has an inspector step");
        let names: Vec<_> = (0..inspector.actions.len())
            .flat_map(|at| inspector.field_control_names(crate::guide::StepField::Action(at)))
            .collect();
        for tab in ["Tier", "Preform", "Optimize", "History"] {
            assert!(
                names.contains(&tab),
                "the inspector step omits {tab}: {names:?}"
            );
        }
        assert!(!names.contains(&"Tiers"), "the tab reads Tier: {names:?}");
        assert!(
            inspector
                .actions
                .iter()
                .all(|line| !line.contains("Schedule")),
            "the retired Schedule tab is not named: {:?}",
            inspector.actions
        );
    }

    /// The tour claims no more for the palette than it does: it lists the commands of the page
    /// on screen.
    #[test]
    fn the_palette_is_said_to_list_the_page_on_screen() {
        assert_eq!(
            help_and_command_palette_step().actions[2],
            "Press Ctrl+K to search the commands of the page on screen by name and run one."
        );
    }

    #[test]
    fn every_outline_the_tour_asks_for_exists() {
        let tour = welcome_tour_guide();
        for step in &tour.steps {
            assert!(
                HIGHLIGHT_TARGETS.contains(&step.highlight_target.as_str()),
                "{:?}",
                step.title
            );
        }
    }

    /// The library step names the Import button as the top bar draws it, with the file kinds
    /// it takes, a file or a whole folder of them, added to the library. The inspector step
    /// names the Tier tab as the inspector draws it, marked as a control.
    #[test]
    fn the_tour_names_the_import_button_and_the_inspectors_tier_tab() {
        let tour = welcome_tour_guide();
        let library = tour
            .steps
            .iter()
            .find(|step| step.title == "The library")
            .expect("the tour has a library step");
        assert_eq!(
            library.why,
            "The Import button in the top bar adds your own .psdd, .asc, .gem and .gcs files, \
             or a whole folder of them, to the library."
        );
        assert_eq!(library.field_control_names(StepField::Why), ["Import"]);
        let inspector = tour
            .steps
            .iter()
            .find(|step| step.title == "The inspector")
            .expect("the tour has an inspector step");
        assert_eq!(
            inspector.actions[0],
            "The inspector's Tier tab changes one tier's angle, indices and name."
        );
        assert_eq!(
            inspector.field_control_names(StepField::Action(0)),
            ["Tier"]
        );
    }

    /// The welcome step says where the tour can be run again, marking the button that
    /// Preferences draws there.
    #[test]
    fn the_tour_names_the_preferences_button_that_shows_it_again() {
        let tour = welcome_tour_guide();
        let welcome = tour.steps.first().expect("the tour has a welcome step");
        assert_eq!(welcome.title, "Welcome to Pleochroma Cut");
        assert_eq!(
            welcome.why,
            "You can run this tour again from Edit > Preferences..., with Show the Welcome \
             Tour Again under Tutorials."
        );
        assert_eq!(
            welcome.field_control_names(StepField::Why),
            ["Show the Welcome Tour Again"]
        );
    }
}
