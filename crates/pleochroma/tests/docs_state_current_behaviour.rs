//! Doc wording, closer item 4: `docs/physics.md` and `docs/gpu.md` state the current behaviour
//! and tell no history. A fix of a sentence can be pinned by text only: a negative scan for the
//! words of a comparison with an earlier state, and positive checks that the corrected sentences
//! are still there (so deleting a paragraph does not pass).

use std::{fs, path::Path};

/// The text of a document of this crate with every run of white space folded to one space and
/// lower-cased, so a phrase wrapped over two lines is found.
fn folded(name: &str) -> (String, usize) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("docs")
        .join(name);
    let text =
        fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()));
    let lines = text.lines().count();
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (flat, lines)
}

/// Whether `phrase` occurs in `text` ending at a word end (`gets one fix` is not `gets one
/// fixed`: the HDR lift gives every color one fixed spectrum, which is a present-tense fact).
fn contains_whole_words(text: &str, phrase: &str) -> bool {
    text.match_indices(phrase).any(|(index, hit)| {
        !text[index + hit.len()..].starts_with(|next: char| next.is_alphanumeric())
    })
}

/// Doc wording, closer item 4: neither document compares a sentence with a state the reader
/// cannot see. The sentence "a sentence here that the code no longer satisfies is worse than no
/// sentence" of the physics document is the rule of the document itself and is not matched by
/// the phrases.
#[test]
fn the_docs_state_current_behaviour_without_history_words() {
    let phrases = [
        "as before",
        "used to",
        "no longer lost",
        "gets one fix",
        "now books",
        "until now",
        "previously",
        "formerly",
    ];
    for name in ["physics.md", "gpu.md"] {
        let (text, lines) = folded(name);
        assert!(lines > 400, "{name} has only {lines} lines");
        let lower = text.to_lowercase();
        for phrase in phrases {
            assert!(
                !contains_whole_words(&lower, phrase),
                "{name} says `{phrase}`"
            );
        }
    }
    let (physics, _) = folded("physics.md");
    for sentence in [
        "is **As Lit**",
        "The dome's own reading is 1",
        "returns each direction untouched",
    ] {
        assert!(physics.contains(sentence), "physics.md lost `{sentence}`");
    }
    let (gpu, _) = folded("gpu.md");
    for sentence in [
        "`PreparedData::compute` followed by the same bind",
        "`PendingChunk::timing_owner`",
    ] {
        assert!(gpu.contains(sentence), "gpu.md lost `{sentence}`");
    }
}
