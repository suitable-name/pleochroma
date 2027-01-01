//! [`SettingsFile`]: the full on-disk document, plus its lighting-preset CRUD.

use super::{
    app_settings::AppSettings,
    lighting_preset::{LightingPreset, PresetFlags, built_in_presets},
};
use crate::settings::preset_identity::{is_shipped, legacy_identity, new_identity};
use pleochroma_cut_core::rough_plan::locate::RigProfile;
use serde::{Deserialize, Serialize};

/// The full on-disk document: current settings plus the lighting-preset library and the
/// camera rigs of the Rough planner's "Locate inclusion from photos".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SettingsFile {
    /// Application settings. A document without the table belongs to somebody who already
    /// uses the program.
    #[serde(default = "AppSettings::of_existing_install")]
    pub settings: AppSettings,
    /// Lighting presets.
    pub presets: Vec<LightingPreset>,
    /// The named camera rigs (views, refractive indices, calibration). An additive section:
    /// a settings file without it has none and still loads, and a file without
    /// rigs is written without the section's entries.
    pub rig_profiles: Vec<RigProfile>,
}

impl Default for SettingsFile {
    fn default() -> Self {
        Self {
            settings: AppSettings::default(),
            presets: built_in_presets(),
            rig_profiles: Vec::new(),
        }
    }
}

/// What [`SettingsFile::save_user_preset`] does when a saved lighting of the name exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Existing {
    /// Save nothing and say that the name is taken.
    Ask,
    /// Replace the look of the saved lighting of that name.
    Replace,
}

/// What a save did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveDone {
    /// The lighting is a new entry of the list.
    Added,
    /// An entry of that name got the new look.
    Replaced,
}

/// Why a lighting was not saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveRefused {
    /// A saved lighting of the name exists and the save asked first.
    NameTaken,
    /// The name cannot be used; the sentence says why.
    Invalid(String),
}

impl SettingsFile {
    /// Adds any built-in preset missing from `self.presets` (matched by name), and refreshes
    /// an already-present one whose `built_in` flag is `true` from the current
    /// [`built_in_presets`] table. The refresh keeps a stored built-in from holding stale
    /// values after the table changes. After loading, only a shipped lighting carries the
    /// mark (see `settle_built_in_marks`), so every record with the mark is refreshed.
    ///
    /// Every field is refreshed except `export_usable`, the one per-install choice on a
    /// built-in (see [`PresetFlags::export_usable`]). A user preset (`built_in: false`),
    /// or one renamed away from every built-in name, is never touched: only an exact name
    /// match against a `built_in: true` entry refreshes. Idempotent.
    pub fn ensure_built_in_presets(&mut self) {
        for builtin in built_in_presets() {
            if let Some(existing) = self.presets.iter_mut().find(|p| p.name == builtin.name) {
                if existing.flags.built_in {
                    let export_usable = existing.flags.export_usable;
                    *existing = LightingPreset {
                        flags: PresetFlags {
                            export_usable,
                            ..builtin.flags
                        },
                        ..builtin
                    };
                }
            } else {
                self.presets.push(builtin);
            }
        }
    }

    /// Takes the built-in mark from every preset the program does not ship: the name decides,
    /// not the mark of a file alone.
    pub(in crate::settings) fn settle_built_in_marks(&mut self) {
        for preset in &mut self.presets {
            preset.flags.built_in = is_shipped(&preset.name, preset.flags.built_in);
        }
    }

    /// The index of the first preset whose trimmed name is `name`.
    #[must_use]
    pub(super) fn position_of_name(&self, name: &str) -> Option<usize> {
        self.presets
            .iter()
            .position(|preset| preset.name.trim() == name)
    }

    /// Saves `preset` under its trimmed name. A free name adds an entry. A name that is
    /// taken by a user entry is replaced only with [`Existing::Replace`]; the entry then
    /// keeps its place, its key and its export mark, which belong to the entry and not to
    /// the look.
    ///
    /// # Errors
    ///
    /// [`SaveRefused::NameTaken`] when the name is taken and `existing` is
    /// [`Existing::Ask`]; [`SaveRefused::Invalid`] for an empty name or the name of a
    /// built-in lighting. Nothing changes then.
    pub fn save_user_preset(
        &mut self,
        mut preset: LightingPreset,
        existing: Existing,
    ) -> Result<SaveDone, SaveRefused> {
        let name = preset.name.trim().to_owned();
        if name.is_empty() {
            return Err(SaveRefused::Invalid("Type a name first.".to_string()));
        }
        preset.name = name;
        let found = self.position_of_name(&preset.name);
        let Some(index) = found else {
            preset.settings_identity = Some(new_identity());
            self.presets.push(preset);
            return Ok(SaveDone::Added);
        };
        if self.presets[index].flags.built_in {
            return Err(SaveRefused::Invalid(format!(
                "'{}' is a built-in lighting. Choose another name.",
                preset.name
            )));
        }
        if existing == Existing::Ask {
            return Err(SaveRefused::NameTaken);
        }
        let previous = &mut self.presets[index];
        preset.settings_identity = previous.settings_identity.take().or_else(|| {
            (previous.name != preset.name).then(|| legacy_identity(&previous.name))
        });
        preset.flags.export_usable = previous.flags.export_usable;
        *previous = preset;
        Ok(SaveDone::Replaced)
    }

