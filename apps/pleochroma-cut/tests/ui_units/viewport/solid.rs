//! What the picture of the design viewport shows: the traced notes, and nothing drawn over the
//! picture covering its neighbor.

mod gestures_fit;
mod pictures;
mod strip;
mod tools;

use super::{Pointer, picture};
use pleochroma_cut_ui_units::{
    AccessibleRole, BatchModel, Calls, CrystalAxisModel, EditorModel, ElementHandle, GuideModel,
    GuideStepData, OpticalModel, ProblemState, SettingsModel, ShowState, SolidPreviewModel,
    SolidViewportLayersUnit, SolidViewportUnit, SurfaceModel, ViewportModel, click,
    exists, exists_id, find, find_id, holds_focus, keys, on_ui_thread, pump, step_focus,
};
use slint::ComponentHandle as _;

const NOTE: &str = "Ray-Traced leaves out double refraction. Path-Traced shows it.";
const NOTE_LABEL: &str = "Note: Ray-Traced leaves out double refraction. Path-Traced shows it.";
const CAVEAT: &str = "Ray-Traced: approximate color and frost.";
const CAVEAT_IN_FULL: &str = "Ray-Traced is an approximation: one index per color chain, averaged \
                              color and approximate frost. It leaves out polarization, doubling, \
                              haze and edge rounding, and light past the bounce limit.";
const HOLD: &str = "Paused while Deep Solve runs";
const BATCH: &str = "Live render paused -- a library batch is running in the background.";
const LOST: &str = "CPU fallback (GPU lost)";
const LOST_LABEL: &str = "Graphics Status: CPU fallback (GPU lost)";

/// Fails when a landed frame does not ask the present view's hover again while the picture
/// stays the same, or asks without the pointer or without a new frame.
#[test]
fn a_frame_that_lands_refreshes_the_readout_also_without_a_new_picture() {
    on_ui_thread(|| {
        let ui = picture(3);
        let pointer = Pointer { ui: &ui };
        pointer.to(200.0, 150.0);
        let model = ui.global::<SolidPreviewModel>();
        let diagram = Calls::<(f32, f32)>::default();
        let solid = Calls::<(f32, f32)>::default();
        let sink = diagram.sink();
        model.on_diagram_facet_hover(move |x, y| sink((x, y)));
        let sink = solid.sink();
        model.on_facet_hover(move |x, y| sink((x, y)));
        let land = |serial: i32| {
            model.set_frame_serial(serial);
            pump(0);
            (diagram.take(), solid.take())
        };
        let here = vec![(200.0_f32, 150.0_f32)];

        assert_eq!(land(1), (here.clone(), Vec::new()), "Diagram");
        model.set_view_mode(0);
        pump(0);
        drop((diagram.take(), solid.take()));
        assert_eq!(land(2), (Vec::new(), here), "Solid");

        pointer.leave();
        model.set_hover_text("x".into());
        model.set_diagram_hover_text("x".into());
        assert_eq!(land(3), (Vec::new(), Vec::new()), "pointer away");
        assert_eq!(model.get_hover_text(), "");
        assert_eq!(model.get_diagram_hover_text(), "");
        assert_eq!(land(3), (Vec::new(), Vec::new()), "the same serial");
    });
}

