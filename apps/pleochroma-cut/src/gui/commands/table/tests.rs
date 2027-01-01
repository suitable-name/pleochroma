use super::*;
use crate::EditorModel;
use crate::gui::commands::registry::Availability as _;
use pleochroma_cut_test_support::app_source::source;
use pleochroma_editor::{
    commands::{
        rules::{LOCKED_BY_GUIDE, NEEDS_ADVANCED},
        state::{CommandState, Fact, GuideGroup},
    },
    guide::InspectorTab,
    long_jobs::LongJob,
};
use std::collections::HashSet;

mod dialogs;
mod filter;
mod library;
mod manual;
mod menu;
mod places;

#[test]
fn the_tilt_chart_and_the_baseline_have_one_name() {
    let literals = |path: &str| -> Vec<String> {
        source(path)
            .literals()
            .into_iter()
            .map(|literal| literal.text)
            .collect()
    };
    let edit = literals("ui/components/editor_command_bar/edit_groups.slint");
    let analysis = literals("ui/components/editor_command_bar/analysis_groups.slint");
    let picture = literals("ui/components/gem_viewport/toolbar_actions.slint");
    for (id, title, keyword, drawn) in [
        ("solve.abandon", "Cancel Solve", "abandon", vec![&edit]),
        (
            "solve.snapshot",
            "Set as Baseline",
            "snapshot",
            vec![&analysis],
        ),
        (
            "tools.tilt_chart",
            "Tilt Chart",
            "tilt curve",
            vec![&analysis, &picture],
        ),
    ] {
        let command = entry(id);
        assert_eq!(command.title, title);
        assert!(command.keywords.contains(keyword), "{id}: {}", command.keywords);
        for file in drawn {
            assert!(file.iter().any(|text| text == title), "{id}: {title}");
        }
    }
}

#[test]
fn explore_paths_asks_only_for_what_a_paths_run_needs() {
    let command = |id: &str| {
        COMMANDS
            .iter()
            .find(|command| command.id == id)
            .expect("the command is in the table")
    };
    let paths = command("solve.explore_paths");
    let ready = CommandState::ready;
    let locked = || ready().with(Fact::Allows(GuideGroup::Advanced), false);
    let going = |job| ready().with_running(vec![job]);
    let rows = [
        (ready(), Ok(())),
        (ready().with(Fact::OptimizeAvailable, false), Ok(())),
        (
            ready().with(Fact::Design, false),
            Err("Open or create a design first".into()),
        ),
        (locked(), Err(LOCKED_BY_GUIDE.into())),
        (
            locked().with(Fact::Design, false),
            Err(LOCKED_BY_GUIDE.into()),
        ),
        (
            ready().with(Fact::EditorDesignShown, false),
            Err("Go back to your own design first".into()),
        ),
        (going(LongJob::Solve), Err("Wait for Solve to finish".into())),
        (
            going(LongJob::Optimize),
            Err("Wait for Optimize to finish".into()),
        ),
        (
            going(LongJob::DesignPaths),
            Err("Wait for Design Paths to finish".into()),
        ),
        (going(LongJob::TuneSweep), Ok(())),
        (going(LongJob::PreviewBatch), Ok(())),
    ];
    for (row, (state, expected)) in rows.into_iter().enumerate() {
        assert_eq!(paths.availability(&state), expected, "row {row}");
    }
    assert_eq!(
        command("solve.optimize").availability(&ready().with(Fact::OptimizeAvailable, false)),
        Err("Needs at least one free tier".into())
    );
}

#[test]
fn every_inspector_command_opens_an_existing_tab() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let editor = ui.global::<EditorModel>();
        let rows = [
            ("view.inspector_tier", InspectorTab::Tier),
            ("view.inspector_preform", InspectorTab::Preform),
            ("view.inspector_optimize", InspectorTab::Optimize),
            ("view.inspector_history", InspectorTab::History),
        ];
        for (id, tab) in rows {
            editor.set_inspector_collapsed(true);
            let command = COMMANDS
                .iter()
                .find(|command| command.id == id)
                .expect("the command is in the table");
            (command.run)(&ui);
            assert_eq!(editor.get_inspector_tab(), tab.index(), "{id}");
            assert!(!editor.get_inspector_collapsed(), "{id}");
        }
    });
}

#[test]
fn command_ids_are_unique_and_well_formed() {
    let mut seen = HashSet::new();
    for command in COMMANDS {
        assert!(seen.insert(command.id), "duplicate id {}", command.id);
        let (area, name) = command
            .id
            .split_once('.')
            .unwrap_or_else(|| panic!("id {} has no dot", command.id));
        assert!(!area.is_empty() && !name.is_empty(), "{}", command.id);
        assert!(
            command
                .id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '_'),
            "id {} should be lower case letters, digits, dots and underscores",
            command.id
        );
    }
}

