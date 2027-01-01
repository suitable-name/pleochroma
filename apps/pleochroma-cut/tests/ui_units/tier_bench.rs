//! The editor view over tiers the test answers itself: row 0 first, identities "id-<code>".

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, EditorModel, EditorTierItem, EditorViewUnit, ElementHandle,
    KeyboardHolder, KeyboardModel, TierCommit, TierTableEntry, TierTableRowKind, TypedDrafts,
    click, find, keyboard_is_held, keys, pump, right_click, type_text,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel, Weak, platform::Key};
use std::rc::Rc;

/// The models the answers change.
#[derive(Clone, Default)]
struct Rows {
    tiers: Rc<VecModel<EditorTierItem>>,
    table: Rc<VecModel<TierTableEntry>>,
    identities: Rc<VecModel<SharedString>>,
}

fn shown_angle(angle: &str) -> SharedString {
    angle
        .parse::<f64>()
        .map_or_else(|_| angle.into(), |angle| format!("{angle:.2}").into())
}

impl Rows {
    fn push(&self, code: &str, angle: &str, kind: i32) {
        let row = i32::try_from(self.tiers.row_count()).expect("few rows");
        let block = match code.chars().next() {
            Some('P') => "Pavilion",
            Some('G') => "Girdle",
            _ => "Crown",
        };
        self.identities.push(format!("id-{code}").into());
        self.tiers.push(EditorTierItem {
            index: row,
            code: code.into(),
            angle_deg: shown_angle(angle),
            angle_full: angle.into(),
            block: block.into(),
            kind,
            table_row: row,
            ..EditorTierItem::default()
        });
        self.table.push(TierTableEntry {
            kind: TierTableRowKind::Tier,
            tier: row,
            ..TierTableEntry::default()
        });
    }

    /// Changes the multi-select flags and counts them.
    fn select_rows(&self, ui: &EditorViewUnit, change: impl Fn(usize, bool) -> bool) {
        let mut count = 0;
        for row in 0..self.tiers.row_count() {
            let Some(mut item) = self.tiers.row_data(row) else {
                continue;
            };
            item.multi_selected = change(row, item.multi_selected);
            count += i32::from(item.multi_selected);
            self.tiers.set_row_data(row, item);
        }
        ui.global::<EditorModel>().set_multi_selected_count(count);
    }
}

fn upgrade(weak: &Weak<EditorViewUnit>) -> EditorViewUnit {
    weak.upgrade().expect("the unit is there")
}

fn answer_form(ui: &EditorViewUnit, rows: &Rows, saved: &Calls<(i32, String)>) {
    let model = ui.global::<EditorModel>();
    let identities = Rc::clone(&rows.identities);
    model.on_tier_form_row(move |identity| {
        identities
            .iter()
            .position(|other| other == identity)
            .and_then(|row| i32::try_from(row).ok())
            .unwrap_or(-1)
    });
    let (weak, rows, sink) = (ui.as_weak(), rows.clone(), saved.sink());
    let revisions = std::cell::Cell::new(0_u32);
    model.on_save_tier(move |row, angle, _, _, _, _| {
        let ui = upgrade(&weak);
        let model = ui.global::<EditorModel>();
        sink((row, angle.to_string()));
        if !angle.parse::<f64>().is_ok_and(|angle| angle.abs() <= 90.0) {
            model.set_tier_form_error(format!("Angle {angle} exceeds 90 degrees.").into());
            model.set_tier_form_error_field("angle".into());
            return;
        }
        if let Ok(row) = usize::try_from(row) {
            let mut item = rows.tiers.row_data(row).expect("the row");
            item.angle_deg = shown_angle(&angle);
            item.angle_full = angle;
            rows.tiers.set_row_data(row, item);
        } else {
            let code = format!("N{}", rows.tiers.row_count());
            rows.push(&code, &angle, 0);
            let last = i32::try_from(rows.tiers.row_count() - 1).unwrap_or(-1);
            model.set_selected_tier_index(last);
        }
        revisions.set(revisions.get() + 1);
        model.set_tier_form_revision(revisions.get().to_string().into());
    });
    model.on_add_concave_tier({
        let weak = ui.as_weak();
        move || upgrade(&weak).global::<EditorModel>().invoke_begin_new_tier(true)
    });
}

/// What the app's navigation does to the editor's models when the Tier form is asked for.
fn answer_navigation(ui: &EditorViewUnit) {
    let weak = ui.as_weak();
    ui.global::<EditorModel>().on_show_tier_form(move || {
        let ui = upgrade(&weak);
        let model = ui.global::<EditorModel>();
        model.set_inspector_tab(0);
        model.set_inspector_collapsed(false);
        model.set_tier_table_collapsed(false);
        model.invoke_request_pane(1);
    });
}

fn answer_settling(ui: &EditorViewUnit, refused: &Calls<String>) {
    let (weak, sink) = (ui.as_weak(), refused.sink());
    ui.global::<TypedDrafts>().on_settle_removed(move || {
        let ui = upgrade(&weak);
        let model = ui.global::<EditorModel>();
        if model.get_tier_form_error().is_empty() && ui.global::<TierCommit>().invoke_settle() == 2
        {
            sink(model.get_tier_form_error().to_string());
        }
    });
    let weak = ui.as_weak();
    ui.global::<KeyboardModel>().on_holder(move || {
        if keyboard_is_held(&upgrade(&weak)) {
            KeyboardHolder::Control
        } else {
            KeyboardHolder::Nothing
        }
    });
}

