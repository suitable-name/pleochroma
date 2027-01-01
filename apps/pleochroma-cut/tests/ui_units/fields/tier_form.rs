//! The note and the cheater offset of the Tier tab over a stand-in for the draft store, the
//! typed angle of the Tier form when its tab goes, and the finish controls of a saved tier.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, EditorModel, ElementHandle, IndexChipItem, PreferencesModel,
    SliderModel, SurfaceFinishUnit, SurfaceModel, TierCommit, TierDraft, TierFacetsUnit,
    TypedDrafts, VariantsModel, click, exists, find, keys, on_ui_thread, pump, type_text,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel, platform::Key};

use crate::{drafts::Drafts, tier_bench::TierBench};

mod angle;
mod preset;
mod rows;

/// One of the two fields: its label, its buttons, its draft and the text saved for tier "A".
struct Field {
    label: &'static str,
    revert: &'static str,
    clear: &'static str,
    id: &'static str,
    saved: &'static str,
}

const NOTE: Field = Field {
    label: "Note for This Tier",
    revert: "Revert Note Draft",
    clear: "Clear Note",
    id: "tier-note:A",
    saved: "old",
};

const OFFSET: Field = Field {
    label: "Cheater Offset in Degrees",
    revert: "Revert Cheater Offset Draft",
    clear: "Clear Cheater Offset",
    id: "tier-cheater:A",
    saved: "",
};

struct Rig {
    ui: TierFacetsUnit,
    store: Drafts,
    /// The texts of the accepted commits.
    applied: Calls<String>,
}

impl Rig {
    /// The section showing tier "A", whose note is "old" and which has no offset.
    fn new() -> Self {
        let ui = TierFacetsUnit::new().expect("the unit is built");
        ui.global::<EditorModel>()
            .on_saved_tier_annotation(|id, cheater, _| {
                if id == "A" && !cheater {
                    "old".into()
                } else {
                    SharedString::new()
                }
            });
        let applied = Calls::<String>::default();
        let sink = applied.sink();
        let weak = ui.as_weak();
        let store = Drafts::on(
            &ui.global::<TypedDrafts>(),
            move || {
                if let Some(ui) = weak.upgrade() {
                    let drafts = ui.global::<TypedDrafts>();
                    drafts.set_revision(drafts.get_revision() + 1);
                }
            },
            move |text| sink(text.to_owned()),
        );
        ui.set_identity("A".into());
        pump(0);
        drop(store.committed.take());
        Self { ui, store, applied }
    }

    fn field(&self, field: &Field) -> ElementHandle {
        find(&self.ui, AccessibleRole::TextInput, field.label)
    }

    fn reads(&self, field: &Field) -> String {
        self.field(field)
            .accessible_value()
            .unwrap_or_default()
            .to_string()
    }

    fn press(&self, button: &str) {
        click(&find(&self.ui, AccessibleRole::Button, button));
        pump(0);
    }

    /// Types "!" behind what the field holds.
    fn type_mark(&self, field: &Field) {
        click(&self.field(field));
        keys(&self.ui, "End");
        type_text(&self.ui, "!");
        pump(0);
    }

    /// The rig with "!" typed into `field`.
    fn typed(field: &Field) -> Self {
        let rig = Self::new();
        rig.type_mark(field);
        rig
    }
}

/// The texts as a Slint list.
fn texts(entries: &[&str]) -> ModelRc<SharedString> {
    let entries: Vec<SharedString> = entries.iter().map(|&entry| entry.into()).collect();
    ModelRc::new(VecModel::from(entries))
}

/// The Surface Finish section with every conditional control on screen.
fn finish_unit() -> SurfaceFinishUnit {
    let ui = SurfaceFinishUnit::new().expect("the unit is built");
    let model = ui.global::<SurfaceModel>();
    model.set_grade_names(texts(&["Ideal", "Custom"]));
    model.set_facet_option_names(texts(&["Same", "Ideal"]));
    model.set_is_custom(true);
    model.set_directional(true);
    model.set_use_angle(true);
    model.set_facet_labels(texts(&["0", "24"]));
    pump(0);
    ui
}

