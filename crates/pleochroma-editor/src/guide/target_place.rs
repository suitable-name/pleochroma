//! Where the desktop's Design place draws each highlight target.
//!
//! A new name in [`super::HIGHLIGHT_TARGETS`] gets its place here in the same change.

/// The tabs of the desktop's side panel, in the order of its tab row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidePanelTab {
    /// The tier editor.
    Tiers,
    /// The material and the look of the stone.
    Stone,
    /// The lighting.
    Lighting,
    /// The render settings.
    Render,
}

impl SidePanelTab {
    /// The tab's number in the panel's tab row.
    #[must_use]
    pub const fn index(self) -> i32 {
        match self {
            Self::Tiers => 0,
            Self::Stone => 1,
            Self::Lighting => 2,
            Self::Render => 3,
        }
    }
}

/// Where the desktop's Design place draws a highlight target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetPlace {
    /// Nothing is outlined, or the control is outside both panes: the header, the status strip,
    /// a dialog.
    Elsewhere,
    /// On the picture or its toolbar.
    Picture,
    /// In the side panel, or reached from this tab of it.
    SidePanel(SidePanelTab),
    /// On the start cards while no design is open, else on the File button of the Tiers tab.
    StartCardsOrTiers,
}

/// Where `target` is drawn.
///
/// `None` for a name that is no highlight target.
#[must_use]
pub fn target_place(target: &str) -> Option<TargetPlace> {
    use SidePanelTab::{Lighting, Render, Stone, Tiers};
    use TargetPlace::{Elsewhere, Picture, SidePanel, StartCardsOrTiers};

    Some(match target {
        "solid_viewport" | "view_modes" | "cut_slider" | "snap_pill" | "slice_pill"
        | "crystal_axis_toggle" | "render_export_button" | "keep_trial_button" => Picture,
        "tiers_tab" | "tier_table" | "inspector_tier" | "preform_tab" | "optimize_tab"
        | "history_tab" | "solve_button" | "auto_solve" | "deep_solve_button" | "save_button"
        | "open_button" | "load_button" | "export_asc_button" | "export_menu"
        | "retarget_button" | "cutting_mode_button" | "snapshot_button" | "compare_button"
        | "tune_accept_button" | "paths_mode" | "paths_explore_button" => SidePanel(Tiers),
        // The material lives in the Stone tab.
        "stone_tab" | "design_settings" | "pattern_add_button" => SidePanel(Stone),
        "lighting_tab" => SidePanel(Lighting),
        "render_output_tab" => SidePanel(Render),
        "new_design_dialog" => StartCardsOrTiers,
        // The gallery of Design Paths and the status strip show in both panes.
        "" | "verdict_badge" | "sweep_two_tiers" | "paths_gallery" | "design_tab"
        | "mode_switch" | "library_search" | "library_filters" | "library_import"
        | "add_to_queue_button" | "render_jobs_chip" | "start_queue_button"
        | "pause_queue_button" | "export_script_button" | "job_resume_button" => Elsewhere,
        _ => return None,
    })
}
