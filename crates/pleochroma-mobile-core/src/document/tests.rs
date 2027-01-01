//! Tests of the document module: creating, opening, saving and closing, over a
//! [`MockPlatform`] with temporary directories; the autosave's tests are in `autosave`.

use std::sync::Arc;

use pleochroma_cut_core::{
    Edit, PreformShape,
    native::{DesignExtras, design_to_string},
};
use pleochroma_editor::material::builtin_preset_names;

use super::*;
use crate::{
    platform::{PickedFile, Platform, mime},
    platform_mock::MockPlatform,
};

/// The autosave and the restore at a start.
mod autosave;

/// The smallest `.asc` the parser accepts.
const TINY_ASC: &str = "GemCad 5.0\ng 96 0.0\ny 4 y\nI 1.54\na -41.000000 0.64991234 92 n 1 84\n";

fn state() -> (AppState, Arc<MockPlatform>) {
    let mock = Arc::new(MockPlatform::default());
    (state_on(&mock), mock)
}

fn state_on(mock: &Arc<MockPlatform>) -> AppState {
    let platform: Arc<dyn Platform> = mock.clone();
    AppState::new(platform)
}

fn picked(name: &str, bytes: &[u8]) -> PickedFile {
    PickedFile {
        display_name: name.to_owned(),
        bytes: bytes.to_vec(),
    }
}

/// A state holding the standard round brilliant.
fn brilliant() -> (AppState, Arc<MockPlatform>) {
    let (mut state, mock) = self::state();
    new_from_template(&mut state, 1).expect("template 1 exists");
    (state, mock)
}

/// The design as the plain file text, without metadata (comparable across a save).
fn plain_text(state: &AppState) -> String {
    design_to_string(&state.session.design, None, &DesignExtras::default())
        .expect("a design serializes")
}

fn tier_count(state: &AppState) -> usize {
    state.session.design.tiers.len()
}

fn edit_girdle(state: &mut AppState, mm: f64) {
    state
        .session
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(mm),
        })
        .expect("the edit applies");
}

#[test]
fn an_opened_document_merges_slow_nudges_into_one_step() {
    let (mut state, _mock) = brilliant();
    let text = plain_text(&state);
    open_picked(&mut state, vec![picked("round.psdd", text.as_bytes())]).expect("the file opens");
    let tier = state
        .session
        .design
        .tiers
        .iter()
        .position(|tier| tier.angle_deg.abs() > 1.0 && tier.angle_deg.abs() < 89.0)
        .expect("a sloped tier");
    for at in [0, 1_400] {
        state
            .session
            .nudge_displayed_angles(&[tier], 0.5, std::time::Duration::from_millis(at))
            .expect("the nudge applies")
            .expect("the angle moves");
    }
    assert_eq!(state.session.history_position(), 1);
}

#[test]
fn cards_list_empty_first_and_every_template() {
    let cards = template_cards();
    assert_eq!(
        cards.len(),
        pleochroma_cut_core::templates::TEMPLATES.len() + 1
    );
    assert_eq!(cards[0].index, 0);
    assert_eq!(cards[0].name, "Empty Design");
    assert_eq!(cards[0].facets, 0);
    assert_eq!(
        cards[0].detail,
        pleochroma_editor::templates::EMPTY_DESCRIPTION
    );
    for (position, card) in cards.iter().enumerate() {
        assert_eq!(card.index, position);
        assert!(!card.name.is_empty() && !card.description.is_empty());
    }
    assert_eq!(cards[1].name, "Standard Round Brilliant");
    assert!(cards[1].facets > 30, "{} facets", cards[1].facets);
}

#[test]
fn a_template_replaces_the_design() {
    let (mut state, _mock) = self::state();
    let before = state.session.current_generation();
    state.selected_tier = Some(2);
    new_from_template(&mut state, 1).expect("template 1 exists");
    assert!(tier_count(&state) > 0);
    assert_eq!(state.document.origin, DocumentOrigin::Template { index: 1 });
    assert!(
        state.session.is_dirty(),
        "a design the user created is unsaved until the first save"
    );
    assert!(state.session.current_generation() > before);
    assert_eq!(state.selected_tier, None);
    assert_eq!(display_title(&state), "Standard Round Brilliant");
    assert!(state.document.has_design(&state.session.design));
}

