//! What a restore reads back, and that it neither waits for a held library nor stops at a
//! poisoned one.

use super::{decode_stored, load_stored};
use crate::gui::{
    answer_while_locked,
    rough_colour::{
        accept_guard::{FitWrite, write_fit},
        store::colour_rows,
        test_store::{LibraryFile, save_colour, save_rows},
        wizard::{
            state::{LoadedColour, State},
            test_fixtures,
        },
    },
    vault_desk::Vault,
};
use pleochroma_cut_core::rough_plan::{
    photometry::ResampledImage,
    zoned_plan::{RoughColour, ZONING_FORMAT_VERSION},
};
use pleochroma_vault::db::sqlite::Database;
use std::sync::{Arc, Mutex, atomic::AtomicBool};

/// The shared picture with one value of its own, which a cached photo must keep.
fn image() -> ResampledImage {
    let mut picture = test_fixtures::image(4, 3);
    picture.values[1] = [0.5; 3];
    picture
}

fn colour(created: i64) -> RoughColour {
    RoughColour {
        zoned: State::new().geometry_or_empty(),
        // Not a fit report: the zones and the photos still come back.
        fit_json: "{\"fit\":true}".to_owned(),
        version: ZONING_FORMAT_VERSION,
        created,
    }
}

/// Stores the color of plan 9 and the photos of views 0 and 3.
fn seed(db: &Database) {
    let image = image();
    save_colour(db, 9, &colour(1), &[(0, &image), (3, &image)]);
}

/// A library in memory whose plan 9 is seeded.
fn vault() -> Arc<Mutex<Database>> {
    let db = Database::new(Some(":memory:")).expect("in-memory vault");
    seed(&db);
    Arc::new(Mutex::new(db))
}

/// The library over the shared handle `db` alone.
fn shared(db: &Arc<Mutex<Database>>) -> Vault {
    Vault::for_test(Arc::clone(db), None)
}

fn views_of(views: &[(u32, ResampledImage)]) -> Vec<u32> {
    views.iter().map(|(view, _)| *view).collect()
}

#[test]
fn a_stored_colour_is_read_back_with_its_cached_photos_and_says_what_is_unusable() {
    let library = shared(&vault());
    let image = image();

    let go = AtomicBool::new(false);
    assert!(
        load_stored(&library, 10, &go).unwrap().is_none(),
        "another plan has nothing"
    );
    // A cancelled restore reads nothing.
    let stop = AtomicBool::new(true);
    assert_eq!(
        load_stored(&library, 9, &stop).err(),
        Some("Cancelled.".to_owned())
    );
    let restored = load_stored(&library, 9, &go)
        .unwrap()
        .expect("a stored color");
    assert_eq!(views_of(&restored.views), [0, 3]);
    // Transmittance and coverage are cached as f16 (`zoned_plan/photo.rs`), so those two
    // compare within the f16 half-ULP (far below the photo noise); grid, variance and mask
    // are stored exactly.
    let back = &restored.views[0].1;
    assert_eq!(back.grid, image.grid);
    assert_eq!(back.variance, image.variance);
    assert_eq!(back.mask, image.mask);
    let within_f16 =
        |a: f32, b: f32| (a - b).abs() <= 2.0_f32.powi(-11) * a.abs().max(2.0_f32.powi(-14));
    assert_eq!(back.values.len(), image.values.len());
    for (got, want) in back.values.iter().zip(&image.values) {
        for (g, w) in got.iter().zip(want) {
            assert!(within_f16(*w, *g), "transmittance {g} vs {w}");
        }
    }
    assert_eq!(back.coverage.len(), image.coverage.len());
    for (g, w) in back.coverage.iter().zip(&image.coverage) {
        assert!(within_f16(*w, *g), "coverage {g} vs {w}");
    }
    // 0.5 is exact in f16, so it must round-trip bitwise: a coarser format fails here.
    assert_eq!(back.values[1][0].to_bits(), 0.5_f32.to_bits());
    assert!(restored.fit.is_none());
    assert_eq!(restored.problems.len(), 1);
    assert!(
        restored.problems[0].contains("fit report"),
        "{:?}",
        restored.problems
    );
    assert_eq!(restored.zoned, colour(1).zoned);

    // A photo of one view that cannot be decoded leaves the other view.
    let db = vault();
    let (row, mut photos) =
        colour_rows(11, &colour(1), &[(0, &image), (3, &image)]).expect("rows");
    for photo in &mut photos {
        if photo.view == 3 && photo.kind == "transmittance" {
            photo.encoding = "x9".to_owned();
        }
    }
    save_rows(&db.lock().expect("vault"), &row, &photos);
    let (mut newer, photos) = colour_rows(12, &colour(1), &[]).expect("rows");
    newer.version = ZONING_FORMAT_VERSION + 1;
    save_rows(&db.lock().expect("vault"), &newer, &photos);
    let library = shared(&db);

    let restored = load_stored(&library, 11, &go)
        .unwrap()
        .expect("a stored color");
    assert_eq!(views_of(&restored.views), [0]);
    let unknown = "The cached transmittance image of view 3 has an unknown encoding 'x9'.";
    assert!(
        restored.problems.iter().any(|problem| problem == unknown),
        "{:?}",
        restored.problems
    );

    let refused = load_stored(&library, 12, &go).expect_err("a newer version");
    assert!(
        refused.starts_with("The stored rough color cannot be used: "),
        "{refused}"
    );

    // A Cancel reaches the decoding.
    let stored = db
        .lock()
        .expect("vault")
        .colour_with_photos(9)
        .expect("readable");
    assert_eq!(
        decode_stored(stored, 9, &stop).err(),
        Some("Cancelled.".to_owned())
    );
}

