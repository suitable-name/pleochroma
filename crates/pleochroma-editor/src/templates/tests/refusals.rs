//! Which materials the template builder refuses, and where a custom index comes from.

use super::*;

fn refusal(request: &NewDesignChoice) -> String {
    use crate::retarget::metrics::reference::count_columns;

    let (result, count) = count_columns(|| create_from_template(request));
    assert_eq!(count, 0);
    match result {
        Err(reason) => reason,
        Ok(_) => panic!("a bad material must never return a session"),
    }
}

#[test]
fn a_material_that_is_not_in_the_catalog_is_refused() {
    let request = choice(index_of(ShapeFamily::Oval), 96, selection("My Garnet"));
    assert_eq!(
        refusal(&request),
        "Material 'My Garnet' is not in the library. Pick another material for this design."
    );
    assert_eq!(request.material, selection("My Garnet"));
}

#[test]
fn a_numeric_override_does_not_restore_a_missing_material() {
    let mut request = choice(index_of(ShapeFamily::Oval), 96, selection("My Garnet"));
    request.material.refractive_index_override = Some(1.77);
    assert_eq!(
        refusal(&request),
        "Material 'My Garnet' is not in the library. Pick another material for this design."
    );
}

#[test]
fn an_unusable_refractive_index_is_refused_with_or_without_a_name() {
    for material in [MaterialSelection::none(), selection("Sapphire")] {
        for index in [1.0, 0.9, f64::NAN, f64::INFINITY, f64::MAX] {
            let mut request = choice(index_of(ShapeFamily::Oval), 96, material.clone());
            request.material.refractive_index_override = Some(index);
            let reason = refusal(&request);
            assert!(reason.contains("refractive index"), "{reason}");
            assert!(reason.contains("finite"), "{reason}");
        }
    }
}

#[test]
fn the_custom_catalog_supplies_the_index_unless_explicitly_overridden() {
    let mut request = choice(index_of(ShapeFamily::Oval), 96, selection("My Garnet"));
    let garnet = GemMaterial::new_custom("My Garnet", 1.89, 0.024, 0.0, [0.0; 3]);
    let catalog_ri = f64::from(garnet.dispersion.n_d());
    request.custom_materials = Arc::new(vec![garnet]);
    for typed in [None, Some(1.77)] {
        request.material.refractive_index_override = typed;
        let created = create_from_template(&request).expect("custom material is available");
        let design = &created.session.design;
        assert_eq!(design.material, request.material);
        assert_eq!(
            design.effective_refractive_index_with(&request.custom_materials),
            typed.unwrap_or(catalog_ri)
        );
        if typed.is_some() {
            assert_eq!(created.adaptation, AngleAdaptation::NotNeeded);
        } else {
            assert!(matches!(
                created.adaptation,
                AngleAdaptation::SafeAsAuthored { n_to, .. } if n_to.to_bits() == catalog_ri.to_bits()
            ));
        }
    }
}
