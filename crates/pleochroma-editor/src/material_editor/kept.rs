//! The color behind the "Keep" swatch, and what choosing a swatch does to a form.
//!
//! "Keep" stands for one complete color, the last one without a swatch of its own, so choosing
//! it after another swatch puts that color back whole: the recipe text and the rows.

use pleochroma_cut_core::material::{ColorMode, RayBandRows};

use super::{
    form::{CUSTOM_KEEP_COLOR_INDEX, MaterialForm, absorption_rgb_for_color_index},
    text::KeptFrom,
};

/// The color fields of a form behind the "Keep" swatch, and where they come from.
#[derive(Debug, Clone, PartialEq)]
pub struct KeptColorFields {
    /// Where the color comes from.
    pub from: KeptFrom,
    color_recipe_json: String,
    body_bands: Option<Vec<[f32; 3]>>,
    body_rays: Option<RayBandRows>,
}

impl KeptColorFields {
    /// The color `form` holds now, when no swatch stands for it: the keep index is chosen or it
    /// has rows. Else `None`.
    #[must_use]
    pub fn of(form: &MaterialForm, from: KeptFrom) -> Option<Self> {
        (form.color_index == CUSTOM_KEEP_COLOR_INDEX
            || form.body_bands.is_some()
            || form.body_rays.is_some())
        .then(|| Self {
            from,
            color_recipe_json: form.color_recipe_json.clone(),
            body_bands: form.body_bands.clone(),
            body_rays: form.body_rays.clone(),
        })
    }
}

/// A swatch or a template's color was chosen.
///
/// `index` becomes the form's, rows go and a stored recipe switches to the swatch's color;
/// "Keep" puts `kept` back whole. `false`: "Keep" without a kept color, nothing changes.
pub fn pick_swatch(form: &mut MaterialForm, index: i32, kept: Option<&KeptColorFields>) -> bool {
    if index == CUSTOM_KEEP_COLOR_INDEX {
        let Some(kept) = kept else {
            return false;
        };
        form.color_index = index;
        form.color_recipe_json.clone_from(&kept.color_recipe_json);
        form.body_bands.clone_from(&kept.body_bands);
        form.body_rays.clone_from(&kept.body_rays);
        return true;
    }
    form.color_index = index;
    form.body_bands = None;
    form.body_rays = None;
    if let Some(mut mode) = ColorMode::from_json(form.color_recipe_json.trim()) {
        mode.set_fantasy_rgb(absorption_rgb_for_color_index(index));
        mode.switch_to_fantasy();
        if let Ok(json) = mode.try_to_json() {
            form.color_recipe_json = json;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use pleochroma_cut_core::material::absorption_bands_to_json;

    use super::*;
    use crate::material_editor::{LibraryMaterialRecord, prefill, resolve_material_save};

    fn stored() -> LibraryMaterialRecord {
        let bands = vec![[460.0, 45.0, 0.25], [540.0, 45.0, 0.1]];
        LibraryMaterialRecord {
            name: "Custom Stone".to_string(),
            refractive_index: 1.768,
            dispersion: 0.018,
            birefringence: -0.008,
            absorption_rgb: [0.4, 0.5, 0.6],
            crystal_system: Some("Trigonal".to_string()),
            optical_character: Some("UniaxialNegative".to_string()),
            absorption_bands_json: absorption_bands_to_json(&bands),
            color_recipe_json: ColorMode::fantasy([0.4, 0.5, 0.6]).try_to_json().ok(),
            ..LibraryMaterialRecord::default()
        }
    }

    #[test]
    fn keep_restores_the_forms_whole_color() {
        let stored = stored();
        let opened = prefill(Some(&stored)).form;
        let kept = KeptColorFields::of(&opened, KeptFrom::Saved);
        assert!(kept.is_some());

        let mut form = opened.clone();
        assert!(pick_swatch(&mut form, 1, kept.as_ref()));
        assert_eq!(form.color_index, 1);
        assert_eq!((&form.body_bands, &form.body_rays), (&None, &None));
        let mode = ColorMode::from_json(&form.color_recipe_json).expect("a recipe");
        assert_eq!(mode.fantasy_rgb, absorption_rgb_for_color_index(1));
        let preset = resolve_material_save(&form, Some(&stored)).expect("the swatch saves");
        assert_eq!(preset.record.absorption_bands_json, None);

        assert!(pick_swatch(
            &mut form,
            CUSTOM_KEEP_COLOR_INDEX,
            kept.as_ref()
        ));
        assert_eq!(form, opened, "all four color fields are back");
        let restored = resolve_material_save(&form, Some(&stored)).expect("the kept color saves");
        assert_eq!(restored.record.absorption_rgb, stored.absorption_rgb);
        assert_eq!(
            restored.record.absorption_bands_json,
            stored.absorption_bands_json
        );

        let mut blank = prefill(None).form;
        let index = blank.color_index;
        assert_eq!(KeptColorFields::of(&blank, KeptFrom::Saved), None);
        assert!(!pick_swatch(&mut blank, CUSTOM_KEEP_COLOR_INDEX, None));
        assert_eq!(blank.color_index, index);

        blank.color_recipe_json = "{".to_string();
        assert!(pick_swatch(&mut blank, 2, None));
        assert_eq!(blank.color_index, 2);
        assert_eq!(blank.color_recipe_json, "{");
    }
}
