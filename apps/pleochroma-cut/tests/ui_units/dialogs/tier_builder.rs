//! Tests of the tier builder panel, alone and in the shipped floating-panel mount, and of the
//! verdict popover.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, EditorModel, ElementHandle, FloatingPanelsUnit, GuideModel,
    PathBuilderModel, SliderModel, TierBuilderUnit, VerdictModel, VerdictPopoverUnit,
    VerdictReasonData, click, click_at, element_holds_keyboard, exists, find, find_id,
    keyboard_is_held, keys, on_ui_thread, pump, type_text, wheel,
};
use slint::{ComponentHandle as _, ModelRc, SharedString, VecModel};

const CANCEL: &str = "Cancel the Command";
const INDEX_SET: &str = "Index Set of the New Facets";
const ANGLE: &str = "Angle in Degrees";

fn names(items: &[&str]) -> ModelRc<SharedString> {
    let items: Vec<SharedString> = items.iter().map(|&item| item.into()).collect();
    ModelRc::new(VecModel::from(items))
}

/// The mount, with what `builder_cancel` and `builder_update` were asked.
fn mount() -> (FloatingPanelsUnit, Calls<()>, Calls<()>) {
    let ui = FloatingPanelsUnit::new().expect("the unit is built");
    ui.set_design_place(true);
    ui.set_beside(true);
    ui.set_panel_width(600.0);
    let cancelled = Calls::<()>::default();
    let updated = Calls::<()>::default();
    let builder = ui.global::<PathBuilderModel>();
    let sink = cancelled.sink();
    let weak = ui.as_weak();
    builder.on_builder_cancel(move || {
        sink(());
        if let Some(ui) = weak.upgrade() {
            ui.global::<PathBuilderModel>().set_builder_kind(0);
        }
    });
    let sink = updated.sink();
    builder.on_builder_update(move || sink(()));
    ui.global::<SliderModel>()
        .on_stepped_angle_text(|_, _| "41".into());
    (ui, cancelled, updated)
}

fn open(ui: &FloatingPanelsUnit, kind: i32) {
    let builder = ui.global::<PathBuilderModel>();
    builder.set_builder_status(2);
    builder.set_builder_title("Builder".into());
    builder.set_builder_partners(names(&["C1", "C2"]));
    builder.set_builder_index_sets(names(&["4-fold", "8-fold"]));
    builder.set_builder_kind(kind);
    pump(0);
}

#[test]
fn escape_from_any_control_ends_the_builder_command() {
    on_ui_thread(|| {
        let (ui, cancelled, updated) = mount();
        let escape = |what: &str| {
            keys(&ui, "Escape");
            pump(0);
            assert_eq!(cancelled.take().len(), 1, "{what}");
            assert!(!exists(&ui, CANCEL), "{what}");
        };
        // The fewest controls Tab reaches in the window of each kind.
        for (kind, controls) in [(1, 4), (2, 6), (3, 5), (4, 3)] {
            open(&ui, kind);
            escape("at once");
            for tabs in 1..=controls {
                open(&ui, kind);
                for _ in 0..tabs {
                    keys(&ui, "Tab");
                }
                escape(&format!("kind {kind}, Tab {tabs}"));
            }
            if kind != 4 {
                open(&ui, kind);
                click(&find(&ui, AccessibleRole::TextInput, ANGLE));
                type_text(&ui, "4");
                updated.clear();
                escape("after typing");
                assert_eq!(updated.take().len(), 0, "kind {kind}");
            }
            open(&ui, kind);
            ui.global::<PathBuilderModel>().set_builder_status(1);
            pump(0);
            escape("while busy");
        }
        open(&ui, 2);
        click(&find(&ui, AccessibleRole::RadioButton, "Crown Side"));
        escape("Crown Side");
        open(&ui, 3);
        click(&find(
            &ui,
            AccessibleRole::RadioButton,
            "\u{b1}2, Tooth Offset",
        ));
        escape("a tooth offset");
    });
}

#[test]
fn an_open_list_takes_the_first_escape() {
    on_ui_thread(|| {
        let (ui, cancelled, _updated) = mount();
        open(&ui, 1);
        click(&find(&ui, AccessibleRole::Combobox, INDEX_SET));
        pump(100);
        keys(&ui, "Escape");
        assert_eq!(cancelled.take().len(), 0);
        keys(&ui, "Escape");
        assert_eq!(cancelled.take().len(), 1);
    });
}

