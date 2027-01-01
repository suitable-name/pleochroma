//! Which harness records count as evidence.

use pleochroma_build::{shader_emit, shader_inputs};

use super::*;
use crate::renderer::harness_summary::unit_digests_array_json;

/// One mutation of a record, for the table of deviations.
type RecordEdit = fn(&mut HarnessRecord);

const DRIVER: &str = "radv";
const DRIVER_INFO: &str = "Mesa 26.0";

fn expected() -> ExpectedBuild {
    ExpectedBuild::of_this_build(DRIVER, DRIVER_INFO)
}

fn complete() -> HarnessRecord {
    let expected = expected();
    HarnessRecord {
        schema: HARNESS_SCHEMA,
        date: "2026-12-15".to_owned(),
        build_id: expected.build_id,
        version: expected.version,
        source_hash: expected.source_hash,
        shader_unit_digests: expected.shader_unit_digests,
        adapter: "AMD Radeon 780M (IntegratedGpu, backend=Vulkan)".to_owned(),
        adapter_driver: DRIVER.to_owned(),
        adapter_driver_info: DRIVER_INFO.to_owned(),
        adapter_features: vec!["SHADER_F16".to_owned()],
        enabled_features: vec!["gpu".to_owned(), "gpu-self-test".to_owned()],
        suite: "full".to_owned(),
        verdict: RunVerdict {
            passed: true,
            qualified: true,
        },
        build_checks: BuildChecks {
            shader_diagnostic: false,
            numerical_dependency_verified: true,
        },
        skipped_checks: Vec::new(),
    }
}

/// A matching, complete, qualified record is accepted.
#[test]
fn a_matching_complete_record_qualifies() {
    assert_eq!(qualifies(&complete(), &expected()), Ok(()));
    assert!(
        !expected().shader_unit_digests.is_empty(),
        "the build lists its WGSL units"
    );
}

/// Editing one WGSL input with the version fixed changes a unit digest, and the previous
/// record is refused; so is each other deviation from the expected build, driver or run.
#[test]
fn every_deviation_from_the_expected_run_is_refused() {
    let mut edited = complete();
    edited.shader_unit_digests[0].digest.push('0');
    assert!(qualifies(&edited, &expected()).is_err(), "edited WGSL unit");

    let cases: [(&str, RecordEdit); 11] = [
        ("schema 1", |r| r.schema = 1),
        ("unknown schema", |r| r.schema = HARNESS_SCHEMA + 1),
        ("missing adapter", |r| r.adapter.clear()),
        ("unavailable adapter", |r| {
            r.adapter = "unavailable".to_owned();
        }),
        ("skipped required check", |r| {
            r.skipped_checks.push(SkippedCheck {
                name: "real_gpu".to_owned(),
                reason: "adapter unavailable".to_owned(),
            });
        }),
        ("wrong driver", |r| r.adapter_driver = "nvidia".to_owned()),
        ("wrong driver info", |r| r.adapter_driver_info.push('x')),
        ("other source", |r| r.source_hash.push('0')),
        ("other version", |r| r.version.push('0')),
        ("focused suite", |r| {
            r.suite = "transport_regressions".to_owned();
        }),
        ("diagnostic shaders", |r| {
            r.build_checks.shader_diagnostic = true;
        }),
    ];
    for (name, mutate) in cases {
        let mut record = complete();
        mutate(&mut record);
        assert!(
            qualifies(&record, &expected()).is_err(),
            "{name} is accepted"
        );
    }
    for mutate in [
        (|r: &mut HarnessRecord| r.verdict.passed = false) as fn(&mut HarnessRecord),
        |r| r.verdict.qualified = false,
        |r| r.build_checks.numerical_dependency_verified = false,
        |r| r.build_id.push('0'),
    ] {
        let mut record = complete();
        mutate(&mut record);
        assert!(qualifies(&record, &expected()).is_err());
    }
}

/// The unit digests the production digest builder gives the shipped shader inputs, with
/// `edited` (if any) changed by one appended line.
fn built_digests(edited: Option<&str>) -> Vec<UnitDigest> {
    let read = |name: &str| {
        let text = shader_inputs::embedded(name);
        if Some(name) == edited {
            format!("{text}\n// one changed input\n")
        } else {
            text.to_owned()
        }
    };
    let (_, digests) = shader_emit::generate_with_digests(&read, &mut |_, _| {}, true, "")
        .expect("the shipped inputs assemble");
    digests
        .into_iter()
        .map(|(unit, digest)| UnitDigest { unit, digest })
        .collect()
}

