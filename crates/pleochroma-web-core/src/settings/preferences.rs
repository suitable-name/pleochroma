//! The browser's Preferences, stored inside [`SessionPayload`](super::SessionPayload). A field
//! a stored payload lacks reads its default.

use pleochroma_editor::{guide::Interface, preferences::normalize_ui_scale_percent};
use serde::{Deserialize, Deserializer, Serialize};

/// The Preferences dialog's choices. Every field has a default, so a payload written before
/// a field existed still loads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WebPreferences {
    /// Whether the Snap pill in the Solid tab's toolbar is off; the Preferences dialog's
    /// "Snap Angle and Depth When Dragging" switch is its opposite.
    pub snap_off: bool,
    /// Which interface the page shows: the Simple | Advanced pill in the header and the
    /// Preferences dialog's Interface section both switch it. Written as `"simple"` or
    /// `"advanced"`; anything else reads as Simple.
    #[serde(with = "interface_text")]
    pub interface: Interface,
    /// Whether the Solid tab's drag handles are drawn and grabbed larger: the Preferences
    /// dialog's "Larger Handles" switch under Direct Manipulation.
    pub large_handles: bool,
    /// The interface scale: `0` is Automatic; otherwise one of
    /// `pleochroma_editor::preferences::UI_SCALE_CHOICES`. A stored value that is not one of
    /// the choices reads as Automatic.
    #[serde(deserialize_with = "deserialize_ui_scale_percent")]
    pub ui_scale_percent: u16,
    /// Whether the page is drawn in the high-contrast palette (near-black surfaces, white
    /// text and bright accents, the kit `Theme.high-contrast`): the Preferences dialog's
    /// "High Contrast" switch under Appearance.
    pub high_contrast: bool,
}

impl WebPreferences {
    /// The defaults: snapping is on, so `snap_off` is off; the interface is Simple; the
    /// handles are the normal size, so `large_handles` is off; the interface scale is
    /// Automatic; the high-contrast palette is off.
    pub const DEFAULT: Self = Self {
        snap_off: false,
        interface: Interface::Simple,
        large_handles: false,
        ui_scale_percent: 0,
        high_contrast: false,
    };

    /// Stores `mode` as the interface choice; returns whether it changed.
    pub fn set_interface(&mut self, mode: Interface) -> bool {
        let changed = self.interface != mode;
        self.interface = mode;
        changed
    }

    /// Stores `percent` as the interface scale through
    /// `pleochroma_editor::preferences::normalize_ui_scale_percent`; returns whether it
    /// changed. `0` is Automatic.
    pub fn set_ui_scale_percent(&mut self, percent: u16) -> bool {
        let normalized = normalize_ui_scale_percent(i64::from(percent));
        let changed = self.ui_scale_percent != normalized;
        self.ui_scale_percent = normalized;
        changed
    }
}

/// `serde` hook for [`WebPreferences::ui_scale_percent`]: reads a stored number through
/// `normalize_ui_scale_percent`; anything that is not an offered percentage (a string, a
/// float or an unlisted number) reads as Automatic (`0`), so a hand-edited payload never
/// fails the whole settings file.
///
/// # Errors
///
/// Fails only when the value is not valid JSON.
fn deserialize_ui_scale_percent<'de, D>(deserializer: D) -> Result<u16, D::Error>
where
    D: Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(normalize_ui_scale_percent(value.as_i64().unwrap_or(0)))
}

impl Default for WebPreferences {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Whether Optimize starts with "Keep the Design's Look" ticked in `mode`: yes in Simple and
/// no in Advanced.
///
/// The page applies this once at start-up; switching the interface later leaves the switch
/// where the user put it.
#[must_use]
pub const fn keep_look_default(mode: Interface) -> bool {
    matches!(mode, Interface::Simple)
}

/// `serde` hook for [`WebPreferences::interface`]: writes `"simple"` or `"advanced"`, and
/// reads Advanced only from the exact string `"advanced"`; a missing or unfamiliar value is
/// Simple.
mod interface_text {
    use pleochroma_editor::guide::Interface;
    use serde::{Deserialize, Deserializer, Serializer};
    use std::borrow::Borrow;

    /// Writes the stored word for `mode`.
    ///
    /// # Errors
    ///
    /// The serializer's message (in practice unreachable for these types).
    pub(super) fn serialize<S, T>(mode: T, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
        T: Borrow<Interface>,
    {
        serializer.serialize_str(match *mode.borrow() {
            Interface::Simple => "simple",
            Interface::Advanced => "advanced",
        })
    }

    /// Reads the stored word as an interface mode.
    ///
    /// # Errors
    ///
    /// The deserializer's message when the value is not valid JSON.
    pub(super) fn deserialize<'de, D>(deserializer: D) -> Result<Interface, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = serde_json::Value::deserialize(deserializer)?;
        Ok(match value.as_str() {
            Some("advanced") => Interface::Advanced,
            _ => Interface::Simple,
        })
    }
}
