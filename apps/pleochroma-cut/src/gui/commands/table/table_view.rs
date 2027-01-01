//! View commands kept separate from the main palette table.

use pleochroma_editor::guide::InspectorTab;

use super::{
    Category, Command, MainWindow, Run, command,
    requires::{
        EDITOR, HISTORY_VIEWS, INSPECTOR_OPTIMIZE, INSPECTOR_PREFORM, INSPECTOR_TIER, NONE, SLICE,
        VIEW_TABS,
    },
    run,
};

pub(super) const fn view_tab_3d() -> Command<Run> {
    command(
        "view.tab_3d",
        "Go to Design",
        Category::View,
        "gem viewer first tab 3d spectral preview design edit picture",
        Some("Ctrl+1"),
        NONE,
        |ui: &MainWindow| run::show_tab(ui, run::TAB_3D),
    )
}

pub(super) const fn view_tab_cutting() -> Command<Run> {
    command(
        "view.tab_cutting",
        "Go to Cutting Instructions",
        Category::View,
        "cutting table angles tab schedule steps",
        Some("Ctrl+2"),
        VIEW_TABS,
        |ui: &MainWindow| run::show_tab(ui, run::TAB_CUTTING),
    )
}

pub(super) const fn view_tab_files() -> Command<Run> {
    command(
        "view.tab_files",
        "Go to Files & Downloads",
        Category::View,
        "attachments files tab",
        Some("Ctrl+3"),
        VIEW_TABS,
        |ui: &MainWindow| run::show_tab(ui, run::TAB_FILES),
    )
}

pub(super) const fn view_design() -> Command<Run> {
    command(
        "view.design",
        "Show Design",
        Category::View,
        "editor designer tier table view tab back to my design picture",
        None,
        EDITOR,
        // Also hands the picture back to the editor's design when a library design or a job
        // view holds it.
        run::show_edit_view,
    )
}

pub(super) const fn view_fold_panel() -> Command<Run> {
    command(
        "view.fold_panel",
        "Fold or Unfold the Side Panel",
        Category::View,
        "side panel rail tiers stone lighting render collapse expand hide show picture large",
        Some("Ctrl+E"),
        EDITOR,
        run::toggle_side_panel,
    )
}

pub(super) const fn view_solid() -> Command<Run> {
    command(
        "view.solid",
        "Solid View",
        Category::View,
        "design picture view mode shaded fast raster",
        Some("1"),
        EDITOR,
        |ui: &MainWindow| run::set_solid_view_mode(ui, 0),
    )
}

pub(super) const fn view_path_traced() -> Command<Run> {
    command(
        "view.path_traced",
        "Path-Traced View",
        Category::View,
        "design picture view mode render ray traced accurate",
        Some("2"),
        EDITOR,
        |ui: &MainWindow| run::set_solid_view_mode(ui, 1),
    )
}

pub(super) const fn view_ray_traced() -> Command<Run> {
    command(
        "view.ray_traced",
        "Ray-Traced View",
        Category::View,
        "deterministic fast whitted ray traced",
        Some("5"),
        EDITOR,
        |ui: &MainWindow| run::set_solid_view_mode(ui, 4),
    )
}

pub(super) const fn view_both() -> Command<Run> {
    command(
        "view.both",
        "Solid and Path-Traced View",
        Category::View,
        "design picture view mode both overlay",
        Some("3"),
        EDITOR,
        |ui: &MainWindow| run::set_solid_view_mode(ui, 2),
    )
}

pub(super) const fn view_diagram() -> Command<Run> {
    command(
        "view.diagram",
        "Diagram View",
        Category::View,
        "design picture view mode gemcad 2d plan",
        Some("4"),
        EDITOR,
        |ui: &MainWindow| run::set_solid_view_mode(ui, 3),
    )
}

pub(super) const fn view_inspector_tier() -> Command<Run> {
    command(
        "view.inspector_tier",
        "Inspector: Tier Tab",
        Category::View,
        "facet form angle indices",
        None,
        INSPECTOR_TIER,
        |ui: &MainWindow| run::show_inspector_tab(ui, InspectorTab::Tier),
    )
}

pub(super) const fn view_inspector_preform() -> Command<Run> {
    command(
        "view.inspector_preform",
        "Inspector: Preform Tab",
        Category::View,
        "rough shape yield girdle",
        None,
        INSPECTOR_PREFORM,
        |ui: &MainWindow| run::show_inspector_tab(ui, InspectorTab::Preform),
    )
}

pub(super) const fn view_inspector_optimize() -> Command<Run> {
    command(
        "view.inspector_optimize",
        "Inspector: Optimize Tab",
        Category::View,
        "weights budget search",
        None,
        INSPECTOR_OPTIMIZE,
        |ui: &MainWindow| run::show_inspector_tab(ui, InspectorTab::Optimize),
    )
}

pub(super) const fn view_inspector_history() -> Command<Run> {
    command(
        "view.inspector_history",
        "Inspector: History Tab",
        Category::View,
        "undo steps jump back pictures earlier",
        None,
        EDITOR,
        |ui: &MainWindow| run::show_inspector_tab(ui, InspectorTab::History),
    )
}

pub(super) const fn view_inspector_variants() -> Command<Run> {
    command(
        "view.inspector_variants",
        "Inspector: Variants",
        Category::View,
        "saved copies branches versions compare open earlier alternatives",
        None,
        HISTORY_VIEWS,
        run::show_variants,
    )
}

pub(super) const fn view_library_panel() -> Command<Run> {
    command(
        "view.library_panel",
        "Show or Hide the Library Panel",
        Category::View,
        "catalog list sidebar collapse expand",
        None,
        NONE,
        run::toggle_library_panel,
    )
}

pub(super) const fn view_slice() -> Command<Run> {
    command(
        "view.slice",
        "Toggle Slice Mode",
        Category::View,
        "cut facet mouse line drag",
        Some("S"),
        SLICE,
        run::toggle_slice_mode,
    )
}

pub(super) const fn view_pick_meet() -> Command<Run> {
    command(
        "view.pick_meet",
        "Pick Meet Point",
        Category::View,
        "corner meet point facet cut to vertex",
        Some("M"),
        SLICE,
        run::toggle_pick_meet,
    )
}

pub(super) const fn view_snap() -> Command<Run> {
    command(
        "view.snap",
        "Toggle Snap for Angle and Depth",
        Category::View,
        "snapping gear steps handles angle depth",
        None,
        NONE,
        run::toggle_snap,
    )
}
