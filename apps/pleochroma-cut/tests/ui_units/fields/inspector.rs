//! The Tier forms of the inspector: the draft notice. The new-tier starts are in `new_tier`, the
//! concave form in `concave`.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ConcaveFormData, EditorInspectorUnit, EditorModel, EditorTierItem,
    TierCommit, TierDraft, TierDraftUnit, click, exists, find, keys, on_ui_thread, pump, type_text,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{cell::RefCell, rc::Rc};

mod choice;
mod concave;
mod concave_gap;
mod new_tier;

const ANGLE: &str = "Angle in Degrees";

#[test]
fn a_change_of_the_form_asks_for_the_bar_again() {
    on_ui_thread(|| {
        let ui = TierDraftUnit::new().expect("the unit");
        let calls = Calls::<()>::default();
        let sink = calls.sink();
        ui.global::<EditorModel>()
            .on_angle_live_preview(move || sink(()));
        pump(0);
        let _initial = calls.take();
        let draft = ui.global::<TierDraft>();
        let asked = || {
            pump(0);
            calls.take().len()
        };

        draft.set_tier_angle("41.5".into());
        assert_eq!(asked(), 1, "the angle");
        draft.set_tier_name("P4".into());
        assert_eq!(asked(), 1, "the name");
        draft.set_loaded_tier_index(2);
        assert_eq!(asked(), 1, "the row");
        draft.set_loaded_tier_identity("a".into());
        assert_eq!(asked(), 1, "the tier");
        ui.global::<EditorModel>()
            .set_effective_ri_text("1.76".into());
        assert_eq!(asked(), 1, "the index");
        draft.set_tier_angle("41.5".into());
        assert_eq!(asked(), 0, "the same value");
        draft.set_tier_indices("0, 24".into());
        assert_eq!(asked(), 0, "another field");
    });
}

/// The design behind the inspector: the tier rows and what Rust would answer for them.
struct Tiers {
    rows: Rc<VecModel<EditorTierItem>>,
    state: RefCell<State>,
}

#[derive(Default)]
struct State {
    identities: Vec<SharedString>,
    concave: Vec<Option<ConcaveFormData>>,
    revision: u32,
    next_id: u32,
    saves: u32,
    concave_saves: u32,
}

fn flat(angle: &str) -> EditorTierItem {
    EditorTierItem {
        kind: 0,
        angle_deg: angle.into(),
        angle_full: angle.into(),
        ..EditorTierItem::default()
    }
}

fn concave_row(data: &ConcaveFormData) -> EditorTierItem {
    EditorTierItem {
        kind: 1,
        angle_deg: data.angle_deg.clone(),
        angle_full: data.angle_deg.clone(),
        name: data.name.clone(),
        ..EditorTierItem::default()
    }
}

fn concave_data(angle: &str) -> ConcaveFormData {
    ConcaveFormData {
        angle_deg: angle.into(),
        indices: "0, 24".into(),
        tool: "CYL".into(),
        diameter_ratio: "0.25".into(),
        ..ConcaveFormData::default()
    }
}

impl Tiers {
    fn publish(&self, ui: &EditorInspectorUnit) {
        let state = self.state.borrow();
        let model = ui.global::<EditorModel>();
        model.set_tier_form_identities(ModelRc::new(VecModel::from(state.identities.clone())));
        model.set_tier_form_revision(state.revision.to_string().into());
    }

    fn append(&self, ui: &EditorInspectorUnit, row: EditorTierItem, data: Option<ConcaveFormData>) {
        {
            let mut state = self.state.borrow_mut();
            state.next_id += 1;
            let identity = format!("{}:row:0", state.next_id);
            state.identities.push(identity.into());
            state.concave.push(data);
            state.revision += 1;
        }
        self.rows.push(row);
        self.publish(ui);
    }

    fn push_flat(&self, ui: &EditorInspectorUnit, angle: &str) {
        self.append(ui, flat(angle), None);
    }

    fn push_concave(&self, ui: &EditorInspectorUnit, angle: &str) {
        let data = concave_data(angle);
        self.append(ui, concave_row(&data), Some(data));
    }

    fn remove(&self, ui: &EditorInspectorUnit, row: usize) {
        {
            let mut state = self.state.borrow_mut();
            state.identities.remove(row);
            state.concave.remove(row);
            state.revision += 1;
        }
        self.rows.remove(row);
        self.publish(ui);
    }