#[test]
fn command_titles_are_unique_and_not_empty() {
    let mut seen = HashSet::new();
    for command in COMMANDS {
        assert!(!command.title.trim().is_empty(), "{}", command.id);
        assert!(
            seen.insert(command.title),
            "two commands are both called {:?}",
            command.title
        );
    }
}

#[test]
fn every_command_has_search_keywords_and_a_plain_title() {
    for command in COMMANDS {
        assert!(!command.keywords.trim().is_empty(), "{}", command.id);
        // The UI font has no glyphs for symbols beyond plain punctuation.
        assert!(
            command.title.is_ascii(),
            "{} has a non-ASCII character in its title",
            command.id
        );
    }
}

#[test]
fn a_ready_window_can_run_every_command_except_the_interface_it_is_already_in() {
    let ready = CommandState::ready();
    let unavailable: Vec<&str> = COMMANDS
        .iter()
        .filter(|command| command.availability(&ready).is_err())
        .map(|command| command.id)
        .collect();
    // `ready()` is the Advanced interface.
    assert_eq!(unavailable, vec!["edit.advanced_interface"]);
}

#[test]
fn the_other_interface_command_is_available_in_simple_mode() {
    let simple = CommandState::ready().with(Fact::SimpleInterface, true);
    let find = |id: &str| COMMANDS.iter().find(|c| c.id == id).unwrap();
    assert_eq!(
        find("edit.advanced_interface").availability(&simple),
        Ok(())
    );
    assert_eq!(
        find("edit.simple_interface").availability(&simple),
        Err("Already using the Simple interface".into())
    );
}

#[test]
fn the_schedule_is_reached_by_go_to_cutting_instructions_not_an_inspector_tab() {
    assert!(COMMANDS.iter().all(|c| c.id != "view.inspector_schedule"));
    let cutting = COMMANDS
        .iter()
        .find(|c| c.id == "view.tab_cutting")
        .unwrap();
    assert_eq!(cutting.title, "Go to Cutting Instructions");
    let simple = CommandState::ready().with(Fact::SimpleInterface, true);
    // The inspector tabs that remain exist in both interfaces.
    for id in [
        "view.inspector_tier",
        "view.inspector_preform",
        "view.inspector_history",
    ] {
        let tab = COMMANDS.iter().find(|c| c.id == id).unwrap();
        assert_eq!(tab.availability(&simple), Ok(()), "{id}");
    }
}

#[test]
fn a_command_whose_controls_the_guide_locks_is_disabled_with_that_reason() {
    let mut checked = 0;
    for command in COMMANDS {
        let Some(Check::Guide(group)) = command
            .requires
            .iter()
            .copied()
            .find(|check| matches!(check, Check::Guide(_)))
        else {
            continue;
        };
        // The lock is the first requirement, so it is the reason shown.
        assert_eq!(
            command.requires.first(),
            Some(&Check::Guide(group)),
            "{} must list the guide's lock first",
            command.id
        );
        let locked = CommandState::ready().with(Fact::Allows(group), false);
        assert_eq!(
            command.availability(&locked),
            Err(LOCKED_BY_GUIDE.into()),
            "{}",
            command.id
        );
        checked += 1;
    }
    assert!(checked > 30, "only {checked} guide-locked commands");
}

#[test]
fn the_guide_locks_match_the_buttons_they_mirror() {
    use pleochroma_editor::commands::state::GuideGroup as G;
    let group_of = |id: &str| {
        let command = COMMANDS.iter().find(|c| c.id == id).unwrap();
        command.requires.iter().find_map(|check| match check {
            Check::Guide(group) => Some(*group),
            _ => None,
        })
    };
    assert_eq!(group_of("file.new"), Some(G::NewDesign));
    assert_eq!(group_of("file.save"), Some(G::FileOps));
    assert_eq!(group_of("file.export_cutting_sheet"), Some(G::FileOps));
    assert_eq!(group_of("file.export_cutting_sheet_pdf"), Some(G::FileOps));
    assert_eq!(group_of("edit.undo"), Some(G::History));
    assert_eq!(group_of("edit.preferences"), Some(G::Advanced));
    assert_eq!(group_of("tiers.add"), Some(G::TierForm));
    assert_eq!(group_of("tiers.add_concave"), Some(G::ConcaveTier));
    assert_eq!(group_of("tiers.delete"), Some(G::TierTable));
    assert_eq!(group_of("solve.run"), Some(G::Solve));
    assert_eq!(group_of("solve.deep"), Some(G::Advanced));
    assert_eq!(group_of("solve.optimize"), Some(G::Advanced));
    assert_eq!(group_of("solve.retarget"), Some(G::Advanced));
    assert_eq!(group_of("view.tab_cutting"), Some(G::ViewTabs));
    assert_eq!(group_of("view.inspector_preform"), Some(G::PreformTab));
    // Show Design and the Design tab never lock, so the guide cannot strand anyone.
    assert_eq!(group_of("view.design"), None);
    assert_eq!(group_of("view.tab_3d"), None);
}

