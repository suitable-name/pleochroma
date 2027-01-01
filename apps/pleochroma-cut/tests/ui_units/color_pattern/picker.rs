//! Tests of the stage and the color picker of the Color Pattern window.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ColorPatternModel, ElementHandle, PatternPickerUnit, PatternStageUnit,
    click, click_at, exists, find, find_id, keys, on_ui_thread, pump,
};
use slint::{
    Color, ComponentHandle, Image, LogicalPosition, ModelRc, Rgba8Pixel, SharedPixelBuffer,
    SharedString, VecModel,
    platform::{PointerEventButton, WindowEvent},
};

use crate::wrapping::wraps_at_words;

const TITLE: &str = "Along the c-axis";
const RESULT: &str = "In the stone at 5.0 mm. Closest absorption, \u{394}E 3.2.";

/// The sentence that names the chroma field.
const CHROMA: &str = "Chroma, how colorful: 0 is gray. The dimmed part of the picture above is \
                      more than a screen can show.";

/// The unit with an opened picker's values.
fn picker_unit() -> PatternPickerUnit {
    let ui = PatternPickerUnit::new().expect("the unit is built");
    let model = ui.global::<ColorPatternModel>();
    model.set_picker_title(TITLE.into());
    model.set_picker_l(45.0);
    model.set_picker_c(55.0);
    model.set_picker_h(20.0);
    model.set_picker_result_text(RESULT.into());
    model.set_picker_invalid(ModelRc::new(VecModel::from(vec![false; 4])));
    pump(0);
    ui
}

/// The middle of an element.
fn middle(element: &ElementHandle) -> LogicalPosition {
    let at = element.absolute_position();
    let size = element.size();
    LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0)
}

/// A left drag of 20 px to the right from a point of the window.
fn drag_at<C: ComponentHandle>(ui: &C, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    let moved = LogicalPosition::new(x + 20.0, y);
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerMoved { position: moved },
        WindowEvent::PointerReleased {
            position: moved,
            button,
        },
    ] {
        ui.window().dispatch_event(event);
    }
    pump(600);
}

/// One wheel step at a point of the window.
fn wheel_at<C: ComponentHandle>(ui: &C, x: f32, y: f32) {
    ui.window().dispatch_event(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(x, y),
        delta_x: 0.0,
        delta_y: -60.0,
    });
    pump(0);
}

#[test]
fn a_click_on_the_pickers_padding_stays_in_the_picker() {
    on_ui_thread(|| {
        let ui = picker_unit();
        let behind = Calls::<String>::default();
        let sink = behind.sink();
        ui.on_behind_event(move |what| sink(what.to_string()));
        let model = ui.global::<ColorPatternModel>();
        let asked = Calls::<&'static str>::default();
        let sink = asked.sink();
        model.on_picker_lch_changed(move |_, _, _| sink("lch"));
        let sink = asked.sink();
        model.on_picker_plane_pointer(move |_, _, _| sink("plane"));
        let sink = asked.sink();
        model.on_picker_hue_pointer(move |_, _| sink("hue"));

        let popover = find_id(&ui, "PatternPickerUnit::picker");
        let at = popover.absolute_position();
        let padding = LogicalPosition::new(at.x + 5.0, at.y + popover.size().height / 2.0);
        let title = middle(&find(&ui, AccessibleRole::Text, TITLE));
        let result = middle(&find(&ui, AccessibleRole::Text, RESULT));
        for point in [padding, title, result] {
            drag_at(&ui, point.x, point.y);
        }
        wheel_at(&ui, padding.x, padding.y);
        assert_eq!(behind.take(), Vec::<String>::new());
        assert_eq!(asked.take(), Vec::<&str>::new());
        let kept = [model.get_picker_l(), model.get_picker_c(), model.get_picker_h()];
        for (value, wanted) in kept.into_iter().zip([45.0, 55.0, 20.0]) {
            assert!((value - wanted).abs() < 1e-4, "{kept:?}");
        }

        // Beside the popover everything arrives: the pointer moves, goes down and comes up.
        drag_at(&ui, 20.0, 20.0);
        wheel_at(&ui, 20.0, 20.0);
        let heard = behind.take();
        assert!(heard.iter().any(|what| what == "move"), "{heard:?}");
        let rest: Vec<&str> = heard
            .iter()
            .map(String::as_str)
            .filter(|what| *what != "move")
            .collect();
        assert_eq!(rest, ["down", "click", "up", "wheel"]);
    });
}

