//! "Duplicate as Custom...": the three starts, what each carries into the Material Editor and
//! how the editor is asked for.

use super::super::actions::{
    self, DuplicateCase, EditorStart, built_in_start_name, copy_name, duplicate_case,
    duplicate_start, simple_optics, started_text,
};
use pleochroma::{
    cast::f64_to_f32,
    optics::materials::{GemMaterial, OpticalCharacter},
};
use pleochroma_cut_core::material::built_in_specific_gravity;
use pleochroma_editor::material_editor::form::{
    crystal_system_to_index, optical_character_to_index,
};

/// "Duplicate as Custom..." offers exactly the entries of the one shared template
/// list; its leading "Custom" entry is no material. Fails when the reference keeps a list of
/// its own that misses or renames an entry.
#[test]
fn every_shared_template_entry_is_a_template_start() {
    let entries = &pleochroma_editor::material_editor::TEMPLATES[1..];
    assert_ne!(entries.len(), 0);
    for entry in entries {
        assert_eq!(
            duplicate_case(&entry.label.to_uppercase(), false),
            DuplicateCase::Template(entry.label)
        );
    }
    assert_eq!(duplicate_case("Custom", false), DuplicateCase::Unknown);
}

/// The built-in materials that are not one of the Load Preset Template entries.
fn non_template_built_ins() -> Vec<&'static GemMaterial> {
    GemMaterial::built_in()
        .iter()
        .filter(|material| {
            !matches!(
                duplicate_case(&material.name, false),
                DuplicateCase::Template(_)
            )
        })
        .collect()
}

/// A template material takes its template entry, whatever the case or the spaces around the name.
#[test]
fn a_template_material_duplicates_through_its_template_entry() {
    assert_eq!(
        duplicate_case("Diamond", false),
        DuplicateCase::Template("Diamond")
    );
    assert_eq!(
        duplicate_case("  quartz ", false),
        DuplicateCase::Template("Quartz")
    );
}

/// Every other built-in starts from its own data, and a custom material or a name that is no
/// material is told apart from both.
#[test]
fn another_built_in_a_custom_material_and_a_stale_name_each_get_their_own_case() {
    let others = non_template_built_ins();
    assert!(
        others.len() >= 2,
        "the catalog has more than the templates"
    );
    for material in others {
        assert_eq!(
            duplicate_case(&material.name, false),
            DuplicateCase::BuiltIn,
            "{}",
            material.name
        );
    }
    assert_eq!(duplicate_case("My Spinel", true), DuplicateCase::Custom);
    assert_eq!(duplicate_case("No Such Gem", false), DuplicateCase::Unknown);
}

/// The Simple optics of a built-in that has no template equal what its own dispersion model gives
/// at the D, F and C lines, and carry its own crystal classification.
#[test]
fn simple_optics_of_a_built_in_follow_its_dispersion_model() {
    let others = non_template_built_ins();
    assert!(others.len() >= 2, "two built-ins without a template");
    for material in others {
        let optics = simple_optics(material);
        let model = &material.dispersion;
        let name = &material.name;
        assert_eq!(optics.ri, model.evaluate(589.3), "{name}: n_D");
        assert_eq!(
            optics.dispersion,
            model.evaluate(486.1) - model.evaluate(656.3),
            "{name}: F-C"
        );
        assert_eq!(
            optics.crystal_system_idx,
            crystal_system_to_index(material.crystal_system),
            "{name}: crystal system"
        );
        assert_eq!(
            optics.optical_character_idx,
            optical_character_to_index(material.optical_character),
            "{name}: optical character"
        );
        let isotropic = material.optical_character == OpticalCharacter::Isotropic;
        assert_eq!(
            optics.birefringence,
            if isotropic {
                0.0
            } else {
                material.birefringence_delta
            },
            "{name}: birefringence"
        );
        assert_eq!(
            optics.biaxial_delta_beta_alpha,
            material.biaxial_delta_beta_alpha.unwrap_or(0.0),
            "{name}: n-beta minus n-alpha"
        );
    }
}