#[test]
fn the_places_have_one_design_command_and_no_live_render_command() {
    let ids: Vec<&str> = COMMANDS.iter().map(|c| c.id).collect();
    for gone in [
        "view.live_render",
        "view.edit",
        "view.live_solid",
        "view.live_traced",
        "view.live_ray_traced",
    ] {
        assert!(!ids.contains(&gone), "{gone} is still in the table");
    }
    let find = |id: &str| COMMANDS.iter().find(|c| c.id == id).unwrap();
    assert_eq!(find("view.tab_3d").title, "Go to Design");
    assert_eq!(find("view.design").title, "Show Design");
    assert_eq!(find("view.fold_panel").shortcut, Some("Ctrl+E"));
    assert_eq!(find("tiers.filter").shortcut, Some("Ctrl+Shift+F"));
}

#[test]
fn a_library_design_on_the_picture_leaves_the_picture_commands_available() {
    let library = CommandState::ready().with(Fact::EditorDesignShown, false);
    let find = |id: &str| COMMANDS.iter().find(|c| c.id == id).unwrap();
    for id in [
        "view.solid",
        "view.both",
        "view.design",
        "tools.render_output",
    ] {
        assert_eq!(find(id).availability(&library), Ok(()), "{id}");
    }
    assert_eq!(
        find("tiers.add").availability(&library),
        Err("Go back to your own design first".into())
    );
}

#[test]
fn commands_that_need_a_design_or_a_selection_say_so() {
    let find = |id: &str| COMMANDS.iter().find(|c| c.id == id).unwrap();
    let no_design = CommandState::ready().with(Fact::Design, false);
    assert_eq!(
        find("file.save").availability(&no_design),
        Err("Open or create a design first".into())
    );
    assert_eq!(
        find("solve.run").availability(&no_design),
        Err("Open or create a design first".into())
    );
    let no_selection = CommandState::ready().with(Fact::TierSelected, false);
    assert_eq!(
        find("tiers.delete").availability(&no_selection),
        Err("Select a tier first".into())
    );
    assert_eq!(find("tiers.add").availability(&no_selection), Ok(()));
}

#[test]
fn split_and_merge_need_a_flat_tier() {
    let find = |id: &str| COMMANDS.iter().find(|c| c.id == id).unwrap();
    let mut state = CommandState::ready();
    state.set(Fact::FlatTierSelected, false);
    for id in ["tiers.split", "tiers.merge"] {
        assert_eq!(
            find(id).availability(&state),
            Err("A concave tier cannot be split or merged".into()),
            "{id}"
        );
    }
    for id in ["tiers.duplicate", "tiers.delete"] {
        assert_eq!(find(id).availability(&state), Ok(()), "{id}");
    }
    state.set(Fact::TierSelected, false);
    for id in ["tiers.split", "tiers.merge"] {
        assert_eq!(
            find(id).availability(&state),
            Err("Select a tier first".into()),
            "{id}"
        );
    }
}

#[test]
fn save_and_export_need_a_design() {
    let find = |id: &str| COMMANDS.iter().find(|c| c.id == id).unwrap();
    let no_design = CommandState::ready().with(Fact::Design, false);
    for id in [
        "file.save",
        "file.save_as",
        "file.export_asc",
        "file.export_gcs",
        "file.export_cutting_sheet",
        "file.export_cutting_sheet_pdf",
        "file.export_diagram",
    ] {
        assert_eq!(
            find(id).availability(&no_design),
            Err("Open or create a design first".into()),
            "{id}"
        );
        assert_eq!(find(id).availability(&CommandState::ready()), Ok(()), "{id}");
    }
}

