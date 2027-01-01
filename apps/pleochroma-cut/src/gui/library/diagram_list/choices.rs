//! What the filter controls of the library offer: read from the library in one value, shown in one
//! function.

use crate::{
    LibraryModel, MainWindow,
    gui::{library::status::show_range_notice, messages::MessageKind, model_sync::set_options},
};
use pleochroma_vault::{db::sqlite::Database, model::filter::AttributeRanges};
use slint::{ComponentHandle, Model, ModelRc, SharedString};
use tracing::warn;

/// What the filter controls can offer for the library as it stands. `None`: that read failed, and
/// what is shown stays.
#[derive(Debug, Default)]
pub(in crate::gui::library) struct FilterChoices {
    /// The shapes of the library, without "All Shapes".
    pub shapes: Option<Vec<String>>,
    /// The gears of the library, without "All Gears".
    pub gears: Option<Vec<String>>,
    /// The tag names.
    pub tags: Option<Vec<String>>,
    /// The bounds of the range filters.
    pub ranges: Option<AttributeRanges>,
    /// How many designs the library holds.
    pub designs: Option<usize>,
}

impl FilterChoices {
    /// Reads the five parts from `db`. A part that cannot be read is logged and is `None`.
    pub fn read(db: &Database) -> Self {
        Self {
            shapes: part("shape", db.get_unique_shapes()),
            gears: part("gear", db.get_unique_gears()),
            tags: part(
                "tag",
                db.tags_in_use()
                    .map(|tags| tags.into_iter().map(|tag| tag.name).collect()),
            ),
            ranges: part("range", db.get_attribute_ranges()),
            designs: part("design count", db.get_total_count()),
        }
    }
}

/// The value of one read, or `None` and a line in the log.
fn part<T>(what: &str, read: anyhow::Result<T>) -> Option<T> {
    read.map_err(|error| warn!("the {what} choices could not be read: {error:#}"))
        .ok()
}

/// The entries of a drop-down: `all`, then `entries`.
pub(in crate::gui::library) fn with_all(all: &str, entries: &[String]) -> Vec<SharedString> {
    std::iter::once(all)
        .chain(entries.iter().map(String::as_str))
        .map(SharedString::from)
        .collect()
}

/// What happens to the range filters: a new library starts unfiltered, a refresh keeps them.
#[derive(Clone, Copy)]
pub(in crate::gui::library) enum Filters {
    Reset,
    Kept,
}

/// Where `chosen` stands in `options`.
fn position_of(chosen: &str, options: &[SharedString]) -> Option<i32> {
    options
        .iter()
        .position(|option| option.as_str() == chosen)
        .and_then(|index| i32::try_from(index).ok())
}

/// Brings the entries of one drop-down up to date. Returns the index to select now, and the
/// chosen entry when it is not offered any more. The first entry means nothing is chosen.
fn offer(
    shown: &ModelRc<SharedString>,
    selected: i32,
    options: &[SharedString],
    set: impl FnOnce(ModelRc<SharedString>),
) -> (i32, Option<SharedString>) {
    let chosen = usize::try_from(selected)
        .ok()
        .filter(|&index| index > 0)
        .and_then(|index| shown.row_data(index));
    set_options(shown, options, set);
    let Some(chosen) = chosen else {
        return (0, None);
    };
    position_of(&chosen, options).map_or((0, Some(chosen)), |index| (index, None))
}

