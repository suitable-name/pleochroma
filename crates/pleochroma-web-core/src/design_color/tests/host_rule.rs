//! The host of a design's color in the browser: the desktop's rule, and no copy on a reused list.

use super::*;

/// A custom uniaxial material called `name` with one absorption band per ray of `peak`. It is
/// birefringent, so that its optics are uniaxial and it lists saved two-color variants.
fn custom_host(name: &str, peak: f32) -> GemMaterial {
    let mut host = GemMaterial::new_custom(name, 1.77, 0.0, -0.008, [0.0; 3]);
    host.absorption = AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::new(450.0, 20.0, peak)],
        vec![AbsorptionBand::new(520.0, 20.0, peak)],
    );
    host.absorption_unit = AbsorptionUnit::PerMm;
    host
}

/// The browser resolves a color's host as the desktop does. Fails when a blank name gets a host
/// (a guess from the index, or a custom material that shadows that guess), or when a custom
/// material stops winning over the built-in of the same name.
#[test]
fn a_custom_material_is_the_host_of_its_name_and_a_blank_name_has_none() {
    let custom = [custom_host("Sapphire", 0.4), custom_host("My Host", 0.1)];
    let found = |name: &str| host_material(&design_of(name), &custom);
    assert_eq!(
        found("Sapphire").expect("resolves").absorption,
        custom[0].absorption
    );
    assert_eq!(found("my host").expect("case is ignored").name, "My Host");
    assert!(found("No Such Material").is_none());
    let mut blank = design_of("  ");
    blank.meta.refractive_index = 1.77;
    assert!(host_material(&blank, &custom).is_none());
    assert!(host_material(&blank, &[]).is_none());
    let mut typed = blank;
    typed.material.name = None;
    typed.material.refractive_index_override = Some(1.77);
    assert!(host_material(&typed, &custom).is_none());
}

/// A refresh that reuses the rows shares the host instead of copying it. Fails when a reused
/// list holds a new copy, or when a changed tensor keeps the old host and swatches.
#[test]
fn a_reused_list_shares_its_host() {
    let mut custom = vec![custom_host("My Host", 0.05)];
    let design = design_of("My Host");
    let first = DesignColors::for_design(None, &design, &custom, &[]);
    let again = DesignColors::for_design(Some(&first), &design, &custom, &[]);
    let (before, shared) = (
        first.host.as_ref().expect("resolves"),
        again.host.as_ref().expect("resolves"),
    );
    assert!(std::sync::Arc::ptr_eq(before, shared));
    assert_eq!(first.across, again.across);

    custom[0] = custom_host("My Host", 0.8);
    let changed = DesignColors::for_design(Some(&again), &design, &custom, &[]);
    let rebuilt = changed.host.as_ref().expect("resolves");
    assert!(!std::sync::Arc::ptr_eq(shared, rebuilt));
    assert_eq!(rebuilt.absorption, custom[0].absorption);
    assert_ne!(changed.items[0].swatch_rgb(), again.items[0].swatch_rgb());
}

/// Turning only the crystal axis of the material redraws its tiles, and so does a change of a
/// saved variant that keeps its key. Fails when the list is remembered by picked fields.
#[test]
fn the_list_follows_the_crystal_axis_and_an_edited_variant() {
    let mut custom = vec![custom_host("My Host", 0.05)];
    custom[0].c_axis = glam::Vec3::Y;
    let design = design_of("My Host");
    let first = DesignColors::for_design(None, &design, &custom, &[]);
    custom[0].c_axis = glam::Vec3::X;
    let turned = DesignColors::for_design(Some(&first), &design, &custom, &[]);
    assert_ne!(turned.items[0].swatch_rgb(), first.items[0].swatch_rgb());

    let mut saved = vec![saved_uniaxial("My Host")];
    let listed = DesignColors::for_design(Some(&turned), &design, &custom, &saved);
    saved[0].label = "Renamed".to_owned();
    let renamed = DesignColors::for_design(Some(&listed), &design, &custom, &saved);
    assert!(!listed.labels().iter().any(|label| label.contains("Renamed")));
    assert!(renamed.labels().iter().any(|label| label.contains("Renamed")));
    let foreign = [saved[0].clone(), saved_uniaxial("Other Host")];
    let same = DesignColors::for_design(Some(&renamed), &design, &custom, &foreign);
    assert!(std::sync::Arc::ptr_eq(
        renamed.host.as_ref().expect("resolves"),
        same.host.as_ref().expect("resolves")
    ));
}
