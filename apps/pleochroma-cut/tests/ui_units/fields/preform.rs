//! The Preform tab: what counts as changed, the typed girdle offset, what Apply sends and what
//! the section picture shows.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, EditorModel, PreferencesModel, PreformDrawingModel, PreformTabUnit,
    SliderModel, SliderSpec, click, exists, find, on_ui_thread, pump,
};
use slint::{
    ComponentHandle, LogicalPosition,
    platform::{PointerEventButton, WindowEvent},
};

const OFFSET: &str = "Girdle Y-Offset (mm)";
const HALF_WIDTH: &str = "Half-Width (Model Units, Girdle Half-Width = 1)";
const APPLY: &str = "Apply Preform, changes not applied yet";

/// What `commit_preform` got.
type Commit = (i32, String, String, String, String);

const RATIO: &str = "Length / Width (Ratio)";
const DEPTH: &str = "Depth (Model Units, Girdle Half-Width = 1)";
const BADGE: &str = "Changed - not applied";
const SECTION: &str = "Preform section";
const CAPTION: &str = "Schematic view. The girdle offset is listed separately.";
const WAITING_CAPTION: &str = "The drawing comes back when the sizes are applied.";

/// The Advanced tab on a block of 1.2, 1 and 1.5 with an offset of 0.3 mm, nothing typed.
fn preform() -> PreformTabUnit {
    let ui = PreformTabUnit::new().expect("the unit is built");
    ui.global::<PreferencesModel>().set_simple_mode(false);
    let sliders = ui.global::<SliderModel>();
    sliders.on_preform_spec(|_, text, _, _| SliderSpec {
        visible: true,
        usable: true,
        value: text.parse().unwrap_or(0.0),
        minimum: 0.0,
        maximum: 5.0,
        step: 0.05,
        fine_step: 0.01,
        ..SliderSpec::default()
    });
    // At most two decimals, so a step down gives the text the step up started from.
    sliders.on_preform_text(|value| {
        format!("{}", (f64::from(value) * 100.0).round() / 100.0).into()
    });
    let model = ui.global::<EditorModel>();
    model.set_applied_preform_shape(0);
    model.set_applied_preform_half_width("1.2".into());
    model.set_applied_preform_ratio("1".into());
    model.set_applied_preform_depth("1.5".into());
    model.set_applied_preform_y("0.3".into());
    model.set_preform_shape_index(0);
    model.set_preform_half_width("1.2".into());
    model.set_preform_length_over_width("1".into());
    model.set_preform_depth("1.5".into());
    model.set_preform_y_offset_mm("0.3".into());
    let drawing = ui.global::<PreformDrawingModel>();
    drawing.set_half_width("1.2".into());
    drawing.set_depth("1.5".into());
    drawing.set_girdle("0.3 mm".into());
    pump(0);
    ui
}

/// [`preform`] with a depth of 1.2 and an offset of 0.5 mm.
fn unit() -> PreformTabUnit {
    let ui = preform();
    ui.global::<SliderModel>()
        .on_preform_text(|value| format!("{value:.2}").into());
    let model = ui.global::<EditorModel>();
    model.set_applied_preform_depth("1.2".into());
    model.set_applied_preform_y("0.5".into());
    model.set_preform_depth("1.2".into());
    model.set_preform_y_offset_mm("0.5".into());
    pump(0);
    ui
}

/// Types `text` over what the field called `label` holds.
fn type_over(ui: &PreformTabUnit, label: &str, text: &str) {
    find(ui, AccessibleRole::TextInput, label).set_accessible_value(text);
    pump(0);
}

/// A click that no later one can join into a double click.
fn press(ui: &PreformTabUnit, label: &str) {
    pump(600);
    click(&find(ui, AccessibleRole::Button, label));
}

fn differs(ui: &PreformTabUnit) -> (bool, bool) {
    let model = ui.global::<EditorModel>();
    (
        model.invoke_preform_geometry_differs(),
        model.invoke_preform_differs(),
    )
}

fn the_two_functions_name_what_differs(ui: &PreformTabUnit) {
    let model = ui.global::<EditorModel>();
    assert_eq!(differs(ui), (false, false));

    model.set_preform_shape_index(1);
    assert_eq!(differs(ui), (true, true), "shape");
    model.set_preform_shape_index(0);
    model.set_preform_half_width("1.9".into());
    assert_eq!(differs(ui), (true, true), "half-width");
    model.set_preform_half_width("1.2".into());
    model.set_preform_length_over_width("2".into());
    assert_eq!(differs(ui), (true, true), "ratio");
    model.set_preform_length_over_width("1".into());
    model.set_preform_depth("1.3".into());
    assert_eq!(differs(ui), (true, true), "depth");
    model.set_preform_depth("1.2".into());
    model.set_preform_y_typed(true);
    assert_eq!(differs(ui), (false, true), "offset");
    model.set_preform_y_typed(false);
}

