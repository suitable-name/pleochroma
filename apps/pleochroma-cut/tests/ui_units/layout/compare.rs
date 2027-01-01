//! The comparison view reports the size of its picture slot, also right after it is mounted,
//! names its sides and renderers, and its figures strip words its footnote and pattern row.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, CompareMetricRow, CompareMetricsStripUnit, CompareModel,
    CompareViewUnit, RetargetModel, TargetSectionUnit, click, exists, find, keys, on_ui_thread,
    pump, step_focus,
};
use slint::{ComponentHandle as _, ModelRc, VecModel};
use uiprobe::{ElementHandle, ElementRoot};

/// Lets the debounce timer report what the view has to report.
fn settle() {
    pump(200);
    pump(200);
}

#[test]
fn every_comparison_offers_the_split_and_the_figures() {
    on_ui_thread(|| {
        let ui = CompareViewUnit::new().expect("the unit is built");
        let model = ui.global::<CompareModel>();
        model.set_is_open(true);
        ui.set_mounted(true);
        let split = || ElementHandle::find_by_accessible_label(&ui, "Split Slider").count() > 0;
        let figures = || said(&ui).iter().any(|text| text.starts_with("Contrast: "));
        one_row(&model);
        for (after_waiting, before_unavailable, shown) in [
            (false, false, true),
            (true, false, false),
            (false, true, false),
        ] {
            model.set_after_waiting(after_waiting);
            model.set_before_unavailable(before_unavailable);
            settle();
            let case = format!("{after_waiting} {before_unavailable}");
            assert_eq!(split(), shown, "{case}");
            assert_eq!(figures(), shown, "{case}");
        }

        model.set_after_waiting(false);
        model.set_before_unavailable(false);
        model.set_metric_rows(ModelRc::new(VecModel::from(Vec::<CompareMetricRow>::new())));
        model.set_metric_note("".into());
        settle();
        assert!(split(), "no figures");
        assert!(!figures(), "no figures");
    });
}

/// Every label and description the elements of `ui` carry.
fn said(ui: &impl ElementRoot) -> Vec<String> {
    ui.root_element()
        .query_descendants()
        .find_all()
        .iter()
        .flat_map(|element| [element.accessible_label(), element.accessible_description()])
        .flatten()
        .map(|text| text.to_string())
        .collect()
}

#[test]
fn the_divider_names_the_two_sides_as_the_session_does() {
    on_ui_thread(|| {
        let ui = CompareViewUnit::new().expect("the unit is built");
        let model = ui.global::<CompareModel>();
        model.set_mode_index(1);
        model.set_is_open(true);
        ui.set_view_w(900.0);
        ui.set_mounted(true);
        let divider = || {
            find(&ui, AccessibleRole::Slider, "Split Divider")
                .accessible_description()
                .map(String::from)
        };
        let pill = |label: &str| {
            find(&ui, AccessibleRole::RadioButton, label)
                .accessible_description()
                .map(String::from)
        };
        for (before, after) in [
            ("Baseline (12:04)", "Current Design"),
            ("Variant 1", "Variant 2"),
        ] {
            model.set_before_label(before.into());
            model.set_after_label(after.into());
            settle();
            assert_eq!(
                divider(),
                Some(format!(
                    "Left and Right move the divider. Left of it: Before, {before}. Right of it: \
                     After, {after}."
                ))
            );
            assert_eq!(
                pill("Overlay"),
                Some(format!(
                    "Draw the difference on top of the After side, {after}: red where material \
                     was removed, green where it was added."
                ))
            );
            assert_eq!(
                pill("Split Slider").as_deref(),
                Some(
                    "Show both stones in one picture, with a divider you can drag: Before on \
                     the left, After on the right."
                )
            );
            assert_eq!(
                pill("Side by Side").as_deref(),
                Some(
                    "Show the two stones next to each other: Before on the left, After on the \
                     right."
                )
            );
            for text in said(&ui) {
                for typed in ["changed one", "changed design", "candidate"] {
                    assert!(!text.contains(typed), "{typed:?} in {text:?}");
                }
            }
        }
        model.set_after_label("Other".into());
        settle();
        assert!(divider().is_some_and(|text| text.ends_with("Right of it: After, Other.")));

        for (after_waiting, before_unavailable) in [(true, false), (false, true)] {
            model.set_after_waiting(after_waiting);
            model.set_before_unavailable(before_unavailable);
            settle();
            assert!(!exists(&ui, "Overlay"), "{after_waiting} {before_unavailable}");
            assert!(!exists(&ui, "Split Slider"), "{after_waiting} {before_unavailable}");
        }
    });
}

