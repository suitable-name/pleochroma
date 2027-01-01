//! The Optimize comparison pane: what its apply button and its picker say. And the colors of
//! the words in the Retarget tables.

use pleochroma_cut_ui_units::{
    AccessibleRole, BaselineDiffStatus, Calls, CandidateRowUnit, CompareModel,
    OptimizerComparePaneUnit, RetargetCandidateItem, RetargetInk, RetargetRisk, Theme, click,
    exists, find, find_id, on_ui_thread, pump,
};
use slint::{ComponentHandle as _, LogicalPosition, platform::WindowEvent};

#[test]
fn the_badges_follow_high_contrast() {
    on_ui_thread(|| {
        let ui = OptimizerComparePaneUnit::new().expect("the unit is built");
        let theme = ui.global::<Theme>();
        let ink = ui.global::<RetargetInk>();
        let mut safe = Vec::new();
        for high_contrast in [false, true] {
            theme.set_high_contrast(high_contrast);
            pump(0);
            for (risk, token) in [
                (RetargetRisk::Safe, theme.get_accent_emerald()),
                (RetargetRisk::Marginal, theme.get_accent_amber()),
                (RetargetRisk::Windows, theme.get_accent_ruby()),
                (RetargetRisk::NotChanged, theme.get_text_muted()),
                (RetargetRisk::NoMeasure, theme.get_text_muted()),
            ] {
                assert_eq!(ink.invoke_risk(risk), token, "{risk:?} {high_contrast}");
            }
            for (status, token) in [
                (BaselineDiffStatus::Same, theme.get_accent_emerald()),
                (BaselineDiffStatus::Changed, theme.get_accent_amber()),
                (BaselineDiffStatus::Moved, theme.get_accent_purple()),
                (BaselineDiffStatus::Added, theme.get_accent_cyan()),
                (BaselineDiffStatus::Removed, theme.get_accent_ruby()),
            ] {
                assert_eq!(ink.invoke_status(status), token, "{status:?} {high_contrast}");
            }
            safe.push(ink.invoke_risk(RetargetRisk::Safe));
        }
        assert_ne!(safe[0], safe[1]);
    });
}

#[test]
fn a_verdict_is_green_only_when_it_is_valid() {
    const SPOKEN: &str = "1. Balanced, score 81.0, Not valid";
    on_ui_thread(|| {
        let ui = CandidateRowUnit::new().expect("the unit is built");
        let theme = ui.global::<Theme>();
        let ink = ui.global::<RetargetInk>();
        assert_eq!(ink.invoke_verdict(true), theme.get_success());
        assert_eq!(ink.invoke_verdict(false), theme.get_danger());

        ui.set_item(RetargetCandidateItem {
            rank: 1,
            label: "Balanced".into(),
            score: "81.0".into(),
            verdict: "Not valid".into(),
            ..RetargetCandidateItem::default()
        });
        pump(0);
        let row = find(&ui, AccessibleRole::ListItem, SPOKEN);
        assert_eq!(row.accessible_label().as_deref(), Some(SPOKEN));
    });
}

