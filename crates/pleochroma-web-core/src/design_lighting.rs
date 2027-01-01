//! A design's own lighting in the browser: the conversion between the browser's
//! [`RenderSettings`] and the shared [`LightingValues`], the backdrop pill mapping and the
//! browser's lighting rig list.
//!
//! The stored row's JSON and the rules of opening a design are
//! `pleochroma_vault::model::design_lighting`. The page's glue that reads, saves, forgets and
//! applies a design's lighting is `apps/pleochroma-web`'s `render::design_lighting`.
//!
//! The browser has no Stone Shadow or Tray Reflection, so [`values_from_settings`] writes their
//! defaults (`false` and `0.0`) and [`apply_to_settings`] ignores them. No camera pose is
//! written either.

use crate::settings::RenderSettings;
use pleochroma::optics::raytracer::LightingPreset;
use pleochroma::render_setup::Backdrop;
use pleochroma_vault::model::design_lighting::{
    BROWSER_HDR_PREFIX, FORMAT_VERSION, LightingValues,
};

/// The backdrop the panel pill value `index` names.
///
/// The Render Settings panel shows its backdrop pills in display order with the values
/// `[0, 3, 1, 2]`: index `0` is as lit, `3` black, `1` grey and `2` white; any other index is
/// white, as [`RenderSettings::sanitized`] maps it.
#[must_use]
pub const fn backdrop_of_index(index: i32) -> Backdrop {
    Backdrop::from_index(index)
}

/// The panel pill value (`RenderSettings::backdrop_index`) of `backdrop`: the inverse of
/// [`backdrop_of_index`].
#[must_use]
pub const fn backdrop_index_of(backdrop: Backdrop) -> i32 {
    backdrop.index()
}

/// The lighting fields of `settings` as the shared [`LightingValues`], with the light in
/// degrees.
///
/// `hdr_sha256` is the SHA-256 of the uploaded HDR map, when one is loaded; it is stored only
/// while `settings.light.use_hdr` lights the scene, as [`BROWSER_HDR_PREFIX`] followed by the hash.
/// No camera pose is written.
#[must_use]
pub fn values_from_settings(settings: &RenderSettings, hdr_sha256: Option<&str>) -> LightingValues {
    LightingValues {
        version: FORMAT_VERSION,
        lighting_rig: settings.lighting_preset().label().to_string(),
        light_yaw_deg: settings.light_yaw_deg,
        light_pitch_deg: settings.light_pitch_deg,
        exposure: settings.exposure,
        surface_glare: settings.surface_glare,
        backdrop: backdrop_of_index(settings.backdrop_index),
        head_shadow_deg: settings.head_shadow_deg,
        stone_shadow: false,
        tray_reflection: 0.0,
        env_map_path: hdr_sha256
            .filter(|_| settings.light.use_hdr)
            .map(|hash| format!("{BROWSER_HDR_PREFIX}{hash}")),
        env_map_yaw_deg: settings.hdr_yaw_deg,
        env_map_follows_camera: settings.light.hdr_follows_camera,
        camera_yaw: None,
        camera_pitch: None,
        camera_roll: None,
        camera_pan: None,
        stone_pose: None,
        camera_distance: None,
    }
    .sanitised()
}

/// Writes `values` into the lighting fields of `settings` and returns the hash of the browser
/// HDR map the lighting names, if it names one.
///
/// The map itself is loaded by the caller from the library's side store. `settings.light.use_hdr` is
/// set exactly when a browser map is named, so studio lighting leaves a loaded map switched
/// off. Stone Shadow and Tray Reflection have no browser control and are ignored.
#[must_use]
pub fn apply_to_settings(values: &LightingValues, settings: &mut RenderSettings) -> Option<String> {
    settings.lighting.clone_from(&values.lighting_rig);
    settings.light_yaw_deg = values.light_yaw_deg;
    settings.light_pitch_deg = values.light_pitch_deg;
    settings.exposure = values.exposure;
    settings.surface_glare = values.surface_glare;
    settings.backdrop_index = backdrop_index_of(values.backdrop);
    settings.head_shadow_deg = values.head_shadow_deg;
    settings.hdr_yaw_deg = values.env_map_yaw_deg;
    settings.light.hdr_follows_camera = values.env_map_follows_camera;
    let needed = values.env_map_path.as_deref().and_then(hdr_hash_of_path);
    settings.light.use_hdr = needed.is_some();
    needed
}

/// The hash of a browser HDR map path (`browser-hdr:<sha>`), or `None` for any other path.
fn hdr_hash_of_path(path: &str) -> Option<String> {
    path.strip_prefix(BROWSER_HDR_PREFIX)
        .filter(|hash| !hash.is_empty())
        .map(str::to_owned)
}