/// Pins the table's half of `Check::CanStart`: the runs on the design name the running job,
/// the rough plan leaves Solve alone and each library batch refuses the three batch commands.
#[test]
fn a_command_that_may_not_start_gives_its_wait_reason() {
    let find = |id: &str| COMMANDS.iter().find(|c| c.id == id).unwrap();
    let going = |job| CommandState::ready().with_running(vec![job]);
    for id in [
        "solve.run",
        "solve.deep",
        "solve.optimize",
        "solve.explore_paths",
        "solve.tilt_curves",
    ] {
        assert_eq!(
            find(id).availability(&going(LongJob::DesignPaths)),
            Err("Wait for Design Paths to finish".into()),
            "{id}"
        );
    }
    for id in ["solve.run", "solve.deep", "solve.optimize"] {
        assert_eq!(
            find(id).availability(&going(LongJob::Solve)),
            Err("Wait for Solve to finish".into()),
            "{id}"
        );
    }
    assert_eq!(
        find("solve.run").availability(&going(LongJob::RoughPlan)),
        Ok(())
    );
    assert_eq!(
        find("solve.explore_paths").availability(&going(LongJob::AngleSweep)),
        Err("Wait for the Angle Sweep to finish".into())
    );
    // Cancelling is exactly what a running solve allows.
    let cancel = find("solve.abandon");
    assert_eq!(cancel.availability(&going(LongJob::Solve)), Ok(()));
    let idle = CommandState::ready().with(Fact::SolveRunning, false);
    assert_eq!(cancel.availability(&idle), Err("No solve is running".into()));
    for (job, reason) in [
        (LongJob::PreviewBatch, "Wait for the preview batch to finish"),
        (LongJob::TiltBatch, "Wait for the tilt-curve batch to finish"),
        (LongJob::RiRangeBatch, "Wait for the RI range batch to finish"),
    ] {
        for id in [
            "tools.regenerate_previews",
            "tools.regenerate_tilt",
            "library.compute_ri_ranges",
            "tools.regenerate_both",
        ] {
            assert_eq!(
                find(id).availability(&going(job)),
                Err(reason.into()),
                "{id} beside {job:?}"
            );
        }
    }
}

/// Pins the entry `library.show_batch`: there is something to show, or it says there is not, and
/// it does not bring a dialog up underneath another one.
#[test]
fn the_hidden_batch_command_is_there_only_while_a_batch_is_hidden() {
    let command = COMMANDS
        .iter()
        .find(|c| c.id == "library.show_batch")
        .expect("the command is in the table");
    let none = CommandState::ready().with(Fact::BatchHidden, false);
    assert_eq!(
        command.availability(&none),
        Err("No hidden library batch".into())
    );
    assert_eq!(command.availability(&CommandState::ready()), Ok(()));
    let mut behind = CommandState::ready().with(Fact::DialogOpen, true);
    behind.explain(Fact::DialogOpen, "Render Jobs");
    assert_eq!(
        command.availability(&behind),
        Err("Close \"Render Jobs\" first".into())
    );
}

#[test]
fn undo_and_redo_follow_the_history() {
    let find = |id: &str| COMMANDS.iter().find(|c| c.id == id).unwrap();
    let fresh = CommandState::ready()
        .with(Fact::CanUndo, false)
        .with(Fact::CanRedo, false);
    assert_eq!(
        find("edit.undo").availability(&fresh),
        Err("Nothing to undo".into())
    );
    assert_eq!(
        find("edit.redo").availability(&fresh),
        Err("Nothing to redo".into())
    );
}

#[test]
fn the_viewport_tools_are_unavailable_in_the_diagram_view() {
    let diagram = CommandState::ready().with(Fact::DiagramView, true);
    let slice = COMMANDS.iter().find(|c| c.id == "view.slice").unwrap();
    assert_eq!(
        slice.availability(&diagram),
        Err("Leave the Diagram view first".into())
    );
}

#[test]
fn slice_and_pick_are_blocked_in_a_clean_picture() {
    let clean = CommandState::ready().with(Fact::CleanPicture, true);
    let shaded = CommandState::ready().with(Fact::CleanPicture, false);
    let both = CommandState::ready()
        .with(Fact::DiagramView, true)
        .with(Fact::CleanPicture, true);
    for id in ["view.slice", "view.pick_meet"] {
        let command = entry(id);
        assert_eq!(
            command.availability(&clean),
            Err("Select Solid in the view switch first".into()),
            "{id}"
        );
        assert_eq!(command.availability(&shaded), Ok(()), "{id}");
        assert_eq!(
            command.availability(&both),
            Err("Leave the Diagram view first".into()),
            "{id}"
        );
    }
}