#[test]
fn the_angle_field_still_steps_and_applies() {
    on_ui_thread(|| {
        let (ui, _cancelled, updated) = mount();
        let path_builder = ui.global::<PathBuilderModel>();
        path_builder.set_builder_angle("40".into());
        open(&ui, 1);
        let angle = find(&ui, AccessibleRole::TextInput, ANGLE);
        let said = angle.accessible_description().unwrap_or_default();
        assert!(said.contains("Up and Down change it by 0.1"), "{said}");
        click(&angle);
        updated.clear();

        ui.global::<SliderModel>()
            .on_stepped_angle_text(|_, _| "40.1".into());
        keys(&ui, "Up");
        assert_eq!(path_builder.get_builder_angle(), "40.1");
        assert_eq!(updated.take().len(), 1);

        ui.global::<SliderModel>()
            .on_stepped_angle_text(|_, _| "".into());
        keys(&ui, "Up");
        assert_eq!(path_builder.get_builder_angle(), "40.1");
        assert_eq!(updated.take().len(), 0);

        keys(&ui, "Ctrl+A");
        type_text(&ui, "41");
        keys(&ui, "Return");
        assert_eq!(updated.take().len(), 1);

        keys(&ui, "Ctrl+A");
        type_text(&ui, "42");
        let mut built = 0;
        for _ in 0..30 {
            pump(100);
            built += updated.take().len();
            if built > 0 {
                break;
            }
        }
        assert_eq!(built, 1);

        keys(&ui, "Ctrl+A");
        type_text(&ui, "43");
        keys(&ui, "Tab");
        pump(0);
        assert_eq!(updated.take().len(), 1);
    });
}

#[test]
fn the_builder_hints_explain_index_positions_and_an_unavailable_meet() {
    on_ui_thread(|| {
        let (ui, _cancelled, _updated) = mount();
        open(&ui, 1);
        let builder = ui.global::<PathBuilderModel>();
        builder.set_builder_meets_enabled(true);
        pump(0);
        let index = || find(&ui, AccessibleRole::Combobox, INDEX_SET);
        let meet = || find(&ui, AccessibleRole::Combobox, "Meet At");
        assert_eq!(
            index().accessible_description().as_deref(),
            Some("Choose the index positions for the new facets.")
        );
        assert_eq!(
            meet().accessible_description().as_deref(),
            Some("Choose the corner of the stone that the new facets meet.")
        );

        builder.set_builder_meets_enabled(false);
        builder.set_builder_meets_placeholder("No corner is available.".into());
        pump(0);
        assert_eq!(meet().accessible_enabled(), Some(false));
        assert_eq!(
            meet().accessible_description().as_deref(),
            Some("No corner is available.")
        );
    });
}

#[test]
fn the_panel_is_there_only_while_a_command_is_open() {
    on_ui_thread(|| {
        let (ui, cancelled, _updated) = mount();
        let boxes = || {
            ElementHandle::find_by_accessible_label(&ui, "Builder")
                .filter(|element| element.accessible_role() == Some(AccessibleRole::Groupbox))
                .count()
        };
        assert!(!exists(&ui, CANCEL));
        open(&ui, 3);
        assert!(exists(&ui, "Split the Tier"));
        assert!(exists(&ui, ANGLE));
        assert_eq!(boxes(), 1);
        open(&ui, 4);
        assert!(exists(&ui, "Merge the Tiers"));
        assert!(!exists(&ui, ANGLE));
        assert_eq!(boxes(), 1);
        open(&ui, 0);
        assert!(!exists(&ui, CANCEL));
        assert_eq!(boxes(), 0);

        open(&ui, 3);
        ui.invoke_focus_window();
        keys(&ui, "Escape");
        assert_eq!(cancelled.take().len(), 0);
    });
}

/// The floating panel, when one is shown.
fn panel_of(ui: &FloatingPanelsUnit) -> Option<ElementHandle> {
    ElementHandle::find_by_accessible_label(ui, "Split P1")
        .find(|element| element.accessible_role() == Some(AccessibleRole::Groupbox))
}

