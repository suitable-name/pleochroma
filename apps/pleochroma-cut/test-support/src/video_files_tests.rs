//! Tests of the renaming of the videos on disk.

use crate::{
    test_root::TestRoot,
    video_files::{is_section_folder, move_all, renumber, video_file},
    video_numbering::{Numbered, folder_of, stem_in},
};
use pleochroma_editor::guide::GuideCategory;
use std::{
    fs::{self, File},
    path::Path,
    time::{Duration, SystemTime},
};

const EXTENSIONS: [&str; 3] = ["mp4", "srt", "chapters.txt"];

fn order() -> Vec<Numbered> {
    [
        (1, "welcome-tour", GuideCategory::ALL[0]),
        (2, "solving-history", GuideCategory::ALL[4]),
    ]
    .map(|(number, id, section)| Numbered {
        number,
        id: id.to_owned(),
        title: id.to_owned(),
        section,
    })
    .to_vec()
}

/// The three files of `stem` in `folder`, each holding `tag` and its extension.
fn write_set(folder: &Path, stem: &str, tag: &str) {
    fs::create_dir_all(folder).unwrap();
    for extension in EXTENSIONS {
        fs::write(
            folder.join(format!("{stem}.{extension}")),
            format!("{tag} {extension}"),
        )
        .unwrap();
    }
}

fn assert_set(folder: &Path, stem: &str, tag: &str) {
    for extension in EXTENSIONS {
        let file = folder.join(format!("{stem}.{extension}"));
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            format!("{tag} {extension}"),
            "{}",
            file.display()
        );
    }
}

fn old_folder() -> String {
    folder_of(GuideCategory::ALL[2])
}

fn new_folder() -> String {
    folder_of(GuideCategory::ALL[4])
}

#[test]
fn a_shifted_lesson_takes_its_files_along() {
    let order = order();
    assert_eq!(
        stem_in(&order, "solving-history"),
        Some(Path::new(&new_folder()).join("02-solving-history"))
    );
    assert_eq!(stem_in(&order, "nobody"), None);
    let root = TestRoot::new();
    write_set(&root.path().join(old_folder()), "98-solving-history", "video");

    let sentences = renumber(root.path(), &order).unwrap();

    assert_eq!(
        sentences,
        [format!(
            "{}/98-solving-history is {}/02-solving-history now",
            old_folder(),
            new_folder()
        )]
    );
    assert_set(
        &root.path().join(new_folder()),
        "02-solving-history",
        "video",
    );
    assert!(!root.path().join(old_folder()).exists());
    assert_eq!(renumber(root.path(), &order).unwrap(), [] as [String; 0]);
    assert_set(
        &root.path().join(new_folder()),
        "02-solving-history",
        "video",
    );
}

#[test]
fn an_older_copy_is_set_aside_and_not_deleted() {
    let order = order();
    let root = TestRoot::new();
    let old = root.path().join(old_folder());
    let new = root.path().join(new_folder());
    let aside = root.path().join("superseded");
    write_set(&old, "98-solving-history", "first");
    write_set(&new, "02-solving-history", "today");

    let sentences = renumber(root.path(), &order).unwrap();

    assert_eq!(
        sentences,
        [format!(
            "{}/98-solving-history is an older copy; it lies in superseded/98-solving-history now",
            old_folder()
        )]
    );
    assert_set(&new, "02-solving-history", "today");
    assert_set(&aside, "98-solving-history", "first");

    write_set(&old, "98-solving-history", "second");
    renumber(root.path(), &order).unwrap();
    assert_set(&aside, "98-solving-history-2", "second");
    assert_set(&aside, "98-solving-history", "first");

    let root = TestRoot::new();
    let old = root.path().join(old_folder());
    write_set(&old, "97-solving-history", "newer");
    write_set(&old, "98-solving-history", "older");
    let later = SystemTime::now() + Duration::from_hours(1);
    for extension in EXTENSIONS {
        File::options()
            .write(true)
            .open(old.join(format!("97-solving-history.{extension}")))
            .unwrap()
            .set_modified(later)
            .unwrap();
    }
    renumber(root.path(), &order).unwrap();
    assert_set(
        &root.path().join(new_folder()),
        "02-solving-history",
        "newer",
    );
    assert_set(
        &root.path().join("superseded"),
        "98-solving-history",
        "older",
    );
}

