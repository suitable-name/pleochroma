//! Rust-side defaults, reset functions and the one-shot stone-effects migration of the
//! look tabs of the side panel (Stone / Lighting & Environment / Render & Output).
//!
//! The panels' "Reset this tab" buttons call [`reset_tab`] (through a callback) instead of
//! assigning literals in Slint, so there is exactly one place that knows the defaults: the
//! `Default` impls of the settings structs.

use super::{
    app_settings::AppSettings,
    lighting_values::{LightingValues, write_lighting_into},
    output_settings::OutputSettings,
};
use pleochroma_cut_core::StoneRenderEffects;

/// The three look tabs of the side panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParameterTab {
    /// Stone: the per-design render effects (material and geometry are undoable design
    /// edits and are never touched by a reset).
    Stone,
    /// Lighting & Environment: rig, light, exposure, backdrop, glare, head shadow, stone shadow,
    /// tray reflection, HDR map.
    Lighting,
    /// Render & Output: live quality, compute, output defaults, thumbnails.
    RenderOutput,
}

impl ParameterTab {
    /// The tab at Slint index `0`, `1` or `2`; `None` for any other number.
    #[must_use]
    pub const fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Stone),
            1 => Some(Self::Lighting),
            2 => Some(Self::RenderOutput),
            _ => None,
        }
    }

    /// Inverse of [`Self::from_index`].
    #[cfg(test)]
    #[must_use]
    pub const fn index(self) -> i32 {
        match self {
            Self::Stone => 0,
            Self::Lighting => 1,
            Self::RenderOutput => 2,
        }
    }
}

/// The built-in defaults of the Stone tab's per-design effects: everything off.
#[must_use]
pub fn default_stone_effects() -> StoneRenderEffects {
    StoneRenderEffects::default()
}

/// The app-level stone values an older settings file may carry. See
/// [`AppSettings::legacy_stone_defaults`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LegacyStoneDefaults {
    /// The app-level effects, as the design's own type.
    pub effects: StoneRenderEffects,
    /// The app-level stone width in millimetres, `None` when off (`0.0`).
    pub stone_width_mm: Option<f64>,
}

impl AppSettings {
    /// The app-level stone effects and width, when there is something to carry over: the
    /// migration has not run yet (`stone_flags.migrated_stone_effects` is `false`) and at least
    /// one legacy value is off its default. `None` otherwise.
    ///
    /// The caller applies them ONCE, as the starting values of the first design that is
    /// opened with no `[render_effects]` table and no girdle width (an undoable
    /// `Edit::SetRenderEffects` / `Edit::SetGirdleDiameterMm`), then calls
    /// [`Self::mark_stone_effects_migrated`]. The legacy fields stay in the file untouched and
    /// are not read for rendering.
    #[must_use]
    pub fn legacy_stone_defaults(&self) -> Option<LegacyStoneDefaults> {
        if self.stone_flags.migrated_stone_effects {
            return None;
        }
        let effects = StoneRenderEffects::from_render_values(pleochroma_cut_core::RenderValues {
            inclusion_sigma_s: self.inclusion_sigma_s,
            c_axis_override_enabled: self.stone_flags.c_axis_override_enabled,
            c_axis_tilt_deg: self.c_axis_tilt_deg,
            c_axis_azimuth_deg: self.c_axis_azimuth_deg,
            c_axis_second_azimuth_deg: None,
            girdle_frosted: self.stone_flags.girdle_frosted,
            edge_rounding_radius: self.edge_rounding_radius,
        });
        let width = f64::from(self.stone_width_mm);
        let stone_width_mm = (width.is_finite() && width > 0.0).then_some(width);
        (!effects.is_default() || stone_width_mm.is_some()).then_some(LegacyStoneDefaults {
            effects,
            stone_width_mm,
        })
    }

    /// Records that the legacy stone values were consumed (or that there was nothing to
    /// carry over): [`Self::legacy_stone_defaults`] returns `None` from now on.
    pub const fn mark_stone_effects_migrated(&mut self) {
        self.stone_flags.migrated_stone_effects = true;
    }

