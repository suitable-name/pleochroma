//! What the library holds after an adoption, and what the docs say about the flow.

use super::{choose_option, colour, db, layout, save_colour, view_image, watermelon};
use crate::gui::rough_colour::{
    preview::{PoseOption, read_plan_color},
    store::{
        blob_refs, kept_photo_rows, load_rough_colour, photos_of_rows, view_photo_rows,
    },
    test_store::{absorber, save_rows},
};
use pleochroma::optics::zoning::ZonedAbsorption;
use pleochroma_cut_core::rough_plan::zoned_plan::ZONING_FORMAT_VERSION;
use std::sync::Mutex;
use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{SourceText, flat};
use pleochroma_vault::{
    db::sqlite::Database,
    model::zoning::{RoughColourPhotoRow, RoughColourRow},
};

/// A library whose plan 3 has the photos of the views 2 and 5.
fn two_views() -> Database {
    let db = db();
    let image = view_image();
    save_colour(&db, 3, &colour(watermelon()), &[(2, &image), (5, &image)]);
    db
}

#[test]
fn a_cached_photo_is_decoded_from_the_stored_bytes() {
    let db = two_views();
    let mut rows = view_photo_rows(&db, 3, 2).unwrap();
    let blobs = blob_refs(2, &rows).unwrap();
    assert_eq!(blobs.len(), rows.len());
    for (blob, row) in blobs.iter().zip(&rows) {
        assert!(std::ptr::eq(blob.data, row.data.as_slice()), "{}", row.kind);
    }
    assert_eq!(photos_of_rows(2, &rows).unwrap(), Some(view_image()));

    rows[0].encoding = "f8".to_owned();
    assert_eq!(
        blob_refs(2, &rows).unwrap_err().to_string(),
        "The cached coverage image of view 2 has an unknown encoding 'f8'"
    );
    assert_eq!(photos_of_rows(2, &[]).unwrap(), None);
}

#[test]
fn best_color_is_remembered_when_no_stone_had_to_turn() {
    let db = Mutex::new(db());
    let paint = |zoned| save_colour(&db.lock().expect("vault"), 8, &colour(zoned), &[]);
    // The stored option, and whether no stone is turned.
    let stored = || {
        let read = read_plan_color(&db.lock().expect("vault"), 8).expect("read");
        (read.option, read.poses.is_empty())
    };
    let exact = [layout(1, true)];

    paint(watermelon());
    choose_option(&db, 8, &exact, PoseOption::BestColour);
    assert_eq!(stored(), (PoseOption::BestColour, true), "an exact fit");
    choose_option(&db, 8, &exact, PoseOption::Keep);
    assert_eq!(stored(), (PoseOption::Keep, true));

    paint(ZonedAbsorption::new(absorber(480.0, 0.1)));
    choose_option(&db, 8, &[layout(2, false)], PoseOption::BestColour);
    assert_eq!(stored(), (PoseOption::BestColour, true), "no shaped zones");

    paint(watermelon());
    choose_option(&db, 8, &[layout(2, false)], PoseOption::BestColour);
    assert_eq!(stored(), (PoseOption::BestColour, false), "turned stones");
    choose_option(&db, 8, &[layout(2, false)], PoseOption::Keep);
    assert_eq!(stored(), (PoseOption::Keep, true));
}

#[test]
fn the_kept_photos_are_the_views_that_were_not_fitted() {
    let db = two_views();
    let views = |rows: Vec<RoughColourPhotoRow>| -> Vec<u32> {
        rows.iter().map(|row| row.view).collect()
    };
    let kept = |fitted: &[u32]| views(kept_photo_rows(&db, 3, fitted).unwrap());
    assert_eq!(kept(&[2]), [5; 5]);
    assert_eq!(kept(&[]), [2, 2, 2, 2, 2, 5, 5, 5, 5, 5]);
    assert_eq!(kept(&[2, 5]), [] as [u32; 0]);
    assert_eq!(views(view_photo_rows(&db, 3, 5).unwrap()), [5; 5]);
    assert_eq!(views(view_photo_rows(&db, 3, 9).unwrap()), [] as [u32; 0]);
}

#[test]
fn a_plan_color_of_a_newer_program_names_the_plan() {
    for (version, rest) in [
        (
            ZONING_FORMAT_VERSION + 1,
            "the stored color was written by a newer version",
        ),
        (ZONING_FORMAT_VERSION, ""),
    ] {
        let db = db();
        save_rows(
            &db,
            &RoughColourRow {
                plan_id: 7,
                zoned_json: "x".to_owned(),
                fit_json: "{}".to_owned(),
                version,
                created: 1,
            },
            &[],
        );
        let message = format!("{:#}", load_rough_colour(&db, 7).unwrap_err());
        let expected = format!("The color of saved plan 7 cannot be used: {rest}");
        assert!(message.starts_with(&expected), "{message}");
    }
}

/// The comments of `file` as one line of text.
fn comment_text(file: &SourceText) -> String {
    let comments: Vec<String> = file
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    flat(&comments.join("\n"))
}

#[test]
fn the_docs_of_the_rough_color_name_the_flow_of_today() {
    for file in sources("src/gui/rough_colour", "rs") {
        let comments = comment_text(&file);
        for name in ["posed_stone_pose", "posed_layout", "AdoptOutcome"] {
            assert!(!comments.contains(name), "{}: {name}", file.path());
        }
    }
    let parent = comment_text(&source("src/gui/rough_colour/mod.rs"));
    for name in [
        "`store::load_pose_choices`",
        "`rough_planner::hand_off::effective_layout`",
    ] {
        assert!(parent.contains(name), "{name}: {parent}");
    }
    let link = comment_text(&source("src/gui/rough_colour/adopt_link.rs"));
    assert!(!link.contains("write the vault rows with"), "{link}");
}