/// A two-axis built-in carries its n-beta minus n-alpha into the editor; a one-axis one carries
/// zero.
#[test]
fn simple_optics_carry_the_biaxial_difference_only_for_a_two_axis_crystal() {
    let biaxial = GemMaterial::built_in()
        .iter()
        .find(|material| material.biaxial_delta_beta_alpha.is_some())
        .expect("the catalog has a two-axis crystal");
    let optics = simple_optics(biaxial);
    assert_eq!(
        Some(optics.biaxial_delta_beta_alpha),
        biaxial.biaxial_delta_beta_alpha
    );
    let uniaxial = GemMaterial::built_in()
        .iter()
        .find(|material| material.biaxial_delta_beta_alpha.is_none())
        .expect("the catalog has a one-axis crystal");
    assert_eq!(simple_optics(uniaxial).biaxial_delta_beta_alpha, 0.0);
}

/// A built-in's Simple optics carry the representative specific gravity of the gem, and a
/// material that is no gem carries none.
#[test]
fn a_copy_of_a_built_in_starts_with_its_specific_gravity() {
    for material in GemMaterial::built_in() {
        assert_eq!(
            simple_optics(material).specific_gravity,
            built_in_specific_gravity(&material.name).map(|sg| f64_to_f32(sg.representative)),
            "{}",
            material.name
        );
    }
    for (name, expected) in [("Peridot", 3.34), ("Topaz", 3.53), ("Diamond", 3.52)] {
        let material = GemMaterial::by_name(name).expect(name);
        assert_eq!(
            simple_optics(&material).specific_gravity,
            Some(expected),
            "{name}"
        );
    }
    let other = GemMaterial::new_custom("X", 1.6, 0.01, 0.0, [0.0; 3]);
    assert_eq!(simple_optics(&other).specific_gravity, None);
}

/// The message of a duplicate names what was copied; a copy of a saved material and a name
/// that is no material have none.
#[test]
fn the_message_names_what_was_copied() {
    assert_eq!(
        started_text("Peridot", DuplicateCase::BuiltIn).as_deref(),
        Some(
            "Started from Peridot: index, dispersion, birefringence, crystal data and specific gravity. Its exact index curve and its color are not copied."
        )
    );
    assert_eq!(
        started_text("Sapphire", DuplicateCase::Template("Sapphire")).as_deref(),
        Some(
            "Started from Sapphire: the preset's optics and color, and the gem's specific gravity. Its exact index curve is not copied."
        )
    );
    assert_eq!(started_text("My Spinel", DuplicateCase::Custom), None);
    assert_eq!(started_text("No Such Gem", DuplicateCase::Unknown), None);
}

/// A copy of a custom material starts under "<Name> Copy", so that Save makes a new material; a
/// new material that starts from a built-in is "Custom <Name>".
#[test]
fn copies_and_built_in_starts_get_their_names() {
    assert_eq!(copy_name("My Spinel"), "My Spinel Copy");
    assert_eq!(copy_name("My Spinel Copy"), "My Spinel Copy Copy");
    assert_eq!(built_in_start_name("Alexandrite"), "Custom Alexandrite");
}

/// Each of the three starts of "Duplicate as Custom..." carries the name of its source, and a
/// name that is no material gives no start.
#[test]
fn every_duplicate_names_the_material_it_starts_from() {
    let start = |source: &str, new_name: &str, as_copy: bool, template: &'static str| {
        Some(EditorStart {
            source: source.to_owned(),
            new_name: new_name.to_owned(),
            as_copy,
            template,
        })
    };
    let templates = &pleochroma_editor::material_editor::TEMPLATES[1..];
    assert_eq!(templates.len(), 11);
    for entry in templates {
        let label = entry.label;
        assert_eq!(
            duplicate_start(label, None),
            start(label, &format!("Custom {label}"), false, label),
            "{label}"
        );
    }
    assert_eq!(
        duplicate_start("  sapphire ", None),
        start("Sapphire", "Custom Sapphire", false, "Sapphire")
    );
    assert_eq!(
        duplicate_start(" Peridot ", None),
        start("Peridot", "Custom Peridot", false, "")
    );
    assert_eq!(
        duplicate_start("my tourmaline", Some("My Tourmaline")),
        start("My Tourmaline", "My Tourmaline Copy", true, "")
    );
    assert_eq!(duplicate_start("Custom", None), None);
    assert_eq!(duplicate_start("No Such Gem", None), None);
}

