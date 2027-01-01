//! Every way out of the Design sheet applies its typed texts first, the fields show the draft
//! or the design's text, and the printed chips fit the card.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, DesignSheetModel, DesignSheetUnit, EditorModel, ElementHandle,
    KeyboardModel, ParametersModel, PreferencesModel, RiFieldModel, TypedDrafts, ViewportModel,
    click, exists, find, find_id, holds_focus, keys, on_ui_thread, pump, type_text, wheel,
};
use slint::ComponentHandle;

use super::{card, is_open, open, scroll_to_the_end};
use crate::{
    drafts::{Drafts, answer_drafts},
    scrolling::{scroll_to, turn_down},
};

/// The typed texts of the sheet in the order of the owner table.
const IDS: [&str; 11] = [
    "design-title",
    "design-headers",
    "design-footnotes",
    "index-offset",
    "printed-vol-w3",
    "printed-lw",
    "printed-cw",
    "printed-pw",
    "printed-hw",
    "ri-low",
    "ri-high",
];
const CHIP: &str = "Material: Quartz";
const CHIP_ID: &str = "DesignSheet::material-chip-l136";

struct Rig {
    ui: DesignSheetUnit,
    drafts: Drafts,
    gear: Calls<String>,
}

impl Rig {
    /// The Advanced interface with the gear and the material answered.
    fn new() -> Self {
        let ui = DesignSheetUnit::new().expect("the unit is built");
        let drafts = answer_drafts(&ui);
        ui.global::<PreferencesModel>().set_simple_mode(false);
        ui.global::<ViewportModel>()
            .set_job_material_name("Quartz".into());
        super::gear_segments(&ui);
        let gear = Calls::default();
        let sink = gear.sink();
        ui.global::<EditorModel>()
            .on_gear_apply(move |teeth| {
                sink(teeth.to_string());
                true
            });
        Self { ui, drafts, gear }
    }

    /// The control `label`, brought into view from the top of the sheet.
    fn reach(&self, role: AccessibleRole, label: &str) -> ElementHandle {
        wheel(&card(&self.ui), 4000.0);
        pump(500);
        scroll_to(&self.ui, "DesignSheet::card", label);
        // A query also finds a control of which only an edge shows; a press on its center would
        // then land under the card and close the sheet.
        let sheet = card(&self.ui);
        let bottom = sheet.absolute_position().y + sheet.size().height;
        for _ in 0..20 {
            let control = find(&self.ui, role, label);
            if control.absolute_position().y + control.size().height <= bottom {
                break;
            }
            turn_down(&self.ui, "DesignSheet::card");
        }
        find(&self.ui, role, label)
    }

    /// Types `text` over what the field `label` holds, without Enter.
    fn type_into(&self, label: &str, text: &str) {
        pump(600);
        click(&self.reach(AccessibleRole::TextInput, label));
        keys(&self.ui, "Ctrl+A");
        type_text(&self.ui, text);
        pump(0);
    }

    fn click_control(&self, role: AccessibleRole, label: &str) {
        pump(600);
        click(&self.reach(role, label));
        pump(0);
    }

    /// Stages a text for `id` as if it had been typed.
    fn stage(&self, id: &str) {
        self.ui
            .global::<TypedDrafts>()
            .invoke_stage(id.into(), "x".into(), "".into());
    }

    fn discard(&self, id: &str) {
        self.ui.global::<TypedDrafts>().invoke_discard(id.into());
    }

    fn call_home(&self) {
        self.ui.global::<KeyboardModel>().invoke_call_home();
        pump(0);
    }

    /// The way out number `way`.
    fn leave(&self, way: usize) {
        match way {
            1 => self.click_control(AccessibleRole::Button, "Close Design Settings"),
            2 => {
                self.reach(AccessibleRole::Button, "Close Design Settings");
                self.call_home();
                keys(&self.ui, "Tab");
                keys(&self.ui, "Space");
            }
            3 => self
                .reach(AccessibleRole::Button, "Close Design Settings")
                .invoke_accessible_default_action(),
            4 => {
                self.call_home();
                keys(&self.ui, "Escape");
            }
            5 => {
                pump(600);
                click(&find_id(&self.ui, "DesignSheetUnit::behind"));
            }
            6 => self.click_control(AccessibleRole::Button, "Edit in Stone Tab"),
            7 => self.click_control(AccessibleRole::Button, CHIP),
            8 => {
                self.reach(AccessibleRole::Button, CHIP);
                self.call_home();
                for _ in 0..40 {
                    keys(&self.ui, "Tab");
                    if holds_focus(&self.ui, CHIP_ID) {
                        break;
                    }
                }
                assert!(holds_focus(&self.ui, CHIP_ID), "the chip takes the keyboard");
                keys(&self.ui, "Space");
            }
            9 => self
                .reach(AccessibleRole::Button, CHIP)
                .invoke_accessible_default_action(),
            _ => self.click_control(AccessibleRole::RadioButton, "80"),
        }
        pump(0);
    }