#[test]
fn the_renderer_pills_choose_by_their_names() {
    on_ui_thread(|| {
        let ui = CompareViewUnit::new().expect("the unit is built");
        let model = ui.global::<CompareModel>();
        let calls = Calls::<i32>::default();
        let sink = calls.sink();
        model.on_renderer_changed(sink);
        model.set_is_open(true);
        let pill = |label: &str| find(&ui, AccessibleRole::RadioButton, label);
        for view_w in [900.0, 500.0] {
            ui.set_view_w(view_w);
            for way in ["click", "Space", "default action"] {
                // The place of each pill in the Tab order, after the three layout pills.
                for (label, index, stop) in
                    [("Path-Traced", 1, 5), ("Ray-Traced", 2, 6), ("Solid", 0, 4)]
                {
                    ui.set_mounted(false);
                    settle();
                    ui.set_mounted(true);
                    settle();
                    let element = pill(label);
                    match way {
                        "click" => click(&element),
                        "Space" => {
                            for _ in 0..stop {
                                step_focus(&ui, true);
                            }
                            keys(&ui, "Space");
                        }
                        _ => element.invoke_accessible_default_action(),
                    }
                    let case = format!("{label} by {way} at {view_w}");
                    assert_eq!(model.get_renderer_index(), index, "{case}");
                    assert_eq!(calls.take(), [index], "{case}");
                    let checked: Vec<&str> = ["Solid", "Path-Traced", "Ray-Traced"]
                        .into_iter()
                        .filter(|&other| pill(other).accessible_checked() == Some(true))
                        .collect();
                    assert_eq!(checked, [label], "{case}");
                }
            }
            assert_eq!(
                pill("Path-Traced").accessible_description().as_deref(),
                Some(
                    "Draw both stones with the Path-Traced renderer, which follows the light \
                     through the stone. It looks more like the real thing and takes a moment \
                     after you stop turning."
                )
            );
        }
    });
}

#[test]
fn a_long_material_name_leaves_the_index_in_sight() {
    on_ui_thread(|| {
        let ui = TargetSectionUnit::new().expect("the unit is built");
        let model = ui.global::<RetargetModel>();
        model.set_target_material_ri("1.540".into());
        model.set_target_critical_angle("40.5".into());
        for name in ["Quartz".to_owned(), "A".repeat(90)] {
            model.set_target_material_name(name.as_str().into());
            pump(0);
            let critical = find(&ui, AccessibleRole::Text, "critical 40.5");
            let index = find(&ui, AccessibleRole::Text, "n_D 1.540");
            let right = critical.absolute_position().x + critical.size().width;
            assert!(right <= 480.0 - 8.0, "{name}: {right}");
            let index_right = index.absolute_position().x + index.size().width;
            assert!(critical.absolute_position().x >= index_right, "{name}");
            let label = format!("Target: {name}, n_D 1.540, critical angle 40.5");
            let group = find(&ui, AccessibleRole::Groupbox, &label);
            assert!((group.size().width - 480.0).abs() < 0.5, "{}", group.size().width);
        }
    });
}

/// The first sentence under the figures.
const FOOTNOTE: &str = "Table up under the grading tray, head shadow 16\u{b0}, each side in its \
                        own material.";

/// One row of figures, with the pattern rows standing after it.
fn one_row(model: &CompareModel<'_>) {
    model.set_metric_rows(ModelRc::new(VecModel::from(vec![CompareMetricRow {
        label: "Contrast".into(),
        before: "1".into(),
        after: "2".into(),
        change: "+1".into(),
        verdict: "better".into(),
        tone: 1,
    }])));
    model.set_pattern_first_row(1);
}