fn typing_marks_the_offset(ui: &PreformTabUnit) {
    let model = ui.global::<EditorModel>();
    type_over(ui, OFFSET, "0.7");
    assert!(model.get_preform_y_typed());
    type_over(ui, OFFSET, "0.5");
    assert!(!model.get_preform_y_typed());
    // Without a scale the mirror and the untouched field are blank.
    model.set_applied_preform_y("".into());
    model.set_preform_y_offset_mm("".into());
    pump(0);
    type_over(ui, OFFSET, "0.5");
    assert!(model.get_preform_y_typed());
    assert!(model.get_preform_edit_pending());
}

fn a_cancelled_drag_puts_the_offset_back(ui: &PreformTabUnit) {
    let model = ui.global::<EditorModel>();
    model.set_applied_preform_y("0.5".into());
    model.set_preform_y_typed(false);
    pump(600);
    let slider = find(ui, AccessibleRole::Slider, "Girdle Y-Offset");
    let (at, size) = (slider.absolute_position(), slider.size());
    let position = LogicalPosition::new(size.width.mul_add(0.75, at.x), at.y + size.height / 2.0);
    let button = PointerEventButton::Left;
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    ui.window()
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    pump(0);
    assert_ne!(model.get_preform_y_offset_mm().as_str(), "0.5");
    assert!(model.get_preform_y_typed());

    ui.window().dispatch_event(WindowEvent::PointerExited);
    ui.window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
    pump(0);
    assert_eq!(model.get_preform_y_offset_mm().as_str(), "0.5");
    assert!(!model.get_preform_y_typed());
}

fn revert_puts_every_field_back(ui: &PreformTabUnit) {
    let model = ui.global::<EditorModel>();
    type_over(ui, HALF_WIDTH, "1.9");
    type_over(ui, OFFSET, "0.7");
    press(ui, "Revert");
    assert_eq!(differs(ui), (false, false));
    assert_eq!(model.get_preform_y_offset_mm().as_str(), "0.5");
    assert!(!model.get_preform_y_typed());
    assert!(!model.get_preform_edit_pending());
}

/// Records every `commit_preform`, and answers that it was applied.
fn record_commits(ui: &PreformTabUnit) -> Calls<Commit> {
    let commits: Calls<Commit> = Calls::default();
    let sink = commits.sink();
    ui.global::<EditorModel>()
        .on_commit_preform(move |shape, width, ratio, depth, offset| {
            sink((
                shape,
                width.to_string(),
                ratio.to_string(),
                depth.to_string(),
                offset.to_string(),
            ));
            true
        });
    commits
}

fn apply_sends_only_what_was_typed(ui: &PreformTabUnit) {
    let commits = record_commits(ui);
    let commit = |shape, width: &str, offset: &str| {
        (
            shape,
            width.to_owned(),
            "1".to_owned(),
            "1.2".to_owned(),
            offset.to_owned(),
        )
    };
    type_over(ui, HALF_WIDTH, "1.9");
    press(ui, APPLY);
    assert_eq!(commits.take(), [commit(0, "1.9", "")]);

    press(ui, "Revert");
    type_over(ui, OFFSET, "");
    press(ui, APPLY);
    assert_eq!(commits.take(), [commit(-1, "1.2", "0")]);
}

/// The flag, the badge and the two buttons all say whether something waits.
fn shows_draft(ui: &PreformTabUnit, waiting: bool, row: &str) {
    pump(0);
    let model = ui.global::<EditorModel>();
    assert_eq!(model.get_preform_edit_pending(), waiting, "{row}");
    assert_eq!(exists(ui, BADGE), waiting, "{row}");
    let apply = if waiting { APPLY } else { "Apply Preform" };
    for label in [apply, "Revert"] {
        assert_eq!(
            find(ui, AccessibleRole::Button, label).accessible_enabled(),
            Some(waiting),
            "{row}: {label}"
        );
    }
}

/// A click on a shape tile.
fn pick(ui: &PreformTabUnit, shape: &str) {
    pump(600);
    click(&find(ui, AccessibleRole::RadioButton, shape));
}

/// Presses the slider called `label` and pulls 20 px, without letting go.
fn pull_slider(ui: &PreformTabUnit, label: &str) -> LogicalPosition {
    pump(600);
    let slider = find(ui, AccessibleRole::Slider, label);
    let (at, size) = (slider.absolute_position(), slider.size());
    let position = LogicalPosition::new(size.width.mul_add(0.75, at.x), at.y + size.height / 2.0);
    let button = PointerEventButton::Left;
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    ui.window()
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    pump(0);
    let to = LogicalPosition::new(position.x + 20.0, position.y);
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position: to });
    pump(0);
    to
}