/// Shows `choices`. Returns one sentence per chosen shape, gear or tag that is gone and was taken
/// back.
#[must_use]
pub(in crate::gui::library) fn apply(
    ui: &MainWindow,
    choices: &FilterChoices,
    filters: Filters,
) -> Vec<String> {
    let library = ui.global::<LibraryModel>();
    let mut gone = Vec::new();
    if let Some(shapes) = &choices.shapes {
        let (index, lost) = offer(
            &library.get_shape_options(),
            library.get_selected_shape_index(),
            &with_all("All Shapes", shapes),
            |model| library.set_shape_options(model),
        );
        if library.get_selected_shape_index() != index {
            library.set_selected_shape_index(index);
        }
        if let Some(shape) = lost {
            gone.push(format!(
                "No design has the shape {shape} any more. The Shape filter is off again."
            ));
        }
    }
    if let Some(gears) = &choices.gears {
        let (index, lost) = offer(
            &library.get_gear_options(),
            library.get_selected_gear_index(),
            &with_all("All Gears", gears),
            |model| library.set_gear_options(model),
        );
        if library.get_selected_gear_index() != index {
            library.set_selected_gear_index(index);
        }
        if let Some(gear) = lost {
            gone.push(format!(
                "No design has the gear {gear} any more. The Gear filter is off again."
            ));
        }
    }
    if let Some(tags) = &choices.tags {
        let names: Vec<SharedString> = tags
            .iter()
            .map(|name| SharedString::from(name.as_str()))
            .collect();
        set_options(&library.get_all_tags(), &names, |model| {
            library.set_all_tags(model);
        });
        let active = library.get_active_tag_filter_name();
        if !active.is_empty() && !names.contains(&active) {
            library.set_active_tag_filter_name(SharedString::new());
            gone.push(format!(
                "No design has the tag \"{active}\" any more. The tag filter is off again."
            ));
        }
    }
    if let Some(ranges) = &choices.ranges {
        let unusable = super::ranges::apply(ui, ranges, filters);
        show_range_notice(ui, &ranges.left_out, &unusable);
    }
    if let Some(designs) = choices.designs {
        super::show_library_size(ui, &Ok(designs));
    }
    gone
}

/// [`apply`], and each sentence shown as a message. `true` when a filter was taken back: a list
/// that was searched before no longer fits the panel.
pub(in crate::gui::library) fn show(
    ui: &MainWindow,
    choices: &FilterChoices,
    filters: Filters,
) -> bool {
    let gone = apply(ui, choices, filters);
    for sentence in &gone {
        crate::gui::show_toast(ui, sentence, MessageKind::Info);
    }
    !gone.is_empty()
}

#[cfg(test)]
mod tests {
    use super::{FilterChoices, Filters, apply, position_of, show};
    use crate::{LibraryModel, MainWindow, MessageModel, gui::messages};
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_vault::{
        db::sqlite::Database,
        local::LOCAL_SOURCE_ID,
        model::{
            detail::FacetingDiagramDetail, entry::FacetingDiagramEntry, filter::AttributeRanges,
        },
    };
    use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

    /// A library at `path` with a "Lozenge" on gear 96 (tagged "keep") and an "Oval" on gear 80.
    fn two_designs(path: &str) -> Database {
        let db = Database::new(Some(path)).expect("a library");
        for (title, url, shape, gear) in [
            ("First", "local://a.asc", "Lozenge", "96"),
            ("Second", "local://b.asc", "Oval", "80"),
        ] {
            let entry = FacetingDiagramEntry {
                title: title.to_owned(),
                url: url.to_owned(),
                design_id: String::new(),
            };
            let id = db
                .save_diagram_entry(&entry, LOCAL_SOURCE_ID)
                .expect("an entry");
            let detail = FacetingDiagramDetail {
                shape: Some(shape.to_owned()),
                index_gear: Some(gear.to_owned()),
                refractive_index: Some("1.54".into()),
                ..FacetingDiagramDetail::default()
            };
            db.save_diagram_detail(&detail, id).expect("a detail");
            if title == "First" {
                db.add_tag_to_entry(id, "keep").expect("a tag");
            }
        }
        db
    }

    fn strings(names: &[&str]) -> Vec<String> {
        names.iter().map(|&name| name.to_owned()).collect()
    }