#[test]
fn the_finish_controls_explain_themselves() {
    on_ui_thread(|| {
        let ui = finish_unit();
        let cases = [
            (
                AccessibleRole::Combobox,
                "Surface Finish Grade of This Tier",
                "How well this tier is polished, or how coarsely it is ground. It applies at once.",
            ),
            (
                AccessibleRole::Slider,
                "Custom Roughness in Nanometers",
                "Drag to set the roughness of the polish. It applies when you let go.",
            ),
            (
                AccessibleRole::Slider,
                "Custom Anisotropy",
                "Drag to set how much rougher the surface is across the scratches than along them. It applies when you let go.",
            ),
            (
                AccessibleRole::Slider,
                "Scratch Angle in Degrees",
                "Drag to set the direction of the scratches. It applies when you let go.",
            ),
            (
                AccessibleRole::Combobox,
                "Facet to Finish",
                "Choose the facet that gets a finish of its own.",
            ),
            (
                AccessibleRole::Combobox,
                "Finish of the Chosen Facet",
                "The finish of the chosen facet. Follow Tier takes the tier's finish again.",
            ),
            (
                AccessibleRole::Checkbox,
                "Custom Scratch Angle",
                "Fix the direction of the scratches on this tier instead of taking it from the Faceting Machine.",
            ),
            (
                AccessibleRole::Checkbox,
                "No Sweep",
                "Give the scratches one direction, as if the stone was held still on the lap, instead of the fan the sweep across the lap gives.",
            ),
            (
                AccessibleRole::Checkbox,
                "Show Surface Finish",
                "Tint each facet by its grade and draw the direction of its scratches over the stone.",
            ),
        ];
        for (role, label, sentence) in cases {
            assert_eq!(
                find(&ui, role, label).accessible_description().as_deref(),
                Some(sentence),
                "{label}"
            );
        }
        let width = |label| find(&ui, AccessibleRole::Combobox, label).size().width;
        let ratio = width("Finish of the Chosen Facet") / width("Facet to Finish");
        assert!((1.8..=2.2).contains(&ratio), "{ratio}");
    });
}

#[test]
fn a_wrapped_finish_control_still_reports() {
    on_ui_thread(|| {
        let ui = finish_unit();
        let model = ui.global::<SurfaceModel>();
        let changed = Calls::<i32>::default();
        model.on_controls_changed(changed.sink());

        click(&find(&ui, AccessibleRole::Checkbox, "No Sweep"));
        assert_eq!(changed.take(), [0]);

        // A click gives the slider the keyboard and reports once by itself.
        click(&find(
            &ui,
            AccessibleRole::Slider,
            "Custom Roughness in Nanometers",
        ));
        changed.clear();
        pump(600);
        keys(&ui, "Right");
        assert_eq!(changed.take(), [0]);

        ui.set_unlocked(false);
        pump(600);
        click(&find(&ui, AccessibleRole::Checkbox, "No Sweep"));
        keys(&ui, "Right");
        assert_eq!(changed.take(), [] as [i32; 0]);

        model.set_use_angle(false);
        pump(0);
        assert!(!exists(&ui, "Scratch Angle in Degrees"));
        assert!(exists(&ui, "No Sweep"));

        model.set_is_custom(false);
        model.set_directional(false);
        model.set_facet_labels(texts(&[]));
        pump(0);
        for label in [
            "Custom Roughness in Nanometers",
            "Custom Anisotropy",
            "Custom Scratch Angle",
            "No Sweep",
            "Facet to Finish",
            "Finish of the Chosen Facet",
        ] {
            assert!(!exists(&ui, label), "{label}");
        }
        assert!(exists(&ui, "Show Surface Finish"));
    });
}

