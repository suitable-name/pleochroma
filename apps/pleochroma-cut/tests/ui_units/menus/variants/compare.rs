//! The card that compares two designs.

use super::*;

/// One state of the comparison and whether its two buttons take a press.
struct Comparison {
    choices: &'static [&'static str],
    first: i32,
    second: i32,
    busy: bool,
    simple: bool,
    usable: bool,
}

/// The card compares two different designs of an open design that is not busy; "Compare Text"
/// is Advanced.
#[test]
fn the_compare_buttons_need_two_different_designs() {
    const TWO: &[&str] = &["Now", "steep"];
    const SAME: &str = "Choose two different designs to compare.";
    const NONE_YET: &str =
        "Save a variant first. Then you can compare it with the design as it is now.";
    const fn case(
        choices: &'static [&'static str],
        (first, second): (i32, i32),
        (busy, simple): (bool, bool),
        usable: bool,
    ) -> Comparison {
        Comparison {
            choices,
            first,
            second,
            busy,
            simple,
            usable,
        }
    }
    on_ui_thread(|| {
        let cases = [
            case(TWO, (0, 1), (false, false), true),
            case(TWO, (1, 1), (false, false), false),
            case(TWO, (-1, 1), (false, false), false),
            case(TWO, (0, -1), (false, false), false),
            case(&["Now"], (0, 0), (false, false), false),
            case(TWO, (0, 1), (true, false), false),
            case(TWO, (0, 1), (false, true), true),
        ];
        for (row, case) in cases.into_iter().enumerate() {
            let ui = VariantsSectionUnit::new().expect("the unit");
            ui.global::<EditorModel>().set_enabled(true);
            ui.global::<PreferencesModel>().set_simple_mode(case.simple);
            let model = ui.global::<VariantsModel>();
            model.set_design_open(true);
            model.set_busy(case.busy);
            let choices: Vec<SharedString> =
                case.choices.iter().copied().map(SharedString::from).collect();
            model.set_choices(ModelRc::new(VecModel::from(choices)));
            model.set_compare_first(case.first);
            model.set_compare_second(case.second);
            let calls = Calls::<&str>::default();
            let sink = calls.sink();
            model.on_compare_pictures(move || sink("pictures"));
            let sink = calls.sink();
            model.on_compare_text(move || sink("text"));
            pump(0);

            let pictures = button(&ui, "Compare Pictures");
            assert_eq!(pictures.accessible_enabled(), Some(case.usable), "row {row}");
            assert_eq!(exists(&ui, "Compare Text"), !case.simple, "row {row}");
            if !case.simple {
                let text = button(&ui, "Compare Text");
                assert_eq!(text.accessible_enabled(), Some(case.usable), "row {row}");
            }
            if row < 2 {
                click(&pictures);
                pump(600);
                click(&button(&ui, "Compare Text"));
                let expected: &[&str] = if row == 0 {
                    &["pictures", "text"]
                } else {
                    &[]
                };
                assert_eq!(calls.take(), expected, "row {row}");
            }
            assert_eq!(exists(&ui, SAME), row == 1, "row {row}");
            assert_eq!(exists(&ui, NONE_YET), row == 4, "row {row}");

            model.set_choices(ModelRc::new(VecModel::from(Vec::<SharedString>::new())));
            pump(0);
            assert!(!exists(&ui, "COMPARE TWO DESIGNS"), "row {row}");
        }
    });
}
