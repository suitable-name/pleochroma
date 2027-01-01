//! What the manual says about the commands of the table.

use super::*;
use crate::gui::commands::context::{offered, pages_of};
use crate::{MainWindow, ParametersModel, gui::commands::run};
use pleochroma_cut_test_support::markdown::Page;
use pleochroma_cut_ui_units::{Calls, on_ui_thread};

/// The categories in the order the palette and the manual list them.
const CATEGORIES: [Category; 7] = [
    Category::File,
    Category::Edit,
    Category::View,
    Category::Tiers,
    Category::Solve,
    Category::Tools,
    Category::Help,
];

/// The bold names of the manual's list point of `category`, without its lead-in.
fn listed_in(section: &str, category: Category) -> Vec<&str> {
    let start = format!("- **{}.** ", category.label());
    let (_, rest) = section
        .split_once(&start)
        .unwrap_or_else(|| panic!("no list point {start:?}"));
    let end = ["- **", "Every command that has a key"]
        .iter()
        .filter_map(|stop| rest.find(stop))
        .min()
        .unwrap_or(rest.len());
    rest[..end].split("**").skip(1).step_by(2).collect()
}

#[test]
fn the_manual_lists_every_command_in_its_category() {
    let section = Page::topic("19-command-palette-and-keyboard#what-the-palette-offers");
    let mut total = 0;
    for category in CATEGORIES {
        let titles: Vec<&str> = COMMANDS
            .iter()
            .filter(|command| command.category.label() == category.label())
            .map(|command| command.title)
            .collect();
        let listed = listed_in(&section, category);
        let missing: Vec<_> = titles.iter().filter(|title| !listed.contains(title)).collect();
        let extra: Vec<_> = listed.iter().filter(|title| !titles.contains(title)).collect();
        assert_eq!(
            listed,
            titles,
            "{}: missing {missing:?}, too many {extra:?}",
            category.label()
        );
        total += listed.len();
    }
    assert_eq!(total, COMMANDS.len());
}

/// One action is found under one category.
#[test]
fn an_alias_has_the_category_of_its_command() {
    let entry = |id: &str| {
        COMMANDS
            .iter()
            .find(|command| command.id == id)
            .expect("the command")
    };
    let alias = entry("tools.render_settings");
    let command = entry("tools.render_output");

    assert_eq!(alias.category.label(), Category::View.label());
    assert_eq!(command.category.label(), Category::View.label());
    assert_eq!(pages_of(alias), pages_of(command));
    assert_eq!(alias.title, "Render Settings...");
    assert_eq!(command.title, "Render & Output...");
}

#[test]
fn the_manual_does_not_promise_commands() {
    let limits = Page::topic("19-command-palette-and-keyboard#limits-of-the-palette");
    let offers = Page::topic("19-command-palette-and-keyboard#what-the-palette-offers");

    assert!(
        limits.contains(
            "The import commands are not in the palette; use **Import** in the top bar."
        ),
        "{limits}"
    );
    assert!(!limits.contains(" yet"), "{limits}");
    assert!(!offers.contains("alias"), "{offers}");
    for command in COMMANDS {
        assert!(!command.title.starts_with("Import"), "{}", command.title);
    }
}

/// The way the chapter gives first works in both interfaces.
#[test]
fn the_angle_sweep_command_works_in_the_simple_interface() {
    let command = COMMANDS
        .iter()
        .find(|command| command.id == "tools.angle_sweep")
        .expect("the command");
    let simple = CommandState::ready()
        .with(Fact::SimpleInterface, true)
        .with(Fact::AdvancedShown, false);
    let section = Page::topic("21-angle-sweeps#opening-the-dialog");

    assert_eq!(command.availability(&simple), Ok(()));
    assert!(offered(command, &simple));
    assert!(command.title.to_lowercase().contains("sweep"));
    assert!(
        section.contains(&format!(
            "type `sweep` and run **{}** (Chapter 19); this works in both interfaces.",
            command.title
        )),
        "{section}"
    );
    assert!(
        section.contains("The Simple interface leaves the menu item out"),
        "{section}"
    );
}

