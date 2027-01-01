//! The Rough Planner's plan form, its text fields and the rough's form.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, PlanFieldUnit, PlanFormUnit, RoughFieldUnit, RoughFormUnit,
    RoughPlanModel, click, exists, find, focus_path, keys, on_ui_thread, pump, type_text,
};
use slint::{ComponentHandle as _, ModelRc, SharedString, VecModel};

/// A field shows why its text was refused while the mark carries its id, drops the mark at the
/// next key and commits an edit once.
#[test]
fn a_planner_field_shows_why_it_was_refused_until_the_next_key() {
    const REFUSED: &str = "Tilt must be a number in degrees.";
    on_ui_thread(|| {
        let ui = PlanFieldUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        let committed = Calls::<()>::default();
        let sink = committed.sink();
        ui.on_committed(move || sink(()));
        let edited = Calls::<String>::default();
        let sink = edited.sink();
        ui.on_edited(move |text: SharedString| sink(text.to_string()));
        let description = || {
            pump(0);
            find(&ui, AccessibleRole::TextInput, "Tilt (deg)")
                .accessible_description()
                .unwrap_or_default()
                .to_string()
        };

        keys(&ui, "Tab");
        assert_eq!(description(), "The angle.");
        model.set_refused_text(REFUSED.into());
        model.set_refused_field("axis-turn".into());
        assert_eq!(description(), "The angle.");
        model.set_refused_field("axis-tilt".into());
        assert_eq!(description(), REFUSED);

        type_text(&ui, "3");
        assert_eq!(model.get_refused_field().as_str(), "");
        assert_eq!(description(), "The angle.");
        assert_eq!(edited.take(), ["3".to_string()]);
        keys(&ui, "Return");
        assert_eq!(committed.take().len(), 1);
        keys(&ui, "Return");
        assert_eq!(committed.take(), [] as [(); 0]);
    });
}

/// A field that is off says why, and reports one edit on Enter and one on leaving.
#[test]
fn a_field_that_is_off_says_why() {
    const HINT: &str = "The cube's edge.";
    on_ui_thread(|| {
        let ui = RoughFieldUnit::new().expect("the unit is built");
        let committed = Calls::<()>::default();
        let sink = committed.sink();
        ui.on_committed(move || sink(()));
        let said = || {
            pump(0);
            find(&ui, AccessibleRole::TextInput, "Edge (mm)")
                .accessible_description()
                .unwrap_or_default()
                .to_string()
        };
        for (editable, reason, expected) in [
            (true, "Not now.", HINT),
            (false, "Not now.", "Not now."),
            (false, "", HINT),
            (true, "", HINT),
        ] {
            ui.set_editable(editable);
            ui.set_reason(reason.into());
            assert_eq!(said(), expected, "{editable} {reason:?}");
        }

        keys(&ui, "Tab");
        keys(&ui, "Return");
        assert!(committed.take().is_empty(), "nothing was typed");
        type_text(&ui, "2");
        keys(&ui, "Return");
        assert_eq!(committed.take().len(), 1);
        type_text(&ui, "5");
        keys(&ui, "Tab");
        pump(0);
        assert_eq!(committed.take().len(), 1, "leaving");
    });
}

/// Fit to Weight is off only while the program is busy or no material has a specific gravity,
/// whatever the weight check says.
#[test]
fn fit_to_weight_is_off_only_for_what_typing_cannot_change() {
    const HINT: &str = "Scale the model up or down until its weight matches the carat you typed.";
    on_ui_thread(|| {
        let ui = RoughFormUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        let fits = Calls::<()>::default();
        let sink = fits.sink();
        model.on_fit_to_weight(move || sink(()));
        let rows = [
            (true, false, false, HINT),
            (
                true,
                true,
                false,
                "Not while a plan is running. Wait for it to finish, or cancel it.",
            ),
            (true, false, true, "Wait for the mesh to finish loading."),
            (
                false,
                false,
                false,
                "No material with a known specific gravity is available.",
            ),
        ];
        for (index, (material, running, busy, said)) in rows.into_iter().enumerate() {
            let names: Vec<SharedString> = if material {
                vec!["Quartz (SG 2.65)".into()]
            } else {
                Vec::new()
            };
            model.set_materials(ModelRc::new(VecModel::from(names)));
            model.set_running(running);
            model.set_mesh_busy(busy);
            model.set_weight_check_level(0);
            pump(0);
            let button = find(&ui, AccessibleRole::Button, "Fit to Weight");
            let on = material && !running && !busy;
            assert_eq!(button.accessible_enabled(), Some(on), "row {index}");
            assert_eq!(
                button.accessible_description().as_deref(),
                Some(said),
                "row {index}"
            );
            if index == 0 || index == 3 {
                click(&button);
            }
        }
        assert_eq!(fits.take().len(), 1);
    });
}