#[test]
fn a_text_stays_with_its_tier_when_the_form_shows_another() {
    on_ui_thread(|| {
        let rig = Rig::new();
        assert_eq!(rig.reads(&NOTE), "old");
        assert!(!exists(&rig.ui, NOTE.revert));

        for field in [&NOTE, &OFFSET] {
            let typed = format!("{}!", field.saved);

            let rig = Rig::typed(field);
            assert_eq!(rig.store.staged.take(), std::slice::from_ref(&typed));
            let held = rig.store.holds(field.id);
            assert_eq!(held, Some((typed.clone(), String::new())));
            assert!(exists(&rig.ui, field.revert));

            // The form shows another tier: the draft goes to the tier it names.
            rig.ui.set_identity("B".into());
            pump(0);
            let commits = rig.store.committed.take();
            let own = (field.id.to_owned(), false);
            assert_eq!(commits.iter().filter(|call| **call == own).count(), 1);
            assert_eq!(rig.reads(field), "");
            let other = field.id.replace(":A", ":B");
            assert_eq!(rig.store.holds(&other), None);

            let rig = Rig::typed(field);
            rig.press(field.revert);
            assert_eq!(rig.reads(field), field.saved);
            assert!(!exists(&rig.ui, field.revert));
            assert!(rig.store.committed.take().iter().all(|(_, again)| !again));

            let rig = Rig::typed(field);
            drop(rig.store.staged.take());
            rig.press(field.clear);
            assert_eq!(rig.store.staged.take(), [""]);
            let cleared = (field.id.to_owned(), true);
            assert!(rig.store.committed.take().contains(&cleared));
            assert_eq!(rig.reads(field), field.saved);
            // Clearing a field that saves nothing leaves no draft to apply.
            let applied: &[&str] = if field.saved.is_empty() { &[] } else { &[""] };
            assert_eq!(rig.applied.take(), applied);

            let rig = Rig::typed(field);
            rig.store.answer.set(false);
            keys(&rig.ui, "Return");
            pump(0);
            assert!(exists(&rig.ui, "No."));
            assert_eq!(rig.reads(field), typed);
        }

        // The selection is on no tier: the two fields still describe the tier of the form.
        for field in [&NOTE, &OFFSET] {
            let rig = Rig::new();
            rig.ui.global::<EditorModel>().set_selected_tier_index(-1);
            rig.ui.set_selection_is_loaded(false);
            pump(0);
            rig.type_mark(field);
            assert_eq!(
                rig.store.holds(field.id),
                Some((format!("{}!", field.saved), String::new()))
            );
            assert!(exists(
                &rig.ui,
                "No tier is selected in the table, so the facets and the finish are not shown. \
                 Leave the draft of Tier #1 to edit them."
            ));
        }

        let rig = Rig::new();
        rig.ui.set_identity("".into());
        pump(0);
        assert_eq!(rig.field(&NOTE).accessible_enabled(), Some(false));
        for field in [&NOTE, &OFFSET] {
            let clear = find(&rig.ui, AccessibleRole::Button, field.clear);
            assert_eq!(clear.accessible_enabled(), Some(false), "{}", field.clear);
        }
    });
}

/// What the harness scenario of the offset drives: the default action gives a field the keyboard,
/// Enter applies and leaving applies.
#[test]
fn the_offset_field_takes_the_keyboard_and_commits_on_both_ways() {
    on_ui_thread(|| {
        for (field, other) in [(&OFFSET, &NOTE), (&NOTE, &OFFSET)] {
            let rig = Rig::new();
            rig.store.answer.set(false);
            rig.field(field).invoke_accessible_default_action();
            pump(0);
            keys(&rig.ui, "End");
            type_text(&rig.ui, "2");
            pump(0);
            let typed = format!("{}2", field.saved);
            assert_eq!(
                rig.store.holds(field.id),
                Some((typed.clone(), String::new())),
                "{}",
                field.label
            );
            drop(rig.store.take_commits());

            keys(&rig.ui, "Return");
            pump(0);
            let entered = (field.id.to_owned(), true);
            assert!(
                rig.store.take_commits().contains(&entered),
                "{}",
                field.label
            );

            type_text(&rig.ui, "x");
            pump(0);
            rig.field(other).invoke_accessible_default_action();
            pump(0);
            let left = (field.id.to_owned(), false);
            assert!(
                rig.store.take_commits().contains(&left),
                "{}",
                field.label
            );
            assert_eq!(rig.reads(field), format!("{typed}x"), "{}", field.label);
        }
    });
}

