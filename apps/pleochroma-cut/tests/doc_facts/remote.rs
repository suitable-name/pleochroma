use std::path::Path;

use pleochroma_cut_test_support::{app_source, markdown::Page};
use pleochroma_net::messages::PROTOCOL_VERSION;
use pleochroma_rules::{Fact, Rel, check_facts, protocol_numbers, values_after};

const REMOTE_PAGE: &str = "docs/remote-rendering.md";
const SENTENCE: &str = "The current protocol is **";

/// The documents of the app that may name a protocol number, with the manifest.
fn documents() -> Vec<String> {
    let docs = app_source::app_root().join("docs");
    let mut paths: Vec<String> = std::fs::read_dir(&docs)
        .unwrap_or_else(|error| panic!("cannot read docs: {error}"))
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| Path::new(name).extension().is_some_and(|ext| ext == "md"))
        .map(|name| format!("docs/{name}"))
        .collect();
    paths.push("README.md".to_owned());
    paths.push("Cargo.toml".to_owned());
    paths.sort_unstable();
    paths
}

#[test]
fn the_protocol_number_stands_in_one_sentence() {
    let paths = documents();
    assert!(paths.len() >= 6, "{paths:?}");
    let mut found = Vec::new();
    let mut sentences = 0;
    for path in &paths {
        let text = app_source::read(path);
        sentences += Page::of(&text).flat().matches(SENTENCE).count();
        found.extend(
            protocol_numbers(&text)
                .into_iter()
                .map(|number| (path.clone(), number)),
        );
    }
    assert_eq!(
        found,
        [(REMOTE_PAGE.to_owned(), u64::from(PROTOCOL_VERSION))]
    );
    assert_eq!(sentences, 1);
}

#[test]
fn the_pages_say_missing_and_not_old() {
    let pages = ["docs/settings.md", REMOTE_PAGE, "docs/export.md"]
        .map(|path| Page::open(path).flat().to_owned())
        .join(" ");
    let lower = pages.to_lowercase();
    for gone in [
        "earlier versions appended",
        "written before the field",
        "saved before it existed",
        "0.11.1 files",
        "the old app-level keys",
        "legacy",
    ] {
        assert!(!lower.contains(gone), "{gone}");
    }
    for kept in [
        "A scene without the field reads as the classic estimator (branching).",
        "A scene without the field reads as centered.",
        "Missing keys use their defaults",
        "its first entry becomes the endpoint, the others are dropped",
    ] {
        assert!(pages.contains(kept), "{kept}");
    }
}

#[test]
fn the_remote_page_states_the_protocol_of_the_code() {
    let page = Page::open("docs/remote-rendering.md");
    check_facts(&[Fact {
        row: "the protocol the app speaks",
        file: "docs/remote-rendering.md",
        stated: values_after(page.flat(), "The current protocol is **"),
        rel: Rel::Equal,
        code: vec![PROTOCOL_VERSION.to_string()],
    }]);
}
