//! Guard the shared fixtures used by the session and snapshot tests.

use super::{Tokens, production};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// Read the outer fields of a literal, including shorthand. Nested calls,
/// vectors and blocks can all contain commas of their own.
fn fields<'a>(words: &[&'a str]) -> BTreeMap<&'a str, String> {
    let mut result = BTreeMap::new();
    let mut start = 0;
    let mut depth = 0;
    for (i, &word) in words.iter().enumerate() {
        match word {
            "," | "}" if depth == 0 => {
                let field = &words[start..i];
                match field {
                    [name] => {
                        result.insert(*name, (*name).to_owned());
                    }
                    [name, ":", value @ ..] => {
                        result.insert(*name, value.concat());
                    }
                    _ => {}
                }
                if word == "}" {
                    break;
                }
                start = i + 1;
            }
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth -= 1,
            _ => {}
        }
    }
    result
}

/// A shared tier passes all four inputs through and starts with no metadata.
/// Fixed angles, computed constraints and custom index lists are different builders.
fn forwards(value: &str) -> bool {
    let name = value.split('.').next().unwrap_or_default();
    name.starts_with(|c: char| c.is_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        && matches!(
            &value[name.len()..],
            "" | ".into()" | ".to_string()" | ".to_owned()" | ".to_vec()" | ".clone()"
        )
}

fn shared_tier(values: &BTreeMap<&str, String>) -> bool {
    let field = |key| values.get(key).map_or("", String::as_str);
    ["name", "angle_deg", "indices", "constraint"]
        .into_iter()
        .all(|key| forwards(field(key)))
        && field("imported_meet") == "None"
        && field("original_notes") == "None"
        && matches!(
            field("detached"),
            "Vec::new()" | "vec![]" | "Default::default()"
        )
}

fn constructions(text: &str) -> Vec<(&'static str, usize)> {
    let code = production::code_with_tests(text);
    let tokens = Tokens::new(&code);
    let mut found = Vec::new();
    for (i, &word) in tokens.words.iter().enumerate() {
        if tokens.word(i + 1) != "{" || tokens.previous(i) == ">" {
            continue;
        }
        let kind = match word {
            "ConstraintTier" if shared_tier(&fields(&tokens.words[i + 2..])) => "tier_with_indices",
            "FreshDesignSpec" => {
                let values = fields(&tokens.words[i + 2..]);
                if ![
                    "gear_teeth",
                    "symmetry_order",
                    "mirror",
                    "material",
                    "preform",
                ]
                .iter()
                .all(|key| values.contains_key(key))
                {
                    continue;
                }
                "fresh_spec"
            }
            _ => continue,
        };
        found.push((kind, tokens.lines[i]));
    }
    found
}

fn collect(dir: &Path, paths: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, paths);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            paths.push(path);
        }
    }
}

pub fn check(root: &Path) {
    let shared = fs::read_to_string(root.join("src/test_support.rs")).unwrap();
    let mut definitions: Vec<_> = constructions(&shared)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    definitions.sort_unstable();
    assert_eq!(definitions, ["fresh_spec", "tier_with_indices"]);

    let mut paths = vec![
        root.join("src/session/tests.rs"),
        root.join("src/session/history_view.rs"),
        root.join("src/session/selection.rs"),
        root.join("src/snapshot.rs"),
    ];
    for dir in ["src/session/tests", "src/session/selection", "src/snapshot"] {
        collect(&root.join(dir), &mut paths);
    }
    paths.sort_unstable();
    for path in paths {
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.trim().is_empty(), "empty source {}", path.display());
        let duplicates = constructions(&text);
        assert!(
            duplicates.is_empty(),
            "{} should use shared fixtures {duplicates:?}",
            path.display()
        );
    }
}

#[test]
fn copied_fixtures_are_visible_inside_test_items() {
    let tier = r"
        #[cfg(test)]
        mod tests {
            fn renamed(label: &str, a: f64, teeth: &[f64], rule: MeetConstraint) -> ConstraintTier {
                ConstraintTier {
                    detached: vec![], name: label.into(), constraint: rule,
                    indices: teeth.to_vec(), imported_meet: None,
                    angle_deg: a, original_notes: None
                }
            }
        }
    ";
    assert_eq!(constructions(tier), [("tier_with_indices", 5)]);
    let spec = r"
        #[test]
        fn copied() {
            let spec = pleochroma_cut_core::FreshDesignSpec {
                preform: PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
                gear_teeth: 96, symmetry_order: 8, mirror: true, material: MaterialSelection::none(),
            };
        }
    ";
    assert_eq!(constructions(spec), [("fresh_spec", 4)]);
    let decoys = format!("/* {tier} */ // {spec:?}\nconst S: &str = r#\"{spec}\"#;");
    assert_eq!(constructions(&decoys), [] as [(&str, usize); 0]);
}

#[test]
fn tier_methods_and_distinct_builders_are_unrelated() {
    let code = r"
        impl Goal {
            pub fn tier(name: impl Into<String>, angle_deg: f64) -> Self { todo!() }
        }
        impl ProvisionalSlice {
            pub fn tier(&self) -> Option<&ConstraintTier> { self.tier.as_ref() }
        }
        fn tier(name: &str, angle_deg: f64, constraint: MeetConstraint) -> ConstraintTier {
            ConstraintTier {
                angle_deg, name: name.into(), indices: vec![0.0], constraint,
                imported_meet: None, original_notes: None, detached: Vec::new(),
            }
        }
        fn different() -> FreshDesignSpec {
            FreshDesignSpec { symmetry_order: 4, ..fresh_spec() }
        }
    ";
    assert_eq!(constructions(code), [] as [(&str, usize); 0]);
}
