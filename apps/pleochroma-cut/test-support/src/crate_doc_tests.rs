//! The crate documentation lists every module, and a module path in a comment exists.

use pleochroma_rules::module_doc;

use crate::app_source::{app_root, source, sources};

/// The module names that `comment` writes behind the crate root prefix.
fn module_paths(comment: &str) -> Vec<&str> {
    comment
        .split("crate::")
        .skip(1)
        .map(|rest| {
            let end = rest
                .find(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                .unwrap_or(rest.len());
            &rest[..end]
        })
        .collect()
}

#[test]
fn the_crate_doc_names_every_module() {
    let lib = source("test-support/src/lib.rs");
    let code = lib.code();
    let names: Vec<&str> = code
        .lines()
        .filter_map(|line| line.strip_prefix("pub mod ")?.strip_suffix(';'))
        .collect();
    assert!(names.len() > 15, "{names:?}");
    let doc = module_doc(lib.text()).unwrap_or_default();
    let missing: Vec<&str> = names
        .into_iter()
        .filter(|name| !doc.contains(&format!("`{name}`")))
        .collect();
    assert_eq!(missing, [] as [&str; 0]);
}

#[test]
fn every_module_path_in_a_comment_exists() {
    let samples: [(&str, &[&str]); 4] = [
        ("[`crate::series_plan`]", &["series_plan"]),
        ("(`crate::series`)", &["series"]),
        ("`crate::a::B and crate::c`", &["a", "c"]),
        ("no path", &[]),
    ];
    for (comment, names) in samples {
        assert_eq!(module_paths(comment), names, "{comment}");
    }

    let root = app_root();
    let mut wrong = Vec::new();
    for file in sources("test-support/src", "rs") {
        for comment in file.comments() {
            for name in module_paths(&comment.text) {
                if !root.join(format!("test-support/src/{name}.rs")).is_file() {
                    wrong.push(format!("{}:{}: {name}", file.path(), comment.line));
                }
            }
        }
    }
    assert_eq!(wrong, [] as [String; 0]);

    let linked: Vec<usize> = source("test-support/src/series_plan.rs")
        .comments()
        .iter()
        .filter(|comment| comment.text.contains("[`parts`]"))
        .map(|comment| comment.line)
        .collect();
    assert_eq!(linked, [] as [usize; 0]);
}
