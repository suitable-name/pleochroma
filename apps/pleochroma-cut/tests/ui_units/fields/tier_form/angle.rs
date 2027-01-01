//! The angle of the Tier form (when it applies) and the finish controls of a saved tier.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, EditorModel, ElementHandle, PreferencesModel, SliderModel, SliderSpec,
    click, exists, find, on_ui_thread, pump,
};
use slint::{ComponentHandle, LogicalPosition, platform::PointerEventButton};

use crate::tier_bench::TierBench;

/// Gives the inspector the height of the view, so the whole form is on screen.
fn tall(bench: &TierBench) {
    bench.ui.global::<EditorModel>().set_inspector_height(1200.0);
    pump(0);
}

/// A bench whose Angle field has a slider for a crown angle.
fn bench_with_slider() -> TierBench {
    let bench = TierBench::new();
    let sliders = bench.ui.global::<SliderModel>();
    // The slider follows the text of the Angle field, as in the program: a release sends the
    // value the field has by then.
    sliders.on_angle_spec(|_, angle, _, _| SliderSpec {
        visible: true,
        usable: true,
        side: "Crown".into(),
        value: angle.parse().unwrap_or(35.0),
        minimum: 0.0,
        maximum: 90.0,
        step: 0.05,
        fine_step: 0.01,
        ..Default::default()
    });
    sliders.on_angle_text(|value, _| format!("{value}").into());
    tall(&bench);
    bench
}

fn slider(bench: &TierBench) -> ElementHandle {
    find(&bench.ui, AccessibleRole::Slider, "Crown Angle")
}

/// What the Angle field and its slider say.
fn tooltips(bench: &TierBench) -> (String, String) {
    (
        bench
            .angle_field()
            .accessible_description()
            .unwrap_or_default()
            .to_string(),
        slider(bench)
            .accessible_description()
            .unwrap_or_default()
            .to_string(),
    )
}

#[test]
fn the_angle_tooltips_say_when_the_angle_applies() {
    on_ui_thread(|| {
        let bench = bench_with_slider();
        bench.pick(2);
        let saved = "It applies when you press Enter or leave\nthe field, or let go of the slider.";
        let (field, hint) = tooltips(&bench);
        let end = format!("dragging it fills the field in. {saved} See the glossary.");
        assert!(field.ends_with(&end), "{field}");
        let end = format!("the slider follows it. {saved}");
        assert!(hint.ends_with(&end), "{hint}");
        assert!(!field.contains("Add This Tier") && !hint.contains("Add This Tier"));

        bench.press(AccessibleRole::Button, "+ Add Tier");
        let new = "The new tier gets it when you press\nAdd This Tier.";
        let (field, hint) = tooltips(&bench);
        assert!(field.ends_with(&format!("{new} See the glossary.")), "{field}");
        assert!(hint.ends_with(new), "{hint}");
        assert!(!field.contains("let go of the slider") && !hint.contains("let go of the slider"));
    });
}

/// Drags the slider 40 px to the right.
fn drag(bench: &TierBench) {
    let slider = slider(bench);
    let (at, size) = (slider.absolute_position(), slider.size());
    let target = LogicalPosition::new(at.x + size.width / 2.0 + 40.0, at.y + size.height / 2.0);
    slider.mock_drag(target, PointerEventButton::Left);
    pump(600);
}

#[test]
fn the_slider_applies_to_a_saved_tier_only() {
    on_ui_thread(|| {
        let bench = bench_with_slider();
        bench.pick(2);
        drag(&bench);
        let typed = bench.angle_field().accessible_value().unwrap_or_default();
        assert_eq!(bench.saved.take(), [(2, typed.to_string())]);

        bench.press(AccessibleRole::Button, "+ Add Tier");
        drag(&bench);
        assert_eq!(bench.saved.take(), [] as [(i32, String); 0]);
        assert_eq!(bench.rows(), 5);
        let typed = bench.angle_field().accessible_value().unwrap_or_default();
        assert_ne!(typed, "0.0");

        bench.press(AccessibleRole::Button, "Add This Tier");
        assert_eq!(bench.saved.take(), [(-1, typed.to_string())]);
        assert_eq!(bench.rows(), 6);
    });
}

const NOTE: &str = "Some advanced settings are in use. Switch to Advanced to see them.";

/// Which of the two finish segments is checked.
fn checked(bench: &TierBench) -> [Option<bool>; 2] {
    ["Polished Tier", "Frosted Tier"].map(|label| {
        find(&bench.ui, AccessibleRole::RadioButton, label).accessible_checked()
    })
}

#[test]
fn the_simple_tier_form_tells_of_a_ground_finish() {
    on_ui_thread(|| {
        let bench = TierBench::new();
        tall(&bench);
        bench.pick(2);
        let preferences = bench.ui.global::<PreferencesModel>();
        preferences.set_simple_mode(true);
        let model = bench.ui.global::<EditorModel>();
        model.set_selected_tier_hides_values(true);
        pump(0);

        for (finish, note, lit) in [
            (0, "", [Some(true), Some(false)]),
            (1, "", [Some(false), Some(true)]),
            (2, "ground!", [Some(false), Some(false)]),
        ] {
            model.set_selected_tier_finish(finish);
            model.set_selected_tier_ground_note(note.into());
            pump(0);
            assert_eq!(checked(&bench), lit, "{finish}");
            assert_eq!(exists(&bench.ui, "ground!"), finish == 2, "{finish}");
        }
        assert!(exists(&bench.ui, NOTE), "Simple, a selected saved tier");

        let asked = Calls::<(i32, bool)>::default();
        let sink = asked.sink();
        model.on_set_tier_frosted(move |tier, frosted| sink((tier, frosted)));
        click(&find(&bench.ui, AccessibleRole::RadioButton, "Polished Tier"));
        pump(600);
        assert_eq!(asked.take(), [(2, false)]);

        preferences.set_simple_mode(false);
        pump(0);
        assert!(!exists(&bench.ui, NOTE), "Advanced");
        preferences.set_simple_mode(true);

        bench.press(AccessibleRole::Button, "+ Add Tier");
        assert!(!exists(&bench.ui, NOTE), "a new tier");

        bench.pick(2);
        assert!(exists(&bench.ui, NOTE));
        bench.type_angle("95");
        bench.pick(0);
        assert!(!exists(&bench.ui, NOTE), "the table is on another tier");
    });
}