    fn tiers(&self) {
        self.ui.global::<ParametersModel>().invoke_show_panel(0);
        pump(0);
    }
}

#[test]
fn every_way_out_applies_all_texts_of_the_sheet_first() {
    on_ui_thread(|| {
        let rig = Rig::new();
        let parameters = rig.ui.global::<ParametersModel>();
        let editor = rig.ui.global::<EditorModel>();
        let weak = rig.ui.as_weak();
        rig.drafts.on_saved("design-title", move |text| {
            if let Some(ui) = weak.upgrade() {
                ui.global::<EditorModel>().set_design_title(text.into());
            }
        });
        for way in 1..=10 {
            editor.set_design_title("".into());
            rig.tiers();
            open(&rig.ui);
            let typed = format!("Out {way}");
            rig.type_into("Design Title", &typed);
            rig.drafts.take_commits();

            rig.leave(way);

            let applied: Vec<String> = rig
                .drafts
                .take_commits()
                .into_iter()
                .filter_map(|(id, again)| again.then_some(id))
                .collect();
            assert_eq!(applied, IDS, "way {way}");
            assert_eq!(editor.get_design_title().as_str(), typed, "way {way}");
            assert!(!is_open(&rig.ui), "way {way}");
            if (6..=9).contains(&way) {
                assert_eq!(parameters.get_active_tab(), 0, "way {way}");
                assert!(!parameters.get_tiers_shown(), "way {way}");
            }
            let gear = rig.gear.take();
            if way == 10 {
                assert_eq!(gear, ["80"]);
            } else {
                assert!(gear.is_empty(), "way {way}");
            }
        }
    });
}

#[test]
fn a_refused_text_holds_the_sheet_and_stops_the_way_out() {
    on_ui_thread(|| {
        let rig = Rig::new();
        rig.ui.global::<RiFieldModel>().set_source_index(3);
        let model = rig.ui.global::<DesignSheetModel>();
        rig.tiers();
        open(&rig.ui);

        for id in IDS {
            rig.drafts.refuse(id, "No.");
            rig.stage(id);
            rig.drafts.take_commits();
            rig.leave(1);
            let last = rig.drafts.take_commits().pop().map(|(last, _)| last);
            assert_eq!(last.as_deref(), Some(id));
            assert!(model.get_open(), "{id}");
            rig.discard(id);
        }

        rig.stage("index-offset");
        for way in [4, 5, 6, 7, 10] {
            rig.leave(way);
            assert!(model.get_open(), "way {way}");
            assert!(
                rig.ui.global::<ParametersModel>().get_tiers_shown(),
                "way {way}"
            );
            assert!(rig.gear.take().is_empty(), "way {way}");
        }

        let field = rig.reach(AccessibleRole::TextInput, "Index offset (teeth)");
        field.invoke_accessible_default_action();
        pump(0);
        keys(&rig.ui, "Escape");
        pump(0);
        let shown = find(&rig.ui, AccessibleRole::TextInput, "Index offset (teeth)");
        assert_eq!(shown.accessible_value().as_deref(), Some("0.0"));
        rig.leave(1);
        assert!(!model.get_open());
    });
}

#[test]
fn the_typed_range_survives_the_close_button_and_ends_with_another_source() {
    on_ui_thread(|| {
        let rig = Rig::new();
        let range = rig.ui.global::<RiFieldModel>();
        range.set_source_index(3);
        let chosen = Calls::<i32>::default();
        let sink = chosen.sink();
        range.on_source_chosen(sink);
        let written = Calls::<String>::default();
        let sink = written.sink();
        rig.drafts
            .on_saved("ri-low", move |text| sink(text.to_owned()));

        open(&rig.ui);
        rig.type_into("Lowest RI", "1.63");
        rig.drafts.take_commits();
        rig.leave(1);
        let commits = rig.drafts.take_commits();
        assert!(commits.contains(&("ri-low".to_owned(), true)));
        assert_eq!(written.take(), ["1.63"]);

        open(&rig.ui);
        rig.type_into("Lowest RI", "x");
        drop(rig.drafts.discarded.take());
        rig.click_control(AccessibleRole::RadioButton, "RI Range Off");
        assert_eq!(rig.drafts.discarded.take(), ["ri-low", "ri-high"]);
        assert_eq!(chosen.take(), [0]);
        assert!(written.take().is_empty(), "the dropped text is not applied");

        rig.type_into("Lowest RI", "1.7");
        drop(rig.drafts.discarded.take());
        rig.click_control(AccessibleRole::RadioButton, "RI Range Typed by Hand");
        assert_eq!(rig.drafts.discarded.take(), [] as [String; 0]);
        assert_eq!(chosen.take(), [3]);
    });
}

