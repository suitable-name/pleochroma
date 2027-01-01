#[cfg(feature = "adaptive-sampling")]
use super::AdaptiveArgs;
use super::{
    Command, ExportFormat, Exposure, JobCommandKind, MaterialArg, Mode, PathCacheArgs,
    RenderJobArgs, ReportFormat, Topic, parse,
    types::{LIGHTING_NAMES, PRESET_NAMES},
};
use pleochroma::{
    color::HighlightRule,
    optics::{LightingPreset, tables::OpticsTables},
};
use pleochroma_cut_core::{CANONICAL_LIGHTING_PRESET, ObjectivePreset, ShareView};
use pleochroma_editor::{
    optimize_view::{DEFAULT_BUDGET, DEFAULT_CANDIDATES, DEFAULT_STARTS},
    retarget::CrownShift,
};
use pleochroma_render_jobs::{ComputeChoice, LocalEngines, TransferChoice};
use std::path::PathBuf;

fn argv(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_string).collect()
}

fn parsed(line: &str) -> Command {
    parse(&argv(line)).unwrap_or_else(|e| panic!("{line:?} should parse: {e}"))
}

fn error(line: &str) -> String {
    parse(&argv(line)).expect_err("this line should not parse")
}

#[test]
fn no_words_and_help_words_give_help() {
    assert_eq!(parse(&[]), Ok(Command::Help(Topic::Root)));
    assert_eq!(parsed("--help"), Command::Help(Topic::Root));
    assert_eq!(parsed("help sweep"), Command::Help(Topic::Sweep));
    assert_eq!(parsed("retarget --help"), Command::Help(Topic::Retarget));
    // Help wins over a missing design.
    assert_eq!(parsed("metrics --tilt -h"), Command::Help(Topic::Metrics));
    assert_eq!(parsed("--version"), Command::Version);
}

#[test]
fn the_licenses_flag_is_accepted_by_the_parser() {
    assert_eq!(parsed("--licenses"), Command::Licenses);
}

/// The two commands that compared two figure models are unknown words with no help page of their
/// own. `calibrate-precision` stays: it measures only the figures in use.
#[test]
fn the_commands_that_compared_two_figure_models_are_gone() {
    for (word, line) in [
        (
            "calibrate-figures",
            "calibrate-figures library.sqlite --limits-out limits.csv",
        ),
        ("calibrate-times", "calibrate-times --out times.csv"),
    ] {
        let message = error(line);
        assert!(
            message.starts_with(&format!("unknown command {word:?}")),
            "{message}"
        );
        assert!(!message.contains("calibrate-precision"), "{message}");
        assert_eq!(Topic::of(word), Topic::Root);
    }
    assert!(matches!(
        parsed("calibrate-precision library.sqlite --out precision.csv"),
        Command::CalibratePrecision(_)
    ));
}

/// Fails when `calibrate-precision` starts without a library or without a file to write.
#[test]
fn calibrate_precision_needs_a_library_and_an_out_file() {
    assert_eq!(
        error("calibrate-precision --out precision.csv"),
        "\"calibrate-precision\" needs one design library (see --help)"
    );
    assert_eq!(
        error("calibrate-precision library.sqlite"),
        "\"calibrate-precision\" needs --out PATH (see --help)"
    );
}

#[test]
fn an_unknown_command_names_the_choices() {
    let message = error("frobnicate x.asc");
    assert!(
        message.contains("unknown command \"frobnicate\""),
        "{message}"
    );
    assert!(message.contains("retarget"), "{message}");
}

#[test]
fn info_takes_a_design_and_its_flags() {
    let Command::Info(args) = parsed("info stone.asc --json --db lib.sqlite --out r.json") else {
        panic!("expected info");
    };
    assert_eq!(args.design, PathBuf::from("stone.asc"));
    assert!(args.json);
    assert_eq!(args.db, Some(PathBuf::from("lib.sqlite")));
    assert_eq!(args.out, Some(PathBuf::from("r.json")));
}

#[test]
fn a_design_is_required() {
    assert!(error("info").contains("needs a design file"));
    assert!(error("solve --json").contains("needs a design file"));
    assert!(error("export --out x.asc").contains("needs a design file"));
}

