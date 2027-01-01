//! The rules for ids, history and retired names on the whole crate.

/// What the rules read in this crate.
const COMMENT_RULES: pleochroma_rules::CommentRules = pleochroma_rules::CommentRules {
    dirs: &["build", "data", "docs"],
    names: &[
        pleochroma_rules::RealNames {
            under: "",
            words: &["IEEE-754"],
            reason: "a standard",
        },
        pleochroma_rules::RealNames {
            under: "src/optics/",
            words: &[
                "GC-02", "JQ-13", "R-1", "R-2", "R-3", "V3", "FE3", "PO2", "CIE-1931",
            ],
            reason: "samples and tables of the literature, ions, the oxygen pressure and a standard",
        },
        pleochroma_rules::RealNames {
            under: "src/geometry/meet_solver/verify/",
            words: &["A-150"],
            reason: "the number of planes of a search",
        },
        pleochroma_rules::RealNames {
            under: "src/renderer/gpu/frame/",
            words: &["R-1"],
            reason: "a formula",
        },
        pleochroma_rules::RealNames {
            under: "src/color/",
            words: &["L1", "LED-B1", "LED-B3", "S7", "CIE-1931"],
            reason: "variables of a paper, CIE lamps, the code of a weakness and a standard",
        },
        pleochroma_rules::RealNames {
            under: "benches/",
            words: &["W800"],
            reason: "the width of a picture",
        },
        pleochroma_rules::RealNames {
            under: "tests/raytracer_tests/",
            words: &["UV395"],
            reason: "a wavelength",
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
