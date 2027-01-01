//! A color picked with the L*C*h editor reaches the material editor's save: its solved rows
//! and the nearest legacy triple, stored as a Fantasy color recipe, save on a brand-new
//! material that has no stored record to keep a color from.

use pleochroma_cut_core::material::ColorMode;
use pleochroma_editor::material_editor::{CUSTOM_KEEP_COLOR_INDEX, prefill, resolve_material_save};

#[test]
fn a_picked_color_with_its_recipe_saves_on_a_new_material() {
    let mut form = prefill(None).form;
    form.name = "Picked Garnet".to_owned();
    let triple = [0.9, 1.4, 0.7];
    form.color_recipe_json = ColorMode::fantasy(triple)
        .try_to_json()
        .expect("a fantasy recipe serialises");
    form.color_index = CUSTOM_KEEP_COLOR_INDEX;
    form.body_bands = Some(vec![[520.0, 60.0, 0.35]]);
    let resolved = resolve_material_save(&form, None).expect("the picked color saves");
    assert_eq!(resolved.record.absorption_rgb, triple);
    assert!(
        resolved.record.absorption_bands_json.is_some(),
        "the solved rows are stored"
    );
    assert!(
        resolved.record.color_recipe_json.is_some(),
        "the color recipe is stored"
    );

    let mut broken = form;
    broken.color_recipe_json = String::new();
    assert!(
        resolve_material_save(&broken, None).is_err(),
        "the keep swatch without a recipe and without a stored record cannot save"
    );
}