    /// An edit of the design behind the form's back.
    fn set_angle(&self, ui: &EditorInspectorUnit, row: usize, angle: &str) {
        let mut item = self.rows.row_data(row).expect("the row");
        item.angle_deg = angle.into();
        item.angle_full = angle.into();
        self.rows.set_row_data(row, item);
        {
            let mut state = self.state.borrow_mut();
            if let Some(data) = state.concave[row].as_mut() {
                data.angle_deg = angle.into();
            }
            state.revision += 1;
        }
        self.publish(ui);
    }

    fn angle(&self, row: usize) -> String {
        self.rows.row_data(row).expect("the row").angle_full.into()
    }

    fn saves(&self) -> (u32, u32) {
        let state = self.state.borrow();
        (state.saves, state.concave_saves)
    }
}

fn refuse(ui: &EditorInspectorUnit, message: &str, field: &str) {
    let model = ui.global::<EditorModel>();
    model.set_tier_form_error(message.into());
    model.set_tier_form_error_field(field.into());
}

fn connect(ui: &EditorInspectorUnit, tiers: &Rc<Tiers>) {
    let model = ui.global::<EditorModel>();
    model.set_tiers(ModelRc::from(Rc::clone(&tiers.rows)));
    let found = Rc::clone(tiers);
    model.on_tier_form_row(move |identity| {
        let state = found.state.borrow();
        state
            .identities
            .iter()
            .position(|other| *other == identity)
            .and_then(|row| i32::try_from(row).ok())
            .unwrap_or(-1)
    });
    let data_of = Rc::clone(tiers);
    model.on_concave_form_data(move |row| {
        let state = data_of.state.borrow();
        usize::try_from(row)
            .ok()
            .and_then(|row| state.concave.get(row).cloned().flatten())
            .unwrap_or_default()
    });
    let saved = Rc::clone(tiers);
    let weak = ui.as_weak();
    model.on_save_tier(move |row, angle, kind, text, name, indices| {
        let ui = weak.upgrade().expect("the unit is there");
        saved.state.borrow_mut().saves += 1;
        if angle.parse::<f64>().is_ok_and(|angle| angle.abs() > 90.0) {
            refuse(&ui, "The angle exceeds 90 degrees.", "angle");
            return;
        }
        let mut item = flat(&angle);
        item.constraint_kind = kind;
        item.constraint_text = text;
        item.name = name;
        item.indices_full = indices;
        if let Ok(row) = usize::try_from(row) {
            saved.rows.set_row_data(row, item);
            saved.state.borrow_mut().revision += 1;
            saved.publish(&ui);
        } else {
            saved.append(&ui, item, None);
            let last = i32::try_from(saved.rows.row_count() - 1).unwrap_or(-1);
            ui.global::<EditorModel>().set_selected_tier_index(last);
        }
    });
    let saved = Rc::clone(tiers);
    let weak = ui.as_weak();
    model.on_save_concave_tier(move |row, data| {
        let ui = weak.upgrade().expect("the unit is there");
        saved.state.borrow_mut().concave_saves += 1;
        if data.diameter_ratio.is_empty() {
            refuse(&ui, "D/W is required.", "diameter");
            return;
        }
        if let Ok(row) = usize::try_from(row) {
            saved.rows.set_row_data(row, concave_row(&data));
            {
                let mut state = saved.state.borrow_mut();
                state.concave[row] = Some(data);
                state.revision += 1;
            }
            saved.publish(&ui);
        } else {
            saved.append(&ui, concave_row(&data), Some(data));
            let last = i32::try_from(saved.rows.row_count() - 1).unwrap_or(-1);
            ui.global::<EditorModel>().set_selected_tier_index(last);
        }
    });
}

/// A window with an empty design; the inspector is built at the first `pump`.
fn empty_unit() -> (EditorInspectorUnit, Rc<Tiers>) {
    let ui = EditorInspectorUnit::new().expect("the unit is built");
    let tiers = Rc::new(Tiers {
        rows: Rc::new(VecModel::default()),
        state: RefCell::new(State::default()),
    });
    connect(&ui, &tiers);
    ui.global::<EditorModel>().set_selected_tier_index(-1);
    (ui, tiers)
}

/// Three flat tiers of 41, 42 and 43 degrees and no tier loaded.
fn blank_unit() -> (EditorInspectorUnit, Rc<Tiers>) {
    let (ui, tiers) = empty_unit();
    for angle in ["41", "42", "43"] {
        tiers.push_flat(&ui, angle);
    }
    pump(0);
    (ui, tiers)
}

