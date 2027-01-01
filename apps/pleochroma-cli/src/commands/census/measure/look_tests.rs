//! The stone the census writes carries the material looks, as the `retarget` command's does.

use super::apply_edit;
use crate::testing;
use pleochroma_cut_core::{Edit, MaterialSelection, StoneRenderEffects};

/// The census stone loses the schiller of the material it leaves. Fails on a plain
/// `SetMaterial`.
#[test]
fn a_census_stone_takes_the_look_of_its_material() {
    let plain = StoneRenderEffects::default();
    let mut design = testing::brilliant_at_172();
    design.material.name = Some("Labradorite".to_owned());
    design.render_effects = plain
        .with_material_look("Labradorite")
        .expect("a material with a look");
    let target = MaterialSelection {
        name: Some("Sapphire".to_owned()),
        refractive_index_override: Some(1.7681),
        ..MaterialSelection::default()
    };
    let after = apply_edit(&design, Edit::Batch(Vec::new()), &target).expect("a closed stone");
    assert_eq!(after.material, target);
    assert_eq!(after.render_effects, plain);
}
