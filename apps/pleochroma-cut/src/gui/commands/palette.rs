//! Wires the command palette's Slint model (`ui/models/command_palette.slint`) to the
//! command table, the search and the recent-command list.
//!
//! The palette's UI owns the open state, the typed query and the highlighted row. Rust owns
//! the list: when the palette opens or the query changes it ranks the table, works out which
//! commands are available right now, and pushes the rows. Choosing a row closes the palette
//! first and runs the command a moment later, on a later pass of the event loop, so a command
//! that opens a dialog or a file picker never runs inside the palette's own handlers.

use crate::gui::messages::MessageKind;
use super::{
    context,
    model::run_by_id,
    registry::{Availability as _, Run},
    state::capture,
    table::COMMANDS,
};
use crate::{
    CommandPaletteModel, MainWindow, PaletteRow,
    gui::{show_toast, tutorial_events::raise},
};
use pleochroma_editor::{
    commands::{
        recents::Recents,
        registry::Command,
        rows::{self, blocked_message, entries, rows_for},
        search::Ranker,
        state::CommandState,
    },
    guide::viewing_events,
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{cell::RefCell, rc::Rc, time::Duration};

/// How long after a command is chosen it runs. Long enough for the palette to close and for
/// the keyboard focus to settle on the main window first, so a dialog the command opens is
/// the one that keeps the focus.
const RUN_DELAY: Duration = Duration::from_millis(20);

/// What the palette remembers between keystrokes.
#[derive(Default)]
struct Session {
    /// Indices into the command table for the rows on screen, top first.
    shown: Vec<usize>,
    /// The commands used this session.
    recents: Recents,
    /// The search, with the folded commands it keeps between keystrokes.
    ranker: Ranker,
}

/// The rows of `order` (indices into [`COMMANDS`]) with each command's availability in `state`.
fn table_rows(order: &[usize], state: &CommandState) -> Vec<rows::PaletteRow> {
    rows_for(order, COMMANDS, |command| command.availability(state))
}

fn to_slint_row(row: &rows::PaletteRow) -> PaletteRow {
    PaletteRow {
        title: row.title.into(),
        category: row.category.into(),
        shortcut: row.shortcut.into(),
        reason: row.reason.as_str().into(),
    }
}

/// Re-ranks the table for the palette's current query and pushes the rows.
fn refresh_rows(ui: &MainWindow, model: &VecModel<PaletteRow>, session: &RefCell<Session>) {
    let palette = ui.global::<CommandPaletteModel>();
    let query = palette.get_query();
    let state = capture(ui);
    let mut order = {
        let mut session = session.borrow_mut();
        let Session {
            recents, ranker, ..
        } = &mut *session;
        ranker.rank(&query, &entries(COMMANDS), recents.ids())
    };
    // Only the commands that belong to the page on screen are listed.
    order.retain(|&index| {
        COMMANDS
            .get(index)
            .is_some_and(|command| context::offered(command, &state))
    });
    let shown: Vec<PaletteRow> = table_rows(&order, &state)
        .iter()
        .map(to_slint_row)
        .collect();
    session.borrow_mut().shown = order;
    model.set_vec(shown);
    palette.set_selected(0);
    palette.set_generation(palette.get_generation().wrapping_add(1));
}

/// Runs `command` if it is still available, else says why not.
fn run_command(ui_weak: &slint::Weak<MainWindow>, command: &Command<Run>) {
    if let Some(ui) = ui_weak.upgrade() {
        run_by_id(&ui, command.id);
    }
}

/// Connects the palette: fills its rows when it opens or the query changes, and runs the
/// chosen command. Called once while the main window is built.
pub(in crate::gui) fn setup_command_palette(ui: &MainWindow) {
    let model = Rc::new(VecModel::<PaletteRow>::default());
    let session = Rc::new(RefCell::new(Session::default()));
    let palette = ui.global::<CommandPaletteModel>();
    palette.set_rows(ModelRc::from(Rc::clone(&model)));

    let refresh: Rc<dyn Fn()> = {
        let ui_weak = ui.as_weak();
        let model = Rc::clone(&model);
        let session = Rc::clone(&session);
        Rc::new(move || {
            if let Some(ui) = ui_weak.upgrade() {
                refresh_rows(&ui, &model, &session);
            }
        })
    };
    let on_open = Rc::clone(&refresh);
    let ui_weak = ui.as_weak();
    palette.on_opened(move || {
        on_open();
        // A tutorial step may wait for the palette to open.
        if let Some(ui) = ui_weak.upgrade() {
            raise(&ui, viewing_events::PALETTE_OPENED);
        }
    });
    palette.on_query_changed(move || refresh());

    let ui_weak = ui.as_weak();
    palette.on_activate(move |row| {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let chosen = usize::try_from(row)
            .ok()
            .and_then(|row| session.borrow().shown.get(row).copied())
            .and_then(|index| COMMANDS.get(index));
        let Some(command) = chosen else {
            return;
        };
        // A command that cannot run keeps the palette open, so the reason shown under it and
        // in the toast can be read and another command picked.
        if let Err(reason) = command.availability(&capture(&ui)) {
            show_toast(
                &ui,
                &blocked_message(command.title, &reason),
                MessageKind::Info,
            );
            return;
        }
        session.borrow_mut().recents.record(command.id);
        ui.global::<CommandPaletteModel>().invoke_close_palette();
        let ui_weak = ui.as_weak();
        slint::Timer::single_shot(RUN_DELAY, move || run_command(&ui_weak, command));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_editor::commands::state::{Fact, GuideGroup};

    fn position(id: &str) -> usize {
        COMMANDS
            .iter()
            .position(|command| command.id == id)
            .unwrap_or_else(|| panic!("no command {id}"))
    }

    #[test]
    fn the_palette_follows_its_query() {
        use pleochroma_cut_ui_units::{on_ui_thread, pump};
        use slint::Model as _;

        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            setup_command_palette(&ui);
            let palette = ui.global::<CommandPaletteModel>();
            pump(0);

            palette.set_query("Angle Sweep".into());
            palette.invoke_query_changed();
            let first = palette.get_rows().row_data(0).map(|row| row.title);
            assert_eq!(first.as_deref(), Some("Angle Sweep..."));

            // The model's own `changed query` hears a change only from the value it saw last.
            pump(0);
            palette.set_query("".into());
            pump(0);
            let listed = palette.get_rows().row_count();
            palette.invoke_opened();
            assert_eq!(palette.get_rows().row_count(), listed);
            assert!(listed > 1, "the empty search lists {listed} rows");
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn the_search_sees_every_command_with_its_category_label() {
        let all = entries(COMMANDS);
        assert_eq!(all.len(), COMMANDS.len());
        let save = &all[position("file.save")];
        assert_eq!((save.title, save.category), ("Save", "File"));
    }

    #[test]
    fn a_row_of_the_table_carries_its_category_and_shortcut() {
        let shown = table_rows(&[position("file.save")], &CommandState::ready());
        assert_eq!(
            shown,
            vec![rows::PaletteRow {
                title: "Save",
                category: "File",
                shortcut: "Ctrl+S",
                reason: String::new(),
            }]
        );
    }

    #[test]
    fn a_guide_locked_command_shows_the_lock_as_its_reason() {
        let locked = CommandState::ready().with(Fact::Allows(GuideGroup::FileOps), false);
        let shown = table_rows(&[position("file.save"), position("tiers.add")], &locked);
        assert_eq!(shown[0].reason, "Locked by the guide");
        // Add Tier belongs to another group, which the guide left open.
        assert_eq!(shown[1].reason, "");
    }

    #[test]
    fn a_command_missing_a_design_shows_that_as_its_reason() {
        let none = CommandState::ready().with(Fact::Design, false);
        let shown = table_rows(&[position("solve.run")], &none);
        assert_eq!(shown[0].reason, "Open or create a design first");
    }

    #[test]
    fn a_library_design_on_the_picture_greys_a_designing_row() {
        let library = CommandState::ready().with(Fact::EditorDesignShown, false);
        let shown = table_rows(&[position("tiers.add"), position("view.solid")], &library);
        assert_eq!(shown[0].reason, "Go back to your own design first");
        assert_eq!(shown[1].reason, "");
    }

    #[test]
    fn searching_the_real_table_finds_a_command_by_a_typo_free_fragment() {
        let all = entries(COMMANDS);
        let order = Ranker::default().rank("deep", &all, &[]);
        assert_eq!(COMMANDS[order[0]].id, "solve.deep");
        let order = Ranker::default().rank("prefs", &all, &[]);
        assert!(order.iter().any(|&i| COMMANDS[i].id == "edit.preferences"));
        let order = Ranker::default().rank("export png", &all, &[]);
        assert_eq!(COMMANDS[order[0]].id, "file.export_diagram");
    }

    /// What a lesson, a route or a habit types finds its command first.
    #[test]
    fn the_palette_ranks_the_renamed_command_first() {
        let all = entries(COMMANDS);
        for (query, id) in [
            ("text", "edit.edit_as_text"),
            ("edit as text", "edit.edit_as_text"),
            ("edit instructions", "edit.edit_as_text"),
            ("schedule", "file.copy_instructions"),
            ("glossary", "help.glossary"),
            ("render jobs", "jobs.open"),
            ("cutting", "tools.cutting_mode"),
        ] {
            let order = Ranker::default().rank(query, &all, &[]);
            assert_eq!(COMMANDS[order[0]].id, id, "{query}");
        }
        let order = Ranker::default().rank("delete", &all, &[]);
        let listed = |id: &str| order.iter().position(|&at| COMMANDS[at].id == id);
        let tier = listed("tiers.delete").expect("Delete Selected Tier matches");
        let design = listed("library.delete_selected").expect("the library's Delete matches");
        assert!(tier < design);
    }

    #[test]
    fn the_empty_search_lists_what_was_used_last_first() {
        let mut session = Session::default();
        session.recents.record("solve.run");
        session.recents.record("file.save");
        let all = entries(COMMANDS);
        let order = Ranker::default().rank("", &all, session.recents.ids());
        assert_eq!(COMMANDS[order[0]].id, "file.save");
        assert_eq!(COMMANDS[order[1]].id, "solve.run");
        assert_eq!(order.len(), COMMANDS.len());
    }
}
