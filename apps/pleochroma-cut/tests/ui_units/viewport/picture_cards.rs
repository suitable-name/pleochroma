//! The cards on the picture.

mod gestures;

use super::picture;
use crate::pointer::tooltips_over;
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, CommandModel, ElementHandle, ExportModel, FiguresHelpUnit,
    GesturesUnit, GuideModel, HelpModel, HelpTopics, LiveFiguresUnit, OpticalModel, OpticalPanelUnit,
    PreferencesModel, RenderJobsModel, SolidPreviewModel, SolidViewportUnit,
    TiltVideoExportModel, ViewportModel, click, exists, find, find_id, focus_path, holds_focus,
    keyboard_is_held, keys, on_ui_thread, pump, step_focus,
};
use slint::ComponentHandle as _;

const NO_LIGHT: &str = "No light in this view to measure.";
const WAITS: &str = "The figures wait for a free worker thread.";
const ROW: &str = "Brilliance 56 %";

/// Fails when a view without figures keeps a row, or shows another sentence than its reason.
#[test]
fn the_card_shows_the_sentence_in_place_of_the_figures() {
    on_ui_thread(|| {
        let ui = LiveFiguresUnit::new().expect("the unit is built");
        let model = ui.global::<ViewportModel>();
        model.set_figures_measured(true);
        model.set_brilliance_pct(56.0);
        pump(0);
        let press = |name: &str| {
            click(&find(&ui, AccessibleRole::Button, name));
            pump(600);
        };
        let set = |no_light: bool, failure: &str| {
            model.set_figures_no_light(no_light);
            model.set_figures_failure(failure.into());
            pump(0);
        };
        let copy_enabled =
            || find(&ui, AccessibleRole::Button, "Copy the Figures").accessible_enabled();

        set(false, "");
        assert!(exists(&ui, ROW));
        assert!(!exists(&ui, WAITS));
        assert!(!exists(&ui, NO_LIGHT));

        set(false, WAITS);
        assert!(exists(&ui, WAITS));
        assert!(!exists(&ui, ROW));
        assert_eq!(copy_enabled(), Some(false));

        press("Fold Figures");
        assert!(exists(&ui, WAITS));
        assert!(!exists(&ui, "Bril 56"));
        assert_eq!(copy_enabled(), Some(false));

        press("Show Figures");
        set(true, WAITS);
        assert!(exists(&ui, NO_LIGHT));
        assert!(!exists(&ui, WAITS));
        assert_eq!(copy_enabled(), Some(false));

        set(false, "");
        assert!(exists(&ui, ROW));
    });
}

const MENU: &str = "Make a file from the picture: a picture at high resolution, a tilt video, the \
                    cutting sheet, or a render job. Exports always show the finished stone.";
const BACK: &str = "An export is running. Show its progress window again.";

/// What makes the program busy before the Export button is read.
#[derive(Clone, Copy, Debug)]
enum Busy {
    Nothing,
    Job,
    Video,
    Still,
    Preparing,
}

fn busy_picture(busy: Busy) -> SolidViewportUnit {
    let ui = picture(0);
    match busy {
        Busy::Nothing => {}
        Busy::Job => ui.global::<RenderJobsModel>().set_job_running(true),
        Busy::Video => ui.global::<TiltVideoExportModel>().set_is_exporting(true),
        Busy::Still => ui.global::<ExportModel>().set_is_exporting(true),
        Busy::Preparing => ui.global::<ExportModel>().set_preparing(1),
    }
    pump(0);
    ui
}

/// Fails when a running job or video greys the Export button out, or a still export does not
/// bring its dialog back.
#[test]
fn the_export_menu_opens_while_a_job_or_a_video_runs() {
    on_ui_thread(|| {
        let rows = [
            (Busy::Nothing, false),
            (Busy::Job, false),
            (Busy::Video, false),
            (Busy::Still, true),
            (Busy::Preparing, true),
        ];
        for (busy, still) in rows {
            let ui = busy_picture(busy);
            let (label, said) = if still {
                ("Exporting...", BACK)
            } else {
                ("Export", MENU)
            };
            let button = find(&ui, AccessibleRole::Button, label);
            assert_eq!(button.accessible_enabled(), Some(true), "{busy:?}");
            assert_eq!(button.accessible_description().as_deref(), Some(said), "{busy:?}");
            click(&button);
            assert_eq!(exists(&ui, "Render Jobs..."), !still, "{busy:?}");
            assert_eq!(ui.global::<ExportModel>().get_is_open(), still, "{busy:?}");
            if still {
                pump(600);
                click(&find(&ui, AccessibleRole::Button, label));
                assert!(!ui.global::<ExportModel>().get_is_open(), "{busy:?}");
            }
        }
    });
}

