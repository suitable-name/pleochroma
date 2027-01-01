//! No message and no comment of the app words a figure as the earlier figure model did. A part
//! of `manual_figures.rs`.

use pleochroma_cut_test_support::app_source;
use pleochroma_rules::{SourceText, flat};

use super::changed_texts::units::units;

/// Words that define a figure as the earlier figure model did.
const EARLIER_DEFINITIONS: [&str; 6] = [
    concat!("lost ", "inside"),
    concat!("tir ", "leakage"),
    concat!("(shad", "ows)"),
    concat!("ten-", "bounce"),
    concat!("10 ", "bounces"),
    concat!("trapped ", "or lost"),
];

/// Those of [`EARLIER_DEFINITIONS`] that `text` holds, in any case.
fn earlier_definitions(text: &str) -> Vec<&'static str> {
    let text = text.to_lowercase();
    EARLIER_DEFINITIONS
        .into_iter()
        .filter(|needle| text.contains(needle))
        .collect()
}

/// What a reader sees of `source`: its messages, and its comments as running text.
fn readable(source: &SourceText) -> Vec<String> {
    let source = source.without_test_items(&[]);
    let mut read = units(source.path(), source.text());
    let comments: Vec<String> = source
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    if !comments.is_empty() {
        read.push(flat(&comments.join(" ")));
    }
    read
}

/// What a reader reads as one text is one entry, however the source wraps it.
#[test]
fn a_wrapped_phrase_of_the_earlier_model_is_found() {
    let read = |path: &str, sample: &str| {
        readable(&SourceText::new(path, sample).expect("a supported sample"))
    };
    let found = |path: &str, sample: &str| -> Vec<Vec<&'static str>> {
        read(path, sample)
            .iter()
            .map(|entry| earlier_definitions(entry))
            .filter(|hits| !hits.is_empty())
            .collect()
    };
    for (path, sample) in [
        (
            "a.slint",
            r#"Tip { hint: "Dark below the table or lost\ninside the stone."; }"#,
        ),
        (
            "a.rs",
            r#"fn f() { let a = "Dark below the table or lost \
                inside the stone."; }"#,
        ),
        ("a.slint", r#"Text { text: "lost " + "inside"; }"#),
        ("a.rs", "/// The light is lost\n/// inside the stone.\nfn f() {}"),
    ] {
        assert_eq!(
            found(path, sample),
            [vec![EARLIER_DEFINITIONS[0]]],
            "{sample}"
        );
    }
    let apart = r#"fn f() { let a = "lost"; let b = "inside"; }"#;
    assert_eq!(found("a.rs", apart), [] as [Vec<&str>; 0]);
    assert_eq!(read("a.rs", "fn f() {}"), [] as [String; 0]);
}

/// No message and no comment of `ui/` and of the shipped sources says that light is lost inside
/// the stone, names a limit of ten bounces or words a figure as the earlier model did.
#[test]
fn no_interface_text_says_light_is_lost_inside() {
    let mut sources = app_source::sources("ui", "slint");
    sources.extend(app_source::production_sources());
    // The files the earlier wording stood in are read.
    for name in [
        "compare_metrics_strip.slint",
        "overlays.slint",
        "proposal_view.rs",
    ] {
        assert!(
            sources.iter().any(|source| source.path().ends_with(name)),
            "{name} was not read"
        );
    }
    let hits: Vec<String> = sources
        .iter()
        .flat_map(|source| {
            readable(source)
                .into_iter()
                .filter(|entry| !earlier_definitions(entry).is_empty())
                .map(move |entry| {
                    let start: String = entry.chars().take(60).collect();
                    format!("{}: {start}", source.path())
                })
        })
        .collect();
    assert_eq!(hits, [] as [String; 0]);
    let stale = concat!("Dark below the girdle plane or LOST ", "INSIDE.");
    assert_eq!(earlier_definitions(stale), [EARLIER_DEFINITIONS[0]]);
}
