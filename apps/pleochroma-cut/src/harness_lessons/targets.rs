//! Where the cursor of a tutorial video goes for a step.
//!
//! Each `highlight_target` a guide step can name (`HIGHLIGHT_TARGETS` in
//! `crates/pleochroma-editor/src/guide/catalog.rs`) has one row: the queries that find the
//! outlined control on screen, and the files that draw the outline. A query prefers the element
//! id of the control (`Component::id`), then its accessible label; the first query that finds
//! something visible wins. A target without a row, or one that is not on screen after staging,
//! ends the video.

/// One way to find an element in the main window.
#[derive(Clone, Copy, Debug)]
pub enum Query {
    /// The element with this id (`Component::local-id`).
    Id(&'static str),
    /// An element with exactly this accessible label (or placeholder text).
    Label(&'static str),
    /// The command bar's File button (not the window's native File menu).
    FileButton,
    /// An element whose accessible label starts with this text.
    LabelStart(&'static str),
    /// A tab (`AccessibleRole::Tab`) with exactly this accessible label.
    Tab(&'static str),
    /// An element that is, or inherits, this component.
    Inherits(&'static str),
    /// An element with this label below the element labelled `.0` (a menu and its items).
    Within(&'static str, &'static str),
    /// An element with this label (`.1`) inside the first element that is, or inherits, the
    /// component `.0` (a label the Parameters panel or a menu spells too).
    InComponent(&'static str, &'static str),
    /// The rectangle that holds the first visible match of every member (a group of controls).
    Group(&'static [Self]),
    /// A side panel tab control (`"tiers"`, `"stone"`, `"lighting"`, `"render_output"`): the rail
    /// button while the panel is folded, the tab cell of its segment bar while it is open
    /// (`dock_tab_button`).
    DockTab(&'static str),
}

/// One row of the table.
pub struct Target {
    /// The `highlight_target` name.
    pub name: &'static str,
    /// The queries, in order of preference.
    pub queries: &'static [Query],
    /// The files under `ui/components` that draw the outline, named by the failure message of a
    /// target that is not on screen.
    pub drawn_in: &'static [&'static str],
}

/// The row of the target `name`; `None` when the table has none.
#[must_use]
pub fn target(name: &str) -> Option<&'static Target> {
    TARGETS.iter().find(|row| row.name == name)
}

/// Every target name the guides use.
pub const TARGETS: &[Target] = &[
    Target {
        name: "new_design_dialog",
        queries: &[
            Query::Inherits("NewDesignDialog"),
            Query::Within("File Menu", "New Design..."),
            Query::Label("New Design"),
            Query::FileButton,
        ],
        drawn_in: &[
            "new_design_dialog.slint",
            "editor_command_bar/file_menu.slint",
            "empty_state.slint",
        ],
    },
    Target {
        name: "inspector_tier",
        queries: &[Query::Tab("Tier")],
        drawn_in: &[
            "editor_inspector/tab_pills.slint",
            "editor_inspector/frame.slint",
        ],
    },
    Target {
        name: "preform_tab",
        queries: &[Query::Tab("Preform")],
        drawn_in: &[
            "editor_inspector/tab_pills.slint",
            "editor_inspector/frame.slint",
        ],
    },
    Target {
        name: "optimize_tab",
        queries: &[Query::Tab("Optimize")],
        drawn_in: &["editor_inspector/tab_pills.slint"],
    },
    Target {
        name: "history_tab",
        queries: &[Query::Tab("History")],
        drawn_in: &["editor_inspector/tab_pills.slint"],
    },
    Target {
        name: "design_settings",
        queries: &[
            Query::Inherits("EditorDesignSettings"),
            Query::DockTab("stone"),
        ],
        drawn_in: &["editor_design_settings.slint", "design_panel.slint"],
    },
    Target {
        name: "tier_table",
        queries: &[Query::Inherits("EditorTierTable"), Query::Label("Tiers")],
        drawn_in: &["editor_tier_table.slint"],
    },
    Target {
        name: "solve_button",
        queries: &[Query::Label("Solve")],
        drawn_in: &["editor_command_bar/edit_groups.slint"],
    },
    // The Auto-Solve choice is the chevron of the Solve split button; its menu holds the items.
    Target {
        name: "auto_solve",
        queries: &[Query::Label("Auto-Solve")],
        drawn_in: &["editor_command_bar/edit_groups.slint"],
    },
    Target {
        name: "deep_solve_button",
        queries: &[Query::Label("Deep Solve")],
        drawn_in: &["editor_command_bar/edit_groups.slint"],
    },
    Target {
        name: "retarget_button",
        queries: &[Query::Label("Retarget...")],
        drawn_in: &["editor_command_bar/analysis_groups.slint"],
    },
    Target {
        name: "cutting_mode_button",
        queries: &[Query::Label("Cut Mode")],
        drawn_in: &["editor_command_bar/analysis_groups.slint"],
    },
    // Set as Baseline and Compare are items of the Baseline menu: while it is closed the cursor goes
    // to the menu button.
    Target {
        name: "snapshot_button",
        queries: &[Query::Label("Set as Baseline"), Query::Label("Baseline")],
        drawn_in: &["editor_command_bar/analysis_groups.slint"],
    },
    Target {
        name: "compare_button",
        queries: &[Query::Label("Compare to Baseline"), Query::Label("Baseline")],
        drawn_in: &["editor_command_bar/analysis_groups.slint"],
    },
    Target {
        name: "verdict_badge",
        queries: &[Query::LabelStart("Overall Verdict")],
        drawn_in: &["verdict_badge.slint"],
    },
    Target {
        name: "solid_viewport",
        queries: &[Query::Inherits("SolidViewportView")],
        drawn_in: &["solid_viewport.slint"],
    },
    Target {
        name: "view_modes",
        queries: &[Query::Group(&[
            Query::Label("Solid"),
            Query::Label("Path-Traced"),
            Query::Label("Ray-Traced"),
            Query::Label("Diagram"),
        ])],
        drawn_in: &["solid_viewport/toolbar.slint"],
    },
    Target {
        name: "cut_slider",
        queries: &[Query::Label("Cut To")],
        drawn_in: &["solid_viewport/cut_scrubber.slint"],
    },
    Target {
        name: "snap_pill",
        queries: &[Query::Label("Snap")],
        drawn_in: &["solid_viewport/show_menu.slint"],
    },
    Target {
        name: "slice_pill",
        queries: &[Query::Label("Slice")],
        drawn_in: &["solid_viewport/show_menu.slint"],
    },
    // The Stone tab's fold card is called "Crystal Axis" too: the label is looked up inside the
    // Solid viewport toolbar, or in its Show menu on a narrow picture.
    Target {
        name: "crystal_axis_toggle",
        queries: &[
            Query::InComponent("SolidViewportToolbar", "Crystal Axis"),
            Query::InComponent("ShowMenu", "Crystal Axis"),
        ],
        drawn_in: &["solid_viewport/show_menu.slint"],
    },
    // The first place of the places segment: the Design place.
    Target {
        name: "design_tab",
        queries: &[Query::Tab("Design"), Query::Label("Design")],
        drawn_in: &["app/tab_pill_row.slint"],
    },
    // The four tab cells of the side panel's segment bar (the rail's buttons while it is folded).
    Target {
        name: "tiers_tab",
        queries: &[Query::DockTab("tiers")],
        drawn_in: &["design_panel.slint"],
    },
    Target {
        name: "stone_tab",
        queries: &[Query::DockTab("stone")],
        drawn_in: &["design_panel.slint"],
    },
    Target {
        name: "lighting_tab",
        queries: &[Query::DockTab("lighting")],
        drawn_in: &["design_panel.slint"],
    },
    Target {
        name: "render_output_tab",
        queries: &[Query::DockTab("render_output")],
        drawn_in: &["design_panel.slint"],
    },
    // The Color Pattern section is in the Material Editor dialog. While the dialog is closed the
    // cursor goes to the Stone tab, where it is opened from.
    Target {
        name: "pattern_add_button",
        queries: &[Query::Label("Add Pattern..."), Query::DockTab("stone")],
        drawn_in: &["material_editor/color_pattern_section.slint"],
    },
    // The Two Tiers pill is inside the Angle Sweep dialog; before the dialog is open the pointer
    // goes to the tier table the dialog is opened from.
    Target {
        name: "sweep_two_tiers",
        queries: &[
            Query::Label("Two Tiers"),
            Query::Inherits("EditorTierTable"),
            Query::Label("Tiers"),
        ],
        drawn_in: &["sweep_dialog/sweep_two_tier.slint"],
    },
    Target {
        name: "keep_trial_button",
        queries: &[Query::Label("Keep as Trial")],
        drawn_in: &[
            "solid_viewport/edit_figures.slint",
            "editor_inspector/trials_view.slint",
        ],
    },
    Target {
        name: "tune_accept_button",
        queries: &[Query::Label("Accept")],
        drawn_in: &["editor_inspector/tune_tab.slint"],
    },
    Target {
        name: "paths_mode",
        queries: &[Query::Label("Paths")],
        drawn_in: &["editor_inspector/optimize_tab.slint"],
    },
    Target {
        name: "paths_explore_button",
        queries: &[Query::Label("Explore Paths")],
        drawn_in: &["editor_inspector/paths_view.slint"],
    },
    Target {
        name: "paths_gallery",
        queries: &[Query::Label("Design Paths Gallery")],
        drawn_in: &["paths_gallery.slint"],
    },
    Target {
        name: "save_button",
        queries: &[Query::Within("File Menu", "Save"), Query::FileButton],
        drawn_in: &["editor_command_bar/file_menu.slint"],
    },
    Target {
        name: "open_button",
        queries: &[Query::Within("File Menu", "Open"), Query::FileButton],
        drawn_in: &["editor_command_bar/file_menu.slint"],
    },
    Target {
        name: "load_button",
        queries: &[
            Query::Within("File Menu", "Load Selected"),
            Query::FileButton,
        ],
        drawn_in: &["editor_command_bar/file_menu.slint"],
    },
    Target {
        name: "export_asc_button",
        queries: &[Query::Within("File Menu", "Export Edited .asc"), Query::FileButton],
        drawn_in: &["editor_command_bar/file_menu.slint"],
    },
    Target {
        name: "export_menu",
        queries: &[
            Query::Within("File Menu", "Export Cutting Sheet (HTML)..."),
            Query::FileButton,
        ],
        drawn_in: &["editor_command_bar/file_menu.slint"],
    },
    Target {
        name: "library_search",
        queries: &[Query::Label("Search the Library")],
        drawn_in: &["header.slint"],
    },
    Target {
        name: "library_filters",
        queries: &[Query::Group(&[
            Query::Label("Shape Filter"),
            Query::LabelStart("Filters"),
        ])],
        drawn_in: &["header.slint"],
    },
    Target {
        name: "library_import",
        queries: &[Query::Label("Import")],
        drawn_in: &["header.slint"],
    },
    Target {
        name: "mode_switch",
        queries: &[Query::Group(&[
            Query::Label("Simple Interface"),
            Query::Label("Advanced Interface"),
        ])],
        drawn_in: &["header.slint"],
    },
    Target {
        name: "render_export_button",
        queries: &[Query::Label("Export")],
        drawn_in: &["gem_viewport/toolbar_actions.slint"],
    },
    Target {
        name: "add_to_queue_button",
        queries: &[Query::Label("Add to Queue")],
        drawn_in: &["export_dialog.slint"],
    },
    Target {
        name: "render_jobs_chip",
        queries: &[Query::LabelStart("Jobs"), Query::LabelStart("Rendering")],
        drawn_in: &["render_jobs/jobs_chip.slint"],
    },
    Target {
        name: "start_queue_button",
        queries: &[Query::Label("Start Queue")],
        drawn_in: &["render_jobs/jobs_panel.slint"],
    },
    Target {
        name: "pause_queue_button",
        queries: &[Query::Label("Pause Queue")],
        drawn_in: &["render_jobs/jobs_panel.slint"],
    },
    Target {
        name: "export_script_button",
        queries: &[Query::Label("Export Script...")],
        drawn_in: &["render_jobs/jobs_panel.slint"],
    },
    Target {
        name: "job_resume_button",
        queries: &[Query::Label("Resume")],
        drawn_in: &["render_jobs/job_row.slint"],
    },
];