    #[test]
    fn the_choices_of_a_library_are_read_together() {
        let dir = tempfile::tempdir().expect("a folder");
        let path = dir.path().join("library.sqlite");
        let db = two_designs(path.to_str().expect("a text path"));

        let read = FilterChoices::read(&db);
        let shapes = read.shapes.clone().expect("shapes");
        assert!(shapes.iter().any(|shape| shape == "Lozenge"), "{shapes:?}");
        assert!(shapes.iter().any(|shape| shape == "Oval"), "{shapes:?}");
        assert_eq!(read.gears, Some(strings(&["80", "96"])));
        assert_eq!(read.tags, Some(strings(&["keep"])));
        assert_eq!(read.ranges, db.get_attribute_ranges().ok());
        assert_eq!(read.ranges.expect("ranges").ri, (1.54, 1.54));

        rusqlite::Connection::open(&path)
            .expect("a second connection")
            .execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE tags;")
            .expect("the table goes");
        let without = FilterChoices::read(&db);
        assert_eq!(without.tags, None);
        assert_eq!(without.shapes, Some(shapes));
        assert_eq!(without.gears, Some(strings(&["80", "96"])));
        assert!(without.ranges.is_some());

        let empty = dir.path().join("empty.sqlite");
        let empty = Database::new(empty.to_str()).expect("an empty library");
        let none = FilterChoices::read(&empty);
        assert_eq!(none.gears, Some(strings(&[])));
        assert_eq!(none.tags, Some(strings(&[])));
        let built_in = none.shapes.expect("shapes");
        assert!(built_in.iter().any(|shape| shape == "Oval"), "{built_in:?}");
    }

    #[test]
    fn the_size_of_a_library_is_read_with_its_choices() {
        let dir = tempfile::tempdir().expect("a folder");
        let path = dir.path().join("library.sqlite");
        let db = two_designs(path.to_str().expect("a text path"));

        assert_eq!(FilterChoices::read(&db).designs, Some(2));

        rusqlite::Connection::open(&path)
            .expect("a second connection")
            .execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE diagram_entries;")
            .expect("the table goes");
        assert_eq!(FilterChoices::read(&db).designs, None);
    }

    #[test]
    fn a_choice_is_found_by_its_text() {
        let options: Vec<SharedString> = ["All Gears", "80", "96"]
            .into_iter()
            .map(SharedString::from)
            .collect();
        for (chosen, expected) in [
            ("80", Some(1)),
            ("96", Some(2)),
            ("All Gears", Some(0)),
            ("72", None),
            ("", None),
        ] {
            assert_eq!(position_of(chosen, &options), expected, "{chosen:?}");
        }
        assert_eq!(position_of("80", &[]), None);
    }

    fn choices(shapes: &[&str], gears: &[&str], tags: &[&str]) -> FilterChoices {
        FilterChoices {
            shapes: Some(strings(shapes)),
            gears: Some(strings(gears)),
            tags: Some(strings(tags)),
            ranges: None,
            designs: None,
        }
    }

    fn listed(model: &ModelRc<SharedString>) -> Vec<String> {
        model.iter().map(|text| text.to_string()).collect()
    }

    /// The indices of shape and gear and the active tag.
    fn chosen(library: &LibraryModel<'_>) -> (i32, i32, String) {
        (
            library.get_selected_shape_index(),
            library.get_selected_gear_index(),
            library.get_active_tag_filter_name().to_string(),
        )
    }

    #[test]
    fn a_refresh_keeps_what_is_chosen_and_takes_back_what_is_gone() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            let library = ui.global::<LibraryModel>();
            let start = choices(&["Kite"], &["96"], &["keep"]);
            assert_eq!(apply(&ui, &start, Filters::Reset), [] as [String; 0]);
            library.set_selected_shape_index(1);
            library.set_selected_gear_index(1);
            library.set_active_tag_filter_name("keep".into());

