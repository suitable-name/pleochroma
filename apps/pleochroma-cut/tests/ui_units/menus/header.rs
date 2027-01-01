//! The header: its Import and Filters buttons, and how its two clusters share one row or two.

use pleochroma_cut_ui_units::{
    AccessibleRole, ElementHandle, ExportModel, ExportRunModel, GuideModel, HeaderToolbarUnit,
    LibraryModel, RemoteWorkerModel, RenderJobsModel, click, exists, find, find_id, on_ui_thread,
    pump,
};
use slint::ComponentHandle as _;

const JOBS_TEXT: &str = "Rendering 2 of 5 \u{b7} 42%";
const LONG_NAME: &str = "Remote: a computer with a very long name in the workshop";
const LOCAL_NAME: &str = "Local library";

/// Builds the unit with a text for the export chip.
fn header() -> HeaderToolbarUnit {
    let ui = HeaderToolbarUnit::new().expect("the unit is built");
    ui.global::<ExportRunModel>().on_still_text(|_, _, _, _| {
        "Exporting image 1 of 3 \u{b7} about 2 min left".into()
    });
    ui
}

/// Shows or hides the two chips and names the library.
fn show(ui: &HeaderToolbarUnit, jobs: bool, export: bool, library: &str) {
    let queue = ui.global::<RenderJobsModel>();
    queue.set_chip_visible(jobs);
    queue.set_chip_text(JOBS_TEXT.into());
    queue.set_chip_progress(0.42);
    ui.global::<ExportModel>().set_is_exporting(export);
    ui.global::<RemoteWorkerModel>()
        .set_library_source_label(library.into());
    pump(0);
}

fn resize(ui: &HeaderToolbarUnit, width: f32) {
    pleochroma_cut_ui_units::resize!(ui, width, 100.0);
    pump(0);
}

fn near(left: f32, right: f32) -> bool {
    (left - right).abs() <= 0.5
}

fn right_end(element: &ElementHandle) -> f32 {
    element.absolute_position().x + element.size().width
}

fn jobs_chip(ui: &HeaderToolbarUnit) -> ElementHandle {
    find_id(ui, "HeaderToolbar::jobs-chip")
}

fn export_chip(ui: &HeaderToolbarUnit) -> ElementHandle {
    find_id(ui, "HeaderToolbar::export-chip")
}

#[test]
fn the_import_button_of_the_header_opens_the_dialog() {
    on_ui_thread(|| {
        let ui = HeaderToolbarUnit::new().expect("the unit is built");
        let library = ui.global::<LibraryModel>();
        click(&find(&ui, AccessibleRole::Button, "Import"));
        pump(600);
        assert!(library.get_import_open());

        library.set_import_open(false);
        // With no step, a guide allows no file action.
        ui.global::<GuideModel>().set_open(true);
        pump(0);
        let button = find(&ui, AccessibleRole::Button, "Import");
        assert_eq!(button.accessible_enabled(), Some(false));
        click(&button);
        pump(600);
        assert!(!library.get_import_open());
    });
}

#[test]
fn the_import_button_only_opens() {
    on_ui_thread(|| {
        let ui = header();
        let library = ui.global::<LibraryModel>();
        let button = find(&ui, AccessibleRole::Button, "Import");
        click(&button);
        assert!(library.get_import_open());
        pump(600);
        button.invoke_accessible_default_action();
        pump(0);
        assert!(library.get_import_open());
    });
}

#[test]
fn the_filters_button_still_opens_and_closes_its_panel() {
    on_ui_thread(|| {
        let ui = header();
        pleochroma_cut_ui_units::resize!(ui, 1300.0, 700.0);
        pump(0);
        let button = find(&ui, AccessibleRole::Button, "Filters");
        for expanded in [true, false] {
            button.invoke_accessible_default_action();
            pump(0);
            assert_eq!(button.accessible_expanded(), Some(expanded));
        }
    });
}

/// No control lies over another or leaves a header of `width`.
fn check_places(ui: &HeaderToolbarUnit, width: f32, jobs: bool, export: bool) {
    let switch = find(ui, AccessibleRole::RadioButton, "Advanced Interface");
    let cell = find_id(ui, "HeaderToolbar::search-cell");
    let import = find(ui, AccessibleRole::Button, "Import");
    let same_row = (switch.absolute_position().y - cell.absolute_position().y).abs() < 20.0;
    let limit = width - 10.0 + 0.5;
    let state = format!("width {width}, jobs {jobs}, export {export}");
    assert_eq!(same_row, !ui.get_two_rows(), "{state}");
    if same_row {
        assert!(
            right_end(&switch) <= cell.absolute_position().x + 0.5,
            "{state}"
        );
    }
    assert!(right_end(&import) <= limit, "{state}");
    if jobs {
        let chip = jobs_chip(ui);
        assert!(right_end(&chip) <= limit, "{state}");
        assert!(chip.size().width >= 63.5, "{state}");
    }
    if export {
        let chip = export_chip(ui);
        assert!(right_end(&chip) <= limit, "{state}");
        assert!(chip.size().width >= 71.5, "{state}");
    }
    if jobs && export {
        let least = near(jobs_chip(ui).size().width, 64.0);
        let full = near(export_chip(ui).size().width, 320.0);
        assert!(least || full, "{state}");
    }
}