/// Fails when the ring cannot be seen on the fill, or Down does not open the menu.
#[test]
fn the_export_button_rings_and_opens_with_down() {
    on_ui_thread(|| {
        let ui = busy_picture(Busy::Job);
        let surface = || find_id(&ui, "ExportButton::surface").size().height;
        assert!((surface() - 30.0).abs() < 0.5);
        // The unit's outer scope takes every key, Tab too, so the focus stops are walked directly.
        for _ in 0..60 {
            step_focus(&ui, true);
            if focus_path(&ui).iter().any(|name| name.contains("ExportButton")) {
                break;
            }
        }
        pump(0);
        assert!((surface() - 24.0).abs() < 0.5);
        keys(&ui, "Down");
        assert!(exists(&ui, "Render Jobs..."));
    });
}

const SHEET_ID: &str = "file.export_cutting_sheet_pdf";
const SHEET_ROW: &str = "Cutting Sheet (PDF)...";
const SHEET_HINT: &str =
    "The standard one-page cutting instructions of the open design, ready to print.";
const OPEN_FIRST: &str = "Open the design for editing first.";
const LOCKED: &str = "Finish or close the guide first.";

/// Fails when the row gives another reason than the command table, or a reason of its own for
/// more than the owner of the picture.
#[test]
fn the_cutting_sheet_row_gives_the_reason_of_its_command() {
    on_ui_thread(|| {
        let rows = [
            (1, "", true, SHEET_HINT),
            (1, LOCKED, false, LOCKED),
            (2, "", false, OPEN_FIRST),
            (2, LOCKED, false, OPEN_FIRST),
        ];
        for (owner, reason, enabled, said) in rows {
            let ui = picture(0);
            let ran: Calls<slint::SharedString> = Calls::default();
            let commands = ui.global::<CommandModel>();
            commands.on_run(ran.sink());
            commands.on_reason(move |id| {
                if id == SHEET_ID {
                    reason.into()
                } else {
                    slint::SharedString::default()
                }
            });
            commands.set_ready(true);
            ui.global::<ViewportModel>().set_view_owner(owner);
            pump(600);
            click(&find(&ui, AccessibleRole::Button, "Export"));
            let row = find(&ui, AccessibleRole::Button, SHEET_ROW);
            let case = format!("owner {owner}, reason {reason:?}");
            assert_eq!(row.accessible_enabled(), Some(enabled), "{case}");
            assert_eq!(row.accessible_description().as_deref(), Some(said), "{case}");
            click(&row);
            let expected: &[&str] = if enabled { &[SHEET_ID] } else { &[] };
            let got = ran.take();
            let got: Vec<&str> = got.iter().map(slint::SharedString::as_str).collect();
            assert_eq!(got, expected, "{case}");
            let open = exists(&ui, "Render Jobs...");
            assert_eq!(open, !enabled, "{case}");
            if open {
                keys(&ui, "Escape");
            }
        }
    });
}

const TIME_LEFT: &str = "About 40 s left";
const SAMPLES: &str = "96 / 256 samples";
const NOTE: &str = "Ray-Traced leaves out double refraction. Path-Traced shows it.";

/// A Path-Traced picture in the middle of a render.
fn rendering_picture() -> SolidViewportUnit {
    let ui = picture(1);
    let viewport = ui.global::<ViewportModel>();
    viewport.set_render_progress_visible(true);
    viewport.set_render_progress_indeterminate(false);
    viewport.set_render_progress_stage("Rendering".into());
    viewport.set_render_samples_done(96);
    viewport.set_render_samples_target(256);
    viewport.set_render_eta_text(TIME_LEFT.into());
    pump(0);
    ui
}

