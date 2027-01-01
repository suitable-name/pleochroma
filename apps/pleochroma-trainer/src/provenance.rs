//! Build-time identity emitted with runtime backend selection.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BuildProvenance {
    lockfile_fnv1a64: Option<String>,
    locked_numerical_versions: Option<BTreeMap<String, Vec<String>>>,
    rustc: Option<String>,
    target: Option<String>,
    features: BuildFeatures,
    revision: Option<String>,
    dirty: Option<bool>,
    resolved_backend: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct BuildFeatures {
    gui: bool,
    cuda: bool,
}

impl BuildProvenance {
    pub(crate) fn current(resolved_backend: Option<&str>) -> Self {
        Self {
            lockfile_fnv1a64: option_env!("PLEOCHROMA_BUILD_LOCK_FNV1A64").map(str::to_owned),
            locked_numerical_versions: option_env!("PLEOCHROMA_BUILD_NUMERICAL_VERSIONS")
                .map(locked_versions),
            rustc: option_env!("PLEOCHROMA_BUILD_RUSTC").map(str::to_owned),
            target: option_env!("PLEOCHROMA_BUILD_TARGET").map(str::to_owned),
            features: BuildFeatures {
                gui: cfg!(feature = "gui"),
                cuda: cfg!(feature = "cuda"),
            },
            revision: option_env!("PLEOCHROMA_BUILD_REVISION")
                .filter(|value| *value != "unknown")
                .map(str::to_owned),
            dirty: option_env!("PLEOCHROMA_BUILD_DIRTY").and_then(|value| value.parse().ok()),
            resolved_backend: resolved_backend.map(str::to_owned),
        }
    }
}

fn locked_versions(packages: &str) -> BTreeMap<String, Vec<String>> {
    let mut versions = BTreeMap::<_, Vec<_>>::new();
    for (name, version) in packages
        .split_whitespace()
        .filter_map(|entry| entry.split_once('@'))
    {
        versions
            .entry(name.to_owned())
            .or_default()
            .push(version.to_owned());
    }
    versions
}

#[cfg(test)]
mod tests {
    use super::*;

    /// DEP-01: emitted build provenance records the aligned numerical stack, the manifest
    /// lockfile fingerprint and the build feature flags; unavailable identity stays null.
    #[test]
    fn build_provenance_records_resolved_numerical_stack() {
        let value = serde_json::to_value(BuildProvenance::current(Some("CPU (Flex SIMD)")))
            .expect("provenance serializes");
        let lock_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.lock");
        let lock_bytes = std::fs::read(lock_path).expect("trainer Cargo.lock");
        let fingerprint = format!("{:016x}", crate::hash::fnv1a64(lock_bytes));
        assert_eq!(
            value["lockfile_fnv1a64"].as_str(),
            Some(fingerprint.as_str())
        );
        let versions = value["locked_numerical_versions"]
            .as_object()
            .expect("locked numerical versions map");
        for (name, expected) in [
            ("burn", ["0.22.1"]),
            ("cubecl", ["0.11.4"]),
            ("wgpu", ["30.0.2"]),
            ("naga", ["30.0.2"]),
        ] {
            let expected_value = serde_json::json!(expected);
            assert_eq!(versions.get(name), Some(&expected_value), "{name}");
        }
        let rustc = value["rustc"].as_str();
        assert!(
            rustc.is_some_and(|text| text.starts_with("rustc ")),
            "rustc: {rustc:?}"
        );
        let target = value["target"].as_str();
        assert!(
            target.is_some_and(|text| !text.is_empty()),
            "target: {target:?}"
        );
        assert_eq!(
            value["features"]["gui"].as_bool(),
            Some(cfg!(feature = "gui"))
        );
        assert_eq!(
            value["features"]["cuda"].as_bool(),
            Some(cfg!(feature = "cuda"))
        );
        assert_eq!(value["resolved_backend"].as_str(), Some("CPU (Flex SIMD)"));
        match &value["revision"] {
            serde_json::Value::Null => {}
            serde_json::Value::String(revision) => assert!(
                matches!(revision.len(), 40 | 64)
                    && revision.bytes().all(|byte| byte.is_ascii_hexdigit()),
                "revision: {revision}"
            ),
            other => panic!("unexpected revision value {other:?}"),
        }
        assert!(value["dirty"].is_null() || value["dirty"].is_boolean());
    }

    /// DEP-01: an empty numerical version list decodes to an empty map, not a guessed entry.
    #[test]
    fn locked_versions_empty_input_is_empty_map() {
        assert!(locked_versions("").is_empty());
        assert!(locked_versions(" \n\t").is_empty());
        let parsed = locked_versions("burn@0.22.1 cubecl@0.11.4 wgpu@30.0.2");
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed.get("burn"), Some(&vec!["0.22.1".to_owned()]));
        assert_eq!(parsed.get("wgpu"), Some(&vec!["30.0.2".to_owned()]));
    }
}
