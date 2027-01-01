//! Which lighting presets this build offers: two of them are offered only with the
//! `physical-color` feature ([`PHYSICS_COLOR_UI`]).
//!
//! The data layer still knows every preset (a scene, a job or a design file may name one of
//! those two), so the gate sits where a preset enters the desktop app from outside the combo box:
//! the settings file, a saved lighting preset, a design's own lighting and the combo's index.
//! A render job is not among them: it is rendered under the lighting it stores.
//! A preset of the feature reaching a build without it falls back to the editor default rig
//! ([`DEFAULT_LIGHTING_RIG`]), never an error.

use pleochroma::optics::LightingPreset;

use crate::{gui::optics::physics_state::PHYSICS_COLOR_UI, settings::model::DEFAULT_LIGHTING_RIG};

/// `preset` itself, or the editor default rig when only the feature offers it and `uv_offered`
/// is false.
#[must_use]
pub fn gate_preset(preset: LightingPreset, uv_offered: bool) -> LightingPreset {
    // The presets of the feature are the two UV lamps.
    if uv_offered || !preset.is_uv_lamp() {
        preset
    } else {
        LightingPreset::from_label(DEFAULT_LIGHTING_RIG)
    }
}

/// [`gate_preset`] for this build ([`PHYSICS_COLOR_UI`]).
#[must_use]
pub fn offered(preset: LightingPreset) -> LightingPreset {
    gate_preset(preset, PHYSICS_COLOR_UI)
}

/// The preset a stored label names in this build: `LightingPreset::from_label`, gated.
#[must_use]
pub fn offered_from_label(label: &str) -> LightingPreset {
    offered(LightingPreset::from_label(label))
}

/// The preset the combo's index names in this build: `LightingPreset::from_index`, gated.
#[must_use]
pub fn offered_from_index(index: i32) -> LightingPreset {
    offered(LightingPreset::from_index(index))
}

/// The rig menu / gallery group of `preset`: 0 lit model, 1 studio, 2 analysis, 3 UV. Feeds
/// `LightingRigRow.group`.
#[must_use]
pub const fn rig_group(preset: LightingPreset) -> i32 {
    match preset {
        LightingPreset::LightTent
        | LightingPreset::IsoHemisphere
        | LightingPreset::WhiteTray
        | LightingPreset::ShopLights
        | LightingPreset::WindowDaylight
        | LightingPreset::DaylightDome
        | LightingPreset::DaylightSun => 0,
        LightingPreset::Daylight
        | LightingPreset::Incandescent
        | LightingPreset::IlluminantA
        | LightingPreset::RingLights
        | LightingPreset::DarkSpotlight => 1,
        LightingPreset::Aset => 2,
        LightingPreset::UvLamp365 | LightingPreset::UvLamp395 => 3,
    }
}

/// The presets this build lists, in `LightingPreset::ALL` order: every one, minus the two of the
/// `physical-color` feature when `uv_offered` is false.
#[must_use]
pub fn offered_presets(uv_offered: bool) -> Vec<LightingPreset> {
    LightingPreset::ALL
        .iter()
        .copied()
        .filter(|preset| uv_offered || !preset.is_uv_lamp())
        .collect()
}

