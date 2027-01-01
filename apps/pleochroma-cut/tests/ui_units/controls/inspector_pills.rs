//! The inspector's tab pills show the names a screen reader and the lessons use, and the places
//! switch explains and chooses its segments.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, CommandModel, EditorModel, ElementHandle, HelpModel, HelpTopics,
    InspectorTabPillsUnit, LayoutPart, PathsModel, PlacesUnit, click, find, holds_focus, keys,
    on_ui_thread, pump,
};
use slint::{ComponentHandle, SharedString};

const PLACES: [&str; 3] = ["Design", "Cutting Instructions", "Files & Downloads"];
const LOCKED: &str = "Locked by the guide.";

/// The places switch with the command table answering: Cutting Instructions and Files are
/// refused with [`LOCKED`] when `locked`.
fn places(locked: bool) -> PlacesUnit {
    let ui = PlacesUnit::new().expect("the unit builds");
    let model = ui.global::<CommandModel>();
    model.on_reason(move |id| {
        if locked && (id == "view.tab_cutting" || id == "view.tab_files") {
            LOCKED.into()
        } else {
            "".into()
        }
    });
    model.set_ready(true);
    pump(0);
    ui
}

fn segment(ui: &PlacesUnit, label: &str) -> ElementHandle {
    find(ui, AccessibleRole::Tab, label)
}

#[test]
fn the_places_switch_explains_its_segments() {
    const HINTS: [&str; 3] = [
        "The stone and its design: look at it, light it and change its tiers.",
        "The step-by-step cutting instructions for this design.",
        "The files attached to this design, and the files you can make from it.",
    ];
    on_ui_thread(|| {
        for (locked, compact) in [(false, false), (true, false), (false, true), (true, true)] {
            let ui = places(locked);
            ui.set_compact(compact);
            ui.set_active_tab(1);
            pump(0);
            for (position, label) in PLACES.into_iter().enumerate() {
                let element = segment(&ui, label);
                let refused = locked && position > 0;
                let said = if refused { LOCKED } else { HINTS[position] };
                let case = format!("{label}, locked {locked}, compact {compact}");
                assert_eq!(element.accessible_enabled(), Some(!refused), "{case}");
                assert_eq!(
                    element.accessible_description().as_deref(),
                    Some(said),
                    "{case}"
                );
                assert_eq!(element.accessible_checked(), Some(position == 1), "{case}");
            }
        }
    });
}

#[test]
fn a_place_is_chosen_with_mouse_and_keys() {
    on_ui_thread(|| {
        let ui = places(false);
        let chosen = Calls::<i32>::default();
        ui.on_changed_to(chosen.sink());
        click(&segment(&ui, PLACES[2]));
        assert!(holds_focus(&ui, "PlacesSegment::files-place"));
        keys(&ui, "Shift+Tab");
        keys(&ui, "Space");
        assert_eq!(ui.get_active_tab(), 1);
        segment(&ui, PLACES[0]).invoke_accessible_default_action();
        pump(0);
        assert_eq!(chosen.take(), [2, 1, 0]);
        assert_eq!(ui.get_active_tab(), 0);

        let ui = places(true);
        let chosen = Calls::<i32>::default();
        ui.on_changed_to(chosen.sink());
        click(&segment(&ui, PLACES[2]));
        segment(&ui, PLACES[2]).invoke_accessible_default_action();
        click(&segment(&ui, PLACES[0]));
        keys(&ui, "Tab");
        assert_eq!(chosen.take(), [0]);
        assert!(!holds_focus(&ui, "PlacesSegment::cutting-place"));
        assert!(!holds_focus(&ui, "PlacesSegment::files-place"));
    });
}

#[test]
fn a_tab_click_reports_a_fold_only_when_it_unfolded() {
    on_ui_thread(|| {
        let ui = InspectorTabPillsUnit::new().expect("the unit builds");
        let model = ui.global::<EditorModel>();
        let told = Calls::<LayoutPart>::default();
        model.on_layout_edited(told.sink());
        pump(0);
        for (label, tab) in [("Tier", 0), ("Preform", 1), ("Optimize", 2), ("History", 4)] {
            for (folded, wanted) in [
                (true, vec![LayoutPart::InspectorFold]),
                (false, Vec::new()),
            ] {
                model.set_inspector_collapsed(folded);
                pump(600);
                click(&find(&ui, AccessibleRole::Tab, label));
                pump(0);
                assert_eq!(told.take(), wanted, "{label}, folded {folded}");
                assert_eq!(model.get_inspector_tab(), tab, "{label}");
                assert!(!model.get_inspector_collapsed(), "{label}");
            }
        }
    });
}

/// One state of the tab bar and what its "?" says and opens.
struct HelpRow {
    tab: i32,
    paths: bool,
    concave: bool,
    label: &'static str,
    topic: SharedString,
}

fn help_rows(topics: &HelpTopics<'_>) -> [HelpRow; 6] {
    let row = |tab, paths, concave, label, topic| HelpRow {
        tab,
        paths,
        concave,
        label,
        topic,
    };
    [
        row(
            2,
            true,
            false,
            "Help: Open the manual page on Design Paths",
            "31-design-paths".into(),
        ),
        row(
            2,
            false,
            false,
            "Help: Open the manual page on Optimize",
            "08-deep-solve-optimize-adopt#optimize".into(),
        ),
        row(
            0,
            true,
            false,
            "Help: Open the manual page on the tier form",
            topics.get_tier_form(),
        ),
        row(
            0,
            false,
            true,
            "Help: Open the manual page on adding a concave tier",
            topics.get_concave_tier(),
        ),
        row(
            1,
            true,
            false,
            "Help: Open the manual page on the Preform tab",
            topics.get_preform_tab(),
        ),
        row(
            4,
            true,
            false,
            "Help: Open the manual page on the History tab, saved variants and trials",
            topics.get_history(),
        ),
    ]
}

#[test]
fn the_question_mark_of_the_inspector_follows_the_open_tab() {
    on_ui_thread(|| {
        let ui = InspectorTabPillsUnit::new().expect("the unit builds");
        let rows = help_rows(&ui.global::<HelpTopics>());
        let asked = Calls::<SharedString>::default();
        ui.global::<HelpModel>().on_open_topic(asked.sink());
        for row in rows {
            ui.global::<EditorModel>().set_inspector_tab(row.tab);
            ui.global::<PathsModel>().set_active(row.paths);
            ui.set_concave_loaded(row.concave);
            pump(0);
            click(&find(&ui, AccessibleRole::Button, row.label));
            pump(600);
            assert_eq!(asked.take(), [row.topic], "{}", row.label);
        }
    });
}

#[test]
fn the_inspector_tab_is_called_as_the_texts_call_it() {
    on_ui_thread(|| {
        let ui = InspectorTabPillsUnit::new().expect("the unit builds");
        pump(0);
        let labels = |elements: Vec<ElementHandle>| -> Vec<String> {
            elements
                .iter()
                .filter_map(ElementHandle::accessible_label)
                .map(|label| label.to_string())
                .collect()
        };
        let spoken: Vec<_> = ElementHandle::find_by_element_type_name(&ui, "InspectorTabPill")
            .filter(|element| element.accessible_role() == Some(AccessibleRole::Tab))
            .collect();
        let drawn: Vec<_> =
            ElementHandle::find_by_element_id(&ui, "InspectorTabPill::pill-text").collect();
        let wanted = ["Tier", "Preform", "Optimize", "History"];
        assert_eq!(labels(spoken), wanted);
        assert_eq!(labels(drawn), wanted);
    });
}