/// Fails when a provisional facet dims the render or takes the edges away, or when no line says
/// what the render lacks.
#[test]
fn a_provisional_facet_keeps_its_edges_and_says_what_the_render_lacks() {
    const LACKS: &str = "The render does not have the new facet yet. Keep it to render it.";
    const BEHIND: &str = "Render is behind the current edit -- edges hidden until it catches up";
    const FLAT: &str = "Showing the flat preview while the render catches up with the cut";
    const TRACED: &str = "SolidViewportLayers::traced-layer";
    const EDGES: &str = "SolidViewportLayers::edges-layer";
    on_ui_thread(|| {
        // (match, provisional, dragging, mode, cut back, traced opacity, edges, line)
        let rows = [
            (true, false, false, 2, false, Some(1.0), true, None),
            (false, true, false, 2, false, Some(1.0), true, Some(LACKS)),
            (false, false, false, 2, false, Some(0.5), false, Some(BEHIND)),
            (false, true, false, 1, false, None, false, None),
            (false, true, true, 2, false, Some(1.0), true, Some(LACKS)),
            (false, true, false, 2, true, None, true, Some(FLAT)),
        ];
        for (matches, provisional, dragging, mode, cut_back, traced, edges, line) in rows {
            let row = format!("{matches} {provisional} {dragging} {mode} {cut_back}");
            let ui = SolidViewportLayersUnit::new().expect("the unit is built");
            ui.global::<EditorModel>().set_has_design(true);
            ui.global::<ViewportModel>().set_has_render(true);
            let model = ui.global::<SolidPreviewModel>();
            model.set_has_solid_edges(true);
            model.set_view_mode(mode);
            model.set_trace_matches_solid(matches);
            model.set_shows_provisional(provisional);
            if cut_back {
                model.set_tier_cutoff(1);
                model.set_has_solid(true);
                model.set_image_current(true);
            }
            ui.set_is_dragging(dragging);
            pump(0);

            assert_eq!(exists_id(&ui, TRACED), traced.is_some(), "{row}");
            if let Some(opacity) = traced {
                let drawn: f32 = find_id(&ui, TRACED).computed_opacity();
                assert!((drawn - opacity).abs() < 0.01, "{row}: {drawn}");
            }
            assert_eq!(exists_id(&ui, EDGES), edges, "{row}");
            for text in [LACKS, BEHIND, FLAT] {
                assert_eq!(exists(&ui, text), line == Some(text), "{row}: {text}");
            }
        }
    });
}

#[test]
fn the_render_note_shows_in_every_traced_view() {
    on_ui_thread(|| {
        let rows = [
            (0, NOTE, NOTE_LABEL, false),
            (1, NOTE, NOTE_LABEL, true),
            (2, NOTE, NOTE_LABEL, true),
            (3, NOTE, NOTE_LABEL, false),
            (4, NOTE, NOTE_LABEL, true),
            (5, NOTE, NOTE_LABEL, true),
            (1, "", "Note: ", false),
            (4, "", "Note: ", false),
        ];
        for (mode, note, label, chip) in rows {
            let ui = picture(mode);
            ui.global::<ViewportModel>().set_trace_note(note.into());
            pump(0);
            assert_eq!(exists(&ui, label), chip, "mode {mode}, note {note:?}");
        }
    });
}

#[test]
fn a_note_shows_beside_the_pill_and_without_it() {
    on_ui_thread(|| {
        let rows = [
            (4, NOTE, false, "", 700.0, true, false),
            (4, NOTE, true, "", 700.0, true, true),
            (4, NOTE, false, HOLD, 700.0, true, true),
            (4, "", false, "", 700.0, false, false),
            (4, "", true, "", 700.0, false, true),
            (1, NOTE, false, "", 700.0, true, true),
            (1, "", false, "", 700.0, false, true),
            (4, NOTE, true, "", 90.0, false, false),
        ];
        for (mode, note, progress, hold, view_h, chip, pill) in rows {
            let ui = picture(mode);
            ui.set_view_h(view_h);
            let viewport = ui.global::<ViewportModel>();
            viewport.set_trace_note(note.into());
            viewport.set_render_progress_visible(progress);
            viewport.set_render_hold_reason(hold.into());
            pump(0);
            let row =
                format!("mode {mode}, note {note:?}, progress {progress}, hold {hold:?}, {view_h}");
            assert_eq!(exists(&ui, NOTE_LABEL), chip, "{row}");
            let pills = ElementHandle::find_by_element_id(&ui, "SolidViewportToolbar::status-pill");
            assert_eq!(pills.count() > 0, pill, "{row}");
        }
    });
}

