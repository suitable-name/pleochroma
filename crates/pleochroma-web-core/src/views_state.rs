//! What the web page's views keep between frames, as far as it needs no page.
//!
//! They are the part of the app state a frame reflects ([`Seen`]), the header tab's view
//! mode ([`view_mode_for_tab`]), whether a preview candidate announces its first shown frame
//! ([`PreviewNotice`]) and the held Diagram frame's hand-back ([`keep_diagram`]). The page's
//! own `ViewsState` (it holds the Slint-bound manipulation tools) stays in the app and calls
//! these.

use pleochroma_solid::{
    diagram2d::{DiagramFrame, PanelKind},
    preview::{CameraPose, PickBuffer, PreviewPipeline, ViewMode},
};
use std::collections::BTreeSet;

/// The view mode for a header tab: Solid (tab 1) and Diagram (tab 2); the Render tab has
/// none.
#[must_use]
pub const fn view_mode_for_tab(tab: i32) -> Option<ViewMode> {
    match tab {
        1 => Some(ViewMode::Solid),
        2 => Some(ViewMode::Diagram),
        _ => None,
    }
}

/// Whether a preview candidate raises `PATHS_PREVIEWED` on its first shown frame.
///
/// A Design Paths preview raises it; any other preview (a Trials row preview) raises no
/// lesson event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewNotice {
    /// A Design Paths preview: its first shown frame raises `PATHS_PREVIEWED`.
    PathsPreviewed,
    /// A preview that raises no lesson event (a Trials row preview).
    Quiet,
}

impl PreviewNotice {
    /// Marks the candidate as shown and returns whether that frame raises `PATHS_PREVIEWED`:
    /// `true` once, on the first shown frame of a [`Self::PathsPreviewed`] candidate only.
    ///
    /// `announced` is the candidate's own flag; the first call sets it and every later call
    /// returns `false`, so a Design Paths preview announces itself once and a
    /// [`Self::Quiet`] candidate never announces itself.
    pub const fn first_frame_raises(self, announced: &mut bool) -> bool {
        let first = !*announced;
        *announced = true;
        first && matches!(self, Self::PathsPreviewed)
    }
}

/// The part of the app state a frame depends on -- compared by the page's refresh to decide
/// between a replan, a reproject, an overlay update, or nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    /// The design generation.
    pub generation: u64,
    /// `(solved, failed)` generations of the app's `SolveState`, if any.
    pub solve: (Option<u64>, Option<u64>),
    /// The selected tier.
    pub selected_tier: Option<usize>,
    /// The Ctrl+click multi-selection.
    pub multi_selected: BTreeSet<usize>,
    /// How many custom materials are registered (the refractive index may change).
    pub custom_materials: usize,
    /// The Tint preform faces toggle.
    pub tint_preform: bool,
    /// The Cut slider (`-1` for all).
    pub tier_cutoff: i32,
    /// The cutting-order limit Cutting Mode shows (`None` outside it and for the finished stone).
    pub cut_steps: Option<usize>,
    /// The enlarged diagram panel (`None` for three).
    pub enlarged_panel: Option<PanelKind>,
    /// The view mode (Solid or Diagram).
    pub view_mode: ViewMode,
    /// The orbit camera.
    pub camera: CameraPose,
    /// The raster size.
    pub size: (u32, u32),
    /// Whether the high-contrast palette is on (`Theme.high-contrast`): the Solid and Diagram
    /// frames are planned in that palette, so a switch of it replans them.
    pub high_contrast: bool,
}

impl Seen {
    /// Whether going from `self` to `now` needs a replan (the planned style,
    /// masts or planes may change) rather than just a reproject or overlay.
    #[must_use]
    pub fn needs_replan(&self, now: &Self) -> bool {
        self.generation != now.generation
            || self.solve != now.solve
            || self.selected_tier != now.selected_tier
            || self.custom_materials != now.custom_materials
            || self.tint_preform != now.tint_preform
            || self.tier_cutoff != now.tier_cutoff
            || self.cut_steps != now.cut_steps
            || self.enlarged_panel != now.enlarged_panel
            || self.high_contrast != now.high_contrast
    }

    /// Whether only the pose, size or view mode moved (a reproject).
    #[must_use]
    pub fn needs_reproject(&self, now: &Self) -> bool {
        self.view_mode != now.view_mode || self.camera != now.camera || self.size != now.size
    }
}

/// Keeps `frame` as the Diagram the pick buffers are read from (`held`).
///
/// It hands the one it
/// replaces back to the `pipeline`: nothing reads the old frame once the new one is held, so
/// the next Diagram draw reuses its buffers. The held frame itself is never handed back, so
/// `pick_at`, `tooth_at` and `panel_at` keep answering until the next frame.
///
/// A function over the two fields, not a method of one struct: the page keeps them in its own
/// state beside fields it borrows at the same time.
pub fn keep_diagram(
    pipeline: &mut PreviewPipeline,
    held: &mut Option<DiagramFrame>,
    frame: Option<DiagramFrame>,
) {
    if let Some(spent) = std::mem::replace(held, frame) {
        pipeline.recycle_diagram(spent);
    }
}

/// Keeps `pick` as the Solid pick buffer lookups read (`held`).
///
/// The buffer it replaces goes back to the `pipeline`: the next Solid draw clears and fills its
/// allocation instead of allocating a new one. The held buffer itself is never handed back.
pub fn keep_pick(pipeline: &mut PreviewPipeline, held: &mut Option<PickBuffer>, pick: PickBuffer) {
    if let Some(spent) = held.replace(pick) {
        pipeline.recycle_pick(spent);
    }
}

#[cfg(test)]
mod tests;