#[test]
fn the_empty_card_and_the_start_up_design_differ_in_has_design() {
    let (mut state, _mock) = self::state();
    assert!(!state.document.has_design(&state.session.design));
    new_from_template(&mut state, 0).expect("the empty card");
    assert_eq!(tier_count(&state), 0);
    assert!(state.document.has_design(&state.session.design));
}

#[test]
fn an_unknown_template_is_an_error_and_keeps_the_design() {
    let (mut state, _mock) = brilliant();
    let tiers = tier_count(&state);
    let message = new_from_template(&mut state, 99).expect_err("no template 99");
    assert!(message.contains("99"), "{message}");
    assert_eq!(tier_count(&state), tiers);
}

#[test]
fn the_form_builds_each_shape() {
    let mut form = NewDesignForm {
        shape: PreformShapeChoice::Oval,
        length_over_width: 1.35,
        ..NewDesignForm::default()
    };
    let oval = form.to_spec().expect("valid");
    assert_eq!(oval.preform.shape, PreformShape::Cylinder { sides: 96 });
    assert_eq!(oval.preform.length_over_width, 1.35);

    form.shape = PreformShapeChoice::Round;
    let round = form.to_spec().expect("valid");
    assert_eq!(
        round.preform.length_over_width, 1.0,
        "round ignores the ratio"
    );

    form.shape = PreformShapeChoice::Rectangle;
    let rectangle = form.to_spec().expect("valid");
    assert_eq!(rectangle.preform.shape, PreformShape::Block);
    assert_eq!(rectangle.preform.length_over_width, 1.35);

    form.shape = PreformShapeChoice::Square;
    assert_eq!(
        form.to_spec().expect("valid").preform.length_over_width,
        1.0
    );
    for (position, shape) in PreformShapeChoice::ALL.into_iter().enumerate() {
        assert_eq!(
            usize::try_from(shape.index()).expect("shape indices are non-negative"),
            position
        );
        assert_eq!(PreformShapeChoice::from_index(shape.index()), Some(shape));
    }
}

#[test]
fn the_form_names_the_field_that_is_wrong() {
    let base = NewDesignForm::default();
    let bad_symmetry = NewDesignForm {
        gear_teeth: 80,
        symmetry_order: 3,
        ..base.clone()
    };
    assert!(
        bad_symmetry
            .to_spec()
            .expect_err("3 does not divide 80")
            .contains("80")
    );
    let zero_symmetry = NewDesignForm {
        symmetry_order: 0,
        ..base.clone()
    };
    assert!(zero_symmetry.to_spec().is_err());
    let bad_gear = NewDesignForm {
        gear_teeth: 0,
        ..base.clone()
    };
    assert!(bad_gear.to_spec().is_err());
    let bad_size = NewDesignForm {
        depth: f64::NAN,
        ..base.clone()
    };
    assert!(bad_size.to_spec().is_err());
    let bad_ratio = NewDesignForm {
        shape: PreformShapeChoice::Oval,
        length_over_width: -1.0,
        ..base.clone()
    };
    assert!(bad_ratio.to_spec().is_err());
    let bad_material = NewDesignForm {
        material_name: Some("Unobtainium".to_owned()),
        ..base
    };
    assert!(
        bad_material
            .to_spec()
            .expect_err("not built in")
            .contains("Unobtainium")
    );
    let good_material = NewDesignForm {
        material_name: Some("Diamond".to_owned()),
        ..base
    };
    let spec = good_material.to_spec().expect("a built-in material");
    assert_eq!(spec.material.name.as_deref(), Some("Diamond"));
}

fn raw<'a>(ratio: &'a str, width_mm: &'a str) -> RawNewDesignForm<'a> {
    RawNewDesignForm {
        shape_index: 1,
        ratio,
        gear_teeth: 80,
        symmetry: 4,
        mirror: false,
        material_index: 0,
        width_mm,
    }
}

