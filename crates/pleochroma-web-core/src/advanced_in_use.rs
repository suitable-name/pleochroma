//! Whether the browser's render settings hold a value that its Simple interface hides.
//!
//! The Render Settings panel keeps the controls most designs never touch behind
//! `GuideModel.shows-advanced()`: the Head Shadow and Surface Glare rows, Anti-Aliasing,
//! Fire, Bounces, GPU Rendering, Test GPU and Forget GPU Test Result. A hidden control
//! keeps its value and still applies, so [`render`] says when one of its settings is off
//! the built-in default; the panel then shows the Advanced note.

use crate::settings::RenderSettings;

/// Whether any render setting the Simple interface hides differs from the defaults
/// (`RenderSettings::default()`).
///
/// The fields are the ones behind the parked controls: `head_shadow_deg`,
/// `surface_glare`, `ray_taps`, `ray_fire`, `max_bounces` and `gpu_enabled`.
#[must_use]
pub fn render(settings: &RenderSettings) -> bool {
    let defaults = RenderSettings::default();
    settings.head_shadow_deg != defaults.head_shadow_deg
        || settings.surface_glare != defaults.surface_glare
        || settings.ray_taps != defaults.ray_taps
        || settings.light.ray_fire != defaults.light.ray_fire
        || settings.max_bounces != defaults.max_bounces
        || settings.gpu_enabled != defaults.gpu_enabled
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::LightSwitches;

    #[test]
    fn the_default_render_settings_show_no_advanced_note() {
        assert!(!render(&RenderSettings::default()));
    }

    #[test]
    fn a_changed_bounce_count_counts_as_advanced() {
        let defaults = RenderSettings::default();
        let changed = RenderSettings {
            max_bounces: defaults.max_bounces + 1,
            ..defaults
        };
        assert!(render(&changed));
    }

    #[test]
    fn every_parked_render_setting_off_its_default_counts_as_advanced() {
        let defaults = RenderSettings::default();
        let hidden = [
            (
                "head shadow",
                RenderSettings {
                    head_shadow_deg: 8.0,
                    ..defaults.clone()
                },
            ),
            (
                "surface glare",
                RenderSettings {
                    surface_glare: 0.5,
                    ..defaults.clone()
                },
            ),
            (
                "anti-aliasing taps",
                RenderSettings {
                    ray_taps: 8,
                    ..defaults.clone()
                },
            ),
            (
                "fire",
                RenderSettings {
                    light: LightSwitches {
                        ray_fire: false,
                        ..LightSwitches::default()
                    },
                    ..defaults.clone()
                },
            ),
            (
                "bounces",
                RenderSettings {
                    max_bounces: defaults.max_bounces + 4,
                    ..defaults.clone()
                },
            ),
            (
                "GPU rendering",
                RenderSettings {
                    gpu_enabled: false,
                    ..defaults
                },
            ),
        ];
        for (name, settings) in hidden {
            assert!(render(&settings), "{name}");
        }
    }

    #[test]
    fn a_setting_the_simple_interface_keeps_does_not_count_as_advanced() {
        let defaults = RenderSettings::default();
        let exposure = RenderSettings {
            exposure: defaults.exposure + 0.5,
            engine: 1,
            ..defaults
        };
        assert!(!render(&exposure));
    }
}