#[test]
fn the_general_ray_traced_caveat_steps_back_for_a_note() {
    on_ui_thread(|| {
        let rows = [
            (4, "", false, "", Some(CAVEAT)),
            (5, "", false, "", Some(CAVEAT)),
            (4, "", false, NOTE, None),
            (5, "", false, NOTE, None),
            (4, "Solving", false, NOTE, Some("Solving")),
            (4, "", true, NOTE, Some(BATCH)),
            (1, "", true, "", Some(BATCH)),
            (0, "", true, "", None),
            (1, "", false, NOTE, None),
        ];
        for (mode, status, batch, note, line) in rows {
            let ui = picture(mode);
            ui.global::<SolidPreviewModel>().set_status(status.into());
            ui.global::<BatchModel>().set_tilt_batch_running(batch);
            ui.global::<ViewportModel>().set_trace_note(note.into());
            pump(0);
            let row = format!("mode {mode}, status {status:?}, batch {batch}, note {note:?}");
            assert_status_line(&ui, line, &row);
        }
    });
}

/// The status line reads `line`, or there is none.
fn assert_status_line(ui: &SolidViewportUnit, line: Option<&str>, row: &str) {
    if let Some(text) = line {
        let shown = find_id(ui, "SolidViewportToolbar::status_line").accessible_label();
        assert_eq!(shown.as_deref(), Some(text), "{row}");
    } else {
        let lines = ElementHandle::find_by_element_id(ui, "SolidViewportToolbar::status-line");
        assert_eq!(lines.count(), 0, "{row}");
    }
}

/// Fails when the button, the chip and the status line word the caveat differently, or the
/// status line shows it over something more urgent.
#[test]
fn the_ray_traced_picture_says_what_it_leaves_out() {
    on_ui_thread(|| {
        let ui = picture(0);
        let button = find(&ui, AccessibleRole::Button, "Ray-Traced");
        assert_eq!(
            button.accessible_description().as_deref(),
            Some(CAVEAT_IN_FULL)
        );

        let ui = picture(4);
        let chip = ElementHandle::find_by_accessible_label(&ui, "Ray-Traced is approximate")
            .next()
            .expect("the chip");
        assert_eq!(
            chip.accessible_description().as_deref(),
            Some(CAVEAT_IN_FULL)
        );

        let rows = [
            (4, "", false, "", Some(CAVEAT)),
            (5, "", false, "", Some(CAVEAT)),
            (4, "Solving", false, "", Some("Solving")),
            (4, "", true, "", Some(BATCH)),
            (4, "", false, "Note", None),
            (1, "", false, "", None),
            (0, "", false, "", None),
        ];
        for (mode, status, batch, note, line) in rows {
            let ui = picture(mode);
            ui.global::<SolidPreviewModel>().set_status(status.into());
            ui.global::<BatchModel>().set_tilt_batch_running(batch);
            ui.global::<ViewportModel>().set_trace_note(note.into());
            pump(0);
            let row = format!("mode {mode}, status {status:?}, batch {batch}, note {note:?}");
            assert_status_line(&ui, line, &row);
        }
    });
}

