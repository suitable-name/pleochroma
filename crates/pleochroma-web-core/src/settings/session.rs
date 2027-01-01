//! What `localStorage` keeps between sessions: the settings payload and the auto-solve budget.

use super::{RenderSettings, WebPreferences};
use crate::scene::MachineSpec;
use pleochroma::optics::raytracer::camera::FACE_UP_PITCH;
use serde::{Deserialize, Serialize};

/// The desktop's default auto-solve budget in milliseconds
/// (`DEFAULT_EDITOR_AUTO_SOLVE_BUDGET_MS`).
pub const DEFAULT_AUTO_SOLVE_BUDGET_MS: u32 = 300;

/// The five budgets the dock's auto-solve combo offers, in combo order: `0` is "Off", then
/// 150 ms, 300 ms, 1 s and 3 s (the desktop's `editor_command_bar.slint`).
pub const AUTO_SOLVE_BUDGETS_MS: [u32; 5] = [0, 150, 300, 1000, 3000];

/// The largest auto-solve budget a stored payload may carry.
const AUTO_SOLVE_BUDGET_CAP_MS: u32 = 60_000;

/// The combo index of `budget_ms`: its position in [`AUTO_SOLVE_BUDGETS_MS`], or the
/// last entry (3 s) for a budget that is not one of the five -- the desktop's rule.
#[must_use]
pub fn auto_solve_budget_index(budget_ms: u32) -> usize {
    AUTO_SOLVE_BUDGETS_MS
        .iter()
        .position(|&b| b == budget_ms)
        .unwrap_or(AUTO_SOLVE_BUDGETS_MS.len() - 1)
}

/// What `localStorage["pleochroma.settings.v1"]` holds.
///
/// `design_name` and `design_unsaved` are legacy fields: a current build keeps them per tab
/// ([`crate::tab_state::TabState`]) and writes them here empty, but still reads them from an
/// older payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionPayload {
    /// The render and view settings.
    pub render: RenderSettings,
    /// The design's recorded `.asc` name (`None` for a design never saved).
    pub design_name: Option<String>,
    /// Whether the design had unsaved changes.
    pub design_unsaved: bool,
    /// The dock's auto-solve budget in milliseconds, `0` for off
    /// ([`AUTO_SOLVE_BUDGETS_MS`]). A payload from an older build has none and takes
    /// [`DEFAULT_AUTO_SOLVE_BUDGET_MS`].
    pub auto_solve_budget_ms: u32,
    /// The settings migrations this record has been through ([`CURRENT_SETTINGS_VERSION`]
    /// once [`Self::migrated`] ran). A record without the field reads `0`, and so does
    /// [`Self::default`]: both mean not migrated yet.
    pub settings_version: u32,
    /// The choices of the Preferences dialog; a payload without them reads
    /// [`WebPreferences::default`].
    #[serde(default)]
    pub preferences: WebPreferences,
    /// The Faceting Machine preference; a payload without it loads the plain machine.
    #[serde(default)]
    pub faceting_machine: MachineSpec,
}

/// The settings version a current build writes.
///
/// `1`: GPU rendering is switched on once for every stored record, after which the stored
/// value is the user's. `2`: a camera pitch at a stop of the orbit drag of an earlier record
/// is read as the pole on its side, once.
pub const CURRENT_SETTINGS_VERSION: u32 = 2;

/// Where the orbit drag stopped on a page that wrote a record below version 2, radians.
const LEGACY_DRAG_STOP: f32 = 1.48;

/// The pitch of a record below version 2: exactly a stop of that page's orbit drag is the
/// pole on its side, every other value stays.
///
/// Only for [`SessionPayload::migrated`], behind its version check: the value alone does not
/// say that a drag wrote it.
const fn pole_for_legacy_stop(pitch: f32) -> f32 {
    if pitch.to_bits() == LEGACY_DRAG_STOP.to_bits() {
        FACE_UP_PITCH
    } else if pitch.to_bits() == (-LEGACY_DRAG_STOP).to_bits() {
        -FACE_UP_PITCH
    } else {
        pitch
    }
}

impl Default for SessionPayload {
    fn default() -> Self {
        Self {
            render: RenderSettings::default(),
            design_name: None,
            design_unsaved: false,
            auto_solve_budget_ms: DEFAULT_AUTO_SOLVE_BUDGET_MS,
            settings_version: 0,
            preferences: WebPreferences::default(),
            faceting_machine: MachineSpec::default(),
        }
    }
}

/// `machine` rebuilt through `pleochroma_editor::surface_finish::machine::machine_from_values`:
/// a non-finite number, a lap without a radius or a sweep that runs backwards falls back to the
/// default for that part, so a hand-edited payload never reaches the tracer.
#[must_use]
pub(super) fn sanitize_machine(machine: MachineSpec) -> MachineSpec {
    let machine = pleochroma_editor::surface_finish::machine::machine_from_values(
        machine.arm_offset_deg,
        machine.lap_radius_mm,
        machine.mast_distance_mm,
        machine.sweep_inner_mm,
        machine.sweep_outer_mm,
    );
    MachineSpec::from_machine(&machine)
}

impl SessionPayload {
    /// Runs the one-time migrations a stored record has not been through, and marks it as
    /// current: a record below version 1 gets `gpu_enabled = true`, and then a record below
    /// version 2 whose camera pitch is exactly 1.48 or -1.48 rad gets the table-up or
    /// table-down pitch. A record at the current version (or from a newer build) is returned
    /// unchanged, so a user who switched the GPU off afterwards stays off, a later pitch of
    /// 1.48 rad stays, and calling this again changes nothing.
    #[must_use]
    pub fn migrated(mut self) -> Self {
        if self.settings_version < 1 {
            self.render.gpu_enabled = true;
        }
        if self.settings_version < 2 {
            self.render.camera_pitch = pole_for_legacy_stop(self.render.camera_pitch);
        }
        self.settings_version = self.settings_version.max(CURRENT_SETTINGS_VERSION);
        self
    }

    /// The stored auto-solve budget, capped so a hand-edited payload cannot make the
    /// dock's threshold absurd.
    #[must_use]
    pub fn auto_solve_budget(&self) -> u32 {
        self.auto_solve_budget_ms.min(AUTO_SOLVE_BUDGET_CAP_MS)
    }

    /// Parses a stored payload (the render settings stay unsanitised; see
    /// [`RenderSettings::sanitized`]). The Faceting Machine is rebuilt on load through
    /// `pleochroma_editor::surface_finish::machine::machine_from_values`, so a hand-edited
    /// value falls back per part.
    ///
    /// # Errors
    ///
    /// The JSON parser's message.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let mut payload: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        payload.faceting_machine = sanitize_machine(payload.faceting_machine);
        Ok(payload)
    }

    /// The JSON to store.
    ///
    /// # Errors
    ///
    /// The serializer's message (in practice unreachable for these types).
    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| e.to_string())
    }
}
