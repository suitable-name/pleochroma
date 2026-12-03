#[cfg(feature = "adaptive-sampling")]
use super::AdaptiveArgs;
#[cfg(feature = "beam")]
use super::BeamArgs;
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
    assert_eq!(args.lighting, CANONICAL_LIGHTING_PRESET);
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
    assert!(error("optimize a.asc --starts 33").contains("at most 32"));
    assert!(error("optimize a.asc --starts 2.5").contains("whole number"));
    assert!(error("optimize a.asc --starts").contains("--starts needs a value"));
}

#[test]
fn optimize_checks_its_numbers_and_names() {
    assert!(error("optimize a.asc --preset speedy").contains("unknown preset"));
    assert!(error("optimize a.asc --budget 0").contains("at least 1"));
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

fn render_args(line: &str) -> RenderJobArgs {
    match parsed(line) {
        Command::Render(args) | Command::TiltVideo(args) => args,
        other => panic!("expected a render command, got {other:?}"),
    }
}

#[test]
fn verbose_is_off_by_default_and_a_flag_of_both_job_commands() {
    for line in ["render a.job.json", "tilt-video v.job.json"] {
        assert!(!render_args(line).verbose, "{line}");
    }
    for line in [
        "render a.job.json --verbose",
        "tilt-video --verbose v.job.json",
    ] {
        assert!(render_args(line).verbose, "{line}");
    }
    assert_ne!(error("solve --verbose"), "");
}

#[test]
fn render_defaults_to_both_engines_and_the_jobs_own_choices() {
    let args = render_args("render a.job.json");
    assert_eq!(args.kind, JobCommandKind::Render);
    assert_eq!(args.job, PathBuf::from("a.job.json"));
    assert_eq!(args.local, LocalEngines::CpuGpu);
    assert_eq!(args.out, None);
    assert_eq!(args.compute, None);
    assert_eq!(args.transfer, None);
    assert_eq!(args.remote, None);
    assert_eq!(args.cert_dir, None);
    assert!(!args.contribute_local && !args.restart && !args.quiet);
    assert_eq!(args.exposure, Exposure::AsJob);
    assert_eq!(args.highlights, HighlightRule::KeepColor);
    assert_eq!(args.material, None);
    assert_eq!(args.color_variant, None);
    assert_eq!(args.color_pattern, None);
    assert!(matches!(parsed("render a.job.json"), Command::Render(_)));
    assert!(matches!(
        parsed("tilt-video a.job.json"),
        Command::TiltVideo(_)
    ));
}

#[test]
fn render_takes_every_flag() {
    let args = render_args(
        "render a.job.json --out pic.png --local gpu --remote box:7878 --cert-dir certs \
         --compute both --transfer final --contribute-local --quiet --highlights whiten \
         --material Ruby --color-variant ruby.thai --color-pattern hexagonal-banding --meter",
    );
    assert_eq!(
        args,
        RenderJobArgs {
            stone_shadow: None,
            tray_reflection: None,
            stone_pose: None,
            engine: None,
            kind: JobCommandKind::Render,
            job: PathBuf::from("a.job.json"),
            out: Some(PathBuf::from("pic.png")),
            local: LocalEngines::Gpu,
            compute: Some(ComputeChoice::Both),
            transfer: Some(TransferChoice::FinalPicture),
            remote: Some("box:7878".to_string()),
            cert_dir: Some(PathBuf::from("certs")),
            contribute_local: true,
            restart: false,
            quiet: true,
            highlights: HighlightRule::Whiten,
            material: Some("Ruby".to_string()),
            color_variant: Some("ruby.thai".to_string()),
            color_pattern: Some("hexagonal-banding".to_string()),
            exposure: Exposure::Metered,
            raw_out: None,
            progress_raw: None,
            sample_offset: 0,
            #[cfg(feature = "adaptive-sampling")]
            adaptive: AdaptiveArgs::default(),
            path_cache: PathCacheArgs::default(),
            optics_tables: OpticsTables::Off,
            #[cfg(feature = "beam")]
            beam: BeamArgs::default(),
            verbose: false,
        }
    );
}

#[test]
fn tilt_video_takes_every_flag() {
    let args = render_args(
        "tilt-video v.job.json --out-dir frames --restart --local cpu --compute local \
         --transfer full --quiet",
    );
    assert_eq!(
        args,
        RenderJobArgs {
            stone_shadow: None,
            tray_reflection: None,
            stone_pose: None,
            engine: None,
            kind: JobCommandKind::TiltVideo,
            job: PathBuf::from("v.job.json"),
            out: Some(PathBuf::from("frames")),
            local: LocalEngines::Cpu,
            compute: Some(ComputeChoice::Local),
            transfer: Some(TransferChoice::FullData),
            remote: None,
            cert_dir: None,
            contribute_local: false,
            restart: true,
            quiet: true,
            highlights: HighlightRule::KeepColor,
            material: None,
            color_variant: None,
            color_pattern: None,
            exposure: Exposure::AsJob,
            raw_out: None,
            progress_raw: None,
            sample_offset: 0,
            #[cfg(feature = "adaptive-sampling")]
            adaptive: AdaptiveArgs::default(),
            path_cache: PathCacheArgs::default(),
            optics_tables: OpticsTables::Off,
            #[cfg(feature = "beam")]
            beam: BeamArgs::default(),
            verbose: false,
        }
    );
}

/// Without the `adaptive-sampling` feature the adaptive flags are not flags: every one is an
/// unknown word of both job commands.
#[cfg(not(feature = "adaptive-sampling"))]
#[test]
fn the_adaptive_flags_are_unknown_words_without_the_feature() {
    for flag in [
        "--adaptive",
        "--gpu-convergence",
        "--target-noise 0.02",
        "--min-spp 64",
        "--noise-metric relative",
    ] {
        for command in ["render a.job.json", "tilt-video v.job.json"] {
            let message = error(&format!("{command} {flag}"));
            let word = flag.split_whitespace().next().unwrap_or(flag);
            assert!(
                message.contains("unknown flag"),
                "{command} {flag}: {message}"
            );
            assert!(message.contains(word), "{command} {flag}: {message}");
        }
    }
}

#[test]
fn the_estimator_flag_is_an_unknown_option() {
    for command in ["render a.job.json", "tilt-video v.job.json"] {
        let name = command.split_whitespace().next().unwrap_or(command);
        assert_eq!(
            error(&format!("{command} --estimator collect")),
            format!("unknown flag \"--estimator\" for \"{name}\" (see --help)"),
            "{command}"
        );
    }
    for command in ["solve", "optimize", "info"] {
        assert!(
            !error(&format!("{command} --estimator collect")).is_empty(),
            "{command}"
        );
    }
}

#[test]
fn the_highlight_rule_and_the_color_variant_are_checked_words() {
    for (word, rule) in [
        ("whiten", HighlightRule::Whiten),
        ("keep-color", HighlightRule::KeepColor),
        ("KEEP-COLOR", HighlightRule::KeepColor),
    ] {
        assert_eq!(
            render_args(&format!("tilt-video v.job.json --highlights {word}")).highlights,
            rule,
            "{word}"
        );
    }
    let message = error("render a.job.json --highlights pink");
    assert!(
        message.contains("unknown highlight rule \"pink\""),
        "{message}"
    );
    assert!(message.contains("whiten or keep-color"), "{message}");
    assert_eq!(
        render_args("render a.job.json --color-variant thai").color_variant,
        Some("thai".to_string())
    );
    assert!(error("render a.job.json --color-variant").contains("--color-variant"));
}

#[test]
fn the_local_engines_have_three_words() {
    for (word, engines) in [
        ("cpu", LocalEngines::Cpu),
        ("gpu", LocalEngines::Gpu),
        ("cpu+gpu", LocalEngines::CpuGpu),
    ] {
        assert_eq!(
            render_args(&format!("render a.job.json --local {word}")).local,
            engines,
            "{word}"
        );
    }
    assert!(error("render a.job.json --local tpu").contains("unknown engines \"tpu\""));
    assert!(error("render a.job.json --compute some").contains("unknown compute choice"));
    assert!(error("render a.job.json --transfer some").contains("unknown transfer choice"));
}

#[test]
fn a_flag_of_the_other_render_command_is_refused_and_the_command_named() {
    let message = error("tilt-video v.job.json --out pic.png");
    assert!(message.contains("--out is for \"render\""), "{message}");
    assert!(message.contains("--out-dir"), "{message}");
    for flag in ["--out-dir frames", "--restart"] {
        let message = error(&format!("render a.job.json {flag}"));
        assert!(message.contains("is for \"tilt-video\""), "{message}");
        assert!(message.contains("\"render\""), "{message}");
    }
    assert_eq!(
        error("render a.job.json --frob"),
        "unknown flag \"--frob\" for \"render\" (see --help)"
    );
}

#[test]
fn a_render_command_needs_exactly_one_job_file_and_every_value() {
    assert!(error("render").contains("needs a job file"));
    assert!(error("tilt-video --quiet").contains("needs a job file"));
    assert!(
        error("render a.job.json b.job.json").contains("unexpected extra argument \"b.job.json\"")
    );
    assert_eq!(
        error("render a.job.json --out"),
        "--out needs a value (see --help)"
    );
    assert_eq!(
        error("render a.job.json --local"),
        "--local needs a value (see --help)"
    );
    assert_eq!(
        error("render a.job.json --remote"),
        "--remote needs a value (see --help)"
    );
}

#[test]
fn an_empty_remote_is_refused() {
    let words = vec![
        "render".to_string(),
        "a.job.json".to_string(),
        "--remote".to_string(),
        String::new(),
        "--cert-dir".to_string(),
        "certs".to_string(),
    ];
    let message = parse(&words).expect_err("an empty address");
    assert!(message.contains("--remote needs HOST:PORT"), "{message}");
}

#[test]
fn remote_and_cert_dir_go_together() {
    assert!(
        error("render a.job.json --remote box:7878")
            .contains("--remote and --cert-dir go together")
    );
    assert!(
        error("tilt-video v.job.json --cert-dir certs")
            .contains("--remote and --cert-dir go together")
    );
}

#[test]
fn a_remote_compute_choice_needs_a_remote() {
    for choice in ["remote", "both"] {
        let message = error(&format!("render a.job.json --compute {choice}"));
        assert_eq!(message, "--compute remote needs --remote and --cert-dir");
        let args = render_args(&format!(
            "render a.job.json --compute {choice} --remote box:7878 --cert-dir certs"
        ));
        assert!(args.remote.is_some());
    }
    // Local needs no remote.
    assert!(
        render_args("render a.job.json --compute local")
            .remote
            .is_none()
    );
}

#[test]
fn the_help_pages_of_the_render_commands() {
    assert_eq!(parsed("render --help"), Command::Help(Topic::Render));
    assert_eq!(parsed("help tilt-video"), Command::Help(Topic::TiltVideo));
    assert_eq!(
        parsed("tilt-video a.job.json -h"),
        Command::Help(Topic::TiltVideo)
    );
    let root = crate::help::text(Topic::Root);
    assert!(root.contains("render"), "{root}");
    assert!(root.contains("tilt-video"), "{root}");
    assert!(crate::help::text(Topic::Render).contains("--out FILE.png"));
    assert!(crate::help::text(Topic::TiltVideo).contains("--restart"));
    let message = error("frobnicate x");
    assert!(
        message.contains("render, tilt-video, image-compare or sapphire"),
        "{message}"
    );
}

#[test]
fn census_takes_sources_targets_modes_and_output_flags() {
    let Command::Census(args) = parsed(
        "census a.asc --templates --fixtures --db lib.sqlite --all --limit 5 --offset 2 \
         --targets sapphire,cz,1.7 --modes optimize,shift --crown fraction=0.33 --budget 50 \
         --timings --out c.csv --out-dir stones --json",
    ) else {
        panic!("expected census");
    };
    assert_eq!(args.files, vec![PathBuf::from("a.asc")]);
    assert!(args.builtins.templates && args.builtins.fixtures && args.all);
    assert!(args.output.timings && args.output.json);
    assert_eq!(args.db, Some(PathBuf::from("lib.sqlite")));
    assert_eq!((args.limit, args.offset, args.budget), (Some(5), 2, 50));
    assert_eq!(
        args.targets,
        vec![
            MaterialArg::Named("sapphire".to_string()),
            MaterialArg::Named("Cubic Zirconia".to_string()),
            MaterialArg::Ri(1.7),
        ]
    );
    assert_eq!(args.modes, vec![Mode::Shift, Mode::Optimize]);
    assert_eq!(
        args.crown,
        CrownShift {
            fraction: 0.33,
            scale_by_ratio: false,
            follow_pavilion: false
        }
    );
    assert_eq!(args.out, Some(PathBuf::from("c.csv")));
    assert_eq!(args.out_dir, Some(PathBuf::from("stones")));
}

#[test]
fn census_defaults_are_the_five_materials_in_shift_mode() {
    let Command::Census(args) = parsed("census --templates") else {
        panic!("expected census");
    };
    assert_eq!(args.targets.len(), 5);
    assert_eq!(args.modes, vec![Mode::Shift]);
    assert_eq!(args.crown, CrownShift::default());
    assert_eq!(args.budget, 100);
    assert_eq!(args.identify_ppm, None);
    assert_eq!(args.shift_part, None);
    assert_eq!(parsed("census --help"), Command::Help(Topic::Census));
}

#[test]
fn census_takes_a_part_of_the_shift_change_for_both_modes() {
    let Command::Census(args) =
        parsed("census --templates --shift-part 0.5 --modes shift,optimize")
    else {
        panic!("expected census");
    };
    assert_eq!(args.shift_part, Some(0.5));
    assert_eq!(args.modes, vec![Mode::Shift, Mode::Optimize]);
    // 1 is the whole change of the critical angle.
    let Command::Census(whole) = parsed("census --templates --shift-part 1") else {
        panic!("expected census");
    };
    assert_eq!(whole.shift_part, Some(1.0));
    for refused in ["0", "1.5", "-0.25"] {
        assert!(
            error(&format!("census --templates --shift-part {refused}"))
                .contains("more than 0 and at most 1"),
            "{refused}"
        );
    }
    assert!(error("census --templates --shift-part half").contains("needs a number"));
}

#[test]
fn census_takes_an_identification_radius_for_the_shift_mode_only() {
    let Command::Census(args) = parsed("census --templates --identify-ppm 1000") else {
        panic!("expected census");
    };
    assert_eq!(args.identify_ppm, Some(1000.0));
    assert!(error("census --templates --identify-ppm 5").contains("between 10 and 5000"));
    assert!(error("census --templates --identify-ppm wide").contains("needs a number"));
    assert!(
        error("census --templates --identify-ppm 300 --modes shift,optimize")
            .contains("shift mode")
    );
}

#[test]
fn census_refuses_a_line_without_designs_or_with_a_library_misuse() {
    assert!(error("census").contains("needs designs to measure"));
    assert!(error("census --all").contains("give --db FILE"));
    assert!(error("census --db lib.sqlite").contains("--all or --ids"));
    assert!(error("census --db l.sqlite --all --ids 1,2").contains("not both"));
    assert!(error("census --templates --crown sideways").contains("--crown needs"));
    assert!(error("census --templates --modes fast").contains("unknown mode"));
    assert!(error("census --templates --ids x").contains("whole numbers"));
}

#[test]
fn render_engine_is_an_explicit_override_and_unknown_words_are_refused() {
    use pleochroma::renderer::engine::RenderEngine;
    assert_eq!(render_args("render a.job.json").engine, None);
    for command in ["render", "tilt-video"] {
        assert_eq!(
            render_args(&format!("{command} a.job.json --engine ray")).engine,
            Some(RenderEngine::RayTraced)
        );
        assert_eq!(
            render_args(&format!("{command} a.job.json --engine path")).engine,
            Some(RenderEngine::PathTraced)
        );
        assert!(error(&format!("{command} a.job.json --engine unknown")).contains("--engine"));
    }
}

#[test]
fn stone_shadow_is_an_explicit_render_and_tilt_video_override() {
    assert_eq!(render_args("render a.job.json").stone_shadow, None);
    assert_eq!(
        render_args("render a.job.json --stone-shadow on").stone_shadow,
        Some(true)
    );
    assert_eq!(
        render_args("render a.job.json --stone-shadow off").stone_shadow,
        Some(false)
    );
    assert!(parse(&argv("render a.job.json --stone-shadow maybe")).is_err());
    // A tilt video takes the same override and draws the scene it gives.
    assert_eq!(
        render_args("tilt-video a.job.json --out-dir v --stone-shadow on").stone_shadow,
        Some(true)
    );
    assert_eq!(
        render_args("tilt-video a.job.json --out-dir v --stone-shadow off").stone_shadow,
        Some(false)
    );
    assert!(parse(&argv("tilt-video a.job.json --stone-shadow maybe")).is_err());
}

/// `--tray-reflection` takes the percent of the app's slider and keeps the fraction the scene
/// carries; `render` and `tilt-video` both take it.
#[test]
fn tray_reflection_is_a_percent_render_and_tilt_video_override() {
    assert_eq!(render_args("render a.job.json").tray_reflection, None);
    assert_eq!(
        render_args("render a.job.json --tray-reflection 0").tray_reflection,
        Some(0.0)
    );
    assert_eq!(
        render_args("render a.job.json --tray-reflection 4").tray_reflection,
        Some(0.04)
    );
    assert_eq!(
        render_args("render a.job.json --tray-reflection 12.5").tray_reflection,
        Some(0.125)
    );
    assert_eq!(
        render_args("render a.job.json --tray-reflection 100").tray_reflection,
        Some(1.0)
    );
    for bad in ["-1", "100.5", "nan", "inf", "much"] {
        let refusal = error(&format!("render a.job.json --tray-reflection {bad}"));
        assert!(
            refusal.contains("--tray-reflection needs a percent from 0 to 100"),
            "{bad}: {refusal}"
        );
    }
    assert!(parse(&argv("render a.job.json --tray-reflection")).is_err());
    // A tilt video takes the same percent override.
    assert_eq!(
        render_args("tilt-video a.job.json --out-dir v --tray-reflection 4").tray_reflection,
        Some(0.04)
    );
    let refusal = error("tilt-video a.job.json --tray-reflection 101");
    assert!(
        refusal.contains("--tray-reflection needs a percent from 0 to 100"),
        "{refusal}"
    );
}

/// `--stone-pose` takes tilt and turn, or tilt, turn and spin, in degrees; it is a still-render
/// override only, and anything else is refused with the one sentence.
#[test]
fn stone_pose_takes_two_or_three_degrees_for_a_still_render() {
    assert_eq!(render_args("render a.job.json").stone_pose, None);
    assert_eq!(
        render_args("render a.job.json --stone-pose 90,30").stone_pose,
        Some([90.0, 30.0, 0.0])
    );
    assert_eq!(
        render_args("render a.job.json --stone-pose 45,120.5,270").stone_pose,
        Some([45.0, 120.5, 270.0])
    );
    for bad in ["90", "90,", ",30", "1,2,3,4", "a,b", "nan,0", "0,inf"] {
        let refusal = error(&format!("render a.job.json --stone-pose {bad}"));
        assert!(
            refusal.contains("--stone-pose takes TILT,TURN or TILT,TURN,SPIN in degrees"),
            "{bad}: {refusal}"
        );
    }
    assert!(parse(&argv("render a.job.json --stone-pose")).is_err());
    let refusal = error("tilt-video a.job.json --stone-pose 90,30");
    assert!(
        refusal.contains("--stone-pose is for \"render\", not \"tilt-video\""),
        "{refusal}"
    );
}
