use super::*;
use pleochroma_editor::{
    commands::{rules::Check, state::Fact},
    guide::{GuideCatalog, WebLibrary},
    long_jobs::LongJob,
};
use std::collections::HashSet;

/// The ranked order for `query` in a ready state.
fn rank(query: &str, recents: &Recents, state: &CommandState) -> Vec<usize> {
    web_rows(query, recents, state).0
}

#[test]
fn every_web_command_id_is_unique() {
    let mut seen = HashSet::new();
    for command in WEB_COMMANDS {
        assert!(
            seen.insert(command.id),
            "two commands share the id {:?}",
            command.id
        );
    }
    assert!(
        WEB_COMMANDS.len() > 30,
        "the table has only {} commands",
        WEB_COMMANDS.len()
    );
}

#[test]
fn every_guide_perform_command_is_a_palette_command() {
    for command in crate::guide_perform::Command::ALL {
        let id = command.id();
        assert!(
            WEB_COMMANDS.iter().any(|row| row.id == id),
            "the guide performs {id:?}, which is not in WEB_COMMANDS"
        );
    }
}

#[test]
fn diag_finds_the_diagram_tab_first() {
    let order = rank("diag", &Recents::default(), &CommandState::ready());
    let first = order
        .first()
        .and_then(|&index| WEB_COMMANDS.get(index))
        .expect("diag matches a command");
    assert_eq!(first.id, "view.tab_diagram");
}

/// Pins the list the palette's rules read: each running flag is its job, in start order.
#[test]
fn each_running_flag_is_its_job() {
    use LongJob::{DeepSolve, Optimize, Solve};
    let rows: [(bool, bool, bool, &[LongJob]); 8] = [
        (false, false, false, &[]),
        (true, false, false, &[Solve]),
        (false, true, false, &[DeepSolve]),
        (false, false, true, &[Optimize]),
        (true, true, false, &[Solve, DeepSolve]),
        (true, false, true, &[Solve, Optimize]),
        (false, true, true, &[DeepSolve, Optimize]),
        (true, true, true, &[Solve, DeepSolve, Optimize]),
    ];
    for (solve, deep, optimize, expected) in rows {
        assert_eq!(
            running_jobs(solve, deep, optimize),
            expected,
            "{solve} {deep} {optimize}"
        );
    }
}

/// Pins that the browser's Solve asks the busy rule and names the running job.
#[test]
fn the_browser_names_the_running_job() {
    let solve = WEB_COMMANDS
        .iter()
        .find(|command| command.id == "solve.run")
        .expect("the command is in the table");
    let deep = CommandState::ready().with_running(vec![LongJob::DeepSolve]);
    assert_eq!(
        solve.requirements_hold(&deep),
        Err("Wait for Deep Solve to finish".into())
    );
    let idle = CommandState::ready().with_running(vec![]);
    assert_eq!(solve.requirements_hold(&idle), Ok(()));
}

#[test]
fn the_palette_quotes_the_solid_tab_reason() {
    let state = CommandState::ready()
        .with(Fact::DiagramView, true)
        .with(Fact::SolidTab, false);
    let (order, rows) = web_rows("slice", &Recents::default(), &state);
    let at = order
        .iter()
        .position(|&index| {
            WEB_COMMANDS
                .get(index)
                .is_some_and(|command| command.id == "view.slice")
        })
        .expect("view.slice is listed");
    let expected = Check::SolidTab
        .verdict(&state)
        .expect_err("the Solid tab is off");
    assert_eq!(expected, "Open the Solid tab first");
    assert_eq!(rows[at].reason, expected);
}

/// The desktop's own checks are not listed by any browser command, so its answers are unchanged.
#[test]
fn no_web_command_lists_a_check_of_the_desktop_only() {
    let desktop = [
        Check::AdvancedShown,
        Check::LibraryOpen,
        Check::NoQuestion,
        Check::NoDialog,
        Check::CuttingReady,
        Check::PanelReachable,
    ];
    let listed: Vec<&str> = WEB_COMMANDS
        .iter()
        .filter(|command| command.requires.iter().any(|check| desktop.contains(check)))
        .map(|command| command.id)
        .collect();
    assert_eq!(listed, [] as [&str; 0]);
}