#[test]
fn an_unknown_flag_names_the_command() {
    assert_eq!(
        error("solve a.asc --frob"),
        "unknown flag \"--frob\" for \"solve\" (see --help)"
    );
    assert_eq!(
        error("export a.asc --tilt"),
        "unknown flag \"--tilt\" for \"export\" (see --help)"
    );
}

#[test]
fn a_flag_without_its_value_is_named() {
    assert_eq!(
        error("solve a.asc --out"),
        "--out needs a value (see --help)"
    );
    assert_eq!(
        error("metrics a.asc --ri"),
        "--ri needs a value (see --help)"
    );
}

#[test]
fn solve_takes_an_output() {
    let Command::Solve(args) = parsed("solve a.asc --out a.psdd") else {
        panic!("expected solve");
    };
    assert_eq!(args.out, Some(PathBuf::from("a.psdd")));
    assert!(!args.json);
}

#[test]
fn metrics_defaults_and_flags() {
    let Command::Metrics(plain) = parsed("metrics a.psdd") else {
        panic!("expected metrics");
    };
    assert_eq!(plain.format, ReportFormat::Text);
    assert!(!plain.tilt);
    assert_eq!(plain.material, None);
    assert_eq!(plain.lighting, CANONICAL_LIGHTING_PRESET);

    let Command::Metrics(args) =
        parsed("metrics a.psdd --material Sapphire --tilt --csv --lighting tent")
    else {
        panic!("expected metrics");
    };
    assert_eq!(
        args.material,
        Some(MaterialArg::Named("Sapphire".to_string()))
    );
    assert!(args.tilt);
    assert_eq!(args.format, ReportFormat::Csv);
    assert_eq!(args.lighting, LightingPreset::LightTent);
}

#[test]
fn metrics_takes_the_aset_grid_flag_for_the_text_report_only() {
    let Command::Metrics(plain) = parsed("metrics a.psdd") else {
        panic!("expected metrics");
    };
    assert!(!plain.aset_grid);
    let Command::Metrics(grid) = parsed("metrics a.psdd --ri 1.76 --aset-grid") else {
        panic!("expected metrics");
    };
    assert!(grid.aset_grid);
    assert_eq!(grid.format, ReportFormat::Text);
    assert!(error("metrics a.psdd --aset-grid --json").contains("text report"));
    assert!(error("metrics a.psdd --csv --aset-grid").contains("text report"));
}

#[test]
fn metrics_takes_the_ri_range_flag_for_every_format() {
    let Command::Metrics(plain) = parsed("metrics a.psdd") else {
        panic!("expected metrics");
    };
    assert!(!plain.ri_range);
    let Command::Metrics(text) = parsed("metrics a.psdd --ri 1.76 --ri-range") else {
        panic!("expected metrics");
    };
    assert!(text.ri_range);
    assert_eq!(text.format, ReportFormat::Text);
    for (flag, format) in [("--json", ReportFormat::Json), ("--csv", ReportFormat::Csv)] {
        let Command::Metrics(args) = parsed(&format!("metrics a.psdd --ri-range {flag} --tilt"))
        else {
            panic!("expected metrics");
        };
        assert!(args.ri_range && args.tilt);
        assert_eq!(args.format, format);
    }
    assert!(error("metrics a.psdd --ri-range --csv --aset-grid").contains("text report"));
    assert!(error("metrics a.psdd --ri-range --json --csv").contains("not both"));
}

#[test]
fn metrics_takes_the_pattern_flag_for_every_format() {
    let Command::Metrics(plain) = parsed("metrics a.psdd") else {
        panic!("expected metrics");
    };
    assert!(!plain.pattern);
    for (flag, format) in [
        ("", ReportFormat::Text),
        ("--json", ReportFormat::Json),
        ("--csv", ReportFormat::Csv),
    ] {
        let Command::Metrics(args) = parsed(&format!("metrics a.psdd --pattern {flag}")) else {
            panic!("expected metrics");
        };
        assert!(args.pattern);
        assert_eq!(args.format, format);
    }
    let Command::Metrics(both) = parsed("metrics a.psdd --tilt --pattern --aset-grid") else {
        panic!("expected metrics");
    };
    assert!(both.pattern && both.tilt && both.aset_grid);
}