#[test]
fn the_bench_answers_the_editor_view() {
    on_ui_thread(|| {
        let bench = TierBench::of(&[("P1", "41", 0), ("C1", "35", 0)]);
        assert_eq!(bench.rows(), 2);
        assert_eq!(bench.angle(1), "35");
        // With a row loaded the form has no preset button of its own, so the menu's is the only one.
        bench.pick(0);
        bench.preset_from_menu();
        assert_eq!(bench.saved.take(), [] as [(i32, String); 0]);

        let bench = TierBench::of(&[("P1", "41", 0), ("C1", "35", 0)]);
        let step = find(&bench.ui, AccessibleRole::Text, "Step 2");
        bench.click_with(&step, Key::Control);
        assert_eq!(bench.calls.take(), ["toggle 1"]);
        TierBench::right_click(&bench.cell(0));
        assert_eq!(bench.rows(), 2);
    });
}

/// The bench with tier C1 (row 2) picked and `text` typed into its Angle field, not entered.
fn typed_angle(text: &str) -> TierBench {
    let bench = TierBench::new();
    bench.pick(2);
    bench.type_angle(text);
    bench
}

fn click_tab(bench: &TierBench, label: &str) {
    click(&find(&bench.ui, AccessibleRole::Tab, label));
    pump(0);
}

fn angle_reads(bench: &TierBench) -> String {
    bench
        .angle_field()
        .accessible_value()
        .unwrap_or_default()
        .to_string()
}

#[test]
fn a_typed_angle_is_applied_by_another_inspector_tab() {
    on_ui_thread(|| {
        type Leave = fn(&TierBench);
        let ways: [(&str, Leave); 5] = [
            ("Preform", |bench| click_tab(bench, "Preform")),
            ("Optimize", |bench| click_tab(bench, "Optimize")),
            ("History", |bench| click_tab(bench, "History")),
            ("the header", |bench| {
                find(&bench.ui, AccessibleRole::Button, "INSPECTOR")
                    .invoke_accessible_default_action();
                pump(0);
            }),
            ("a command", |bench| {
                bench
                    .ui
                    .global::<EditorModel>()
                    .set_inspector_collapsed(true);
                pump(0);
            }),
        ];
        for (way, leave) in ways {
            let bench = typed_angle("42.5");
            leave(&bench);
            assert_eq!(bench.saved.take(), [(2, "42.5".to_owned())], "{way}");
            assert_eq!(bench.angle(2), "42.5", "{way}");
            assert!(bench.refused.take().is_empty(), "{way}");

            let model = bench.ui.global::<EditorModel>();
            model.set_inspector_collapsed(false);
            model.set_inspector_tab(0);
            pump(0);
            assert_eq!(angle_reads(&bench), "42.5", "{way}");
            assert!(!bench.ui.global::<TierCommit>().get_form_dirty(), "{way}");
            assert!(bench.saved.take().is_empty(), "{way}: coming back saves");
        }
    });
}

#[test]
fn a_refused_angle_stays_in_the_form_after_a_tab_change() {
    on_ui_thread(|| {
        let bench = typed_angle("95");
        for tab in ["Preform", "History", "Tier"] {
            click_tab(&bench, tab);
        }
        assert_eq!(bench.refused.take(), ["Angle 95 exceeds 90 degrees."]);
        assert_eq!(bench.angle(2), "35");
        assert_eq!(angle_reads(&bench), "95");
        let model = bench.ui.global::<EditorModel>();
        assert_eq!(model.get_tier_form_error_field(), "angle");
    });
}