fn answer_rows(ui: &EditorViewUnit, rows: &Rows, calls: &Calls<String>) {
    let model = ui.global::<EditorModel>();
    let (weak, held, sink) = (ui.as_weak(), rows.clone(), calls.sink());
    model.on_toggle_multi_select(move |row| {
        sink(format!("toggle {row}"));
        held.select_rows(&upgrade(&weak), |at, on| {
            on != (usize::try_from(row) == Ok(at))
        });
    });
    let (weak, held, sink) = (ui.as_weak(), rows.clone(), calls.sink());
    model.on_set_multi_select(move |row, ticked| {
        sink(format!("tick {row} {ticked}"));
        held.select_rows(&upgrade(&weak), |at, on| {
            if usize::try_from(row) == Ok(at) {
                ticked
            } else {
                on
            }
        });
    });
    let (weak, held, sink) = (ui.as_weak(), rows.clone(), calls.sink());
    model.on_select_tier_range(move |to| {
        sink(format!("range {to}"));
        let ui = upgrade(&weak);
        let from = ui.global::<EditorModel>().get_selected_tier_index();
        let from = if from < 0 { to } else { from };
        let (low, high) = (from.min(to), from.max(to));
        held.select_rows(&ui, |at, _| {
            i32::try_from(at).is_ok_and(|at| (low..=high).contains(&at))
        });
    });
    let sink = calls.sink();
    model.on_remove_tier(move |row| sink(format!("remove {row}")));
    let sink = calls.sink();
    model.on_duplicate_tier(move |row| sink(format!("duplicate {row}")));
    let sink = calls.sink();
    model.on_nudge_angle(move |row, _| sink(format!("nudge {row}")));
    let sink = calls.sink();
    model.on_move_tier(move |row, _| sink(format!("move {row}")));
}

/// The editor view and what it asked for. `calls` holds every other row callback as text.
pub struct TierBench {
    pub ui: EditorViewUnit,
    pub saved: Calls<(i32, String)>,
    pub refused: Calls<String>,
    pub calls: Calls<String>,
}

impl TierBench {
    /// P1 41, G1 90, C1 35, C2 30 and the table at 0; Advanced, nothing selected.
    pub fn new() -> Self {
        Self::of(&[
            ("P1", "41", 0),
            ("G1", "90", 0),
            ("C1", "35", 0),
            ("C2", "30", 0),
            ("T", "0", 0),
        ])
    }

    /// Code, angle and kind (0 flat, 1 concave) of each row.
    pub fn of(tiers: &[(&str, &str, i32)]) -> Self {
        let ui = EditorViewUnit::new().expect("the unit is built");
        let rows = Rows::default();
        for &(code, angle, kind) in tiers {
            rows.push(code, angle, kind);
        }
        let (saved, refused, calls) = (Calls::default(), Calls::default(), Calls::default());
        answer_form(&ui, &rows, &saved);
        answer_navigation(&ui);
        answer_settling(&ui, &refused);
        answer_rows(&ui, &rows, &calls);
        let model = ui.global::<EditorModel>();
        model.set_enabled(true);
        model.set_has_design(true);
        model.set_tiers(ModelRc::from(Rc::clone(&rows.tiers)));
        model.set_table_rows(ModelRc::from(Rc::clone(&rows.table)));
        model.set_tier_form_identities(ModelRc::from(Rc::clone(&rows.identities)));
        model.set_tier_form_revision("0".into());
        pump(0);
        Self {
            ui,
            saved,
            refused,
            calls,
        }
    }

    fn item(&self, row: usize) -> EditorTierItem {
        self.ui
            .global::<EditorModel>()
            .get_tiers()
            .row_data(row)
            .expect("the row")
    }

    /// The angle cell of the row.
    pub fn cell(&self, row: usize) -> ElementHandle {
        let label = format!("Angle {} degrees", self.item(row).angle_deg);
        find(&self.ui, AccessibleRole::Button, &label)
    }

    pub fn right_click(at: &ElementHandle) {
        right_click(at);
        pump(600);
    }

    /// Clicks with the key held down.
    pub fn click_with(&self, at: &ElementHandle, held: Key) {
        let text = SharedString::from(held);
        self.ui
            .window()
            .dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
        click(at);
        self.ui
            .window()
            .dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
        pump(600);
    }

    /// The number of tiers.
    pub fn rows(&self) -> i32 {
        i32::try_from(self.ui.global::<EditorModel>().get_tiers().row_count()).unwrap_or(-1)
    }

    /// `angle_full` of the row.
    pub fn angle(&self, row: usize) -> String {
        self.item(row).angle_full.into()
    }

    /// The cutter's pick of a row.
    pub fn pick(&self, row: i32) {
        let model = self.ui.global::<EditorModel>();
        model.set_user_pick_serial(model.get_user_pick_serial() + 1);
        model.set_selected_tier_index(row);
        pump(0);
    }

    pub fn angle_field(&self) -> ElementHandle {
        find(&self.ui, AccessibleRole::TextInput, "Angle in Degrees")
    }

    /// Replaces the text of the Angle field as typing does, without Enter.
    pub fn type_angle(&self, text: &str) {
        self.angle_field().invoke_accessible_default_action();
        keys(&self.ui, "Ctrl+A");
        type_text(&self.ui, text);
    }

    /// A press with its pause, so that two presses are no double click.
    pub fn press(&self, role: AccessibleRole, label: &str) {
        click(&find(&self.ui, role, label));
        pump(600);
    }

    pub fn preset_from_menu(&self) {
        self.press(AccessibleRole::Button, "More Ways to Add a Tier");
        self.press(
            AccessibleRole::Button,
            "Girdle Facet Preset (90\u{b0}, Scale = 1)",
        );
    }
}
