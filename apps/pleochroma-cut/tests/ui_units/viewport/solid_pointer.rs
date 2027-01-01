//! The pointer, the wheel and the keys on the picture. Here: the menus of the toolbar (the keys,
//! a choice, the greyed entries, a button that goes away and what the Show menu lists). The
//! submodules hold Escape, the drags, the tools and the zoom.

mod escape;
mod gestures;
mod tools;
mod zoom;

use super::{Pointer, picture};
use crate::keyboard_step::answer_steps;
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, CommandModel, EditorModel, EditorTierItem, ExportModel, GuideModel,
    GuideStepData, ManipulateModel, PreferencesModel, RenderJobsModel, SettingsModel, ShowState,
    SolidPreviewModel, SolidViewportUnit, TiltModel, VerdictModel, VerdictReasonData,
    ViewportModel, click, exists, find, focus_path, keys, on_ui_thread, pump, step_focus,
};
use slint::{
    ComponentHandle, Model, ModelRc, SharedString, VecModel,
    platform::{Key, PointerEventButton, WindowEvent},
    private_unstable_api::re_exports::{AccessibleStringProperty, ItemRc, WindowInner},
};

/// The entries of the Show menu, in the order of their kinds.
const KINDS: [&str; 6] = [
    "Tint preform faces",
    "Snap",
    "Crystal Axis",
    "Surface Finish",
    "Slice",
    "Pick Meet",
];

const PICK_HINT: &str = "Pick the corner the selected tier is cut to. Shortcut: M.";

const TILT_HINT: &str =
    "Open the tilt performance window, where the tilt video is set up and exported.";

/// The editor's picture in view mode `mode`, narrow enough for all three menus.
fn narrow_picture(mode: i32) -> SolidViewportUnit {
    let ui = picture(mode);
    answer_steps(&ui);
    ui.set_view_w(800.0);
    ui.set_view_h(700.0);
    ui.global::<EditorModel>().set_enabled(true);
    pump(0);
    ui
}

/// The label of the innermost labelled item on the way from `held` up to `item`; `None` when
/// `held` is not inside `item`.
fn label_towards(item: &ItemRc, held: &ItemRc) -> Option<String> {
    let own = || {
        item.accessible_string_property(AccessibleStringProperty::Label)
            .map_or_default(|label| label.to_string())
    };
    if item == held {
        return Some(own());
    }
    let mut child = item.first_child();
    while let Some(next) = child {
        if let Some(found) = label_towards(&next, held) {
            return Some(if found.is_empty() { own() } else { found });
        }
        child = next.next_sibling();
    }
    None
}

/// The name of what holds the keyboard, also inside a popup.
fn focused_label(ui: &SolidViewportUnit) -> Option<String> {
    let runtime = WindowInner::from_pub(ui.window());
    let held = runtime.focus_item.borrow().upgrade()?;
    let mut roots = vec![ItemRc::new_root(runtime.component())];
    roots.extend(
        runtime
            .active_popups()
            .iter()
            .map(|popup| ItemRc::new_root(popup.component.clone())),
    );
    roots.iter().find_map(|root| label_towards(root, &held))
}

/// Walks the focus stops, as Tab does, until the control `label` has the keyboard.
fn tab_to(ui: &SolidViewportUnit, label: &str) {
    let reached = (0..80).any(|_| {
        step_focus(ui, true);
        focused_label(ui).as_deref() == Some(label)
    });
    assert!(reached, "Tab never reaches {label}");
}

/// Presses the toolbar's button `label`.
fn press(ui: &SolidViewportUnit, label: &str) {
    click(&find(ui, AccessibleRole::Button, label));
    pump(0);
}

fn in_entry(ui: &SolidViewportUnit) -> bool {
    focus_path(ui).iter().any(|name| name == "KitMenuItem")
}