#[test]
fn the_builder_panel_stands_beside_the_stone() {
    on_ui_thread(|| {
        let (ui, _cancelled, _updated) = mount();
        let builder = ui.global::<PathBuilderModel>();
        builder.set_builder_title("Split P1".into());
        let shown = |kind: i32, design_place: bool, beside: bool, panel_width: f32, size| {
            let (width, height): (f32, f32) = size;
            pleochroma_cut_ui_units::resize!(ui, width, height);
            ui.set_design_place(design_place);
            ui.set_beside(beside);
            ui.set_panel_width(panel_width);
            builder.set_builder_kind(kind);
            pump(0);
            panel_of(&ui).map(|panel| {
                let at = panel.absolute_position();
                (at.x, at.y, panel.size().height)
            })
        };
        let wide = (1600.0, 900.0);
        let near = |a: f32, b: f32| (a - b).abs() < 0.5;

        assert!(shown(0, true, true, 600.0, wide).is_none());
        for kind in 1..=4 {
            let (x, y, _) = shown(kind, true, true, 600.0, wide).expect("a panel");
            assert!(near(x, 1000.0) && near(y, 176.0), "kind {kind}: {x} {y}");
        }
        let (x, y, height) = shown(1, true, false, 600.0, wide).expect("a panel");
        assert!(near(x, 1600.0 - 360.0 - 12.0), "{x}");
        assert!(near(y, 900.0 - height - 50.0), "{y} {height}");
        let (x, _, _) = shown(1, true, true, 200.0, wide).expect("a panel");
        assert!(near(x, 1228.0), "{x}");
        let (x, y, _) = shown(1, true, true, 600.0, (380.0, 300.0)).expect("a panel");
        assert!(near(x, 12.0) && y >= 11.5, "{x} {y}");
        assert!(shown(1, false, true, 600.0, wide).is_none());
        assert!(shown(1, true, true, 600.0, wide).is_some());
    });
}

#[test]
fn everything_outside_the_builder_panel_stays_usable() {
    on_ui_thread(|| {
        let (ui, cancelled, _updated) = mount();
        let clicked = Calls::<()>::default();
        let sink = clicked.sink();
        ui.on_stone_clicked(move || sink(()));
        let wheeled = Calls::<f32>::default();
        ui.on_stone_wheeled(wheeled.sink());
        let outer = Calls::<(String, bool)>::default();
        let sink = outer.sink();
        ui.on_outer_key(move |text, control| sink((text.to_string(), control)));
        ui.global::<PathBuilderModel>()
            .set_builder_title("Split P1".into());
        ui.global::<PathBuilderModel>().set_builder_kind(1);
        pump(0);
        assert!(keyboard_is_held(&ui));
        // The panel lies inside `base`, so the focus path names `base` also then: compare places.
        let base = find_id(&ui, "FloatingPanelsUnit::base");
        assert!(!element_holds_keyboard(&ui, &base), "the panel has it");

        let stone = find_id(&ui, "FloatingPanelsUnit::stone");
        click(&stone);
        pump(600);
        assert_eq!(clicked.take().len(), 1);
        wheel(&stone, -30.0);
        assert_eq!(wheeled.take(), [-30.0]);

        keys(&ui, "Ctrl+Z");
        assert!(
            outer
                .take()
                .iter()
                .any(|(text, control)| text == "z" && *control)
        );

        let at = panel_of(&ui).expect("a panel").absolute_position();
        click_at(&ui, at.x + 5.0, at.y + 5.0);
        pump(600);
        assert_eq!(clicked.take(), [] as [(); 0]);

        keys(&ui, "Escape");
        pump(0);
        assert_eq!(cancelled.take().len(), 1);
        assert!(panel_of(&ui).is_none());
        assert!(outer.take().iter().all(|(text, _)| text != "\u{1b}"));
    });
}

const WAIT: &str = "Wait until the stone is read.";

#[test]
fn the_choices_of_the_builder_are_picked_and_named() {
    on_ui_thread(|| {
        let ui = TierBuilderUnit::new().expect("the unit is built");
        let edited = Calls::<()>::default();
        let sink = edited.sink();
        ui.on_edited(move || sink(()));
        let choice = |name: &str| find(&ui, AccessibleRole::RadioButton, name);

        ui.set_kind(2);
        pump(0);
        click(&choice("Crown Side"));
        pump(600);
        assert_eq!((ui.get_side(), edited.take().len()), (1, 1));
        assert_eq!(choice("Crown Side").accessible_checked(), Some(true));
        assert_eq!(choice("Pavilion Side").accessible_checked(), Some(false));
        assert_eq!(
            choice("Crown Side").accessible_description().as_deref(),
            Some("Cut the new facets above the girdle.")
        );

        ui.set_kind(3);
        pump(600);
        click(&choice("\u{b1}3, Tooth Offset"));
        pump(600);
        assert_eq!((ui.get_teeth(), edited.take().len()), (3, 1));
        keys(&ui, "Shift+Tab");
        keys(&ui, "Shift+Tab");
        keys(&ui, "Space");
        pump(600);
        assert_eq!((ui.get_teeth(), edited.take().len()), (1, 1));

        ui.set_status(1);
        for (kind, names) in [
            (2, ["Pavilion Side", "Crown Side"].as_slice()),
            (
                3,
                [
                    "\u{b1}1, Tooth Offset",
                    "\u{b1}2, Tooth Offset",
                    "\u{b1}3, Tooth Offset",
                ]
                .as_slice(),
            ),
        ] {
            ui.set_kind(kind);
            pump(600);
            for name in names {
                let found = choice(name);
                assert_eq!(found.accessible_enabled(), Some(false), "{name}");
                assert_eq!(found.accessible_description().as_deref(), Some(WAIT));
                click(&found);
                pump(600);
            }
        }
        assert_eq!((ui.get_side(), ui.get_teeth()), (1, 1));
        assert_eq!(edited.take().len(), 0);

        for kind in [1, 4] {
            ui.set_kind(kind);
            pump(600);
            assert!(!exists(&ui, "Crown Side"), "kind {kind}");
            assert!(!exists(&ui, "\u{b1}1, Tooth Offset"), "kind {kind}");
        }
    });
}

