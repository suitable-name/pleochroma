//! The records with array members that kernels read in place, the oriented phase table
//! and the RNG check's output record. This is a child of `shader_array_rule_table_tests`.

use naga::TypeInner;

use super::{
    ArrayRuleKind, Scanned, assert_moved_to_table, assert_no_array_or_pointer_argument, code,
    scan_all, units_declaring,
};

/// The variable names of the former local copies and scratch arrays of this leaf.
const COPY_NAMES: [&str; 7] = ["phase_ch", "per_channel", "rec", "chan", "raw", "c", "case"];

/// The record and case structs with array members that no kernel loads whole.
const RECORDS: [&str; 12] = [
    "EwRayChan",
    "EwHit",
    "RngRecord",
    "NeeHgScatterCase",
    "NeeGroundCase",
    "AbsorptionCase",
    "ScatterOrExtinguishCase",
    "OrientedCase",
    "BraggCase",
    "GpuInclusionBlock",
    "GpuGemMaterial",
    "GpuWhittedParams",
];

/// The member counts of `EwRayChan` and `RngRecord`: the layouts the host twins pin stay as they
/// are, so the leaf changes no declaration. `EwRayChan` has six members.
const EW_RAY_CHAN_MEMBERS: usize = 6;
/// `RngRecord` has fifteen members: eight scalars and seven arrays.
const RNG_RECORD_MEMBERS: usize = 15;

/// The member count of the struct `name` in `scanned`, when it declares it.
fn member_count(scanned: &Scanned, name: &str) -> Option<usize> {
    scanned
        .module()
        .types
        .iter()
        .find_map(|(_, ty)| match &ty.inner {
            TypeInner::Struct { members, .. } if ty.name.as_deref() == Some(name) => {
                Some(members.len())
            }
            _ => None,
        })
}

/// No scanned unit holds a local or parameter named like the former copies
/// (`phase_ch`, `per_channel`, `rec`, `chan`, `raw`, `c`, `case`) and no expression yields one of
/// the record or case structs with array members; every such struct is declared in a scanned
/// unit, so a renamed struct fails here instead of passing; `RngRecord` and `EwRayChan` keep
/// their member counts. A build with `let c = cases[idx];` over an array-carrying case, `var rec:
/// RngRecord` or a by-pointer `per_channel` fails.
#[test]
fn no_kernel_copies_a_record_with_arrays_or_keeps_a_scratch_array() {
    let scan = scan_all();
    let mut declared = std::collections::BTreeSet::new();
    for scanned in scan {
        for violation in scanned.violations() {
            let named = violation
                .name
                .as_deref()
                .is_some_and(|n| COPY_NAMES.contains(&n));
            let by_form = matches!(
                violation.kind,
                ArrayRuleKind::Local | ArrayRuleKind::Argument
            );
            assert!(!(named && by_form), "{violation}");
            let record = RECORDS.iter().any(|r| violation.ty == *r);
            assert!(
                !(record && violation.kind == ArrayRuleKind::Value),
                "{violation}"
            );
        }
        for name in &RECORDS {
            if member_count(scanned, name).is_some() {
                declared.insert(*name);
            }
        }
        if let Some(count) = member_count(scanned, "RngRecord") {
            assert_eq!(
                count, RNG_RECORD_MEMBERS,
                "{}: RngRecord members",
                scanned.unit
            );
        }
        if let Some(count) = member_count(scanned, "EwRayChan") {
            assert_eq!(
                count, EW_RAY_CHAN_MEMBERS,
                "{}: EwRayChan members",
                scanned.unit
            );
        }
    }
    for name in &RECORDS {
        assert!(declared.contains(name), "no scanned unit declares {name}");
    }
}

/// The per-channel oriented phases are the private table `ORI_PHASE`, written by
/// `ori_channel_phases`, which takes no pointer and no array; the NEE piece and the commit read
/// the table. A build with the `per_channel` pointer parameter or a local `phase_ch` fails.
#[test]
fn the_oriented_phases_live_in_one_private_table_written_by_ori_channel_phases() {
    let scan = scan_all();
    assert_moved_to_table(
        scan,
        &["per_channel", "phase_ch"],
        &[],
        "ORI_PHASE",
        "array<f32, 8>",
    );
    let units = units_declaring(scan, "ori_channel_phases");
    assert_no_array_or_pointer_argument(&units, "ori_channel_phases");
    for scanned in units {
        let text = code(scanned.source);
        assert!(
            text.contains("var<private> ORI_PHASE: array<f32, 8> = array<f32, 8>();"),
            "{}: ORI_PHASE has no initialiser",
            scanned.unit
        );
        assert!(
            !text.contains("scatter_phases["),
            "{}: a second table",
            scanned.unit
        );
    }
}

/// The RNG check writes its record field by field into the output binding. The unit has
/// no `RngRecord()` constructor and no `var rec`; the GPU test `rng_check` (against the CPU) holds
/// the output bytes.
#[test]
fn the_rng_check_writes_its_record_into_the_output_binding() {
    let text = code(include_str!("../../../shaders/rng_equivalence.wgsl"));
    assert!(!text.contains("RngRecord()"), "a RngRecord constructor");
    assert!(!text.contains("var rec"), "a local record");
    assert!(text.contains("out_records[idx].lambdas[k] ="));
}
