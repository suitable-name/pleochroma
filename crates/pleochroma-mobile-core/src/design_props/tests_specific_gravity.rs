//! A custom material's specific gravity: one conversion shared with the editor and the web
//! app, and the carat figure it gives in the Checks tab and on the cutting sheet.
//!
//! The stone is a box worked out by hand: a `2 x 2 x 2` rough (model units) with one table at
//! mast 0.5 is `2 x 2 x 1.5 = 6` units^3, and at a girdle width of 8 mm (4 mm per unit) that
//! is `6 * 64 = 384` mm^3. A carat is 0.2 g, so the weight is `384 * SG / 200` carats.

use std::{
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use pleochroma::{geometry::meet_solver::MeetConstraint, optics::materials::GemMaterial};
use pleochroma_cut_core::{ConstraintTier, Design, MaterialSelection, PreformSpec};
use pleochroma_formats::native::CustomMaterialSnapshot;
use pleochroma_web_core::{
    custom_material_store::commit::stored_for_save, document_material::specific_gravities,
};

use super::*;
use crate::{
    app_state::AppState,
    cutting::cutting_sheet_html,
    design_state::{Installed, begin_solve, install, run_solve},
    platform::Platform,
    platform_mock::MockPlatform,
};

fn snapshot(specific_gravity: Option<f64>) -> CustomMaterialSnapshot {
    CustomMaterialSnapshot::new(1.76, 0.02, 0.008, specific_gravity, "trigonal", "uniaxial")
}

/// The solved box, 8 mm wide, cut from `material`, with the custom material "Zorbium" of the
/// data `custom` in the session.
fn solved_box(material: &str, custom: Option<CustomMaterialSnapshot>) -> AppState {
    let platform: Arc<dyn Platform> = Arc::new(MockPlatform::default());
    let mut state = AppState::new(platform);
    let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers.push(ConstraintTier {
        angle_deg: 0.0,
        name: "T".to_owned(),
        indices: Vec::new(),
        constraint: MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    design.girdle_diameter_mm = Some(8.0);
    design.material = MaterialSelection {
        name: Some(material.to_owned()),
        ..MaterialSelection::default()
    };
    state.session.design = design;
    if custom.is_some() {
        let gem = GemMaterial::new_custom("Zorbium", 1.76, 0.02, 0.008, [0.0; 3]);
        state.props.register_custom(gem, custom).expect("registers");
    }
    let job = begin_solve(&mut state).expect("a design with no answer gets a job");
    let response = run_solve(&job, &AtomicBool::new(false));
    let installed = install(
        &mut state,
        job.generation,
        response,
        Duration::from_millis(5),
    );
    assert_eq!(installed, Installed::Applied);
    state
}

/// Fails if `PropsState::custom_specific_gravity` carries its own
/// filter and mapping again instead of calling the editor's.
#[test]
fn the_specific_gravity_pairs_come_from_the_editors_conversion() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/design_props.rs");
    let source = std::fs::read_to_string(path)
        .expect("the module's source")
        .replace('\r', "");
    let start = source
        .find("pub fn custom_specific_gravity(")
        .expect("the method");
    let body = &source[start..];
    let body = &body[..body.find("\n    }\n").expect("the method ends")];
    assert!(
        body.contains("material_lookup::custom_specific_gravity("),
        "{body}"
    );
    assert!(!body.contains("filter_map"), "{body}");
}

/// A mixed-case name keeps its case on the phone and in the
/// browser, and a material without a specific gravity gives no pair on either. Fails if a pair
/// is lost, renamed, changed or invented.
#[test]
fn phone_and_browser_project_the_same_specific_gravities() {
    let mut props = PropsState::default();
    let mut records = Vec::new();
    for (name, specific_gravity) in [("Zorbium", Some(3.9)), ("Quietite", None)] {
        let gem = GemMaterial::new_custom(name, 1.76, 0.02, 0.008, [0.0; 3]);
        props
            .register_custom(gem, Some(snapshot(specific_gravity)))
            .expect("registers");
        records.push(stored_for_save(
            pleochroma_editor::material_editor::LibraryMaterialRecord {
                name: name.to_owned(),
                refractive_index: 1.76,
                specific_gravity: specific_gravity.map(|_| 3.9),
                ..Default::default()
            },
            None,
            None,
        ));
    }
    assert_eq!(
        props.custom_specific_gravity(),
        vec![("Zorbium".to_owned(), 3.9)]
    );
    let web = specific_gravities(None, &records);
    assert_eq!(web.len(), 1);
    assert_eq!(web[0].0, "Zorbium");
    assert!((web[0].1 - 3.9).abs() < 1e-6, "{web:?}");
}

/// The readout and the printed sheet rate the 384 mm^3 box with the
/// custom SG 3.9 (`384 * 3.9 / 200 = 7.488` ct), whatever case the design names it in. Fails if
/// the sheet or the readout drops the pair (no weight) or changes it.
#[test]
fn a_custom_gravity_weighs_the_box_in_the_readout_and_on_the_sheet() {
    let state = solved_box("ZORBIUM", Some(snapshot(Some(3.9))));
    assert_eq!(checks(&state).carat.as_deref(), Some("7.4880 ct (est.)"));
    let sheet = cutting_sheet_html(&state, "October 2026").expect("sheet");
    assert!(sheet.contains("7.49 ct at 8.00 mm wide"), "{sheet}");
}

/// Without a recorded specific gravity no weight is made up, while
/// the built-in control (diamond, SG 3.52: `384 * 3.52 / 200 = 6.7584` ct) still weighs.
#[test]
fn a_missing_gravity_stays_missing_and_a_built_in_one_still_weighs() {
    let state = solved_box("Zorbium", Some(snapshot(None)));
    assert_eq!(checks(&state).carat, None);
    let sheet = cutting_sheet_html(&state, "October 2026").expect("sheet");
    assert!(!sheet.contains("Carat weight"), "{sheet}");

    let state = solved_box("Diamond", None);
    assert_eq!(checks(&state).carat.as_deref(), Some("6.7584 ct (est.)"));
    let sheet = cutting_sheet_html(&state, "October 2026").expect("sheet");
    assert!(sheet.contains("6.76 ct at 8.00 mm wide"), "{sheet}");
}
