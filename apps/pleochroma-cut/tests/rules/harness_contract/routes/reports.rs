//! Source facts about what the shared routes report as driven, where they turn the wheel and
//! which steps they serve.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{SourceText, flat};
use std::collections::BTreeSet;

/// The routes' folder and the file that declares it.
fn route_files() -> Vec<SourceText> {
    let mut files = sources("src/harness_routes", "rs");
    files.push(source("src/harness_routes.rs"));
    files
}

/// The paths of the route files for which `holds` is true.
fn paths_where(holds: impl Fn(&SourceText) -> bool) -> BTreeSet<String> {
    route_files()
        .iter()
        .filter(|file| holds(file))
        .map(|file| file.path().to_owned())
        .collect()
}

#[test]
fn the_routes_turn_the_wheel_in_one_file() {
    assert_eq!(
        paths_where(|file| file.code().contains(".wheel_at(")),
        BTreeSet::from([
            "src/harness_routes/planner.rs".to_owned(),
            "src/harness_routes/scroll.rs".to_owned(),
        ])
    );
    assert_eq!(
        paths_where(|file| file.code().contains("fn sweep_control(")),
        BTreeSet::from(["src/harness_routes/solving/retarget.rs".to_owned()])
    );
    for name in ["START_PAVILION", "START_CROWN"] {
        assert_eq!(
            paths_where(|file| file.code().contains(name)),
            BTreeSet::new(),
            "{name}"
        );
    }
}

/// The callback names written behind `.credit(` in the white-space-folded `code`.
fn credits(code: &str) -> BTreeSet<String> {
    flat(code)
        .split(".credit(")
        .skip(1)
        .filter_map(|rest| rest.trim_start().strip_prefix('"'))
        .filter_map(|rest| rest.split_once('"'))
        .map(|(name, _)| name.to_owned())
        .collect()
}

/// The files of the solving and stone routes, each with the callbacks its controls end in.
const CREDITED: &[(&str, &[&str])] = &[
    (
        "solving/solve.rs",
        &[
            "EditorModel.auto_solve_budget_ms_changed",
            "EditorModel.commit_preform",
            "EditorModel.commit_stone_width",
            "EditorModel.deep_solve",
            "EditorModel.solve",
            "VerdictModel.fix_reason",
        ],
    ),
    ("solving/imported.rs", &["EditorModel.adopt_meet"]),
    (
        "solving/optimize.rs",
        &[
            "EditorModel.optimize",
            "EditorModel.optimize_apply",
            "OptimizeModel.preset_changed",
            "OptimizeModel.select_candidate",
        ],
    ),
    (
        "solving/paths.rs",
        &[
            "PathsModel.apply",
            "PathsModel.explore",
            "PathsModel.look_at_design",
            "PathsModel.preview",
        ],
    ),
    (
        "solving/history.rs",
        &[
            "CompareModel.open_snapshot",
            "EditorModel.compare_to_snapshot",
            "HistoryModel.jump",
            "VariantsModel.close_diff",
            "VariantsModel.compare_text",
            "VariantsModel.open_variant",
            "VariantsModel.submit_form",
        ],
    ),
    (
        "solving/raw_text.rs",
        &["RawTextModel.apply", "RawTextModel.compare"],
    ),
    (
        "solving/retarget.rs",
        &[
            "RetargetModel.apply",
            "SweepModel.run",
            "SweepModel.use_selected",
        ],
    ),
    (
        "solving/tuning.rs",
        &[
            "SweepModel.run_2d",
            "SweepModel.use_cells",
            "TrialsModel.keep_trial",
            "TrialsModel.restore",
            "TrialsModel.select",
            "TrialsModel.set_as_baseline",
            "TuneModel.accept",
            "TuneModel.next_tier",
            "TuneModel.nudge",
        ],
    ),
    (
        "stone/axis.rs",
        &[
            "CrystalAxisModel.color_preset_chosen",
            "CrystalAxisModel.drag_cancel",
            "CrystalAxisModel.drag_end",
            "CrystalAxisModel.geometry_preset_chosen",
            "CrystalAxisModel.second_axis_changed",
            "CrystalAxisModel.show_axis_toggled",
            "SettingsModel.c_axis_angles_changed",
            "SettingsModel.c_axis_override_changed",
        ],
    ),
    (
        "stone/effects.rs",
        &[
            "EditorModel.commit_stone_width",
            "RenderEffectsModel.inclusion_preset_chosen",
            "RenderEffectsModel.inclusions_edited",
            "RenderEffectsModel.structure_edited",
            "RenderEffectsModel.structure_reseed",
            "SettingsModel.edge_rounding_changed",
            "SettingsModel.girdle_frosted_changed",
            "SettingsModel.stone_inclusion_edited",
        ],
    ),
];

#[test]
fn the_solving_and_stone_routes_credit_what_their_controls_call() {
    let read = |code: &str| {
        let sample = SourceText::new("src/harness_routes/a.rs", code).expect("a Rust sample");
        credits(&sample.code_and_strings())
    };
    assert_eq!(
        read("fn a() { op.credit(\"AModel.go\"); op.credit(\n \"BModel.go\" ); }"),
        BTreeSet::from(["AModel.go".to_owned(), "BModel.go".to_owned()])
    );
    assert_eq!(read("// op.credit(\"AModel.go\");\n"), BTreeSet::new());
    assert_eq!(
        read("fn a() { let x = \"AModel.go\"; }"),
        BTreeSet::new()
    );

    for (file, names) in CREDITED {
        let path = format!("src/harness_routes/{file}");
        let wanted: BTreeSet<String> = names.iter().map(|&name| name.to_owned()).collect();
        assert_eq!(
            credits(&source(&path).code_and_strings()),
            wanted,
            "{file}"
        );
    }
    for table in ["solving.rs", "stone.rs"] {
        let path = format!("src/harness_routes/{table}");
        let code = source(&path).code_and_strings();
        assert!(!code.contains("Model."), "{table} names a callback");
    }
}

#[test]
fn no_route_refuses_a_lesson() {
    for form in [
        "unknown_step",
        "step.index",
        "no route for step",
        "no view mode route for",
        "no route for the state step",
        "no custom material is known",
    ] {
        assert_eq!(
            paths_where(|file| file.code_and_strings().contains(form)),
            BTreeSet::new(),
            "{form}"
        );
    }
}
