//! Which commands the palette offers on the page on screen.
//!
//! Each command belongs to the pages where it does something (the picture's controls and the
//! designing commands on the Design place, the instructions on the Cutting Instructions tab),
//! and the palette lists only the commands of the page on screen. A command on that page that
//! cannot run right now (no tier selected, nothing to undo, a library design on the picture)
//! still shows, greyed with its reason.
//!
//! The rule is [`pages_of`]: a few groups by command id, then the category (every tier and
//! solve command is a designing command). [`needs_editor_design`] names the designing commands
//! that also need the editor's design on the picture. The guide's own runs of a command
//! (`commands::run_unlocked`) do not go through the page rule.

use super::registry::{Availability as _, Run};
use pleochroma_editor::commands::{
    registry::{Category, Command},
    state::{CommandState, Fact},
};

/// A page of the main window, as far as the palette is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// The Design place: the picture, the side panel and the designing commands.
    Design,
    /// The Cutting Instructions tab.
    CuttingTable,
    /// The Files & Downloads tab.
    Files,
}

impl Page {
    /// The page `state` was captured on.
    #[must_use]
    pub fn of(state: &CommandState) -> Self {
        if state.has(Fact::CuttingTablePage) {
            Self::CuttingTable
        } else if state.has(Fact::FilesPage) {
            Self::Files
        } else {
            Self::Design
        }
    }
}

const ALL: &[Page] = &[Page::Design, Page::CuttingTable, Page::Files];
const DESIGN: &[Page] = &[Page::Design];
const DESIGN_AND_CUTTING: &[Page] = &[Page::Design, Page::CuttingTable];
const BUT_DESIGN: &[Page] = &[Page::CuttingTable, Page::Files];
const BUT_CUTTING: &[Page] = &[Page::Design, Page::Files];
const BUT_FILES: &[Page] = &[Page::Design, Page::CuttingTable];

/// The commands that stop something running: offered on every page, but only while it runs.
const STOPS: &[&str] = &[
    "solve.abandon",
    "solve.deep_cancel",
    "solve.optimize_cancel",
];

/// The view modes a library design shows in as well: they need no design of the editor's.
const PICTURE_MODES: &[&str] = &[
    "view.solid",
    "view.path_traced",
    "view.ray_traced",
    "view.both",
];

/// The designing commands outside the Tiers and Solve groups: the editor's history, variants,
/// view modes, inspector tabs and tools.
fn designing(id: &str) -> bool {
    matches!(
        id,
        "edit.undo"
            | "edit.redo"
            | "history.keep_trial"
            | "file.save_variant"
            | "tools.angle_sweep"
            | "view.solid"
            | "view.path_traced"
            | "view.ray_traced"
            | "view.both"
            | "view.diagram"
            | "view.slice"
            | "view.pick_meet"
            | "view.snap"
    ) || id.starts_with("view.inspector_")
}

/// Whether `command` designs: it changes or inspects the editor's design, so it needs that design
/// on the picture, not a library design or a render job's view. The commands that stop a run and
/// the picture's own view modes do not.
#[must_use]
pub fn needs_editor_design(command: &Command<Run>) -> bool {
    !STOPS.contains(&command.id)
        && !PICTURE_MODES.contains(&command.id)
        && (matches!(command.category, Category::Tiers | Category::Solve) || designing(command.id))
}

/// The pages `command` is offered on.
#[must_use]
pub fn pages_of(command: &Command<Run>) -> &'static [Page] {
    match command.id {
        // Going to the page already on screen does nothing.
        "view.tab_3d" => BUT_DESIGN,
        "view.tab_cutting" => BUT_CUTTING,
        "view.tab_files" => BUT_FILES,
        // The Design place itself, its render controls and the side panel's Stone tab (the
        // material card's RI chart and check set).
        "view.design"
        | "view.fold_panel"
        | "tools.stone_properties"
        | "tools.lighting_environment"
        | "tools.render_output"
        | "tools.render_settings"
        | "tools.export_render"
        | "material.ri_chart"
        | "material.queue_check_set" => DESIGN,
        // The design's instructions, which the Cutting Instructions tab shows too.
        "edit.edit_as_text"
        | "tools.cutting_mode"
        | "file.export_diagram"
        | "file.copy_instructions" => DESIGN_AND_CUTTING,
        id if STOPS.contains(&id) => ALL,
        id if designing(id) => DESIGN,
        _ => match command.category {
            Category::Tiers | Category::Solve => DESIGN,
            Category::File | Category::Edit | Category::View | Category::Tools | Category::Help => {
                ALL
            }
        },
    }
}