fn release(ui: &PreformTabUnit, position: LogicalPosition) {
    let button = PointerEventButton::Left;
    ui.window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
    pump(0);
}

#[test]
fn typing_the_old_size_back_ends_the_draft() {
    on_ui_thread(|| {
        let ui = preform();
        let model = ui.global::<EditorModel>();
        for (label, changed, back) in [
            (HALF_WIDTH, "1.25", "1.2"),
            (RATIO, "1.1", "1"),
            (DEPTH, "1.6", "1.5"),
            (OFFSET, "0.4", "0.3"),
        ] {
            type_over(&ui, label, changed);
            shows_draft(&ui, true, label);
            type_over(&ui, label, back);
            shows_draft(&ui, false, label);
        }

        find(&ui, AccessibleRole::Slider, "Half-Width").invoke_accessible_increment_action();
        shows_draft(&ui, true, "slider up");
        assert_eq!(model.get_preform_half_width().as_str(), "1.25");
        find(&ui, AccessibleRole::Slider, "Half-Width").invoke_accessible_decrement_action();
        shows_draft(&ui, false, "slider down");
        assert_eq!(model.get_preform_half_width().as_str(), "1.2");

        pick(&ui, "Cylinder");
        shows_draft(&ui, true, "another shape");
        for row in ["the shape back", "the same shape"] {
            pick(&ui, "Block");
            shows_draft(&ui, false, row);
            assert_eq!(model.get_preform_shape_index(), 0, "{row}");
        }
    });
}

#[test]
fn a_number_written_another_way_waits_for_apply() {
    on_ui_thread(|| {
        let ui = preform();
        type_over(&ui, HALF_WIDTH, "1.20");
        shows_draft(&ui, true, "1.20 over 1.2");

        // Without a scale a touched offset counts as typed until Revert.
        let ui = preform();
        let model = ui.global::<EditorModel>();
        model.set_applied_preform_y("".into());
        model.set_preform_y_offset_mm("".into());
        pump(0);
        type_over(&ui, OFFSET, "0.3");
        shows_draft(&ui, true, "typed without a scale");
        type_over(&ui, OFFSET, "");
        shows_draft(&ui, true, "deleted again");
        press(&ui, "Revert");
        shows_draft(&ui, false, "Revert");
        assert_eq!(model.get_preform_y_offset_mm().as_str(), "");
    });
}

#[test]
fn a_cancelled_drag_brings_the_state_back() {
    on_ui_thread(|| {
        for (typed, waiting) in [(None, false), (Some("1.3"), true)] {
            let ui = preform();
            let model = ui.global::<EditorModel>();
            if let Some(typed) = typed {
                type_over(&ui, HALF_WIDTH, typed);
            }
            let position = pull_slider(&ui, "Depth");
            assert_ne!(model.get_preform_depth().as_str(), "1.5");

            ui.window().dispatch_event(WindowEvent::PointerExited);
            release(&ui, position);
            assert_eq!(model.get_preform_depth().as_str(), "1.5");
            shows_draft(&ui, waiting, "after the cancel");
        }
    });
}

#[test]
fn a_locked_tab_applies_nothing() {
    on_ui_thread(|| {
        let ui = preform();
        let commits = record_commits(&ui);
        let commit = |shape, width: &str, offset: &str| {
            (
                shape,
                width.to_owned(),
                "1".to_owned(),
                "1.5".to_owned(),
                offset.to_owned(),
            )
        };
        type_over(&ui, HALF_WIDTH, "1.25");
        press(&ui, APPLY);
        assert_eq!(commits.take(), [commit(0, "1.25", "")]);

        ui.set_unlocked(false);
        pump(600);
        let apply = find(&ui, AccessibleRole::Button, APPLY);
        assert_eq!(apply.accessible_enabled(), Some(false));
        click(&apply);
        assert_eq!(commits.take(), []);

        ui.set_unlocked(true);
        press(&ui, "Revert");
        type_over(&ui, OFFSET, "0.4");
        press(&ui, APPLY);
        assert_eq!(commits.take(), [commit(-1, "1.2", "0.4")]);
    });
}

/// The height on screen of every row a draft could move.
fn row_positions(ui: &PreformTabUnit) -> Vec<f32> {
    [
        (AccessibleRole::TextInput, HALF_WIDTH),
        (AccessibleRole::TextInput, RATIO),
        (AccessibleRole::TextInput, DEPTH),
        (AccessibleRole::TextInput, OFFSET),
        (AccessibleRole::Slider, "Half-Width"),
        (AccessibleRole::Button, "Revert"),
        (AccessibleRole::Image, SECTION),
    ]
    .into_iter()
    .map(|(role, label)| find(ui, role, label).absolute_position().y)
    .collect()
}

