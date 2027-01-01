//! The on/off switches of [`AppSettings`](super::AppSettings), grouped by what they belong to.
//!
//! Every group is `#[serde(flatten)]`ed into the settings table, so each switch keeps its own
//! flat key in the file (`high_contrast = true`, not `[ui_flags]`). A key that is missing loads
//! the per-field `serde(default)`; a brand-new install starts from each group's [`Default`], which differs from the missing-key value for
//! two switches (`first_run_tour_done` and `migrated_stone_effects`; see their docs).

use super::app_settings::{
    DEFAULT_C_AXIS_OVERRIDE_ENABLED, DEFAULT_CONTRIBUTE_TO_FINAL_PICTURE, DEFAULT_GIRDLE_FROSTED,
};
use serde::{Deserialize, Serialize};

const fn on() -> bool {
    true
}

const fn off() -> bool {
    false
}

const fn contribute_to_final_picture_when_missing() -> bool {
    DEFAULT_CONTRIBUTE_TO_FINAL_PICTURE
}

/// The live view's lighting switches: the denoiser, the stone's shadow and the HDR map's
/// camera follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LightingSwitches {
    /// Whether the À-Trous denoiser is applied to the merged accumulation, regardless
    /// of which backend produced it -- a single toggle covering the whole image, never
    /// per-source, since denoising is nonlinear and can only be applied once to the
    /// fully merged result.
    #[serde(default = "on")]
    pub denoise_enabled: bool,
    /// Whether the stone casts its spectral shadow onto the backdrop paper.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stone_shadow: bool,
    /// Whether the HDR map turns with the camera, so the stone orbits under a map that
    /// stays fixed relative to the view. Off by default: the map is fixed in the world.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub env_map_follows_camera: bool,
}

impl Default for LightingSwitches {
    fn default() -> Self {
        Self {
            denoise_enabled: true,
            stone_shadow: false,
            env_map_follows_camera: false,
        }
    }
}

/// The legacy app-level stone effect switches and the marker that they were offered to a
/// design.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoneSwitches {
    /// Crystal-axis orientation override -- off ("as cut") by default, leaving each
    /// material's own `GemMaterial::c_axis` untouched. When on, `c_axis_tilt_deg`/
    /// `c_axis_azimuth_deg` replace it via `gui::optics::c_axis::angles_to_c_axis`.
    /// Disabled in the UI for an isotropic material, whose optic axis is physically
    /// meaningless.
    #[serde(default = "off")]
    pub c_axis_override_enabled: bool,
    /// Frosted girdle finish. Off (default) leaves every facet `Polished`; on, the girdle
    /// band from `girdle::girdle_facet_finishes` renders `Frosted`.
    #[serde(default = "off")]
    pub girdle_frosted: bool,
    /// Whether the legacy app-level stone effects (`inclusion_sigma_s`, the crystal-axis
    /// trio, `girdle_frosted`, `edge_rounding_radius`, `stone_width_mm`) were already offered
    /// to a design; see `AppSettings::legacy_stone_defaults`. A file without the key loads
    /// `false`, so the old values are offered once; a new install starts `true`.
    #[serde(default = "off")]
    pub migrated_stone_effects: bool,
}

impl Default for StoneSwitches {
    fn default() -> Self {
        Self {
            c_axis_override_enabled: DEFAULT_C_AXIS_OVERRIDE_ENABLED,
            girdle_frosted: DEFAULT_GIRDLE_FROSTED,
            // A brand-new install has no old per-app stone effects to carry over.
            migrated_stone_effects: true,
        }
    }
}

/// The remote-rendering switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteSwitches {
    /// Whether this machine's idle CPU/GPU traces a share of a "final picture only" export or
    /// tilt frame alongside the remote, uploading its sum for the coordinator to fold in before
    /// tone-mapping. See `DEFAULT_CONTRIBUTE_TO_FINAL_PICTURE` and
    /// `export_thread::worker::final_picture::contribution_allowed` for when it applies.
    #[serde(default = "contribute_to_final_picture_when_missing")]
    pub contribute_to_final_picture: bool,
    /// Whether the user ever set `AppSettings::remote_batch_lanes`
    /// (`AppSettings::set_remote_batch_lanes` raises it). Until then a preview batch against a
    /// GPU worker or a coordinator that takes batches uses `GPU_REMOTE_BATCH_LANES` dispatcher
    /// instead of the stored default, because the batch credits keep the remote busy on one
    /// connection; a user's own choice is always honoured. A file without the key loads
    /// `false`.
    #[serde(default = "off")]
    pub remote_batch_lanes_user_set: bool,
}

impl Default for RemoteSwitches {
    fn default() -> Self {
        Self {
            contribute_to_final_picture: DEFAULT_CONTRIBUTE_TO_FINAL_PICTURE,
            remote_batch_lanes_user_set: false,
        }
    }
}

