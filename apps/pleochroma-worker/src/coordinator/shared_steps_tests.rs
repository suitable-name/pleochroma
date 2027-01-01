//! The steps the relays and lanes share exist once. Read from the source tree, so a
//! second copy in a new file is found too.

use std::path::{Path, PathBuf};

/// The `.rs` files below `dir`, test files left out.
fn source_files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("the source folder can be read") {
        let path = entry.expect("a folder entry").path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        if path.is_dir() {
            if name != "tests" {
                source_files(&path, found);
            }
        } else if path.extension().is_some_and(|ext| ext == "rs")
            && !name.ends_with("tests.rs")
            && name != "fixtures.rs"
        {
            found.push(path);
        }
    }
}

/// The files below `src/coordinator` whose code outside inline test modules holds `needle`,
/// once for each occurrence, sorted.
fn holders(needle: &str) -> Vec<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/coordinator");
    let mut files = Vec::new();
    source_files(&root, &mut files);
    let mut found = Vec::new();
    for path in files {
        let text = std::fs::read_to_string(&path)
            .expect("a source file can be read")
            .replace("\r\n", "\n");
        let code = text.split("\nmod tests {").next().unwrap_or_default();
        let relative = path
            .strip_prefix(&root)
            .expect("below the root")
            .to_string_lossy()
            .replace('\\', "/");
        found.extend(code.matches(needle).map(|_| relative.clone()));
    }
    found.sort();
    found
}

/// The live-pass relay is the one stream relay: cancel, hang-up and write bounds are its own.
/// Fails when a second relay loop is written or the live pass stops using this one.
#[test]
fn the_stream_relay_exists_once() {
    assert_eq!(holders("fn relay_events"), ["relay.rs"]);
    assert_eq!(holders("relay::forward("), ["live_pass.rs"]);
}

/// Tilt curves, RI range and pattern score go through one single-reply relay. Fails when one of
/// them reads its worker's reply on its own.
#[test]
fn the_single_reply_relay_exists_once() {
    assert_eq!(holders("fn forward_single_reply"), ["forward.rs"]);
    assert_eq!(
        holders("forward_single_reply::<"),
        ["pattern_score.rs", "ri_range.rs", "tilt.rs"]
    );
}

/// The relays write their errors through `ReplyWrites`; the one other `write_error` is the job
/// route's own. Fails when a relay gets a hand-written error writer again.
#[test]
fn no_relay_has_its_own_error_writer() {
    assert_eq!(holders("fn write_error"), ["job/mod.rs"]);
}

/// Waiting for an idle worker with a filter is one function. Fails when a copy appears.
#[test]
fn the_wait_for_an_idle_worker_exists_once() {
    assert_eq!(holders("fn wait_for_idle_worker"), ["forward.rs"]);
}

/// The registry's liveness thread and a lane's heartbeat send `PING` through one helper. Fails
/// when either writes its own.
#[test]
fn the_ping_is_written_in_one_place() {
    assert_eq!(holders("ClientMessage::Ping {"), ["ping.rs"]);
}

/// A chunk's and a relay's `CANCEL` are written by the one reader; the batch lane's pipelined
/// protocol has its own. Fails when a second chunk or relay write appears.
#[test]
fn the_cancel_of_a_request_is_written_in_one_place() {
    assert_eq!(
        holders("ClientMessage::Cancel(Cancel"),
        ["batch/remote.rs", "lanes/reader.rs"]
    );
}