    /// Resets the Render & Output tab to the built-in defaults: live quality, the local
    /// preview, the compute targets, the denoise toggle, the output defaults and the
    /// library thumbnail values. The remote endpoint and the transfer settings that belong
    /// to it are never touched.
    pub fn reset_render_output_tab(&mut self) {
        let d = Self::default();
        self.ray_trace = d.ray_trace;
        self.target_samples = d.target_samples;
        self.render_width = d.render_width;
        self.render_height = d.render_height;
        self.max_bounces = d.max_bounces;
        self.quality_preset = d.quality_preset;
        self.custom_quality = d.custom_quality;
        self.local_preview_scale = d.local_preview_scale;
        self.live_compute_target = d.live_compute_target;
        self.local_compute_target = d.local_compute_target;
        self.tilt_video_compute_target = d.tilt_video_compute_target;
        self.remote_flags.contribute_to_final_picture = d.remote_flags.contribute_to_final_picture;
        self.lighting_flags.denoise_enabled = d.lighting_flags.denoise_enabled;
        self.preview_size = d.preview_size;
        self.thumbnail_renderer = d.thumbnail_renderer;
        self.thumbnail_backdrop = d.thumbnail_backdrop;
        self.preview_spp = d.preview_spp;
        self.export_filename_template = d.export_filename_template;
        self.output = OutputSettings::default();
    }

    /// Resets the Lighting & Environment tab to the built-in defaults: the rig, the light
    /// direction, exposure, backdrop, surface glare, head shadow, Stone Shadow, Tray
    /// Reflection and the HDR map (cleared, so the studio rig comes back), and stands the stone
    /// as designed (the Stone Pose, which sits on this tab). The camera pose is not lighting
    /// and is not touched. The caller sets the live Stone Pose to `StonePose::IDENTITY` too.
    pub fn reset_lighting_tab(&mut self) {
        write_lighting_into(&LightingValues::default(), self);
        self.stone_pose = [0.0, 0.0, 0.0];
    }
}

