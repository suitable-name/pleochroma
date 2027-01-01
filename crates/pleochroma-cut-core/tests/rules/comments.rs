//! The rules for ids, history and retired names on the whole crate.

/// The codes that the explore command takes and prints.
const EXPLORE_CODES: &[&str] = &[
    "M1", "M2", "M3", "M4", "M5", "M6", "M7", "M8", "M9", "M10", "M11", "M12", "S1", "S2", "S3",
    "S4", "S5", "S6", "S7", "S8", "S9", "S10", "S11", "S12",
];

/// What the rules read in this crate.
const COMMENT_RULES: pleochroma_rules::CommentRules = pleochroma_rules::CommentRules {
    dirs: &[],
    names: &[
        pleochroma_rules::RealNames {
            under: "",
            words: &["IEEE-754"],
            reason: "a standard",
        },
        pleochroma_rules::RealNames {
            under: "",
            words: &["LED-B4"],
            reason: "a CIE lamp",
        },
        pleochroma_rules::RealNames {
            under: "src/explore/",
            words: EXPLORE_CODES,
            reason: "the codes of the moves and weaknesses",
        },
        pleochroma_rules::RealNames {
            under: "src/rough_plan/colour_fit/",
            words: &["L1"],
            reason: "a norm",
        },
        pleochroma_rules::RealNames {
            under: "src/design/labelling.rs",
            words: &["G1"],
            reason: "the code of a tier",
        },
    ],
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
