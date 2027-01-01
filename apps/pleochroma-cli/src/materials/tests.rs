//! Tests of the material catalogue, the selections and the material a command scores in.

use super::*;
use crate::{
    load::{Loaded, from_bytes},
    testing,
};
use pleochroma::optics::materials::{CrystalSystem, OpticalCharacter};

fn row(name: &str) -> CustomMaterialRow {
    CustomMaterialRow {
        name: name.to_string(),
        refractive_index: 1.75,
        dispersion: 0.02,
        birefringence: 0.0,
        absorption_rgb: [0.0, 0.0, 0.0],
        crystal_system: None,
        optical_character: None,
        biaxial_delta_beta_alpha: None,
        per_axis_dispersion_json: None,
        specific_gravity: Some(3.9),
        color_recipe_json: None,
        dispersion_model_json: None,
        absorption_bands_json: None,
        c_axis_tilt_deg: None,
        c_axis_azimuth_deg: None,
        c_axis_second_azimuth_deg: None,
        inclusion_families_json: None,
        structure_json: None,
        gem_data_json: None,
    }
}

fn catalogue_with(name: &str) -> Catalogue {
    Catalogue::from_rows(&[row(name)], None).expect("a row without a recipe snapshots")
}

/// A library material whose color cannot be written into the snapshot (a
/// non-finite number) stops the catalogue with a sentence that names the material, says the
/// color cannot be saved and gives the reason; the error is not swallowed into a snapshot
/// without the color. A stored text always reads back finite, so the failing result is
/// handed to the one function the catalogue converts it with.
#[test]
fn a_color_that_cannot_be_snapshotted_is_reported_not_swallowed() {
    let failing = Err(ColorModeError::NonFinite {
        field: "last_recipe.strength",
    });
    let error = row_snapshot("My Ruby", failing).expect_err("the failure is reported");
    assert_eq!(error.code, crate::outcome::EXIT_IO);
    assert!(error.message.contains("\"My Ruby\""), "{}", error.message);
    assert!(
        error.message.contains("cannot be saved"),
        "{}",
        error.message
    );
    assert!(
        error
            .message
            .contains("not a number in last_recipe.strength"),
        "{}",
        error.message
    );
    let sound = row_snapshot("Plain", library_material(&row("Plain")).try_snapshot());
    assert!(sound.is_ok(), "a row without a recipe still snapshots");
}

/// The design `testing::template()` made to name the material `name`, as `retarget` does.
fn design_on(name: &str) -> Design {
    let mut design = testing::template();
    design.material = named_selection(&design.material, name);
    design
}

#[test]
fn a_library_material_is_embedded_so_the_file_opens_without_the_library() {
    let catalogue = catalogue_with("My Spinel");
    let design = design_on("My Spinel");
    let original = Loaded::in_memory(testing::template(), "round.psdd");
    let text = original.design_text(&design, &catalogue).expect("writes");
    assert!(text.contains("[material.custom]"), "{text}");

    // Reopened with no library at all: the file's own snapshot answers.
    let again = from_bytes("spinel.psdd", text.as_bytes()).expect("opens");
    let bare = again.catalogue(None).expect("no library to fail");
    let without = resolve_scoring(&again.design, &bare, None).expect("resolves without --db");
    let with = resolve_scoring(&design, &catalogue, None).expect("resolves with the library");
    assert_eq!(without.label, "My Spinel");
    assert!(
        (without.n_d() - with.n_d()).abs() < 1e-9,
        "{} against {}",
        without.n_d(),
        with.n_d()
    );
    assert!((without.n_d() - 1.75).abs() < 0.01, "{}", without.n_d());

    // Saving the reopened file again, still without a library, keeps the snapshot.
    let resaved = again
        .design_text(&again.design, &bare)
        .expect("writes again");
    assert_eq!(resaved, text);
}

#[test]
fn a_built_in_material_and_a_name_the_library_lacks_embed_nothing() {
    let catalogue = catalogue_with("My Spinel");
    assert!(catalogue.library_snapshot("My Spinel").is_some());
    assert!(catalogue.library_snapshot("my spinel").is_some());
    assert!(catalogue.library_snapshot("Sapphire").is_none());
    assert!(catalogue.library_snapshot("Not In The Library").is_none());
    // A library row that shares a built-in's name is not embedded, as on the desktop.
    assert!(
        catalogue_with("Diamond")
            .library_snapshot("Diamond")
            .is_none()
    );

    let loaded = Loaded::in_memory(testing::template(), "round.psdd");
    let text = loaded
        .design_text(&design_on("Sapphire"), &catalogue)
        .expect("writes");
    assert!(!text.contains("[material.custom]"), "{text}");
}

