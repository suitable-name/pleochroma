//! The read of a plan's photos by view, and of its color with its photos.

use super::*;
use crate::model::zoning::StoredColour;

#[test]
fn a_stored_color_and_its_photos_come_from_one_read() {
    let db = in_memory_db();
    store_colour(
        &db,
        &colour(1, "one"),
        &[
            photo(1, 1, "variance", vec![2; 5]),
            photo(1, 0, "transmittance", vec![1; 4]),
            photo(1, 0, "mask", vec![3]),
        ],
    )
    .unwrap();
    store_colour(&db, &colour(2, "two"), &[]).unwrap();
    db.conn
        .execute(
            "INSERT INTO rough_colour_photo (plan_id, view, kind, width, height, encoding, data_blob)
             VALUES (1, 7, 'bad', -1, 3, 'f16le', x'01')",
            [],
        )
        .unwrap();

    let stored = db.colour_with_photos(1).unwrap();
    assert_eq!(stored.revision, db.colour_revision(1).unwrap());
    let single = |view, kind| {
        db.load_rough_colour_photo(1, view, kind)
            .unwrap()
            .expect("stored")
    };
    assert_eq!(
        stored.photos,
        [
            single(0, "mask"),
            single(0, "transmittance"),
            single(1, "variance"),
        ]
    );
    let lengths: Vec<u64> = stored
        .revision
        .photos
        .iter()
        .map(|stamp| stamp.byte_len)
        .collect();
    assert_eq!(lengths, [1, 4, 5]);

    let bare = db.colour_with_photos(2).unwrap();
    assert_eq!(bare.revision.colour, Some(colour(2, "two")));
    assert_eq!(bare.photos, [] as [RoughColourPhotoRow; 0]);
    assert_eq!(db.colour_with_photos(3).unwrap(), StoredColour::default());

    db.conn.execute_batch("BEGIN").unwrap();
    assert!(db.colour_with_photos(1).is_err());
    db.conn.execute_batch("ROLLBACK").unwrap();
}

#[test]
fn the_photos_of_the_wanted_views_come_in_one_ordered_read() {
    let db = in_memory_db();
    let mut photos = Vec::new();
    for view in [3, 2, 1, 0] {
        for kind in ["transmittance", "mask"] {
            photos.push(photo(3, view, kind, vec![1, 2, 3]));
        }
    }
    store_colour(&db, &colour(3, "views"), &photos).unwrap();
    store_colour(&db, &colour(4, "other"), &[photo(4, 1, "mask", vec![4])]).unwrap();
    let odd = |view: u32| view == 1 || view == 3;
    let single = |view, kind| {
        db.load_rough_colour_photo(3, view, kind)
            .unwrap()
            .expect("stored")
    };

    assert_eq!(
        db.rough_colour_photos_where(3, odd).unwrap(),
        [
            single(1, "mask"),
            single(1, "transmittance"),
            single(3, "mask"),
            single(3, "transmittance"),
        ]
    );
    assert_eq!(
        db.rough_colour_photos_where(3, |_| false).unwrap(),
        [] as [RoughColourPhotoRow; 0]
    );

    db.conn
        .execute(
            "UPDATE rough_colour_photo SET width = -1
             WHERE plan_id = 3 AND view IN (2, 3) AND kind = 'mask'",
            [],
        )
        .unwrap();
    assert_eq!(
        db.rough_colour_photos_where(3, odd).unwrap(),
        [
            single(1, "mask"),
            single(1, "transmittance"),
            single(3, "transmittance"),
        ]
    );

    let without = in_memory_db();
    without
        .conn
        .execute_batch("DROP TABLE rough_colour_photo")
        .unwrap();
    assert_eq!(
        without.rough_colour_photos_where(3, |_| true).unwrap(),
        [] as [RoughColourPhotoRow; 0]
    );
}