/// [`blank_unit`] with row 0 loaded.
fn loaded_unit() -> (EditorInspectorUnit, Rc<Tiers>) {
    let (ui, tiers) = blank_unit();
    pick(&ui, 0);
    (ui, tiers)
}

fn pick(ui: &EditorInspectorUnit, row: i32) {
    ui.invoke_click_row(row);
    pump(0);
}

/// Replaces the text of the field labelled `label`.
fn enter(ui: &EditorInspectorUnit, label: &str, text: &str) {
    click(&find(ui, AccessibleRole::TextInput, label));
    keys(ui, "Ctrl+A");
    if text.is_empty() {
        keys(ui, "Backspace");
    } else {
        type_text(ui, text);
    }
    pump(0);
}

fn press(ui: &EditorInspectorUnit, label: &str) {
    click(&find(ui, AccessibleRole::Button, label));
    pump(0);
}

fn field(ui: &EditorInspectorUnit, label: &str) -> String {
    find(ui, AccessibleRole::TextInput, label)
        .accessible_value()
        .map_or_default(String::from)
}

fn selected(ui: &EditorInspectorUnit) -> i32 {
    ui.global::<EditorModel>().get_selected_tier_index()
}

fn notice_up(ui: &EditorInspectorUnit) -> bool {
    ui.global::<TierDraft>().get_show_dirty_warning()
}

#[test]
fn the_inspector_keeps_its_least_height() {
    on_ui_thread(|| {
        let (ui, _tiers) = empty_unit();
        let model = ui.global::<EditorModel>();
        // The open tab, folded, the tier table folded, the least height in px.
        for (tab, collapsed, table_collapsed, least) in [
            (0, false, false, 196.0_f32),
            (1, false, false, 166.0),
            (2, false, false, 166.0),
            (4, false, false, 236.0),
            (0, true, false, 40.0),
            (1, false, true, 166.0),
            (0, false, true, 196.0),
        ] {
            model.set_inspector_tab(tab);
            model.set_inspector_collapsed(collapsed);
            model.set_tier_table_collapsed(table_collapsed);
            pump(0);
            let found = ui.get_least();
            assert!(
                (found - least).abs() < 0.01,
                "tab {tab}, folded {collapsed}, table folded {table_collapsed}: {found}"
            );
        }
    });
}

#[test]
fn a_saved_draft_takes_its_notice_down() {
    on_ui_thread(|| {
        let (ui, tiers) = loaded_unit();
        let draft = ui.global::<TierDraft>();

        enter(&ui, ANGLE, "95");
        pick(&ui, 1);
        assert!(exists(&ui, "Keep Draft"));
        assert_eq!(selected(&ui), 1);
        assert_eq!(draft.get_loaded_tier_index(), 0);
        assert!(draft.get_dirty_warning_refused());

        enter(&ui, ANGLE, "45");
        keys(&ui, "Return");
        pump(0);
        assert!(!exists(&ui, "Keep Draft"));
        assert!(!notice_up(&ui));
        assert_eq!(draft.get_pending_load_index(), -1);
        assert_eq!(draft.get_pending_load_identity(), "");
        assert_eq!(selected(&ui), 0);
        assert_eq!(tiers.angle(0), "45");

        pick(&ui, 1);
        assert!(!notice_up(&ui));
        assert_eq!(field(&ui, ANGLE), "42");
    });
}

#[test]
fn an_added_tier_takes_the_notice_of_its_draft_down() {
    on_ui_thread(|| {
        let (ui, _tiers) = blank_unit();

        enter(&ui, "Facet Name", "P9");
        enter(&ui, ANGLE, "41");
        pick(&ui, 0);
        assert!(exists(
            &ui,
            "You have unsaved changes to the new tier draft. The table's selection has moved on, but this form still shows your draft."
        ));

        enter(&ui, "Index Positions", "0, 24");
        press(&ui, "Add This Tier");
        assert!(!exists(&ui, "Keep Draft"));
        assert!(!notice_up(&ui));
        assert_eq!(selected(&ui), 3);
    });
}