/// A library row with a stored default axis hands it to the cutting sheet (a default of tilt 0
/// included); a row without one, a built-in material and a nameless design do not.
#[test]
fn a_library_materials_stored_default_axis_reaches_the_sheet() {
    let mut stored = row("My Rutile");
    stored.c_axis_tilt_deg = Some(0.0);
    stored.c_axis_azimuth_deg = Some(0.0);
    let catalogue = Catalogue::from_rows(&[stored, row("Plain")], None).expect("snapshots");
    let flat = catalogue
        .stored_default(&design_on("my rutile"))
        .expect("the stored default");
    assert!(flat.axis.tilt_deg().abs() < 1e-9);
    assert_eq!(catalogue.stored_default(&design_on("Plain")), None);
    assert_eq!(catalogue.stored_default(&design_on("Sapphire")), None);
    let mut nameless = testing::template();
    nameless.material = MaterialSelection::none();
    assert_eq!(catalogue.stored_default(&nameless), None);
}

#[test]
fn a_library_of_an_older_version_says_how_to_bring_it_up_to_date() {
    let path = Path::new("library.sqlite");
    let older = unreadable_library(path, "no such column: absorption_bands_json in SELECT name");
    assert!(
        older.starts_with("cannot read the custom materials of library.sqlite: no such column"),
        "{older}"
    );
    assert!(older.contains("Open it once in Pleochroma Cut"), "{older}");
    let other = unreadable_library(path, "database disk image is malformed");
    assert!(!other.contains("older version"), "{other}");
    assert!(other.ends_with("malformed."), "{other}");
}

#[test]
fn a_row_becomes_a_material_of_its_name_and_index() {
    let gem = gem_from_row(&row("My Spinel"));
    assert_eq!(gem.name, "My Spinel");
    let n_d = f64::from(gem.dispersion.evaluate(589.3));
    assert!((n_d - 1.75).abs() < 0.01, "{n_d}");
}

#[test]
fn a_row_keeps_its_stored_crystal_optics_as_the_desktop_does() {
    let mut stored = row("Biaxial");
    stored.birefringence = 0.01;
    stored.crystal_system = Some("Orthorhombic".to_string());
    stored.optical_character = Some("BiaxialPositive".to_string());
    stored.biaxial_delta_beta_alpha = Some(0.004);
    let gem = gem_from_row(&stored);
    assert_eq!(gem.crystal_system, CrystalSystem::Orthorhombic);
    assert_eq!(gem.optical_character, OpticalCharacter::BiaxialPositive);
    assert_eq!(gem.biaxial_delta_beta_alpha, Some(0.004));
    // A row that stores no biaxial delta has none.
    assert_eq!(gem_from_row(&row("Plain")).biaxial_delta_beta_alpha, None);
}

