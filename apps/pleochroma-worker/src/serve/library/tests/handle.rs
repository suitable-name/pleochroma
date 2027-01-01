//! Tests for [`LibraryHandle`]: the database opens on the first library request and not
//! before, a handle around an open database never reopens it, and a failed open is an
//! error reply that the next request retries.

use super::fixtures::{fresh_library_path, populated_temp_db};
use crate::serve::{
    library::{LIBRARY_ERROR_CODE, LibraryHandle},
    socket::open_library_database,
};
use pleochroma_net::library::{LibraryRequest, LibraryResponse};
use pleochroma_vault::db::sqlite::Database;

#[test]
fn a_lazy_handle_opens_the_database_on_its_first_request_and_keeps_it() {
    let path = populated_temp_db();
    let library = LibraryHandle::lazy(path.clone(), None);
    assert!(!library.is_open(), "building the handle opens nothing");

    let response = library.handle(&LibraryRequest::FilterOptions);
    assert!(
        matches!(response, LibraryResponse::FilterOptions { .. }),
        "{response:?}"
    );
    assert!(library.is_open());

    let response = library.handle(&LibraryRequest::FetchDesign { entry_id: 1 });
    assert!(
        matches!(response, LibraryResponse::Design(_)),
        "{response:?}"
    );

    drop(library);
    std::fs::remove_file(&path).ok();
}

#[test]
fn a_handle_around_an_open_database_serves_it_without_a_path() {
    let path = populated_temp_db();
    let db = Database::open_read_only(path.to_str().unwrap()).unwrap();
    let library = LibraryHandle::open(db);
    assert!(library.is_open());

    let response = library.handle(&LibraryRequest::FetchDesign { entry_id: 1 });
    assert!(
        matches!(response, LibraryResponse::Design(_)),
        "{response:?}"
    );

    drop(library);
    std::fs::remove_file(&path).ok();
}

/// A library file replaced by rename (a restore) is served by the NEXT request of a
/// connection that already had the old one open, not only by new connections; a file left in
/// place keeps its open database.
#[cfg(unix)]
#[test]
fn a_replaced_library_file_is_opened_again_by_a_connection_that_had_the_old_one() {
    let path = populated_temp_db();
    let library = LibraryHandle::lazy(path.clone(), None);
    let design =
        |library: &LibraryHandle| library.handle(&LibraryRequest::FetchDesign { entry_id: 1 });

    assert!(matches!(design(&library), LibraryResponse::Design(_)));
    assert!(
        matches!(design(&library), LibraryResponse::Design(_)),
        "an untouched file keeps serving"
    );

    // A restore: an empty library is renamed over the file the handle has open.
    let replacement = fresh_library_path("replacement-library");
    drop(Database::new(Some(replacement.to_str().unwrap())).unwrap());
    std::fs::rename(&replacement, &path).unwrap();
    assert!(
        matches!(design(&library), LibraryResponse::NotFound),
        "the handle serves the file the path names now"
    );

    drop(library);
    std::fs::remove_file(&path).ok();
    std::fs::remove_file(path.with_extension("sqlite-wal")).ok();
    std::fs::remove_file(path.with_extension("sqlite-shm")).ok();
}

/// A connection opened as immutable never sees a later commit, so the handle opens the
/// library again for the next request. Fails when the immutable connection is kept.
#[test]
fn a_library_opened_immutable_is_opened_again_and_sees_later_commits() {
    let path = populated_temp_db();
    let text = path.to_str().unwrap();
    let immutable = Database::open_read_only_immutable(text).unwrap();
    let library = LibraryHandle::holding(path.clone(), immutable);
    let title = |library: &LibraryHandle| {
        let response = library.handle(&LibraryRequest::FetchDesign { entry_id: 1 });
        let LibraryResponse::Design(record) = response else {
            panic!("expected Design, got {response:?}");
        };
        record.title
    };
    assert_eq!(title(&library), "Round Brilliant");

    let writer = Database::new(Some(text)).unwrap();
    writer.rename_diagram_entry(1, "Renamed later").unwrap();
    drop(writer);

    assert_eq!(title(&library), "Renamed later");
}

/// The open the server makes at start refuses a library whose schema is too old to
/// serve (here a database without any table) and names the reason. Fails when the start-up open
/// skips the schema check.
#[test]
fn a_library_of_an_older_schema_is_refused_by_the_start_up_open() {
    let old = fresh_library_path("older-schema");
    std::fs::File::create(&*old).unwrap();

    let Err(message) = open_library_database(&old) else {
        panic!("a library without its tables must not be served");
    };

    assert!(message.contains("too old to serve"), "{message}");
    let current = populated_temp_db();
    assert!(
        open_library_database(&current).is_ok(),
        "a current library opens"
    );
}

/// The identity a handle compares: the same file reads the same, a path with no file reads as
/// none, and a handle around a database it was given never looks at any path.
#[test]
fn a_files_identity_is_stable_and_missing_for_a_missing_file() {
    use crate::serve::library::handle::file_identity;

    let path = populated_temp_db();
    assert!(file_identity(&path).is_some());
    assert_eq!(file_identity(&path), file_identity(&path));
    assert_eq!(file_identity(&fresh_library_path("no-such-library")), None);
    std::fs::remove_file(&path).ok();
}

#[test]
fn a_handle_over_a_missing_file_answers_an_error_and_retries_on_the_next_request() {
    let path = fresh_library_path("lazy-library");
    let library = LibraryHandle::lazy(path.clone(), None);

    let response = library.handle(&LibraryRequest::FilterOptions);
    let LibraryResponse::Error(error) = response else {
        panic!("expected LibraryResponse::Error, got {response:?}");
    };
    assert_eq!(error.code, LIBRARY_ERROR_CODE);
    assert!(
        !error.message.contains(path.to_str().unwrap()),
        "the peer must not see the server's path: {}",
        error.message
    );
    assert!(!library.is_open());
    assert!(!path.exists(), "a read-only open never creates the file");

    // The file appears (a restore, a late mount): the same handle opens it now.
    drop(Database::new(Some(path.to_str().unwrap())).unwrap());
    let response = library.handle(&LibraryRequest::FilterOptions);
    assert!(
        matches!(response, LibraryResponse::FilterOptions { .. }),
        "{response:?}"
    );
    assert!(library.is_open());

    drop(library);
    std::fs::remove_file(&path).ok();
}