#[test]
fn metrics_takes_the_tilt_range_flag_with_tilt_and_a_listed_value() {
    let Command::Metrics(plain) = parsed("metrics a.psdd --tilt") else {
        panic!("expected metrics");
    };
    assert_eq!(plain.tilt_range_deg, None, "no flag, no range: every tilt");
    for degrees in pleochroma_editor::metric_deltas::DISPLAY_TILT_WINDOW_CHOICES_DEG {
        let Command::Metrics(args) =
            parsed(&format!("metrics a.psdd --tilt --tilt-range {degrees}"))
        else {
            panic!("expected metrics");
        };
        assert!(args.tilt);
        assert_eq!(args.tilt_range_deg, Some(degrees));
    }
    let Command::Metrics(before) = parsed("metrics a.psdd --tilt-range 30 --tilt --json") else {
        panic!("expected metrics");
    };
    assert_eq!(
        before.tilt_range_deg,
        Some(30),
        "the order of the flags is free"
    );
    assert_eq!(before.format, ReportFormat::Json);
}

#[test]
fn metrics_refuses_a_tilt_range_without_tilt_or_outside_the_list() {
    assert_eq!(
        error("metrics a.psdd --tilt-range 30"),
        "--tilt-range needs --tilt"
    );
    let choices = pleochroma_editor::metric_deltas::DISPLAY_TILT_WINDOW_CHOICES_DEG;
    assert_eq!(choices, [15, 20, 30, 45, 60, 90]);
    for odd in ["0", "10", "25", "91", "-30", "30.5", "all", "+-30"] {
        let message = error(&format!("metrics a.psdd --tilt --tilt-range {odd}"));
        assert!(
            message.contains("--tilt-range takes 15, 20, 30, 45, 60 or 90 degrees"),
            "{odd}: {message}"
        );
        assert!(message.contains(&format!("\"{odd}\"")), "{message}");
    }
    assert!(error("metrics a.psdd --tilt --tilt-range").contains("needs a value"));
}

#[test]
fn metrics_refuses_two_formats_and_two_materials() {
    assert!(error("metrics a.asc --json --csv").contains("not both"));
    assert!(error("metrics a.asc --material Ruby --ri 1.77").contains("give one of"));
    assert!(error("metrics a.asc --ri 1.7 --ri 1.8").contains("give it once"));
}

#[test]
fn a_refractive_index_must_be_above_one() {
    assert!(error("metrics a.asc --ri 1.0").contains("above 1"));
    assert!(error("metrics a.asc --ri 0.5").contains("above 1"));
    assert!(error("metrics a.asc --ri 9").contains("at most"));
    assert!(error("metrics a.asc --ri abc").contains("needs a number"));
    let Command::Metrics(args) = parsed("metrics a.asc --ri 1.76") else {
        panic!("expected metrics");
    };
    assert_eq!(args.material, Some(MaterialArg::Ri(1.76)));
}

#[test]
fn a_lighting_name_is_checked() {
    let message = error("metrics a.asc --lighting sunset");
    assert!(message.contains("unknown lighting \"sunset\""), "{message}");
    assert!(message.contains("dome"), "{message}");
    assert_eq!(
        message.contains("uv365"),
        cfg!(feature = "physical-color"),
        "{message}"
    );
    for (name, preset) in LIGHTING_NAMES {
        let Command::Metrics(args) = parsed(&format!("metrics a.asc --lighting {name}")) else {
            panic!("expected metrics");
        };
        assert_eq!(args.lighting, preset);
    }
}

#[test]
fn validate_flags() {
    let Command::Validate(args) = parsed("validate a.asc --json --ri 1.54") else {
        panic!("expected validate");
    };
    assert!(args.json);
    assert_eq!(args.material, Some(MaterialArg::Ri(1.54)));
}

#[test]
fn optimize_defaults_match_the_optimize_tab() {
    let Command::Optimize(args) = parsed("optimize a.psdd") else {
        panic!("expected optimize");
    };
    assert_eq!(args.preset, ObjectivePreset::Balanced);
    assert_eq!(args.budget, DEFAULT_BUDGET);
    assert_eq!(args.budget, 800);
    assert_eq!(args.starts, DEFAULT_STARTS);
    assert_eq!(args.starts, 8);
    assert_eq!(args.seed, 0);
    assert_eq!(args.candidates, DEFAULT_CANDIDATES);
    assert!(!args.vary_anchored);
}

