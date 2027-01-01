use super::*;

// --- material identity --------------------------------------------------------------------

#[test]
fn a_design_with_no_material_has_an_empty_identity() {
    let state = state();
    assert_eq!(material_identity(&state), MaterialIdentity::default());
    // The unnamed design is offered the plain color list on a colorless stand-in host, so its
    // Material Default swatch is white rather than absent.
    assert_eq!(body_color_swatch(&state), Some([255, 255, 255]));
}

#[test]
fn the_material_identity_gives_a_family_line_and_the_fact_chips() {
    let mut state = state();
    state.session = template_session(0);
    let identity = material_identity(&state);
    assert_eq!(
        identity.family, "Cubic \u{b7} isotropic",
        "the built-in origin is a tag, not part of the line"
    );
    assert!(identity.builtin);
    assert!(identity.ri.starts_with("RI 2.4"), "{}", identity.ri);
    assert!(
        identity.critical.starts_with("Critical 24."),
        "{}",
        identity.critical
    );
    assert!(
        identity.critical.ends_with('\u{b0}'),
        "{}",
        identity.critical
    );
    assert_eq!(
        identity.dispersion, "Disp. 0.044",
        "the chip shows the B-G dispersion"
    );
    assert_eq!(identity.specific_gravity, "SG 3.52");
    assert_eq!(stone_view(&state).identity, identity);

    assert_eq!(select_material(&mut state, "Quartz"), Ok(true));
    let quartz = material_identity(&state);
    assert!(quartz.family.contains("uniaxial"), "{}", quartz.family);
    assert!(!quartz.family.contains("built-in"), "{}", quartz.family);
    assert!(quartz.builtin);
}

#[test]
fn a_built_in_identity_has_the_mohs_and_toughness_chips_and_a_cleavage_line() {
    let mut state = state();
    state.session = template_session(0);
    let diamond = material_identity(&state);
    assert!(diamond.mohs.starts_with("Mohs "), "{}", diamond.mohs);
    assert!(
        diamond.toughness.starts_with("Toughness ") && !diamond.toughness.contains(':'),
        "{}",
        diamond.toughness
    );
    let grade = diamond.toughness.trim_start_matches("Toughness ");
    assert!(
        grade.chars().next().is_some_and(char::is_uppercase),
        "the grade keeps its capital: {grade}"
    );
    assert!(
        diamond.cleavage_line.starts_with("Cleavage "),
        "{}",
        diamond.cleavage_line
    );
    assert!(diamond.cleavage_warns, "diamond has a perfect cleavage");
}

#[test]
fn the_toughness_chip_follows_the_gem_data_table() {
    let mut state = state();
    state.session = template_session(0);
    // The table grades Topaz Poor (the GIA care page), whatever a mockup showed.
    assert_eq!(select_material(&mut state, "Topaz"), Ok(true));
    let topaz = material_identity(&state);
    assert_eq!(topaz.toughness, "Toughness Poor");
    assert!(!topaz.toughness_is_range);
    assert!(topaz.cleavage_warns, "topaz has a perfect basal cleavage");
    assert!(topaz.family.starts_with("Orthorhombic"), "{}", topaz.family);

    // A range reads "Fair\u{2013}good" and takes a row of its own on the card.
    assert_eq!(select_material(&mut state, "Emerald"), Ok(true));
    let emerald = material_identity(&state);
    assert_eq!(emerald.toughness, "Toughness Fair\u{2013}good");
    assert!(emerald.toughness_is_range);
}

#[test]
fn a_material_no_source_grades_has_no_toughness_chip() {
    let mut state = state();
    state.session = template_session(0);
    assert_eq!(select_material(&mut state, "Glass (N-BK7)"), Ok(true));
    let glass = material_identity(&state);
    assert_eq!(glass.mohs, "Mohs 5.5");
    assert_eq!(glass.toughness, "", "no published grade, no chip");
}

#[test]
fn a_custom_material_has_neither_the_mohs_nor_the_toughness_chip() {
    let mut state = state();
    state.session = template_session(0);
    let form = CustomMaterialInput {
        name: "Glass Z".to_owned(),
        ri: "1.62".to_owned(),
        ..CustomMaterialInput::default()
    };
    assert_eq!(add_custom_material(&mut state, &form), Ok(true));
    let identity = material_identity(&state);
    assert_eq!(identity.mohs, "");
    assert_eq!(identity.toughness, "");
    assert_eq!(identity.cleavage_line, "");
    assert!(!identity.cleavage_warns);
    assert!(!identity.builtin, "a custom material has no Built-in tag");
}

