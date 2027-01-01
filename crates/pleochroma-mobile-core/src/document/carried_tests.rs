//! Tests of the material a design file carries: it is the open document's own.

use std::sync::Arc;

use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::native::{CustomMaterialSnapshot, DesignExtras, design_to_string};

use super::*;
use crate::{
    platform::{PickedFile, Platform},
    platform_mock::MockPlatform,
};

/// A state holding the standard round brilliant.
fn brilliant() -> AppState {
    let platform: Arc<dyn Platform> = Arc::new(MockPlatform::default());
    let mut state = AppState::new(platform);
    new_from_template(&mut state, 1).expect("template 1 exists");
    state
}

/// The `.psdd` text of the open design cut from a custom material "Zorbium" of index `ri`.
fn zorbium_file(state: &AppState, ri: f64) -> String {
    let mut design = state.session.design.clone();
    design.material.name = Some("Zorbium".to_owned());
    let snapshot = CustomMaterialSnapshot::new(ri, 0.02, 0.008, Some(3.9), "trigonal", "uniaxial");
    design_to_string(
        &design,
        None,
        &DesignExtras {
            custom_material: Some(&snapshot),
            ..DesignExtras::default()
        },
    )
    .expect("a design serializes")
}

/// Fails if a file's material data replaces the session's material of that name, or stays in
/// the Stone tab after its design is closed.
#[test]
fn a_files_material_is_the_documents_own_and_goes_with_it() {
    let mut state = brilliant();
    let file = zorbium_file(&state, 1.76);
    let mine = GemMaterial::new_custom("Zorbium", 1.6, 0.0, 0.01, [0.0; 3]);
    state
        .props
        .register_custom(
            mine,
            Some(CustomMaterialSnapshot::new(
                1.6,
                0.0,
                0.01,
                None,
                "cubic",
                "isotropic",
            )),
        )
        .expect("registers");

    let picked = PickedFile {
        display_name: "z.psdd".to_owned(),
        bytes: file.into_bytes(),
    };
    open_picked(&mut state, vec![picked]).expect("opens");
    let selected = "Zorbium (from design file)";
    assert_eq!(
        state.session.design.material.name.as_deref(),
        Some(selected)
    );
    let own = state.props.snapshot_for("Zorbium").expect("still there");
    assert!((own.mean_ri - 1.6).abs() < 1e-6);
    let saved = save_bytes(&mut state).expect("saves");
    let text = String::from_utf8(saved.file.bytes).expect("text");
    assert!(!text.contains("from design file"), "{text}");
    let written = save_snapshot(&state).expect("carries data");
    assert!((written.mean_ri - 1.76).abs() < 1e-6);

    close_design(&mut state);
    assert!(state.props.find_custom(selected).is_none());
    assert!(state.props.find_custom("Zorbium").is_some());
}

/// Fails if a name nobody holds is saved without the warning the browser gives.
#[test]
fn a_material_without_data_is_saved_with_a_warning() {
    let mut state = brilliant();
    state.session.design.material.name = Some("Nobody Stone".to_owned());
    let saved = save_bytes(&mut state).expect("saves");
    let warning = saved.warning.expect("warned");
    assert!(
        warning.contains("'Nobody Stone' is not on this device"),
        "{warning}"
    );
}
