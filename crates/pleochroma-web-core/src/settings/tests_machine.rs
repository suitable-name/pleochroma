//! The Faceting Machine preference in the session payload.

use super::SessionPayload;
use crate::scene::MachineSpec;
use pleochroma::optics::raytracer::surface::FacetingMachine;

/// A payload as the page wrote it before the Faceting Machine preference existed: no
/// `faceting_machine` key.
const PAYLOAD_WITHOUT_MACHINE: &str = r#"{"render":{"material":"Sapphire","exposure":1.25},"design_name":null,"design_unsaved":false,"auto_solve_budget_ms":300,"settings_version":1,"preferences":{"snap_off":false,"interface":"simple"}}"#;

#[test]
fn a_payload_without_a_machine_loads_the_plain_machine() {
    let payload = SessionPayload::from_json(PAYLOAD_WITHOUT_MACHINE).expect("parses");
    assert_eq!(payload.faceting_machine, MachineSpec::default());
    assert_eq!(
        payload.faceting_machine.to_machine(),
        FacetingMachine::DEFAULT
    );
}

#[test]
fn the_machine_round_trips_through_the_payload() {
    let machine = FacetingMachine {
        arm_offset_deg: 12.0,
        mast_distance_mm: 30.0,
        ..FacetingMachine::DEFAULT
    };
    let payload = SessionPayload {
        faceting_machine: MachineSpec::from_machine(&machine),
        ..SessionPayload::default()
    };
    let json = payload.to_json().expect("writes");
    assert!(json.contains("\"faceting_machine\""), "{json}");
    let back = SessionPayload::from_json(&json).expect("parses");
    assert_eq!(back.faceting_machine.arm_offset_deg, 12.0);
    assert_eq!(back.faceting_machine.mast_distance_mm, 30.0);
    assert_eq!(back.faceting_machine, payload.faceting_machine);
    assert_eq!(back, payload);
}

/// A hand-edited payload is rebuilt through the editor's rules on load: a part that is not
/// usable falls back to the plain machine's value while the valid parts stay.
#[test]
fn a_hand_edited_machine_falls_back_per_part_on_load() {
    // An arm offset past its clamp, a lap without a radius and a sweep that runs backwards.
    let payload = SessionPayload::from_json(
        r#"{"faceting_machine":{"arm_offset_deg":500.0,"lap_radius_mm":0.0,"mast_distance_mm":30.0,"sweep_inner_mm":90.0,"sweep_outer_mm":40.0}}"#,
    )
    .expect("parses");
    let machine = payload.faceting_machine.to_machine();
    assert_eq!(machine.arm_offset_deg, 360.0);
    assert_eq!(
        machine.lap_radius_mm,
        FacetingMachine::DEFAULT.lap_radius_mm
    );
    assert_eq!(machine.mast_distance_mm, 30.0, "the valid part is kept");
    assert_eq!(machine.sweep.inner_mm, 40.0);
    assert_eq!(machine.sweep.outer_mm, 90.0);

    // Non-finite numbers fall back per part too.
    let unusable = MachineSpec {
        arm_offset_deg: f32::NAN,
        lap_radius_mm: -4.0,
        mast_distance_mm: f32::INFINITY,
        sweep_inner_mm: 90.0,
        sweep_outer_mm: 40.0,
    };
    let machine = super::sanitize_machine(unusable).to_machine();
    assert_eq!(
        machine.arm_offset_deg,
        FacetingMachine::DEFAULT.arm_offset_deg
    );
    assert_eq!(
        machine.lap_radius_mm,
        FacetingMachine::DEFAULT.lap_radius_mm
    );
    assert_eq!(
        machine.mast_distance_mm,
        FacetingMachine::DEFAULT.mast_distance_mm
    );
    assert_eq!(machine.sweep.inner_mm, 40.0);
    assert_eq!(machine.sweep.outer_mm, 90.0);
}
