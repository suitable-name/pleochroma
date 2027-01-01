//! The Details window of the status strip: its warnings are whole, and it lists a message only
//! when there is one.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, DeepSolveTierRow, EditorModel, EditorStatusStripUnit, HelpModel,
    HelpTopics, click, exists, exists_id, find, find_id, keys, on_ui_thread, pump,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::wrapping::wraps_at_words;

const POPUP: &str = "ui/components/editor_log_popup.slint";

const HINT: &str = "Deep Solve needs this design's printed proportions. Enter the figures from \
                    its published source.";
const NOTHING: &str = "EditorLogPopup::nothing-text";
const DEEP_HELP: &str = "Help: Open the manual page on Deep Solve";

/// Gives the window one manufacturability warning about `tier`.
fn warn(ui: &EditorStatusStripUnit, line: &str, tier: i32) {
    let model = ui.global::<EditorModel>();
    model.set_manufacturability_warnings(ModelRc::new(VecModel::from(vec![SharedString::from(
        line,
    )])));
    model.set_manufacturability_warning_tiers(ModelRc::new(VecModel::from(vec![tier])));
}

fn open_details(ui: &EditorStatusStripUnit) {
    click(&find(ui, AccessibleRole::Button, "Details"));
    pump(600);
}

#[test]
fn the_material_suggestion_buttons_explain_the_decision() {
    on_ui_thread(|| {
        let ui = EditorStatusStripUnit::new().expect("the unit is built");
        ui.global::<EditorModel>()
            .set_material_suggestion_text("Set material to Quartz?".into());
        open_details(&ui);
        for (label, hint) in [
            (
                "Set Material",
                "Use the suggested material for this design. You can undo it.",
            ),
            ("No Thanks", "Ignore the suggested material."),
        ] {
            let button = find(&ui, AccessibleRole::Button, label);
            assert_eq!(button.accessible_description().as_deref(), Some(hint));
        }
    });
}

/// Opens Details on one warning, expects its text inside the body and its row as high as the
/// text, closes the window and returns the height of the text.
fn shown_height(ui: &EditorStatusStripUnit, line: &str, tier: i32) -> f32 {
    warn(ui, line, tier);
    pump(0);
    open_details(ui);
    let text = find_id(ui, "EditorLogPopup::warn-text");
    let body = find_id(ui, "EditorLogPopup::body");
    let row = find(ui, AccessibleRole::Button, line);
    let (left, width) = (text.absolute_position().x, text.size().width);
    let (body_left, body_width) = (body.absolute_position().x, body.size().width);
    assert!(left >= body_left - 0.5, "{left} begins before {body_left}");
    assert!(
        left + width <= body_left + body_width + 0.5,
        "{left} + {width} ends after {body_left} + {body_width}"
    );
    let height = text.size().height;
    assert!((row.size().height - height).abs() < 0.5);
    assert!(
        !exists(ui, &format!("- {line}")),
        "the words are read twice"
    );
    keys(ui, "Escape");
    pump(600);
    height
}

#[test]
fn a_warning_in_details_calls_show_tier_with_its_row() {
    const TIER: &str = "tier 3 (C1): small";
    const WHOLE: &str = "the stone is open";
    on_ui_thread(|| {
        let ui = EditorStatusStripUnit::new().expect("the status strip unit is built");
        let model = ui.global::<EditorModel>();
        model.set_manufacturability_warnings(ModelRc::new(VecModel::from(vec![
            SharedString::from(TIER),
            SharedString::from(WHOLE),
        ])));
        model.set_manufacturability_warning_tiers(ModelRc::new(VecModel::from(vec![2, -1])));
        let shown = Calls::<i32>::default();
        model.on_show_tier(shown.sink());
        pump(0);

        open_details(&ui);
        click(&find(&ui, AccessibleRole::Button, TIER));
        pump(600);
        assert_eq!(shown.take(), [2]);
        assert!(!exists(&ui, "Editor Details"));

        open_details(&ui);
        let line = find(&ui, AccessibleRole::Button, WHOLE);
        assert_eq!(line.accessible_enabled(), Some(false));
        click(&line);
        pump(600);
        assert_eq!(shown.take(), [] as [i32; 0]);
        assert!(exists(&ui, "Close Details"), "the window stays");
    });
}