/// Whether the browser offers the rig stored as `label`.
///
/// A saved lighting stores the label, the list shows the title
/// ([`crate::settings::lighting_options`]). The two ultraviolet presets are not offered, so a
/// saved lighting cannot use one.
#[must_use]
pub fn known_rig(label: &str) -> bool {
    LightingPreset::ALL
        .iter()
        .any(|preset| !preset.is_uv_lamp() && preset.label() == label)
}

/// `live` with the app's normal lighting written back, for the settings payload while a
/// design's own lighting shows; `live` unchanged when no normal lighting is remembered.
#[must_use]
pub fn normal_payload_settings(
    live: &RenderSettings,
    normal: Option<&LightingValues>,
) -> RenderSettings {
    let Some(normal) = normal else {
        return live.clone();
    };
    let mut payload = live.clone();
    let _ = apply_to_settings(normal, &mut payload);
    payload
}

/// Said when a picked map waits behind a design's own lighting (the desktop's wording).
pub const MAP_LATER: &str = "The map you just loaded shows when you leave this design's lighting.";

/// What an HDR map the user picked does when it has been read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickedMap {
    /// It is the newest choice: it is shown.
    Show,
    /// It was picked before the latest design opening and no design lighting shows: it is
    /// shown, and that design's saved lighting still decides over it.
    ShowBeforeLookup,
    /// It was picked before the latest design opening and a design's lighting shows: it
    /// joins the normal lighting and waits behind the design's.
    Keep,
}

/// The order of design openings and the user's own HDR map picks. A map is read after a
/// wait (the picker, the file), and a design's saved lighting after another (the store).
#[derive(Clone, Copy, Debug, Default)]
pub struct MapOrder {
    openings: u64,
    picked_since_open: bool,
}

impl MapOrder {
    /// A design opened; returns its number.
    pub const fn design_opened(&mut self) -> u64 {
        self.openings = self.openings.wrapping_add(1);
        self.picked_since_open = false;
        self.openings
    }

    /// The number of the latest design opening, taken when the user starts picking a map.
    #[must_use]
    pub const fn mark(&self) -> u64 {
        self.openings
    }

    /// A map picked at [`Self::mark`] `asked` has been read while a design's own lighting
    /// does (`design_shows`) or does not show.
    pub const fn picked(&mut self, asked: u64, design_shows: bool) -> PickedMap {
        if asked == self.openings {
            self.picked_since_open = true;
            PickedMap::Show
        } else if design_shows {
            PickedMap::Keep
        } else {
            PickedMap::ShowBeforeLookup
        }
    }

    /// The design's saved lighting is being forgotten: a map picked from now on must not be
    /// replaced by the normal lighting that comes back.
    pub const fn restore_started(&mut self) {
        self.picked_since_open = false;
    }