#[test]
fn the_narrow_comparison_scrolls_to_its_footer_and_the_wide_one_already_fits() {
    on_ui_thread(|| {
        for (width, height) in [(640.0, 360.0), (900.0, 700.0)] {
            let ui = OptimizerComparePaneUnit::new().expect("the unit is built");
            ui.set_pane_width(width);
            ui.set_pane_height(height);
            pump(0);
            let viewport = find_id(&ui, "OptimizerComparePane::comparison_scroll");
            let origin = viewport.absolute_position();
            let extent = viewport.size();
            assert!((extent.width - width).abs() <= 1.0 && (extent.height - height).abs() <= 1.0);
            let right = origin.x + extent.width;
            let bottom = origin.y + extent.height;

            let model = ui.global::<CompareModel>();
            assert!(
                model.get_can_keep(),
                "the fixture starts with an applicable candidate"
            );
            let kept = Calls::<()>::default();
            let sink = kept.sink();
            model.on_keep(move || sink(()));
            let footer = || {
                let button = find(&ui, AccessibleRole::Button, "Apply This Candidate");
                let point = button.absolute_position();
                let size = button.size();
                assert!(size.width > 0.0 && size.height > 0.0);
                assert!(
                    point.x >= origin.x && point.x + size.width <= right,
                    "button {point:?} {size:?} is outside viewport {origin:?} {extent:?} horizontally"
                );
                assert!(
                    point.y >= origin.y && point.y + size.height <= bottom,
                    "button {point:?} {size:?} is outside viewport {origin:?} {extent:?} vertically"
                );
                button
            };
            let shown = || exists(&ui, "Apply This Candidate");
            let narrow = width < 650.0;
            assert_eq!(shown(), !narrow, "initial visibility at {width} x {height}");
            let before = (!narrow).then(|| footer().absolute_position());

            let position = LogicalPosition::new(right - 5.0, origin.y + extent.height / 2.0);
            let wheel = |delta_y| {
                ui.window().dispatch_event(WindowEvent::PointerMoved { position });
                ui.window().dispatch_event(WindowEvent::PointerScrolled {
                    position,
                    delta_x: 0.0,
                    delta_y,
                });
                pump(200);
            };
            wheel(-600.0);
            let after = footer().absolute_position();
            if let Some(position) = before {
                assert!((position.x - after.x).abs() <= 1.0 && (position.y - after.y).abs() <= 1.0);
            }
            assert_eq!(kept.take(), [] as [(); 0]);

            model.set_keep_problem("Pick a candidate first.".into());
            pump(0);
            let disabled = footer();
            assert_eq!(disabled.accessible_enabled(), Some(false));
            click(&disabled);
            assert_eq!(kept.take(), [] as [(); 0]);

            model.set_keep_problem("".into());
            pump(0);
            let enabled = footer();
            assert_eq!(enabled.accessible_enabled(), Some(true));
            click(&enabled);
            assert_eq!(kept.take(), [()]);

            wheel(600.0);
            assert_eq!(shown(), !narrow, "restored visibility at {width} x {height}");
            if let Some(position) = before {
                let restored = footer().absolute_position();
                assert!((position.x - restored.x).abs() <= 1.0 && (position.y - restored.y).abs() <= 1.0);
            }
            assert_eq!(kept.take(), [] as [(); 0]);
        }
    });
}

#[test]
fn the_apply_button_of_the_comparison_explains_itself() {
    const WHY: &str = "Pick a candidate first.";
    const HINT: &str = "Apply this candidate to the design as one undo step.";
    const PICKER: &str = "Choose the stone the candidate is compared with: the design as it is, \
                          or as it was before the last Retarget.";
    on_ui_thread(|| {
        let ui = OptimizerComparePaneUnit::new().expect("the unit is built");
        let model = ui.global::<CompareModel>();
        let kept = Calls::<()>::default();
        let sink = kept.sink();
        model.on_keep(move || sink(()));
        let apply = || find(&ui, AccessibleRole::Button, "Apply This Candidate");
        let state = || {
            let button = apply();
            (
                button.accessible_enabled(),
                button.accessible_description().map(|text| text.to_string()),
            )
        };

        model.set_keep_problem(WHY.into());
        pump(0);
        assert_eq!(state(), (Some(false), Some(WHY.to_owned())));
        click(&apply());
        assert_eq!(kept.take().len(), 0);

        model.set_keep_problem("".into());
        pump(0);
        assert_eq!(state(), (Some(true), Some(HINT.to_owned())));
        click(&apply());
        assert_eq!(kept.take().len(), 1);

        assert!(!exists(&ui, "Compare Against"), "no picker without a reference");
        model.set_reference_available(true);
        pump(0);
        let picker = find(&ui, AccessibleRole::Combobox, "Compare Against");
        assert_eq!(picker.accessible_description().as_deref(), Some(PICKER));
    });
}
