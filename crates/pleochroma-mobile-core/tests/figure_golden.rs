//! The figure golden on the phone's target: the six recorded stones measured by this build and
//! compared by the shared comparator. The record is part of the test binary, so a device needs
//! the binary alone.

use pleochroma_figure_golden::{
    driver::{RECORDED, verify},
    evidence::{control_evidence, run_evidence},
};

/// All six stones run on this target and every field is within its bound.
/// Fails without a record, with the sentence that says how to write it, and for a figure
/// beyond its bound.
#[test]
fn figures_match_the_golden_on_this_target() {
    match verify(RECORDED) {
        Ok(report) => println!("{report}"),
        Err(report) => panic!("{report}"),
    }
}

/// Saves the complete comparison to stdout when selected explicitly for target evidence.
#[test]
#[ignore = "capture the full per-case evidence on the selected target"]
fn figure_golden_evidence() {
    let report = run_evidence(RECORDED).expect("the embedded golden is valid");
    println!("figure-golden-evidence {}", serde_json::to_string(&report).expect("encode the evidence"));
    assert!(report.passes(), "the evidence contains a failed or missing observation");
}

macro_rules! control {
    ($name:ident, $id:literal) => {
        #[test]
        fn $name() {
            let evidence = control_evidence(RECORDED, $id).expect("exactly the named field fails");
            println!("figure-golden-control {}", serde_json::to_string(&evidence).expect("encode the control"));
        }
    };
}

control!(figure_golden_control_plate, "plate");
control!(figure_golden_control_roof, "roof");
control!(figure_golden_control_pentalume_sapphire, "pentalume_sapphire");
control!(figure_golden_control_peridot_trefoil, "peridot_trefoil");
control!(figure_golden_control_emerald_estuary, "emerald_estuary");
control!(figure_golden_control_round_brilliant_zircon, "round_brilliant_zircon");

