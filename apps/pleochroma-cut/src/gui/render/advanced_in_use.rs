//! The "Some advanced settings are in use" note of the Render tab.
//!
//! Simple mode hides the render settings most designs never touch: the catalogue preview size,
//! samples, renderer and backdrop, the motion-preview scale, the live and local compute choices,
//! the switch that lets this machine share a final-picture render, the Ray-Traced smoothing and
//! Fire, and a ray-bounce cap of the Custom quality. (The live transfer
//! is set per remote in the Remote coordinator dialog.) A hidden control keeps its value and
//! still applies, so while Simple mode is on the tab says so when any of them is off its
//! default ("Switch to Advanced to see them"), rather than leaving a render slower, or a
//! remote unused, for a reason nobody can see.
//!
//! The decision is [`HiddenRenderSettings::in_use`], a pure comparison with the built-in
//! defaults (the ones "Reset this tab" puts back, `settings::model::reset_tab`). The tab asks
//! for it through the pure callback `SettingsModel.advanced_in_use`, which
//! [`setup_advanced_in_use_callback`] answers. The tests keep the defaults equal to the
//! persisted ones (`AppSettings::default()`), so a changed default cannot leave the note wrong.

use crate::{HiddenRenderValues, MainWindow, SettingsModel, settings::model::QualityPreset};
use slint::ComponentHandle;

/// What the controls Simple mode hides hold, as the dialog sends them: slider values and pill
/// indices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HiddenRenderSettings {
    /// Catalogue preview thumbnail size in pixels.
    pub preview_size: i32,
    /// Catalogue preview samples per pixel.
    pub preview_spp: i32,
    /// Motion-preview pill: 0 off, 1 half, 2 quarter.
    pub motion_preview_index: i32,
    /// Live Compute pill: 0 local only, 1 remote only, 2 local plus remote.
    pub live_compute_index: i32,
    /// Whether this machine renders a share of a final-picture export.
    pub contribute_to_final_picture: bool,
    /// Local Compute pill: 0 CPU, 1 CPU and GPU, 2 GPU only.
    pub local_compute_index: i32,
    /// Max Ray Bounces pill: index 0 to 5 for 4, 8, 12, 24, 64 and 128 bounces.
    pub bounce_index: i32,
    /// Live View Quality tile; it only says whether the bounce cap is the cutter's own.
    pub quality_preset_index: i32,
    /// Ray-Traced rays per pixel.
    pub ray_taps: i32,
    /// Whether the Ray-Traced view shows Fire.
    pub ray_fire: bool,
    /// Library picture renderer: 0 Path-Traced, 1 Ray-Traced.
    pub thumbnail_renderer_index: i32,
    /// Library picture backdrop index.
    pub thumbnail_backdrop_index: i32,
}

impl HiddenRenderSettings {
    /// The values the Render & Output tab's "Reset this tab" puts back.
    pub const DEFAULT: Self = Self {
        preview_size: 160,
        preview_spp: 256,
        motion_preview_index: 0,
        live_compute_index: 2,
        contribute_to_final_picture: true,
        local_compute_index: 1,
        bounce_index: 2,
        quality_preset_index: QualityPreset::Balanced.index(),
        ray_taps: 8,
        ray_fire: true,
        thumbnail_renderer_index: 0,
        thumbnail_backdrop_index: 1,
    };

    /// Whether any hidden setting is off its default. The Draft, Balanced and High tiles are
    /// offered in Simple, so their bounce caps are no hidden value: the cap counts only under
    /// Custom.
    #[must_use]
    pub fn in_use(&self) -> bool {
        let custom_bounces = self.quality_preset_index == QualityPreset::Custom.index()
            && self.bounce_index != Self::DEFAULT.bounce_index;
        let rest = Self {
            quality_preset_index: Self::DEFAULT.quality_preset_index,
            bounce_index: Self::DEFAULT.bounce_index,
            ..*self
        };
        custom_bounces || rest != Self::DEFAULT
    }
}