#[test]
fn the_footnote_says_that_each_side_has_its_own_material() {
    on_ui_thread(|| {
        let ui = CompareMetricsStripUnit::new().expect("the unit is built");
        let model = ui.global::<CompareModel>();
        one_row(&model);
        let footnotes = || {
            said(&ui)
                .into_iter()
                .filter(|text| text.starts_with(FOOTNOTE))
                .collect::<Vec<_>>()
        };
        for (state, tilt_done, has_aset) in [
            (1, false, false),
            (2, false, true),
            (3, true, false),
            (3, true, true),
            (0, false, false),
        ] {
            model.set_pattern_state(state);
            model.set_tilt_done(tilt_done);
            model.set_has_aset(has_aset);
            settle();
            let case = format!("{state} {tilt_done} {has_aset}");
            let found = footnotes();
            assert_eq!(found.len(), 1, "{case}: {found:?}");
            let text = &found[0];
            let tilt = " Tilt rows are means over four axes, tilted up ";
            assert_eq!(text.contains(tilt), tilt_done, "{case}: {text}");
            let pattern = " The pattern rows and maps are rated table up and rocked by up to \
                           6\u{b0} under the grading tray.";
            assert!(text.contains(pattern), "{case}: {text}");
            let zones = " The zones do not depend on the lighting.";
            assert_eq!(text.ends_with(zones), has_aset, "{case}: {text}");
        }
        model.set_metric_rows(ModelRc::new(VecModel::from(Vec::<CompareMetricRow>::new())));
        settle();
        assert_eq!(footnotes(), Vec::<String>::new());
    });
}

#[test]
fn the_rate_row_reads_out_its_full_sentence() {
    on_ui_thread(|| {
        let ui = CompareMetricsStripUnit::new().expect("the unit is built");
        let model = ui.global::<CompareModel>();
        let calls = Calls::<()>::default();
        let sink = calls.sink();
        model.on_pattern_requested(move || sink(()));
        one_row(&model);
        let measuring = "The viewer's reflection, the static area and the light mix of both \
                         stones are being measured.";
        for (state, row, hint) in [
            (1, "Pattern: rating failed", "no thread"),
            (2, "Pattern: measuring", measuring),
            (3, "", ""),
        ] {
            model.set_pattern_state(state);
            model.set_pattern_missing(row.into());
            model.set_pattern_missing_hint(hint.into());
            settle();
            if state == 3 {
                assert!(!exists(&ui, "Rate the Pattern"));
                assert!(!exists(&ui, "Rating..."));
                assert!(!said(&ui).iter().any(|text| text.starts_with("Pattern: ")));
                continue;
            }
            let line = find(&ui, AccessibleRole::Text, &format!("{row}. {hint}"));
            assert!(line.size().width > 0.0, "{state}");
            let label = if state == 1 {
                "Rate the Pattern"
            } else {
                "Rating..."
            };
            let button = find(&ui, AccessibleRole::Button, label);
            assert_eq!(button.accessible_enabled(), Some(state == 1), "{state}");
            if state == 1 {
                click(&button);
                assert_eq!(calls.take().len(), 1);
            }
        }
    });
}

#[test]
fn a_freshly_mounted_comparison_reports_its_size_once() {
    on_ui_thread(|| {
        let ui = CompareViewUnit::new().expect("the unit is built");
        let model = ui.global::<CompareModel>();
        let calls = Calls::<(f32, f32)>::default();
        let sink = calls.sink();
        model.on_size_changed(move |width, height| sink((width, height)));

        model.set_is_open(true);
        ui.set_mounted(true);
        settle();
        let reported = calls.take();
        assert_eq!(reported.len(), 1, "a mounted view: {reported:?}");
        let (width, height) = reported[0];
        assert!(width > 0.0 && height > 0.0, "{reported:?}");
        assert!((width - model.get_image_width()).abs() < f32::EPSILON);
        assert!((height - model.get_image_height()).abs() < f32::EPSILON);

        pump(1000);
        assert_eq!(calls.take().len(), 0, "an idle view");

        ui.set_view_w(700.0);
        settle();
        let narrower = calls.take();
        assert_eq!(narrower.len(), 1, "{narrower:?}");
        assert!(narrower[0].0 < width, "{narrower:?}");

        ui.set_mounted(false);
        settle();
        ui.set_mounted(true);
        settle();
        assert_eq!(calls.take().len(), 1, "mounted again");

        model.set_is_open(false);
        ui.set_mounted(false);
        settle();
        ui.set_mounted(true);
        settle();
        assert_eq!(calls.take().len(), 0, "no comparison is open");
        model.set_is_open(true);
        settle();
        let opened = calls.take();
        assert_eq!(opened.len(), 1, "{opened:?}");

        model.set_mode_index(1);
        settle();
        let full = calls.take();
        assert_eq!(full.len(), 1, "{full:?}");
        assert!(full[0].0 > opened[0].0, "the whole width: {full:?}");
    });
}
