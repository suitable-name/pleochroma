//! The read-only step list of a library design: the line that says why the design is held, and
//! its buttons.

use crate::wrapping::wraps_at_words;
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, EditorModel, EditorTierItem, GuideModel, GuideStepData, LibraryModel,
    LibraryTiersUnit, RenderJobsModel, TierTableUnit, ViewportModel, click, exists, find, find_id,
    holds_focus, keys, on_ui_thread, pump, step_focus,
};
use slint::{ComponentHandle, ModelRc, VecModel};

/// A unit over an open design named "Oval", with the library row 7 selected and Optimize running.
fn held_unit() -> LibraryTiersUnit {
    let ui = LibraryTiersUnit::new().expect("the unit is built");
    let editor = ui.global::<EditorModel>();
    editor.set_design_label("Oval".into());
    editor.set_busy_action("Optimize".into());
    ui.global::<LibraryModel>().set_selected_entry_id(7);
    ui.global::<RenderJobsModel>()
        .set_job_view_title("Showing the view of job 1".into());
    ui
}

fn show_reason(ui: &LibraryTiersUnit, reason: i32) {
    ui.global::<ViewportModel>().set_view_only_reason(reason);
    pump(0);
}

/// Every reason has its sentence and buttons, also in the pass between the end of a run and the
/// second look; no sentence speaks of a run without its name.
#[test]
fn the_line_names_the_run_and_never_an_unnamed_action() {
    on_ui_thread(|| {
        let ui = LibraryTiersUnit::new().expect("the unit is built");
        let editor = ui.global::<EditorModel>();
        editor.set_design_label("Oval".into());
        ui.global::<LibraryModel>().set_selected_entry_id(3);

        let unsaved = "This library design is shown view-only: Oval has unsaved changes.";
        let sweeping = "This library design is shown view-only while the Angle Sweep runs.";
        let not_open = "This library design is not open for editing. Oval is still open in the editor.";
        let damaged = "The file is damaged.";
        let unnamed = "This library design is shown view-only while an action runs.";
        // The reason, the run, whether a design is open, the job's subtitle, the line, then
        // whether "Back to Oval", "Back to My View" and "Edit This Design" are offered.
        let rows = [
            (1, "", true, "", unsaved, [true, false, true]),
            (2, "the Angle Sweep", true, "", sweeping, [true, false, false]),
            (2, "", true, "", not_open, [true, false, true]),
            (3, "", true, "", damaged, [true, false, false]),
            (3, "", false, "", damaged, [false, false, false]),
            (4, "", true, "Ray-Traced", "Job 7. Ray-Traced", [false, true, false]),
            (4, "", true, "", "Job 7", [false, true, false]),
            (5, "", true, "", not_open, [true, false, true]),
        ];
        let buttons = ["Back to Oval", "Back to My View", "Edit This Design"];
        let jobs = ui.global::<RenderJobsModel>();
        jobs.set_job_view_title("Job 7".into());
        editor.set_has_design(true);
        ui.global::<ViewportModel>()
            .set_view_only_text(damaged.into());

        show_reason(&ui, 0);
        for label in [unsaved, sweeping, not_open, damaged, "Job 7", unnamed]
            .into_iter()
            .chain(buttons)
        {
            assert!(!exists(&ui, label), "reason 0 shows {label}");
        }
        for (reason, run, has_design, subtitle, line, offered) in rows {
            editor.set_busy_action(run.into());
            editor.set_has_design(has_design);
            jobs.set_job_view_subtitle(subtitle.into());
            show_reason(&ui, reason);
            assert!(exists(&ui, line), "reason {reason} {run}: no line {line}");
            assert!(!exists(&ui, unnamed), "reason {reason} {run}");
            for (label, expected) in buttons.into_iter().zip(offered) {
                assert_eq!(exists(&ui, label), expected, "reason {reason} {run}: {label}");
            }
        }
    });
}

fn right_edge(element: &pleochroma_cut_ui_units::ElementHandle) -> f32 {
    element.absolute_position().x + element.size().width
}

fn near(found: f32, expected: f32) -> bool {
    (found - expected).abs() < 0.5
}