/// What one request for the editor names: source, new name, copy, template.
type Request = (String, String, bool, String);

/// "Duplicate as Custom..." and "Edit Material..." ask for the editor once, with the start's
/// four values, and not at all when they refuse. The reference sets no start property itself.
#[test]
fn the_reference_asks_for_the_editor_with_its_source() {
    use crate::{MainWindow, MessageModel, ViewportModel};
    use slint::ComponentHandle as _;
    use std::{cell::RefCell, rc::Rc};

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        crate::gui::messages::install(&ui);
        let requests = Rc::new(RefCell::new(Vec::<Request>::new()));
        let sink = Rc::clone(&requests);
        ui.global::<ViewportModel>().on_open_material_editor_on(
            move |source, new_name, as_copy, template| {
                sink.borrow_mut().push((
                    source.to_string(),
                    new_name.to_string(),
                    as_copy,
                    template.to_string(),
                ));
            },
        );
        let asked = || {
            let viewport = ui.global::<ViewportModel>();
            assert_eq!(viewport.get_material_editor_template(), "");
            assert_eq!(viewport.get_material_editor_edit_name(), "");
            assert_eq!(viewport.get_material_editor_new_name(), "");
            requests.borrow_mut().drain(..).collect::<Vec<_>>()
        };
        let request = |source: &str, new_name: &str, as_copy: bool, template: &str| {
            vec![(
                source.to_owned(),
                new_name.to_owned(),
                as_copy,
                template.to_owned(),
            )]
        };
        let none = Vec::<Request>::new();
        let said = || ui.global::<MessageModel>().get_text().to_string();

        actions::duplicate_as_custom(None, &ui, "Sapphire", None);
        assert_eq!(
            asked(),
            request("Sapphire", "Custom Sapphire", false, "Sapphire")
        );
        actions::duplicate_as_custom(None, &ui, "Peridot", None);
        assert_eq!(asked(), request("Peridot", "Custom Peridot", false, ""));
        assert_eq!(
            said(),
            "Started from Peridot: index, dispersion, birefringence, crystal data and specific gravity. Its exact index curve and its color are not copied."
        );
        actions::duplicate_as_custom(None, &ui, "my tourmaline", Some("My Tourmaline"));
        assert_eq!(
            asked(),
            request("My Tourmaline", "My Tourmaline Copy", true, "")
        );
        actions::duplicate_as_custom(None, &ui, "No Such Gem", None);
        assert_eq!(asked(), none);
        assert_eq!(said(), "No Such Gem is no longer a material.");
        actions::edit_material(None, &ui, Some("My Tourmaline"));
        assert_eq!(asked(), request("My Tourmaline", "", false, ""));
        actions::edit_material(None, &ui, None);
        assert_eq!(asked(), none);
        assert_eq!(
            said(),
            "Only your own materials can be edited. Use Duplicate as Custom... for this one."
        );

        ui.global::<ViewportModel>().set_material_editor_open(true);
        let busy = "The Material Editor is already open. Close it first.";
        actions::duplicate_as_custom(None, &ui, "Sapphire", None);
        assert_eq!(asked(), none);
        assert_eq!(said(), busy);
        actions::edit_material(None, &ui, Some("My Tourmaline"));
        assert_eq!(asked(), none);
        assert_eq!(said(), busy);
        // An unknown name is told before the busy editor.
        actions::duplicate_as_custom(None, &ui, "No Such Gem", None);
        assert_eq!(asked(), none);
        assert_eq!(said(), "No Such Gem is no longer a material.");
    });
}