/// The Optimize search and the Angle Sweep score under the grading tray only, so `--lighting` is
/// refused instead of being accepted and ignored.
#[test]
fn optimize_and_sweep_take_no_lighting() {
    for (command, line) in [
        ("optimize", "optimize a.psdd --lighting daylight"),
        (
            "sweep",
            "sweep a.psdd --tier P1 --from 40 --to 42 --step 1 --lighting daylight",
        ),
    ] {
        let message = error(line);
        assert!(message.contains("unknown flag"), "{line}: {message}");
        assert!(
            message.contains(&format!("\"{command}\"")),
            "{line}: {message}"
        );
    }
}

#[test]
fn optimize_flags() {
    let Command::Optimize(args) = parsed(
        "optimize a.psdd --preset low-windowing --budget 50 --seed 7 \
         --vary-anchored --candidates 2 --out best.psdd",
    ) else {
        panic!("expected optimize");
    };
    assert_eq!(args.preset, ObjectivePreset::LowWindowing);
    assert_eq!(args.budget, 50);
    assert_eq!(args.seed, 7);
    assert!(args.vary_anchored);
    assert_eq!(args.candidates, 2);
    assert_eq!(args.out, Some(PathBuf::from("best.psdd")));
}

#[test]
fn optimize_keeps_the_look_only_when_asked() {
    let Command::Optimize(free) = parsed("optimize a.psdd") else {
        panic!("expected optimize");
    };
    assert!(!free.keep_look);
    assert_eq!(free.share_tolerance, None);
    assert_eq!(free.share_floor, None);
    assert_eq!(free.share_view, None);
    assert!(!free.row_search);
    assert_eq!(free.row_share, None);

    let Command::Optimize(kept) = parsed("optimize a.psdd --keep-look") else {
        panic!("expected optimize");
    };
    assert!(kept.keep_look);
    assert_eq!(kept.share_tolerance, None);
    assert!(!kept.row_search, "the row search is asked for");
    assert_eq!(kept.row_share, None);

    let Command::Optimize(tuned) = parsed(
        "optimize a.psdd --keep-look --share-tolerance 0.3 --share-floor 0.01 \
         --share-view true --row-share 0.25",
    ) else {
        panic!("expected optimize");
    };
    assert_eq!(tuned.share_tolerance, Some(0.3));
    assert_eq!(tuned.share_floor, Some(0.01));
    assert_eq!(tuned.share_view, Some(ShareView::TrueArea));
    assert_eq!(tuned.row_share, Some(0.25));
    assert!(!tuned.row_search, "a share is not the flag");
    let Command::Optimize(top) =
        parsed("optimize a.psdd --keep-look --share-view top --row-search")
    else {
        panic!("expected optimize");
    };
    assert_eq!(top.share_view, Some(ShareView::TopView));
    assert!(top.row_search);
    assert_eq!(top.row_share, None);
    let Command::Optimize(both) =
        parsed("optimize a.psdd --keep-look --row-search --row-share 0.2")
    else {
        panic!("expected optimize");
    };
    assert!(both.row_search);
    assert_eq!(both.row_share, Some(0.2));
}

#[test]
fn optimize_tuning_flags_need_keep_look_and_are_checked() {
    for flag in [
        "--share-tolerance 0.3",
        "--share-floor 0.01",
        "--share-view top",
        "--row-search",
        "--row-share 0.2",
    ] {
        let message = error(&format!("optimize a.psdd {flag}"));
        let name = flag.split(' ').next().expect("a flag");
        assert_eq!(message, format!("{name} needs --keep-look."));
    }
    assert!(error("optimize a.asc --keep-look --share-tolerance 0").contains("above 0"));
    assert!(error("optimize a.asc --keep-look --share-tolerance 1.5").contains("at most 1"));
    assert!(error("optimize a.asc --keep-look --share-floor 0.2").contains("0 to 0.1"));
    assert!(error("optimize a.asc --keep-look --row-share 0.6").contains("0 to 0.5"));
    assert!(error("optimize a.asc --keep-look --share-view side").contains("unknown share view"));
    assert!(
        error("optimize a.asc --keep-look --no-row-search").contains("unknown flag"),
        "the row search is off unless asked for, so there is no flag to turn it off"
    );
}