            let grown = choices(&["Kite", "Oval"], &["80", "96"], &["keep", "new"]);
            assert_eq!(apply(&ui, &grown, Filters::Kept), [] as [String; 0]);
            assert_eq!(chosen(&library), (1, 2, "keep".to_owned()));
            assert_eq!(listed(&library.get_gear_options()), ["All Gears", "80", "96"]);
            assert_eq!(
                listed(&library.get_shape_options()),
                ["All Shapes", "Kite", "Oval"]
            );

            let shapes = library.get_shape_options();
            let gears = library.get_gear_options();
            let tags = library.get_all_tags();
            assert_eq!(apply(&ui, &grown, Filters::Kept), [] as [String; 0]);
            assert_eq!(library.get_shape_options(), shapes);
            assert_eq!(library.get_gear_options(), gears);
            assert_eq!(library.get_all_tags(), tags);
            assert_eq!(chosen(&library), (1, 2, "keep".to_owned()));

            let shrunk = choices(&["Oval"], &["80"], &["new"]);
            assert_eq!(
                apply(&ui, &shrunk, Filters::Kept),
                [
                    "No design has the shape Kite any more. The Shape filter is off again.",
                    "No design has the gear 96 any more. The Gear filter is off again.",
                    "No design has the tag \"keep\" any more. The tag filter is off again.",
                ]
            );
            assert_eq!(chosen(&library), (0, 0, String::new()));

            assert_eq!(
                apply(&ui, &FilterChoices::default(), Filters::Kept),
                [] as [String; 0]
            );
            assert_eq!(listed(&library.get_shape_options()), ["All Shapes", "Oval"]);
            assert_eq!(listed(&library.get_gear_options()), ["All Gears", "80"]);
            assert_eq!(listed(&library.get_all_tags()), ["new"]);
            assert_eq!(chosen(&library), (0, 0, String::new()));

            let other = choices(&["Round"], &["72"], &["other"]);
            assert_eq!(apply(&ui, &other, Filters::Kept), [] as [String; 0]);
            assert_eq!(listed(&library.get_gear_options()), ["All Gears", "72"]);
            assert_eq!(chosen(&library), (0, 0, String::new()));