#[test]
fn the_status_line_ends_before_the_note() {
    on_ui_thread(|| {
        let rows = [
            (1000.0, false, ""),
            (1000.0, true, ""),
            (1000.0, false, HOLD),
            (600.0, true, ""),
        ];
        for (view_w, progress, hold) in rows {
            let ui = picture(4);
            ui.set_view_w(view_w);
            ui.set_view_h(700.0);
            ui.global::<SolidPreviewModel>()
                .set_status("x".repeat(200).into());
            let viewport = ui.global::<ViewportModel>();
            viewport.set_trace_note(NOTE.into());
            viewport.set_render_progress_visible(progress);
            viewport.set_render_hold_reason(hold.into());
            pump(0);
            pump(0);
            let line = find_id(&ui, "SolidViewportToolbar::status_line");
            let chip = find(&ui, AccessibleRole::Text, NOTE_LABEL);
            let end = line.absolute_position().x + line.size().width;
            let row = format!("{view_w}, progress {progress}, hold {hold:?}");
            assert!(end <= chip.absolute_position().x, "{row}: {end}");
        }
        let ui = picture(4);
        ui.set_view_w(1000.0);
        ui.set_view_h(700.0);
        ui.global::<SolidPreviewModel>()
            .set_status("x".repeat(200).into());
        pump(0);
        let line = find_id(&ui, "SolidViewportToolbar::status_line");
        assert!(
            (line.size().width - 920.0).abs() < 0.5,
            "without a note"
        );
    });
}

#[test]
fn the_graphics_status_shows_in_every_traced_view() {
    on_ui_thread(|| {
        let rows = [
            (0, LOST, LOST_LABEL, false),
            (1, LOST, LOST_LABEL, true),
            (2, LOST, LOST_LABEL, true),
            (3, LOST, LOST_LABEL, false),
            (4, LOST, LOST_LABEL, true),
            (5, LOST, LOST_LABEL, true),
            (1, "", "Graphics Status: ", false),
            (4, "", "Graphics Status: ", false),
        ];
        for (mode, text, label, banner) in rows {
            let ui = picture(mode);
            ui.global::<ViewportModel>().set_gpu_status_text(text.into());
            pump(0);
            assert_eq!(exists(&ui, label), banner, "mode {mode}, text {text:?}");
        }
    });
}

#[test]
fn a_refused_ray_traced_picture_keeps_its_own_card() {
    on_ui_thread(|| {
        for (mode, refused) in [(1, true), (4, false)] {
            let ui = picture(mode);
            ui.global::<ViewportModel>()
                .set_trace_refusal("Unknown material.".into());
            pump(0);
            let problems = ui.global::<ProblemState>();
            assert_eq!(problems.get_refused(), refused, "mode {mode}");
            if mode == 4 {
                assert!(!problems.get_present(), "no banner above the card");
            }
        }
        for (mode, stale) in [(1, true), (2, false), (4, false)] {
            let ui = picture(mode);
            let viewport = ui.global::<ViewportModel>();
            viewport.set_view_owner(1);
            viewport.set_trace_stale(true);
            pump(0);
            let problems = ui.global::<ProblemState>();
            assert_eq!(problems.get_stale(), stale, "mode {mode}");
            if mode == 4 {
                assert!(!problems.get_present(), "no banner above the card");
            }
        }
    });
}

#[test]
fn the_refusal_reaches_both_places_that_draw_it() {
    on_ui_thread(|| {
        for (mode, banner, card) in [(1, true, false), (4, false, true), (0, false, false)] {
            let ui = picture(mode);
            ui.global::<ViewportModel>()
                .set_trace_refusal("Unknown material.".into());
            pump(0);
            let banner_label = "Cannot trace this design: Unknown material.";
            assert_eq!(exists(&ui, banner_label), banner, "mode {mode}: banner");
            assert_eq!(exists(&ui, "Unknown material."), card, "mode {mode}: card");
        }
    });
}

