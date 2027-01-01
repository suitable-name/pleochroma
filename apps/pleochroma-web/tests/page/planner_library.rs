//! What a plan reads from the library: its exclusions, its measurements, its files, and who
//! owns the plan while it reads them.
//!
//! By callback: only opening the planner and importing designs (see `planner_setup`).

use pleochroma_web::{
    LibraryModel,
    harness::{
        Browser, Page,
        database::{Fault, Hold, Key, Value, seed},
    },
};
use pleochroma_web_core::solve::rough::DesignSource;
use slint::{ComponentHandle, Model};

use crate::{
    planner_ledger::open_step,
    planner_setup::{
        block, design, entry, entry_record, finish, import, measure, open_planner, planner,
        posted_ids, posted_plans, press_control, press_plan,
    },
};

/// The link that unfolds the excluded designs.
const SHOW_EXCLUDED: &str = "Show the Excluded Designs";

/// Plans a 20 mm block and excludes the first design of the first layout through its menu;
/// returns the file excluded, the file kept and the excluded entry's record from before.
fn exclude_one(page: &Page) -> (&'static str, &'static str, (Key, Value)) {
    import(page, "a.psdd", &design(1, 41.0, false));
    import(page, "b.psdd", &design(2, 43.0, false));
    open_planner(page);
    block(page, "20");
    press_plan(page);
    finish(page);
    let name = planner(page)
        .get_results()
        .row_data(0)
        .and_then(|row| row.groups.row_data(0))
        .expect("a layout with a design")
        .name;
    let before_a = entry_record(page, "a.psdd");
    let before_b = entry_record(page, "b.psdd");
    press_control(page, &format!("Menu of {name}"));
    page.click(&format!("Exclude from Planner: {name}"));
    finish(page);
    assert_eq!(planner(page).get_excluded_count(), 1);
    if entry(page, "a.psdd").planner_excluded {
        ("a.psdd", "b.psdd", before_a)
    } else {
        ("b.psdd", "a.psdd", before_b)
    }
}

/// Opens the excluded list and clicks Restore.
fn restore(page: &Page, file: &str) {
    let title = entry(page, file).item.title;
    // The list is the last section of the Plan Settings step.
    if planner(page).get_open_step() != 3 {
        open_step(page, "Plan Settings");
    }
    press_control(page, SHOW_EXCLUDED);
    press_control(page, &format!("Restore {title} to Planning"));
}

/// An excluded design never reaches the Worker, also not while the
/// exclusions are still being read or after a read of them failed. A planner that plans from
/// the exclusions it last saw (none, on a new page) sends both designs and fails the ids.
#[test]
fn exclusions_hold_while_the_library_is_read_and_after_a_failed_read() {
    let mut browser = Browser::new();
    let kept = browser.page(|page| {
        let (_, kept, _) = exclude_one(page);
        entry(page, kept).item.id
    });

    // Plan is pressed while nothing of the library has been read on this page.
    browser.page(|page| {
        page.storage().hold(Hold::Everything);
        open_planner(page);
        block(page, "20");
        press_plan(page);
        assert_eq!(
            posted_plans(page).len(),
            0,
            "nothing is sent before the exclusions"
        );
        assert!(planner(page).get_running());
        page.storage().release_all();
        assert_eq!(posted_ids(page), [kept]);
        finish(page);
        assert_eq!(planner(page).get_excluded_count(), 1);
    });

    // A failed refresh and a failed plan read say so and send nothing.
    browser.page(|page| {
        page.storage()
            .fail_next(Fault::Read("entries".to_owned()), "UnknownError: the disk");
        open_planner(page);
        let shown = planner(page).get_error_text();
        assert!(shown.contains("exclusions could not be read"), "{shown}");
        block(page, "20");
        page.storage()
            .fail_next(Fault::Read("entries".to_owned()), "UnknownError: the disk");
        press_plan(page);
        page.settle();
        let shown = planner(page).get_error_text();
        assert!(shown.contains("nothing was planned"), "{shown}");
        assert_eq!(posted_plans(page).len(), 0);
        assert!(!planner(page).get_running());

        press_plan(page);
        assert_eq!(posted_ids(page), [kept]);
    });
}