#[test]
fn optimize_starts_flag_is_parsed_and_checked() {
    let Command::Optimize(args) = parsed("optimize a.psdd --starts 3") else {
        panic!("expected optimize");
    };
    assert_eq!(args.starts, 3);
    let Command::Optimize(one) = parsed("optimize a.psdd --starts 1") else {
        panic!("expected optimize");
    };
    assert_eq!(one.starts, 1);
    let Command::Optimize(most) = parsed("optimize a.psdd --starts 32") else {
        panic!("expected optimize");
    };
    assert_eq!(most.starts, 32);
    assert!(error("optimize a.asc --starts 0").contains("whole number"));
    assert!(error("optimize a.asc --starts 33").contains("whole number from 1 to 32"));
    assert!(error("optimize a.asc --starts 2.5").contains("whole number"));
    assert!(error("optimize a.asc --starts").contains("--starts needs a value"));
}

#[test]
fn optimize_checks_its_numbers_and_names() {
    assert!(error("optimize a.asc --preset speedy").contains("unknown preset"));
    assert!(error("optimize a.asc --budget 0").contains("evaluations from 1 to 100000"));
    assert!(error("optimize a.asc --seed -3").contains("whole number"));
    assert!(error("optimize a.asc --candidates 0").contains("from 1 to"));
    assert!(error("optimize a.asc --candidates 9").contains("from 1 to"));
    for (name, preset) in PRESET_NAMES {
        let Command::Optimize(args) = parsed(&format!("optimize a.asc --preset {name}")) else {
            panic!("expected optimize");
        };
        assert_eq!(args.preset, preset);
    }
    for (name, preset) in [
        ("lighten-dark", ObjectivePreset::LightenDark),
        ("intensify-pale", ObjectivePreset::IntensifyPale),
    ] {
        let Command::Optimize(args) = parsed(&format!("optimize a.asc --preset {name}")) else {
            panic!("expected optimize");
        };
        assert_eq!(args.preset, preset);
    }
}

#[test]
fn retarget_needs_a_target() {
    assert!(error("retarget a.asc").contains("--material NAME or --ri N"));
    let Command::Retarget(args) = parsed("retarget a.asc --material Sapphire") else {
        panic!("expected retarget");
    };
    assert_eq!(args.target, MaterialArg::Named("Sapphire".to_string()));
    assert_eq!(args.mode, Mode::Shift);
    assert_eq!(args.crown, CrownShift::default());
    assert!(
        args.crown.follow_pavilion,
        "the crown follows the pavilion by default"
    );
    assert_eq!(args.range_deg, None);
    assert_eq!(args.budget, None);
    assert!(
        args.keep_look,
        "the search keeps the design's look by default"
    );
}

#[test]
fn retarget_no_keep_look_turns_the_shape_penalty_off() {
    let Command::Retarget(args) = parsed("retarget a.asc --ri 1.7 --mode optimize --no-keep-look")
    else {
        panic!("expected retarget");
    };
    assert!(!args.keep_look);
}

#[test]
fn retarget_girdle_allowance_is_off_unless_asked_for() {
    let Command::Retarget(plain) = parsed("retarget a.asc --ri 1.7") else {
        panic!("expected retarget");
    };
    assert!(
        !plain.girdle_allowance,
        "the band is kept as it is by default"
    );
    let Command::Retarget(allowed) = parsed("retarget a.asc --ri 1.7 --girdle-allowance") else {
        panic!("expected retarget");
    };
    assert!(allowed.girdle_allowance);
}

#[test]
fn retarget_crown_policy_and_mode() {
    let Command::Retarget(args) = parsed(
        "retarget a.asc --ri 1.7681 --crown-fraction 0.33 --mode optimize --range 10 \
         --budget 100 --preset brilliance --out out.psdd",
    ) else {
        panic!("expected retarget");
    };
    assert_eq!(args.target, MaterialArg::Ri(1.7681));
    assert_eq!(args.mode, Mode::Optimize);
    assert_eq!(args.crown.fraction, 0.33);
    assert!(!args.crown.scale_by_ratio);
    assert!(
        !args.crown.follow_pavilion,
        "an explicit fraction replaces the default rule"
    );
    assert_eq!(args.range_deg, Some(10.0));
    assert_eq!(args.budget, Some(100));
    assert_eq!(args.preset, ObjectivePreset::Brilliance);

    let Command::Retarget(ratio) = parsed("retarget a.asc --ri 1.7 --crown-ratio") else {
        panic!("expected retarget");
    };
    assert!(ratio.crown.scale_by_ratio);
    assert!(!ratio.crown.follow_pavilion);

    let Command::Retarget(follow) = parsed("retarget a.asc --ri 1.7 --crown-follow") else {
        panic!("expected retarget");
    };
    assert_eq!(follow.crown, CrownShift::default());
}

