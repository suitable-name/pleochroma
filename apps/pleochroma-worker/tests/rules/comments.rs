//! The rules for ids, history and retired names on the whole crate.

/// What the rules read in this crate.
const COMMENT_RULES: pleochroma_rules::CommentRules = pleochroma_rules::CommentRules {
    dirs: &["docs", "packaging", "ui"],
    names: &[pleochroma_rules::RealNames {
        under: "examples/payload_codec_bench/",
        words: &["N-1"],
        reason: "the number of a frame",
    }],
    stays: &[pleochroma_rules::Allow {
        path: "README.md",
        rule: pleochroma_rules::HISTORY,
        text: concat!(
            "written by an ",
            "older ",
            "build still loads. The example below therefore names only the"
        ),
        reason: "says which stored data this program still reads",
    }],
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
