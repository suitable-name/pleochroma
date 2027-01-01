//! The commands of the menus that act on the library's selected design, open a window or copy the
//! cutting instructions, and the command "Tilt Chart".

use pleochroma_cut_ui_units::{Calls, on_ui_thread};
use pleochroma_editor::{
    commands::{
        rows::entries,
        search::Ranker,
        state::{CommandState, Fact},
    },
    long_jobs::LongJob,
};
use slint::{ComponentHandle as _, Model, ModelRc, SharedString, VecModel};

use super::entry;
use crate::gui::commands::{
    registry::Availability as _, run::copy_applied_rows, table::COMMANDS,
};
use crate::gui::messages;
use crate::{
    AngleItem, CuttingTableModel, EditorModel, HelpModel, LibraryModel, MainWindow, MessageModel,
    RemoteWorkerModel, RenderJobsModel, TiltModel,
};

/// The commands for the library's selected design.
const LIBRARY_COMMANDS: [&str; 5] = [
    "library.generate_previews",
    "library.compute_tilt_curves",
    "library.toggle_ignored",
    "library.toggle_planner",
    "library.delete_selected",
];

/// The commands that open a window or a dialog from anywhere.
const WINDOW_COMMANDS: [&str; 3] = ["jobs.open", "tools.remote_rendering", "help.glossary"];

#[test]
fn the_commands_of_the_selected_design_ask_for_what_they_need() {
    let ready = CommandState::ready;
    let nothing = ready().with(Fact::LibrarySelected, false);
    let remote = ready().with(Fact::LibraryIsRemote, true);
    for id in LIBRARY_COMMANDS {
        assert_eq!(
            entry(id).availability(&nothing),
            Err("Select a design in the library first".into()),
            "{id}"
        );
        let expected = if id == "library.delete_selected" {
            Err("Switch to the local library first".into())
        } else {
            Ok(())
        };
        assert_eq!(entry(id).availability(&remote), expected, "{id}");
        for job in [LongJob::PreviewBatch, LongJob::TiltBatch] {
            let batch = ["library.generate_previews", "library.compute_tilt_curves"];
            let expected = if batch.contains(&id) {
                Err(job.wait_reason().into())
            } else {
                Ok(())
            };
            let running = ready().with_running(vec![job]);
            assert_eq!(entry(id).availability(&running), expected, "{id} beside {job:?}");
        }
    }

    let copy = entry("file.copy_instructions");
    for (fact, reason) in [
        (Fact::InstructionsReady, "Solve the design first"),
        (Fact::Design, "Open or create a design first"),
        (Fact::Editor, "The editor is not ready yet"),
    ] {
        assert_eq!(
            copy.availability(&ready().with(fact, false)),
            Err(reason.into()),
            "{fact:?}"
        );
    }

    let bare = ready()
        .with(Fact::Design, false)
        .with(Fact::Editor, false)
        .with(Fact::LibrarySelected, false);
    for id in WINDOW_COMMANDS {
        assert_eq!(entry(id).availability(&bare), Ok(()), "{id}");
    }
    for id in LIBRARY_COMMANDS
        .into_iter()
        .chain(WINDOW_COMMANDS)
        .chain(["file.copy_instructions"])
    {
        assert_eq!(entry(id).availability(&ready()), Ok(()), "{id}");
    }
}

#[test]
fn the_library_commands_act_on_the_selected_row_only() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let library = ui.global::<LibraryModel>();
        let calls = Calls::<(&'static str, i32)>::default();
        let sink = calls.sink();
        library.on_generate_previews_for_entry(move |id| sink(("previews", id)));
        let sink = calls.sink();
        library.on_compute_tilt_curves_for_entry(move |id| sink(("tilt", id)));
        let sink = calls.sink();
        library.on_toggle_ignored(move |id| sink(("ignore", id)));
        let sink = calls.sink();
        library.on_toggle_planner_excluded(move |id| sink(("planner", id)));
        let sink = calls.sink();
        library.on_delete_diagram(move || sink(("delete", 0)));
        let coordinator = ui.global::<RemoteWorkerModel>();
        let terms = Calls::<SharedString>::default();
        ui.global::<HelpModel>().on_open_glossary(terms.sink());

        for selected in [-1, 7] {
            library.set_selected_entry_id(selected);
            for id in LIBRARY_COMMANDS.into_iter().chain(WINDOW_COMMANDS) {
                (entry(id).run)(&ui);
            }
            let mut expected = Vec::new();
            if selected >= 0 {
                expected.extend(["previews", "tilt", "ignore", "planner"].map(|name| (name, 7)));
            }
            expected.push(("delete", 0));
            assert_eq!(calls.take(), expected, "selected {selected}");
            assert!(coordinator.get_dialog_open());
            coordinator.invoke_close_dialog();
            assert!(ui.global::<RenderJobsModel>().get_panel_open());
            ui.global::<RenderJobsModel>().set_panel_open(false);
            assert_eq!(terms.take(), [SharedString::default()]);
        }
    });
}

#[test]
fn copying_after_an_edit_that_cleared_the_rows_says_so() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        messages::install(&ui);
        let copied = Calls::<ModelRc<AngleItem>>::default();
        ui.global::<CuttingTableModel>().on_copy_rows(copied.sink());
        let editor = ui.global::<EditorModel>();
        let message = ui.global::<MessageModel>();

        editor.set_cutting_rows(ModelRc::new(VecModel::from(Vec::<AngleItem>::new())));
        copy_applied_rows(&ui);
        assert_eq!(copied.take(), [] as [ModelRc<AngleItem>; 0]);
        assert_eq!(
            message.get_text(),
            "The design changed. Solve it, then copy the cutting instructions."
        );
        assert_eq!(message.get_kind(), "info");

        message.set_text("".into());
        editor.set_cutting_rows(ModelRc::new(VecModel::from(vec![
            AngleItem::default(),
            AngleItem::default(),
        ])));
        copy_applied_rows(&ui);
        let rows: Vec<usize> = copied.take().iter().map(Model::row_count).collect();
        assert_eq!(rows, [2]);
        assert_eq!(message.get_text(), "");
    });
}

#[test]
fn the_tilt_chart_command_never_closes_the_chart() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let tilt = ui.global::<TiltModel>();
        let asked = Calls::<()>::default();
        let sink = asked.sink();
        tilt.on_request_tilt_profile_axes(move || sink(()));
        let recomputed = Calls::<()>::default();
        let sink = recomputed.sink();
        tilt.on_recompute_curves(move || sink(()));
        let command = entry("tools.tilt_chart");

        (command.run)(&ui);
        assert!(tilt.get_dialog_open());
        assert_eq!(asked.take().len(), 1);
        (command.run)(&ui);
        assert!(tilt.get_dialog_open());
        assert_eq!(asked.take(), [] as [(); 0]);

        let toggled = [(); 3].map(|()| {
            tilt.invoke_toggle_dialog();
            tilt.get_dialog_open()
        });
        assert_eq!(toggled, [false, true, false]);
        assert_eq!(asked.take().len(), 1);

        for _ in 0..2 {
            tilt.invoke_open_dialog();
            assert!(tilt.get_dialog_open());
        }
        assert_eq!(asked.take().len(), 1);
        assert_eq!(recomputed.take(), [] as [(); 0]);
    });
}

#[test]
fn the_command_is_called_like_the_buttons() {
    assert_eq!(entry("tools.tilt_chart").title, "Tilt Chart");
    let order = Ranker::default().rank("show tilt performance chart", &entries(COMMANDS), &[]);
    assert_eq!(COMMANDS[order[0]].id, "tools.tilt_chart");
}