#[test]
fn the_tab_that_is_open_already_applies_nothing() {
    on_ui_thread(|| {
        let bench = typed_angle("4");
        click_tab(&bench, "Tier");
        assert_eq!(bench.saved.take(), [] as [(i32, String); 0]);
        assert_eq!(angle_reads(&bench), "4");
        type_text(&bench.ui, "2");
        assert_eq!(angle_reads(&bench), "42");
    });
}

#[test]
fn the_unit_switch_empties_the_value_and_changes_no_design() {
    on_ui_thread(|| {
        let bench = TierBench::new();
        let model = bench.ui.global::<EditorModel>();
        model.set_inspector_height(1200.0);
        let tiers = model.get_tiers();
        let mut girdle = tiers.row_data(1).expect("row 1");
        girdle.constraint_kind = 4;
        girdle.constraint_text = "0.5".into();
        tiers.set_row_data(1, girdle);
        bench.pick(1);
        let saves = Calls::<(i32, String, String)>::default();
        let sink = saves.sink();
        model.on_save_tier(move |row, angle, _, text, _, _| {
            sink((row, angle.to_string(), text.to_string()));
        });

        let draft = bench.ui.global::<TierDraft>();
        for press in ["first", "second"] {
            bench.press(AccessibleRole::RadioButton, "Percent of Girdle Width");
            assert_eq!(draft.get_tier_constraint_text(), "", "{press}");
            assert!(draft.get_tier_constraint_share(), "{press}");
            assert!(saves.take().is_empty(), "{press}");
        }

        click(&find(
            &bench.ui,
            AccessibleRole::TextInput,
            "Value in Percent of Girdle Width",
        ));
        type_text(&bench.ui, "3");
        keys(&bench.ui, "Return");
        pump(0);
        assert_eq!(
            saves.take(),
            [(1, "90".to_owned(), "3%".to_owned())]
        );
    });
}

#[test]
fn an_untouched_depth_waits_but_an_erased_depth_is_validated() {
    on_ui_thread(|| {
        let bench = TierBench::new();
        bench.ui.set_view_height(3000.0);
        let model = bench.ui.global::<EditorModel>();
        model.set_inspector_height(2800.0);
        bench.pick(2);
        let attempts = Calls::<(i32, i32, String)>::default();
        let sink = attempts.sink();
        model.on_save_tier(move |row, _, kind, text, _, _| sink((row, kind, text.to_string())));
        bench.press(AccessibleRole::RadioButton, "Cut to Depth (mm)");

        let focus_depth = || {
            click(&find(
                &bench.ui,
                AccessibleRole::TextInput,
                "Value in Millimeters",
            ));
            pump(0);
        };
        focus_depth();
        keys(&bench.ui, "Tab");
        pump(0);
        assert_eq!(attempts.take(), [] as [(i32, i32, String); 0]);

        focus_depth();
        type_text(&bench.ui, "1");
        assert_eq!(bench.ui.global::<TierDraft>().get_tier_constraint_text(), "1");
        keys(&bench.ui, "Backspace");
        assert_eq!(bench.ui.global::<TierDraft>().get_tier_constraint_text(), "");
        keys(&bench.ui, "Tab");
        pump(0);
        assert_eq!(attempts.take(), [(2, 3, String::new())]);
    });
}