/// Of two refreshes the older one lands last, with what the library
/// held before the exclusion or with a failure; it changes neither the excluded list, the
/// count nor the posted ids. A page that applies every answer shows no exclusion afterwards,
/// or an error for a read nobody waits for.
#[test]
fn an_older_refresh_that_lands_last_changes_nothing() {
    for older_fails in [false, true] {
        Browser::new().page(|page| {
            // `old` is what a read before the exclusion saw.
            let (excluded, kept, old) = exclude_one(page);
            let current = entry_record(page, excluded);
            let names = planner(page)
                .get_excluded_names()
                .iter()
                .collect::<Vec<_>>();

            page.storage().hold(Hold::Everything);
            open_planner(page);
            open_planner(page);
            assert!(
                page.storage().release_newest_of("entries"),
                "the newer read lands first"
            );
            if older_fails {
                page.storage()
                    .fail_next(Fault::Read("entries".to_owned()), "UnknownError: the disk");
            } else {
                seed("entries", &old.0, old.1.clone()).expect("seeded");
            }
            page.storage().release_all();
            seed("entries", &current.0, current.1.clone()).expect("seeded");
            page.settle();

            assert_eq!(planner(page).get_excluded_count(), 1, "{older_fails}");
            assert_eq!(
                planner(page)
                    .get_excluded_names()
                    .iter()
                    .collect::<Vec<_>>(),
                names
            );
            assert_eq!(planner(page).get_error_text(), "");
            // Opening the planner asked the Worker for the layouts' meshes, and the planner
            // sends one job at a time: that one is answered first.
            finish(page);
            press_plan(page);
            assert_eq!(posted_ids(page), [entry(page, kept).item.id]);
        });
    }
}

/// What the library screen and the planner show of the library.
#[derive(Debug, PartialEq, Eq)]
struct Shown {
    rows: Vec<String>,
    excluded: Vec<String>,
    /// Excluded, in the whole library and in the current filter.
    counts: [i32; 3],
    banner: String,
    busy: bool,
}

fn shown(page: &Page) -> Shown {
    let library = page.ui().global::<LibraryModel>();
    let planner = planner(page);
    Shown {
        rows: library
            .get_rows()
            .iter()
            .map(|row| row.title.to_string())
            .collect(),
        excluded: planner
            .get_excluded_names()
            .iter()
            .map(String::from)
            .collect(),
        counts: [
            planner.get_excluded_count(),
            planner.get_library_count(),
            planner.get_filter_count(),
        ],
        banner: library.get_unavailable_text().into(),
        busy: library.get_busy(),
    }
}

/// Two designs imported and the planner open on a block.
fn two_designs(page: &Page) {
    import(page, "a.psdd", &design(1, 41.0, false));
    import(page, "b.psdd", &design(2, 43.0, false));
    open_planner(page);
    block(page, "20");
}

/// Opens the library screen; its load stops after the list was read.
fn open_library_held(page: &Page) {
    page.storage().hold_next_estimate();
    page.ui().global::<LibraryModel>().invoke_open_library();
    page.settle();
}

/// Excludes `a.psdd` from the library screen, or takes it back.
fn toggle_excluded(page: &Page) {
    let library = page.ui().global::<LibraryModel>();
    library.invoke_select(entry(page, "a.psdd").design_id.into());
    library.invoke_toggle_planner_excluded();
    finish(page);
}

/// A load that began before the screen was closed and opened again lands after the newer
/// one and after an exclusion, with the older list or with a failure; it changes nothing.
/// A page that publishes every load shows no exclusion, or an error.
#[test]
fn a_library_load_that_lands_late_changes_nothing() {
    for older_fails in [false, true] {
        Browser::new().page(|page| {
            two_designs(page);
            if older_fails {
                page.storage()
                    .fail_next(Fault::Read("entries".to_owned()), "UnknownError: the disk");
            }
            open_library_held(page);
            let library = page.ui().global::<LibraryModel>();
            library.invoke_close();
            library.invoke_open_library();
            page.settle();
            toggle_excluded(page);
            let current = shown(page);
            assert_eq!(current.counts, [1, 1, 1], "{older_fails}");
            assert_eq!(current.excluded, [entry(page, "a.psdd").item.title]);
            assert_eq!(current.rows.len(), 2);
            assert_eq!((current.banner.as_str(), current.busy), ("", false));

            assert!(page.storage().release_estimate(), "the older load waited");
            assert_eq!(shown(page), current, "{older_fails}");
            library.invoke_close();
            press_plan(page);
            assert_eq!(posted_ids(page), [entry(page, "b.psdd").item.id]);
            finish(page);

            library.invoke_open_library();
            page.settle();
            toggle_excluded(page);
            assert_eq!(shown(page).counts, [0, 2, 2], "restored by a committed write");
        });
    }
}