/// Whether the palette lists `command` in `state`: it belongs to the page on screen, and a
/// command that stops something is listed only while that runs.
#[must_use]
pub fn offered(command: &Command<Run>, state: &CommandState) -> bool {
    pages_of(command).contains(&Page::of(state))
        && (!STOPS.contains(&command.id) || command.availability(state).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::commands::table::COMMANDS;
    use pleochroma_cut_core::{Design, PreformSpec};
    use pleochroma_cut_test_support::markdown::Page as ManualPage;
    use pleochroma_editor::{commands::state::GuideGroup, deep_solve, long_jobs::LongJob};
    use std::collections::BTreeSet;

    /// Every fact a check reads, without the three that say which page is on screen.
    const TURNED: &[Fact] = &[
        Fact::Editor,
        Fact::Design,
        Fact::TierSelected,
        Fact::CanUndo,
        Fact::CanRedo,
        Fact::DeepSolveAvailable,
        Fact::OptimizeAvailable,
        Fact::HasSnapshot,
        Fact::HasLastSaved,
        Fact::LibrarySelected,
        Fact::HasJobs,
        Fact::JobViewShown,
        Fact::JobViewCanUpdate,
        Fact::CanQueueCheckSet,
        Fact::EditorDesignShown,
        Fact::DiagramView,
        Fact::SimpleInterface,
        Fact::AdvancedShown,
        Fact::LibraryOpen,
        Fact::QuestionOpen,
        Fact::CuttingReady,
    ];

    fn command(id: &str) -> &'static Command<Run> {
        COMMANDS
            .iter()
            .find(|command| command.id == id)
            .unwrap_or_else(|| panic!("no command {id}"))
    }

    /// The ready state (a design open, everything possible) on `page`.
    fn on(page: Page) -> CommandState {
        CommandState::ready()
            .with(Fact::EditView, page == Page::Design)
            .with(Fact::CuttingTablePage, page == Page::CuttingTable)
            .with(Fact::FilesPage, page == Page::Files)
    }

    #[test]
    fn the_page_follows_the_captured_facts() {
        for page in [Page::Design, Page::CuttingTable, Page::Files] {
            assert_eq!(Page::of(&on(page)), page);
        }
    }

    #[test]
    fn the_design_place_offers_the_designing_and_the_picture_commands() {
        let design = on(Page::Design);
        for id in [
            "tiers.add",
            "tiers.delete",
            "solve.run",
            "solve.optimize",
            "solve.retarget",
            "edit.undo",
            "view.solid",
            "view.path_traced",
            "view.diagram",
            "view.inspector_tier",
            "view.slice",
            "view.pick_meet",
            "tools.angle_sweep",
            "tools.render_settings",
            "tools.export_render",
            "view.design",
            "view.fold_panel",
            "file.save",
            "help.manual",
            "tools.plan_rough",
        ] {
            assert!(offered(command(id), &design), "{id} on the Design place");
        }
        assert!(
            !offered(command("view.tab_3d"), &design),
            "Go to Design on the Design place"
        );
    }

    /// A library design on the picture greys the designing commands and keeps the picture's own.
    #[test]
    fn a_library_design_on_the_picture_greys_the_designing_commands() {
        let library = on(Page::Design).with(Fact::EditorDesignShown, false);
        for id in [
            "tiers.add",
            "solve.run",
            "solve.optimize",
            "edit.undo",
            "view.diagram",
            "view.inspector_tier",
            "view.slice",
            "view.pick_meet",
            "view.snap",
            "tools.angle_sweep",
        ] {
            assert!(offered(command(id), &library), "{id} stays listed");
            assert_eq!(
                command(id).availability(&library),
                Err("Go back to your own design first".into()),
                "{id}"
            );
        }
        for id in [
            "view.solid",
            "view.path_traced",
            "view.ray_traced",
            "view.both",
            "tools.render_settings",
            "tools.export_render",
            "view.design",
            "solve.optimize_cancel",
            "file.load_selected",
        ] {
            assert_eq!(command(id).availability(&library), Ok(()), "{id}");
        }
    }

    /// The palette's routes to the still export and the tilt window follow
    /// the guide's locks like the Render tab's buttons, each lock on its own. Fails when a lock
    /// is bypassed from the palette.
    #[test]
    fn the_palette_launches_follow_the_file_and_the_advanced_lock() {
        let design = on(Page::Design);
        for (locked, shut, open) in [
            (
                GuideGroup::FileOps,
                "tools.export_render",
                "tools.tilt_chart",
            ),
            (
                GuideGroup::Advanced,
                "tools.tilt_chart",
                "tools.export_render",
            ),
        ] {
            let state = design.clone().with(Fact::Allows(locked), false);
            assert!(command(shut).availability(&state).is_err(), "{shut}");
            assert_eq!(command(open).availability(&state), Ok(()), "{open}");
            assert_eq!(command(shut).availability(&design), Ok(()), "{shut}");
        }
    }

    #[test]
    fn the_design_commands_that_need_the_editor_design_are_the_designing_ones() {
        for id in ["tiers.add", "solve.run", "edit.undo", "view.diagram"] {
            assert!(needs_editor_design(command(id)), "{id}");
        }
        for id in [
            "view.solid",
            "solve.abandon",
            "solve.optimize_cancel",
            "tools.render_output",
            "file.save",
            "help.manual",
        ] {
            assert!(!needs_editor_design(command(id)), "{id}");
        }
    }

    #[test]
    fn the_cutting_table_offers_the_instructions_but_no_tier_or_render_command() {
        let cutting = on(Page::CuttingTable);
        for id in [
            "edit.edit_as_text",
            "tools.cutting_mode",
            "file.export_cutting_sheet",
            "file.export_cutting_sheet_pdf",
        ] {
            assert!(offered(command(id), &cutting), "{id} on the cutting table");
        }
        for id in ["tiers.add", "tools.render_settings", "view.tab_cutting"] {
            assert!(!offered(command(id), &cutting), "{id} on the cutting table");
        }
        for (page, listed) in [
            (Page::Design, true),
            (Page::CuttingTable, true),
            (Page::Files, false),
        ] {
            assert_eq!(
                offered(command("file.copy_instructions"), &on(page)),
                listed,
                "{page:?}"
            );
        }
    }

    #[test]
    fn a_stop_command_is_listed_on_every_page_only_while_its_work_runs() {
        for page in [Page::Design, Page::Files] {
            let running = on(page);
            assert!(
                offered(command("solve.optimize_cancel"), &running),
                "{page:?}"
            );
            let idle = running.with(Fact::OptimizeRunning, false);
            assert!(
                !offered(command("solve.optimize_cancel"), &idle),
                "{page:?}"
            );
        }
    }

    /// The reasons the palette can show under a row, without their full stop.
    fn shown_reasons() -> BTreeSet<String> {
        let design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 8, 1.54);
        let needs_proportions = deep_solve::availability(&design, None).1;
        let mut reasons = BTreeSet::new();
        for page in [Page::Design, Page::CuttingTable, Page::Files] {
            let base = on(page);
            let mut states: Vec<CommandState> = TURNED
                .iter()
                .map(|&fact| base.clone().with(fact, !base.has(fact)))
                .collect();
            states.extend(GuideGroup::ALL.map(|group| base.clone().with(Fact::Allows(group), false)));
            states.push(base.clone().with_running(vec![LongJob::Optimize]));
            let mut unprinted = base.with(Fact::DeepSolveAvailable, false);
            unprinted.explain(Fact::DeepSolveAvailable, &needs_proportions);
            states.push(unprinted);
            for state in &states {
                for command in COMMANDS.iter().filter(|command| offered(command, state)) {
                    if let Err(reason) = command.availability(state) {
                        reasons.insert(reason.trim_end_matches('.').to_owned());
                    }
                }
            }
        }
        reasons
    }

    /// Every reason in the manual's table can stand under a row of the palette.
    ///
    /// Fails on a row for a reason no listed command shows, for example "No solve is running".
    #[test]
    fn the_manual_lists_only_reasons_a_listed_command_can_show() {
        let reasons = shown_reasons();
        let table = ManualPage::open("docs/manual/19-command-palette-and-keyboard.md")
            .table("Why Some Rows Look Dim");
        let cells: Vec<&str> = table.iter().skip(1).map(|row| row[0].as_str()).collect();
        assert!(cells.len() >= 15, "{cells:?}");
        for cell in &cells {
            for part in cell.split(" / ") {
                assert!(reasons.contains(part), "no listed command shows {part:?}");
            }
        }
        for wanted in [
            "Wait for Optimize to finish",
            "Switch to the Advanced interface first",
            "Deep Solve needs this design's printed proportions. Enter the figures from its published source",
        ] {
            assert!(cells.contains(&wanted), "{wanted}");
        }
        for never in ["No solve is running", "Open the Design place first"] {
            assert!(!reasons.contains(never), "{never}");
        }
    }

    #[test]
    fn the_palette_chapter_names_the_commands_that_stop_a_run() {
        let titles: Vec<&str> = STOPS.iter().map(|&id| command(id).title).collect();
        assert_eq!(titles, ["Cancel Solve", "Cancel Deep Solve", "Cancel Optimize"]);
        let section = ManualPage::topic("19-command-palette-and-keyboard#opening-the-palette");
        for title in titles {
            assert!(section.contains(&format!("**{title}**")), "{title}");
        }
        assert!(section.contains("appear on every page, but only while that work runs"));
    }

    #[test]
    fn every_command_is_offered_somewhere() {
        for command in COMMANDS {
            assert!(
                !pages_of(command).is_empty(),
                "{} is offered nowhere",
                command.id
            );
        }
    }
}