/// A library material whose per-axis curves lie in the wrong order is scored with a note.
#[test]
fn unused_per_axis_curves_are_noted_in_the_scoring() {
    let mut stored = row("Crossed");
    stored.birefringence = 0.008;
    stored.per_axis_dispersion_json =
        Some(r#"{"e":{"kind":"cauchy","a":1.5,"b":0.004,"c":0.0}}"#.to_string());
    let catalogue = Catalogue::from_rows(&[stored], None).expect("snapshots");
    let scoring = resolve_scoring(&design_on("Crossed"), &catalogue, None).expect("resolves");
    let note = scoring.note.expect("the curves are said aloud");
    assert!(
        note.contains("The per-axis curves of 'Crossed' are not used."),
        "{note}"
    );
}

#[test]
fn lookup_is_exact_and_ignores_case() {
    let catalogue = catalogue_with("My Spinel");
    assert_eq!(
        catalogue.lookup_exact("sapphire").map(|g| g.name),
        Some("Sapphire".to_string())
    );
    assert_eq!(
        catalogue.lookup_exact("MY SPINEL").map(|g| g.name),
        Some("My Spinel".to_string())
    );
    // A name that merely contains a built-in's name is not that built-in.
    assert!(catalogue.lookup_exact("My Blue Sapphire").is_none());
    assert!(catalogue.lookup_exact("").is_none());
}

#[test]
fn a_library_material_beats_a_built_in_of_the_same_name() {
    let catalogue = catalogue_with("Diamond");
    let gem = catalogue.lookup_exact("diamond").expect("found");
    let n_d = f64::from(gem.dispersion.evaluate(589.3));
    assert!((n_d - 1.75).abs() < 0.01, "{n_d}");
}

#[test]
fn opening_without_a_library_adds_only_the_file_material() {
    let none = Catalogue::open(None, None).expect("no library to fail");
    assert_eq!(none.custom().len(), 0);
    let from_file = Catalogue::open(None, Some(gem_from_row(&row("Filed")))).expect("opens");
    assert_eq!(from_file.custom().len(), 1);
    assert!(from_file.names().iter().any(|name| name == "Filed"));
}

/// The "Available" list of the unknown-material error is alphabetical (case-insensitive),
/// a library material among the built-ins rather than after them.
#[test]
fn the_listed_names_are_alphabetical() {
    let catalogue =
        Catalogue::from_rows(&[row("my spinel"), row("Aaa Library")], None).expect("snapshots");
    let names = catalogue.names();
    assert!(
        names
            .windows(2)
            .all(|pair| pair[0].to_lowercase() <= pair[1].to_lowercase()),
        "{names:?}"
    );
    assert_eq!(names.first().map(String::as_str), Some("Aaa Library"));
    let at = names.iter().position(|n| n == "my spinel").expect("listed");
    assert!(at > 0 && at + 1 < names.len());
    let error = unknown_material("Nope", &catalogue);
    assert!(
        error.message.contains(&names.join(", ")),
        "{}",
        error.message
    );
}

#[test]
fn a_missing_library_is_an_io_error() {
    let path = testing::temp_path("no-such-library.sqlite");
    let error = Catalogue::open(Some(&path), None).expect_err("there is no such file");
    assert_eq!(error.code, crate::outcome::EXIT_IO);
    assert!(
        error.message.contains("design library"),
        "{}",
        error.message
    );
}

/// `metrics`, `validate`, `sweep` and `optimize` all take `Scoring::sized_gem`, which is the
/// render's size rule (`material_for_stone`) with the design's girdle width; a design
/// without one keeps the bare material.
#[test]
fn the_scoring_material_is_sized_by_the_girdle_diameter_like_the_render() {
    use crate::stone::analyze;
    use pleochroma_editor::solve_policy::design_to_gpu_planes_from_solved;
    let arg = MaterialArg::Named("Emerald".to_string());
    let mut design = testing::template();
    let bare_scoring =
        resolve_scoring(&design, &Catalogue::default(), Some(&arg)).expect("resolves");
    let analysis = analyze(&design);
    let solved = analysis.require_stone(&design).expect("a usable stone");
    let planes = design_to_gpu_planes_from_solved(&design, solved);

    // No girdle width: the render's "not set", the material at the face-up calibration
    // scale (7 mm look) and nothing else changed.
    design.girdle_diameter_mm = None;
    assert_eq!(
        bare_scoring.sized_gem(&design, &planes),
        bare_scoring
            .resolved
            .rendered(0.0)
            .with_absorption_path_scale(1.0 / pleochroma::render_setup::MODEL_UNIT_FACE_UP_PATH)
    );

    design.girdle_diameter_mm = Some(10.87);
    let sized = bare_scoring.sized_gem(&design, &planes);
    assert_eq!(
        sized,
        pleochroma::render_setup::material_for_stone(
            bare_scoring.resolved.rendered(10.87),
            10.87,
            &planes
        )
    );
    assert!(
        (sized.absorption_path_scale
            - 10.87 / 7.0 / pleochroma::render_setup::MODEL_UNIT_FACE_UP_PATH)
            .abs()
            < 1e-6
    );
    assert_ne!(sized, bare_scoring.resolved.rendered(10.87));
}

/// The command-line scoring uses the design's own Crystal Axis (`stone_orientation`): a design
/// that sets none is scored exactly as before, one that sets it is scored in that orientation,
/// and an isotropic material ignores it.
#[test]
fn the_scoring_material_carries_the_designs_crystal_axis() {
    use crate::stone::analyze;
    use pleochroma_cut_core::StoneRenderEffects;
    use pleochroma_editor::solve_policy::design_to_gpu_planes_from_solved;

    let arg = MaterialArg::Named("Tourmaline".to_string());
    let mut design = testing::template();
    let analysis = analyze(&design);
    let solved = analysis.require_stone(&design).expect("a usable stone");
    let planes = design_to_gpu_planes_from_solved(&design, solved);

    let plain = resolve_scoring(&design, &Catalogue::default(), Some(&arg))
        .expect("resolves")
        .sized_gem(&design, &planes);
    assert_eq!(
        plain.c_axis,
        GemMaterial::by_name("Tourmaline").expect("built-in").c_axis,
        "no axis set: the built-in axis, untouched"
    );

    design.render_effects = StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: 0.0,
        c_axis_azimuth_deg: 0.0,
        ..StoneRenderEffects::default()
    };
    let scoring = resolve_scoring(&design, &Catalogue::default(), Some(&arg)).expect("resolves");
    let oriented = scoring.sized_gem(&design, &planes);
    assert_eq!(oriented.c_axis.to_array(), [0.0, 1.0, 0.0]);
    assert_ne!(oriented, plain);

    let diamond = MaterialArg::Named("Diamond".to_string());
    let iso = resolve_scoring(&design, &Catalogue::default(), Some(&diamond))
        .expect("resolves")
        .sized_gem(&design, &planes);
    assert_eq!(iso.c_axis, GemMaterial::diamond().c_axis);
}

mod scoring;