/// An exclusion committed while the only load is under way survives it: the load reads
/// again. A page that publishes what it read first drops the exclusion.
#[test]
fn an_exclusion_committed_during_a_load_is_read_again() {
    Browser::new().page(|page| {
        two_designs(page);
        open_library_held(page);
        toggle_excluded(page);
        assert!(shown(page).busy, "the load still runs");

        assert!(page.storage().release_estimate());
        let current = shown(page);
        assert_eq!(current.counts, [1, 1, 1]);
        assert!(!current.busy);
    });
}

/// An older load that lands first leaves the busy line to the newer one. A page that clears
/// it with any load is idle while one still runs.
#[test]
fn the_newer_load_keeps_the_busy_line() {
    Browser::new().page(|page| {
        two_designs(page);
        open_library_held(page);
        page.ui().global::<LibraryModel>().invoke_close();
        open_library_held(page);

        assert!(page.storage().release_estimate());
        assert!(shown(page).busy, "the newer load is still under way");
        assert!(page.storage().release_estimate());
        assert!(!shown(page).busy);
    });
}

/// A load that failed leaves its answer to the newer read of a plan. When that read fails or
/// is cancelled, the library reads again. A page that does not stays on its loading line.
#[test]
fn a_dropped_plan_read_does_not_strand_the_load() {
    for cancelled in [false, true] {
        Browser::new().page(|page| {
            two_designs(page);
            page.storage()
                .fail_next(Fault::Read("entries".to_owned()), "UnknownError: the disk");
            open_library_held(page);
            page.ui().global::<LibraryModel>().invoke_close();
            page.settle();
            if cancelled {
                page.storage().hold(Hold::Everything);
                press_plan(page);
                page.click("Cancel the Plan");
                page.storage().release_all();
            } else {
                page.storage()
                    .fail_next(Fault::Read("entries".to_owned()), "UnknownError: the disk");
                press_plan(page);
                page.settle();
                let error = planner(page).get_error_text();
                assert!(error.contains("nothing was planned"), "{error}");
            }

            assert!(page.storage().release_estimate(), "the failed load waited");
            let current = shown(page);
            assert_eq!(
                (current.banner.as_str(), current.busy),
                ("", false),
                "{cancelled}"
            );
            assert_eq!(current.rows.len(), 2);
            assert_eq!(posted_plans(page).len(), 0);
        });
    }
}

/// An excluded design comes back only after an explicit Restore
/// whose write committed. A page that takes it back on the click, or on a failed write,
/// shows a count of zero and posts both designs.
#[test]
fn an_excluded_design_returns_only_with_a_committed_restore() {
    Browser::new().page(|page| {
        // Tall enough for the whole plan form: the excluded designs are its last section.
        page.resize(1600, 2400);
        let (excluded, kept, _) = exclude_one(page);
        let kept = entry(page, kept).item.id;
        press_plan(page);
        assert_eq!(posted_ids(page), [kept], "no restore, no return");
        finish(page);

        page.storage()
            .fail_next(Fault::Commit("entries".to_owned()), "QuotaExceededError");
        restore(page, excluded);
        finish(page);
        assert_eq!(planner(page).get_excluded_count(), 1);
        press_plan(page);
        assert_eq!(posted_ids(page), [kept], "a failed restore");
        finish(page);

        page.storage().hold(Hold::Commits("entries".to_owned()));
        let title = entry(page, excluded).item.title;
        press_control(page, &format!("Restore {title} to Planning"));
        assert_eq!(planner(page).get_excluded_count(), 1, "not committed yet");
        page.storage().release_all();
        finish(page);
        assert_eq!(planner(page).get_excluded_count(), 0);
        press_plan(page);
        assert_eq!(posted_ids(page).len(), 2);
    });
}