/// Fails when the pill of a wide enough picture leaves out the time left.
#[test]
fn the_pill_shows_the_time_left_from_720_px() {
    on_ui_thread(|| {
        let ui = rendering_picture();
        let viewport = ui.global::<ViewportModel>();
        let shown = || (exists(&ui, TIME_LEFT), exists(&ui, SAMPLES));
        for (width, expected) in [(1000.0, true), (720.0, true), (719.0, false)] {
            ui.set_view_w(width);
            pump(0);
            assert_eq!(shown(), (expected, true), "{width}");
        }
        ui.set_view_w(1000.0);
        viewport.set_render_paused(true);
        pump(0);
        assert_eq!(shown(), (false, true), "paused");
        viewport.set_render_paused(false);
        viewport.set_render_eta_text("".into());
        pump(0);
        assert_eq!(shown(), (false, true), "no text");
        viewport.set_render_eta_text(TIME_LEFT.into());
        viewport.set_render_progress_visible(false);
        pump(0);
        assert_eq!(shown(), (false, false), "not rendering");
    });
}

fn right(element: &ElementHandle) -> f32 {
    element.absolute_position().x + element.size().width
}

/// Two rounds: a `changed` handler writes the width the row wants.
fn settle() {
    pump(0);
    pump(0);
}

/// The rendering picture with a status line and a note, `view_w` wide.
fn crowded_picture(view_w: f32, note: &str) -> SolidViewportUnit {
    let ui = rendering_picture();
    ui.set_view_w(view_w);
    ui.global::<SolidPreviewModel>()
        .set_status("x".repeat(200).into());
    ui.global::<ViewportModel>().set_trace_note(note.into());
    settle();
    ui
}

fn status_line(ui: &SolidViewportUnit) -> ElementHandle {
    find_id(ui, "SolidViewportToolbar::status_line")
}

fn note_chip(ui: &SolidViewportUnit) -> ElementHandle {
    find(ui, AccessibleRole::Text, &format!("Note: {NOTE}"))
}

fn pill(ui: &SolidViewportUnit) -> ElementHandle {
    find_id(ui, "SolidViewportToolbar::status_pill")
}

/// Fails when the room of the chip and the pill is guessed: the line then runs under them or
/// stops far before them.
#[test]
fn the_status_line_ends_right_before_the_note_and_the_pill() {
    on_ui_thread(|| {
        let wide = crowded_picture(1400.0, NOTE);
        let line_width = status_line(&wide).size().width;
        let gap = note_chip(&wide).absolute_position().x - right(&status_line(&wide));
        assert!((0.0..=64.0).contains(&gap), "with a note: {gap}");
        assert!((note_chip(&wide).size().width - 280.0).abs() < 0.5);

        let narrow = crowded_picture(800.0, NOTE);
        let line = status_line(&narrow);
        assert!((line.size().width - 100.0).abs() < 0.5, "narrow line");
        let gap = note_chip(&narrow).absolute_position().x - right(&line);
        assert!((gap - 8.0).abs() < 0.5, "narrow gap: {gap}");
        assert!(right(&note_chip(&narrow)) <= pill(&narrow).absolute_position().x);

        let bare = crowded_picture(1400.0, "");
        assert!(!exists(&bare, &format!("Note: {NOTE}")));
        let gap = pill(&bare).absolute_position().x - right(&status_line(&bare));
        assert!((0.0..=64.0).contains(&gap), "without a note: {gap}");

        wide.global::<ViewportModel>().set_render_eta_text("".into());
        settle();
        let grown = status_line(&wide).size().width - line_width;
        assert!((grown - 188.0).abs() <= 1.0, "without the time left: {grown}");

        let silent = crowded_picture(1400.0, NOTE);
        silent.global::<SolidPreviewModel>().set_status("".into());
        settle();
        let lines =
            ElementHandle::find_by_element_id(&silent, "SolidViewportToolbar::status-line");
        assert_eq!(lines.count(), 0);
        let width = trace_note_layout(&silent, NOTE, 1400.0);
        assert!((width - fixed_test_text_width(NOTE)).abs() < 0.5, "{width}");
    });
}

/// The unit uses `FixedTestFont`, whose testing renderer gives each ASCII byte one font-size unit.
fn fixed_test_text_width(text: &str) -> f32 {
    assert!(text.is_ascii());
    11.0 * f32::from(u16::try_from(text.len()).expect("the fixture fits in u16"))
}