#[test]
fn the_slice_rail_and_the_inset_work_while_the_picker_is_open() {
    on_ui_thread(|| {
        for picker_open in [false, true] {
            let ui = PatternStageUnit::new().expect("the unit is built");
            let model = ui.global::<ColorPatternModel>();
            model.set_inset_image(Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::new(
                10, 10,
            )));
            model.set_view(1);
            model.set_slice_pos(0.5);
            model.set_picker_open(picker_open);
            let slices = Calls::<f32>::default();
            model.on_slice_changed(slices.sink());
            let swapped = Calls::<()>::default();
            let sink = swapped.sink();
            model.on_swap_views(move || sink(()));
            pump(0);

            let rail = find(&ui, AccessibleRole::Slider, "Slice position in percent");
            assert_ne!(rail.accessible_enabled(), Some(false), "{picker_open}");
            rail.invoke_accessible_increment_action();
            let mut swaps: Vec<ElementHandle> =
                ElementHandle::find_by_accessible_label(&ui, "Swap the views")
                    .filter(|e| e.accessible_role() == Some(AccessibleRole::Button))
                    .collect();
            assert_eq!(swaps.len(), 2, "{picker_open}");
            assert!(
                swaps.iter().all(|e| e.accessible_enabled() != Some(false)),
                "{picker_open}"
            );
            swaps.sort_by(|a, b| a.size().width.total_cmp(&b.size().width));
            let corner = swaps[1].absolute_position();
            click_at(&ui, corner.x + 20.0, corner.y + 60.0);
            pump(600);
            click(&swaps[0]);

            let told = slices.take();
            assert_eq!(told.len(), 1, "{picker_open}");
            assert!((told[0] - 0.51).abs() < 1e-4, "{told:?}");
            assert_eq!(swapped.take().len(), 2, "{picker_open}");
        }
    });
}

#[test]
fn the_picker_fields_are_named_by_their_hints() {
    on_ui_thread(|| {
        let ui = picker_unit();
        ui.global::<ColorPatternModel>().set_picker_c(55.2);
        pump(0);
        let field = find(&ui, AccessibleRole::TextInput, CHROMA);
        assert_eq!(field.accessible_value().as_deref(), Some("55"));
    });
}

#[test]
fn the_status_chip_and_the_notice_are_shown_on_the_stage() {
    on_ui_thread(|| {
        let ui = PatternStageUnit::new().expect("the unit is built");
        let model = ui.global::<ColorPatternModel>();
        model.set_render_engine("Path-Traced".into());
        let chip = ["Path-Traced, refining", "Path-Traced \u{b7} refining"];

        model.set_render_state(1);
        pump(0);
        for label in chip {
            assert!(exists(&ui, label), "{label}");
        }
        model.set_render_state(2);
        pump(0);
        assert!(exists(&ui, "Updating"));
        assert!(chip.iter().all(|label| !exists(&ui, label)));
        model.set_render_state(0);
        pump(0);
        assert!(!exists(&ui, "Updating"));
        assert!(chip.iter().all(|label| !exists(&ui, label)));

        model.set_render_notice("x".into());
        pump(0);
        assert!(exists(&ui, "x"));
    });
}

/// A sentence of the result with more lines than the box holds at its least height.
const LONG_RESULT: &str = "In the stone at 5.0 mm.\nClosest absorption,\n\u{394}E 3.2.\n\
                           Outside sRGB,\nso it is shown\nat its nearest color.";

/// The sentence of a running solve.
const WORKING: &str = "Working out the color in the stone.";

