//! Behavior checks for the same verification module used by the screenshot runner.

use crate::ui_screens::verification as staging;
use std::path::Path;

#[test]
fn the_verification_registry_keeps_mixed_shots_and_one_copy_of_each_alias() {
    use staging::{RegisteredShot, canonical_registry};

    let published = [
        RegisteredShot::new("shared_a", "shots::a", 1),
        RegisteredShot::new("main", "shots::main", 2),
        RegisteredShot::new("shared_b", "shots::b", 3),
    ];
    let look = [
        RegisteredShot::new("shared_b", "shots::b", 3),
        RegisteredShot::new("look_detail", "look::detail", 4),
        RegisteredShot::new("shared_a", "shots::a", 1),
    ];
    let registry = canonical_registry(&published, &look).expect("two true aliases");
    let entries: Vec<_> = registry.iter().map(|shot| (shot.name, shot.run)).collect();
    assert_eq!(entries, [("shared_a", 1), ("main", 2), ("shared_b", 3), ("look_detail", 4)]);
    let mixed = ["shared_b", "look_detail", "main"];
    let selected: Vec<_> = registry.iter().filter(|shot| mixed.contains(&shot.name))
        .map(|shot| shot.run).collect();
    assert_eq!(selected, [2, 3, 4]);

    let twice = [published[0]; 2];
    let wrong = [RegisteredShot::new("shared_a", "shots::unrelated", 5)];
    for (first, second, exact) in [
        (&twice[..], &look[..], "duplicate screenshot \"shared_a\" in SHOTS"),
        (&published[..], &twice[..], "duplicate screenshot \"shared_a\" in LOOK_SHOTS"),
        (&published[..], &wrong[..], "screenshot \"shared_a\" names different callbacks in SHOTS and LOOK_SHOTS"),
    ] {
        assert_eq!(canonical_registry(first, second).expect_err("invalid registry"), exact);
    }
}

fn write_pixel(path: &Path) -> Result<(), String> {
    image::save_buffer_with_format(path, &[42, 64, 81, 255], 1, 1, image::ColorType::Rgba8, image::ImageFormat::Png)
        .map_err(|error| error.to_string())
}

#[test]
fn a_verification_png_never_overwrites_an_existing_picture() {
    let folder = tempfile::tempdir().expect("verification directory");
    let destination = folder.path().join("main.png");
    staging::publish_verification_png(folder.path(), "main", (1, 1), write_pixel).expect("a new shot");
    let published = std::fs::read(&destination).expect("published PNG");
    assert_eq!(image::open(&destination).expect("an actual PNG").to_rgba8().as_raw(), &[42, 64, 81, 255]);
    assert!(staging::publish_verification_png(folder.path(), "main", (1, 1), |stage| {
        image::save_buffer_with_format(stage, &[0, 0, 0, 255], 1, 1, image::ColorType::Rgba8, image::ImageFormat::Png)
            .map_err(|error| error.to_string())
    }).expect_err("the destination already exists").contains("publish"));
    assert_eq!(std::fs::read(&destination).expect("original PNG stays"), published);
}

#[test]
fn failed_invalid_and_wrong_sized_verification_shots_leave_no_output() {
    let folder = tempfile::tempdir().expect("verification directory");
    let mut temporary = None;
    let failed = staging::publish_verification_png(folder.path(), "failed", (1, 1), |stage| {
        temporary = Some(stage.to_path_buf());
        write_pixel(stage)?;
        Err("the encoder refused the capture".to_owned())
    });
    assert_eq!(failed.expect_err("the stage failed"), "the encoder refused the capture");
    assert!(!temporary.expect("private stage created").exists());
    let invalid = staging::publish_verification_png(folder.path(), "invalid", (1, 1), |stage| {
        std::fs::write(stage, b"not a PNG").map_err(|error| error.to_string())
    });
    assert!(invalid.expect_err("invalid picture refused").contains("decode"));
    let wrong = staging::publish_verification_png(folder.path(), "wrong", (2, 1), write_pixel);
    assert_eq!(
        wrong.expect_err("wrong size refused"),
        "the staged verification PNG has size 1 × 1, expected 2 × 1",
    );
    let escaped = staging::publish_verification_png(folder.path(), "../owner", (1, 1), |_| {
        panic!("no staging outside the verification directory")
    });
    assert!(escaped.expect_err("invalid ID refused").contains("invalid verification screenshot ID"));
    for name in ["failed.png", "invalid.png", "wrong.png"] {
        assert!(!folder.path().join(name).exists(), "{name} was published");
    }
}
