//! Material inference: the guess badge and the nameless design's rating.

use super::{fresh_design, named};
use crate::material_lookup::{
    MATERIAL_MATCH_TOLERANCE, MaterialProblem, MaterialSource, design_stone_material,
    material_guess, material_guess_candidates,
};
use pleochroma::{optics::materials::GemMaterial, render_setup};
use pleochroma_cut_core::material::MaterialSelection;

#[test]
fn a_nameless_design_rates_as_the_material_it_renders_as() {
    let quartz = GemMaterial::by_name("Quartz").expect("Quartz is a built-in");
    let index = pleochroma_cut_core::built_in_refractive_index("Quartz").unwrap();
    let mut design = fresh_design();
    design.material = MaterialSelection::none();
    design.meta.refractive_index = index;
    design.girdle_diameter_mm = Some(9.0);
    let stone = design_stone_material(&design, &[]).expect("guessed Quartz");
    assert_eq!(
        stone.source(),
        &MaterialSource::Guessed {
            name: "Quartz".to_owned(),
            index,
        }
    );
    let planes = pleochroma::geometry::cuts::StandardGemCuts::standard_round_brilliant();
    assert_eq!(
        stone.rated(&design, &planes),
        render_setup::material_for_stone(quartz, 9.0, &planes)
    );
}

#[test]
fn no_material_and_no_close_index_says_pick_a_target_material() {
    let mut design = fresh_design();
    design.material = MaterialSelection::none();
    design.meta.refractive_index = 1.90;
    let problem = design_stone_material(&design, &[]).expect_err("1.90 matches nothing");
    assert_eq!(problem, MaterialProblem::NoMaterial(1.90));
    assert_eq!(
        problem.sentence(),
        "Pick a target material in the Stone tab: this design names none, and its \
         refractive index 1.9000 matches no listed material within 0.02."
    );
    assert_eq!(material_guess(&design, 1.90), None);
}

#[test]
fn material_guess_names_the_nearest_and_lists_the_others() {
    let mut design = fresh_design();
    design.material = MaterialSelection::none();

    let sapphire_n_d = pleochroma_cut_core::built_in_refractive_index("Sapphire").unwrap();
    let (label, name, others) = material_guess(&design, sapphire_n_d).expect("a nameless design");
    assert_eq!(name, "Sapphire");
    assert_eq!(label, format!("Sapphire? (from RI {sapphire_n_d:.2})"));
    let expected_others: Vec<String> =
        material_guess_candidates(sapphire_n_d, MATERIAL_MATCH_TOLERANCE)
            .into_iter()
            .filter(|(candidate, _)| candidate != "Sapphire")
            .map(|(candidate, ri)| format!("{candidate} ({ri:.3})"))
            .collect();
    if expected_others.is_empty() {
        assert_eq!(others, "");
    } else {
        assert_eq!(
            others,
            format!("Also within tolerance: {}", expected_others.join(", "))
        );
    }

    // A stone with no other candidate within tolerance shows an empty note.
    let quartz_n_d = pleochroma_cut_core::built_in_refractive_index("Quartz").unwrap();
    let (label, name, others) = material_guess(&design, quartz_n_d).expect("a nameless design");
    assert_eq!(name, "Quartz");
    assert_eq!(label, "Quartz? (from RI 1.54)");
    assert_eq!(others, "");

    // A design that names a material never gets a guess, even at Sapphire's own index.
    design.material = named("Ruby");
    assert_eq!(material_guess(&design, sapphire_n_d), None);
}
