//! What the pages share is written once. These tests read the sources.

const RENDER: &str = include_str!("render.rs");
const RENDER_ADD: &str = include_str!("render_add.rs");
const RENDER_ROWS: &str = include_str!("render_rows.rs");
const REMOTE_ADMIN: &str = include_str!("settings_remote_admin.rs");
const SETTINGS_NETWORK: &str = include_str!("settings_network.rs");
const OVERVIEW: &str = include_str!("overview.rs");
const PAIR: &str = include_str!("pair.rs");
const WORKER_MODE: &str = include_str!("worker_mode.rs");
const WORKER_CHOICES: &str = include_str!("worker_mode/choices.rs");
const WORKER_SUPPORT: &str = include_str!("worker_support.rs");
const ROWS: &str = include_str!("../util/rows.rs");
const CODE_LIFE: &str = include_str!("../util/code_life.rs");
const SETTINGS_REMOTE_STORE: &str = include_str!("../../settings/remote_admin.rs");

/// The text of `source` before its test module.
fn production(source: &str) -> &str {
    source
        .split_once("#[cfg(test)]")
        .map_or(source, |(before, _)| before)
}

/// Fails when a page writes its own row synchroniser again.
#[test]
fn the_row_synchroniser_has_one_definition() {
    assert!(ROWS.contains("pub fn sync_rows<"));
    for (name, source) in [("render.rs", RENDER), ("remote admin", REMOTE_ADMIN)] {
        assert!(!source.contains("fn sync_rows"), "{name}");
        assert!(source.contains("rows::sync_rows"), "{name}");
    }
}

/// Fails when Settings or Overview writes its own "ago" words.
#[test]
fn settings_and_overview_take_the_ago_words_from_one_place() {
    for (name, source) in [
        ("settings_network.rs", SETTINGS_NETWORK),
        ("settings_remote_admin.rs", REMOTE_ADMIN),
        ("overview.rs", OVERVIEW),
    ] {
        assert!(!source.contains("fn ago("), "{name}");
        assert!(source.contains("text::ago"), "{name}");
    }
}

/// Fails when a code dialog keeps a code life of its own.
#[test]
fn the_three_code_dialogs_share_one_code_life() {
    assert!(CODE_LIFE.contains("pub struct LiveCode"));
    for (name, source) in [
        ("render_add.rs", RENDER_ADD),
        ("settings_remote_admin.rs", REMOTE_ADMIN),
        ("pair.rs", PAIR),
    ] {
        assert!(source.contains("LiveCode"), "{name}");
        assert!(!source.contains("struct LiveCode"), "{name}");
    }
}

/// Fails when the worker page counts threads or maps the mode index itself.
#[test]
fn the_thread_count_and_the_mode_index_have_one_definition() {
    assert!(RENDER_ROWS.contains("fn logical_threads()"));
    assert!(RENDER_ROWS.contains("fn mode_index("));
    for (name, source) in [
        ("render.rs", RENDER),
        ("worker_mode.rs", WORKER_MODE),
        ("choices.rs", WORKER_CHOICES),
        ("worker_support.rs", WORKER_SUPPORT),
    ] {
        for own in [
            "fn max_threads",
            "fn logical_threads",
            "fn mode_index",
            "fn mode_from_index",
            "available_parallelism",
        ] {
            assert!(!production(source).contains(own), "{name} has {own}");
        }
    }
}

/// Fails when a page that imports `unix_now` also calls it by its full path.
#[test]
fn an_imported_unix_now_is_not_called_by_full_path() {
    for (name, source) in [("render.rs", RENDER), ("remote admin", REMOTE_ADMIN)] {
        assert!(source.contains("status::unix_now"), "{name}");
        assert!(!source.contains("status::unix_now("), "{name}");
    }
}

/// Fails when the unused ordering helper of the access list comes back beside the page's own
/// filter.
#[test]
fn the_access_list_has_no_second_unused_helper() {
    assert!(REMOTE_ADMIN.contains("fn access_rows("));
    assert!(!SETTINGS_REMOTE_STORE.contains("fn remote_devices"));
}

/// Fails when a page tests the clock text or the link mask again; `util.rs` does.
#[test]
fn the_clock_text_and_the_link_mask_are_tested_in_one_place() {
    let util = include_str!("../util.rs");
    assert!(util.contains("fn the_clock_rounds_up_to_whole_seconds"));
    assert!(util.contains("fn a_masked_link_keeps_its_address_and_hides_its_code"));
    for (name, source) in [
        ("render.rs", RENDER),
        ("render_add.rs", RENDER_ADD),
        ("settings_remote_admin.rs", REMOTE_ADMIN),
    ] {
        let tests = &source[production(source).len()..];
        assert!(!tests.contains("clock_text("), "{name}");
        assert!(!tests.contains("mask_link("), "{name}");
    }
}