#[test]
fn the_merge_list_names_the_reach_it_is_given() {
    on_ui_thread(|| {
        let ui = TierBuilderUnit::new().expect("the unit is built");
        ui.set_merge_reach("7.5\u{b0}".into());
        ui.set_kind(4);
        pump(0);
        assert!(exists(&ui, "Within 7.5\u{b0}"));
        assert_eq!(
            find(&ui, AccessibleRole::Button, CANCEL)
                .accessible_description()
                .as_deref(),
            Some(
                "Close this window and take the preview off the stone. The design is not changed."
            )
        );
        ui.set_kind(1);
        pump(0);
        assert!(!exists(&ui, "Within 7.5\u{b0}"));
    });
}

const SHOW: &str = "Show the Tier for Reason 1";
const FIX: &str = "Steepen for Reason 1";
const OUTDATED: &str =
    "The design changed since this was checked. The verdict updates when the solve finishes.";

fn reason(tier: i32, fix_label: &str) -> ModelRc<VerdictReasonData> {
    ModelRc::new(VecModel::from(vec![VerdictReasonData {
        level: 2,
        text: "Too steep.".into(),
        tier,
        fix_label: fix_label.into(),
        fix_hint: "Makes P2 steeper.".into(),
    }]))
}

/// Whether the button is on, and what it reads after its name.
fn state(ui: &VerdictPopoverUnit, name: &str) -> (Option<bool>, String) {
    let button = find(ui, AccessibleRole::Button, name);
    let said = button
        .accessible_description()
        .map_or_default(|text| text.to_string());
    (button.accessible_enabled(), said)
}

#[test]
fn the_verdict_says_why_show_and_fix_wait() {
    on_ui_thread(|| {
        let ui = VerdictPopoverUnit::new().expect("the unit is built");
        let fixed = Calls::<i32>::default();
        ui.global::<VerdictModel>().on_fix_reason(fixed.sink());
        let shown_tiers = Calls::<i32>::default();
        ui.global::<EditorModel>().on_show_tier(shown_tiers.sink());
        ui.global::<VerdictModel>()
            .set_reasons(reason(3, "Steepen"));
        ui.invoke_open();
        pump(100);
        let locked = ui.global::<GuideModel>().get_locked_hint().to_string();
        let show = "Select this tier in the tier table.";
        let fix = "Makes P2 steeper. One undo step.";
        let rows = [
            (false, false, false, (true, show), (true, fix)),
            (false, true, false, (false, OUTDATED), (false, OUTDATED)),
            (
                false,
                false,
                true,
                (true, show),
                (false, "Another fix is still running."),
            ),
            (
                true,
                true,
                true,
                (false, OUTDATED),
                (false, locked.as_str()),
            ),
        ];
        for (guide, stale, busy, shown, fixable) in rows {
            ui.global::<GuideModel>().set_open(guide);
            ui.global::<VerdictModel>().set_stale(stale);
            ui.global::<VerdictModel>().set_busy(busy);
            pump(100);
            assert_eq!(state(&ui, SHOW), (Some(shown.0), shown.1.to_owned()));
            assert_eq!(state(&ui, FIX), (Some(fixable.0), fixable.1.to_owned()));
        }

        ui.global::<GuideModel>().set_open(false);
        ui.global::<VerdictModel>().set_stale(false);
        ui.global::<VerdictModel>().set_busy(false);
        let press = |name: &str| {
            pump(600);
            click(&find(&ui, AccessibleRole::Button, name));
            pump(100);
            assert!(!exists(&ui, "Overall Verdict"), "{name}");
        };
        press(SHOW);
        assert_eq!(shown_tiers.take(), [3]);
        ui.invoke_open();
        press(FIX);
        assert_eq!(fixed.take(), [0]);
        ui.invoke_open();
        press("Close the Verdict");

        ui.global::<VerdictModel>().set_reasons(reason(-1, ""));
        ui.invoke_open();
        pump(100);
        assert!(!exists(&ui, SHOW));
        assert!(!exists(&ui, FIX));
    });
}
