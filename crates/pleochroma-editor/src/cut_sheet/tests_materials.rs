//! Tests of the cutting sheet on a custom catalogue material: the printed refractive index
//! and the carat estimate both resolve through [`SheetMaterials`].

use super::{
    SheetDetails, SheetLayout, SheetMaterials, cutting_sheet_html, cutting_sheet_text_with,
    tests::round_brilliant_design,
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::MaterialSelection;

fn custom_garnet(n_d: f32) -> GemMaterial {
    let mut gem = GemMaterial::diamond();
    gem.name = "My Garnet".to_string();
    gem.dispersion = pleochroma::optics::dispersion::DispersionModel::Cauchy {
        a: n_d,
        b: 0.0,
        c: 0.0,
    };
    gem
}

/// A design on a custom catalogue material prints that material's own `n_D` in the "RI range"
/// row when `materials` carries the custom catalogue. Without it (the default) the legacy
/// schedule RI is printed.
#[test]
fn cutting_sheet_html_prints_a_custom_materials_own_refractive_index() {
    let mut design = round_brilliant_design();
    design.material = MaterialSelection {
        name: Some("My Garnet".to_string()),
        specific_gravity_override: None,
        refractive_index_override: None,
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    let solved = design.solve().expect("every tier is pinned");
    let custom = [custom_garnet(1.9)];
    let materials = SheetMaterials {
        custom: &custom,
        specific_gravity: &[],
    };

    let with_catalogue = cutting_sheet_html(&design, &solved, None, materials)
        .expect("the solve has one entry per tier");
    assert!(
        with_catalogue.contains("<td>1.900 (My Garnet)</td>"),
        "{with_catalogue}"
    );

    let without_catalogue = cutting_sheet_html(&design, &solved, None, SheetMaterials::default())
        .expect("the solve has one entry per tier");
    assert!(
        without_catalogue.contains(&format!(
            "<td>{:.3} (My Garnet)</td>",
            design.meta.refractive_index
        )),
        "{without_catalogue}"
    );
}

/// A custom material's recorded specific gravity gives the sheet its carat estimate: the
/// layout's carat equals the one the crate's carat entry gives, and the text sheet prints the
/// carat line. Fails when the sheet rates the carat against the built-ins only: the carat is
/// `None` and no line prints.
#[test]
fn a_custom_materials_specific_gravity_gives_the_sheet_its_carat() {
    let mut design = round_brilliant_design();
    design.girdle_diameter_mm = Some(6.5);
    design.material.name = Some("My Garnet".to_string());
    let solved = design.solve().expect("every tier is pinned");
    let custom = [custom_garnet(1.75)];
    let specific_gravity = [("My Garnet".to_string(), 3.9)];
    let materials = SheetMaterials {
        custom: &custom,
        specific_gravity: &specific_gravity,
    };

    let layout = SheetLayout::build(&design, &solved, materials, &SheetDetails::default())
        .expect("the solve has one entry per tier");
    let expected = design
        .yield_report_with(&solved, &materials.lookup())
        .carat_weight
        .expect("a custom material with a recorded SG weighs");
    assert_eq!(layout.summary.carat_weight, Some(expected));

    let text = cutting_sheet_text_with(&design, &solved, materials, &SheetDetails::default())
        .expect("the solve has one entry per tier");
    assert!(
        text.contains("  Carat weight (estimate): "),
        "no carat estimate line on the text sheet: {text}"
    );
}
