//! The editor state is built in one file, so every way to open a design gets the same fields.

use pleochroma_cut_test_support::app_source::production_sources;

/// The file that holds the constructors.
const HOME: &str = "src/gui/editor/state/core.rs";

/// The number of struct literals of `EditorState` in `code`: the name opens a brace where a
/// value stands, not where a type is named.
fn literals(code: &str) -> usize {
    code.match_indices("EditorState {")
        .filter(|&(at, _)| {
            let mut before = &code[..at];
            if before.ends_with(|ch: char| ch.is_alphanumeric() || ch == '_') {
                return false;
            }
            // A path in front of the name belongs to it.
            while let Some(path) = before.strip_suffix("::") {
                before = path.trim_end_matches(|ch: char| ch.is_alphanumeric() || ch == '_');
            }
            let before = before.trim_end();
            before.is_empty()
                || ["=", "=>", "(", "{", "}", ";", ",", "|", "return"]
                    .iter()
                    .any(|end| before.ends_with(end))
        })
        .count()
}

#[test]
fn the_editor_state_is_built_in_one_file() {
    let samples = [
        ("let s = EditorState { a };", 1),
        ("f(EditorState { a })", 1),
        ("return state::EditorState { a };", 1),
        ("x => EditorState { a },", 1),
        ("fn x() -> EditorState {", 0),
        ("impl EditorState {", 0),
        ("impl Deref for EditorState {", 0),
        ("pub struct EditorState {", 0),
        ("fn x(s: &mut EditorState) {", 0),
    ];
    for (text, expected) in samples {
        assert_eq!(literals(text), expected, "{text}");
    }

    let found: Vec<String> = production_sources()
        .iter()
        .filter(|file| file.path() != HOME && literals(&file.code()) > 0)
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(found, Vec::<String>::new());
}
