//! Every shared control: its three ways to be pressed, what it says, and its tooltip.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, HelpModel, SharedControlsUnit, click, find, find_id,
    holds_focus, keys, on_ui_thread, pump,
};
use slint::ComponentHandle;

use crate::pointer::tooltips_over;

const HINT: &str = "Does it.";
const REASON: &str = "Open a design first.";

struct Control {
    id: &'static str,
    label: &'static str,
    role: AccessibleRole,
    height: f32,
    takes_click: bool,
}

const fn button(id: &'static str, label: &'static str, height: f32) -> Control {
    Control { id, label, role: AccessibleRole::Button, height, takes_click: false }
}

const fn choice(id: &'static str, label: &'static str, height: f32) -> Control {
    Control { id, label, role: AccessibleRole::RadioButton, height, takes_click: true }
}

/// The controls that can be switched off. `IconButton` and `CompactIcon` are named by their hint.
const fn controls() -> [Control; 13] {
    [
        button("kitbutton", "KitButton", 32.0),
        button("kiticon", "KitIconButton", 32.0),
        choice("kitsegment", "KitSegment", 28.0),
        button("pill", "PillButton", 28.0),
        choice("mode", "ModePill", 28.0),
        choice("segment", "SegmentPill", 28.0),
        button("icon", HINT, 24.0),
        button("chip", "ChipToggle", 24.0),
        button("action", "ActionButton", 30.0),
        button("compact", "CompactButton", 24.0),
        button("compacticon", HINT, 20.0),
        button("tool", "HelpToolButton", 28.0),
        button("tip", "TipButton", 32.0),
    ]
}

fn unit() -> (SharedControlsUnit, Calls<String>) {
    let ui = SharedControlsUnit::new().expect("the unit is built");
    let log = Calls::default();
    let sink = log.sink();
    ui.on_log(move |name| sink(name.into()));
    pump(0);
    (ui, log)
}

fn path(id: &str) -> String {
    format!("SharedControlsUnit::{id}")
}

/// The element that carries the accessible properties. `TipButton`'s is its standard button.
fn element(ui: &SharedControlsUnit, control: &Control) -> ElementHandle {
    if control.id == "tip" {
        find(ui, control.role, control.label)
    } else {
        find_id(ui, &path(control.id))
    }
}

fn tab_to(ui: &SharedControlsUnit, id: &str) {
    ui.invoke_start_again();
    let wanted = path(id);
    for _ in 0..40 {
        if holds_focus(ui, &wanted) {
            return;
        }
        keys(ui, "Tab");
    }
    panic!("Tab never stops on {id}");
}

#[test]
fn every_shared_control_keeps_its_ways_and_gives_its_reason() {
    on_ui_thread(|| {
        let (ui, log) = unit();
        for control in controls() {
            let id = control.id;
            let found = element(&ui, &control);
            assert_eq!(found.accessible_role(), Some(control.role), "{id}");
            assert_eq!(found.accessible_label().as_deref(), Some(control.label), "{id}");
            assert_eq!(found.accessible_description().as_deref(), Some(HINT), "{id}");
            assert_eq!(found.accessible_enabled(), Some(true), "{id}");
            assert!((found.size().height - control.height).abs() < 0.5, "{id}: {:?}", found.size());

            ui.invoke_start_again();
            pump(600); // Two clicks within 500 ms are a double click.
            click(&found);
            assert_eq!(holds_focus(&ui, &path(id)), control.takes_click, "{id}");
            tab_to(&ui, id);
            keys(&ui, "Space");
            element(&ui, &control).invoke_accessible_default_action();
            assert_eq!(log.take(), [id, id, id]);

            // An off control takes no Tab: it is switched off while it has the keyboard.
            tab_to(&ui, id);
            ui.set_on(false);
            pump(600);
            let off = element(&ui, &control);
            assert_eq!(off.accessible_label().as_deref(), Some(control.label), "{id}");
            assert_eq!(off.accessible_description().as_deref(), Some(REASON), "{id}");
            assert_eq!(off.accessible_enabled(), Some(false), "{id}");
            assert!((off.size().height - control.height).abs() < 0.5, "{id}: {:?}", off.size());
            keys(&ui, "Space");
            click(&off);
            off.invoke_accessible_default_action();
            assert_eq!(log.take(), Vec::<String>::new(), "{id}");
            ui.set_on(true);
            pump(0);
        }

        ui.set_reachable(false);
        pump(0);
        for id in ["compact", "compacticon"] {
            ui.invoke_start_again();
            for _ in 0..40 {
                keys(&ui, "Tab");
                assert!(!holds_focus(&ui, &path(id)), "{id}");
            }
            pump(600);
            click(&find_id(&ui, &path(id)));
            assert_eq!(log.take(), [id]);
        }
        assert_eq!(ui.get_box_said().as_str(), REASON);
        ui.set_reason("".into());
        pump(0);
        assert_eq!(ui.get_box_said().as_str(), HINT);
    });
}

#[test]
fn the_help_button_opens_its_topic_by_all_three_ways() {
    on_ui_thread(|| {
        let (ui, _) = unit();
        let opened = Calls::<String>::default();
        let sink = opened.sink();
        ui.global::<HelpModel>().on_open_topic(move |topic| sink(topic.into()));
        let help = || find_id(&ui, &path("help"));
        assert_eq!(help().accessible_label().as_deref(), Some("Help: Does it."));
        assert!((help().size().height - 20.0).abs() < 0.5);
        click(&help());
        tab_to(&ui, "help");
        keys(&ui, "Space");
        help().invoke_accessible_default_action();
        assert_eq!(opened.take(), ["tier-form", "tier-form", "tier-form"]);
    });
}

#[test]
fn an_empty_hint_opens_no_tooltip() {
    on_ui_thread(|| {
        let (ui, _) = unit();
        ui.set_hint("".into());
        ui.set_reason("".into());
        pump(0);
        let ids: Vec<&str> = controls().iter().map(|control| control.id).chain(["box", "help"]).collect();
        let over = |id: &str| {
            controls().iter().find(|control| control.id == id).map_or_else(
                || tooltips_over(&ui, &find_id(&ui, &path(id))),
                |control| tooltips_over(&ui, &element(&ui, control)),
            )
        };
        for &id in &ids {
            assert_eq!(over(id), 0, "{id}");
        }
        ui.set_hint(HINT.into());
        pump(0);
        for &id in &ids {
            assert_eq!(over(id), 1, "{id}");
        }
        ui.set_show_hint(false);
        pump(0);
        assert_eq!(over("tip"), 0);
        ui.set_show_hint(true);

        ui.set_hint("".into());
        ui.set_reason(REASON.into());
        ui.set_on(false);
        pump(0);
        for &id in ids.iter().filter(|&&id| id != "help") {
            assert_eq!(over(id), 1, "{id}");
        }
    });
}