/// Fails when the slider under the picture is not named "Cut To", does not say the full step, or
/// a key moves it to another cut than the one it shows.
#[test]
fn the_cut_to_slider_says_the_full_step() {
    on_ui_thread(|| {
        const LABEL: &str = "After P1 (Pavilion Main) (1 of 3)";
        let ui = picture(0);
        let preview = ui.global::<SolidPreviewModel>();
        preview.set_has_solid(true);
        preview.set_cut_step_count(3);
        let names = ["P1", "G1", "T"].map(slint::SharedString::from).to_vec();
        preview.set_cut_step_names(slint::ModelRc::new(slint::VecModel::from(names)));
        preview.set_cut_label(LABEL.into());
        preview.set_cut_position(1.0);
        preview.set_tier_cutoff(0);
        pump(0);

        let slider = find(&ui, AccessibleRole::Slider, "Cut To");
        assert_eq!(slider.accessible_description().as_deref(), Some(LABEL));
        assert!(!exists(&ui, concat!("Cut ", "Step")));
        assert!(!exists(&ui, "CUT TO"), "the name is read once");

        let calls: Calls<()> = Calls::default();
        let sink = calls.sink();
        preview.on_tier_cutoff_changed(move || sink(()));
        // The unit's outer scope takes every key, Tab too, so the focus stops are walked
        // directly.
        for _ in 0..60 {
            step_focus(&ui, true);
            if holds_focus(&ui, "CutSlider::cut_slider") {
                break;
            }
        }
        assert!(holds_focus(&ui, "CutSlider::cut_slider"));
        let moves = [("Right", 1, 1), ("End", -1, 1), ("Home", -2, 1), ("Home", -2, 0)];
        for (key, cutoff, called) in moves {
            keys(&ui, key);
            assert_eq!(preview.get_tier_cutoff(), cutoff, "{key}");
            assert_eq!(calls.take().len(), called, "{key}");
        }
    });
}

type Gesture = (&'static str, &'static str);

const ORBIT: Gesture = ("Drag", "Orbit the stone");
const LIGHT: Gesture = ("Right drag", "Move the light");
const CTRL_PAN: Gesture = ("Ctrl + drag", "Pan");
const MIDDLE_PAN: Gesture = ("Middle drag", "Pan");
const SCROLL: Gesture = ("Scroll", "Zoom");
const CLICK_FACET: Gesture = ("Click a facet", "Select its tier");
const HANDLE: Gesture = ("Drag a handle", "Change the facet");

const SOLID: &[Gesture] = &[ORBIT, CTRL_PAN, MIDDLE_PAN, SCROLL, CLICK_FACET, HANDLE];
const TRACED: &[Gesture] = &[ORBIT, LIGHT, CTRL_PAN, MIDDLE_PAN, SCROLL, CLICK_FACET];
const BOTH: &[Gesture] = &[
    ORBIT,
    LIGHT,
    CTRL_PAN,
    MIDDLE_PAN,
    SCROLL,
    CLICK_FACET,
    HANDLE,
];
const DIAGRAM: &[Gesture] = &[
    ("Drag", "Pan the picture"),
    MIDDLE_PAN,
    SCROLL,
    ("Double-click", "Enlarge a panel"),
    CLICK_FACET,
    HANDLE,
];
const LIBRARY_SOLID: &[Gesture] = &[ORBIT, CTRL_PAN, MIDDLE_PAN, SCROLL];
const LIBRARY_TRACED: &[Gesture] = &[ORBIT, LIGHT, CTRL_PAN, MIDDLE_PAN, SCROLL];

/// The rows of the open gestures card, from the top: key and meaning.
fn card_rows(ui: &SolidViewportUnit) -> Vec<(String, String)> {
    let card = find(ui, AccessibleRole::Groupbox, "Mouse gestures");
    let top = find(ui, AccessibleRole::Text, "IN THE VIEW")
        .absolute_position()
        .y;
    let bottom = find(ui, AccessibleRole::Button, "Got It")
        .absolute_position()
        .y;
    let mut texts: Vec<(f32, f32, String)> = card
        .query_descendants()
        .match_accessible_role(AccessibleRole::Text)
        .find_all()
        .iter()
        .filter_map(|text| {
            let place = text.absolute_position();
            let middle = (place.y + text.size().height / 2.0).round();
            let label = text.accessible_label()?.to_string();
            // The line under the rows is not one of them.
            let row = place.y > top && middle < bottom && !label.starts_with("Alt+drag");
            row.then_some((middle, place.x, label))
        })
        .collect();
    texts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    texts
        .chunks(2)
        .map(|pair| {
            let meaning = pair.get(1).map_or_default(|text| text.2.clone());
            (pair[0].2.clone(), meaning)
        })
        .collect()
}