#[test]
fn building_a_library_lesson_needs_a_selected_library_design() {
    let build = COMMANDS
        .iter()
        .find(|c| c.id == "help.build_library_design")
        .unwrap();
    assert_eq!(build.availability(&CommandState::ready()), Ok(()));
    let nothing_selected = CommandState::ready().with(Fact::LibrarySelected, false);
    assert_eq!(
        build.availability(&nothing_selected),
        Err("Select a design in the library first".into())
    );
    // Starting a lesson never needs an open design, so a window without one can still
    // build one.
    let no_design = CommandState::ready().with(Fact::Design, false);
    assert_eq!(build.availability(&no_design), Ok(()));
}

fn entry(id: &str) -> &'static Command<Run> {
    COMMANDS
        .iter()
        .find(|command| command.id == id)
        .unwrap_or_else(|| panic!("no command {id}"))
}

#[test]
fn the_snap_command_is_named_for_what_it_snaps() {
    let snap = entry("view.snap");
    assert_eq!(snap.title, "Toggle Snap for Angle and Depth");
    assert!(snap.keywords.contains("gear steps"), "{}", snap.keywords);
}

#[test]
fn cutting_mode_tutorials_and_build_this_design_say_what_they_wait_for() {
    let ready = CommandState::ready;
    let cutting = entry("tools.cutting_mode");
    let mut explained = ready().with(Fact::CuttingReady, false);
    explained.explain(Fact::CuttingReady, "This design has no tiers to cut yet.");
    assert_eq!(cutting.availability(&ready()), Ok(()));
    assert_eq!(
        cutting.availability(&explained),
        Err("This design has no tiers to cut yet.".into())
    );
    assert_eq!(
        cutting.availability(&ready().with(Fact::CuttingReady, false)),
        Err("There is nothing to cut yet".into())
    );
    assert_eq!(
        cutting.availability(
            &ready()
                .with(Fact::Design, false)
                .with(Fact::CuttingReady, false)
        ),
        Err("Open or create a design first".into())
    );
    let build = entry("help.build_library_design");
    assert_eq!(build.availability(&ready()), Ok(()));
    assert_eq!(
        build.availability(&ready().with(Fact::BuildBusy, true)),
        Err("A lesson is being prepared".into())
    );
    assert_eq!(
        entry("help.tutorials").availability(&ready().with(Fact::Editor, false)),
        Err("The editor is not ready yet".into())
    );
}

#[test]
fn the_render_job_and_ri_range_commands_are_in_the_table_with_their_checks() {
    use pleochroma_editor::commands::state::GuideGroup as G;
    let lookup = |id: &str| COMMANDS.iter().find(|c| c.id == id).unwrap();
    let cases: [(&str, &str, Check, Fact); 3] = [
        (
            "jobs.load_view",
            "Load Job View...",
            Check::HasJobs,
            Fact::HasJobs,
        ),
        (
            "jobs.back_to_my_view",
            "Back to My View",
            Check::JobViewShown,
            Fact::JobViewShown,
        ),
        (
            "jobs.update_from_view",
            "Update Job from This View",
            Check::JobViewCanUpdate,
            Fact::JobViewCanUpdate,
        ),
    ];
    for (id, title, check, fact) in cases {
        let command = lookup(id);
        assert_eq!(command.title, title);
        // The guide's lock is first, then the one fact the command needs.
        assert_eq!(
            command.requires,
            &[Check::Guide(G::ViewTabs), check],
            "{id}"
        );
        assert_eq!(command.availability(&CommandState::ready()), Ok(()), "{id}");
        let without = CommandState::ready().with(fact, false);
        assert!(command.availability(&without).is_err(), "{id}");
    }
    assert_eq!(lookup("material.ri_chart").title, "RI Chart...");
    assert_eq!(
        lookup("material.ri_chart").requires,
        &[Check::Guide(G::Advanced), Check::Design]
    );
    let no_design = CommandState::ready().with(Fact::Design, false);
    assert_eq!(
        lookup("material.ri_chart").availability(&no_design),
        Err("Open or create a design first".into())
    );
    assert_eq!(
        lookup("material.queue_check_set").requires,
        &[Check::Guide(G::Advanced), Check::CanQueueCheckSet]
    );
    let no_set = CommandState::ready().with(Fact::CanQueueCheckSet, false);
    assert!(
        lookup("material.queue_check_set")
            .availability(&no_set)
            .is_err()
    );
    assert_eq!(
        lookup("library.compute_ri_ranges").requires,
        &[
            Check::Guide(G::Advanced),
            Check::CanStart(LongJob::RiRangeBatch)
        ]
    );
    let batch = CommandState::ready().with_running(vec![LongJob::TiltBatch]);
    assert!(
        lookup("library.compute_ri_ranges")
            .availability(&batch)
            .is_err()
    );
}
