//! Tests of the material dialog's Color Pattern section against an in-memory vault.

use super::*;
use crate::{
    ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{
        color_pattern::store::{remove_pattern, save_pattern},
        optics::custom_materials::{
            refresh_draft_pattern,
            transaction::{DraftRevision, remove_saved_pattern},
        },
        rough_colour::{
            material_zones::{push_zone_section, zone_colors},
            test_store::{store_relative_zones, store_zones},
        },
    },
};
use glam::DVec3;
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    chromophore::{ChromophoreCatalogue, ColorRecipe, ResolvedBands, resolve},
    zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
};
use pleochroma_cut_core::{
    material::pattern::{PatternAxis, TemplateId, ZoneColor, template},
    rough_plan::zoned_plan::ZONING_FORMAT_VERSION,
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_vault::{
    db::sqlite::CustomMaterialParams,
    model::zoning::{MaterialPatternRow, MaterialZoningRow},
};
use std::sync::Mutex;

const BANDS: Option<&str> = Some("[[550.0,40.0,0.5]]");
const LOCKED_NOTE: &str = "Edit this color in the pattern editor.";

fn add_material(db: &Database, name: &str, bands: Option<&str>, recipe: Option<&str>) {
    db.save_custom_material(&CustomMaterialParams {
        name,
        refractive_index: 1.55,
        dispersion: 0.01,
        birefringence: 0.0,
        absorption_rgb: [0.0; 3],
        crystal_system: None,
        optical_character: None,
        biaxial_delta_beta_alpha: None,
        per_axis_dispersion_json: None,
        specific_gravity: None,
        color_recipe_json: recipe,
        dispersion_model_json: None,
        absorption_bands_json: bands,
        c_axis_tilt_deg: None,
        c_axis_azimuth_deg: None,
        c_axis_second_azimuth_deg: None,
        inclusion_families_json: None,
        structure_json: None,
        gem_data_json: None,
    })
    .expect("material saved");
}

fn save_watermelon(db: &Database, name: &str) {
    let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    for at in pattern.unsolved_colors() {
        assert!(pattern.set_color_bands(at, vec![[600.0, 40.0, 0.5]]));
    }
    save_pattern(db, name, &pattern, 7.0).expect("the pattern saves");
}

/// A Watermelon whose base zone has two colors.
fn save_two_colors(db: &Database, name: &str) {
    let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    for at in pattern.unsolved_colors() {
        assert!(pattern.set_color_bands(at, vec![[600.0, 40.0, 0.5]]));
    }
    pattern.base.color = PatternColor::Dichroic {
        along: ZoneColor::solved([50.0, 40.0, 30.0], vec![[600.0, 40.0, 0.5]]),
        across: ZoneColor::solved([60.0, 30.0, 120.0], vec![[500.0, 40.0, 0.3]]),
    };
    save_pattern(db, name, &pattern, 7.0).expect("the pattern saves");
}

fn zones() -> ZonedAbsorption {
    let absorber = |centre_nm: f32, peak: f32| {
        ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
            centre_nm, 40.0, peak,
        )]))
    };
    let mut zoned = ZonedAbsorption::new(absorber(480.0, 0.05));
    zoned.zones.push(Zone {
        shape: ZoneShape::CoaxialCylinder {
            axis_point: DVec3::new(0.0, -3.0, 0.0),
            axis_dir: DVec3::X,
            r_in: 0.0,
            r_out: 3.25,
        },
        absorption: absorber(600.0, 0.9),
    });
    zoned
}

fn section(db: &Database, name: &str, width: f32) -> Section {
    section_of(&read_section(db, name), name, width)
}

fn physics_json() -> String {
    let catalogue = ChromophoreCatalogue::global();
    let mut recipe = ColorRecipe::new("corundum", catalogue.data_version);
    recipe.set_amount("Cr", 0.3);
    let (tensor, _) = resolve(&recipe, catalogue).expect("ruby resolves");
    recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
    ColorMode::physics(recipe, [0.1, 0.2, 0.3])
        .try_to_json()
        .expect("serializes")
}

