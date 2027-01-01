//! Every command a video can run, with the way it is run.
//!
//! The title the recorder types into the palette comes from the app's own command table.

use pleochroma_editor::guide::{
    CMD_ADOPT_ALL, CMD_COMPARE, CMD_DELETE, CMD_DUPLICATE, CMD_MOVE_DOWN, CMD_MOVE_UP, CMD_SOLVE,
    CMD_UNDO,
};

/// How a video runs a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilmRoute {
    /// Through the Ctrl+K palette.
    Palette,
    /// By clicking the visible control itself.
    Control,
}

/// Makes [`FilmCommand`] with its list, ids and routes from one table.
macro_rules! film_commands {
    ($($name:ident => $id:expr, $route:ident;)+) => {
        /// Every command a video can run; the palette title comes from the app.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum FilmCommand {
            $(
                #[doc = concat!("The command filmed as `", stringify!($name), "`.")]
                $name
            ),+
        }

        impl FilmCommand {
            /// Every command.
            pub const ALL: &[Self] = &[$(Self::$name),+];

            /// The command's id in the app's command table.
            #[must_use]
            pub const fn id(self) -> &'static str {
                match self {
                    $(Self::$name => $id),+
                }
            }

            /// How a video runs it.
            #[must_use]
            pub const fn route(self) -> FilmRoute {
                match self {
                    $(Self::$name => FilmRoute::$route),+
                }
            }
        }
    };
}

film_commands! {
    Solve => CMD_SOLVE, Control;
    Undo => CMD_UNDO, Control;
    AdoptAll => CMD_ADOPT_ALL, Control;
    DeleteTier => CMD_DELETE, Control;
    Compare => CMD_COMPARE, Control;
    SetBaseline => "solve.snapshot", Control;
    ShowDesign => "view.design", Control;
    Snap => "view.snap", Control;
    Slice => "view.slice", Control;
    DuplicateTier => CMD_DUPLICATE, Control;
    MoveTierUp => CMD_MOVE_UP, Control;
    MoveTierDown => CMD_MOVE_DOWN, Control;
    Manual => "help.manual", Palette;
    HelpForScreen => "help.context", Palette;
    Shortcuts => "help.shortcuts", Palette;
    Tutorials => "help.tutorials", Palette;
    BuildLibraryDesign => "help.build_library_design", Palette;
    PlanRough => "tools.plan_rough", Palette;
    AngleSweep => "tools.angle_sweep", Palette;
}

impl FilmCommand {
    /// The command with the id `id`.
    #[must_use]
    pub fn by_id(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|command| command.id() == id)
    }
}

impl FilmCommand {
    /// What the spoken label of this command's item in a tier row's "..." menu starts with;
    /// `None` for a command that is no item of that menu.
    #[must_use]
    pub const fn row_menu_label(self) -> Option<&'static str> {
        match self {
            Self::DeleteTier => Some("Delete Tier"),
            Self::DuplicateTier => Some("Duplicate this tier"),
            Self::MoveTierUp => Some("Move Up in Cutting Order"),
            Self::MoveTierDown => Some("Move Down in Cutting Order"),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{FilmCommand, FilmRoute};
    use crate::{gui::harness_command_title, harness_lessons::pure_tables::check_guide};
    use pleochroma_editor::guide::{GuideCatalog, PERFORM_COMMANDS, Perform};
    use pleochroma_rules::SourceText;
    use std::{collections::BTreeSet, path::Path};

    #[test]
    fn every_row_menu_command_names_an_item_of_the_menu() {
        let path = "ui/components/editor_tier_table/tier_row_actions.slint";
        let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path))
            .expect("the row actions");
        let code = SourceText::new(path, &text)
            .expect("a Slint file")
            .code_and_strings();
        let labels: Vec<&str> = code
            .split("label: \"")
            .skip(1)
            .filter_map(|rest| rest.split('"').next())
            .collect();
        for (command, start) in [
            (FilmCommand::DeleteTier, "Delete Tier"),
            (FilmCommand::DuplicateTier, "Duplicate this tier"),
            (FilmCommand::MoveTierUp, "Move Up in Cutting Order"),
            (FilmCommand::MoveTierDown, "Move Down in Cutting Order"),
        ] {
            assert_eq!(command.row_menu_label(), Some(start));
            assert_eq!(command.route(), FilmRoute::Control, "{start}");
            let found = labels
                .iter()
                .filter(|label| label.starts_with(start))
                .count();
            assert_eq!(found, 1, "{start}");
        }
        let with_a_label = FilmCommand::ALL
            .iter()
            .filter(|command| command.row_menu_label().is_some())
            .count();
        assert_eq!(with_a_label, 4);
    }

    #[test]
    fn every_film_command_is_a_command_of_the_app() {
        let mut ids = BTreeSet::new();
        for &command in FilmCommand::ALL {
            let title = harness_command_title(command.id());
            assert!(
                title.is_some_and(|title| !title.is_empty()),
                "{}",
                command.id()
            );
            assert_eq!(FilmCommand::by_id(command.id()), Some(command));
            ids.insert(command.id());
        }
        assert_eq!(ids.len(), 19);
        assert_eq!(
            harness_command_title(FilmCommand::DuplicateTier.id()),
            harness_command_title("tiers.duplicate")
        );
        assert_eq!(
            harness_command_title(FilmCommand::PlanRough.id()),
            harness_command_title("tools.plan_rough")
        );
        assert_eq!(harness_command_title("tools.nothing"), None);
    }

    #[test]
    fn every_command_a_recipe_runs_can_be_filmed() {
        for id in PERFORM_COMMANDS {
            assert!(FilmCommand::by_id(id).is_some(), "{id}");
        }
        assert_eq!(FilmCommand::by_id("tools.nothing"), None);
        assert_eq!(FilmCommand::by_id(""), None);
        assert_eq!(FilmCommand::Solve.route(), FilmRoute::Control);
        assert_eq!(FilmCommand::PlanRough.route(), FilmRoute::Palette);
        let catalog = GuideCatalog::new();
        let mut guide = catalog
            .get("viewing-slice")
            .expect("the slice lesson")
            .clone();
        "harness-unknown-command".clone_into(&mut guide.id);
        guide.steps[0].perform = Some(Perform::Command("tools.nothing".to_owned()));
        let error = check_guide(&guide).expect_err("an unknown command");
        assert!(
            error.contains("tools.nothing") && error.contains("film_command cannot film"),
            "{error}"
        );
    }
}