#[test]
fn blur_does_not_repeat_a_refusal_for_the_same_tier_draft() {
    on_ui_thread(|| {
        let bench = TierBench::new();
        bench.ui.set_view_height(3000.0);
        let model = bench.ui.global::<EditorModel>();
        model.set_inspector_height(2800.0);
        bench.pick(2);
        let attempts = Calls::<(String, String)>::default();
        let sink = attempts.sink();
        let weak = bench.ui.as_weak();
        model.on_save_tier(move |_, angle, _, text, _, _| {
            sink((angle.to_string(), text.to_string()));
            if text == "abc" && let Some(ui) = weak.upgrade() {
                let model = ui.global::<EditorModel>();
                model.set_tier_form_error_field("constraint".into());
                model.set_tier_form_error("A depth must be a number.".into());
            }
        });
        bench.press(AccessibleRole::RadioButton, "Cut to Depth (mm)");
        let focus_depth = || {
            click(&find(&bench.ui, AccessibleRole::TextInput, "Value in Millimeters"));
            pump(0);
        };
        focus_depth();
        type_text(&bench.ui, "abc");
        keys(&bench.ui, "Tab");
        pump(0);
        let rejected = |angle: &str| [(angle.to_owned(), "abc".to_owned())];
        assert_eq!(attempts.take(), rejected("35"));

        focus_depth();
        assert_eq!(attempts.take(), [] as [(String, String); 0]);
        keys(&bench.ui, "Return");
        pump(0);
        assert_eq!(attempts.take(), rejected("35"));

        bench.type_angle("37");
        keys(&bench.ui, "Tab");
        pump(0);
        assert_eq!(attempts.take(), rejected("37"));
        assert_eq!(bench.ui.global::<TierCommit>().invoke_settle(), 2);
        assert_eq!(attempts.take(), rejected("37"));
    });
}

#[test]
fn the_step_keys_change_the_text_only() {
    on_ui_thread(|| {
        let bench = TierBench::new();
        let sliders = bench.ui.global::<SliderModel>();
        sliders.on_stepped_angle_text(|_, step| {
            if step > 0.5 {
                "36".into()
            } else {
                "35.1".into()
            }
        });
        bench.pick(2);
        bench.angle_field().invoke_accessible_default_action();
        pump(0);

        keys(&bench.ui, "Up");
        assert_eq!(angle_reads(&bench), "35.1");
        keys(&bench.ui, "Shift+Up");
        assert_eq!(angle_reads(&bench), "36");
        // What Rust answers for a relation: the text stays.
        sliders.on_stepped_angle_text(|_, _| SharedString::new());
        keys(&bench.ui, "Up");
        assert_eq!(angle_reads(&bench), "36");
        assert_eq!(bench.saved.take(), [] as [(i32, String); 0]);

        keys(&bench.ui, "Tab");
        pump(0);
        assert_eq!(bench.saved.take(), [(2, "36".to_owned())]);
    });
}

#[test]
fn the_dial_shows_the_gear_of_the_design() {
    on_ui_thread(|| {
        let bench = TierBench::new();
        // Tall enough for the facets section under the whole form.
        bench.ui.set_view_height(3000.0);
        let model = bench.ui.global::<EditorModel>();
        model.set_inspector_height(2800.0);
        bench.pick(2);
        let chips = vec![IndexChipItem::default(); 2];
        model.set_selected_tier_chips(ModelRc::new(VecModel::from(chips)));

        for teeth in [96, 80, 77, 72, 64, 120, 88] {
            model.set_gear_teeth(teeth);
            pump(0);
            let label = format!("Index wheel of {teeth} teeth, 2 facets of this tier marked");
            drop(find(&bench.ui, AccessibleRole::Text, &label));
        }
    });
}

#[test]
fn the_views_of_the_history_tab_settle_when_one_goes() {
    on_ui_thread(|| {
        let bench = TierBench::new();
        bench.ui.global::<EditorModel>().set_inspector_tab(4);
        pump(0);
        let calls = Calls::<()>::default();
        let sink = calls.sink();
        bench
            .ui
            .global::<TypedDrafts>()
            .on_settle_removed(move || sink(()));
        let trials = || {
            click(&find(&bench.ui, AccessibleRole::RadioButton, "Trials"));
            pump(0);
        };

        trials();
        assert_eq!(calls.take().len(), 1, "another view");
        pump(600);
        trials();
        assert_eq!(calls.take().len(), 0, "the same view");
        bench
            .ui
            .global::<PreferencesModel>()
            .set_simple_mode(true);
        pump(0);
        assert_eq!(calls.take().len(), 1, "hidden by Simple");
        assert_eq!(bench.ui.global::<VariantsModel>().get_view(), 0);
    });
}