/// The two photo buttons stand one under the other in the width the narrow left column leaves
/// the form, so no font makes their row too wide.
#[test]
fn the_button_rows_of_the_planner_fit_the_narrow_window() {
    on_ui_thread(|| {
        let ui = RoughFormUnit::new().expect("the unit is built");
        pleochroma_cut_ui_units::resize!(ui, 290.0, 900.0);
        let model = ui.global::<RoughPlanModel>();
        model.set_inclusions_possible(true);
        pump(0);
        assert!(!exists(&ui, "Rough Color..."), "only a scan has photo buttons");

        model.set_locate_possible(true);
        pump(0);
        let locate = find(
            &ui,
            AccessibleRole::Button,
            "Locate Inclusion from Photos...",
        )
        .absolute_position();
        let color = find(&ui, AccessibleRole::Button, "Rough Color...").absolute_position();
        assert!(color.y >= locate.y + 28.0 + 4.0, "{locate:?} {color:?}");
        assert!((color.x - locate.x).abs() < 0.5, "{locate:?} {color:?}");
    });
}

/// The links of the losses and of the excluded designs are called what they do next.
#[test]
fn the_corrected_names_are_spoken() {
    on_ui_thread(|| {
        let ui = PlanFormUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        model.set_excluded_count(3);
        for (open, losses, excluded) in [
            (false, "Edit the Losses", "Show the Excluded Designs"),
            (true, "Done with the Losses", "Hide the Excluded Designs"),
        ] {
            model.set_losses_open(open);
            model.set_excluded_open(open);
            pump(600);
            assert!(exists(&ui, losses), "{losses}");
            assert!(exists(&ui, excluded), "{excluded}");
        }
        assert!(!exists(
            &ui,
            concat!("Excluded Designs ", "(3): designs the planner leaves out")
        ));
    });
}

/// The folded line of the losses names the rough skin unless the text is the number zero.
#[test]
fn the_folded_losses_name_a_skin_that_counts() {
    on_ui_thread(|| {
        let ui = PlanFormUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        model.set_losses_open(false);
        model.set_kerf_mm("0.30".into());
        model.set_allowance_mm("0.20".into());
        model.set_min_width_mm("1.00".into());
        for (skin, named) in [
            ("0.00", false),
            ("0", false),
            ("0.50", true),
            ("0,5", true),
            ("abc", true),
            ("", true),
        ] {
            model.set_skin_mm(skin.into());
            pump(600);
            let part = if named {
                format!(" \u{00B7} skin {skin}")
            } else {
                String::new()
            };
            let line = format!("kerf 0.30 \u{00B7} allow. 0.20{part} \u{00B7} min 1.00");
            assert!(exists(&ui, &line), "{skin:?}: {line}");
        }
    });
}

