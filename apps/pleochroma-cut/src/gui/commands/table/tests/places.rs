//! Where a command's target is: the views only the Advanced interface has, the side panel during
//! a lesson, and what the Tutorials and a solve wait for.

use super::*;

/// The commands whose target exists only in the Advanced interface.
const ONLY_IN_ADVANCED: &[&str] = &[
    "file.save_variant",
    "history.keep_trial",
    "view.inspector_variants",
    "tiers.filter",
];

#[test]
fn a_command_that_exists_only_in_advanced_says_so() {
    let listed: Vec<&str> = COMMANDS
        .iter()
        .filter(|command| command.requires.contains(&Check::AdvancedShown))
        .map(|command| command.id)
        .collect();
    assert_eq!(listed, ONLY_IN_ADVANCED);
    let simple = CommandState::ready().with(Fact::AdvancedShown, false);
    for id in ONLY_IN_ADVANCED {
        assert_eq!(
            entry(id).availability(&simple),
            Err("Switch to the Advanced interface first".into()),
            "{id}"
        );
    }
    the_trial_and_variant_commands_name_the_interface_in_their_order(&simple);
}

/// The guide's lock and the editor come before the interface, and the interface before the
/// design. `simple` is a ready window in the Simple interface.
fn the_trial_and_variant_commands_name_the_interface_in_their_order(simple: &CommandState) {
    assert_eq!(NEEDS_ADVANCED, "Switch to the Advanced interface first");
    let needs_design = ["file.save_variant", "history.keep_trial"];
    for id in [needs_design[0], needs_design[1], "view.inspector_variants"] {
        let without_design = CommandState::ready().with(Fact::Design, false);
        let unopened = if needs_design.contains(&id) {
            Err("Open or create a design first".into())
        } else {
            Ok(())
        };
        let rows = [
            (CommandState::ready(), Ok(())),
            (simple.clone(), Err(NEEDS_ADVANCED.into())),
            (
                simple
                    .clone()
                    .with(Fact::Allows(GuideGroup::History), false),
                Err(LOCKED_BY_GUIDE.into()),
            ),
            (
                simple.clone().with(Fact::Editor, false),
                Err("The editor is not ready yet".into()),
            ),
            (
                simple.clone().with(Fact::Design, false),
                Err(NEEDS_ADVANCED.into()),
            ),
            (without_design, unopened),
        ];
        for (row, (state, expected)) in rows.into_iter().enumerate() {
            assert_eq!(entry(id).availability(&state), expected, "{id}, row {row}");
        }
    }
    assert_eq!(entry("view.inspector_history").availability(simple), Ok(()));
}

/// A lesson locks the way to another tab, not the side panel of the tab on screen.
#[test]
fn the_panel_commands_follow_the_place() {
    for tabs in [true, false] {
        for on_design in [true, false] {
            let state = CommandState::ready()
                .with(Fact::Allows(GuideGroup::ViewTabs), tabs)
                .with(Fact::EditView, on_design);
            for id in [
                "tools.stone_properties",
                "tools.lighting_environment",
                "tools.render_output",
                "tools.render_settings",
            ] {
                let expected = if tabs || on_design {
                    Ok(())
                } else {
                    Err(LOCKED_BY_GUIDE.into())
                };
                assert_eq!(entry(id).availability(&state), expected, "{id}");
            }
            assert_eq!(entry("view.fold_panel").availability(&state), Ok(()));
            assert_eq!(entry("view.tab_cutting").availability(&state).is_ok(), tabs);
        }
    }
    let without_editor = CommandState::ready().with(Fact::Editor, false);
    for id in [
        "tools.stone_properties",
        "tools.lighting_environment",
        "tools.render_output",
        "tools.render_settings",
    ] {
        assert_eq!(
            entry(id).availability(&without_editor),
            Err("The editor is not ready yet".into()),
            "{id}"
        );
    }
}

/// The tutorials wait for the editor like their menu item, and a command that may not start
/// names the job that holds it.
#[test]
fn the_tutorials_need_the_editor_and_a_wait_names_its_job() {
    let tutorials = entry("help.tutorials");
    assert_eq!(
        tutorials.availability(&CommandState::ready().with(Fact::Editor, false)),
        Err("The editor is not ready yet".into())
    );
    assert_eq!(tutorials.availability(&CommandState::ready()), Ok(()));
    let run = entry("solve.run");
    let paths = CommandState::ready().with_running(vec![LongJob::DesignPaths]);
    assert_eq!(
        run.availability(&paths),
        Err(LongJob::DesignPaths.wait_reason().into())
    );
    assert_eq!(
        run.availability(&CommandState::ready().with_running(vec![])),
        Ok(())
    );
}