/// The record a run of the build `metadata` with the unit digests `units` writes, with the
/// digest array written by the harness's own serializer.
fn serialized_record(metadata: &ExpectedBuild, units: &[UnitDigest]) -> String {
    let digests = unit_digests_array_json(
        units
            .iter()
            .map(|unit| (unit.unit.as_str(), unit.digest.as_str())),
    );
    let fields = serde_json::json!({
        "schema": HARNESS_SCHEMA,
        "date": "2026-12-21",
        "build_id": metadata.build_id,
        "version": metadata.version,
        "source_hash": metadata.source_hash,
        "adapter": "AMD Radeon 780M (IntegratedGpu, backend=Vulkan)",
        "adapter_driver": metadata.driver,
        "adapter_driver_info": metadata.driver_info,
        "adapter_features": [],
        "enabled_features": ["gpu", "gpu-self-test"],
        "suite": "full",
        "passed": true,
        "qualified": true,
        "shader_diagnostic": false,
        "numerical_dependency_verified": true,
        "skipped_checks": [],
    })
    .to_string();
    let fields = fields.strip_suffix('}').expect("an object");
    format!("{fields},\"shader_unit_digests\":{digests}}}")
}

#[test]
fn a_complete_schema_4_record_is_readable_but_refused_as_evidence() {
    assert_eq!(HARNESS_SCHEMA, 5);
    let build = expected();
    let raw = serialized_record(&build, &build.shader_unit_digests);
    let mut fields: serde_json::Value = serde_json::from_str(&raw).expect("current JSON");
    fields["schema"] = serde_json::json!(4);
    let historical: HarnessRecord = serde_json::from_value(fields).expect("readable schema 4");
    assert_eq!(
        qualifies(&historical, &build),
        Err("schema 4 is not the current schema 5".to_owned())
    );
}

/// With every version field fixed, one changed WGSL input changes the digest
/// of the unit built from it, and the record of the build before the change is refused for that
/// reason. Fails when the digest builder leaves the changed input out: the digests are then equal
/// and the stale record is accepted.
#[test]
fn a_record_made_before_one_wgsl_input_changed_is_refused_for_its_digests() {
    // `whitted/10_exp.wgsl` is a piece of the Whitted unit only.
    let before = built_digests(None);
    let after = built_digests(Some("whitted/10_exp.wgsl"));
    let changed: Vec<&str> = before
        .iter()
        .zip(&after)
        .filter(|(a, b)| a != b)
        .map(|(a, _)| a.unit.as_str())
        .collect();
    assert_eq!(before.len(), after.len());
    assert_eq!(changed, ["whitted.generated.wgsl"]);

    let metadata = expected();
    let record: HarnessRecord = serde_json::from_str(&serialized_record(&metadata, &before))
        .expect("the serialized record loads");
    let build_before = ExpectedBuild {
        shader_unit_digests: before,
        ..metadata.clone()
    };
    let build_after = ExpectedBuild {
        shader_unit_digests: after,
        ..metadata
    };
    assert_eq!(qualifies(&record, &build_before), Ok(()));
    assert_eq!(
        qualifies(&record, &build_after),
        Err("the WGSL unit digests are not the expected ones".to_owned())
    );
}

/// A record of an older schema lacks required keys and does not even load; the committed
/// run of schema 1 is historical only.
#[test]
fn the_committed_schema_1_run_is_refused_at_load() {
    // Read at run time: a literal include would make the run record an input of the source hash
    // it has to match.
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/gpu_harness_last_run.json");
    let historical = std::fs::read_to_string(path).expect("the committed run record");
    assert!(
        serde_json::from_str::<HarnessRecord>(&historical).is_err(),
        "the committed run of schema 1 loads as a current record"
    );
    assert!(serde_json::from_str::<HarnessRecord>("{}").is_err());
    assert!(serde_json::from_str::<HarnessRecord>("not json").is_err());
}