    /// The first preset whose trimmed name equals the trimmed `name`.
    #[must_use]
    pub fn preset_named(&self, name: &str) -> Option<&LightingPreset> {
        let name = name.trim();
        self.presets.iter().find(|preset| preset.name.trim() == name)
    }

    /// The index of the preset whose [`LightingPreset::key`] is `id`.
    fn preset_index_by_id(&self, id: &str) -> Result<usize, String> {
        self.presets
            .iter()
            .position(|preset| preset.key() == id)
            .ok_or_else(|| "That saved lighting no longer exists.".to_string())
    }

    /// The preset with key `id`.
    #[must_use]
    pub fn preset_by_id(&self, id: &str) -> Option<&LightingPreset> {
        self.preset_index_by_id(id)
            .ok()
            .map(|index| &self.presets[index])
    }

    /// Renames the user's lighting with key `id`. Refused for a shipped lighting, an empty
    /// name and a name that is taken. The key stays, so other windows and an open menu still
    /// find it.
    ///
    /// # Errors
    ///
    /// The sentence that says why nothing was renamed.
    pub fn rename_preset_by_id(&mut self, id: &str, new_name: &str) -> Result<(), String> {
        let index = self.preset_index_by_id(id)?;
        let old_name = self.presets[index].name.clone();
        let new_name = new_name.trim();
        if new_name.is_empty() {
            return Err("Preset name cannot be empty.".to_string());
        }
        if self
            .position_of_name(new_name)
            .is_some_and(|existing| existing != index)
        {
            return Err(format!("A preset named '{new_name}' already exists."));
        }
        let preset = &mut self.presets[index];
        if preset.flags.built_in {
            return Err(format!(
                "'{old_name}' is a built-in preset and cannot be renamed."
            ));
        }
        if preset.name != new_name {
            preset
                .settings_identity
                .get_or_insert_with(|| legacy_identity(&preset.name));
            new_name.clone_into(&mut preset.name);
        }
        Ok(())
    }

    /// Sets whether the export dialog offers the lighting with key `id`. Allowed for a shipped
    /// lighting too: its name and look are protected, the choice is the user's.
    ///
    /// # Errors
    ///
    /// The sentence that says that the lighting no longer exists.
    pub fn set_preset_export_usable_by_id(&mut self, id: &str, usable: bool) -> Result<(), String> {
        let index = self.preset_index_by_id(id)?;
        self.presets[index].flags.export_usable = usable;
        Ok(())
    }

    /// Deletes the user's lighting with key `id`. Refused for a shipped lighting.
    ///
    /// # Errors
    ///
    /// The sentence that says why nothing was deleted.
    pub fn delete_preset_by_id(&mut self, id: &str) -> Result<(), String> {
        let index = self.preset_index_by_id(id)?;
        if self.presets[index].flags.built_in {
            return Err(format!(
                "'{}' is a built-in preset and cannot be deleted.",
                self.presets[index].name
            ));
        }
        self.presets.remove(index);
        Ok(())
    }
}

#[cfg(test)]
pub(in crate::settings) mod tests {
    use super::*;
    use crate::settings::model::LightingValues;

    /// A user's lighting called `name` with the default look and no camera pose.
    #[must_use]
    pub(in crate::settings) fn user_preset(name: &str) -> LightingPreset {
        LightingPreset::from_values(name, &LightingValues::default(), PresetFlags::USER)
    }

    /// How many stored keys differ between the two records, or stand in one of them only.
    #[must_use]
    pub(in crate::settings) fn differing_keys(a: &LightingPreset, b: &LightingPreset) -> usize {
        let table = |preset: &LightingPreset| match toml::Value::try_from(preset) {
            Ok(toml::Value::Table(table)) => table,
            other => panic!("a lighting is a table, not {other:?}"),
        };
        let (a, b) = (table(a), table(b));
        let changed = a
            .iter()
            .filter(|(key, value)| b.get(key.as_str()) != Some(*value))
            .count();
        changed + b.keys().filter(|key| !a.contains_key(key.as_str())).count()
    }

    impl SettingsFile {
        /// The key of the lighting called `name`.
        #[must_use]
        pub fn key_of(&self, name: &str) -> String {
            self.find_preset(name)
                .map_or_else(|| panic!("no lighting named {name:?}"), LightingPreset::key)
        }