/// The state and the buttons of the section of `name`, as written numbers.
fn shown(db: &Database, name: &str) -> (i32, bool, bool, bool) {
    let decision = section(db, name, 7.0).decision;
    (
        decision.state,
        decision.buttons.add,
        decision.buttons.edit,
        decision.buttons.remove,
    )
}

/// The section of each kind of material, with its buttons, from
/// the vault the dialog reads. Fails when a built-in becomes editable, a stored pattern loses
/// Edit, or a stored pattern this build cannot read is offered "Add Pattern" (which would
/// overwrite it).
#[test]
fn the_dialog_section_shows_each_material_with_its_buttons() {
    let db = Database::new(Some(":memory:")).expect("in-memory vault");
    let bands = Some("[[550.0,40.0,0.5]]");
    add_material(&db, "Bands", bands, None);
    add_material(&db, "Melon", bands, None);
    save_watermelon(&db, "Melon");
    add_material(&db, "No Bands", None, None);
    add_material(&db, "Recipe", bands, Some(&physics_json()));
    add_material(&db, "Damaged", bands, None);
    db.save_material_pattern(&MaterialPatternRow {
        material_name: "Damaged".to_owned(),
        pattern_json: "not a pattern".to_owned(),
        version: 1,
    })
    .expect("row saved");

    assert_eq!(shown(&db, "Bands"), (0, true, false, false));
    assert_eq!(shown(&db, "Melon"), (1, false, true, true));
    assert_eq!(shown(&db, "Ametrine"), (2, false, false, false));
    assert_eq!(shown(&db, "No Bands"), (3, false, false, false));
    assert_eq!(shown(&db, "Sapphire"), (4, false, false, false));
    assert_eq!(shown(&db, "Recipe"), (4, false, false, false));
    assert_eq!(shown(&db, "Damaged"), (1, false, true, true));
    // The callbacks ask the same decision: nothing opens over a stored pattern, and there is
    // nothing to remove without one.
    let refused = |name: &str, button| refusal(&read_section(&db, name), name, button);
    assert!(refused("Melon", SectionButton::Add).is_some());
    assert!(refused("Damaged", SectionButton::Add).is_some());
    assert_eq!(refused("Melon", SectionButton::Edit), None);
    assert!(refused("Bands", SectionButton::Remove).is_some());
    assert_eq!(refused("Bands", SectionButton::Add), None);
    assert_eq!(
        section(&db, "Ametrine", 7.0).summary,
        "Built-in color zones. Save a copy under a new name to change them."
    );
    let damaged = section(&db, "Damaged", 7.0).summary;
    assert!(
        damaged.starts_with("The color pattern of 'Damaged' cannot be used"),
        "{damaged}"
    );
}

/// The stored kinds beside patterns: a fantasy color, zones without a pattern, an unreadable
/// zoning row and a base with two colors.
#[test]
fn the_section_shows_stored_zones_and_two_colors() {
    let db = Database::new(Some(":memory:")).expect("in-memory vault");
    // A fantasy color mode is a plain color.
    let fantasy = ColorMode::fantasy([0.1, 0.2, 0.3])
        .try_to_json()
        .expect("encodes");
    add_material(&db, "Fantasy", BANDS, Some(&fantasy));
    assert_eq!(shown(&db, "Fantasy"), (0, true, false, false));

    add_material(&db, "Zones", BANDS, None);
    store_zones(&db, "Zones", &zones());
    assert_eq!(shown(&db, "Zones"), (1, false, true, true));
    let zoned = section(&db, "Zones", 7.0);
    assert_eq!(
        zoned.summary,
        "Stored color zones \u{b7} 2 zones \u{b7} fixed in mm"
    );
    assert_eq!(zoned.swatches.len(), 2);

    add_material(&db, "Relative", BANDS, None);
    store_relative_zones(&db, "Relative", &zones(), 6.5);
    let stored = read_section(&db, "Relative");
    let relative = section_of(&stored, "Relative", 12.0);
    assert!(
        relative.summary.ends_with("scales with stone size"),
        "{}",
        relative.summary
    );
    let listed = zone_colors(stored.zoning(), "Relative", 12.0);
    assert_eq!(relative.swatches, listed);

    add_material(&db, "Bad Zones", BANDS, None);
    db.save_material_zoning(&MaterialZoningRow {
        material_name: "Bad Zones".to_owned(),
        zoned_json: "{ not json".to_owned(),
        relative_to_stone: false,
        version: ZONING_FORMAT_VERSION,
    })
    .expect("row saved");
    assert_eq!(shown(&db, "Bad Zones"), (0, true, false, false));

    add_material(&db, "Two Colors", BANDS, None);
    save_two_colors(&db, "Two Colors");
    assert!(section(&db, "Two Colors", 7.0).base_locked);
    add_material(&db, "Melon", BANDS, None);
    save_watermelon(&db, "Melon");
    assert!(!section(&db, "Melon", 7.0).base_locked);
}