/// Returns the actual text width after checking padding, pill spacing and the viewport margin.
fn trace_note_layout(ui: &SolidViewportUnit, note: &str, view_w: f32) -> f32 {
    let chip = find(ui, AccessibleRole::Text, &format!("Note: {note}"));
    let text = find_id(ui, "TraceNoteChip::note_text");
    let status = pill(ui);
    let chip_width = chip.size().width;
    let text_width = text.size().width;
    let padding = (chip_width / 2.0).min(10.0);
    let inset = text.absolute_position().x - chip.absolute_position().x;
    let gap = status.absolute_position().x - right(&chip);
    assert!((inset - padding).abs() < 0.5, "left padding: {inset}");
    assert!(text_width >= 0.0, "negative text width: {text_width}");
    assert!(
        (text_width - (chip_width - 20.0).max(0.0)).abs() < 0.5,
        "text width: {text_width}"
    );
    assert!((gap - 8.0).abs() < 0.5, "gap before the pill: {gap}");
    assert!(
        (right(&status) - (view_w - 12.0)).abs() < 0.5,
        "right edge of the pill"
    );
    text_width
}

#[test]
fn the_ray_note_fits_and_gives_way_to_the_status_pill_on_resize() {
    on_ui_thread(|| {
        let ui = picture(4);
        let wide_view = 1172.0;
        ui.set_view_w(wide_view);
        let viewport = ui.global::<ViewportModel>();
        viewport.set_trace_note(NOTE.into());
        viewport.set_render_progress_stage("Complete".into());
        viewport.set_render_progress_visible(true);
        viewport.set_render_progress_indeterminate(false);
        viewport.set_render_samples_done(4);
        viewport.set_render_samples_target(4);
        settle();

        let natural_width = fixed_test_text_width(NOTE);
        let width = trace_note_layout(&ui, NOTE, wide_view);
        assert!((width - natural_width).abs() < 0.5, "initial width: {width}");
        assert!(exists(&ui, "4 / 4 samples"));

        ui.set_view_w(500.0);
        settle();
        let width = trace_note_layout(&ui, NOTE, 500.0);
        assert!(width > 0.0 && width < natural_width, "narrow width: {width}");
        assert!(exists(&ui, "4 / 4 samples"));

        // Leave five pixels beyond the mouse button, margins, gap and fixed pill.
        // Keep the text handle because the query can skip an item with zero width.
        let text = find_id(&ui, "TraceNoteChip::note_text");
        let tiny_view = pill(&ui).size().width + (56.0 + 12.0 + 8.0 + 5.0);
        ui.set_view_w(tiny_view);
        settle();
        assert!(text.is_valid());
        let width = text.size().width;
        assert!((0.0..0.5).contains(&width), "no room for text after padding: {width}");
        assert!(exists(&ui, "4 / 4 samples"));

        ui.set_view_w(wide_view);
        settle();
        let width = trace_note_layout(&ui, NOTE, wide_view);
        assert!(
            (width - natural_width).abs() < 0.5,
            "restored after resizing: {width}"
        );

        let long = NOTE.repeat(6);
        viewport.set_trace_note(long.as_str().into());
        settle();
        let width = trace_note_layout(&ui, &long, wide_view);
        assert!(
            width > natural_width && width < fixed_test_text_width(&long),
            "long note width: {width}"
        );
        let chip = find(&ui, AccessibleRole::Text, &format!("Note: {long}"));
        assert_eq!(tooltips_over(&ui, &chip), 1);

        viewport.set_trace_note(NOTE.into());
        settle();
        let width = trace_note_layout(&ui, NOTE, wide_view);
        assert!((width - natural_width).abs() < 0.5, "restored width: {width}");
        assert!(exists(&ui, "4 / 4 samples"));
    });
}

const FIGURE_STOPS: [(&str, &str, bool, bool); 3] = [
    // id, description, stays open, opens the manual
    ("FiguresHelp::close-x", "Close this explanation.", false, false),
    (
        "FiguresHelp::manual-link",
        "Open the manual at this section.",
        true,
        true,
    ),
    (
        "FiguresHelp::close-button",
        "Close this explanation.",
        false,
        false,
    ),
];