/// One line about `preset` for the rig card. Feeds `LightingRigRow.blurb`.
#[must_use]
pub const fn rig_blurb(preset: LightingPreset) -> &'static str {
    match preset {
        LightingPreset::LightTent => "Soft light, black cards",
        LightingPreset::IsoHemisphere => "Even D65 dome with a head shadow",
        LightingPreset::WhiteTray => "Lit from below, like a light table",
        LightingPreset::ShopLights => "Bright walls plus pinpoint spots",
        LightingPreset::WindowDaylight => "One soft window in a dim room",
        LightingPreset::DaylightDome => "Clear sky all around, no sun",
        LightingPreset::DaylightSun => "Clear sky with a small bright sun",
        LightingPreset::Daylight => "D65 daylight with pinpoint lights",
        LightingPreset::Incandescent => "Warm 3200 K bulbs",
        LightingPreset::IlluminantA => "Illuminant A, 2856 K, for color change",
        LightingPreset::RingLights => "Ring lights at 5000 K, as in studio photos",
        LightingPreset::DarkSpotlight => "One hard spot in a dark room",
        LightingPreset::Aset => "Colored by exit angle to show light return",
        LightingPreset::UvLamp365 => "365 nm ultraviolet lamp, dark room",
        LightingPreset::UvLamp395 => "395 nm ultraviolet lamp, dark room",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rig list the Lighting tab shows is built from the preset table in
    /// `LightingPreset::ALL` order, the presets of the `physical-color` feature (last) only when
    /// offered.
    #[test]
    fn the_rig_list_is_one_table_in_all_order_with_the_uv_lamps_last_and_optional() {
        let all = offered_presets(true);
        assert_eq!(all, LightingPreset::ALL.to_vec());
        let visible = offered_presets(false);
        assert_eq!(visible.len(), LightingPreset::ALL.len() - 2);
        assert!(visible.iter().all(|preset| !preset.is_uv_lamp()));
        assert!(
            visible.iter().zip(&all).all(|(a, b)| a == b),
            "the two lamps are the tail"
        );
    }

    #[test]
    fn rig_tables_cover_every_preset_in_all_order() {
        let groups: Vec<i32> = LightingPreset::ALL.iter().map(|p| rig_group(*p)).collect();
        assert_eq!(groups.len(), LightingPreset::ALL.len());
        assert!(groups.iter().all(|g| (0..=3).contains(g)));
        assert!(
            groups.windows(2).all(|w| w[0] <= w[1]),
            "groups are contiguous"
        );
        for preset in LightingPreset::ALL {
            assert_eq!(rig_group(preset) == 3, preset.is_uv_lamp());
            assert_ne!(rig_blurb(preset), "");
        }
    }

    /// The rigs under STUDIO are the ones without a sky, which the Lighting tab says of them.
    #[test]
    fn the_studio_group_is_the_rigs_without_a_sky() {
        use pleochroma::optics::raytracer::LightingModel;
        for preset in LightingPreset::ALL {
            if rig_group(preset) != 3 {
                let studio = preset.model() == LightingModel::Studio;
                assert_eq!(rig_group(preset) == 1, studio, "{preset:?}");
            }
        }
    }

    #[test]
    fn uv_lamps_fall_back_to_the_default_rig_without_the_feature() {
        let default = LightingPreset::from_label(DEFAULT_LIGHTING_RIG);
        assert_eq!(gate_preset(LightingPreset::UvLamp365, false), default);
        assert_eq!(gate_preset(LightingPreset::UvLamp395, false), default);
        assert!(!default.is_uv_lamp());
    }

    #[test]
    fn uv_lamps_are_kept_with_the_feature() {
        assert_eq!(
            gate_preset(LightingPreset::UvLamp365, true),
            LightingPreset::UvLamp365
        );
        assert_eq!(
            gate_preset(LightingPreset::UvLamp395, true),
            LightingPreset::UvLamp395
        );
    }

    #[test]
    fn visible_light_presets_are_never_changed() {
        for preset in LightingPreset::ALL {
            if !preset.is_uv_lamp() {
                assert_eq!(gate_preset(preset, false), preset);
                assert_eq!(gate_preset(preset, true), preset);
            }
        }
    }

    #[test]
    fn stored_labels_and_indices_follow_the_build() {
        let uv_label = LightingPreset::UvLamp365.label();
        let uv_index = LightingPreset::UvLamp395.index();
        let default = LightingPreset::from_label(DEFAULT_LIGHTING_RIG);
        let expect = |uv: LightingPreset| if PHYSICS_COLOR_UI { uv } else { default };
        assert_eq!(
            offered_from_label(uv_label),
            expect(LightingPreset::UvLamp365)
        );
        assert_eq!(
            offered_from_index(uv_index),
            expect(LightingPreset::UvLamp395)
        );
        assert_eq!(offered_from_index(9999), LightingPreset::from_index(9999));
    }
}