#[test]
fn the_pickers_result_fits_its_box() {
    assert!(wraps_at_words(
        "../../crates/pleochroma-ui-kit/ui/components/kit/wrap_text.slint",
        "note"
    ));
    on_ui_thread(|| {
        for (sentence, long) in [("Short.", false), (LONG_RESULT, true)] {
            let ui = picker_unit();
            ui.global::<ColorPatternModel>()
                .set_picker_result_text(sentence.into());
            pump(0);
            let text = find_id(&ui, "PatternPicker::result_text");
            let result = find_id(&ui, "PatternPicker::result_box");
            let use_color = find(&ui, AccessibleRole::Button, "Use Color");
            let picker = find_id(&ui, "PatternPickerUnit::picker");
            let bottom = |e: &ElementHandle| e.absolute_position().y + e.size().height;

            assert_eq!(result.accessible_label().as_deref(), Some(sentence));
            let height = result.size().height;
            if long {
                assert!(height > 60.0, "{height}");
                assert!((height - text.size().height - 16.0).abs() < 0.01, "{height}");
                let above = text.absolute_position().y - result.absolute_position().y;
                assert!(above >= 7.99 && bottom(&result) - bottom(&text) >= 7.99);
                assert!(bottom(&result) <= use_color.absolute_position().y);
                assert!(bottom(&use_color) <= bottom(&picker));
            } else {
                assert!((height - 60.0).abs() < 0.01, "{height}");
            }
        }
    });
}

#[test]
fn the_picker_says_once_that_it_works() {
    on_ui_thread(|| {
        let problem = "Type a number for L.";
        let rows = [
            ("", true, WORKING, WORKING),
            (problem, false, RESULT, problem),
            (problem, true, WORKING, problem),
            ("", false, RESULT, RESULT),
        ];
        for (refusal, solving, result, shown) in rows {
            let ui = picker_unit();
            let model = ui.global::<ColorPatternModel>();
            model.set_picker_result_text(result.into());
            model.set_picker_problem(refusal.into());
            model.set_picker_solving(solving);
            pump(0);
            assert!(exists(&ui, shown), "{shown}");
            assert!(!exists(&ui, "Solving..."), "{shown}");
            let use_color = find(&ui, AccessibleRole::Button, "Use Color");
            let enabled = use_color.accessible_enabled() != Some(false);
            assert_eq!(enabled, refusal.is_empty(), "{shown}");
            if !refusal.is_empty() {
                assert_eq!(use_color.accessible_description().as_deref(), Some(refusal));
            }
        }
    });
}

/// [`picker_unit`] that answers `picker_lch_changed` as Rust does and logs it.
fn answering_picker() -> (PatternPickerUnit, Calls<(f32, f32, f32)>) {
    let ui = picker_unit();
    let calls = Calls::<(f32, f32, f32)>::default();
    let sink = calls.sink();
    let weak = ui.as_weak();
    ui.global::<ColorPatternModel>()
        .on_picker_lch_changed(move |l, c, h| {
            sink((l, c, h));
            if let Some(ui) = weak.upgrade() {
                let model = ui.global::<ColorPatternModel>();
                model.set_picker_l(l);
                model.set_picker_c(c);
                model.set_picker_h(h);
            }
        });
    (ui, calls)
}

/// Lightness, chroma and hue of the picker.
fn lch(ui: &PatternPickerUnit) -> [f32; 3] {
    let model = ui.global::<ColorPatternModel>();
    [model.get_picker_l(), model.get_picker_c(), model.get_picker_h()]
}

fn close_to(found: [f32; 3], wanted: [f32; 3]) -> bool {
    found
        .into_iter()
        .zip(wanted)
        .all(|(a, b)| (a - b).abs() < 1e-3)
}