#[test]
fn a_long_warning_is_whole_in_details() {
    on_ui_thread(|| {
        let ui = EditorStatusStripUnit::new().expect("the status strip unit is built");
        let short = shown_height(&ui, "short one", 0);
        let long = ["eight short words in each of four lines"; 4].join("\n");
        let whole = shown_height(&ui, &long, 1);
        assert!(whole >= 3.5 * short, "{whole} against {short}");
    });
    assert!(wraps_at_words(POPUP, "warn_text"));
}

/// Opens Details on a Deep Solve line, expects the "?" beside it inside the body and returns
/// after pressing it, with the topics it asked for and the height of the line.
fn press_deep_help(ui: &EditorStatusStripUnit, status: &str) -> (Vec<SharedString>, f32) {
    let calls = Calls::default();
    ui.global::<HelpModel>().on_open_topic(calls.sink());
    ui.global::<EditorModel>()
        .set_deep_solve_status(status.into());
    pump(0);
    open_details(ui);
    let button = find(ui, AccessibleRole::Button, DEEP_HELP);
    let body = find_id(ui, "EditorLogPopup::body");
    let text = find_id(ui, "EditorLogPopup::deep-row-t");
    let (at, size) = (button.absolute_position(), button.size());
    let (from, room) = (body.absolute_position(), body.size());
    assert!((size.height - 20.0).abs() < 0.5, "{} high", size.height);
    assert!(at.x >= from.x - 0.5 && at.x + size.width <= from.x + room.width + 0.5);
    assert!(at.y >= from.y - 0.5 && at.y + size.height <= from.y + room.height + 0.5);
    let right = text.absolute_position().x + text.size().width;
    assert!(
        right <= at.x - 3.5,
        "the line ends at {right}, the button begins at {}",
        at.x
    );
    assert!(text.absolute_position().x >= from.x - 0.5);
    let height = text.size().height;
    click(&button);
    (calls.take(), height)
}

#[test]
fn the_deep_solve_result_leads_to_its_chapter() {
    on_ui_thread(|| {
        let long = ["eight short words in each of four lines"; 4].join("\n");
        for (status, tall) in [("Accepted.", false), (long.as_str(), true)] {
            let ui = EditorStatusStripUnit::new().expect("the status strip unit is built");
            let (asked, height) = press_deep_help(&ui, status);
            assert_eq!(
                asked,
                [ui.global::<HelpTopics>().get_deep_solve()],
                "{status}"
            );
            assert!(!tall || height > 40.0, "{status}: {height} high");
        }
        let ui = EditorStatusStripUnit::new().expect("the status strip unit is built");
        let model = ui.global::<EditorModel>();
        model.set_deep_solve_running(false);
        model.set_deep_solve_status("".into());
        pump(0);
        open_details(&ui);
        assert!(exists(&ui, "Close Details"), "the window is open");
        assert!(!exists(&ui, DEEP_HELP));
    });
    assert!(wraps_at_words(POPUP, "deep_row_t"));
}

#[test]
fn the_copy_button_asks_rust_and_the_window_has_the_captions() {
    on_ui_thread(|| {
        let ui = EditorStatusStripUnit::new().expect("the status strip unit is built");
        let calls = Calls::<()>::default();
        let sink = calls.sink();
        let model = ui.global::<EditorModel>();
        model.on_copy_details(move || sink(()));
        model.set_deep_solve_status("Deep Solve: accepted".into());
        model.set_optimize_status("Best 82 %".into());
        pump(0);
        open_details(&ui);
        click(&find(&ui, AccessibleRole::Button, "Copy Details"));
        assert_eq!(calls.take().len(), 1);
        assert!(exists(&ui, "Deep Solve"));
        assert!(exists(&ui, "Optimize"));
        model.set_deep_solve_status("".into());
        model.set_optimize_status("".into());
        pump(0);
        assert!(exists(&ui, "Close Details"), "the window is open");
        assert!(!exists(&ui, "Deep Solve"));
        assert!(!exists(&ui, "Optimize"));
    });
}

