//! One row of the Render Jobs window, and the rows of the Retarget proposal table.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, JobRowUnit, ProposalTableUnit, RenderJobRow, RenderJobsModel,
    RetargetModel, RetargetRisk, RetargetRowItem, find, on_ui_thread, pump,
};
use slint::{ComponentHandle as _, ModelRc, VecModel};

#[test]
fn a_row_is_greyed_by_its_state_and_not_by_its_word() {
    on_ui_thread(|| {
        let ui = ProposalTableUnit::new().expect("the unit is built");
        let row = |name: &str, risk, word: &str| RetargetRowItem {
            block: "Crown".into(),
            name: name.into(),
            old_angle: "0.00".into(),
            new_angle: "0.00".into(),
            margin: "-".into(),
            risk,
            risk_label: word.into(),
            ..RetargetRowItem::default()
        };
        ui.global::<RetargetModel>()
            .set_rows(ModelRc::new(VecModel::from(vec![
                row("Table", RetargetRisk::NotChanged, "Left alone"),
                row("P1", RetargetRisk::Safe, "Not changed"),
            ])));
        pump(0);
        for (name, word, opacity) in [("Table", "Left alone", 0.6), ("P1", "Not changed", 1.0)] {
            let label =
                format!("{name} (Crown): 0.00 now, 0.00 after, margin -, {word}");
            let drawn: f32 = find(&ui, AccessibleRole::ListItem, &label).computed_opacity();
            assert!((drawn - opacity).abs() < 1e-3, "{name}: {drawn}");
        }
    });
}

#[test]
fn a_row_names_its_job_by_the_id() {
    on_ui_thread(|| {
        let ui = JobRowUnit::new().expect("the unit is built");
        let jobs = ui.global::<RenderJobsModel>();
        let loaded = Calls::<i32>::default();
        let sink = loaded.sink();
        jobs.on_load_job_view(sink);
        let row = |id: i32| RenderJobRow {
            id,
            label: "Ring".into(),
            state_word: "queued".into(),
            state_text: "Queued".into(),
            can_load_view: true,
            ..RenderJobRow::default()
        };

        ui.set_job(row(7));
        pump(0);
        let short = find(&ui, AccessibleRole::Text, "Job 7").size().width;
        assert!(short >= 34.0, "{short}");

        jobs.set_pick_view_mode(true);
        pump(0);
        find(&ui, AccessibleRole::Button, "Load the view of job 7")
            .invoke_accessible_default_action();
        pump(0);
        assert_eq!(loaded.take(), [7]);
        assert!(!jobs.get_pick_view_mode());

        ui.set_job(row(1_234_567));
        pump(0);
        let long = find(&ui, AccessibleRole::Text, "Job 1234567")
            .size()
            .width;
        assert!(long > short, "{long} {short}");
    });
}