#[test]
fn the_material_details_page_reads_the_shared_details_model() {
    let mut state = state();
    assert!(
        material_details(&state).is_none(),
        "no material, no details"
    );
    state.session = template_session(0);
    let details = material_details(&state).expect("Diamond has details");
    assert_eq!(details.title, "Diamond");
    assert_ne!(details.subtitle, "");
    assert!(!details.rays.is_empty(), "one absorption curve per ray");
    assert!(details.colors.iter().any(|row| row.face_up));
    let labels: Vec<&str> = details
        .gem_rows
        .iter()
        .map(|row| row.label.as_str())
        .collect();
    for wanted in ["Hardness", "Toughness", "Cleavage", "Specific gravity"] {
        assert!(labels.contains(&wanted), "{wanted} is missing: {labels:?}");
    }
    // The optics belong to their own card, not to Durability and Cutting.
    for moved in ["Refractive index", "Birefringence", "Dispersion"] {
        assert!(
            !labels.contains(&moved),
            "{moved} left the card: {labels:?}"
        );
    }
    assert!(
        details
            .optics_rows
            .iter()
            .any(|row| row.label == "Birefringence"),
        "the Optics card has the birefringence"
    );
    let chips = details.chips.join(" | ");
    assert!(chips.contains("Dispersion 0.044"), "{chips}");
    assert!(
        details.chips.iter().all(|chip| !chip.starts_with("SG ")),
        "the gravity is a row, not a chip: {chips}"
    );
    assert_ne!(details.ri_curves, [] as [DetailCurve; 0]);
    assert!(!details.source_groups.is_empty(), "the citations");

    // A biaxial stone without its spread has no page.
    let mut broken = GemMaterial::by_name("Peridot").expect("Peridot");
    broken.optical_character = pleochroma::optics::materials::OpticalCharacter::BiaxialPositive;
    broken.biaxial_delta_beta_alpha = None;
    state.props.custom_materials = vec![broken];
    state.session.design.material.name = Some("Peridot".to_owned());
    assert!(material_details(&state).is_none(), "no page without the spread");
}

#[test]
fn the_specific_gravity_row_is_one_line_with_its_range() {
    let mut state = state();
    state.session = template_session(0);
    assert_eq!(select_material(&mut state, "Topaz"), Ok(true));
    let details = material_details(&state).expect("Topaz has details");
    let row = details
        .gem_rows
        .iter()
        .find(|row| row.label == "Specific gravity")
        .expect("the gravity row");
    assert!(
        row.value.starts_with("3."),
        "the figure first: {}",
        row.value
    );
    // Toughness is Poor in the table.
    let toughness = details
        .gem_rows
        .iter()
        .find(|row| row.label == "Toughness")
        .expect("the toughness row");
    assert!(toughness.value.starts_with("Poor"), "{}", toughness.value);
}

#[test]
fn an_index_override_shows_in_the_identity_chips() {
    let mut state = state();
    state.session = template_session(0);
    assert_eq!(set_refractive_index_override(&mut state, "1.76"), Ok(true));
    let identity = material_identity(&state);
    assert_eq!(identity.ri, "RI 1.760");
    assert!(
        identity.critical.starts_with("Critical 3"),
        "{}",
        identity.critical
    );
}

#[test]
fn a_custom_material_without_a_specific_gravity_leaves_that_chip_out() {
    let mut state = state();
    state.session = template_session(0);
    let form = CustomMaterialInput {
        name: "Glass X".to_owned(),
        ri: "1.62".to_owned(),
        ..CustomMaterialInput::default()
    };
    assert_eq!(add_custom_material(&mut state, &form), Ok(true));
    let identity = material_identity(&state);
    assert!(identity.family.ends_with("custom"), "{}", identity.family);
    assert_eq!(identity.ri, "RI 1.620");
    assert_eq!(identity.specific_gravity, "", "no gravity on file, no chip");

    let with_gravity = CustomMaterialInput {
        name: "Glass Y".to_owned(),
        ri: "1.62".to_owned(),
        specific_gravity: "2.5".to_owned(),
        ..CustomMaterialInput::default()
    };
    assert_eq!(add_custom_material(&mut state, &with_gravity), Ok(true));
    assert_eq!(material_identity(&state).specific_gravity, "SG 2.50");
}
