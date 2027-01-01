//! Every name of every step is read on the running page, on a surface that draws the file
//! its place names.

use std::collections::BTreeSet;

use pleochroma_editor::guide::Guide;

use super::{menu, named, offered, offered_names, places, surfaces};

/// Names that are no control, each with what it is. A value of a list is not listed here: it is
/// read on the list that offers it (`surfaces/labels.rs`).
const NOT_CONTROLS: &[(&str, &str)] = &[
    ("ANGLE", "a column heading"),
    ("DELTA", "a column heading"),
    ("MAST", "a column heading"),
    ("SOLVE", "a column heading"),
    ("Before", "a column heading of a comparison"),
    ("After", "a column heading of a comparison"),
    ("COMPARE TWO DESIGNS", "a section title"),
    ("Direct Manipulation", "a section title"),
    (
        "Gem Material Editor",
        "the title of the window that New/Edit Material... opens",
    ),
    ("Indices", "the heading over the index chips"),
    (
        "Size (bounding box)",
        "the caption over the scan's measured size",
    ),
];

/// The names of the steps of `guides` that no surface drawing their place reads.
fn unread_names(guides: &[Guide], read: &BTreeSet<(&str, &str)>) -> Vec<String> {
    let menus: BTreeSet<&str> = menu::names().collect();
    let mut unread = Vec::new();
    for guide in guides {
        for step in &guide.steps {
            for name in named(step) {
                if NOT_CONTROLS.iter().any(|&(other, _)| other == name) {
                    continue;
                }
                let file = places::file_of(name, &guide.id, &step.title).unwrap_or("no place");
                // The guide panel is only there during a lesson: its own test reads it.
                let in_menu = file.ends_with("ui/app.slint") && menus.contains(name);
                let in_panel = file.ends_with("components/guide_panel.slint");
                if !in_menu && !in_panel && !read.contains(&(file, name)) {
                    unread.push(format!(
                        "{} / {:?}: [[{name}]] ({file})",
                        guide.id, step.title
                    ));
                }
            }
        }
    }
    unread
}

/// Fails when a name of an offered step is read on no surface that draws its place,
/// and when a name listed as no control is read after all or is marked no more.
#[test]
fn every_offered_name_is_read_on_the_running_page() {
    let guides = offered();
    let wanted: Vec<&str> = offered_names(&guides).into_keys().collect();
    let read = surfaces::read_anywhere(&wanted);

    let stale: Vec<&str> = NOT_CONTROLS
        .iter()
        .map(|&(name, _)| name)
        .filter(|name| !wanted.contains(name) || read.iter().any(|&(_, other)| other == *name))
        .collect();
    let unread = unread_names(&guides, &read);
    assert!(
        unread.is_empty() && stale.is_empty(),
        "{} names are read on no surface of their place:\n{}\n\
         listed as no control without need: {stale:?}",
        unread.len(),
        unread.join("\n")
    );
}