#[test]
fn the_sheet_shows_the_design_after_a_refusal_and_after_an_undo() {
    on_ui_thread(|| {
        const REASON: &str = "L/W 'abc' is not a number.";
        const LENGTH: &str = "Printed Length over Width";
        let rig = Rig::new();
        let editor = rig.ui.global::<EditorModel>();
        editor.set_printed_lw_text("1.05".into());
        editor.set_design_title("Old".into());
        let weak = rig.ui.as_weak();
        rig.drafts.on_saved("design-title", move |text| {
            if let Some(ui) = weak.upgrade() {
                ui.global::<EditorModel>().set_design_title(text.into());
            }
        });
        let shown = |label: &str| {
            rig.reach(AccessibleRole::TextInput, label)
                .accessible_value()
                .unwrap_or_default()
                .to_string()
        };
        open(&rig.ui);

        rig.drafts.refuse("printed-lw", REASON);
        rig.type_into(LENGTH, "abc");
        keys(&rig.ui, "Return");
        pump(0);
        let field = find(&rig.ui, AccessibleRole::TextInput, LENGTH);
        assert_eq!(field.accessible_value().as_deref(), Some("abc"));
        assert_eq!(field.accessible_description().as_deref(), Some(REASON));
        scroll_to_the_end(&rig.ui);
        assert!(exists(&rig.ui, REASON), "the sentence stands under the chips");

        keys(&rig.ui, "Escape");
        pump(0);
        assert!(!exists(&rig.ui, REASON));
        assert_eq!(shown(LENGTH), "1.05");
        assert!(is_open(&rig.ui));

        rig.type_into("Design Title", "New");
        keys(&rig.ui, "Return");
        pump(0);
        assert_eq!(editor.get_design_title().as_str(), "New");
        editor.set_design_title("Old".into());
        pump(0);
        assert_eq!(shown("Design Title"), "Old");

        rig.drafts.take_commits();
        rig.type_into("Index offset (teeth)", "2");
        keys(&rig.ui, "Return");
        pump(0);
        let applied: Vec<String> = rig
            .drafts
            .take_commits()
            .into_iter()
            .filter_map(|(id, again)| again.then_some(id))
            .collect();
        assert_eq!(applied, ["index-offset"]);
        assert_eq!(editor.get_design_title().as_str(), "Old");
    });
}

#[test]
fn the_rows_of_the_design_sheet_end_inside_it() {
    on_ui_thread(|| {
        const FIGURES: [&str; 5] = [
            "Printed Volume over Width Cubed",
            "Printed Length over Width",
            "Printed Crown Height over Width",
            "Printed Pavilion Height over Width",
            "Printed Total Height over Width",
        ];
        let rig = Rig::new();
        let editor = rig.ui.global::<EditorModel>();
        rig.ui.global::<RiFieldModel>().set_source_index(0);
        let right = |element: &ElementHandle| element.absolute_position().x + element.size().width;
        let title_edge = || right(&rig.reach(AccessibleRole::TextInput, "Design Title"));

        open(&rig.ui);
        let without = title_edge();
        keys(&rig.ui, "Escape");
        pump(0);

        editor.set_printed_vol_w3_text("1.0523".into());
        editor.set_printed_lw_text("1.0523".into());
        editor.set_printed_cw_text("1.0523".into());
        editor.set_printed_pw_text("1.0523".into());
        editor.set_printed_hw_text("1.0523".into());
        open(&rig.ui);
        scroll_to_the_end(&rig.ui);
        let sheet = card(&rig.ui);
        let limit = right(&sheet) - 22.0;
        let rows: Vec<f32> = FIGURES
            .iter()
            .map(|label| {
                let field = find(&rig.ui, AccessibleRole::TextInput, label);
                assert!(right(&field) <= limit + 0.5, "{label}");
                field.absolute_position().y
            })
            .collect();
        assert!((rows[0] - rows[1]).abs() < 0.5, "{rows:?}");
        assert!((rows[2] - rows[3]).abs() < 0.5, "{rows:?}");
        assert!(rows[2] > rows[0] && rows[4] > rows[2], "{rows:?}");
        assert!((title_edge() - without).abs() < 0.5);
    });
}