#[test]
fn raw_form_values_are_parsed_with_a_decimal_comma() {
    let form = NewDesignForm::from_raw(&raw("1,35", " 7,5 ")).expect("valid");
    assert_eq!(form.shape, PreformShapeChoice::Oval);
    assert_eq!(form.length_over_width, 1.35);
    assert_eq!(form.width_mm, Some(7.5));
    assert_eq!(form.gear_teeth, 80);
    assert_eq!(form.symmetry_order, 4);
    assert!(!form.mirror);
    assert_eq!(form.material_name, None, "index 0 is (none)");
    assert!(form.to_spec().is_ok());

    let blank = NewDesignForm::from_raw(&raw("1.35", "")).expect("a blank width is fine");
    assert_eq!(blank.width_mm, None);

    let round = RawNewDesignForm {
        shape_index: 0,
        ..raw("not a number", "")
    };
    let form = NewDesignForm::from_raw(&round).expect("a round shape ignores the ratio");
    assert_eq!(form.length_over_width, 1.0);

    let material = RawNewDesignForm {
        material_index: 1,
        ..raw("1.35", "")
    };
    let form = NewDesignForm::from_raw(&material).expect("valid");
    assert_eq!(
        form.material_name,
        Some(builtin_preset_names()[1].clone()),
        "index 1 is the first built-in"
    );
}

#[test]
fn raw_form_values_that_are_wrong_name_the_field() {
    let ratio = NewDesignForm::from_raw(&raw("long", "")).expect_err("not a number");
    assert!(
        ratio.contains("Length over width") && ratio.contains("long"),
        "{ratio}"
    );
    let width = NewDesignForm::from_raw(&raw("1.35", "-2")).expect_err("negative");
    assert!(width.contains("Girdle width"), "{width}");
    let shape = RawNewDesignForm {
        shape_index: 9,
        ..raw("1.35", "")
    };
    assert!(NewDesignForm::from_raw(&shape).is_err());
    let symmetry = RawNewDesignForm {
        symmetry: -1,
        ..raw("1.35", "")
    };
    assert!(NewDesignForm::from_raw(&symmetry).is_err());
}

#[test]
fn creating_from_the_form_sets_the_stone_width() {
    let (mut state, _mock) = brilliant();
    let form = NewDesignForm {
        width_mm: Some(6.5),
        gear_teeth: 80,
        symmetry_order: 8,
        ..NewDesignForm::default()
    };
    new_from_form(&mut state, &form).expect("valid form");
    assert_eq!(tier_count(&state), 0);
    assert_eq!(state.session.design.girdle_diameter_mm, Some(6.5));
    assert_eq!(state.session.design.meta.gear_teeth, 80);
    assert_eq!(state.document.origin, DocumentOrigin::New);

    let bad = NewDesignForm {
        symmetry_order: 7,
        ..form
    };
    assert!(new_from_form(&mut state, &bad).is_err());
    assert_eq!(
        state.session.design.meta.gear_teeth, 80,
        "unchanged on error"
    );
}

/// A spec with a gear of 0 teeth, which the editors refuse.
fn gearless_spec() -> pleochroma_cut_core::FreshDesignSpec {
    let mut spec = NewDesignForm::default()
        .to_spec()
        .expect("the default form");
    spec.gear_teeth = 0;
    spec
}

/// A blank design from a spec with no gear teeth is refused with the core error text and
/// the open design stays as it was.
#[test]
fn new_from_spec_refuses_a_gearless_spec_and_keeps_the_design() {
    let (mut state, _mock) = brilliant();
    let before = plain_text(&state);
    let origin = state.document.origin.clone();
    let error = new_from_spec(&mut state, gearless_spec()).expect_err("no gear teeth");
    assert_eq!(
        error,
        pleochroma_cut_core::FreshDesignError::NoGearTeeth.to_string()
    );
    assert_eq!(plain_text(&state), before);
    assert_eq!(state.document.origin, origin);
}

/// A form with a gear of 0 teeth is refused by its own validation before any session is
/// built and the open design stays as it was.
#[test]
fn new_from_form_refuses_a_gearless_form_and_keeps_the_design() {
    let (mut state, _mock) = brilliant();
    let before = plain_text(&state);
    let form = NewDesignForm {
        gear_teeth: 0,
        ..NewDesignForm::default()
    };
    let error = new_from_form(&mut state, &form).expect_err("no gear teeth");
    assert!(error.contains("tooth count"), "{error}");
    assert_eq!(plain_text(&state), before);
}