/// Fails when a control of the popover is not a Tab stop or does nothing on Space, or when
/// opening the popover takes the keyboard.
#[test]
fn the_figures_popover_is_reached_with_the_keyboard() {
    on_ui_thread(|| {
        let ui = FiguresHelpUnit::new().expect("the unit is built");
        let topics: Calls<slint::SharedString> = Calls::default();
        ui.global::<HelpModel>().on_open_topic(topics.sink());
        let viewport = ui.global::<ViewportModel>();
        let topic = ui.global::<HelpTopics>().get_face_up_figures();
        let check = |id: &str, open: bool, manual: bool| {
            assert_eq!(viewport.get_figures_help_open(), open, "{id}");
            let expected = if manual { vec![topic.clone()] } else { Vec::new() };
            assert_eq!(topics.take(), expected, "{id}");
        };

        assert!(!keyboard_is_held(&ui));
        for (id, said, open, manual) in FIGURE_STOPS {
            viewport.set_figures_help_open(true);
            // The stops come in this order: none of the others is reached on the way.
            for _ in 0..10 {
                keys(&ui, "Tab");
                if holds_focus(&ui, id) {
                    break;
                }
                for (other, ..) in FIGURE_STOPS {
                    assert!(!holds_focus(&ui, other), "{other} came before {id}");
                }
            }
            assert!(holds_focus(&ui, id), "{id}");
            let description = find_id(&ui, id).accessible_description();
            assert_eq!(description.as_deref(), Some(said), "{id}");
            keys(&ui, "Space");
            check(id, open, manual);
        }
        for (id, _, open, manual) in FIGURE_STOPS {
            viewport.set_figures_help_open(true);
            pump(600);
            click(&find_id(&ui, id));
            check(id, open, manual);
        }
    });
}

/// Fails when Escape leaves the card open from the button or from inside it, or the keyboard
/// does not come back to the button.
#[test]
fn the_gestures_card_opens_and_closes_from_the_keyboard() {
    on_ui_thread(|| {
        let ui = GesturesUnit::new().expect("the unit is built");
        let dismissed: Calls<()> = Calls::default();
        let fell: Calls<slint::SharedString> = Calls::default();
        let sink = dismissed.sink();
        ui.on_dismissed(move || sink(()));
        ui.on_fell_through(fell.sink());
        let card = || exists(&ui, "Mouse gestures");
        let inside = || {
            focus_path(&ui)
                .iter()
                .any(|name| name.contains("GesturesButton::got-it"))
        };
        let closed_to_button = |step: &str| {
            assert!(!card() && !inside(), "{step}");
            assert!(holds_focus(&ui, "GesturesUnit::gestures"), "{step}");
            assert_eq!(dismissed.take().len(), 1, "{step}");
        };

        keys(&ui, "Tab");
        assert!(holds_focus(&ui, "GesturesUnit::gestures"));
        keys(&ui, "Space");
        assert!(card());
        keys(&ui, "Tab");
        assert!(inside());
        keys(&ui, "Escape");
        closed_to_button("Escape inside the card");
        keys(&ui, "Space");
        keys(&ui, "Escape");
        closed_to_button("Escape on the button");
        keys(&ui, "Space");
        keys(&ui, "Tab");
        keys(&ui, "Space");
        closed_to_button("Got It from the keyboard");
        assert_eq!(fell.take(), [] as [slint::SharedString; 0]);

        keys(&ui, "Escape");
        keys(&ui, "A");
        assert_eq!(fell.take().len(), 2);
        assert!(!card());

        pump(600);
        click(&find(&ui, AccessibleRole::Button, "Gestures"));
        assert!(card());
        click(&find(&ui, AccessibleRole::Text, "IN THE VIEW"));
        assert!(card());
        pump(600);
        click(&find(&ui, AccessibleRole::Button, "Got It"));
        assert!(!card());
        assert_eq!(dismissed.take().len(), 1);
    });
}