/// Resets one tab of the settings. Returns the per-design effects the caller must apply to
/// the open design for the Stone tab (as an undoable `Edit::SetRenderEffects`); `None` for
/// the two tabs that live entirely in the settings file.
#[must_use]
pub fn reset_tab(settings: &mut AppSettings, tab: ParameterTab) -> Option<StoneRenderEffects> {
    match tab {
        ParameterTab::Stone => Some(default_stone_effects()),
        ParameterTab::Lighting => {
            settings.reset_lighting_tab();
            None
        }
        ParameterTab::RenderOutput => {
            settings.reset_render_output_tab();
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::model::{
        SettingsFile, TiltVideoCompute, lighting_values_from_app_settings,
    };

    #[test]
    fn an_old_file_with_default_stone_values_has_nothing_to_migrate() {
        let parsed: SettingsFile = toml::from_str("[settings]\nexposure = 1.2\n").expect("parse");
        assert!(!parsed.settings.stone_flags.migrated_stone_effects);
        assert_eq!(parsed.settings.legacy_stone_defaults(), None);
    }

    #[test]
    fn an_old_file_with_stone_values_offers_them_once() {
        let text =
            "[settings]\ninclusion_sigma_s = 0.5\ngirdle_frosted = true\nstone_width_mm = 7.5\n";
        let mut parsed: SettingsFile = toml::from_str(text).expect("parse");
        let legacy = parsed.settings.legacy_stone_defaults().expect("offered");
        assert!(legacy.effects.girdle_frosted);
        assert_eq!(legacy.effects.inclusion_sigma_s.to_bits(), 0.5f64.to_bits());
        assert_eq!(legacy.stone_width_mm, Some(7.5));
        parsed.settings.mark_stone_effects_migrated();
        assert_eq!(parsed.settings.legacy_stone_defaults(), None);
        // The legacy fields stay in the file untouched.
        assert!(parsed.settings.stone_flags.girdle_frosted);
    }

    #[test]
    fn a_new_install_has_nothing_to_migrate() {
        assert!(AppSettings::default().stone_flags.migrated_stone_effects);
        assert_eq!(AppSettings::default().legacy_stone_defaults(), None);
    }

    /// A settings file without the dock, output or migration keys: each reads its documented
    /// default.
    #[test]
    fn an_old_file_without_the_dock_output_or_migration_keys_loads_the_defaults() {
        let parsed: SettingsFile =
            toml::from_str("[settings]\ntarget_samples = 64\nexposure = 1.5\n").expect("parse");
        let s = parsed.settings;
        assert_eq!(s.target_samples, 64);
        assert!(
            !s.layout_flags.design_panel_folded,
            "the panel starts expanded"
        );
        assert_eq!(s.design_panel_tab, 0, "on the Tiers tab");
        assert_eq!(s.output, OutputSettings::default());
        assert!(
            !s.stone_flags.migrated_stone_effects,
            "an old file still has values to offer"
        );
    }

    /// What the dock and the output defaults write comes back as written.
    #[test]
    fn the_dock_state_and_the_output_defaults_survive_a_round_trip() {
        let mut settings = AppSettings {
            design_panel_tab: 2,
            ..AppSettings::default()
        };
        settings.layout_flags.design_panel_folded = true;
        settings.output.still.sample_exponent = 12;
        settings.output.still.bounces = 64;
        settings.output.tilt_video.filename_template = "mine_{design}".to_string();
        let file = SettingsFile {
            settings,
            ..SettingsFile::default()
        };
        let text = toml::to_string_pretty(&file).expect("serializes");
        let back: SettingsFile = toml::from_str(&text).expect("parses");
        assert!(back.settings.layout_flags.design_panel_folded);
        assert_eq!(back.settings.design_panel_tab, 2);
        assert_eq!(back.settings.output, file.settings.output);
        assert!(back.settings.stone_flags.migrated_stone_effects);
    }

    #[test]
    fn the_tab_indices_round_trip_and_anything_else_is_no_tab() {
        for tab in [
            ParameterTab::Stone,
            ParameterTab::Lighting,
            ParameterTab::RenderOutput,
        ] {
            assert_eq!(ParameterTab::from_index(tab.index()), Some(tab));
        }
        for index in [-1, 3, i32::MIN, i32::MAX] {
            assert_eq!(ParameterTab::from_index(index), None, "{index}");
        }
    }

    /// The Stone tab's "defaults" are the `Default` of the design's effects, and they are the
    /// very values the app-level settings default to, so a reset and a fresh install agree.
    #[test]
    fn the_stone_defaults_are_the_default_impl_and_the_settings_defaults() {
        assert_eq!(default_stone_effects(), StoneRenderEffects::default());
        assert!(default_stone_effects().is_default());
        let d = AppSettings::default();
        assert!(
            StoneRenderEffects::from_render_values(pleochroma_cut_core::RenderValues {
                inclusion_sigma_s: d.inclusion_sigma_s,
                c_axis_override_enabled: d.stone_flags.c_axis_override_enabled,
                c_axis_tilt_deg: d.c_axis_tilt_deg,
                c_axis_azimuth_deg: d.c_axis_azimuth_deg,
                c_axis_second_azimuth_deg: None,
                girdle_frosted: d.stone_flags.girdle_frosted,
                edge_rounding_radius: d.edge_rounding_radius,
            })
            .is_default()
        );
    }

    #[test]
    fn resetting_the_stone_tab_hands_back_the_default_effects_and_changes_no_setting() {
        let mut s = AppSettings {
            inclusion_sigma_s: 0.5,
            stone_width_mm: 9.0,
            exposure: 2.0,
            ..AppSettings::default()
        };
        s.stone_flags.girdle_frosted = true;
        let before = s.clone();
        assert_eq!(
            reset_tab(&mut s, ParameterTab::Stone),
            Some(default_stone_effects())
        );
        assert_eq!(s, before, "the effects live in the design, not here");
    }

    /// Every field the Render & Output tab owns goes back to what `Default` says, and nothing
    /// else (not the lighting, the camera, the material or the dock) moves.
    #[test]
    fn resetting_the_render_tab_equals_the_default_for_every_field_it_owns() {
        use crate::settings::model::{LiveComputeTarget, LocalComputeTarget, LocalPreviewScale};
        let mut s = AppSettings {
            target_samples: 8,
            render_width: 320,
            render_height: 200,
            max_bounces: 4,
            ..Default::default()
        };
        s.note_quality_edit();
        s.local_preview_scale = LocalPreviewScale::Half;
        s.live_compute_target = LiveComputeTarget::LocalOnly;
        s.local_compute_target = LocalComputeTarget::Cpu;
        s.tilt_video_compute_target = TiltVideoCompute::Local;
        s.remote_flags.contribute_to_final_picture = !s.remote_flags.contribute_to_final_picture;
        s.lighting_flags.denoise_enabled = !s.lighting_flags.denoise_enabled;
        s.preview_size = 96;
        s.preview_spp = 32;
        s.export_filename_template = "mine".to_string();
        s.output.still.sample_exponent = 3;
        s.output.still.compute = TiltVideoCompute::Local;
        s.output.tilt_video.filename_template = "mine".to_string();
        // Not this tab's.
        s.exposure = 3.0;
        s.selected_material = "Ruby".to_string();
        s.camera_yaw = 0.9;
        s.design_panel_tab = 2;

        assert!(reset_tab(&mut s, ParameterTab::RenderOutput).is_none());
        let expected = AppSettings {
            exposure: 3.0,
            selected_material: "Ruby".to_string(),
            camera_yaw: 0.9,
            design_panel_tab: 2,
            ..AppSettings::default()
        };
        assert_eq!(s, expected);
    }

    /// The same for the Lighting & Environment tab: the whole look (a loaded HDR map included)
    /// goes back to `LightingValues::default()`, and the camera pose is not lighting.
    #[test]
    fn resetting_the_lighting_tab_equals_the_default_look_and_touches_nothing_else() {
        use crate::settings::model::Backdrop;
        let mut s = AppSettings {
            lighting_rig: "Incandescent (3200K)".to_string(),
            light_yaw_deg: 10.0,
            light_pitch_deg: 30.0,
            exposure: 2.0,
            surface_glare: 0.5,
            backdrop: Backdrop::White,
            head_shadow_deg: 0.0,
            tray_reflection: 0.5,
            env_map_path: "C:/env/a.hdr".to_string(),
            camera_yaw: 0.9,
            target_samples: 8,
            ..AppSettings::default()
        };
        s.lighting_flags.stone_shadow = true;

        assert!(reset_tab(&mut s, ParameterTab::Lighting).is_none());
        assert_eq!(
            lighting_values_from_app_settings(&s),
            LightingValues::default()
        );
        assert_eq!(s.env_map_path, "", "the HDR map is dropped");
        let expected = AppSettings {
            camera_yaw: 0.9,
            target_samples: 8,
            ..AppSettings::default()
        };
        assert_eq!(s, expected);
    }

    /// The Lighting tab's reset stands the stone as designed and leaves the camera alone.
    #[test]
    fn resetting_the_lighting_tab_clears_the_stone_pose_and_keeps_the_camera() {
        let mut s = AppSettings {
            stone_pose: [90.0, 30.0, 10.0],
            camera_yaw: 0.9,
            ..AppSettings::default()
        };
        assert!(reset_tab(&mut s, ParameterTab::Lighting).is_none());
        assert_eq!(s.stone_pose, [0.0, 0.0, 0.0]);
        assert_eq!(s.camera_yaw.to_bits(), 0.9f32.to_bits());
        let mut render = AppSettings {
            stone_pose: [90.0, 30.0, 10.0],
            ..AppSettings::default()
        };
        assert!(reset_tab(&mut render, ParameterTab::RenderOutput).is_none());
        assert_eq!(render.stone_pose, [90.0, 30.0, 10.0]);
    }

    #[test]
    fn resetting_a_tab_restores_its_defaults_and_nothing_else() {
        let mut s = AppSettings {
            target_samples: 8,
            exposure: 3.0,
            light_yaw_deg: 10.0,
            ..AppSettings::default()
        };
        assert!(reset_tab(&mut s, ParameterTab::RenderOutput).is_none());
        assert_eq!(s.target_samples, AppSettings::default().target_samples);
        assert_eq!(s.exposure.to_bits(), 3.0f32.to_bits(), "lighting untouched");
        assert!(reset_tab(&mut s, ParameterTab::Lighting).is_none());
        assert_eq!(
            s.exposure.to_bits(),
            AppSettings::default().exposure.to_bits()
        );
        assert_eq!(
            s.light_yaw_deg.to_bits(),
            AppSettings::default().light_yaw_deg.to_bits()
        );
        assert_eq!(
            reset_tab(&mut s, ParameterTab::Stone),
            Some(StoneRenderEffects::default())
        );
    }
}
