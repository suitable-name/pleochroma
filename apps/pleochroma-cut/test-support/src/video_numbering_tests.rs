//! Tests of the upload order and the playlist.

use crate::{
    test_root::TestRoot,
    video_numbering::{playlist_text, relative_stem, upload_order, write_playlist},
};
use std::fs;

#[test]
fn the_playlist_says_what_is_recorded() {
    let order = upload_order();
    let first = relative_stem(&order[0].id).with_extension("mp4");

    let text = playlist_text(|file| file == first);
    assert!(
        text.contains("| # | Section | Title | File | Recorded |\n"),
        "{text}"
    );
    let rows: Vec<&str> = text.lines().skip(4).collect();
    assert_eq!(rows.len(), order.len());
    for (at, (row, entry)) in rows.iter().zip(&order).enumerate() {
        let ending = if at == 0 { "| yes |" } else { "| no |" };
        assert!(row.ends_with(ending), "{row}");
        let file = relative_stem(&entry.id)
            .with_extension("mp4")
            .to_string_lossy()
            .replace('\\', "/");
        assert!(row.contains(&format!("| {file} |")), "{row}");
    }

    let root = TestRoot::new();
    let video = root.path().join(&first);
    fs::create_dir_all(video.parent().unwrap()).unwrap();
    fs::write(&video, "").unwrap();
    let written = || fs::read_to_string(root.path().join("playlist.md")).unwrap();
    for _ in 0..2 {
        write_playlist(root.path()).unwrap();
        assert_eq!(written(), text);
    }
    fs::remove_file(&video).unwrap();
    write_playlist(root.path()).unwrap();
    assert!(!written().contains("| yes |"));
}
