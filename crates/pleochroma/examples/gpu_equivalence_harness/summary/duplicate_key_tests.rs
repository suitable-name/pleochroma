//! The emitted summary parsed with a reader that refuses a repeated key in any
//! object, before a single value is read.

use std::fmt;

use pleochroma::renderer::gpu::self_check_error::SelfCheckError;
use serde::de::{Deserialize, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};

use super::*;

/// A JSON value none of whose objects repeats a key.
struct Strict(Value);

impl<'de> Deserialize<'de> for Strict {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(StrictVisitor).map(Self)
    }
}

struct StrictVisitor;

impl<'de> Visitor<'de> for StrictVisitor {
    type Value = Value;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_bool<E>(self, value: bool) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    fn visit_str<E>(self, value: &str) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut items = Vec::new();
        while let Some(Strict(item)) = seq.next_element()? {
            items.push(item);
        }
        Ok(Value::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut members = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            let Strict(value) = map.next_value()?;
            if members.insert(key.clone(), value).is_some() {
                return Err(A::Error::custom(format!("duplicate key `{key}`")));
            }
        }
        Ok(Value::Object(members))
    }
}

fn strict(text: &str) -> Result<Value, serde_json::Error> {
    serde_json::from_str::<Strict>(text).map(|Strict(value)| value)
}

/// The keys of `object`, sorted.
fn keys(object: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = object
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    keys
}

fn sorted(mut names: Vec<&str>) -> Vec<&str> {
    names.sort_unstable();
    names
}

const SKIP_REASON: &str = "needs a \"real\" adapter \\ none";

/// A run with a renderer noted twice, one noted once, a failing group, a skipped check and a
/// reason that needs escaping.
fn emitted() -> String {
    let mut recorder = Recorder::new();
    recorder.note_frame_renderer("adapter one", &[8, 16]);
    recorder.note_frame_renderer("adapter one", &[8, 16]);
    recorder.note_frame_renderer("adapter two", &[]);
    let passed = run_groups(
        &mut recorder,
        vec![
            group("failing_group", |_| {
                Err(SelfCheckError::new("the dispatch failed"))
            }),
            group("later_group", |rec| {
                record_required_skip(rec, "skipped probe", SKIP_REASON);
                Ok(record_check(rec, "later probe", 3, true))
            }),
        ],
    );
    report_text(
        &recorder,
        &RunHeader {
            suite: "full",
            date: "2026-12-22",
            build_id: "fixture",
            adapter: "fixture",
            driver: "fixture",
            driver_info: "fixture",
            features: &[],
        },
        passed,
    )
}

/// The summary has every key exactly once in each of its objects, one entry per
/// adapter and stage list, and the escaped text reads back. Fails when a key is missing, added or
/// written twice.
#[test]
fn every_object_of_the_summary_has_each_key_once() {
    let text = emitted();
    let document = strict(&text).expect("no object repeats a key");

    assert_eq!(
        keys(&document),
        sorted(vec![
            "schema",
            "date",
            "build_id",
            "adapter",
            "version",
            "source_hash",
            "shader_unit_digests",
            "adapter_driver",
            "adapter_driver_info",
            "adapter_features",
            "enabled_features",
            "frame_renderer_adapters",
            "frame_renderer_stage_ends",
            "pleochroma_staged_env",
            "suite",
            "passed",
            "qualified",
            "shader_diagnostic",
            "numerical_dependency_verified",
            "skipped_checks",
            "checks",
            "groups",
            "tiers",
            "ulp_checks",
            "image_comparisons",
            "furnace_components",
        ])
    );
    for group in document["groups"].as_array().expect("groups") {
        assert_eq!(
            keys(group),
            sorted(vec![
                "name",
                "passed",
                "panic",
                "error",
                "probe_count",
                "passed_probes",
                "children",
            ])
        );
        for child in group["children"].as_array().expect("children") {
            assert_eq!(
                keys(child),
                sorted(vec![
                    "id",
                    "mandatory",
                    "status",
                    "comparisons",
                    "reason",
                    "dispatch",
                ])
            );
        }
    }
    assert_eq!(document["groups"][0]["name"], "failing_group");
    assert_eq!(document["groups"][0]["error"], "the dispatch failed");
    assert_eq!(document["groups"][1]["name"], "later_group");
    assert_eq!(
        document["frame_renderer_adapters"],
        serde_json::json!(["adapter one", "adapter two"])
    );
    assert_eq!(
        document["frame_renderer_stage_ends"],
        serde_json::json!(["8,16", ""])
    );
    assert_eq!(keys(&document["skipped_checks"][0]), ["name", "reason"]);
    assert_eq!(document["skipped_checks"][0]["reason"], SKIP_REASON);
    assert_eq!(
        keys(&document["checks"][0]),
        ["comparisons", "name", "passed"]
    );
}

/// A key repeated with the same or with another value, at the root, in a group
/// or in a probe, is refused, although a map-building reader accepts each of these documents.
/// Fails when the duplicate check is dropped.
#[test]
fn a_repeated_key_is_refused_at_every_level() {
    let text = emitted();
    for (level, needle, repeated) in [
        (
            "root, equal",
            "\"suite\": \"full\",",
            "\"suite\": \"full\", \"suite\": \"full\",",
        ),
        (
            "root, conflicting",
            "\"suite\": \"full\",",
            "\"suite\": \"full\", \"suite\": \"other\",",
        ),
        (
            "group, equal",
            "\"name\": \"later_group\",",
            "\"name\": \"later_group\", \"name\": \"later_group\",",
        ),
        (
            "group, conflicting",
            "\"name\": \"later_group\",",
            "\"name\": \"later_group\", \"name\": \"failing_group\",",
        ),
        (
            "probe, equal",
            "\"id\": \"later probe\",",
            "\"id\": \"later probe\", \"id\": \"later probe\",",
        ),
        (
            "probe, conflicting",
            "\"id\": \"later probe\",",
            "\"id\": \"later probe\", \"id\": \"other\",",
        ),
    ] {
        assert!(text.contains(needle), "{level}: {needle} is not emitted");
        let injected = text.replacen(needle, repeated, 1);
        assert!(
            serde_json::from_str::<Value>(&injected).is_ok(),
            "{level}: the document is JSON"
        );
        let error = strict(&injected).expect_err(level);
        assert!(
            error.to_string().contains("duplicate key"),
            "{level}: {error}"
        );
    }
}