    /// Whether the user picked a map since the latest opening or forget: its lighting must
    /// not replace it.
    #[must_use]
    pub const fn keeps_picked_map(&self) -> bool {
        self.picked_since_open
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A map picked before a design opened does not cover the
    /// design's lighting. Fails when such a pick is shown over it, or counts as a choice
    /// that the design's saved map must give way to.
    #[test]
    fn a_map_picked_before_a_design_opened_waits_behind_its_lighting() {
        let mut order = MapOrder::default();
        let asked = order.mark();
        order.design_opened();
        assert_eq!(order.picked(asked, true), PickedMap::Keep);
        assert!(!order.keeps_picked_map());
        assert_eq!(order.picked(asked, false), PickedMap::ShowBeforeLookup);
        assert!(!order.keeps_picked_map(), "the lookup still decides");
    }

    /// The control: a map picked after the opening is shown, the opening's saved map gives
    /// way to it, and the next opening starts afresh.
    #[test]
    fn a_map_picked_after_the_opening_is_shown_and_kept() {
        let mut order = MapOrder::default();
        order.design_opened();
        let asked = order.mark();
        assert_eq!(order.picked(asked, true), PickedMap::Show);
        assert!(order.keeps_picked_map());
        order.design_opened();
        assert!(!order.keeps_picked_map());
    }

    /// A forget starts afresh, so only a map picked after it stays. Fails
    /// when a pick made before the forget still covers the normal lighting's map.
    #[test]
    fn a_forget_gives_way_only_to_a_map_picked_after_it() {
        let mut order = MapOrder::default();
        order.design_opened();
        let asked = order.mark();
        assert_eq!(order.picked(asked, true), PickedMap::Show);
        order.restore_started();
        assert!(!order.keeps_picked_map());
        assert_eq!(order.picked(asked, true), PickedMap::Show);
        assert!(order.keeps_picked_map());
    }

    /// The browser settings become the shared lighting values and write back into settings as
    /// the same values: the Daylight rig, the light's direction, exposure and a white backdrop.
    #[test]
    fn values_round_trip_through_render_settings() {
        let live = RenderSettings {
            lighting: LightingPreset::Daylight.label().to_string(),
            light_yaw_deg: 30.0,
            light_pitch_deg: 50.0,
            exposure: 1.4,
            backdrop_index: backdrop_index_of(Backdrop::White),
            ..RenderSettings::default()
        };
        let values = values_from_settings(&live, None);
        assert_eq!(values.lighting_rig, LightingPreset::Daylight.label());
        assert_eq!(values.backdrop, Backdrop::White);
        let mut applied = RenderSettings::default();
        assert_eq!(apply_to_settings(&values, &mut applied), None);
        assert_eq!(values_from_settings(&applied, None), values);
    }

    /// An HDR map in use is named by the browser HDR prefix and its hash; applying the values
    /// asks for that hash, and a map switched off is not part of the lighting.
    #[test]
    fn an_hdr_lighting_names_its_hash_and_asks_for_it() {
        let live = RenderSettings::default();
        assert!(live.light.use_hdr);
        let values = values_from_settings(&live, Some("ab"));
        assert_eq!(values.env_map_path.as_deref(), Some("browser-hdr:ab"));
        let mut applied = RenderSettings::default();
        assert_eq!(
            apply_to_settings(&values, &mut applied).as_deref(),
            Some("ab")
        );
        assert!(applied.light.use_hdr);
        let mut off = RenderSettings::default();
        off.light.use_hdr = false;
        assert_eq!(values_from_settings(&off, Some("ab")).env_map_path, None);
    }

    /// The settings payload keeps the normal lighting while a design's own lighting shows, and
    /// is the live settings unchanged without a remembered normal lighting.
    #[test]
    fn the_payload_keeps_the_normal_lighting() {
        let normal = LightingValues {
            lighting_rig: LightingPreset::Daylight.label().to_string(),
            exposure: 1.75,
            ..LightingValues::default()
        };
        let live = RenderSettings {
            lighting: LightingPreset::RingLights.label().to_string(),
            exposure: 0.8,
            ..RenderSettings::default()
        };
        let payload = normal_payload_settings(&live, Some(&normal));
        assert_eq!(payload.lighting, normal.lighting_rig);
        assert_eq!(payload.exposure.to_bits(), 1.75f32.to_bits());
        assert_eq!(
            payload.light_yaw_deg.to_bits(),
            normal.light_yaw_deg.to_bits()
        );
        assert_eq!(normal_payload_settings(&live, None), live);
    }

    /// The panel's pill values `[0, 3, 1, 2]` (as lit, black, grey, white) map to the four
    /// backdrops and back.
    #[test]
    fn backdrop_index_maps_both_ways() {
        for (index, backdrop) in [
            (0, Backdrop::AsLit),
            (3, Backdrop::Black),
            (1, Backdrop::Grey),
            (2, Backdrop::White),
        ] {
            assert_eq!(backdrop_of_index(index), backdrop);
            assert_eq!(backdrop_index_of(backdrop), index);
        }
        for backdrop in [
            Backdrop::AsLit,
            Backdrop::Grey,
            Backdrop::White,
            Backdrop::Black,
        ] {
            assert_eq!(backdrop_of_index(backdrop_index_of(backdrop)), backdrop);
        }
    }

    /// The list shows titles; a stored lighting is known by its label.
    #[test]
    fn the_browser_lists_titles_and_knows_stored_labels() {
        let options = crate::settings::lighting_options();
        let titles: Vec<&str> = LightingPreset::ALL
            .iter()
            .filter(|preset| !preset.is_uv_lamp())
            .map(|preset| preset.title())
            .collect();
        assert_eq!(options, titles);
        assert_eq!(options.len(), 13);
        assert_eq!(options[0], "Light Tent + Black Cards");
        assert_eq!(options[7], "D65 Daylight (6500 K)");
        for preset in LightingPreset::ALL {
            assert_eq!(
                known_rig(preset.label()),
                !preset.is_uv_lamp(),
                "{}",
                preset.label()
            );
        }
        assert!(known_rig("Light tent + black cards"));
        for unknown in [
            "Light Tent + Black Cards",
            LightingPreset::UvLamp365.label(),
            "No such lighting rig",
        ] {
            assert!(!known_rig(unknown), "{unknown}");
        }
    }
}