#[test]
fn the_toolbars_menus_work_from_the_keyboard() {
    on_ui_thread(|| {
        for opener in ["Show Overlays", "View", "Export"] {
            let ui = narrow_picture(0);
            let editor = ui.global::<EditorModel>();
            editor.set_selected_tier_index(1);
            tab_to(&ui, opener);
            keys(&ui, "Space");
            pump(0);
            assert!(in_entry(&ui), "{opener}: {:?}", focus_path(&ui));
            let first = focused_label(&ui).expect("an entry has the keyboard");
            keys(&ui, "Down");
            assert!(in_entry(&ui), "{opener}: {:?}", focus_path(&ui));
            assert_ne!(focused_label(&ui).as_ref(), Some(&first), "{opener}: Down");
            keys(&ui, "Escape");
            pump(0);
            assert!(!exists(&ui, &first), "{opener}: the menu stayed");
            assert_eq!(focused_label(&ui).as_deref(), Some(opener));
            assert_eq!(editor.get_selected_tier_index(), 1, "{opener}");
        }

        let ui = narrow_picture(0);
        let manipulate = ui.global::<ManipulateModel>();
        let toggled = Calls::<()>::default();
        let sink = toggled.sink();
        manipulate.on_snap_toggled(move || sink(()));
        tab_to(&ui, "Show Overlays");
        keys(&ui, "Space");
        pump(0);
        let reached = (0..8).any(|_| {
            keys(&ui, "Down");
            focused_label(&ui).as_deref() == Some("Snap")
        });
        assert!(reached, "Down never reaches Snap");
        let snap_off = manipulate.get_snap_off();
        keys(&ui, "Space");
        pump(0);
        assert_eq!(manipulate.get_snap_off(), !snap_off);
        assert_eq!(toggled.take().len(), 1);
        assert!(exists(&ui, "Show Menu"), "the menu stays open");
    });
}

#[test]
fn a_choice_closes_the_menu_and_then_runs() {
    on_ui_thread(|| {
        let views = [
            ("Reset Camera", None),
            ("Front", Some(0)),
            ("Top", Some(1)),
            ("Bottom", Some(2)),
            ("Left", Some(3)),
            ("Right", Some(4)),
            ("Fit", Some(5)),
            ("Turn 90\u{b0}", Some(6)),
        ];
        for (label, pose) in views {
            let ui = narrow_picture(0);
            let viewport = ui.global::<ViewportModel>();
            let posed = Calls::<(i32, bool)>::default();
            let (sink, weak) = (posed.sink(), ui.as_weak());
            viewport.on_set_view(move |pose| {
                let open = weak.upgrade().is_some_and(|ui| exists(&ui, "View Menu"));
                sink((pose, open));
            });
            let reset = Calls::<bool>::default();
            let (sink, weak) = (reset.sink(), ui.as_weak());
            viewport.on_reset_camera(move || {
                sink(weak.upgrade().is_some_and(|ui| exists(&ui, "View Menu")));
            });
            press(&ui, "View");
            press(&ui, label);
            let wanted: Vec<(i32, bool)> = pose.map(|pose| (pose, false)).into_iter().collect();
            assert_eq!(posed.take(), wanted, "{label}");
            let resets: &[bool] = if pose.is_none() { &[false] } else { &[] };
            assert_eq!(reset.take(), resets, "{label}");
            assert!(!exists(&ui, "View Menu"), "{label}");
        }

        for label in [
            "Picture...",
            "Tilt Video...",
            "Cutting Sheet (PDF)...",
            "Render Jobs...",
        ] {
            let ui = narrow_picture(0);
            let ran = Calls::<(SharedString, bool)>::default();
            let (sink, weak) = (ran.sink(), ui.as_weak());
            let commands = ui.global::<CommandModel>();
            commands.on_run(move |id| {
                let open = weak.upgrade().is_some_and(|ui| exists(&ui, "Render Jobs..."));
                sink((id, open));
            });
            commands.on_reason(|_| SharedString::new());
            commands.set_ready(true);
            press(&ui, "Export");
            press(&ui, label);
            assert!(!exists(&ui, "Export Menu"), "{label}");
            let export = ui.global::<ExportModel>().get_is_open();
            let tilt = ui.global::<TiltModel>().get_dialog_open();
            let jobs = ui.global::<RenderJobsModel>().get_panel_open();
            assert_eq!(export, label.starts_with("Picture"), "{label}");
            assert_eq!(tilt, label.starts_with("Tilt"), "{label}");
            assert_eq!(jobs, label.starts_with("Render"), "{label}");
            let sheet: Vec<(SharedString, bool)> = label
                .starts_with("Cutting")
                .then(|| ("file.export_cutting_sheet_pdf".into(), false))
                .into_iter()
                .collect();
            assert_eq!(ran.take(), sheet, "{label}");
        }

        let ui = narrow_picture(0);
        ui.global::<ExportModel>().set_is_exporting(true);
        pump(0);
        press(&ui, "Exporting...");
        assert!(ui.global::<ExportModel>().get_is_open());
        assert!(!exists(&ui, "Export Menu"));
        assert!(!exists(&ui, "Render Jobs..."));
    });
}

