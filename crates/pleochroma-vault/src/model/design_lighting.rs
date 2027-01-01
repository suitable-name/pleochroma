//! A design's own lighting choice.
//!
//! Kept in the local library keyed by the design's UUID (see [`super::design_key`]).
//!
//! See `Database::set_design_lighting`, `design_lighting` and `clear_design_lighting` for
//! the storage side.
//!
//! The lighting row's JSON and the rules of opening a design are shared by the desktop and
//! the browser apps: [`values`] holds [`LightingValues`] and [`opening`] holds the pure
//! opening rules. Both are re-exported here.

pub mod opening;
pub mod values;

pub use opening::{
    Decision, Lookup, Note, NoteKind, Plan, answer_is_current, decide, first_time_for,
    lookup_from_row, note_text,
};
pub use values::{
    BROWSER_HDR_PREFIX, DEFAULT_HEAD_SHADOW_DEG, DEFAULT_SURFACE_GLARE, EXPOSURE_RANGE,
    FORMAT_VERSION, LightingValues, PITCH_RANGE_RAD, clamp_camera_pan, clamp_head_shadow_deg,
    clamp_surface_glare, clamp_tray_reflection,
};

/// The lighting a design was last shown under.
///
/// The library does not know what the settings mean: `settings_json` is text the
/// application writes and reads back, so the lighting model can change without a
/// database migration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignLighting {
    /// The name of the lighting preset the settings came from.
    pub preset_name: String,
    /// The lighting settings, as text the application understands.
    pub settings_json: String,
    /// When the choice was stored, in Unix seconds.
    pub updated_at: i64,
}