/// The main window's remembered panel states.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PanelSwitches {
    /// Whether the left-hand diagram-library panel is collapsed to a thin rail, to
    /// give the viewport more room.
    #[serde(default)]
    pub library_panel_collapsed: bool,
    /// Whether the Design picture's mouse-gestures card has been shown once
    /// (it opens by itself until then). Not part of any "Reset This Tab".
    #[serde(default)]
    pub gestures_seen: bool,
    /// Whether the Design picture's Face-Up figures card is folded to one line.
    /// Not part of any "Reset This Tab".
    #[serde(default)]
    pub figures_folded: bool,
}

/// Which sections of the Tiers tab are collapsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SectionSwitches {
    /// Whether the Tiers tab's "INSPECTOR" section (`editor_inspector.slint`) is
    /// collapsed.
    #[serde(default)]
    pub editor_inspector_collapsed: bool,
    /// Whether the Tiers tab's "TIERS" section (`editor_tier_table.slint`) is
    /// collapsed; the inspector then takes the freed space.
    #[serde(default)]
    pub editor_tier_table_collapsed: bool,
}

/// The Design panel's remembered layout switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct LayoutSwitches {
    /// Whether the user has changed the Tiers tab's layout (dock width, inspector height,
    /// or any section's collapsed state). `gui::window_sizing`'s per-screen inspector-collapse
    /// default applies only while this is `false`. `gui::editor_layout` sets it `true`.
    #[serde(default)]
    pub editor_layout_touched: bool,
    /// Whether the Design panel is folded to its rail, remembered across runs. A file without
    /// the key loads `false`: the panel starts expanded.
    #[serde(default)]
    pub design_panel_folded: bool,
}

/// The interface switches: contrast, handle size and the welcome tour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct InterfaceSwitches {
    /// The high-contrast palette (`Theme.high-contrast`): near-black surfaces, white text
    /// and bright accents.
    #[serde(default)]
    pub high_contrast: bool,
    /// Larger drag handles and hit areas on the Solid viewport, for touch screens and pens.
    #[serde(default)]
    pub large_handles: bool,
    /// Whether the welcome tour has been shown (or skipped). A file without the key is an
    /// existing install and loads `true`: nobody who already uses the app gets a tour
    /// they did not ask for. A brand-new install starts `false`.
    #[serde(default = "on")]
    pub first_run_tour_done: bool,
}

/// The still-view options of the Ray-Traced viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ViewportSwitches {
    /// "Adaptive Sampling in the Viewport": while the view is still, samples move from clean
    /// tiles to noisy ones. Off by default, which keeps plain progressive accumulation.
    #[serde(default)]
    pub adaptive_viewport: bool,
    /// "Speed Up Still Views With a Path Cache": once the view stands still, the stone's paths
    /// are cached in memory and shaded from the cache. Off by default.
    #[serde(default)]
    pub path_cache_viewport: bool,
    /// "Instant Lighting Changes in the Ray-Traced View": a still Ray-Traced view keeps the
    /// light paths in memory, so a lighting or exposure change re-lights it at once. Off by
    /// default.
    #[serde(default)]
    pub instant_lighting: bool,
}

/// The Solid viewport's remembered tool pills.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolSwitches {
    /// The Solid viewport's Snap pill, remembered: `true` turns angle and depth snapping
    /// of the drag handles off.
    #[serde(default)]
    pub manipulate_snap_off: bool,
    /// The Slice tool's Symmetric pill, remembered: whether a new facet gets the whole
    /// symmetric orbit of its index. The Slice tool itself (`slice_mode`) is deliberately
    /// not remembered: it changes what a left-drag does.
    #[serde(default = "on")]
    pub slice_symmetric: bool,
    /// The Solid viewport's "Crystal Axis" toggle, remembered per user: whether the crystal axis
    /// (and the Second Axis of a biaxial stone) is drawn in the stone views. Off by default.
    /// It is also switched on for the session, without being saved, the first time the axis is
    /// edited or a planned stone with an axis is opened.
    #[serde(default)]
    pub show_crystal_axis: bool,
}

impl Default for ToolSwitches {
    fn default() -> Self {
        Self {
            manipulate_snap_off: false,
            slice_symmetric: true,
            show_crystal_axis: false,
        }
    }
}

/// The Material Reference window's remembered switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReferenceSwitches {
    /// Whether the Material Reference window sorts descending.
    #[serde(default)]
    pub material_reference_sort_descending: bool,
    /// Whether the Material Reference window's dispersion column shows the B-G scale (true) or
    /// the F-C scale (false).
    #[serde(default = "on")]
    pub material_reference_dispersion_bg: bool,
}

impl Default for ReferenceSwitches {
    fn default() -> Self {
        Self {
            material_reference_sort_descending: false,
            material_reference_dispersion_bg: true,
        }
    }
}

#[cfg(test)]
mod tests;