/// "Edit This Design" keeps its place and its width; a long name gives way.
#[test]
fn both_answers_fit_beside_a_long_name() {
    on_ui_thread(|| {
        let ui = held_unit();
        let editor = ui.global::<EditorModel>();
        editor.set_busy_action("".into());
        editor.set_has_design(true);
        show_reason(&ui, 1);
        let long = "x".repeat(90);
        for name in ["Oval", long.as_str()] {
            editor.set_design_label(name.into());
            let back_label = format!("Back to {name}");
            for width in [600.0, 480.0, 1200.0] {
                pleochroma_cut_ui_units::resize!(ui, width, 400.0);
                pump(0);
                let view = find_id(&ui, "LibraryTiersUnit::view");
                let edit = find(&ui, AccessibleRole::Button, "Edit This Design");
                let back = find(&ui, AccessibleRole::Button, &back_label);
                assert!(right_edge(&edit) <= right_edge(&view), "{name} {width}");
                assert!(near(edit.size().width, 232.0), "{name} {width}: {:?}", edit.size());
                assert!(back.absolute_position().x >= view.absolute_position().x, "{name} {width}");
                assert!(near(edit.absolute_position().x - right_edge(&back), 8.0), "{name} {width}");
                if name == "Oval" {
                    assert!(near(back.size().width, 180.0), "{width}: {:?}", back.size());
                }
                assert_eq!(back.accessible_label().as_deref(), Some(back_label.as_str()));
                assert_eq!(
                    back.accessible_description().as_deref(),
                    Some(format!("Show {name} again. Nothing is loaded.").as_str())
                );
            }
        }

        pleochroma_cut_ui_units::resize!(ui, 600.0, 400.0);
        pump(0);
        let back_label = format!("Back to {long}");
        let beside = find(&ui, AccessibleRole::Button, &back_label).size().width;
        editor.set_busy_action("Optimize".into());
        show_reason(&ui, 2);
        assert!(!exists(&ui, "Edit This Design"));
        let alone = find(&ui, AccessibleRole::Button, &back_label).size().width;
        assert!(near(alone - beside, 240.0), "{beside} {alone}");

        editor.set_busy_action("".into());
        show_reason(&ui, 1);
        let back = Calls::<()>::default();
        let sink = back.sink();
        ui.on_back_to_design(move || sink(()));
        let load = Calls::<()>::default();
        let sink = load.sink();
        ui.global::<EditorModel>()
            .on_load_selected(move || sink(()));
        click(&find(&ui, AccessibleRole::Button, &back_label));
        pump(600);
        click(&find(&ui, AccessibleRole::Button, "Edit This Design"));
        assert_eq!(back.take().len(), 1);
        assert_eq!(load.take().len(), 1);
    });
}

/// The line is as high as its text, within 32 and 90 px. The test font breaks only at a line
/// break and its rows are 12 px high, so the texts bring their breaks and the wrapping is read
/// from the source.
#[test]
fn the_line_is_as_high_as_its_text() {
    on_ui_thread(|| {
        let ui = held_unit();
        pleochroma_cut_ui_units::resize!(ui, 640.0, 400.0);
        let editor = ui.global::<EditorModel>();
        editor.set_busy_action("".into());
        let viewport = ui.global::<ViewportModel>();
        let texts = [
            "Damaged.".to_owned(),
            "four\n".repeat(3),
            "four\n".repeat(5),
            "four\n".repeat(20),
        ];
        let heights = |has_design: bool| {
            editor.set_has_design(has_design);
            texts.each_ref().map(|text| {
                viewport.set_view_only_text(text.into());
                show_reason(&ui, 3);
                let line = find(&ui, AccessibleRole::Text, text);
                let heading = find(&ui, AccessibleRole::Text, "#");
                let height = line.size().height;
                assert!(heading.absolute_position().y >= line.absolute_position().y + height);
                height
            })
        };
        let without = heights(false);
        assert!(near(without[0], 48.0), "{without:?}");
        assert!(near(without[1], 52.0), "{without:?}");
        assert!(near(without[2], 76.0), "{without:?}");
        assert!(near(without[3], 106.0), "{without:?}");
        assert!(wraps_at_words(
            "ui/components/library_tiers_view.slint",
            "message"
        ));
        let with = heights(true);
        for (higher, lower) in with.into_iter().zip(without) {
            assert!(near(higher - lower, 36.0), "{with:?} {without:?}");
        }
    });
}