/// Fails when the card leaves out a gesture that works in its view, or lists one that does not.
#[test]
fn the_gestures_card_lists_every_gesture_of_the_view() {
    on_ui_thread(|| {
        let pictures = [
            (0, 1, SOLID),
            (1, 1, TRACED),
            (4, 1, TRACED),
            (2, 1, BOTH),
            (5, 1, BOTH),
            (3, 1, DIAGRAM),
            (0, 2, LIBRARY_SOLID),
            (1, 2, LIBRARY_TRACED),
        ];
        for (mode, owner, expected) in pictures {
            let ui = picture(mode);
            ui.global::<ViewportModel>().set_view_owner(owner);
            pump(600);
            click(&find(&ui, AccessibleRole::Button, "Gestures"));
            let expected: Vec<(String, String)> = expected
                .iter()
                .map(|(key, meaning)| ((*key).to_owned(), (*meaning).to_owned()))
                .collect();
            assert_eq!(card_rows(&ui), expected, "mode {mode}, owner {owner}");
        }
    });
}

/// Fails when the "no tiers yet" hint and the open gestures card lie on each other, or when the
/// hint is missing where nothing is in its place.
#[test]
fn the_hint_waits_for_the_gestures_card_in_a_small_view() {
    const HINT: &str = "New Design with No Tiers Yet";
    on_ui_thread(|| {
        // The view, and whether the hint shows beside the open card.
        for (width, height, beside) in [
            (720.0_f32, 480.0_f32, false),
            (560.0, 480.0, false),
            (1600.0, 480.0, true),
            (1600.0, 900.0, true),
        ] {
            // The card opens by itself only as the button is mounted, so the flag "not seen"
            // stands before the first pump; `picture` would mount it as seen.
            let ui = SolidViewportUnit::new().expect("the unit is built");
            let viewport = ui.global::<ViewportModel>();
            viewport.set_view_owner(1);
            viewport.set_gestures_seen(false);
            let editor = ui.global::<EditorModel>();
            editor.set_has_design(true);
            editor.set_enabled(true);
            ui.global::<SolidPreviewModel>().set_view_mode(0);
            ui.set_view_w(width);
            ui.set_view_h(height);
            settle();
            let case = format!("{width} x {height}");
            assert!(exists(&ui, "Mouse gestures"), "{case}");
            assert_eq!(exists(&ui, HINT), beside, "{case}");
            if beside {
                let hint = find(&ui, AccessibleRole::Groupbox, HINT).absolute_position().x;
                let card = find(&ui, AccessibleRole::Groupbox, "Mouse gestures");
                let right = card.absolute_position().x + card.size().width;
                assert!(right < hint, "{case}: card to {right}, hint from {hint}");
            }
            click(&find(&ui, AccessibleRole::Button, "Got It"));
            settle();
            assert!(!exists(&ui, "Mouse gestures"), "{case}");
            assert!(exists(&ui, HINT), "{case}");
            click(&find(&ui, AccessibleRole::Button, "Gestures"));
            settle();
            assert_eq!(exists(&ui, HINT), beside, "{case}: opened by hand");
        }
    });
}

/// Fails when the mouse button stands in a view too short for its card, or is missing in one
/// that has the room.
#[test]
fn the_mouse_button_shows_only_where_its_card_fits() {
    on_ui_thread(|| {
        for (mode, cut_steps) in [(0, 0), (2, 0), (2, 4)] {
            gestures_fit::check(mode, cut_steps);
        }
    });
}