/// The menu bar, the command bar's File menu and the palette call the export by one name.
#[test]
fn the_gem_cut_studio_export_has_one_label_in_every_menu() {
    let title = COMMANDS
        .iter()
        .find(|command| command.id == "file.export_gcs")
        .expect("the command")
        .title;
    assert_eq!(title, "Export as Gem Cut Studio (.gcs)...");
    for path in [
        "ui/app.slint",
        "ui/components/editor_command_bar/file_menu.slint",
    ] {
        let found: Vec<String> = source(path)
            .literals()
            .into_iter()
            .map(|literal| literal.text)
            .filter(|text| text.starts_with("Export as Gem Cut Studio"))
            .collect();
        assert_eq!(found, [title], "{path}");
    }
}

/// The palette is the route the manual names for the Simple interface.
#[test]
fn the_palette_runs_the_advanced_menu_commands_in_simple() {
    // `ready` shows the Advanced controls; the Simple interface does not.
    let simple = CommandState::ready()
        .with(Fact::SimpleInterface, true)
        .with(Fact::AdvancedShown, false);
    for id in ["file.export_gcs", "edit.edit_as_text", "tools.tilt_chart"] {
        let command = COMMANDS
            .iter()
            .find(|command| command.id == id)
            .expect("the command");
        assert_eq!(command.availability(&simple), Ok(()), "{id}");
    }
}

/// The tier filter asks for the way to the Design place, the editor and the editor's design on
/// the picture, not for the Design place to be on screen.
#[test]
fn the_tier_filter_is_available_from_every_place() {
    let command = entry("tiers.filter");
    let ready = CommandState::ready;
    let away = || ready().with(Fact::EditView, false);
    let no_tabs = Fact::Allows(GuideGroup::ViewTabs);
    let cases = [
        (ready(), Ok(())),
        (away(), Ok(())),
        (ready().with(no_tabs, false), Ok(())),
        (away().with(no_tabs, false), Err(LOCKED_BY_GUIDE.into())),
        (
            ready().with(Fact::Editor, false),
            Err("The editor is not ready yet".into()),
        ),
        (
            away().with(Fact::EditorDesignShown, false),
            Err("Go back to your own design first".into()),
        ),
    ];
    for (row, (state, expected)) in cases.into_iter().enumerate() {
        assert_eq!(command.availability(&state), expected, "row {row}");
    }
}

/// The command brings up the place, the tab and the table that hold the box, then asks for the
/// focus.
#[test]
fn the_tier_filter_command_goes_to_the_design_place() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let changed = Calls::<()>::default();
        let sink = changed.sink();
        ui.on_active_tab_changed(move || sink(()));
        let editor = ui.global::<EditorModel>();
        let panel = ui.global::<ParametersModel>();
        ui.set_active_tab(2);
        panel.invoke_show_panel(2);
        panel.set_open(false);
        editor.set_tier_table_collapsed(true);
        editor.invoke_request_pane(0);
        let pulse = editor.get_filter_focus_pulse();

        run::focus_tier_filter(&ui);

        assert_eq!(ui.get_active_tab(), 0);
        assert_eq!(changed.take().len(), 1);
        assert!(panel.get_open());
        assert_eq!(panel.get_panel_tab(), 0);
        assert!(!editor.get_tier_table_collapsed());
        assert_eq!(editor.get_pane_request(), 1);
        assert_eq!(editor.get_filter_focus_pulse(), pulse + 1);

        run::focus_tier_filter(&ui);

        assert_eq!(changed.take().len(), 0);
        assert_eq!(editor.get_filter_focus_pulse(), pulse + 2);
    });
}

#[test]
fn the_concave_chapter_names_the_palette_command_as_the_table_does() {
    let title = COMMANDS
        .iter()
        .find(|command| command.id == "tiers.add_concave")
        .expect("the command")
        .title;
    let section = Page::topic("16-concave-tiers#adding-a-concave-tier");

    assert_eq!(title, "Add Concave Tier");
    assert!(title.to_lowercase().contains("concave"));
    assert!(section.contains(&format!(
        "Or press Ctrl+K, type `concave` and run **{title}** (Chapter 19)."
    )));
}
