//! The tier filter's command: where it can run, and the keys it shares the letter F with.

use super::*;

/// The filter box shows in the Advanced interface only, so the command says so elsewhere; the
/// panel and the editor are asked first.
#[test]
fn the_filter_command_needs_the_advanced_interface() {
    let filter = entry("tiers.filter");
    let ready = CommandState::ready;
    assert_eq!(filter.availability(&ready()), Ok(()));
    let simple = ready()
        .with(Fact::SimpleInterface, true)
        .with(Fact::AdvancedShown, false);
    assert_eq!(
        filter.availability(&simple),
        Err("Switch to the Advanced interface first".into())
    );
    let locked = simple
        .with(Fact::Allows(GuideGroup::ViewTabs), false)
        .with(Fact::EditView, false);
    assert_eq!(filter.availability(&locked), Err(LOCKED_BY_GUIDE.into()));
    let no_editor = ready()
        .with(Fact::Editor, false)
        .with(Fact::AdvancedShown, false);
    assert_eq!(
        filter.availability(&no_editor),
        Err("The editor is not ready yet".into())
    );
}

/// The keys the comments of the tier filter and of the library search name.
#[test]
fn the_filter_key_and_the_library_key_are_two_commands() {
    assert_eq!(entry("tiers.filter").shortcut, Some("Ctrl+Shift+F"));
    let holders = COMMANDS
        .iter()
        .filter(|command| command.shortcut == Some("Ctrl+Shift+F"))
        .count();
    assert_eq!(holders, 1);
    for (keys, speaks_of) in [("Ctrl+Shift+F", "tier"), ("Ctrl+F", "library")] {
        let actions: Vec<&str> = crate::gui::editor::shortcuts::SHORTCUTS
            .iter()
            .filter(|shortcut| shortcut.keys == keys)
            .map(|shortcut| shortcut.action)
            .collect();
        assert_eq!(actions.len(), 1, "{keys}");
        assert!(actions[0].contains(speaks_of), "{keys}: {}", actions[0]);
    }
}