/// What the section shows comes from the value alone.
#[test]
fn the_section_is_built_from_one_read() {
    let db = Database::new(Some(":memory:")).expect("in-memory vault");
    add_material(&db, "Melon", BANDS, None);
    save_watermelon(&db, "Melon");
    let stored = read_section(&db, "Melon");
    remove_pattern(&db, "Melon").expect("removed");

    let before = section_of(&stored, "Melon", 7.0);
    assert_eq!(before.decision.state, STATE_HAS_PATTERN);
    assert!(before.decision.buttons.edit && before.decision.buttons.remove);
    assert_eq!(
        before.summary,
        "Watermelon \u{b7} 2 zones \u{b7} scales with stone size"
    );
    assert_eq!(before.swatches.len(), 2);

    let after = section(&db, "Melon", 7.0);
    assert_eq!(after.decision.state, 0);
    assert!(after.decision.buttons.add);
}

/// The window is given the value that was read, and shows nothing else.
#[test]
fn a_removed_pattern_is_gone_from_the_section_at_once() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("temporary vault directory");
        let path = folder.path().join("vault.sqlite");
        let db =
            Database::new(Some(path.to_str().expect("a UTF-8 path"))).expect("file-backed vault");
        add_material(&db, "Melon", BANDS, None);
        save_watermelon(&db, "Melon");
        add_material(&db, "Two Colors", BANDS, None);
        save_two_colors(&db, "Two Colors");

        let ui = MainWindow::new().expect("the main window is built");
        let model = ui.global::<ViewportModel>();
        let zoning = ui.global::<Zoning>();
        model.set_material_editor_open(true);
        model.set_material_draft_source("Melon".into());
        let stored = read_section(&db, "Melon");
        let ctx = Mutex::new(RenderContext::default());
        push_zone_section(&ui, "Melon", &stored, 0.0);
        assert_eq!(zoning.get_pattern_state(), 1);
        assert!(zoning.get_material_relative_to_stone());
        assert_eq!(zoning.get_base_color_locked_note(), "");

        let mut draft = DraftRevision::capture(&db, "Melon").expect("a draft");
        remove_saved_pattern(&mut draft, &db).expect("removed");
        let after = read_section(&db, "Melon");
        refresh_draft_pattern(&ui, "Melon", &after, &ctx);
        assert_eq!(zoning.get_pattern_state(), 0);
        assert!(zoning.get_pattern_can_add());

        refresh_draft_pattern(&ui, "Other", &stored, &ctx);
        assert_eq!(zoning.get_pattern_state(), 0, "another material is open");
        model.set_material_editor_open(false);
        refresh_draft_pattern(&ui, "Other", &stored, &ctx);
        assert_eq!(zoning.get_pattern_state(), 1);

        push_zone_section(&ui, "Two Colors", &read_section(&db, "Two Colors"), 0.0);
        assert_eq!(zoning.get_base_color_locked_note(), LOCKED_NOTE);

        push_zone_section(&ui, "Ametrine", &StoredSection::default(), 0.0);
        assert_eq!(zoning.get_pattern_state(), 2);
        assert!(!zoning.get_material_relative_to_stone());
        assert_eq!(zoning.get_base_color_locked_note(), "");
    });
}