#[test]
fn the_folded_toggles_know_the_lessons_target() {
    on_ui_thread(|| {
        // Target, view mode, axis available, guide open, the guided kind, the button lit.
        let rows = [
            ("snap_pill", 0, true, true, Some(1), true),
            ("crystal_axis_toggle", 0, true, true, Some(2), true),
            ("crystal_axis_toggle", 0, false, true, Some(2), false),
            ("slice_pill", 0, true, true, Some(4), true),
            ("slice_pill", 3, true, true, Some(4), false),
            ("", 0, true, true, None, false),
            ("cut_slider", 0, true, true, None, false),
            ("snap_pill", 0, true, false, None, false),
        ];
        for (target, mode, axis, open, guided, any) in rows {
            let ui = picture(mode);
            ui.global::<SettingsModel>()
                .set_c_axis_override_available(axis);
            let step = GuideStepData {
                highlight_target: target.into(),
                ..GuideStepData::default()
            };
            let guide = ui.global::<GuideModel>();
            guide.set_steps(slint::ModelRc::new(slint::VecModel::from(vec![step])));
            guide.set_open(open);
            pump(0);
            let row = format!("{target:?}, mode {mode}, axis {axis}, open {open}");
            let show = ui.global::<ShowState>();
            for kind in 0..6 {
                assert_eq!(
                    show.invoke_guided(kind),
                    guided == Some(kind),
                    "{row}, kind {kind}"
                );
            }
            assert_eq!(show.get_any_guided(), any, "{row}");
        }
    });
}

/// Fails when a change of the view mode asks for the axis twice, once as a change of the live
/// marker: one refresh of the overlay covers the read-only axis too.
#[test]
fn a_view_switch_asks_for_the_axis_once() {
    on_ui_thread(|| {
        let ui = picture(0);
        let axis = ui.global::<CrystalAxisModel>();
        let overlay = Calls::<()>::default();
        let live = Calls::<()>::default();
        let sink = overlay.sink();
        axis.on_overlay_changed(move || sink(()));
        let sink = live.sink();
        axis.on_live_overlay_changed(move || sink(()));
        settle();
        drop((overlay.take(), live.take()));
        let asked = || {
            settle();
            (overlay.take().len(), live.take().len())
        };

        ui.global::<SolidPreviewModel>().set_view_mode(2);
        assert_eq!(asked(), (1, 0), "view mode");
        axis.set_show_axis(true);
        assert_eq!(asked(), (1, 0), "switch");
        ui.set_view_w(900.0);
        assert_eq!(asked(), (0, 1), "size");
    });
}

/// Fails when a switch, an edit or a view asks for the surface finish marks twice or not at
/// all. The refresh on mount runs before a test can set a handler; a rule test pins it.
#[test]
fn every_switch_of_the_surface_marks_refreshes_them_once() {
    on_ui_thread(|| {
        let ui = picture(0);
        let surface = ui.global::<SurfaceModel>();
        let calls = Calls::<()>::default();
        let sink = calls.sink();
        surface.on_overlay_changed(move || sink(()));
        settle();
        calls.clear();
        let asked = || {
            settle();
            calls.take().len()
        };
        let toggle = || click(&find(&ui, AccessibleRole::Button, "Surface Finish"));

        toggle();
        assert_eq!(asked(), 1, "on");
        assert!(surface.get_show_overlay());
        pump(600);
        toggle();
        assert_eq!(asked(), 1, "off");
        assert!(!surface.get_show_overlay());
        surface.set_design_version(4);
        assert_eq!(asked(), 1, "edit");
        ui.global::<SolidPreviewModel>().set_view_mode(1);
        assert_eq!(asked(), 1, "view");
        surface.set_design_version(4);
        assert_eq!(asked(), 0, "the same version");
    });
}