/// The plan owns the run from the click. While its first read is
/// held, New Rough is refused; after Cancel, a new rough and a new plan, the old read
/// finishes and sends nothing. A run that starts only when the job is sent lets New Rough
/// empty the rough and posts the old plan too.
#[test]
fn a_plan_owns_the_run_before_it_reads_the_library() {
    Browser::new().page(|page| {
        import(page, "a.psdd", &design(1, 41.0, false));
        open_planner(page);
        block(page, "20");
        page.storage().hold(Hold::Everything);
        press_plan(page);
        assert!(planner(page).get_running());
        page.click("New Rough");
        assert_eq!(planner(page).get_rough_x(), "20", "the planned rough stays");

        page.click("Cancel the Plan");
        assert!(!planner(page).get_running());
        assert_eq!(planner(page).get_status_text(), "Planning cancelled.");
        assert_eq!(planner(page).get_summary(), "", "nothing was shown before");
        page.click("New Rough");
        block(page, "30");
        press_plan(page);
        page.storage().release_all();

        let plans = posted_plans(page);
        assert_eq!(plans.len(), 1, "only the newer plan is sent");
        assert_eq!(plans[0].job.model.base.bounding_box_extents()[0], 30.0);
        finish(page);
        assert!(planner(page).get_results().row_count() > 0);
        assert!(!planner(page).get_running());
    });
}

/// What the window shows of the cutter's place in the list: the selected layout, its design
/// row, the open card and the view (0 the rough, 1 a layout).
fn place_of(page: &Page) -> [i32; 4] {
    let model = planner(page);
    [
        model.get_selected_result(),
        model.get_selected_group(),
        model.get_expanded_index(),
        model.get_view_mode(),
    ]
}

/// A cancelled and a failed run bring back the list with the cutter's place in it and keep the
/// summary; the cancel is told on the status line, which the next plan empties. A page that
/// writes the note over the summary, or selects nothing, fails.
#[test]
fn a_cancelled_plan_brings_back_the_list_as_it_was() {
    for with_row in [true, false] {
        Browser::new().page(|page| {
            import(page, "a.psdd", &design(1, 41.0, false));
            open_planner(page);
            block(page, "20");
            press_plan(page);
            finish(page);
            planner(page).invoke_select_result(0);
            if with_row {
                planner(page).invoke_select_group(0, 0);
            }
            planner(page).set_expanded_index(0);
            finish(page);
            let summary = planner(page).get_summary();
            let group = if with_row { 0 } else { -1 };
            let place = [0, group, 0, 1];
            assert_eq!(place_of(page), place);

            page.storage().hold(Hold::Everything);
            press_plan(page);
            page.click("Cancel the Plan");
            assert_eq!(planner(page).get_summary(), summary);
            assert_eq!(planner(page).get_status_text(), "Planning cancelled.");
            assert_eq!(place_of(page), place, "after Cancel");
            page.storage().release_all();
            finish(page);

            import(page, "b.psdd", &design(2, 43.0, false));
            page.storage()
                .fail_next(Fault::Read("files".to_owned()), "UnknownError: the disk");
            press_plan(page);
            page.settle();
            assert_ne!(planner(page).get_error_text(), "");
            assert_eq!(planner(page).get_summary(), summary);
            assert_eq!(place_of(page), place, "after a failed run");

            press_plan(page);
            assert_eq!(planner(page).get_status_text(), "");
            finish(page);
            assert_eq!(
                place_of(page)[..3],
                [0, -1, -1],
                "a new list starts at its first layout"
            );
        });
    }
}

