//! Rules for the filmed routes of the lessons: no silent hold, only the clicks a lesson names,
//! and waits that end on the answer of the app.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::flat;

use super::{film, film_body};
use crate::{
    hits,
    settle::{body, spoken_body},
};

/// The file of the video of the optical lesson.
const OPTICAL: &str = "scripts/optical_routes.rs";

/// The code and strings of the function `item` of the video harness file `file`, white space
/// folded.
fn spoken(file: &str, item: &str) -> String {
    let body = spoken_body(&film(file), item).unwrap_or_else(|| panic!("{file} has no {item}"));
    flat(&body)
}

/// Where `form` first stands in `body`.
fn place(body: &str, form: &str) -> usize {
    body.find(form)
        .unwrap_or_else(|| panic!("there is no {form} in {body}"))
}

#[test]
fn the_reading_steps_leave_the_modules() {
    for (file, item) in [
        ("scripts/render_effect_routes.rs", "fn drive("),
        ("scripts/crystal_axis_routes.rs", "fn drive("),
        ("scripts/planner_routes.rs", "fn drive("),
        ("scripts/paths_routes.rs", "fn drive("),
        (
            "event_extras/color_variant_routes.rs",
            "fn film_color_variants(",
        ),
    ] {
        let drive = flat(&film_body(file, item));
        for hold in ["=> film.hold(", "=> self.hold(", "return film.hold("] {
            assert!(!drive.contains(hold), "{file}: {hold}");
        }
    }

    let views = "scripts/manual_view_routes.rs";
    let traced = spoken(views, "fn film_traced_mouse_controls(");
    let card = place(&traced, "film_gestures_card(");
    assert!(card < place(&traced, "film_camera_poses("), "{traced}");
    let gestures = spoken(views, "fn film_gestures_card(");
    for form in ["\"Gestures\"", "Some(true)", "Some(false)"] {
        assert!(gestures.contains(form), "{form}: {gestures}");
    }
    let poses = spoken(views, "fn film_camera_poses(");
    assert!(poses.contains("NAMED_POSES"), "{poses}");
}

#[test]
fn a_video_calls_no_model_callback() {
    let mut routes = sources("tests/tutorial_videos/scripts", "rs");
    routes.push(source("tests/tutorial_videos/scripts.rs"));
    for file in &routes {
        let found = hits("video_callbacks", file, &[".invoke_"]);
        assert!(found.is_empty(), "{found:?}");
    }

    let jobs = "scripts/render_jobs_routes.rs";
    for item in [
        "fn film_render_export_open(",
        "fn film_render_job_queue_picture(",
    ] {
        let step = flat(&film_body(jobs, item));
        let checked = place(&step, "queue_is_empty(");
        assert!(checked < place(&step, "film_render_route("), "{step}");
    }

    let library = source("src/harness_kit/library_source.rs");
    let copy = body(&library, "fn copy_database_observed(").expect("the copy of the library");
    let taken = place(
        &copy,
        "pleochroma_vault::test_designs::snapshot_library_observed(original, target, observe)?",
    );
    assert!(taken < place(&copy, "clear_personal_rows(target)"), "{copy}");
}

#[test]
fn the_optical_export_waits_for_a_failure_too() {
    let export = spoken(OPTICAL, "fn film_diagnostic_export(");
    let before = place(&export, "get_has_error()");
    assert!(before < place(&export, "\"Start Export\""), "{export}");
    let wait = place(&export, "wait_real(");
    let verdict = place(&export, "export_wait(");
    assert!(wait < verdict, "{export}");
    assert!(
        verdict < place(&export, "pending_picker_answers()"),
        "{export}"
    );
    assert!(export.contains("safe_text("), "{export}");
    assert!(export.contains("\"the export status\""), "{export}");
    assert_eq!(export.matches("get_has_error()").count(), 2, "{export}");
}

#[test]
fn every_layer_has_its_own_wait() {
    let optical = film(OPTICAL);
    let gone = hits(
        "optical_layers",
        &optical,
        &["fn ensure_layer(", "fn wait_new_layer("],
    );
    assert!(gone.is_empty(), "{gone:?}");
    let drive = flat(&film_body(OPTICAL, "fn drive("));
    assert_eq!(drive.matches("switch_layer(").count(), 5, "{drive}");
    let finished = flat(&film_body(OPTICAL, "fn wait_until_final("));
    assert!(finished.contains("Status::Ready"), "{finished}");
}

#[test]
fn the_optical_video_presses_only_what_the_lesson_names() {
    let code = film(OPTICAL).code_and_strings();
    for extra in ["Refresh Diagnostic Map", "fn panel_button("] {
        assert!(!code.contains(extra), "{extra}");
    }
    let layers = source("src/harness_effects/video_rules/layers.rs").without_test_items(&[]);
    let literals = layers.literals();
    for label in [
        "Windowing (/)",
        "Extinction (X)",
        "Brilliance (Dots)",
        "Fire (Dispersion Potential)",
    ] {
        assert!(
            literals.iter().any(|literal| literal.text == label),
            "{label}"
        );
    }
}

#[test]
fn the_palette_route_compares_the_reason_with_the_step() {
    let route = spoken("scripts/palette.rs", "fn explain_disabled_palette_row(");
    let row = place(&route, ".find(|row| row.title == \"Toggle Slice Mode\")");
    let compared = place(&route, "quotes_reason(");
    assert!(row < compared, "{route}");
    assert!(compared < place(&route, "click_and_invoke("), "{route}");
    assert!(!route.contains("contains(\"Diagram view\")"), "{route}");
}