            library.set_selected_gear_index(7);
            library.set_selected_shape_index(-1);
            let more = choices(&["Round"], &["72", "80"], &["other"]);
            assert_eq!(apply(&ui, &more, Filters::Kept), [] as [String; 0]);
            assert_eq!(chosen(&library), (0, 0, String::new()));
        });
    }

    fn with_volume(max: f64) -> FilterChoices {
        FilterChoices {
            ranges: Some(AttributeRanges {
                ri: (1.5, 1.8),
                lw_ratio: (1.0, 2.0),
                volume: (1.0, max),
                facets: (10, 90),
                left_out: Vec::new(),
            }),
            ..FilterChoices::default()
        }
    }

    #[test]
    fn a_new_library_opens_its_ranges_and_a_refresh_keeps_them() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            let library = ui.global::<LibraryModel>();
            let shown = || {
                (
                    library.get_volume_filter_min(),
                    library.get_volume_filter_max(),
                    library.get_volume_bounds_max(),
                )
            };

            assert_eq!(
                apply(&ui, &with_volume(5.0), Filters::Reset),
                [] as [String; 0]
            );
            library.set_volume_filter_max(3.0);
            assert_eq!(shown(), (1.0, 3.0, 5.0));
            assert_eq!(
                apply(&ui, &with_volume(9.0), Filters::Kept),
                [] as [String; 0]
            );
            assert_eq!(shown(), (1.0, 3.0, 9.0));
            assert_eq!(
                apply(&ui, &with_volume(9.0), Filters::Reset),
                [] as [String; 0]
            );
            assert_eq!(shown(), (1.0, 9.0, 9.0));
            library.set_volume_filter_max(3.0);
            assert_eq!(
                apply(&ui, &FilterChoices::default(), Filters::Reset),
                [] as [String; 0]
            );
            assert_eq!(shown(), (1.0, 3.0, 9.0));
        });
    }

    /// The tags read, then what is shown: the list, the active tag, the number of sentences.
    type TagRefresh<'a> = (Option<&'a [&'a str]>, &'a [&'a str], &'a str, usize);

    /// A read that failed never empties the tag row.
    #[test]
    fn a_failed_tag_read_keeps_the_tags() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            let library = ui.global::<LibraryModel>();
            let start = vec![SharedString::from("keep")];
            library.set_all_tags(ModelRc::new(VecModel::from(start)));
            library.set_active_tag_filter_name("keep".into());
            let failed = FilterChoices {
                tags: None,
                ..FilterChoices::default()
            };

            assert_eq!(apply(&ui, &failed, Filters::Kept), [] as [String; 0]);

            assert_eq!(listed(&library.get_all_tags()), ["keep"]);
            assert_eq!(library.get_active_tag_filter_name(), "keep");
        });
    }

    #[test]
    fn only_tags_that_a_design_carries_are_offered() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            messages::install(&ui);
            let library = ui.global::<LibraryModel>();
            let db = two_designs(":memory:");
            let id = |file| db.local_entry_id_for_file_name(file).unwrap().unwrap();
            let first = id("a.asc");
            let second = id("b.asc");
            let tag = db.add_tag_to_entry(second, "keep").unwrap();
            let refresh = || show(&ui, &FilterChoices::read(&db), Filters::Kept);
            let shown = || listed(&library.get_all_tags());

            assert!(!refresh());
            assert_eq!(shown(), ["keep"]);
            library.set_active_tag_filter_name("keep".into());
            db.remove_tag_from_entry(first, tag.id).unwrap();
            db.set_diagram_ignored(second, true).unwrap();
            assert!(!refresh());
            assert_eq!(shown(), ["keep"]);
            assert_eq!(library.get_active_tag_filter_name(), "keep");

            db.remove_tag_from_entry(second, tag.id).unwrap();
            assert!(refresh());
            assert_eq!(shown(), [] as [String; 0]);
            assert!(library.get_active_tag_filter_name().is_empty());
            assert_eq!(
                ui.global::<MessageModel>().get_text(),
                "No design has the tag \"keep\" any more. The tag filter is off again."
            );
            assert_eq!(ui.global::<MessageModel>().get_kind(), "info");

            db.add_tag_to_entry(first, "KEEP").unwrap();
            assert!(!refresh());
            assert_eq!(shown(), ["keep"]);
            db.delete_diagram_entry(first).unwrap();
            assert!(!refresh());
            assert_eq!(shown(), [] as [String; 0]);
        });
    }

    #[test]
    fn an_active_tag_always_has_its_chip() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            let library = ui.global::<LibraryModel>();
            let rows: [TagRefresh<'_>; 4] = [
                (Some(&["b", "c"]), &["b", "c"], "b", 0),
                (Some(&["a"]), &["a"], "", 1),
                (Some(&[]), &[], "", 1),
                (None, &["a", "b"], "b", 0),
            ];
            for (read, listed, active, sentences) in rows {
                let start = vec![SharedString::from("a"), SharedString::from("b")];
                library.set_all_tags(ModelRc::new(VecModel::from(start)));
                library.set_active_tag_filter_name("b".into());
                let choices = FilterChoices {
                    tags: read.map(|names| names.iter().map(|&name| name.to_owned()).collect()),
                    ..FilterChoices::default()
                };

                let said = apply(&ui, &choices, Filters::Kept);

                let shown: Vec<SharedString> = library.get_all_tags().iter().collect();
                let chosen = library.get_active_tag_filter_name();
                assert_eq!(shown, listed, "{read:?}");
                assert_eq!(chosen, active, "{read:?}");
                assert_eq!(said.len(), sentences, "{read:?}");
                assert!(chosen.is_empty() || shown.contains(&chosen), "{read:?}");
            }
        });
    }
}