#[test]
fn the_size_rows_stay_in_place_while_a_size_is_typed() {
    on_ui_thread(|| {
        let ui = preform();
        let clean = row_positions(&ui);
        let unmoved = |moment: &str| {
            pump(0);
            assert_eq!(row_positions(&ui), clean, "{moment}");
            let section = find(&ui, AccessibleRole::Image, SECTION);
            assert!((section.size().height - 170.0).abs() < 0.5, "{moment}");
        };
        unmoved("clean");
        type_over(&ui, HALF_WIDTH, "1.3");
        unmoved("typed");
        press(&ui, "Revert");
        unmoved("reverted");
        let position = pull_slider(&ui, "Half-Width");
        assert!(ui.global::<EditorModel>().get_preform_edit_pending());
        unmoved("dragging");
        release(&ui, position);
    });
}

fn description(ui: &PreformTabUnit) -> String {
    find(ui, AccessibleRole::Image, SECTION)
        .accessible_description()
        .unwrap_or_default()
        .to_string()
}

#[test]
fn the_picture_says_not_applied_and_shows_no_number() {
    on_ui_thread(|| {
        let ui = preform();
        assert!(exists(&ui, CAPTION));
        assert!(exists(&ui, "SECTION"));
        assert!(description(&ui).starts_with("Half-width 1.2"));
        type_over(&ui, HALF_WIDTH, "1.3");
        assert!(exists(&ui, WAITING_CAPTION));
        assert!(exists(&ui, "Not applied yet"));
        assert!(exists(&ui, "SECTION"));
        assert_eq!(description(&ui), "Not applied yet.");

        // A planned piece has no frame, and picking a tile over it moves nothing.
        let ui = preform();
        let model = ui.global::<EditorModel>();
        model.set_applied_preform_shape(2);
        model.set_preform_shape_index(2);
        pump(0);
        let places = || {
            (
                find(&ui, AccessibleRole::RadioButton, "Cylinder")
                    .absolute_position()
                    .y,
                find(&ui, AccessibleRole::TextInput, DEPTH)
                    .absolute_position()
                    .y,
            )
        };
        let no_frame = || {
            for label in [CAPTION, WAITING_CAPTION, SECTION] {
                assert!(!exists(&ui, label), "{label}");
            }
        };
        let before = places();
        no_frame();
        pick(&ui, "Block");
        assert!(model.get_preform_edit_pending());
        no_frame();
        assert_eq!(places(), before);
    });
}

#[test]
fn the_picture_shows_the_applied_values_shortly() {
    on_ui_thread(|| {
        let ui = preform();
        let model = ui.global::<EditorModel>();
        let drawing = ui.global::<PreformDrawingModel>();
        drawing.set_half_width("1.23".into());
        model.set_applied_preform_half_width("1.234567".into());
        pump(0);
        assert_eq!(
            description(&ui),
            "Half-width 1.23, depth 1.5, girdle offset 0.3 mm"
        );
        for text in ["girdle\n0.3 mm", "depth\n1.5", "half-width 1.23"] {
            assert!(exists(&ui, text), "{text}");
        }

        drawing.set_girdle("not known".into());
        pump(0);
        assert_eq!(
            description(&ui),
            "Half-width 1.23, depth 1.5, girdle offset not known"
        );

        model.set_preform_half_width_mm_text("4.01 mm".into());
        pump(0);
        assert!(exists(&ui, "half-width 1.23 \u{b7} 4.01 mm"));
        assert_eq!(
            find(&ui, AccessibleRole::TextInput, HALF_WIDTH).accessible_value(),
            Some(model.get_preform_half_width())
        );
    });
}

#[test]
fn a_typed_size_hides_the_millimeters_until_revert() {
    on_ui_thread(|| {
        let ui = preform();
        let model = ui.global::<EditorModel>();
        model.set_preform_half_width_mm_text("4.69 mm".into());
        model.set_preform_depth_mm_text("5.63 mm".into());
        pump(0);
        let shown = || ["4.69 mm", "5.63 mm", CAPTION].map(|label| exists(&ui, label));
        assert_eq!(shown(), [true; 3]);

        for (label, typed) in [(HALF_WIDTH, "1.25+0.1"), (DEPTH, "1.2"), (OFFSET, "0.4")] {
            type_over(&ui, label, typed);
            assert_eq!(shown(), [false; 3], "{label} typed");
            press(&ui, "Revert");
            pump(600);
            assert_eq!(shown(), [true; 3], "{label} reverted");
        }
    });
}

#[test]
fn the_preform_tab_knows_what_the_cutter_typed() {
    on_ui_thread(|| {
        let ui = unit();
        the_two_functions_name_what_differs(&ui);
        typing_marks_the_offset(&ui);
        a_cancelled_drag_puts_the_offset_back(&ui);
        revert_puts_every_field_back(&ui);
        apply_sends_only_what_was_typed(&ui);
    });
}
