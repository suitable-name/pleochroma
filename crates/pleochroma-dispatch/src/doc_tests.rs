//! The contract text is on the public items, which are what the crate documents.
//!
//! In private module docs nobody reading the published documentation would see the run
//! loop, the waiting rule, the panic rule and the determinism text. These tests read the
//! sources and pin where that text is, and that private links and wrong wording stay out of
//! the published docs.

const LIB: &str = include_str!("lib.rs");
const POOL: &str = include_str!("pool/mod.rs");
const MERGE: &str = include_str!("merge/mod.rs");
const RATE: &str = include_str!("rate/mod.rs");
const SAMPLE_CURSOR: &str = include_str!("sample_cursor/mod.rs");
const README: &str = include_str!("../README.md");

/// Every non-test source file of the crate.
const PRODUCTION_SOURCES: [&str; 11] = [
    include_str!("lib.rs"),
    include_str!("bench_support.rs"),
    include_str!("cancel.rs"),
    include_str!("lane.rs"),
    include_str!("merge/mod.rs"),
    include_str!("pool/mod.rs"),
    include_str!("pool/epoch.rs"),
    include_str!("pool/feed.rs"),
    include_str!("pool/lane_loop.rs"),
    include_str!("rate/mod.rs"),
    include_str!("sample_cursor/mod.rs"),
];

/// `text` with every run of whitespace collapsed to one space, so a phrase that wraps over
/// several doc lines is found as one.
fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The module-level (`//!`) doc of `source`.
fn module_doc(source: &str) -> String {
    let lines: Vec<&str> = source
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("//!"))
        .collect();
    words(&lines.join(" "))
}

/// The doc comment on the item whose line starts with `item` (attributes in between are
/// skipped).
fn item_doc(source: &str, item: &str) -> String {
    let lines: Vec<&str> = source.lines().collect();
    let at = lines
        .iter()
        .position(|line| line.trim_start().starts_with(item))
        .unwrap_or_else(|| panic!("`{item}` is not in the source"));
    let mut doc = Vec::new();
    for line in lines[..at].iter().rev() {
        let line = line.trim_start();
        if let Some(text) = line.strip_prefix("///") {
            doc.push(text);
        } else if !line.starts_with("#[") {
            break;
        }
    }
    doc.reverse();
    words(&doc.join(" "))
}

fn assert_has(doc: &str, what: &str, phrases: &[&str]) {
    for phrase in phrases {
        assert!(doc.contains(phrase), "{what} lacks `{phrase}`: {doc}");
    }
}

/// The crate docs say where the contract of the pool and the merger is written.
#[test]
fn the_crate_doc_points_at_the_published_contract() {
    assert_has(
        &module_doc(LIB),
        "the crate doc",
        &[
            "its documentation holds the run loop, the waiting rule, the panic rule and the progress rule",
            "its documentation holds the determinism contract",
        ],
    );
}

/// The run loop, the waiting rule, the panic rule, the determinism text and the progress
/// rule are on `LanePool`, not only in the private module doc.
#[test]
fn the_pool_contract_is_on_the_public_pool_type() {
    let doc = item_doc(POOL, "pub struct LanePool {");
    assert_has(
        &doc,
        "the LanePool doc",
        &[
            "# One run",
            "`dispatch-lane-<index>`",
            "size a chunk from its own [`RateModel`]",
            "# The waiting rule",
            "waits while any other lane still has a chunk in flight",
            "# Panics in caller code",
            "A lane that panics inside `render_chunk` is treated as a failed chunk",
            "the panic message is part of the [`PoolEvent::LaneFailed`] text",
            "# Determinism",
            "bit-identical",
            "Progress rule:",
        ],
    );
    let module = module_doc(POOL);
    assert!(
        !module.contains("# One run") && !module.contains("# The waiting rule"),
        "the module doc points at the contract, it does not hold it: {module}"
    );
}

/// The determinism contract is on `Merger`.
#[test]
fn the_merge_determinism_contract_is_on_the_public_merger_type() {
    assert_has(
        &item_doc(MERGE, "pub struct Merger {"),
        "the Merger doc",
        &[
            "# Determinism of the float summation",
            "bit-identical",
            "# Invalid values",
            "# Memory",
        ],
    );
}

/// A module-level doc links to nothing private: `Self::with_parked_budget` in a `//!`
/// block named a method no reader of the module doc could resolve.
#[test]
fn no_module_doc_links_through_self() {
    for (name, source) in [
        ("lib", LIB),
        ("pool", POOL),
        ("merge", MERGE),
        ("rate", RATE),
        ("sample_cursor", SAMPLE_CURSOR),
    ] {
        let doc = module_doc(source);
        assert!(
            !doc.contains("Self::with_parked_budget"),
            "the {name} module doc links `Self::with_parked_budget`: {doc}"
        );
    }
}

/// The merge says what it does with a chunk the budget cannot take, in the words the pool
/// uses: back-pressure the lane waits out, not a refusal the lane fails on. The module
/// doc does not say "refuses" at all.
#[test]
fn the_merge_doc_and_the_pool_doc_agree_on_a_full_budget() {
    let module = module_doc(MERGE);
    assert!(
        !module.contains("refuses"),
        "the merge module doc says it refuses: {module}"
    );
    assert_has(
        &item_doc(MERGE, "pub struct Merger {"),
        "the Merger doc",
        &["A refusal is back-pressure, not a lane fault"],
    );
    assert_has(
        &item_doc(POOL, "pub struct LanePool {"),
        "the LanePool doc",
        &["waits for the merge frontier to move and offers the same buffer again"],
    );
}