/// Fails when a control of the diagnostics panel has no tooltip, a button reads out another
/// sentence, or Look at This Design gives no reason while it is grey.
#[test]
fn every_widget_of_the_diagnostics_panel_opens_one_tooltip() {
    on_ui_thread(|| {
        let ui = OpticalPanelUnit::new().expect("the unit is built");
        let optical = ui.global::<OpticalModel>();
        let looks = Calls::<()>::default();
        let sink = looks.sink();
        optical.on_look_at_design(move || sink(()));
        optical.set_enabled(true);
        optical.set_pattern_sensed(true);
        pump(0);
        let one = |role: AccessibleRole, label: &str| {
            let element = find(&ui, role, label);
            assert_eq!(tooltips_over(&ui, &element), 1, "{label}");
            element
        };
        for label in [
            "Enable Optical Diagnostics",
            "Windowing (/)",
            "Extinction (X)",
            "Brilliance (Dots)",
            "Fire (Dispersion Potential)",
            "Scintillation layer",
            "Static when rocked layer",
            "Viewer's reflection layer",
            "Diagnostic Map on Neutral Stone",
        ] {
            one(AccessibleRole::Checkbox, label);
        }
        one(AccessibleRole::Slider, "Optical diagnostic opacity");
        for (label, said) in [
            ("Reset to 45%", "Put the opacity back to its usual value."),
            ("Refresh Diagnostic Map", "Trace the map again from the start."),
        ] {
            let button = one(AccessibleRole::Button, label);
            assert_eq!(button.accessible_description().as_deref(), Some(said));
        }

        optical.set_pattern_sensed(false);
        for (enabled, looking, said) in [
            (
                true,
                false,
                "Rock the stone under the grading tray and measure it. It takes a few seconds.",
            ),
            (false, false, "Switch on Enable Optical Diagnostics first."),
            (true, true, "The look is running."),
        ] {
            optical.set_enabled(enabled);
            optical.set_pattern_looking(looking);
            pump(0);
            let label = if looking {
                "Looking..."
            } else {
                "Look at This Design"
            };
            let button = one(AccessibleRole::Button, label);
            let on = enabled && !looking;
            assert_eq!(button.accessible_enabled(), Some(on), "{said}");
            assert_eq!(button.accessible_description().as_deref(), Some(said));
            if on {
                pump(600);
                click(&button);
                assert_eq!(looks.take().len(), 1);
            }
        }

        optical.set_opacity(0.8);
        pump(600);
        click(&find(&ui, AccessibleRole::Button, "Reset to 45%"));
        assert!((optical.get_opacity() - 0.45).abs() < 0.001);
    });
}

/// Fails when the first look shows a sentence twice, or Refresh can be pressed with nothing to
/// trace.
#[test]
fn the_diagnostics_panel_says_each_thing_once() {
    const TOP: &str = "Analytical light paths at this viewing angle.";
    const LEFT_OUT: &str = "Body color is left out.";
    on_ui_thread(|| {
        let ui = OpticalPanelUnit::new().expect("the unit is built");
        let optical = ui.global::<OpticalModel>();
        let refreshes = Calls::<()>::default();
        let sink = refreshes.sink();
        optical.on_refresh(move || sink(()));
        pump(0);
        let button = || find(&ui, AccessibleRole::Button, "Refresh Diagnostic Map");
        let check = |enabled: bool, said: &str| {
            assert_eq!(button().accessible_enabled(), Some(enabled), "{said}");
            assert_eq!(button().accessible_description().as_deref(), Some(said));
        };

        assert_eq!(ElementHandle::find_by_accessible_label(&ui, TOP).count(), 1);
        check(false, "Switch on Enable Optical Diagnostics first.");
        click(&button());
        assert_eq!(refreshes.take(), [] as [(); 0]);

        pump(600);
        click(&find(
            &ui,
            AccessibleRole::Checkbox,
            "Enable Optical Diagnostics",
        ));
        pump(600);
        check(true, "Trace the map again from the start.");
        click(&button());
        assert_eq!(refreshes.take().len(), 1);

        optical.set_limitations(LEFT_OUT.into());
        pump(0);
        assert!(exists(&ui, LEFT_OUT));
    });
}

/// Fails when the CENTER card shows for a stone it was not measured on or in the Simple
/// interface, or opens no tooltip.
#[test]
fn the_center_card_has_a_tooltip() {
    on_ui_thread(|| {
        let ui = LiveFiguresUnit::new().expect("the unit is built");
        ui.global::<PreferencesModel>().set_simple_mode(false);
        let model = ui.global::<ViewportModel>();
        model.set_center_reflection_pct(27.0);
        model.set_center_static_pct(12.0);
        model.set_center_light_mix(64.0);
        model.set_figures_stone("a".into());
        model.set_center_stone("a".into());
        model.set_figures_no_light(false);
        pump(0);
        assert!(exists(&ui, "Reflection 27 %"));
        let title = find(&ui, AccessibleRole::Text, "CENTER");
        assert_eq!(tooltips_over(&ui, &title), 1);

        model.set_center_stone("b".into());
        pump(0);
        assert!(!exists(&ui, "CENTER"), "another stone");
        model.set_center_stone("a".into());
        ui.global::<PreferencesModel>().set_simple_mode(true);
        pump(0);
        assert!(!exists(&ui, "CENTER"), "Simple");
    });
}

