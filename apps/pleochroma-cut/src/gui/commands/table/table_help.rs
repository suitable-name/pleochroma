//! Commands that open the manual, reference, guides and lessons.

use slint::ComponentHandle as _;

use super::{
    Category, Command, MainWindow, Run, command,
    requires::{BUILD_LIBRARY, EDITOR, NONE},
};

pub(super) const fn help_manual() -> Command<Run> {
    command(
        "help.manual",
        "User Manual",
        Category::Help,
        "documentation help read",
        None,
        NONE,
        |ui: &MainWindow| ui.invoke_open_user_manual(),
    )
}

pub(super) const fn help_context() -> Command<Run> {
    command(
        "help.context",
        "Help for This Screen",
        Category::Help,
        "manual page this panel context f1 what is this",
        Some("F1"),
        NONE,
        |ui: &MainWindow| ui.global::<crate::HelpModel>().invoke_open_context_help(),
    )
}

pub(super) const fn help_glossary() -> Command<Run> {
    command(
        "help.glossary",
        "Glossary",
        Category::Help,
        "terms words meaning",
        None,
        NONE,
        |ui: &MainWindow| {
            ui.global::<crate::HelpModel>()
                .invoke_open_glossary("".into());
        },
    )
}

pub(super) const fn help_shortcuts() -> Command<Run> {
    command(
        "help.shortcuts",
        "Keyboard Shortcuts",
        Category::Help,
        "keys keybindings hotkeys",
        Some("?"),
        NONE,
        set!(ShortcutsModel.set_open(true)),
    )
}

pub(super) const fn help_material_reference() -> Command<Run> {
    command(
        "help.material_reference",
        "Material Reference...",
        Category::Help,
        "materials table gem data hardness toughness cleavage refractive index dispersion specific gravity density curves spectra colors compare",
        None,
        NONE,
        |ui: &MainWindow| {
            // An empty name opens the table on the current material.
            ui.global::<crate::EditorModel>()
                .invoke_open_material_reference("".into());
        },
    )
}

pub(super) const fn help_guide() -> Command<Run> {
    command(
        "help.guide",
        "Guide: New Design Walkthrough",
        Category::Help,
        "tutorial worked example learn",
        None,
        EDITOR,
        call!(GuideModel.invoke_start),
    )
}

pub(super) const fn help_tutorials() -> Command<Run> {
    command(
        "help.tutorials",
        "Tutorials...",
        Category::Help,
        "tutorial guide lesson learn how to browse",
        None,
        EDITOR,
        call!(TutorialsModel.invoke_open_browser),
    )
}

pub(super) const fn help_build_library_design() -> Command<Run> {
    command(
        "help.build_library_design",
        "Build the Selected Library Design",
        Category::Help,
        "tutorial lesson rebuild library design step by step learn recreate guide",
        None,
        BUILD_LIBRARY,
        call!(BuildDesignModel.invoke_start_selected),
    )
}

pub(super) const fn help_welcome_tour() -> Command<Run> {
    command(
        "help.welcome_tour",
        "Welcome Tour",
        Category::Help,
        "tour introduction welcome first start learn",
        None,
        NONE,
        set!(PreferencesModel.set_first_run_tour_pending(true)),
    )
}