#[test]
fn the_tier_table_uses_the_ladder() {
    on_ui_thread(|| {
        let ui = TierTableUnit::new().expect("the unit is built");
        let editor = ui.global::<EditorModel>();
        let tiers = vec![EditorTierItem::default(); 3];
        editor.set_tiers(ModelRc::new(VecModel::from(tiers)));
        editor.set_selected_tier_index(1);
        let viewport = ui.global::<ViewportModel>();
        viewport.set_view_owner(1);
        viewport.set_figures_help_open(true);
        let fell = Calls::<()>::default();
        let sink = fell.sink();
        ui.on_fell_through(move |_| sink(()));
        pump(0);
        for _ in 0..60 {
            step_focus(&ui, true);
            if holds_focus(&ui, "EditorTierTable::table_focus") {
                break;
            }
        }
        assert!(holds_focus(&ui, "EditorTierTable::table_focus"));
        fell.clear();

        keys(&ui, "Escape");
        pump(0);
        assert!(!viewport.get_figures_help_open());
        assert_eq!(editor.get_selected_tier_index(), 1);
        keys(&ui, "Escape");
        pump(0);
        assert_eq!(editor.get_selected_tier_index(), -1);
        assert_eq!(fell.take().len(), 0);
        keys(&ui, "Escape");
        pump(0);
        assert_eq!(fell.take().len(), 1);
    });
}

#[test]
fn the_line_says_what_is_true_now_and_offers_the_way_back() {
    on_ui_thread(|| {
        let ui = held_unit();
        ui.global::<ViewportModel>()
            .set_view_only_text("This design file could not be read.".into());
        ui.global::<EditorModel>().set_has_design(true);

        // The reason, the line, then whether "Back to Oval", "Back to My View" and "Edit This
        // Design" are offered.
        let rows = [
            (
                1,
                "This library design is shown view-only: Oval has unsaved changes.",
                [true, false, true],
            ),
            (
                2,
                "This library design is shown view-only while Optimize runs.",
                [true, false, false],
            ),
            (3, "This design file could not be read.", [true, false, false]),
            (4, "Showing the view of job 1", [false, true, false]),
            (
                5,
                "This library design is not open for editing. Oval is still open in the editor.",
                [true, false, true],
            ),
        ];
        let buttons = ["Back to Oval", "Back to My View", "Edit This Design"];
        show_reason(&ui, 0);
        for (_, line, _) in rows {
            assert!(!exists(&ui, line), "reason 0 shows {line}");
        }
        for label in buttons {
            assert!(!exists(&ui, label), "reason 0 offers {label}");
        }
        for (reason, line, offered) in rows {
            show_reason(&ui, reason);
            assert!(exists(&ui, line), "reason {reason}: no line {line}");
            for (label, expected) in buttons.into_iter().zip(offered) {
                assert_eq!(exists(&ui, label), expected, "reason {reason}: {label}");
            }
        }

        let back = Calls::<()>::default();
        let sink = back.sink();
        ui.on_back_to_design(move || sink(()));
        let load = Calls::<()>::default();
        let sink = load.sink();
        ui.global::<EditorModel>()
            .on_load_selected(move || sink(()));
        click(&find(&ui, AccessibleRole::Button, "Back to Oval"));
        pump(600);
        click(&find(&ui, AccessibleRole::Button, "Edit This Design"));
        assert_eq!(back.take().len(), 1);
        assert_eq!(load.take().len(), 1);

        // A guide step that locks file actions greys the button.
        let locked = held_unit();
        let guide = locked.global::<GuideModel>();
        guide.set_steps(ModelRc::new(VecModel::from(vec![GuideStepData::default()])));
        guide.set_open(true);
        show_reason(&locked, 5);
        let edit = find(&locked, AccessibleRole::Button, "Edit This Design");
        assert_eq!(edit.accessible_enabled(), Some(false));
    });
}
