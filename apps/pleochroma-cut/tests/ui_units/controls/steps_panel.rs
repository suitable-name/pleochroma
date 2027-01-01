//! The Steps / Mirror panel: Generate always asks Rust, and Mirror says why it is off.

use std::{
    cell::Cell,
    rc::Rc,
};

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, EditorModel, ElementHandle, GuideModel, GuideStepData, RelationModel,
    StepsMirrorPanelUnit, TierTableModel, click, find, keys, on_ui_thread, pump, type_text,
};
use slint::{ComponentHandle, ModelRc, VecModel};

const FIELDS: [&str; 6] = [
    "Ladder Name",
    "Start Angle in Degrees",
    "Step in Degrees",
    "Number of Tiers",
    "Index Positions",
    "Anchor Scale Value",
];
const NAME_HINT: &str = "The name for the ladder: Step gives Step1, Step2 and so on.\n\
                         Leave it blank to give the tiers the next free codes, such as P3 and P4.";
const REFUSAL: &str = "Only a flat tier can be mirrored to the other block.";

/// The six texts of one Generate call.
type Ladder = [String; 6];

fn field(ui: &StepsMirrorPanelUnit, label: &str) -> ElementHandle {
    find(ui, AccessibleRole::TextInput, label)
}

fn press(ui: &StepsMirrorPanelUnit, label: &str) {
    click(&find(ui, AccessibleRole::Button, label));
    pump(600);
}

fn ladder(texts: [&str; 6]) -> Ladder {
    texts.map(str::to_owned)
}

/// Locks the tier table with a running lesson.
fn lock_table(ui: &StepsMirrorPanelUnit) {
    let guide = ui.global::<GuideModel>();
    guide.set_steps(ModelRc::new(VecModel::from(vec![GuideStepData::default()])));
    guide.set_open(true);
    pump(0);
}

/// The panel with both Generate callbacks recorded.
fn generating() -> (StepsMirrorPanelUnit, Calls<Ladder>, Calls<Ladder>) {
    let ui = StepsMirrorPanelUnit::new().expect("the unit is built");
    let plain = Calls::<Ladder>::default();
    let linked = Calls::<Ladder>::default();
    let sink = plain.sink();
    ui.global::<EditorModel>()
        .on_generate_step_series(move |name, start, step, count, indices, anchor| {
            sink([name, start, step, count, indices, anchor].map(|text| text.to_string()));
        });
    let sink = linked.sink();
    ui.global::<RelationModel>()
        .on_generate_step_series_linked(move |name, start, step, count, indices, anchor| {
            sink([name, start, step, count, indices, anchor].map(|text| text.to_string()));
        });
    pump(0);
    (ui, plain, linked)
}

#[test]
fn generate_always_asks() {
    on_ui_thread(|| {
        let (ui, plain, linked) = generating();
        let name = field(&ui, "Ladder Name");
        assert_eq!(name.accessible_description().as_deref(), Some(NAME_HINT));
        assert_eq!(name.accessible_placeholder_text().as_deref(), Some("name"));

        press(&ui, "Generate");
        assert_eq!(plain.take(), [ladder(["", "0", "0", "", "", ""])]);

        let typed = ["Step", "30", "4", "abc", "0:12:96", "0.5"];
        for (label, text) in FIELDS.into_iter().zip(typed) {
            click(&field(&ui, label));
            type_text(&ui, text);
            pump(600);
        }
        press(&ui, "Generate");
        assert_eq!(plain.take(), [ladder(typed)]);

        ui.set_keep_linked(true);
        pump(0);
        press(&ui, "Generate");
        assert_eq!(linked.take(), [ladder(typed)]);
        assert_eq!(plain.take(), [] as [[std::string::String; 6]; 0]);

        ui.set_keep_linked(false);
        pump(0);
        for label in FIELDS {
            click(&field(&ui, label));
            pump(600);
            keys(&ui, "Return");
            assert_eq!(plain.take(), [ladder(typed)], "{label}");
        }

        lock_table(&ui);
        press(&ui, "Generate");
        click(&field(&ui, "Ladder Name"));
        keys(&ui, "Return");
        assert_eq!(plain.take(), [] as [[std::string::String; 6]; 0]);
        assert_eq!(linked.take(), [] as [[std::string::String; 6]; 0]);
    });
}

#[test]
fn mirror_is_grey_with_its_reason() {
    on_ui_thread(|| {
        let ui = StepsMirrorPanelUnit::new().expect("the unit is built");
        let refuses = Rc::new(Cell::new(true));
        let answer = Rc::clone(&refuses);
        ui.global::<TierTableModel>()
            .on_mirror_refusal(move |row, _| {
                if row == 2 && answer.get() {
                    REFUSAL.into()
                } else {
                    "".into()
                }
            });
        let mirrored = Calls::<(i32, String)>::default();
        let sink = mirrored.sink();
        ui.global::<EditorModel>()
            .on_mirror_tier_to_other_block(move |row, suffix| sink((row, suffix.to_string())));
        let state = || {
            let button = find(&ui, AccessibleRole::Button, "Mirror");
            (
                button.accessible_enabled(),
                button.accessible_description().map(|text| text.to_string()),
            )
        };

        ui.set_cursor(0);
        pump(0);
        assert_eq!(state().0, Some(true));
        press(&ui, "Mirror");
        assert_eq!(mirrored.take(), [(0, "'".to_owned())]);

        ui.set_cursor(2);
        pump(0);
        assert_eq!(state(), (Some(false), Some(REFUSAL.to_owned())));
        press(&ui, "Mirror");
        assert_eq!(mirrored.take(), [] as [(i32, String); 0]);

        refuses.set(false);
        ui.global::<EditorModel>()
            .set_tier_form_revision("r2".into());
        pump(0);
        assert_eq!(state().0, Some(true));
        press(&ui, "Mirror");
        assert_eq!(mirrored.take(), [(2, "'".to_owned())]);

        lock_table(&ui);
        let locked = ui.global::<GuideModel>().get_locked_hint().to_string();
        assert_eq!(state(), (Some(false), Some(locked)));
        press(&ui, "Mirror");
        assert_eq!(mirrored.take(), [] as [(i32, String); 0]);
    });
}