/// A crash of another thread while it held the library does not end the wizard's work,
/// whether the reads have a connection of their own or go through the shared handle.
#[test]
fn a_library_whose_lock_was_poisoned_still_restores_and_stores() {
    for own_connection in [true, false] {
        let library = LibraryFile::new();
        seed(&library.open());
        let db = Arc::new(library.window());
        let other = Arc::clone(&db);
        let crashed = std::thread::spawn(move || {
            let _held = other.lock().expect("not poisoned yet");
            panic!("a crash while the library is held");
        });
        assert!(crashed.join().is_err());
        assert!(db.is_poisoned());

        let path = library.path.to_str().expect("a UTF-8 path").to_owned();
        let vault = Vault::for_test(Arc::clone(&db), own_connection.then_some(path));
        let go = AtomicBool::new(false);
        let restored = load_stored(&vault, 9, &go)
            .expect("readable")
            .expect("a stored color");
        assert_eq!(views_of(&restored.views), [0, 3]);
        assert_eq!(
            restored.revision.colour.as_ref().map(|row| row.created),
            Some(1)
        );

        let fit = FitWrite {
            plan_id: 9,
            colour: colour(2),
            photos: vec![(0, image())],
            keep_cached: false,
            loaded: Some(LoadedColour {
                revision: restored.revision,
                plan_saved: false,
            }),
        };
        let written = write_fit(&vault, fit, &go, |_| Ok(())).expect("stored");
        assert_eq!(written.colour.map(|row| row.created), Some(2));
    }
}

/// The restore reads over a connection of its own: a held library does not stop it.
#[test]
fn a_restore_does_not_wait_for_a_held_library() {
    let library = LibraryFile::new();
    seed(&library.open());
    let db = Arc::new(library.window());
    let path = library.path.to_str().expect("a UTF-8 path").to_owned();
    let vault = Vault::for_test(Arc::clone(&db), Some(path));
    let go = AtomicBool::new(false);
    let restored = answer_while_locked(&db, || load_stored(&vault, 9, &go))
        .expect("the restore waited for the library")
        .expect("readable")
        .expect("a stored color");
    assert_eq!(views_of(&restored.views), [0, 3]);
}

/// What was read together is decoded together: a color stored after the read is not mixed in.
#[test]
fn a_restore_never_mixes_two_stored_colors() {
    let db = vault();
    let stored = db
        .lock()
        .expect("vault")
        .colour_with_photos(9)
        .expect("readable");
    save_colour(&db.lock().expect("vault"), 9, &colour(2), &[(5, &image())]);
    let restored = decode_stored(stored, 9, &AtomicBool::new(false))
        .unwrap()
        .expect("a stored color");
    assert_eq!(restored.revision.colour.map(|row| row.created), Some(1));
    assert_eq!(views_of(&restored.views), [0, 3]);
}