        /// Looks up a lighting preset by name; the model tests' read accessor.
        #[must_use]
        pub fn find_preset(&self, name: &str) -> Option<&LightingPreset> {
            self.presets.iter().find(|p| p.name == name)
        }
    }

    /// A stored "Dramatic Spotlight" with the old White tray comes back Black on load, while a
    /// user preset keeps its own tray.
    #[test]
    fn ensure_built_in_presets_brings_the_dramatic_spotlight_tray_to_old_files() {
        let mut old = built_in_presets()
            .into_iter()
            .find(|p| p.name == "Dramatic Spotlight")
            .expect("the Dramatic Spotlight built-in exists");
        old.backdrop = crate::settings::model::Backdrop::White;
        let mut mine = old.clone();
        mine.name = "My Spotlight".to_string();
        mine.flags.built_in = false;
        let mut file = SettingsFile {
            settings: AppSettings::default(),
            presets: vec![old, mine],
            rig_profiles: Vec::new(),
        };
        file.ensure_built_in_presets();
        assert_eq!(
            file.find_preset("Dramatic Spotlight").map(|p| p.backdrop),
            Some(crate::settings::model::Backdrop::Black)
        );
        assert_eq!(
            file.find_preset("My Spotlight").map(|p| p.backdrop),
            Some(crate::settings::model::Backdrop::White)
        );
    }

    /// A file holding the built-in view at the pitch 1.48 gets the table-up view
    /// by the replacement of built-in views. A view the cutter stored under the same name, views
    /// at the stop and next to it with both signs, and the live camera keep their bits through
    /// two loads and saves.
    #[test]
    fn only_the_built_in_view_moves_to_table_up() {
        use crate::settings::store::{load_with_outcome, save};
        use pleochroma::optics::raytracer::Camera;
        use std::f32::consts::FRAC_PI_2;

        let stop = 1.48_f32;
        let pitches: Vec<f32> = [
            stop,
            f32::from_bits(stop.to_bits() - 1),
            f32::from_bits(stop.to_bits() + 1),
        ]
        .into_iter()
        .flat_map(|pitch| [pitch, -pitch])
        .collect();
        let expected: Vec<u32> = pitches.iter().map(|pitch| pitch.to_bits()).collect();
        let folder = tempfile::tempdir().expect("a folder");
        for (index, &live) in pitches.iter().enumerate() {
            let mut file = SettingsFile::default();
            file.settings.camera_pitch = live;
            let at = file
                .presets
                .iter()
                .position(|preset| preset.name == "Grading tray")
                .expect("the built-in view");
            file.presets[at].camera_pitch = Some(stop);
            for (k, &pitch) in pitches.iter().enumerate() {
                let mut view = file.presets[at].clone();
                view.name = if k == 0 {
                    "Grading tray".to_string()
                } else {
                    format!("View {k}")
                };
                view.settings_identity = None;
                view.flags.built_in = false;
                view.camera_pitch = Some(pitch);
                file.presets.push(view);
            }
            let path = folder.path().join(format!("settings_{index}.toml"));
            save(&path, &file).expect("saved");
            for round in 0..2 {
                let loaded = load_with_outcome(&path).0;
                let built_in = loaded
                    .presets
                    .iter()
                    .find(|preset| preset.flags.built_in && preset.name == "Grading tray")
                    .expect("the built-in view stays");
                let pitch = built_in.camera_pitch.expect("it carries a camera");
                assert_eq!(pitch.to_bits(), FRAC_PI_2.to_bits(), "round {round}");
                let camera = Camera::new(0.0, pitch, 2.4, 40.0).expect("a valid camera");
                let [x, y, z] = camera.forward.to_array();
                assert!(x.abs() < 1e-6 && (y + 1.0).abs() < 1e-6 && z.abs() < 1e-6);
                let kept: Vec<u32> = loaded
                    .presets
                    .iter()
                    .filter(|preset| !preset.flags.built_in)
                    .filter_map(|preset| preset.camera_pitch.map(f32::to_bits))
                    .collect();
                assert_eq!(kept, expected, "round {round}");
                assert_eq!(loaded.settings.camera_pitch.to_bits(), live.to_bits());
                save(&path, &loaded).expect("saved again");
            }
        }
    }

    #[test]
    fn ensure_built_in_presets_adds_a_missing_one() {
        let mut file = SettingsFile {
            settings: AppSettings::default(),
            presets: Vec::new(),
            rig_profiles: Vec::new(),
        };
        file.ensure_built_in_presets();
        assert_eq!(file.presets.len(), built_in_presets().len());
    }