/// The web palette lesson's dim-row line quotes the reason the palette itself shows.
#[test]
fn the_palette_lesson_quotes_the_solid_tab_reason() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("app-command-palette", WebLibrary::Unavailable)
        .expect("the palette lesson is offered on the web");
    let diagram_state = CommandState::ready()
        .with(Fact::DiagramView, true)
        .with(Fact::SolidTab, false);
    let expected = Check::SolidTab
        .verdict(&diagram_state)
        .expect_err("the Solid tab is off");
    assert_eq!(expected, "Open the Solid tab first");
    let step = guide
        .steps
        .iter()
        .find(|step| step.title == "Dim rows explain themselves")
        .expect("the palette lesson has the dim rows step");
    let action = step
        .actions
        .first()
        .expect("the dim rows step names the slice command");
    assert!(
        action.contains(expected.as_ref()),
        "the palette lesson does not quote {expected:?}: {action:?}"
    );
}

#[test]
fn a_command_missing_a_design_shows_that_as_its_reason() {
    let state = CommandState::ready().with(Fact::Design, false);
    let (order, rows) = web_rows("save", &Recents::default(), &state);
    let at = order
        .iter()
        .position(|&index| {
            WEB_COMMANDS
                .get(index)
                .is_some_and(|command| command.id == "file.save")
        })
        .expect("file.save is listed");
    assert_eq!(rows[at].reason, "Open or create a design first");
}

/// The Baseline rows of the palette carry the desktop's titles; without a Baseline the compare
/// row is blocked with the menu's own sentence.
#[test]
fn the_baseline_rows_read_as_on_the_desktop() {
    let set = WEB_COMMANDS
        .iter()
        .find(|command| command.id == "solve.snapshot")
        .expect("the Set as Baseline row is in the table");
    assert_eq!(set.title, "Set as Baseline");
    let compare = WEB_COMMANDS
        .iter()
        .find(|command| command.id == "solve.compare")
        .expect("the Compare to Baseline row is in the table");
    assert_eq!(compare.title, "Compare to Baseline");
    let state = CommandState::ready().with(Fact::BaselineSet, false);
    let expected = Check::BaselineSet
        .verdict(&state)
        .expect_err("the Baseline is missing");
    assert_eq!(expected, "Press Set as Baseline first.");
    let (order, rows) = web_rows("compare to baseline", &Recents::default(), &state);
    let at = order
        .iter()
        .position(|&index| {
            WEB_COMMANDS
                .get(index)
                .is_some_and(|command| command.id == "solve.compare")
        })
        .expect("the compare row is listed");
    assert_eq!(rows[at].reason, expected);
}

/// The Edit as Text lesson tells the learner to press Ctrl+K and type text: the palette lists
/// Edit as Text... in the Advanced interface with a design open.
#[test]
fn text_finds_edit_as_text() {
    let state = CommandState::ready();
    let (order, rows) = web_rows("text", &Recents::default(), &state);
    let at = order
        .iter()
        .position(|&index| {
            WEB_COMMANDS
                .get(index)
                .is_some_and(|command| command.id == "edit.edit_as_text")
        })
        .expect("typing text finds Edit as Text...");
    assert_eq!(rows[at].title, "Edit as Text...");
    assert_eq!(
        rows[at].reason, "",
        "Edit as Text... runs with a design open in the Advanced interface"
    );
}

/// The Angle Sweep lesson tells the learner to press Ctrl+K and type sweep: with a design open
/// the first row of the palette is Angle Sweep... and it runs.
#[test]
fn sweep_finds_the_angle_sweep() {
    let state = CommandState::ready();
    let (order, rows) = web_rows("sweep", &Recents::default(), &state);
    let first = order
        .first()
        .and_then(|&index| WEB_COMMANDS.get(index))
        .expect("typing sweep matches a command");
    assert_eq!(first.id, "tools.angle_sweep");
    assert_eq!(rows[0].title, "Angle Sweep...");
    assert_eq!(
        rows[0].reason, "",
        "Angle Sweep... runs with a design open in the Advanced interface"
    );
}