#[test]
fn keep_draft_and_discard_answer_the_notice_as_before() {
    on_ui_thread(|| {
        let refused = || {
            let (ui, tiers) = loaded_unit();
            enter(&ui, ANGLE, "95");
            pick(&ui, 1);
            (ui, tiers)
        };

        let (ui, _tiers) = refused();
        press(&ui, "Keep Draft");
        assert!(!notice_up(&ui));
        assert_eq!(field(&ui, ANGLE), "95");
        assert_eq!(selected(&ui), 1);

        let (ui, _tiers) = refused();
        press(&ui, "Discard Draft, Load #2");
        assert_eq!(field(&ui, ANGLE), "42");
        assert_eq!(ui.global::<TierDraft>().get_loaded_tier_index(), 1);

        // The tier of the request goes: the reseed drops the request.
        let (ui, tiers) = refused();
        tiers.remove(&ui, 1);
        let model = ui.global::<EditorModel>();
        model.set_form_reseed_tier_count_changed(true);
        model.set_form_reseed_pulse(model.get_form_reseed_pulse() + 1);
        pump(0);
        assert!(!notice_up(&ui));
        assert_eq!(field(&ui, ANGLE), "95");

        // The same without the reseed: "Discard" finds nothing to load.
        let (ui, tiers) = refused();
        tiers.remove(&ui, 1);
        press(&ui, "Discard Draft, Load #2");
        assert!(!notice_up(&ui));
        assert_eq!(field(&ui, ANGLE), "95");
        assert_eq!(ui.global::<TierDraft>().get_loaded_tier_index(), 0);
    });
}

#[test]
fn the_other_notice_shows_once_the_draft_is_saved_or_kept() {
    on_ui_thread(|| {
        let (ui, tiers) = loaded_unit();
        enter(&ui, ANGLE, "95");
        pick(&ui, 1);
        press(&ui, "Keep Draft");

        tiers.set_angle(&ui, 0, "40");
        let model = ui.global::<EditorModel>();
        model.set_form_reseed_tier_count_changed(false);
        model.set_form_reseed_pulse(model.get_form_reseed_pulse() + 1);
        pump(0);
        assert!(exists(&ui, "Reload From Design"));
        assert!(!notice_up(&ui));
    });
}

#[test]
fn a_draft_typed_back_and_entered_takes_its_notice_down() {
    on_ui_thread(|| {
        let (ui, tiers) = loaded_unit();
        enter(&ui, ANGLE, "95");
        pick(&ui, 1);
        assert_eq!(tiers.saves().0, 1);

        enter(&ui, ANGLE, "41");
        keys(&ui, "Return");
        pump(0);
        let draft = ui.global::<TierDraft>();
        assert_eq!(tiers.saves().0, 1);
        assert!(!exists(&ui, "Keep Draft"));
        assert!(!draft.get_show_dirty_warning());
        assert!(!draft.get_dirty_warning_refused());
        assert_eq!(draft.get_pending_load_index(), -1);
        assert_eq!(selected(&ui), 0);
        assert_eq!(field(&ui, ANGLE), "41");
    });
}

#[test]
fn discard_of_the_unsaved_question_takes_the_notice_down() {
    on_ui_thread(|| {
        let discard = |ui: &EditorInspectorUnit| {
            ui.global::<TierCommit>().invoke_discard();
            pump(0);
        };

        // A flat tier.
        let (ui, _tiers) = loaded_unit();
        enter(&ui, ANGLE, "95");
        pick(&ui, 1);
        discard(&ui);
        assert_eq!(field(&ui, ANGLE), "41");
        assert!(!exists(&ui, "Keep Draft"));
        assert!(!notice_up(&ui));
        assert_eq!(ui.global::<TierDraft>().get_pending_load_identity(), "");
        assert_eq!(selected(&ui), 0);

        // A concave tier; the move is not the cutter's, so it raises the notice without a save.
        let (ui, tiers) = empty_unit();
        tiers.push_concave(&ui, "-42");
        tiers.push_flat(&ui, "42");
        pump(0);
        pick(&ui, 0);
        enter(&ui, ANGLE, "-40");
        ui.global::<EditorModel>().set_selected_tier_index(1);
        pump(0);
        assert!(notice_up(&ui));
        discard(&ui);
        assert_eq!(field(&ui, ANGLE), "-42");
        assert!(!notice_up(&ui));
        assert_eq!(selected(&ui), 0);

        // A new tier's form is left as it is.
        let (ui, _tiers) = blank_unit();
        enter(&ui, "Facet Name", "P9");
        pick(&ui, 0);
        discard(&ui);
        assert_eq!(field(&ui, "Facet Name"), "P9");
        assert!(notice_up(&ui));
        assert_eq!(selected(&ui), 0);
        assert_eq!(ui.global::<TierDraft>().get_pending_load_index(), 0);
    });
}