/// Whether the entry `label` is on, and what a screen reader hears about it.
fn state_of(ui: &SolidViewportUnit, label: &str) -> (Option<bool>, String) {
    let entry = find(ui, AccessibleRole::Button, label);
    let said = entry
        .accessible_description()
        .map_or_default(|text| text.to_string());
    (entry.accessible_enabled(), said)
}

#[test]
fn greyed_entries_say_why() {
    on_ui_thread(|| {
        let ui = narrow_picture(0);
        let manipulate = ui.global::<ManipulateModel>();
        manipulate.set_pick_available(false);
        manipulate.set_pick_blocked_reason("Select a tier first.".into());
        press(&ui, "Show Overlays");
        assert_eq!(
            state_of(&ui, "Pick Meet"),
            (Some(false), "Select a tier first.".to_owned())
        );
        for _ in 0..8 {
            keys(&ui, "Down");
            assert_ne!(focused_label(&ui).as_deref(), Some("Pick Meet"));
        }
        manipulate.set_pick_available(true);
        pump(0);
        assert_eq!(
            state_of(&ui, "Pick Meet"),
            (Some(true), PICK_HINT.to_owned())
        );
        manipulate.set_pick_mode(true);
        manipulate.set_pick_available(false);
        pump(0);
        assert_eq!(state_of(&ui, "Pick Meet").0, Some(true), "armed");

        for simple in [false, true] {
            let ui = narrow_picture(0);
            ui.global::<PreferencesModel>().set_simple_mode(simple);
            let guide = ui.global::<GuideModel>();
            guide.set_open(true);
            pump(0);
            press(&ui, "Export");
            let locked = guide.get_locked_hint().to_string();
            for label in ["Picture...", "Tilt Video..."] {
                assert_eq!(
                    state_of(&ui, label),
                    (Some(false), locked.clone()),
                    "{label}, simple {simple}"
                );
            }
        }
    });
}

#[test]
fn a_menu_goes_with_its_button() {
    on_ui_thread(|| {
        let ui = narrow_picture(0);
        press(&ui, "Show Overlays");
        assert!(exists(&ui, "Show Menu"));
        for width in [1000.0, 800.0] {
            ui.set_view_w(width);
            pump(0);
            assert!(!exists(&ui, "Show Menu"), "width {width}");
        }
        press(&ui, "Show Overlays");
        assert!(exists(&ui, "Show Menu"));
        for height in [90.0, 700.0] {
            ui.set_view_h(height);
            pump(0);
            assert!(!exists(&ui, "Show Menu"), "height {height}");
        }

        press(&ui, "View");
        assert!(exists(&ui, "View Menu"));
        for width in [1100.0, 800.0] {
            ui.set_view_w(width);
            pump(0);
            assert!(!exists(&ui, "View Menu"), "width {width}");
        }
        for (opener, menu) in [("View", "View Menu"), ("Export", "Export Menu")] {
            ui.global::<SolidPreviewModel>().set_view_mode(0);
            pump(0);
            press(&ui, opener);
            assert!(exists(&ui, menu));
            ui.global::<SolidPreviewModel>().set_view_mode(3);
            pump(0);
            assert!(!exists(&ui, menu), "{opener} in the Diagram");
            ui.global::<SolidPreviewModel>().set_view_mode(0);
            pump(0);
            assert!(!exists(&ui, menu), "{opener} on the way back");
        }
    });
}