/// The material has no frame: its refusal is told below the list, and a pick takes it away.
#[test]
fn the_material_that_is_missing_is_told_at_its_list() {
    const SENTENCE: &str = "Pick a material with a known specific gravity.";
    on_ui_thread(|| {
        let ui = RoughFormUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        let committed = Calls::<()>::default();
        let sink = committed.sink();
        model.on_base_field_committed(move || sink(()));
        let names: Vec<SharedString> = vec!["Quartz (SG 2.65)".into(), "Ruby (SG 4.00)".into()];
        model.set_materials(ModelRc::new(VecModel::from(names)));
        model.set_material_index(0);
        model.set_refused_text(SENTENCE.into());
        model.set_refused_field("carat".into());
        pump(0);
        assert!(!exists(&ui, SENTENCE));
        model.set_refused_field("material".into());
        pump(0);
        assert!(exists(&ui, SENTENCE));

        for _ in 0..30 {
            if focus_path(&ui).iter().any(|id| id.contains("KitCombo")) {
                break;
            }
            keys(&ui, "Tab");
        }
        keys(&ui, "Down");
        pump(0);

        assert_eq!(model.get_refused_field().as_str(), "");
        assert!(!exists(&ui, SENTENCE));
        assert_eq!(committed.take().len(), 1);
    });
}

/// The form mounts the scan card when Rust says so, and the report once there is a verdict and no
/// job runs.
#[test]
fn the_rough_form_mounts_the_card_and_the_report() {
    const BOX: &str = "Unit of the Numbers in a Mesh File";
    on_ui_thread(|| {
        let ui = RoughFormUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        model.set_base_kind(0);
        for shown in [false, true] {
            model.set_scan_card_shown(shown);
            pump(0);
            assert_eq!(exists(&ui, BOX), shown);
        }
        model.set_scan_card_shown(false);
        model.set_scan_verdict(0);
        for (busy, shown) in [(false, true), (true, false)] {
            model.set_mesh_busy(busy);
            pump(0);
            assert_eq!(exists(&ui, "Planned on"), shown, "busy {busy}");
        }
    });
}

/// A refused file is told in a block of its own above the scan card, for every shape of rough
/// but not while a file is read, and Dismiss calls back.
#[test]
fn a_refused_file_has_its_own_block_with_dismiss() {
    const SENTENCE: &str = "This file was not used. The rough stays as it was.";
    on_ui_thread(|| {
        let ui = RoughFormUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        let dismissed = Calls::<()>::default();
        let sink = dismissed.sink();
        model.on_dismiss_scan_refusal(move || sink(()));
        let block = || {
            pump(0);
            [
                exists(&ui, "b.obj"),
                exists(&ui, "The file is too large."),
                exists(&ui, SENTENCE),
                exists(&ui, "refused"),
            ]
        };
        model.set_base_kind(3);
        model.set_scan_verdict(0);
        assert_eq!(block(), [false; 4]);
        model.set_scan_refusal_file("b.obj".into());
        model.set_scan_refusal_text("The file is too large.".into());
        assert_eq!(block(), [true; 4]);
        assert!(exists(&ui, "Planned on"));

        model.set_base_kind(0);
        assert_eq!(block(), [true; 4]);

        model.set_mesh_busy(true);
        assert_eq!(block(), [false; 4]);

        model.set_mesh_busy(false);
        pump(0);
        click(&find(&ui, AccessibleRole::Button, "Dismiss"));
        assert_eq!(dismissed.take().len(), 1);

        model.set_scan_refusal_text("".into());
        assert!(!block()[2]);
    });
}

/// The field and its line follow `time_limit_applies` and nothing else: a scan and an inclusion
/// row alone do not show them.
#[test]
fn the_time_limit_field_is_there_while_the_limit_applies() {
    on_ui_thread(|| {
        let ui = PlanFormUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        let look = || exists(&ui, "Scan Plan Time Limit (s)");
        assert!(!look(), "nothing set");

        model.set_locate_possible(true);
        model.set_inclusion_rows(ModelRc::new(VecModel::from(vec![SharedString::from(
            "Inclusion 1: 2.0 x 2.0 x 2.0 mm, 4.2 mm3",
        )])));
        pump(0);
        assert!(!look(), "a scan with an inclusion");

        model.set_time_limit_applies(true);
        pump(0);
        assert!(look());
        assert!(exists(&ui, "Such plans use a coarser grid and every core."));

        model.set_time_limit_applies(false);
        pump(0);
        assert!(!look(), "the limit no longer applies");
    });
}