/// One state of the window: what fills it, the text it then shows, whether it says that there is
/// nothing to report, and whether it has a Deep Solve line.
struct State {
    fill: fn(&EditorStatusStripUnit),
    text: &'static str,
    nothing: bool,
    deep_line: bool,
}

impl State {
    /// A state with a message of its own and no Deep Solve line.
    const fn message(fill: fn(&EditorStatusStripUnit), text: &'static str) -> Self {
        Self {
            fill,
            text,
            nothing: false,
            deep_line: false,
        }
    }
}

fn states() -> [State; 10] {
    [
        State {
            fill: |_| {},
            text: "Nothing to report.",
            nothing: true,
            deep_line: false,
        },
        State::message(
            |ui| {
                ui.global::<EditorModel>()
                    .set_status_text("Closed solid.".into());
            },
            "Closed solid.",
        ),
        State {
            fill: |ui| {
                ui.global::<EditorModel>()
                    .set_deep_solve_status("Deep Solve: accepted".into());
            },
            text: "Deep Solve: accepted",
            nothing: false,
            deep_line: true,
        },
        State {
            fill: |ui| {
                let model = ui.global::<EditorModel>();
                model.set_deep_solve_running(true);
                model.set_deep_solve_status("Deep Solve: pass 2".into());
            },
            text: "Deep Solve: pass 2",
            nothing: false,
            deep_line: true,
        },
        State::message(
            |ui| {
                ui.global::<EditorModel>()
                    .set_optimize_status("Best 82 %".into());
            },
            "Best 82 %",
        ),
        State::message(|ui| warn(ui, "Thin facet", 0), "Thin facet"),
        State::message(
            |ui| {
                ui.global::<EditorModel>()
                    .set_preform_fit_warning("Too deep".into());
            },
            "Too deep",
        ),
        State::message(
            |ui| {
                ui.global::<EditorModel>()
                    .set_material_suggestion_text("Set material to Quartz?".into());
            },
            "Set material to Quartz?",
        ),
        State::message(
            |ui| {
                let row = DeepSolveTierRow {
                    tier_number: "#1".into(),
                    name: "Culet".into(),
                    before_mast: "1.0000".into(),
                    after_mast: "1.0213".into(),
                    delta: "+0.0213".into(),
                };
                ui.global::<EditorModel>()
                    .set_deep_solve_tier_rows(ModelRc::new(VecModel::from(vec![row])));
            },
            "Deep Solve: Per-Tier Mast Comparison",
        ),
        State {
            fill: |ui| {
                ui.global::<EditorModel>()
                    .set_last_saved_path("a.psdd".into());
            },
            text: "a.psdd",
            nothing: true,
            deep_line: false,
        },
    ]
}

#[test]
fn details_says_nothing_to_report() {
    on_ui_thread(|| {
        for state in states() {
            let ui = EditorStatusStripUnit::new().expect("the status strip unit is built");
            let model = ui.global::<EditorModel>();
            model.set_deep_solve_available(false);
            model.set_deep_solve_hint(HINT.into());
            (state.fill)(&ui);
            pump(0);
            open_details(&ui);
            let text = state.text;
            assert!(exists(&ui, "Close Details"), "{text}: the window is open");
            assert!(!exists(&ui, HINT), "{text}: the hint is listed");
            assert!(exists(&ui, text), "{text}");
            assert_eq!(exists_id(&ui, NOTHING), state.nothing, "{text}");
            assert_eq!(
                exists_id(&ui, "EditorLogPopup::deep-row-t"),
                state.deep_line,
                "{text}"
            );
        }
    });
}
