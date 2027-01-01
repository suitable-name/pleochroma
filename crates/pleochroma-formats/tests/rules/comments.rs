//! The rules for ids, history and retired names on the whole crate.

/// What the rules read in this crate.
const COMMENT_RULES: pleochroma_rules::CommentRules = pleochroma_rules::CommentRules {
    dirs: &[],
    names: &[pleochroma_rules::RealNames {
        under: "src/asc/",
        words: &["I1.54"],
        reason: "a glued keyword of the file format",
    }],
    stays: &[],
    ids: ("", 0),
    history: ("", 0),
    forbidden: ("", 0),
};

/// No comment, test name or file name carries the id of a board, no comment tells history and
/// none holds a name that is given up.
#[test]
fn comments_and_names_carry_no_ids_and_no_history() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    pleochroma_rules::assert_comment_rules(base, &COMMENT_RULES);
}