/// The retarget engine scores under the grading tray only, so `--lighting` is refused instead of
/// being accepted and ignored.
#[test]
fn retarget_takes_no_lighting() {
    let message = error("retarget a.asc --ri 1.7 --lighting daylight");
    assert!(message.contains("unknown flag"), "{message}");
    assert!(message.contains("\"retarget\""), "{message}");
}

#[test]
fn retarget_checks_its_flags() {
    assert!(error("retarget a.asc --ri 1.7 --mode fast").contains("unknown mode"));
    assert!(error("retarget a.asc --ri 1.7 --crown-fraction 1.5").contains("0 to 1"));
    assert!(
        error("retarget a.asc --ri 1.7 --crown-fraction 0.5 --crown-ratio").contains("give one of")
    );
    assert!(error("retarget a.asc --ri 1.7 --crown-follow --crown-ratio").contains("give one of"));
    assert!(
        error("retarget a.asc --ri 1.7 --crown-fraction 0.5 --crown-follow")
            .contains("give one of")
    );
    assert!(error("retarget a.asc --ri 1.7 --range 0").contains("above 0"));
    assert!(error("retarget a.asc --ri 1.7 --range 90").contains("at most"));
}

#[test]
fn sweep_takes_negative_angles_as_values() {
    let Command::Sweep(args) =
        parsed("sweep a.psdd --tier P1 --from -43 --to -39.5 --step 0.5 --tilt --csv rows.csv")
    else {
        panic!("expected sweep");
    };
    assert_eq!(args.tier, "P1");
    assert_eq!(args.from_deg, -43.0);
    assert_eq!(args.to_deg, -39.5);
    assert_eq!(args.step_deg, 0.5);
    assert!(args.tilt);
    assert_eq!(args.csv, Some(PathBuf::from("rows.csv")));
}

#[test]
fn sweep_names_what_is_missing() {
    assert!(error("sweep a.asc --from 1 --to 2 --step 1").contains("--tier NAME"));
    assert!(error("sweep a.asc --tier P1 --to 2 --step 1").contains("--from ANGLE"));
    assert!(error("sweep a.asc --tier P1 --from 1 --step 1").contains("--to ANGLE"));
    assert!(error("sweep a.asc --tier P1 --from 1 --to 2").contains("--step DEGREES"));
    assert!(error("sweep a.asc --tier P1 --from x --to 2 --step 1").contains("needs a number"));
}

#[test]
fn export_needs_a_format_and_an_output() {
    assert!(error("export a.asc --format asc").contains("needs --out FILE"));
    assert!(error("export a.asc --out thing").contains("needs --format"));
    assert!(error("export a.asc --format docx --out x").contains("unknown format"));
    let Command::Export(args) = parsed("export a.asc --format gcs --out x.dat") else {
        panic!("expected export");
    };
    assert_eq!(args.format, ExportFormat::Gcs);
    assert_eq!(args.out, PathBuf::from("x.dat"));
}

#[test]
fn export_can_infer_the_format_from_the_output_name() {
    for (name, format) in [
        ("a.asc", ExportFormat::Asc),
        ("a.psdd", ExportFormat::Psdd),
        ("a.PSDD", ExportFormat::Psdd),
        ("a.gcs", ExportFormat::Gcs),
        ("a.html", ExportFormat::Html),
        ("a.htm", ExportFormat::Html),
        ("a.pdf", ExportFormat::Pdf),
        ("a.PDF", ExportFormat::Pdf),
    ] {
        let Command::Export(args) = parsed(&format!("export in.gem --out {name}")) else {
            panic!("expected export");
        };
        assert_eq!(args.format, format, "{name}");
    }
    // `--format` takes `psdd`.
    let Command::Export(args) = parsed("export in.gem --format psdd --out x.dat") else {
        panic!("expected export");
    };
    assert_eq!(args.format, ExportFormat::Psdd);
    // An explicit format beats the extension.
    let Command::Export(args) = parsed("export in.gem --format html --out a.asc") else {
        panic!("expected export");
    };
    assert_eq!(args.format, ExportFormat::Html);
}

mod census;
mod render;
