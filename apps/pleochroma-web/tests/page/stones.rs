//! The retarget lessons' stone (the Rich Teaching Design in sapphire) and the Retarget dialog
//! driven to a checked proposal for quartz, which the lesson promises is valid.

use pleochroma_cut_core::{
    design::Design,
    native::{CustomMaterialSnapshot, DesignExtras, design_to_string},
    templates::TEMPLATES,
};
use pleochroma_web::{RetargetModel, harness::Page};
use slint::{ComponentHandle, Model};

/// The name of [`custom_stone`]'s material.
pub const CUSTOM_NAME: &str = "Tilted Test Stone";

/// The Rich Teaching Design cut in the material called `material`.
pub fn rich(material: &str) -> Design {
    let spec = &TEMPLATES[4];
    let fresh = spec.fresh_spec(spec.default_material_selection());
    let empty = Design::try_fresh_from_spec(fresh).expect("the template's schedule is valid");
    let mut design = Design::new(empty.preform, empty.meta, spec.tiers());
    design.material = empty.material;
    design.material.name = Some(material.to_owned());
    design
}

/// The design file of the sapphire stone.
pub fn sapphire_stone() -> String {
    design_to_string(&rich("Sapphire"), None, &DesignExtras::default()).expect("the design saves")
}

/// The same stone in a custom material like sapphire, carried by the file, with a default
/// Crystal Axis of its own when `axis`.
pub fn custom_stone(axis: bool) -> String {
    let plain =
        CustomMaterialSnapshot::new(1.768, 0.008, 0.018, None, "Trigonal", "UniaxialNegative");
    let snapshot = if axis {
        plain.with_default_orientation(Some(30.0), Some(120.0), None)
    } else {
        plain
    };
    let extras = DesignExtras {
        custom_material: Some(&snapshot),
        ..DesignExtras::default()
    };
    design_to_string(&rich(CUSTOM_NAME), None, &extras).expect("the design saves")
}

/// Picks the material starting with `name` in the open dialog without telling the app.
pub fn pick_target(page: &Page, name: &str) {
    let model = page.ui().global::<RetargetModel>();
    let index = model
        .get_material_options()
        .iter()
        .position(|option| option.starts_with(name))
        .unwrap_or_else(|| panic!("no material {name}"));
    model.set_target_material_index(i32::try_from(index).expect("an index"));
    model.set_target_ri_override_text("".into());
}

/// Opens the dialog and lets the Worker check the change to quartz.
pub fn propose_quartz(page: &Page) {
    let model = page.ui().global::<RetargetModel>();
    model.invoke_open();
    page.wait_ms(300);
    page.workers().finish_solves();
    pick_target(page, "Quartz");
    model.invoke_proposal_changed();
    page.wait_ms(300);
    page.workers().finish_solves();
    page.wait_ms(300);
    assert!(model.get_can_apply(), "the lesson's change is valid");
}
