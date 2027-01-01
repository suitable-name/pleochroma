//! The errors of the saved plans and of the library writer: they speak of a library, and the
//! saved plans keep the whole chain of an error.

use pleochroma_cut_test_support::app_source::{production_sources, source};
use pleochroma_rules::SourceText;

use crate::hits;

const SAVED_FOLDER: &str = "src/gui/rough_plan/saved/";
/// The files of the folder whose errors come from the library.
const FLOW_FILES: [&str; 5] = ["save.rs", "open.rs", "store.rs", "transfer.rs", "atomic.rs"];
/// The forms that keep only the outermost sentence of an error.
const DROPPED_REASON: [&str; 2] = ["|error| error.to_string()", "|e| e.to_string()"];

/// The number of literals of `source` that say "vault".
fn vault_texts(source: &SourceText) -> usize {
    source
        .literals()
        .iter()
        .filter(|literal| literal.text.to_lowercase().contains("vault"))
        .count()
}

#[test]
fn the_saved_plans_and_the_vault_writer_say_library() {
    let sample = |text: &str| SourceText::new("a.rs", text).expect("a Rust sample");
    assert_eq!(vault_texts(&sample("bail!(\"The vault changed\");")), 1);
    assert_eq!(vault_texts(&sample("context(\"Vault\");")), 1);
    assert_eq!(vault_texts(&sample("// the vault")), 0);
    assert_eq!(vault_texts(&sample("VaultWriter::bind(db);")), 0);

    let saved: Vec<SourceText> = production_sources()
        .into_iter()
        .filter(|file| file.path().starts_with(SAVED_FOLDER))
        .collect();
    assert!(saved.len() >= 8, "{}", saved.len());
    let writer = source("src/gui/vault_write.rs");
    for file in saved.iter().chain([&writer]) {
        assert_eq!(vault_texts(file), 0, "{}", file.path());
    }
}

#[test]
fn no_saved_plan_flow_drops_the_reason() {
    for name in FLOW_FILES {
        let file = source(&format!("{SAVED_FOLDER}{name}"));
        let dropped = hits("dropped_reason", &file, &DROPPED_REASON);
        assert!(dropped.is_empty(), "{dropped:?}");
    }
    for name in ["save.rs", "store.rs", "library_view.rs"] {
        let file = source(&format!("{SAVED_FOLDER}{name}"));
        let plain: Vec<String> = file
            .literals()
            .into_iter()
            .map(|literal| literal.text)
            .filter(|text| text.contains("{e}") || text.contains("{error}"))
            .collect();
        assert_eq!(plain, Vec::<String>::new(), "{name}");
    }
    let sample = SourceText::new("a.rs", "a.map_err(|error| error.to_string());")
        .expect("a Rust sample");
    assert_eq!(hits("dropped_reason", &sample, &DROPPED_REASON).len(), 1);
}