#[test]
fn the_header_clusters_never_meet() {
    on_ui_thread(|| {
        let ui = header();
        for (jobs, export, library) in [
            (false, false, LOCAL_NAME),
            (true, false, LOCAL_NAME),
            (false, true, LOCAL_NAME),
            (true, true, LOCAL_NAME),
            (true, true, LONG_NAME),
        ] {
            show(&ui, jobs, export, library);
            for width in (856..=2296_u16).step_by(40) {
                resize(&ui, f32::from(width));
                check_places(&ui, f32::from(width), jobs, export);
            }
        }
    });
}

/// The header of the narrowest window (720 px less its padding) keeps both chips inside.
#[test]
fn both_chips_stay_inside_the_narrowest_header() {
    on_ui_thread(|| {
        let ui = header();
        show(&ui, true, true, LOCAL_NAME);
        resize(&ui, 696.0);
        for chip in [jobs_chip(&ui), export_chip(&ui)] {
            assert!(right_end(&chip) <= 686.5, "{}", right_end(&chip));
        }
    });
}

/// The limit of the state shown, after checking the layout around it.
fn checked_limit(ui: &HeaderToolbarUnit) -> f32 {
    pump(0);
    let limit = ui.get_fold_width();
    let rows_at = |width: f32| {
        resize(ui, width);
        let height = find_id(ui, "HeaderToolbarUnit::header").size().height;
        (ui.get_two_rows(), height)
    };
    assert_eq!(rows_at(limit.ceil() - 1.0), (true, 76.0), "{limit}");
    assert_eq!(rows_at(limit.ceil()), (false, 40.0), "{limit}");
    assert_eq!(rows_at(limit.ceil() + 1.0), (false, 40.0), "{limit}");
    limit
}

#[test]
fn the_header_folds_exactly_where_one_row_stops_fitting() {
    on_ui_thread(|| {
        let ui = header();
        let limits = [
            (false, false, LOCAL_NAME),
            (true, false, LOCAL_NAME),
            (false, true, LOCAL_NAME),
            (true, true, LOCAL_NAME),
            (true, true, LONG_NAME),
            (false, false, LOCAL_NAME),
        ]
        .map(|(jobs, export, library)| {
            show(&ui, jobs, export, library);
            checked_limit(&ui)
        });
        let [plain, jobs, export, both, long, again] = limits;
        assert!(plain > 1136.0, "{plain}");
        assert!(near(jobs - plain, 64.0), "{limits:?}");
        assert!(near(export - plain, 72.0), "{limits:?}");
        assert!(near(both - plain, 136.0), "{limits:?}");
        assert!(near(long, both), "{limits:?}");
        assert!(near(again, plain), "{limits:?}");
    });
}

#[test]
fn the_chips_share_what_is_left() {
    on_ui_thread(|| {
        let ui = header();
        let widths = |width: f32| {
            resize(&ui, width);
            (jobs_chip(&ui).size().width, export_chip(&ui).size().width)
        };

        show(&ui, true, true, LOCAL_NAME);
        let wide = widths(2600.0);
        let usual = widths(2296.0);
        assert!(near(wide.0, usual.0) && near(wide.1, usual.1));
        assert!(near(wide.1, 320.0), "{wide:?}");
        assert!(wide.0 > 176.0, "{wide:?}");

        let short = widths(856.0);
        assert!(near(short.0, 64.0), "{short:?}");
        assert!((71.5..320.0).contains(&short.1), "{short:?}");
        assert!(right_end(&jobs_chip(&ui)) <= 846.5);
        assert!(right_end(&export_chip(&ui)) <= 846.5);

        show(&ui, true, false, LOCAL_NAME);
        let jobs = jobs_chip(&ui).size().width;
        assert!(jobs > 64.5 && jobs < wide.0, "{jobs}");

        show(&ui, false, true, LOCAL_NAME);
        let export = export_chip(&ui).size().width;
        assert!(near(export - short.1, 64.0), "{export} {short:?}");
        assert!(near(export, jobs), "{export} {jobs}");

        show(&ui, false, false, LOCAL_NAME);
        resize(&ui, 2296.0);
        assert!(!exists(&ui, "Cancel the Export"));
        assert!(!exists(&ui, JOBS_TEXT));
    });
}

#[test]
fn a_long_library_name_is_shortened_and_still_spoken() {
    on_ui_thread(|| {
        let ui = header();
        let spoken = format!("Library Shown: {LONG_NAME}");
        show(&ui, false, false, LONG_NAME);
        for (width, expected) in [(2296.0, 204.0), (ui.get_fold_width().ceil(), 120.0)] {
            resize(&ui, width);
            let badge = find(&ui, AccessibleRole::Text, &spoken);
            let drawn = badge.size().width;
            assert!((drawn - expected).abs() <= 1.0, "{width}: {drawn}");
            assert_eq!(badge.accessible_label().as_deref(), Some(spoken.as_str()));
        }

        show(&ui, false, false, LOCAL_NAME);
        resize(&ui, 2296.0);
        let badge = find(
            &ui,
            AccessibleRole::Text,
            &format!("Library Shown: {LOCAL_NAME}"),
        );
        assert!(near(badge.size().width, 24.0 + 143.0));
    });
}
