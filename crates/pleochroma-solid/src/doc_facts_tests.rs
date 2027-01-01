//! Doc facts: the texts of this crate that state a fact the code decides.
//!
//! Each test reads the source or the README with `include_str!` and pins what the text may
//! and may not say, so a doc that drifts from the code fails here.

const DIAGRAM_MOD: &str = include_str!("diagram2d/mod.rs");
const DIAGRAM_RENDER: &str = include_str!("diagram2d/render.rs");
const DIAGRAM_GEOMETRY: &str = include_str!("diagram2d/geometry.rs");
const PREVIEW_STATE: &str = include_str!("preview/state.rs");
const PREVIEW_REQUEST: &str = include_str!("preview/request.rs");
const PREVIEW_PLAN: &str = include_str!("preview/plan.rs");
const FACET_BUILD: &str = include_str!("facet_map/build.rs");
const FACET_TESTS: &str = include_str!("facet_map/tests.rs");
const LIVE_UPDATE: &str = include_str!("live_update.rs");
const LIB: &str = include_str!("lib.rs");
const README: &str = include_str!("../README.md");

/// The comment lines of `source` that speak of the index wheel's offset.
fn offset_comment_lines(source: &str) -> Vec<&str> {
    source
        .lines()
        .filter(|line| line.trim_start().starts_with("//"))
        .filter(|line| line.contains("gear_index_offset") || line.contains("index offset"))
        .collect()
}

/// The index wheel's offset (`gear_index_offset`) is
/// an offset in index-wheel teeth. The docs and reason texts of the diagram, the preview
/// memory and request, and the facet map say teeth and never degrees.
///
/// Fails when any of these texts says degrees for the offset, uses `gear_reference_angle`, or loses
/// the statement that the offset is in teeth.
#[test]
fn the_gear_index_offset_is_documented_in_teeth_everywhere() {
    let sources = [
        ("diagram2d/mod.rs", DIAGRAM_MOD),
        ("diagram2d/render.rs", DIAGRAM_RENDER),
        ("preview/state.rs", PREVIEW_STATE),
        ("preview/request.rs", PREVIEW_REQUEST),
        ("facet_map/build.rs", FACET_BUILD),
        ("facet_map/tests.rs", FACET_TESTS),
    ];
    for (name, source) in sources {
        assert!(
            !source.contains("gear_reference_angle"),
            "{name} still uses the old name"
        );
        for line in offset_comment_lines(source) {
            assert!(
                !line.to_lowercase().contains("degree"),
                "{name} calls the index offset degrees: {line}"
            );
        }
    }
    for (name, source) in [
        ("diagram2d/mod.rs", DIAGRAM_MOD),
        ("diagram2d/render.rs", DIAGRAM_RENDER),
        ("preview/state.rs", PREVIEW_STATE),
        ("preview/request.rs", PREVIEW_REQUEST),
    ] {
        assert!(
            source.to_lowercase().contains("offset in teeth"),
            "{name} no longer says the offset is in teeth"
        );
    }
}

/// The doc of `orientation` names the side the positive sign is on the way the picture
/// shows it (right-hand side, `y` down), not the stale "to the left ... in the drawing's own
/// axes". Fails when that sentence returns or the right-hand statement is lost.
#[test]
fn the_orientation_doc_names_the_right_hand_side_of_the_screen() {
    assert!(
        !DIAGRAM_GEOMETRY.contains("lies to the left"),
        "the stale sentence is back"
    );
    assert!(!DIAGRAM_GEOMETRY.contains("in the drawing's own axes"));
    let doc: String = DIAGRAM_GEOMETRY
        .lines()
        .filter(|line| line.starts_with("///"))
        .collect::<Vec<_>>()
        .join(" ");
    assert!(doc.contains("positive when `b` lies on the"));
    assert!(doc.contains("right-hand side of `origin -> a`"));
    assert!(doc.contains("`y` axis points down"));
}

/// The number of variants of `pub enum Freshness`, counted from the source.
fn freshness_variant_count() -> usize {
    let from = LIVE_UPDATE
        .find("pub enum Freshness {")
        .expect("the enum is declared in live_update.rs");
    let body = &LIVE_UPDATE[from..];
    let end = body.find("\n}").expect("the enum ends");
    body[..end]
        .lines()
        .skip(1)
        .filter(|line| line.starts_with("    ") && !line.starts_with("     "))
        .filter(|line| line.trim_start().starts_with(char::is_uppercase))
        .count()
}

/// The tier count of the `live_update` module doc is the number of `Freshness`
/// variants: it says that many outcomes and lists that many numbered ones.
///
/// Fails when a variant is added or removed without the doc following.
#[test]
fn the_live_update_doc_counts_the_freshness_variants() {
    let count = freshness_variant_count();
    let words = [
        "zero", "one", "two", "three", "four", "five", "six", "seven",
    ];
    let word = words.get(count).expect("a small enum");
    let doc: Vec<&str> = LIVE_UPDATE
        .lines()
        .take_while(|line| line.starts_with("//!"))
        .collect();
    assert!(
        doc.iter()
            .any(|line| line.contains(&format!("{word} outcomes"))),
        "the module doc does not say {word} outcomes"
    );
    let numbered = doc
        .iter()
        .filter_map(|line| line.strip_prefix("//! "))
        .filter(|line| line.starts_with(|c: char| c.is_ascii_digit()) && line.contains(". **"))
        .count();
    assert_eq!(numbered, count, "the numbered outcomes of the module doc");
    assert_eq!(
        count, 4,
        "the premise: Pinned, Fresh, FailedTiers, Unsolvable"
    );
}

/// The README and the crate doc describe the planner as it is: a
/// finished solve (`resolve_dirty` is no longer measured against a 50 ms budget) with no clock and no budget. The README names no `InstantClock` (the type is gone) and
/// every symbol it names as the planner exists; `lib.rs` speaks of no budgeted
/// `resolve_dirty`; `preview/plan.rs` no longer says a zero duration forces a stale plan.
///
/// Fails when any of those phrases comes back or the README names a symbol the code lacks.
#[test]
fn the_readme_and_crate_docs_describe_a_planner_without_a_clock() {
    assert!(
        !README.contains("InstantClock"),
        "README names the removed clock"
    );
    assert!(
        README.contains("plan_preview_limited")
            && LIVE_UPDATE.contains("pub fn plan_preview_limited"),
        "the planner the README names exists"
    );
    assert!(
        README.contains("preview::Outlines") && PREVIEW_STATE.contains("pub struct Outlines"),
        "the Outlines the README names exist"
    );
    assert!(
        !LIVE_UPDATE.contains("InstantClock") && !LIB.contains("InstantClock"),
        "no doc names the removed clock"
    );
    assert!(
        !LIB.contains("budgeted"),
        "lib.rs speaks of a budgeted solve"
    );
    assert!(
        LIB.contains("no\n//! clock") || LIB.contains("no clock"),
        "lib.rs says the planner has no clock"
    );
    assert!(
        !PREVIEW_PLAN.contains("Duration::ZERO"),
        "plan.rs still says a zero duration forces a stale plan"
    );
    assert!(
        PREVIEW_PLAN.contains("no clock and no budget"),
        "plan.rs says the planner takes no clock and no budget"
    );
}