impl From<HiddenRenderValues> for HiddenRenderSettings {
    fn from(values: HiddenRenderValues) -> Self {
        Self {
            preview_size: values.preview_size,
            preview_spp: values.preview_spp,
            motion_preview_index: values.motion_preview_index,
            live_compute_index: values.live_compute_index,
            contribute_to_final_picture: values.contribute_to_final_picture,
            local_compute_index: values.local_compute_index,
            bounce_index: values.bounce_index,
            quality_preset_index: values.quality_preset_index,
            ray_taps: values.ray_taps,
            ray_fire: values.ray_fire,
            thumbnail_renderer_index: values.thumbnail_renderer_index,
            thumbnail_backdrop_index: values.thumbnail_backdrop_index,
        }
    }
}

/// Answers `SettingsModel.advanced_in_use`, the pure callback behind the dialog's note.
pub(in crate::gui) fn setup_advanced_in_use_callback(ui: &MainWindow) {
    ui.global::<SettingsModel>()
        .on_advanced_in_use(|values| HiddenRenderSettings::from(values).in_use());
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_ui_units::on_ui_thread;
    use crate::{
        gui::{
            local_compute_target_from_index, local_preview_scale_from_index,
            remote::live_compute_target_from_index,
        },
        // The ray-bounce caps of the pill ladder, by pill index: the one Rust copy, which
        // every picker (`bounces_picker.slint` and the others) reads through Slint.
        settings::model::{AppSettings, BOUNCE_LADDER, QualityPreset},
    };

    const DEFAULT: HiddenRenderSettings = HiddenRenderSettings::DEFAULT;

    #[test]
    fn the_default_settings_are_not_advanced() {
        assert!(!DEFAULT.in_use());
    }

    #[test]
    fn every_hidden_setting_off_its_default_counts_as_in_use() {
        let changed = [
            HiddenRenderSettings {
                preview_size: 224,
                ..DEFAULT
            },
            HiddenRenderSettings {
                preview_spp: 512,
                ..DEFAULT
            },
            HiddenRenderSettings {
                motion_preview_index: 1,
                ..DEFAULT
            },
            HiddenRenderSettings {
                live_compute_index: 0,
                ..DEFAULT
            },
            HiddenRenderSettings {
                contribute_to_final_picture: false,
                ..DEFAULT
            },
            HiddenRenderSettings {
                local_compute_index: 2,
                ..DEFAULT
            },
            HiddenRenderSettings {
                ray_taps: 1,
                ..DEFAULT
            },
            HiddenRenderSettings {
                ray_fire: false,
                ..DEFAULT
            },
            HiddenRenderSettings {
                thumbnail_renderer_index: 1,
                ..DEFAULT
            },
            HiddenRenderSettings {
                thumbnail_backdrop_index: 0,
                ..DEFAULT
            },
        ];
        for quality_preset_index in 0..=3 {
            for one in changed {
                let settings = HiddenRenderSettings {
                    quality_preset_index,
                    bounce_index: 2,
                    ..one
                };
                assert!(settings.in_use(), "{settings:?}");
            }
            let preset_alone = HiddenRenderSettings {
                quality_preset_index,
                ..DEFAULT
            };
            assert!(!preset_alone.in_use(), "{preset_alone:?}");
        }
    }

    /// The quality tiles are offered in Simple mode, so what they set is not hidden.
    #[test]
    fn a_quality_tile_of_the_simple_interface_is_not_advanced() {
        for preset in [
            QualityPreset::Draft,
            QualityPreset::Balanced,
            QualityPreset::High,
        ] {
            let mut settings = AppSettings::default();
            settings.select_quality_preset(preset);
            let bounce_index = BOUNCE_LADDER
                .iter()
                .position(|&cap| cap == settings.max_bounces)
                .and_then(|index| i32::try_from(index).ok())
                .expect("the tile's cap is on the ladder");
            let sent = HiddenRenderSettings {
                quality_preset_index: preset.index(),
                bounce_index,
                ..DEFAULT
            };
            assert!(!sent.in_use(), "{sent:?}");
        }
        for (bounce_index, expected) in [(2, false), (3, true), (-1, true)] {
            let custom = HiddenRenderSettings {
                quality_preset_index: QualityPreset::Custom.index(),
                bounce_index,
                ..DEFAULT
            };
            assert_eq!(custom.in_use(), expected, "{custom:?}");
        }
    }

    #[test]
    fn the_note_stays_hidden_after_a_tile() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            setup_advanced_in_use_callback(&ui);
            let model = ui.global::<SettingsModel>();
            let after_tile = |quality_preset_index| HiddenRenderValues {
                preview_size: 160,
                preview_spp: 256,
                motion_preview_index: 0,
                live_compute_index: 2,
                contribute_to_final_picture: true,
                local_compute_index: 1,
                bounce_index: 3,
                quality_preset_index,
                ray_taps: 8,
                ray_fire: true,
                thumbnail_renderer_index: 0,
                thumbnail_backdrop_index: 1,
            };
            assert!(!model.invoke_advanced_in_use(after_tile(2)));
            assert!(model.invoke_advanced_in_use(after_tile(3)));
        });
    }

    #[test]
    fn the_four_values_of_the_render_tab_count() {
        for (settings, expected) in [
            (
                HiddenRenderSettings {
                    ray_taps: 16,
                    ..DEFAULT
                },
                true,
            ),
            (
                HiddenRenderSettings {
                    ray_fire: false,
                    ..DEFAULT
                },
                true,
            ),
            (
                HiddenRenderSettings {
                    thumbnail_renderer_index: 1,
                    ..DEFAULT
                },
                true,
            ),
            (
                HiddenRenderSettings {
                    thumbnail_backdrop_index: 2,
                    ..DEFAULT
                },
                true,
            ),
            (DEFAULT, false),
        ] {
            assert_eq!(settings.in_use(), expected, "{settings:?}");
        }
    }

    /// The defaults must be what a fresh install holds, or the note would show on every start
    /// (or never).
    #[test]
    fn the_default_values_are_the_persisted_defaults() {
        let persisted = AppSettings::default();
        assert_eq!(
            u32::try_from(DEFAULT.preview_size).ok(),
            Some(persisted.preview_size)
        );
        assert_eq!(
            u32::try_from(DEFAULT.preview_spp).ok(),
            Some(persisted.preview_spp)
        );
        assert_eq!(
            local_preview_scale_from_index(DEFAULT.motion_preview_index),
            persisted.local_preview_scale
        );
        assert_eq!(
            live_compute_target_from_index(DEFAULT.live_compute_index),
            persisted.live_compute_target
        );
        assert_eq!(
            local_compute_target_from_index(DEFAULT.local_compute_index),
            persisted.local_compute_target
        );
        assert_eq!(
            DEFAULT.contribute_to_final_picture,
            persisted.remote_flags.contribute_to_final_picture
        );
        let bounces = usize::try_from(DEFAULT.bounce_index)
            .ok()
            .and_then(|index| BOUNCE_LADDER.get(index));
        assert_eq!(bounces, Some(&persisted.max_bounces));
        assert_eq!(DEFAULT.ray_taps, i32::from(persisted.ray_trace.live_taps));
        assert_eq!(DEFAULT.ray_fire, persisted.ray_trace.fire);
        assert_eq!(
            DEFAULT.thumbnail_renderer_index,
            i32::from(persisted.thumbnail_renderer.index())
        );
        assert_eq!(
            DEFAULT.thumbnail_backdrop_index,
            persisted.thumbnail_backdrop.index()
        );
        assert_eq!(
            DEFAULT.quality_preset_index,
            persisted.quality_preset.index()
        );
    }

    /// The dialog sends the pill's index, not the cap: six pills, rising.
    #[test]
    fn the_bounce_ladder_has_the_six_caps_the_dialog_draws() {
        assert_eq!(BOUNCE_LADDER.len(), 6);
        assert!(BOUNCE_LADDER.windows(2).all(|pair| pair[0] < pair[1]));
    }
}