#[test]
fn a_design_file_survives_open_save_open() {
    let (mut state, _mock) = brilliant();
    let saved = save_bytes(&mut state).expect("saves");
    assert_eq!(saved.file.mime, mime::PLEOCHROMA_DESIGN);
    assert_eq!(saved.file.suggested_name, "Standard Round Brilliant.psdd");
    assert_eq!(saved.warning, None);
    let first = plain_text(&state);

    let (mut other, _other_mock) = self::state();
    let report = open_picked(
        &mut other,
        vec![picked(&saved.file.suggested_name, &saved.file.bytes)],
    )
    .expect("opens");
    assert_eq!(report.label, "Standard Round Brilliant.psdd");
    assert!(!report.is_warning(), "{}", report.message());
    assert_eq!(plain_text(&other), first);
    assert!(!other.session.is_dirty());
    assert_eq!(
        other.document.asc_filename.as_deref(),
        Some("Standard Round Brilliant.asc")
    );
    assert!(
        !other.document.metadata.id.is_empty(),
        "the save stamped an id"
    );

    // The id is kept by the second save.
    let id = other.document.metadata.id.clone();
    save_bytes(&mut other).expect("saves again");
    assert_eq!(other.document.metadata.id, id);
}

#[test]
fn a_design_files_printed_figures_arrive_in_the_session_of_the_phone() {
    let (source, _source_mock) = brilliant();
    let printed = pleochroma::geometry::stone_metrics::ExternalProportions {
        lw: Some(1.05),
        ..pleochroma::geometry::stone_metrics::ExternalProportions::default()
    };
    let text = design_to_string(
        &source.session.design,
        Some(&printed),
        &DesignExtras::default(),
    )
    .expect("a design serializes");

    let (mut state, _mock) = self::state();
    open_picked(&mut state, vec![picked("figures.psdd", text.as_bytes())]).expect("opens");
    let held = state.session.printed_proportions().and_then(|p| p.lw);
    assert_eq!(held.map(f64::to_bits), Some(1.05_f64.to_bits()));
    assert!(!state.session.is_dirty());
    assert_eq!(state.session.history_position(), 0);

    // A bare `.asc` states no figures.
    open_picked(&mut state, vec![picked("x.asc", TINY_ASC.as_bytes())]).expect("opens");
    assert!(state.session.printed_proportions().is_none());
}

#[test]
fn saving_stamps_the_document_metadata() {
    let (mut state, _mock) = brilliant();
    assert_eq!(state.document.metadata.id.len(), 0);
    save_bytes(&mut state).expect("saves");
    assert_ne!(state.document.metadata.id.len(), 0);
    assert!(state.document.metadata.modified_at.ends_with('Z'));
    assert_ne!(state.document.metadata.created_at.len(), 0);
}

#[test]
fn mark_saved_makes_the_document_that_file() {
    let (mut state, _mock) = brilliant();
    edit_girdle(&mut state, 7.0);
    assert!(state.session.is_dirty());
    mark_saved(&mut state, "Mine.psdd");
    assert!(!state.session.is_dirty());
    assert_eq!(state.document.display_name.as_deref(), Some("Mine.psdd"));
    assert_eq!(state.document.asc_filename.as_deref(), Some("Mine.asc"));
    assert_eq!(
        state.document.origin,
        DocumentOrigin::Document {
            display_name: "Mine.psdd".to_owned()
        }
    );
    let saved = save_bytes(&mut state).expect("saves");
    assert_eq!(saved.file.suggested_name, "Mine.psdd");
}

#[test]
fn the_asc_export_opens_again() {
    let (state, _mock) = brilliant();
    let exported = asc_bytes(&state).expect("a template solves and exports");
    assert_eq!(exported.file.mime, mime::ASC);
    assert_eq!(exported.file.suggested_name, "Standard Round Brilliant.asc");
    assert_eq!(exported.warning, None);

    let (mut other, _other_mock) = self::state();
    let report = open_picked(
        &mut other,
        vec![picked(&exported.file.suggested_name, &exported.file.bytes)],
    )
    .expect("opens");
    assert_eq!(report.label, "Standard Round Brilliant.asc");
    assert_eq!(tier_count(&other), tier_count(&state));
    assert!(other.document.original_asc_text.is_some());
    assert_eq!(
        other.document.asc_filename.as_deref(),
        Some("Standard Round Brilliant.asc")
    );
}

/// Pins the words of a refused `.asc` export.
#[test]
fn a_refused_asc_export_of_the_phone_names_the_design() {
    let (mut state, _mock) = self::state();
    new_from_template(&mut state, 1).expect("template 1 exists");
    state.session.design.meta.headers = vec!["a\nb".to_owned()];
    let refused = asc_bytes(&state).expect_err("a header of two lines");
    assert!(
        refused
            .message
            .starts_with("Cannot write this design as .asc: header #"),
        "{refused}"
    );
}

