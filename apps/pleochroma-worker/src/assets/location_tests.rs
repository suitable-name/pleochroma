//! Where the cache folder and its size come from, and that a setting that does not parse is
//! reported, not swallowed.

use super::*;
use std::{
    ffi::OsString,
    sync::{Arc, Mutex},
};

const MIB: u64 = 1024 * 1024;

/// Captured log text.
#[derive(Clone, Default)]
struct LogSink(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for LogSink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Everything `run` logs on this thread, as text.
pub fn log_of<R>(run: impl FnOnce() -> R) -> (R, String) {
    let sink = LogSink::default();
    let writer = sink.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .finish();
    let result = tracing::subscriber::with_default(subscriber, run);
    let text = String::from_utf8(sink.0.lock().unwrap().clone()).unwrap();
    (result, text)
}

fn anchor() -> PathBuf {
    Path::new("data").join("library.sqlite")
}

#[test]
fn the_storage_folder_comes_from_the_environment_then_the_settings_then_the_anchor() {
    let env = Some(OsString::from("env-folder"));
    let stored = Some(PathBuf::from("settings-folder"));
    assert_eq!(
        storage_dir(env, stored.clone(), &anchor(), "x"),
        Path::new("env-folder")
    );
    assert_eq!(
        storage_dir(None, stored, &anchor(), "x"),
        Path::new("settings-folder")
    );
    assert_eq!(
        storage_dir(None, None, &anchor(), "x"),
        Path::new("data").join("x")
    );
    // The same order for the cache's size.
    let (_, cap) = location_from(
        (None, Some("5".to_owned())),
        (None, Some(7 * MIB)),
        &anchor(),
    );
    assert_eq!(cap, 5 * MIB);
    let (_, cap) = location_from((None, None), (None, Some(7 * MIB)), &anchor());
    assert_eq!(cap, 7 * MIB);
    let (dir, cap) = location_from((None, None), (None, None), &anchor());
    assert_eq!(cap, DEFAULT_CACHE_BYTES);
    assert_eq!(dir, Path::new("data").join(DEFAULT_DIR_NAME));
}

/// The order of the cache folder's sources: the explicit folder of the `serve` arguments, then
/// the environment, then the settings file, then the default beside the data folder. Fails if
/// the environment or the settings file redirects an explicit folder (the case that made
/// every HDR test of a second run share one cache).
#[test]
fn an_explicit_cache_folder_beats_the_environment_the_settings_and_the_default() {
    let env = Some(OsString::from("env-folder"));
    let stored = Some(PathBuf::from("settings-folder"));
    let explicit = Path::new("explicit-folder");
    let resolved = |env: Option<OsString>, stored: Option<PathBuf>| {
        location_from((env, None), (stored, None), &anchor()).0
    };

    assert_eq!(
        explicit_first(Some(explicit), resolved(env.clone(), stored.clone())),
        explicit,
        "over the environment and the settings"
    );
    assert_eq!(
        explicit_first(Some(explicit), resolved(None, None)),
        explicit
    );
    assert_eq!(
        explicit_first(None, resolved(env, stored.clone())),
        Path::new("env-folder"),
        "without an explicit folder the environment still wins"
    );
    assert_eq!(
        explicit_first(None, resolved(None, stored)),
        Path::new("settings-folder")
    );
    assert_eq!(
        explicit_first(None, resolved(None, None)),
        Path::new("data").join(DEFAULT_DIR_NAME)
    );
    // Through the public entry, whatever this process's environment holds.
    assert_eq!(configured_location(Some(explicit), &anchor()).0, explicit);
}

#[test]
fn an_environment_number_that_does_not_parse_is_ignored_with_a_warning_not_silently() {
    let ((_, cap), log) = log_of(|| {
        location_from(
            (None, Some("lots".to_owned())),
            (None, Some(3 * MIB)),
            &anchor(),
        )
    });
    assert_eq!(cap, 3 * MIB, "the setting below the bad value applies");
    assert!(
        log.contains(CACHE_MIB_ENV) && log.contains("lots"),
        "{log:?}"
    );
    // A value that parses logs nothing.
    let (_, log) = log_of(|| location_from((None, Some("9".to_owned())), (None, None), &anchor()));
    assert!(log.is_empty(), "{log:?}");
    // A positive-only setting refuses zero.
    let (number, log) = log_of(|| whole_number_from_env("X", Some("0".to_owned()), false));
    assert_eq!(number, None);
    assert!(log.contains("positive"), "{log:?}");
    assert_eq!(
        whole_number_from_env("X", Some(" 4 ".to_owned()), false),
        Some(4)
    );
}
