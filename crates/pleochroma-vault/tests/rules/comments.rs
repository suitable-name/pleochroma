//! The rules for ids, history and retired names on the whole crate.

/// A line of the README that says which stored data this program still reads.
const fn reads_stored_data(text: &'static str) -> pleochroma_rules::Allow {
    pleochroma_rules::Allow {
        path: "README.md",
        rule: pleochroma_rules::HISTORY,
        text,
        reason: "says which stored data this program still reads",
    }
}

/// What the rules read in this crate.
const COMMENT_RULES: pleochroma_rules::CommentRules = pleochroma_rules::CommentRules {
    dirs: &[],
    names: &[pleochroma_rules::RealNames {
        under: "",
        words: &["SHA-1", "FVS-44"],
        reason: "a standard and a published design",
    }],
    stays: &[
        reads_stored_data(concat!(
            "| `stone_pose_choice` / `material_zoning` / `render_job_zoning` | The cutter's stone ",
            "choice of a saved rough plan (pose, free pose, lock, Reason), the resolved color ",
            "zones of a material, and the zones an ",
            "older ",
            "build kept for a render job (read and deleted, no longer written). Plain keyed rows ",
            "without foreign keys, so an ",
            "older ",
            "build opens the file unchanged |"
        )),
        reads_stored_data(concat!(
            "`migrate_inclusion_effects_text` (rewrites the rows an ",
            "older ",
            "build stored in a different text"
        )),
        reads_stored_data(concat!(
            "are gated on the LAST column of the batch, so a table an ",
            "older ",
            "build left with only"
        )),
        reads_stored_data(concat!(
            "migrations whose tables or columns it depends on. A change after which an ",
            "older ",
            "build would"
        )),
        reads_stored_data(concat!(
            "database pass. The constant is raised, in the same change, whenever an ",
            "older ",
            "build would lose"
        )),
        reads_stored_data(concat!(
            "`angle_settings` is the standing case. A change an ",
            "older ",
            "build ignores harmlessly (a new side"
        )),
    ],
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