/// The written `.asc` carries the baked cheater offset (an `.asc` has no field for it,
/// so it lives in the shifted indices), like every other file-writing export.
#[test]
fn the_asc_export_bakes_the_cheater_offsets_into_the_indices() {
    let (mut state, _mock) = brilliant();
    let plain = asc_bytes(&state).expect("exports").file.bytes;
    state.session.design.cheater_offsets_deg.insert(2, 1.875);
    let shifted = asc_bytes(&state).expect("exports").file.bytes;
    assert_ne!(plain, shifted, "the offset must reach the written indices");
}

#[test]
fn the_design_file_wins_and_the_rest_are_named() {
    let (state, _mock) = brilliant();
    let asc = asc_bytes(&state).expect("exports");
    let (mut origin, _origin_mock) = brilliant();
    let design = save_bytes(&mut origin).expect("saves");

    let (mut other, _other_mock) = self::state();
    let report = open_picked(
        &mut other,
        vec![
            picked("notes.txt", b"hello"),
            picked("a.asc", &asc.file.bytes),
            picked(&design.file.suggested_name, &design.file.bytes),
        ],
    )
    .expect("opens the design file");
    assert_eq!(report.label, design.file.suggested_name);
    assert_eq!(report.ignored, vec!["a.asc".to_owned()]);
    assert_eq!(report.skipped.len(), 1);
    assert!(report.skipped[0].contains("notes.txt"));
    assert!(report.is_warning());
    let message = report.message();
    assert!(message.contains("not opened: a.asc"), "{message}");
}

#[test]
fn bad_files_are_readable_errors_and_leave_the_design_alone() {
    let (mut state, _mock) = brilliant();
    let before = plain_text(&state);
    let generation = state.session.current_generation();

    let gem = open_picked(&mut state, vec![picked("x.gem", &[1, 2, 3])]).expect_err("not a .gem");
    assert!(
        gem.message
            .starts_with("Cannot open \"x.gem\": not a readable .gem file"),
        "{gem}"
    );
    let junk =
        open_picked(&mut state, vec![picked("y.psdd", b"hello")]).expect_err("not a design file");
    assert!(junk.message.contains("y.psdd"), "{junk}");
    let text = open_picked(&mut state, vec![picked("z.txt", b"hello")]).expect_err("no design");
    assert!(text.message.contains("z.txt"), "{text}");
    let empty = open_picked(&mut state, Vec::new()).expect_err("nothing picked");
    assert_ne!(empty.message.len(), 0);
    let map = open_picked(&mut state, vec![picked("sky.hdr", b"#?RADIANCE")])
        .expect_err("a map is no design");
    assert!(map.message.contains("is an HDR map"), "{map}");

    assert_eq!(plain_text(&state), before);
    assert_eq!(state.session.current_generation(), generation);
}

#[test]
fn an_unreadable_asc_file_is_called_by_its_name() {
    let (mut state, _mock) = self::state();
    let error = open_picked(
        &mut state,
        vec![picked("stone.asc", b"this is not a schedule")],
    )
    .expect_err("not a schedule");
    assert!(
        error
            .message
            .contains("\"stone.asc\" does not hold readable .asc cutting instructions: "),
        "{error}"
    );
}

#[test]
fn a_file_over_the_size_cap_is_refused() {
    let (mut state, _mock) = self::state();
    let big = vec![b'a'; 16 * 1024 * 1024 + 1];
    let error = open_picked(&mut state, vec![picked("big.asc", &big)]).expect_err("too large");
    assert!(error.message.contains("limited to 16 MiB"), "{error}");
}

#[test]
fn opening_replaces_the_design_and_forgets_the_selection() {
    let (mut state, _mock) = brilliant();
    state.selected_tier = Some(1);
    let before = state.session.current_generation();
    let report = open_picked(&mut state, vec![picked("x.asc", TINY_ASC.as_bytes())])
        .expect("the tiny schedule opens");
    assert_eq!(report.label, "x.asc");
    assert_eq!(tier_count(&state), 1);
    assert_eq!(state.selected_tier, None);
    assert!(state.session.current_generation() > before);
    assert!(!state.session.is_dirty());
    assert_eq!(
        state.document.origin,
        DocumentOrigin::Document {
            display_name: "x.asc".to_owned()
        }
    );
    // The file has no title line, so the title is the file's name without extension.
    assert_eq!(display_title(&state), "x");
}