    /// A built-in preset whose stored definition differs from the current one picks up the
    /// current definition on load, while keeping the per-install `export_usable` choice.
    #[test]
    fn ensure_built_in_presets_refreshes_a_stale_built_in_but_keeps_export_usable() {
        let current = built_in_presets()
            .into_iter()
            .next()
            .expect("at least one built-in preset exists");
        let mut stale = current.clone();
        stale.light_yaw_deg = 999.0; // deliberately wrong -- simulates a since-changed value
        stale.flags.export_usable = true; // the one user customization to preserve

        let mut file = SettingsFile {
            settings: AppSettings::default(),
            presets: vec![stale],
            rig_profiles: Vec::new(),
        };
        file.ensure_built_in_presets();

        let refreshed = file
            .find_preset(&current.name)
            .expect("the built-in is still present under its own name");
        assert_eq!(refreshed.light_yaw_deg, current.light_yaw_deg);
        assert!(
            refreshed.flags.export_usable,
            "export_usable must survive the refresh"
        );
    }

    /// A stored "Presentation" that is only a lighting mood (without the shadow, the
    /// reflection or the product shot) comes back as the product shot on load, keeping its
    /// `export_usable` choice, while a user preset of its own keeps its values.
    #[test]
    fn ensure_built_in_presets_turns_a_stored_presentation_into_the_product_shot() {
        let mut old = built_in_presets()
            .into_iter()
            .find(|p| p.name == "Presentation")
            .expect("the Presentation built-in exists");
        old.shadow_flags.stone_shadow = false;
        old.tray_reflection = 0.0;
        old.flags.product_shot = false;
        old.flags.export_usable = true;
        let mut mine = old.clone();
        mine.name = "My Presentation".to_string();
        mine.flags.built_in = false;
        let mut file = SettingsFile {
            settings: AppSettings::default(),
            presets: vec![old, mine],
            rig_profiles: Vec::new(),
        };
        file.ensure_built_in_presets();
        let refreshed = file
            .find_preset("Presentation")
            .expect("the built-in is still there");
        assert!(refreshed.flags.product_shot);
        assert!(refreshed.shadow_flags.stone_shadow);
        assert_eq!(
            refreshed.tray_reflection.to_bits(),
            crate::settings::model::PRESENTATION_TRAY_REFLECTION.to_bits()
        );
        assert!(
            refreshed.flags.export_usable,
            "the per-install choice survives"
        );
        let mine = file
            .find_preset("My Presentation")
            .expect("the user preset is untouched");
        assert!(!mine.flags.product_shot && !mine.shadow_flags.stone_shadow);
        assert_eq!(mine.tray_reflection.to_bits(), 0);
    }

    /// A settings file without the rig section still loads, with no rigs.
    #[test]
    fn a_settings_file_without_rig_profiles_loads_with_none() {
        let parsed: SettingsFile = toml::from_str("[settings]\nexposure = 1.1\n").expect("parse");
        assert_eq!(parsed.rig_profiles.len(), 0);
    }

    /// A rig with an uncalibrated and a calibrated profile survives the TOML round trip, and the
    /// rest of the document is untouched by the rig section.
    #[test]
    fn rig_profiles_round_trip_through_toml() {
        use pleochroma_cut_core::rough_plan::locate::{Projection, RigProfile};

        let views = RigProfile::side_layout(
            150.0,
            30.0,
            Projection::Pinhole { focal_px: 4000.0 },
            [4000, 3000],
        );
        let mut ortho = RigProfile::new("Macro rig", views.clone(), 1.54);
        ortho.surround_n = 1.33;
        let mut file = SettingsFile::default();
        file.settings.exposure = 1.5;
        file.rig_profiles = vec![RigProfile::new("Bench", views, 1.76), ortho];

        let text = toml::to_string_pretty(&file).expect("serialize");
        let parsed: SettingsFile = toml::from_str(&text).expect("deserialize");
        assert_eq!(parsed, file);
        assert_eq!(parsed.rig_profiles.len(), 2);
        assert_eq!(parsed.rig_profiles[0].views.len(), 8);
    }

    /// A user preset (`built_in: false`) is never overwritten, even under a built-in's name.
    /// `save_user_preset` refuses to create such a collision; this guards the refresh path.
    #[test]
    fn ensure_built_in_presets_never_touches_a_same_named_user_preset() {
        let current = built_in_presets()
            .into_iter()
            .next()
            .expect("at least one built-in preset exists");
        let mut user_owned = current.clone();
        user_owned.flags.built_in = false;
        user_owned.light_yaw_deg = 42.0;

        let mut file = SettingsFile {
            settings: AppSettings::default(),
            presets: vec![user_owned],
            rig_profiles: Vec::new(),
        };
        file.ensure_built_in_presets();

        let unchanged = file
            .find_preset(&current.name)
            .expect("the user preset is still present");
        assert_eq!(unchanged.light_yaw_deg, 42.0);
        assert!(!unchanged.flags.built_in);
    }
}
