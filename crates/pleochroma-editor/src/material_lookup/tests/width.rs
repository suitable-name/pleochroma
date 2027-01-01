//! The shared usable-girdle filter.

use crate::material_lookup::usable_girdle_mm;

#[test]
fn the_usable_girdle_is_positive_and_finite() {
    assert_eq!(usable_girdle_mm(Some(6.5)), Some(6.5));
    assert_eq!(usable_girdle_mm(Some(0.0)), None);
    assert_eq!(usable_girdle_mm(Some(-1.0)), None);
    assert_eq!(usable_girdle_mm(Some(f64::INFINITY)), None);
    assert_eq!(usable_girdle_mm(Some(f64::NAN)), None);
    assert_eq!(usable_girdle_mm(None), None);
}

/// A stone with no girdle width renders at the renderer's default width constant.
#[test]
fn the_default_width_is_the_render_constant() {
    use crate::material_lookup::resolve_stone_material;
    use pleochroma::{
        optics::materials::GemMaterial, render_setup::PHYSICS_DEFAULT_STONE_WIDTH_MM,
    };
    use pleochroma_cut_core::material::{BuiltinMaterials, MaterialSelection};
    let selection = MaterialSelection {
        name: Some("Sapphire".to_owned()),
        ..MaterialSelection::none()
    }
    .with_body_color(Some([0.2, 0.4, 2.8]));
    let stone =
        resolve_stone_material(&selection, 1.90, &BuiltinMaterials).expect("named sapphire");
    let default_mm = f64::from(PHYSICS_DEFAULT_STONE_WIDTH_MM);
    assert_eq!(default_mm, 7.0);
    let unsized_ = stone.rendered(0.0);
    assert_eq!(
        unsized_,
        selection.apply_overrides_at_width(GemMaterial::sapphire(), default_mm)
    );
    assert_eq!(unsized_, stone.rendered(default_mm));

    // The returned material is sized when the model geometry is supplied.
    let planes = super::cube(1.0);
    let effects = pleochroma_cut_core::StoneRenderEffects::default();
    let scale = |mm| stone.rated_at(mm, &effects, &planes).absorption_path_scale;
    let path = pleochroma::render_setup::MODEL_UNIT_FACE_UP_PATH;
    assert_eq!(scale(0.0), 1.0 / path);
    assert_eq!(scale(7.0), 1.0 / path);
    assert_eq!(scale(14.0), 2.0 / path);
}