/// What a screen reader does to a slider.
#[derive(Debug, Clone, Copy)]
enum Act {
    Up,
    Down,
    Set(&'static str),
}

#[test]
fn the_picker_can_be_worked_through_its_accessible_actions() {
    use Act::{Down, Set, Up};
    on_ui_thread(|| {
        // The sliders: label, place in (L, C, H), range and step, and the shown value.
        let sliders = [
            ("Chroma", 1, [0.0_f32, 150.0, 2.0], "55"),
            ("Lightness", 0, [0.0, 100.0, 2.0], "45"),
            ("Hue in Degrees", 2, [0.0, 360.0, 5.0], "20"),
        ];
        for (label, _, [min, max, step], value) in sliders {
            let ui = picker_unit();
            let slider = find(&ui, AccessibleRole::Slider, label);
            assert_eq!(slider.accessible_value().as_deref(), Some(value), "{label}");
            assert_eq!(slider.accessible_value_minimum(), Some(min), "{label}");
            assert_eq!(slider.accessible_value_maximum(), Some(max), "{label}");
            assert_eq!(slider.accessible_value_step(), Some(step), "{label}");
        }

        // Slider, the value it starts at, the action and the value it asks for.
        let rows: [(usize, f32, Act, Option<f32>); 21] = [
            (0, 55.0, Up, Some(57.0)),
            (0, 55.0, Down, Some(53.0)),
            (0, 149.0, Up, Some(150.0)),
            (0, 150.0, Up, Some(150.0)),
            (0, 1.0, Down, Some(0.0)),
            (0, 55.0, Set("80"), Some(80.0)),
            (0, 55.0, Set("200"), Some(150.0)),
            (0, 55.0, Set("-5"), Some(0.0)),
            (0, 55.0, Set("abc"), None),
            (1, 45.0, Up, Some(47.0)),
            (1, 45.0, Down, Some(43.0)),
            (1, 99.0, Up, Some(100.0)),
            (1, 1.0, Down, Some(0.0)),
            (1, 45.0, Set("60"), Some(60.0)),
            (1, 45.0, Set("abc"), None),
            (2, 20.0, Up, Some(25.0)),
            (2, 20.0, Down, Some(15.0)),
            (2, 358.0, Up, Some(3.0)),
            (2, 2.0, Down, Some(357.0)),
            (2, 20.0, Set("400"), Some(40.0)),
            (2, 20.0, Set("abc"), None),
        ];
        for (at, start, act, asked) in rows {
            let (label, place, ..) = sliders[at];
            let (ui, calls) = answering_picker();
            let model = ui.global::<ColorPatternModel>();
            match place {
                0 => model.set_picker_l(start),
                1 => model.set_picker_c(start),
                _ => model.set_picker_h(start),
            }
            pump(0);
            let mut wanted = lch(&ui);
            let slider = find(&ui, AccessibleRole::Slider, label);
            match act {
                Up => slider.invoke_accessible_increment_action(),
                Down => slider.invoke_accessible_decrement_action(),
                Set(text) => slider.set_accessible_value(text),
            }
            pump(0);
            let told = calls.take();
            assert_eq!(told.len(), usize::from(asked.is_some()), "{label} {start} {act:?}");
            if let Some(value) = asked {
                wanted[place] = value;
            }
            assert!(close_to(lch(&ui), wanted), "{label} {start} {act:?}: {:?}", lch(&ui));
        }
    });
}

#[test]
fn the_keys_of_the_picker_share_the_clamp() {
    on_ui_thread(|| {
        let plane = [
            ("Right", [45.0, 57.0, 20.0]),
            ("Shift+Right", [45.0, 65.0, 20.0]),
            ("Left", [45.0, 53.0, 20.0]),
            ("Shift+Left", [45.0, 45.0, 20.0]),
            ("Up", [47.0, 55.0, 20.0]),
            ("Shift+Up", [55.0, 55.0, 20.0]),
            ("Down", [43.0, 55.0, 20.0]),
            ("Shift+Down", [35.0, 55.0, 20.0]),
        ];
        for (chord, wanted) in plane {
            let (ui, calls) = answering_picker();
            keys(&ui, chord);
            assert_eq!(calls.take().len(), 1, "{chord}");
            assert!(close_to(lch(&ui), wanted), "{chord}: {:?}", lch(&ui));
        }
        for (chord, hue) in [("Left", 15.0), ("Right", 25.0)] {
            let (ui, calls) = answering_picker();
            keys(&ui, "Tab");
            keys(&ui, chord);
            assert_eq!(calls.take().len(), 1, "{chord}");
            assert!(close_to(lch(&ui), [45.0, 55.0, hue]), "{chord}: {:?}", lch(&ui));
        }

        for (tab, chord) in [(false, "A"), (true, "Up")] {
            let (ui, calls) = answering_picker();
            let passed = Calls::<SharedString>::default();
            ui.on_window_key(passed.sink());
            if tab {
                keys(&ui, "Tab");
            }
            keys(&ui, chord);
            assert!(calls.take().is_empty(), "{chord}");
            assert!(!passed.take().is_empty(), "{chord} is passed on");
        }

        let (ui, _calls) = answering_picker();
        ui.global::<ColorPatternModel>().set_picker_c(145.0);
        pump(0);
        keys(&ui, "Shift+Right");
        assert!(close_to(lch(&ui), [45.0, 150.0, 20.0]), "{:?}", lch(&ui));
        let (ui, _calls) = answering_picker();
        ui.global::<ColorPatternModel>().set_picker_l(5.0);
        pump(0);
        keys(&ui, "Shift+Down");
        assert!(close_to(lch(&ui), [0.0, 55.0, 20.0]), "{:?}", lch(&ui));
    });
}

#[test]
fn tilt_and_turn_show_with_the_custom_axis() {
    on_ui_thread(|| {
        let rows = [
            (false, 0, false, 44.0_f32),
            (false, 3, true, 80.0),
            (true, 0, false, 80.0),
            (true, 3, true, 80.0),
        ];
        for (advanced, axis, sliders, height) in rows {
            let ui = PatternStageUnit::new().expect("the unit is built");
            let model = ui.global::<ColorPatternModel>();
            let labels: Vec<SharedString> =
                ["Table Normal", "Across", "Across Turned", "Custom", "Follows Crystal Axis"]
                    .map(SharedString::from)
                    .to_vec();
            model.set_axis_options(ModelRc::new(VecModel::from(labels)));
            model.set_show_advanced(advanced);
            model.set_axis_index(axis);
            let told = Calls::<(f32, f32)>::default();
            let sink = told.sink();
            model.on_tilt_turn_changed(move |tilt, turn| sink((tilt, turn)));
            pump(0);

            let toolbar = find_id(&ui, "PatternStage::toolbar");
            assert!((toolbar.size().height - height).abs() < 0.01, "{advanced} {axis}");
            assert_eq!(exists(&ui, "Axis tilt"), sliders, "{advanced} {axis}");
            assert_eq!(
                exists(&ui, "Tilt and turn change with the Custom axis."),
                advanced && axis != 3,
                "{advanced} {axis}"
            );
            if !advanced && sliders {
                find(&ui, AccessibleRole::Slider, "Axis tilt").invoke_accessible_increment_action();
                pump(0);
                assert_eq!(told.take(), [(1.0, 0.0)]);
            }
        }
    });
}

#[test]
fn a_swatch_without_a_color_is_empty() {
    on_ui_thread(|| {
        let ui = PatternPickerUnit::new().expect("the unit is built");
        let model = ui.global::<ColorPatternModel>();
        for (contrast, gray) in [(false, 0x88), (true, 0xb0)] {
            ui.set_contrast(contrast);
            pump(0);
            let wanted = Color::from_rgb_u8(gray, gray, gray);
            let found = [
                model.get_header_along(),
                model.get_header_across(),
                model.get_picker_result_from(),
                model.get_picker_result_to(),
                ui.get_empty(),
            ];
            assert_eq!(found, [wanted; 5], "{contrast}");
        }
    });
}

#[test]
fn a_new_size_is_told() {
    on_ui_thread(|| {
        let ui = PatternStageUnit::new().expect("the unit is built");
        let model = ui.global::<ColorPatternModel>();
        let calls = Calls::<()>::default();
        let sink = calls.sink();
        model.on_stage_resized(move || sink(()));
        model.set_inset_image(Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::new(
            10, 10,
        )));
        pump(0);
        calls.clear();

        pleochroma_cut_ui_units::resize!(ui, 900.0, 700.0);
        pump(0);
        assert_ne!(calls.take(), [] as [(); 0]);
        assert!((model.get_preview_area_width() - 900.0).abs() < 0.5);
        pump(2000);
        assert!(calls.take().is_empty(), "nothing polls");

        model.set_narrow(true);
        pump(0);
        assert!(!calls.take().is_empty(), "the inset got smaller");
    });
}