/// a deferral is back-pressure (the chunk goes back to the cursor, no failure)
/// and a refused thread start is the one lane without a `LaneStarted`.
#[test]
fn the_event_docs_say_what_a_deferral_and_a_refused_spawn_are() {
    let pool_doc = item_doc(POOL, "pub enum PoolEvent {");
    assert_has(
        &pool_doc,
        "the PoolEvent doc",
        &[
            "The one lane that never gets [`Self::LaneStarted`] is a lane whose thread the system refused to start",
            "its [`Self::LaneFailed`] and [`Self::LaneRetired`] are the only events it gets",
        ],
    );
    let deferred = item_doc(POOL, "ChunkDeferred {");
    assert_has(
        &deferred,
        "the ChunkDeferred doc",
        &[
            "the lane gives the chunk back to the cursor and traces another range: that is no failure",
            "every `DEFERRAL_LOG_EVERY` waits (50)",
        ],
    );
    assert!(
        !words(POOL).contains("fails the chunk"),
        "a deferral give-up is no failure"
    );
    assert_has(
        &item_doc(POOL, "pub struct LanePool {"),
        "the LanePool doc",
        &["That is the first of two cases in which a traced chunk is thrown away"],
    );
}

/// the chunk ceiling doc names the worker's request cap it is, and the test that pins
/// its value.
#[test]
fn the_chunk_ceiling_doc_names_the_request_cap_and_its_test() {
    let doc = item_doc(RATE, "pub const DEFAULT_MAX_CHUNK_SAMPLES");
    assert_has(
        &doc,
        "the DEFAULT_MAX_CHUNK_SAMPLES doc",
        &[
            "MAX_SAMPLES_PER_REQUEST",
            "the_chunk_ceiling_is_the_workers_request_ceiling",
        ],
    );
}

/// The invalid-pixel bound, and why it exists, is stated where the counter is read.
#[test]
fn the_dropped_pixels_doc_names_the_sample_radiance_bound() {
    assert_has(
        &item_doc(MERGE, "pub fn dropped_pixels"),
        "the dropped_pixels doc",
        &[
            "`done * MAX_SAMPLE_RADIANCE`",
            "no genuine pixel sum of `done` samples exceeds 2^94 times `done`",
            "overflowing to infinity",
        ],
    );
}

/// The cursor's contract headings are on the public `SampleCursor` type, the one the crate
/// documents.
#[test]
fn the_cursor_contract_is_on_the_public_cursor_type() {
    assert_has(
        &item_doc(SAMPLE_CURSOR, "pub struct SampleCursor {"),
        "the SampleCursor doc",
        &[
            "# Why a shared claim point",
            "# Disjointness",
            "# Two retry piles",
            "That guarantee is by construction for fresh claims only",
        ],
    );
}

/// The README promises exactly what the crate does: the proviso on disjointness, the three
/// protocol items the crate imports, and a testing section that matches the tree.
#[test]
fn the_readme_matches_the_crate() {
    let readme = words(README);
    assert_has(
        &readme,
        "the README",
        &[
            "by construction for fresh claims only: a range given back to it must be one the caller holds and gives up once",
            "(for `SceneState`, the `messages::LostLight` count of what a chunk lost, and the `radiance::shuffle::is_valid_sample` test the merge applies)",
            "`lane/tests.rs`",
            "`cancel/tests.rs`",
            "`pool/epoch/tests.rs`",
            "`pool/lane_loop/tests.rs`",
            "`doc_tests.rs`",
            "--features bench-support",
        ],
    );
    for (name, source) in [
        ("lane", PRODUCTION_SOURCES[3]),
        ("cancel", PRODUCTION_SOURCES[2]),
        ("epoch", PRODUCTION_SOURCES[6]),
        ("lane_loop", PRODUCTION_SOURCES[8]),
    ] {
        assert!(
            !source.lines().any(|line| line.starts_with("mod tests {")),
            "{name} keeps an inline test module, the README says every test module is a file"
        );
    }
}

/// The crate imports exactly `SceneState`, `messages::LostLight` and
/// `radiance::shuffle::is_valid_sample` from the protocol crate, which is what the README and
/// the crate doc say.
#[test]
fn the_protocol_imports_are_the_three_the_docs_name() {
    let mut imports: Vec<&str> = PRODUCTION_SOURCES
        .iter()
        .flat_map(|source| source.lines())
        .map(str::trim_start)
        .filter(|line| line.starts_with("use pleochroma_net::"))
        .collect();
    imports.sort_unstable();
    imports.dedup();
    assert_eq!(
        imports,
        [
            "use pleochroma_net::SceneState;",
            "use pleochroma_net::messages::LostLight;",
            "use pleochroma_net::radiance::shuffle::is_valid_sample;",
            "use pleochroma_net::{SceneState, messages::LostLight};",
        ]
    );
}

/// The public sizing function of the rate module does not link a private item of the pool.
#[test]
fn the_public_rate_doc_does_not_link_the_private_epoch() {
    let doc = item_doc(RATE, "pub fn tail_aware_samples");
    assert!(!doc.contains("pool::epoch"), "{doc}");
    assert!(!doc.contains("Epoch"), "{doc}");
    assert_has(
        &doc,
        "the tail_aware_samples doc",
        &["[`crate::SampleCursor::unclaimed`]"],
    );
    assert!(!module_doc(RATE).contains("pool::epoch"));
}