#[test]
fn the_show_menu_lists_what_the_picture_offers() {
    on_ui_thread(|| {
        let rows: [(i32, i32, bool, &[&str]); 5] = [
            (0, 1, true, &KINDS),
            (
                0,
                1,
                false,
                &["Tint preform faces", "Snap", "Surface Finish", "Slice", "Pick Meet"],
            ),
            (1, 1, true, &["Crystal Axis", "Surface Finish"]),
            (3, 1, true, &["Snap", "Crystal Axis"]),
            (0, 2, true, &["Tint preform faces", "Crystal Axis"]),
        ];
        for (mode, owner, axis, listed) in rows {
            let ui = narrow_picture(mode);
            ui.global::<ViewportModel>().set_view_owner(owner);
            ui.global::<SettingsModel>()
                .set_c_axis_override_available(axis);
            pump(0);
            press(&ui, "Show Overlays");
            let on = ui.global::<ShowState>().get_on();
            let mut last = f32::MIN;
            for (kind, label) in KINDS.into_iter().enumerate() {
                let row = format!("mode {mode}, owner {owner}, axis {axis}, {label}");
                assert_eq!(exists(&ui, label), listed.contains(&label), "{row}");
                if listed.contains(&label) {
                    let entry = find(&ui, AccessibleRole::Button, label);
                    assert_eq!(entry.accessible_checked(), on.row_data(kind), "{row}");
                    let top = entry.absolute_position().y;
                    assert!(top > last, "{row}: out of order");
                    last = top;
                }
            }
        }
    });
}

/// `count` tiers named "P1" and on.
fn set_tiers(ui: &SolidViewportUnit, count: usize) {
    let tiers: Vec<EditorTierItem> = (1..=count)
        .map(|number| EditorTierItem {
            name: format!("P{number}").into(),
            ..EditorTierItem::default()
        })
        .collect();
    ui.global::<EditorModel>()
        .set_tiers(ModelRc::new(VecModel::from(tiers)));
}

#[test]
fn a_pick_is_marked_only_when_the_tier_changes() {
    on_ui_thread(|| {
        let ui = picture(0);
        let editor = ui.global::<EditorModel>();
        editor.set_selected_tier_index(1);
        editor.set_user_pick_serial(7);
        for (tier, serial) in [(2, 8), (2, 8), (-1, 9), (-1, 9)] {
            editor.invoke_pick_tier(tier);
            assert_eq!(
                (editor.get_selected_tier_index(), editor.get_user_pick_serial()),
                (tier, serial)
            );
        }
    });
}