/// The picture of `mode`, `view_w` wide, in the Advanced interface.
fn advanced_picture(mode: i32, view_w: f32) -> SolidViewportUnit {
    let ui = picture(mode);
    ui.global::<PreferencesModel>().set_simple_mode(false);
    ui.set_view_w(view_w);
    pump(0);
    ui
}

/// Fails when a toolbar button is wider than its content and padding, is no square without its
/// text, or says nothing about why it is grey.
#[test]
fn a_toolbar_button_is_as_wide_as_its_content() {
    on_ui_thread(|| {
        for (mode, view_w, name, width) in [
            (0, 1200.0, "Tilt Chart", 161.0_f32),
            (1, 1200.0, "Optical Diagnostics", 173.0),
            (0, 1000.0, "Tilt Chart", 30.0),
            (3, 1200.0, "Reset View", 140.0),
        ] {
            let ui = advanced_picture(mode, view_w);
            let size = find(&ui, AccessibleRole::Button, name).size();
            let case = format!("{name} at {view_w}: {} x {}", size.width, size.height);
            assert!((size.width - width).abs() <= 1.0, "{case}");
            assert!((size.height - 30.0).abs() <= 1.0, "{case}");
        }

        let diagram = advanced_picture(3, 1200.0);
        let button = |name: &str| find(&diagram, AccessibleRole::Button, name);
        assert_ne!(button("Reset View").accessible_checkable(), Some(true));
        assert_eq!(button("Crown").accessible_checkable(), Some(true));
        click(&button("Crown"));
        let preview = diagram.global::<SolidPreviewModel>();
        assert_eq!(preview.get_diagram_enlarged_panel(), 0);

        let locked = advanced_picture(0, 1200.0);
        let guide = locked.global::<GuideModel>();
        guide.set_open(true);
        pump(0);
        let chart = find(&locked, AccessibleRole::Button, "Tilt Chart");
        assert_eq!(chart.accessible_enabled(), Some(false));
        assert_eq!(
            chart.accessible_description().as_deref(),
            Some(guide.get_locked_hint().as_str())
        );
    });
}

/// Fails when the cut badge or its button names the slider or the step in other words.
#[test]
fn the_cut_badge_names_the_slider_and_the_step() {
    const BADGE: &str = "The picture shows the stone cut back. Cut: After P1 (1 of 6)";
    const SAID: &str = "The Cut To slider stands at After P1 (1 of 6), and this picture follows it. Exports and tilt videos always show the finished stone. Press Show Finished to put the slider back.";
    on_ui_thread(|| {
        let ui = picture(1);
        let preview = ui.global::<SolidPreviewModel>();
        preview.set_cut_step_count(6);
        preview.set_tier_cutoff(0);
        preview.set_cut_label("After P1 (1 of 6)".into());
        pump(0);
        let badge = find(&ui, AccessibleRole::Text, BADGE);
        assert_eq!(badge.accessible_description().as_deref(), Some(SAID));
        let button = find(&ui, AccessibleRole::Button, "Show Finished");
        assert_eq!(
            button.accessible_description().as_deref(),
            Some("Put the Cut To slider back to the finished stone.")
        );

        click(&button);
        pump(0);
        assert_eq!(preview.get_tier_cutoff(), -1);
        assert!((preview.get_cut_position() - 6.0).abs() < 0.001);
        assert!(!exists(&ui, BADGE));

        preview.set_tier_cutoff(-1);
        pump(0);
        assert!(!exists(&ui, BADGE));
    });
}

/// Fails when the sentence of a layer that could not be painted is missing after a look.
#[test]
fn a_note_about_the_layers_is_drawn_after_a_look() {
    on_ui_thread(|| {
        let ui = OpticalPanelUnit::new().expect("the unit is built");
        let optical = ui.global::<OpticalModel>();
        let note = |sensed: bool, text: &str| {
            optical.set_pattern_sensed(sensed);
            optical.set_pattern_note(text.into());
            pump(0);
        };
        note(true, "The layers failed.");
        assert!(exists(&ui, "The layers failed."));
        note(true, "");
        assert!(!exists(&ui, "The layers failed."));
        note(false, "Refused.");
        assert!(exists(&ui, "Refused."));
    });
}