/// A design replaced under its number is measured again, and so is
/// one whose stored record is of another measuring rule. A memory cache keyed by the number
/// alone sends the old measurement.
#[test]
fn a_replaced_design_and_an_old_rule_are_measured_again() {
    let mut browser = Browser::new();
    let design_id = browser.page(|page| {
        import(page, "a.psdd", &design(1, 41.0, false));
        open_planner(page);
        block(page, "20");
        press_plan(page);
        finish(page);
        let first = entry(page, "a.psdd");
        let shallow = measure(page, &first.design_id).expect("the plan stored a measurement");

        press_plan(page);
        let sources = posted_plans(page)[0].designs.clone();
        assert!(
            matches!(sources[0].1, DesignSource::Measured(_)),
            "an unchanged design is a cache hit"
        );
        finish(page);

        page.wait_ms(1_000);
        import(page, "a.psdd", &design(1, 44.0, false));
        let replaced = entry(page, "a.psdd");
        assert_eq!(replaced.item.id, first.item.id, "replaced under its number");
        assert!(replaced.updated_ms > first.updated_ms);
        press_plan(page);
        let sources = posted_plans(page)[0].designs.clone();
        assert!(
            matches!(sources[0].1, DesignSource::Files(_)),
            "the replaced design is measured again"
        );
        finish(page);
        let deep = measure(page, &first.design_id).expect("the new measurement is stored");
        assert_eq!(deep.entry_updated_ms, replaced.updated_ms);
        let height = |record: &pleochroma_web_core::library_record::PlannerMeasureRecord| {
            let extents = record.measure.stored.extents.expect("a closed design");
            extents.height / extents.width_caliper
        };
        assert!(
            height(&deep) > height(&shallow),
            "a steeper pavilion is deeper"
        );
        first.design_id
    });

    browser.page(|page| {
        let mut record = measure(page, &design_id).expect("a stored measurement");
        record.rule_version += 1;
        let json = serde_json::to_string(&record).expect("the record encodes");
        let value = Value::Record(vec![
            ("design_id".to_owned(), Value::Text(design_id.clone())),
            ("kind".to_owned(), Value::Text("planner".to_owned())),
            ("json".to_owned(), Value::Text(json)),
        ]);
        seed("side", &Key::Text(format!("{design_id}/planner")), value).expect("seeded");
        open_planner(page);
        block(page, "20");
        press_plan(page);
        let sources = posted_plans(page)[0].designs.clone();
        assert!(matches!(sources[0].1, DesignSource::Files(_)));
    });
}

/// A design whose files cannot be read ends the plan, names the
/// design, keeps the earlier results and caches nothing for it; a design that has no files is
/// a different case and plans as unusable. Treating the failed read as "no files" sends an
/// empty design and stores it as unmeasurable.
#[test]
fn a_failed_file_read_stops_the_plan_and_an_absent_file_does_not() {
    Browser::new().page(|page| {
        import(page, "a.psdd", &design(1, 41.0, false));
        open_planner(page);
        block(page, "20");
        press_plan(page);
        finish(page);
        let summary = planner(page).get_summary();
        let layouts = planner(page).get_results().row_count();
        assert!(layouts > 0);

        import(page, "b.psdd", &design(2, 43.0, false));
        let b = entry(page, "b.psdd");
        page.storage()
            .fail_next(Fault::Read("files".to_owned()), "UnknownError: the disk");
        press_plan(page);
        page.settle();
        let shown = planner(page).get_error_text();
        assert!(shown.contains(b.item.title.as_str()), "{shown}");
        assert!(shown.contains("nothing was planned"), "{shown}");
        assert_eq!(posted_plans(page).len(), 0);
        assert_eq!(planner(page).get_summary(), summary);
        assert_eq!(planner(page).get_results().row_count(), layouts);
        assert_eq!(measure(page, &b.design_id), None);

        press_plan(page);
        finish(page);
        let stored = measure(page, &b.design_id).expect("measured on the retry");
        assert!(stored.measure.stored.extents.is_some());

        import(page, "c.psdd", &design(3, 42.0, false));
        let c = entry(page, "c.psdd");
        let empty = Value::Record(vec![("attachments".to_owned(), Value::List(Vec::new()))]);
        seed("files", &Key::Text(c.design_id.clone()), empty).expect("seeded");
        press_plan(page);
        finish(page);
        assert_eq!(planner(page).get_error_text(), "");
        let stored = measure(page, &c.design_id).expect("measured as unusable");
        assert!(stored.measure.stored.extents.is_none());
    });
}