#[test]
fn every_key_that_steps_the_tiers_marks_the_pick() {
    on_ui_thread(|| {
        // (tiers, view owner, start, key, index afterwards, raises of the pick serial)
        let rows = [
            (15, 1, -1, Key::DownArrow, 0, 1),
            (15, 1, -1, Key::UpArrow, 14, 1),
            (15, 1, 3, Key::DownArrow, 4, 1),
            (15, 1, 3, Key::UpArrow, 2, 1),
            (15, 1, 3, Key::PageDown, 13, 1),
            (15, 1, 13, Key::PageDown, 14, 1),
            (15, 1, 3, Key::PageUp, 0, 1),
            (15, 1, 14, Key::DownArrow, 14, 0),
            (15, 1, 0, Key::UpArrow, 0, 0),
            (0, 1, -1, Key::DownArrow, -1, 0),
            (15, 2, 3, Key::DownArrow, 3, 0),
        ];
        for (row, (count, owner, start, key, index, raised)) in rows.into_iter().enumerate() {
            let ui = picture(0);
            set_tiers(&ui, count);
            ui.global::<ViewportModel>().set_view_owner(owner);
            // One click gives the picture the keyboard.
            let pointer = Pointer { ui: &ui };
            pointer.to(500.0, 350.0);
            pointer.down(PointerEventButton::Left);
            pointer.up(PointerEventButton::Left);
            pump(600);
            let editor = ui.global::<EditorModel>();
            editor.set_selected_tier_index(start);
            editor.set_user_pick_serial(0);
            let text = SharedString::from(key);
            ui.window()
                .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            ui.window()
                .dispatch_event(WindowEvent::KeyReleased { text });
            pump(0);
            assert_eq!(
                (editor.get_selected_tier_index(), editor.get_user_pick_serial()),
                (index, raised),
                "row {row}"
            );
        }
    });
}

#[test]
fn the_banners_select_through_the_same_function() {
    on_ui_thread(|| {
        let ui = picture(0);
        let editor = ui.global::<EditorModel>();
        editor.set_enabled(true);
        set_tiers(&ui, 3);
        let verdict = ui.global::<VerdictModel>();
        let reason = VerdictReasonData {
            level: 2,
            tier: 1,
            text: "P2 leaks light.".into(),
            ..VerdictReasonData::default()
        };
        verdict.set_reasons(ModelRc::new(VecModel::from(vec![reason])));
        verdict.set_level(2);
        pump(0);
        press(&ui, "Select P2");
        assert_eq!(
            (editor.get_selected_tier_index(), editor.get_user_pick_serial()),
            (1, 1)
        );

        verdict.set_level(0);
        verdict.set_vanish_notice_shown(true);
        verdict.set_vanish_notice_tier(2);
        verdict.set_vanish_notice_tier_label("P3".into());
        pump(600);
        press(&ui, "Select P3");
        assert_eq!(
            (editor.get_selected_tier_index(), editor.get_user_pick_serial()),
            (2, 2)
        );
    });
}

/// A guide of one step, which unlocks the advanced group when `advanced` says so.
fn one_step_guide(ui: &SolidViewportUnit, advanced: bool, open: bool) {
    let mut step = GuideStepData::default();
    step.allow.advanced = advanced;
    let guide = ui.global::<GuideModel>();
    guide.set_steps(ModelRc::new(VecModel::from(vec![step])));
    guide.set_open(open);
}

#[test]
fn the_export_menu_offers_the_tilt_video_in_both_interfaces() {
    on_ui_thread(|| {
        // Simple interface, guide open, guide unlocks the advanced group, entry on.
        let rows = [
            (true, false, false, true),
            (false, false, false, true),
            (true, true, false, false),
            (false, true, false, false),
            (true, true, true, true),
        ];
        for (simple, open, advanced, on) in rows {
            let ui = narrow_picture(0);
            ui.global::<PreferencesModel>().set_simple_mode(simple);
            one_step_guide(&ui, advanced, open);
            pump(0);
            press(&ui, "Export");
            let said = if on {
                TILT_HINT.to_owned()
            } else {
                ui.global::<GuideModel>().get_locked_hint().to_string()
            };
            let row = format!("simple {simple}, guide {open}, advanced {advanced}");
            assert_eq!(state_of(&ui, "Tilt Video..."), (Some(on), said), "{row}");
            keys(&ui, "Escape");
            pump(0);
            assert!(!exists(&ui, "Export Menu"), "{row}");
        }

        let ui = narrow_picture(0);
        ui.global::<PreferencesModel>().set_simple_mode(true);
        pump(0);
        press(&ui, "Export");
        press(&ui, "Tilt Video...");
        assert!(ui.global::<TiltModel>().get_dialog_open());
        assert!(!exists(&ui, "Export Menu"));
    });
}