#[test]
fn files_of_other_kinds_stay() {
    let order = order();
    let root = TestRoot::new();
    let section = root.path().join(old_folder());
    for folder in ["debug", "series"] {
        fs::create_dir(root.path().join(folder)).unwrap();
        fs::write(root.path().join(folder).join("98-solving-history.mp4"), "v").unwrap();
    }
    fs::write(root.path().join("playlist.md"), "list").unwrap();
    fs::create_dir(&section).unwrap();
    fs::create_dir(section.join("98-solving-history.srt")).unwrap();
    for name in ["notes.txt", "98-solving-history.new.mp4", "98-gone.mp4"] {
        fs::write(section.join(name), name).unwrap();
    }

    let sentences = renumber(root.path(), &order).unwrap();

    assert_eq!(
        sentences,
        [format!("{}/98-gone belongs to no tutorial", old_folder())]
    );
    for kept in [
        root.path().join("debug").join("98-solving-history.mp4"),
        root.path().join("series").join("98-solving-history.mp4"),
        root.path().join("playlist.md"),
        section.join("notes.txt"),
        section.join("98-solving-history.new.mp4"),
        section.join("98-gone.mp4"),
        section.join("98-solving-history.srt"),
    ] {
        assert!(kept.exists(), "{}", kept.display());
    }
    assert_eq!(
        renumber(&root.path().join("no-such-folder"), &order).unwrap(),
        [] as [String; 0]
    );
    assert!(renumber(&root.path().join("playlist.md"), &order).is_err());
}

#[test]
fn a_set_that_cannot_move_is_told_and_the_next_one_goes_on() {
    let order = order();
    let root = TestRoot::new();
    let old = root.path().join(old_folder());
    let new = root.path().join(new_folder());
    fs::write(root.path().join("superseded"), "a file").unwrap();
    write_set(&old, "98-solving-history", "old");
    write_set(&new, "02-solving-history", "today");
    write_set(&old, "97-welcome-tour", "tour");

    let sentences = renumber(root.path(), &order).unwrap();

    assert_eq!(sentences.len(), 2, "{sentences:?}");
    let kept = format!("{}/98-solving-history keeps its number: ", old_folder());
    assert!(
        sentences.iter().any(|sentence| sentence.starts_with(&kept)),
        "{sentences:?}"
    );
    let moved = format!(
        "{}/97-welcome-tour is {}/01-welcome-tour now",
        old_folder(),
        folder_of(GuideCategory::ALL[0])
    );
    assert!(sentences.contains(&moved), "{sentences:?}");
    assert_set(&old, "98-solving-history", "old");
    assert_set(&new, "02-solving-history", "today");
}

#[test]
fn a_failed_move_takes_the_moved_files_back() {
    let root = TestRoot::new();
    let [first, second] = ["a", "b"].map(|name| root.path().join(name));
    let moves = [
        (first.clone(), root.path().join("c")),
        (second, root.path().join("d")),
    ];
    fs::write(&first, "first").unwrap();

    assert!(move_all(&moves).is_err());

    assert_eq!(root.names(), ["a"]);
}

#[test]
fn a_file_name_gives_its_video() {
    assert_eq!(
        video_file("045-solving-history.mp4"),
        Some(("045-solving-history", "solving-history", "mp4"))
    );
    assert_eq!(video_file("1-a.srt"), Some(("1-a", "a", "srt")));
    assert_eq!(
        video_file("045-solving-history.chapters.txt").map(|(_, _, extension)| extension),
        Some("chapters.txt")
    );
    for name in [
        "045-x.new.mp4",
        "045-x.txt",
        "solving-history.mp4",
        "045.mp4",
        "045-.mp4",
        "045-x.mp4.part",
        ".pleochroma-stage-1-2-3.srt",
    ] {
        assert_eq!(video_file(name), None, "{name}");
    }
    assert!(is_section_folder("05-solving-and-checking"));
    for name in ["debug", "5-x", "005-x", "05-", "05"] {
        assert!(!is_section_folder(name), "{name}");
    }
}