#[test]
fn opening_records_a_recent_item() {
    let (mut state, _mock) = self::state();
    open_picked(&mut state, vec![picked("x.asc", TINY_ASC.as_bytes())]).expect("opens");
    let recent = &state.settings.recent;
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].title, "x");
    assert_eq!(
        recent[0].kind,
        crate::settings::RecentKind::Document {
            display_name: "x.asc".to_owned()
        }
    );
}

#[test]
fn a_clean_asc_report_reads_as_good_news() {
    let (mut state, _mock) = self::state();
    let report =
        open_picked(&mut state, vec![picked("x.asc", TINY_ASC.as_bytes())]).expect("opens");
    assert!(!report.is_warning());
    assert_eq!(report.message(), "Opened x.asc.");
}

#[test]
fn custom_materials_survive_a_new_design_and_never_shadow_a_built_in() {
    let (mut state, _mock) = self::state();
    let mut material = pleochroma::optics::materials::GemMaterial::all_materials()
        .into_iter()
        .next()
        .expect("there are built-ins");
    assert!(state.props.register_custom(material.clone(), None).is_err());
    material.name = "My Glass".to_owned();
    state
        .props
        .register_custom(material.clone(), None)
        .expect("a new name registers");
    state
        .props
        .register_custom(material, None)
        .expect("the same name replaces");
    assert_eq!(state.props.custom_materials.len(), 1);
    new_from_template(&mut state, 1).expect("template");
    assert_eq!(state.props.custom_materials.len(), 1);
}

#[test]
fn closing_a_design_returns_to_the_empty_start_state() {
    let (mut state, mock) = brilliant();
    edit_girdle(&mut state, 6.0);
    assert!(state.document.has_design(&state.session.design));
    assert!(state.session.is_dirty());
    autosave(&mut state).expect("the autosave writes");
    let note = mock.app_dirs().files.join("autosave").join("current.json");
    assert!(note.is_file());
    let generation = state.session.current_generation();
    state.selected_tier = Some(0);

    close_design(&mut state);

    assert!(!state.document.has_design(&state.session.design));
    assert_eq!(state.document.origin, DocumentOrigin::Startup);
    assert_eq!(tier_count(&state), 0);
    assert!(!state.session.is_dirty());
    assert_eq!(state.session.history().description_log(), [] as [String; 0]);
    assert_eq!(state.selected_tier, None);
    // Jobs in flight see a new generation, and the closed design does not come back.
    assert!(state.session.current_generation() > generation);
    assert!(!note.exists());
    autosave(&mut state).expect("nothing to write");
    assert!(!note.exists());
}

#[test]
fn every_offered_symmetry_fits_at_least_one_offered_gear() {
    for fold in SYMMETRY_CHOICES {
        assert!(
            GEAR_CHOICES.iter().any(|&gear| gear_fits(gear, fold)),
            "{fold}-fold fits no gear"
        );
    }
    assert!(gear_fits(120, 5) && gear_fits(84, 12) && !gear_fits(96, 5) && !gear_fits(120, 16));
}

#[test]
fn picking_a_gear_keeps_a_fitting_symmetry_and_lowers_one_that_does_not() {
    assert_eq!(symmetry_for_gear(96, 8), 8);
    assert_eq!(symmetry_for_gear(120, 16), 12);
    assert_eq!(symmetry_for_gear(64, 12), 8);
    assert_eq!(symmetry_for_gear(84, 5), 4);
}

#[test]
fn picking_a_symmetry_keeps_a_fitting_gear_and_moves_to_the_nearest_that_fits() {
    assert_eq!(gear_for_symmetry(8, 96), 96);
    assert_eq!(gear_for_symmetry(5, 96), 80);
    assert_eq!(gear_for_symmetry(3, 64), 72);
    assert_eq!(gear_for_symmetry(16, 120), 96);
    // 72 is 8 from both 80 and 64: the larger gear wins.
    assert_eq!(gear_for_symmetry(16, 72), 80);
    for fold in SYMMETRY_CHOICES {
        for gear in GEAR_CHOICES {
            assert!(
                gear_fits(gear_for_symmetry(fold, gear), fold),
                "{fold} on {gear}"
            );
            assert!(
                gear_fits(gear, symmetry_for_gear(gear, fold)),
                "{fold} on {gear}"
            );
        }
    }
}
