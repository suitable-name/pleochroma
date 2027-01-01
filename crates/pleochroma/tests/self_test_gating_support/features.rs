//! The `required-features` of one example of the manifest.

use std::collections::BTreeSet;

/// Checks that the example `name` of `manifest` requires exactly the `expected` features: a
/// string array without duplicates, in any order.
pub fn required_features(manifest: &str, name: &str, expected: &[&str]) -> Result<(), String> {
    let manifest: toml::Value =
        toml::from_str(manifest).map_err(|error| format!("the manifest is not TOML: {error}"))?;
    let examples = manifest
        .get("example")
        .and_then(toml::Value::as_array)
        .ok_or("the manifest declares no examples")?;
    let matching: Vec<&toml::Value> = examples
        .iter()
        .filter(|example| example.get("name").and_then(toml::Value::as_str) == Some(name))
        .collect();
    let [example] = matching.as_slice() else {
        return Err(format!("{} examples are named `{name}`", matching.len()));
    };
    let listed = example
        .get("required-features")
        .and_then(toml::Value::as_array)
        .ok_or_else(|| format!("`{name}` has no `required-features` array"))?;
    let mut features = BTreeSet::new();
    for value in listed {
        let feature = value
            .as_str()
            .ok_or_else(|| format!("`{name}`: `{value}` is not a feature name"))?;
        if !features.insert(feature) {
            return Err(format!("`{name}` lists `{feature}` twice"));
        }
    }
    let expected: BTreeSet<&str> = expected.iter().copied().collect();
    if features == expected {
        Ok(())
    } else {
        Err(format!(
            "`{name}` must require exactly {expected:?}, found {features:?}"
        ))
    }
}
