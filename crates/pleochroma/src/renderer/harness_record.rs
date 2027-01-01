//! The typed record of one GPU equivalence harness run and the check that decides whether it is
//! evidence for a build.
//!
//! The harness (`examples/gpu_equivalence_harness/summary.rs`) writes the record as JSON. A
//! record counts as evidence only through [`qualifies`]: it must be the current schema, a
//! complete full run that passed and qualified, made on the build and the driver the reader
//! expects, with no skipped check. Anything older, unknown or incomplete is refused, so a
//! committed record of an earlier source, an earlier schema or another driver proves nothing.

use serde::Deserialize;

/// The schema number the harness writes today. Schema 5 requires matched-draw and paired
/// exit-estimator evidence in the full protocol.
pub const HARNESS_SCHEMA: u32 = 5;

/// The digest of one WGSL unit the run was built from.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UnitDigest {
    /// The unit's name.
    pub unit: String,
    /// The digest of the unit's text.
    pub digest: String,
}

/// A required check the build left out, with its reason.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SkippedCheck {
    /// The check's name.
    pub name: String,
    /// Why it did not run.
    pub reason: String,
}

/// The outcome flags of a harness run; they sit flat in the record's JSON object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct RunVerdict {
    /// Whether every check group passed.
    pub passed: bool,
    /// Whether the run is a full qualification.
    pub qualified: bool,
}

/// The build flags of a harness run; they sit flat in the record's JSON object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct BuildChecks {
    /// Whether the shaders were built in diagnostic mode.
    pub shader_diagnostic: bool,
    /// Whether the numerical dependency was verified.
    pub numerical_dependency_verified: bool,
}

/// One harness run as the JSON carries it. All these fields are required for deserialization.
/// A historical record with the same fields can be read. Only the current schema qualifies.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct HarnessRecord {
    /// The format version.
    pub schema: u32,
    /// The run date passed on the command line.
    pub date: String,
    /// `pleochroma::BUILD_ID` of the binary.
    pub build_id: String,
    /// `pleochroma::VERSION` of the binary.
    pub version: String,
    /// `pleochroma::SOURCE_HASH` of the binary.
    pub source_hash: String,
    /// `pleochroma::SHADER_UNIT_DIGESTS` of the binary.
    pub shader_unit_digests: Vec<UnitDigest>,
    /// The adapter's name, device type, backend and ids.
    pub adapter: String,
    /// The adapter's driver name.
    pub adapter_driver: String,
    /// The adapter's driver info text.
    pub adapter_driver_info: String,
    /// The adapter's feature set, one name per entry.
    pub adapter_features: Vec<String>,
    /// The cargo features of the harness build.
    pub enabled_features: Vec<String>,
    /// Which suite ran (`full` or `transport_regressions`).
    pub suite: String,
    /// Whether every check group passed and whether the run is a full qualification.
    #[serde(flatten)]
    pub verdict: RunVerdict,
    /// How the shaders and the numerical dependency were built and verified.
    #[serde(flatten)]
    pub build_checks: BuildChecks,
    /// The required checks the build left out.
    pub skipped_checks: Vec<SkippedCheck>,
}

/// What a reader expects of a record: the build and the driver it qualifies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectedBuild {
    /// The build id.
    pub build_id: String,
    /// The crate version.
    pub version: String,
    /// The source hash.
    pub source_hash: String,
    /// The WGSL unit digests, in the order of `SHADER_UNIT_DIGESTS`.
    pub shader_unit_digests: Vec<UnitDigest>,
    /// The driver name the record must carry.
    pub driver: String,
    /// The driver info the record must carry.
    pub driver_info: String,
}

impl ExpectedBuild {
    /// The expectation of this build on the given driver.
    #[must_use]
    pub fn of_this_build(driver: &str, driver_info: &str) -> Self {
        Self {
            build_id: crate::BUILD_ID.to_owned(),
            version: crate::VERSION.to_owned(),
            source_hash: crate::SOURCE_HASH.to_owned(),
            shader_unit_digests: current_unit_digests(),
            driver: driver.to_owned(),
            driver_info: driver_info.to_owned(),
        }
    }
}

/// The WGSL unit digests of this build as records carry them.
#[must_use]
pub fn current_unit_digests() -> Vec<UnitDigest> {
    crate::SHADER_UNIT_DIGESTS
        .iter()
        .map(|&(unit, digest)| UnitDigest {
            unit: unit.to_owned(),
            digest: digest.to_owned(),
        })
        .collect()
}

/// Decides whether `record` is evidence for the build and the driver in `expected`.
///
/// # Errors
///
/// A one-line text naming the first reason the record is refused: another schema, a focused or
/// failed or unqualified run, a diagnostic shader build, an unverified numerical dependency, a
/// skipped required check, a missing adapter, or a build, source, WGSL unit or driver that is not
/// the expected one.
pub fn qualifies(record: &HarnessRecord, expected: &ExpectedBuild) -> Result<(), String> {
    if record.schema != HARNESS_SCHEMA {
        return Err(format!(
            "schema {} is not the current schema {HARNESS_SCHEMA}",
            record.schema
        ));
    }
    if record.suite != "full" {
        return Err(format!("the suite `{}` is not a full run", record.suite));
    }
    if !record.verdict.passed || !record.verdict.qualified {
        return Err("the run did not pass as a full qualification".to_owned());
    }
    if record.build_checks.shader_diagnostic || !record.build_checks.numerical_dependency_verified {
        return Err("a diagnostic shader build or an unverified numerical dependency".to_owned());
    }
    if let Some(skipped) = record.skipped_checks.first() {
        return Err(format!(
            "the required check `{}` was skipped: {}",
            skipped.name, skipped.reason
        ));
    }
    if record.adapter.trim().is_empty() || record.adapter == "unavailable" {
        return Err("the record names no adapter".to_owned());
    }
    for (what, found, wanted) in [
        ("build id", &record.build_id, &expected.build_id),
        ("version", &record.version, &expected.version),
        ("source hash", &record.source_hash, &expected.source_hash),
        ("driver", &record.adapter_driver, &expected.driver),
        (
            "driver info",
            &record.adapter_driver_info,
            &expected.driver_info,
        ),
    ] {
        if found != wanted {
            return Err(format!(
                "the {what} `{found}` is not the expected `{wanted}`"
            ));
        }
    }
    if record.shader_unit_digests != expected.shader_unit_digests {
        return Err("the WGSL unit digests are not the expected ones".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