/// The picture is a group named after its view and design, and its description says what the
/// keys do there.
#[test]
fn the_picture_says_what_it_shows() {
    const STEPS: &str = "Up and Down step through the tiers. Escape goes back one step.";
    const TOOLS: &str = " S turns Slice on or off, M picks a meet corner.";
    on_ui_thread(|| {
        let names = [
            ("Solid", true),
            ("Path-Traced", false),
            ("Solid + Path-Traced", true),
            ("Diagram", false),
            ("Ray-Traced", false),
            ("Solid + Ray-Traced", true),
        ];
        let said = |ui: &SolidViewportUnit, label: &str| {
            find(ui, AccessibleRole::Groupbox, label)
                .accessible_description()
                .map_or_default(|text| text.to_string())
        };
        for (mode, (name, tools)) in (0..).zip(names) {
            let ui = picture(mode);
            let wanted = if tools {
                format!("{STEPS}{TOOLS}")
            } else {
                STEPS.to_owned()
            };
            assert_eq!(said(&ui, &format!("Picture, {name}")), wanted, "mode {mode}");
        }
        let ui = picture(0);
        ui.global::<ViewportModel>().set_view_owner(2);
        pump(0);
        assert_eq!(said(&ui, "Picture, Solid, another design"), "");
    });
}

/// The top and the bottom edge of the element with `id`, while it is shown.
fn edges(ui: &SolidViewportUnit, id: &str) -> Option<(f32, f32)> {
    ElementHandle::find_by_element_id(ui, id)
        .next()
        .map(|element| {
            let top = element.absolute_position().y;
            (top, top + element.size().height)
        })
}

fn panel_edges(ui: &SolidViewportUnit) -> Option<(f32, f32)> {
    edges(ui, "DesignOverlays::optical-panel")
}

fn strip_edges(ui: &SolidViewportUnit) -> Option<(f32, f32)> {
    edges(ui, "DesignOverlays::optical-strip")
}

/// The picture of `mode` with the diagnostics switched on and their panel open, `view_w` wide.
fn diagnosed(mode: i32, view_w: f32) -> SolidViewportUnit {
    let ui = picture(mode);
    ui.set_view_w(view_w);
    let optical = ui.global::<OpticalModel>();
    optical.set_panel_open(true);
    optical.set_enabled(true);
    ui
}

/// Lets the strip report its height to the panel.
fn settle() {
    pump(0);
    pump(0);
}

/// Fails when the panel reaches under the legend strip or the status pill at any height, with or
/// without the Cut To slider.
#[test]
fn the_diagnostics_panel_ends_above_the_strip_and_the_pill() {
    on_ui_thread(|| {
        for (mode, cut_steps) in [(2, 4), (1, 0)] {
            let ui = diagnosed(mode, 1366.0);
            let preview = ui.global::<SolidPreviewModel>();
            preview.set_has_solid(true);
            preview.set_cut_step_count(cut_steps);
            let mut changes = 0;
            let mut had_strip = None;
            for height in (400_u16..=1100).step_by(20) {
                ui.set_view_h(f32::from(height));
                settle();
                let case = format!("mode {mode}, height {height}");
                let (top, bottom) = panel_edges(&ui).expect("the panel");
                let (pill_top, _) =
                    edges(&ui, "SolidViewportToolbar::status-pill").expect("the pill");
                assert!(bottom <= pill_top + 0.5, "{case}: the panel is under the pill");
                assert!(
                    (79.5..=420.5).contains(&(bottom - top)),
                    "{case}: {}",
                    bottom - top
                );
                let strip = strip_edges(&ui);
                if let Some((strip_top, strip_bottom)) = strip {
                    assert!(bottom + 8.0 <= strip_top + 0.5, "{case}: panel and strip");
                    assert!(strip_bottom <= pill_top + 0.5, "{case}: strip and pill");
                }
                if had_strip.is_some_and(|had| had != strip.is_some()) {
                    changes += 1;
                }
                had_strip = Some(strip.is_some());
            }
            assert_eq!(had_strip, Some(true), "mode {mode}: the strip at 1100");
            assert!(changes <= 1, "mode {mode}: the strip changed {changes} times");
        }
    });
}
