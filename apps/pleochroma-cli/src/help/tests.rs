use super::*;

const EVERY_TOPIC: [Topic; 18] = [
    Topic::CalibratePrecision,
    Topic::Explore,
    Topic::Sapphire,
    Topic::Materials,
    Topic::Render,
    Topic::TiltVideo,
    Topic::ImageCompare,
    Topic::Root,
    Topic::Info,
    Topic::Solve,
    Topic::Metrics,
    Topic::Validate,
    Topic::Optimize,
    Topic::Retarget,
    Topic::Sweep,
    Topic::SnapMeets,
    Topic::Export,
    Topic::Census,
];

#[test]
fn every_page_is_non_empty_and_ends_in_a_line_feed() {
    for topic in EVERY_TOPIC {
        let page = text(topic);
        assert!(page.len() > 100, "{topic:?}");
        assert!(page.ends_with('\n'), "{topic:?}");
    }
}

#[test]
fn every_command_page_starts_with_its_usage_line() {
    for (topic, word) in [
        (Topic::Info, "info"),
        (Topic::Materials, "materials"),
        (Topic::Solve, "solve"),
        (Topic::Metrics, "metrics"),
        (Topic::Validate, "validate"),
        (Topic::Optimize, "optimize"),
        (Topic::Explore, "explore"),
        (Topic::Retarget, "retarget"),
        (Topic::Sweep, "sweep"),
        (Topic::SnapMeets, "snap-meets"),
        (Topic::Export, "export"),
        (Topic::Census, "census"),
        (Topic::Render, "render"),
        (Topic::TiltVideo, "tilt-video"),
        (Topic::ImageCompare, "image-compare"),
        (Topic::Sapphire, "sapphire"),
        (Topic::CalibratePrecision, "calibrate-precision"),
    ] {
        let page = text(topic);
        assert!(
            page.starts_with(&format!("Usage: pleochroma-cli {word} ")),
            "{word}"
        );
        assert_eq!(Topic::of(word), topic);
    }
}

#[test]
fn the_root_page_lists_every_command_and_exit_code() {
    let page = text(Topic::Root);
    for word in [
        "info",
        "materials",
        "solve",
        "metrics",
        "validate",
        "optimize",
        "explore",
        "retarget",
        "sweep",
        "snap-meets",
        "export",
        "census",
        "render",
        "tilt-video",
        "image-compare",
        "sapphire",
    ] {
        assert!(page.contains(&format!("  {word} ")), "{word}");
    }
    for code in ["  0  ", "  1  ", "  2  ", "  3  ", "  4  ", "  5  "] {
        assert!(page.contains(code), "{code:?}");
    }
    // Hidden on purpose: the command has its own page and no list names it.
    assert!(!page.contains("calibrate-precision"), "{page}");
}

#[test]
fn the_root_page_explains_several_designs_and_the_command_pages_take_them() {
    let root = text(Topic::Root);
    for phrase in [
        "Several designs:",
        "==> FILE <==",
        "--out-dir DIR",
        "refused before anything runs",
        "the others still run",
    ] {
        assert!(root.contains(phrase), "the root page lacks {phrase:?}");
    }
    for (topic, word) in [
        (Topic::Info, "info"),
        (Topic::Solve, "solve"),
        (Topic::Metrics, "metrics"),
        (Topic::Validate, "validate"),
        (Topic::Optimize, "optimize"),
        (Topic::Retarget, "retarget"),
        (Topic::Sweep, "sweep"),
        (Topic::SnapMeets, "snap-meets"),
        (Topic::Export, "export"),
    ] {
        let page = text(topic);
        assert!(
            page.starts_with(&format!("Usage: pleochroma-cli {word} <design>... ")),
            "{word}"
        );
    }
}

/// The metrics page explains both girdle figures and names the last CSV column.
#[test]
fn the_metrics_page_explains_both_girdle_figures() {
    let page = text(Topic::Metrics);
    for phrase in [
        "girdle_pct_of_width",
        "girdle_line_pct_of_width",
        "full height of the girdle faces",
        "thinnest thickness at the girdle line",
        "first of the",
        "CSV columns that follow warnings",
    ] {
        assert!(page.contains(phrase), "the metrics page lacks {phrase:?}");
    }
    assert!(!page.contains("LAST CSV column"), "{page}");
}

/// The page states the model the figures are computed with. Fails when it still names
/// the grid of 18, the Blue share or a time, or leaves out the grid of 48 or the unit of Fire.
#[test]
fn the_metrics_page_describes_the_figure_model() {
    let words: Vec<String> = text(Topic::Metrics)
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let page = words.join(" ");
    for phrase in [
        "48 x 48",
        "the center of the view is 90 degrees",
        "in percent of the light that falls on the face",
        "Zone dark is leak plus lost",
        "The zones do not depend on --lighting",
    ] {
        assert!(page.contains(phrase), "the metrics page lacks {phrase:?}");
    }
    for gone in [
        concat!("18 x", " 18"),
        concat!("Blue", " share"),
        concat!("second", " and a half"),
    ] {
        assert!(!page.contains(gone), "the metrics page says {gone:?}");
    }
}

/// No page and no option's doc comment states how long a sweep takes.
#[test]
fn no_help_text_states_a_sweep_time() {
    let types = include_str!("../args/types/metrics.rs");
    let start = types
        .find("pub struct MetricsArgs {")
        .expect("the options of metrics");
    let end = start + types[start..].find("pub tilt: bool").expect("the option");
    let times = [concat!("second", " and a half"), concat!("1.4", " s")];
    for time in times {
        for topic in EVERY_TOPIC {
            assert!(!text(topic).contains(time), "{topic:?} states {time:?}");
        }
        let comment = &types[start..end];
        assert!(!comment.contains(time), "{comment}");
    }
}

/// The metrics page describes one Scintillation figure and no comparison columns.
#[test]
fn the_metrics_help_names_one_scintillation() {
    let page = text(Topic::Metrics);
    assert!(page.contains("--pattern"), "{page}");
    for gone in ["both terms", "scintillation_yaw", "scintillation_rock"] {
        assert!(!page.contains(gone), "the metrics page says {gone:?}");
    }
}

/// The page quotes the default limit and the sheet's words as the code has them, and
/// says where millimeters come from.
#[test]
fn the_snap_meets_page_quotes_the_default_limit_and_the_sheet_words() {
    let page = text(Topic::SnapMeets);
    let default = pleochroma_cut_core::DEFAULT_SNAP_MAX_MOVE_FRACTION;
    assert!(page.contains(&format!("(default {default},")), "{page}");
    for phrase in [
        "its depth (\"Cut to depth 2.81 mm.\")",
        "Still no meet point: T (0.83 mm off)",
        "(moved 0.03 mm, now meets P1, G1)",
        "girdle width",
        "nothing is written",
        "4 some tier still has no meet point, or the snap cut facets away",
        "Cut away by the snap: P3 (all 10 facets) and C3 (3 of 10 facets)",
        "would break the stone (nothing is written)",
        "Snap to Meets",
    ] {
        assert!(page.contains(phrase), "the page lacks {phrase:?}");
    }
    let root = text(Topic::Root);
    assert!(
        root.contains("snap-meets: a tier still has no meet point"),
        "{root}"
    );
}

#[test]
fn the_retarget_page_says_only_valid_applies() {
    let retarget = text(Topic::Retarget);
    assert!(
        retarget.contains("Only a Valid verdict applies"),
        "{retarget}"
    );
    assert!(retarget.contains("same verdict line"), "{retarget}");
}

/// The limits of a `.gcs` file are in the help and in the README.
#[test]
fn the_help_says_what_a_gcs_file_keeps() {
    let spaced = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let help = spaced(EXPORT);
    assert!(
        help.contains(
            "A Gem Cut Studio file, written to the published Gem Cut Studio 1.1 file \
             description. Frosted tiers and facets are kept; a concave tier is written as \
             footnotes only."
        ),
        "{help}"
    );
    for line in EXPORT.lines() {
        assert!(line.chars().count() <= 95, "{line}");
    }
    let readme = spaced(include_str!("../../README.md"));
    assert!(
        readme.contains(
            "a concave tier is written as footnotes only, because the format has no record \
             for it."
        ),
        "the README does not name the limit"
    );
}

#[test]
fn the_pages_say_angles_are_positive_and_json_keeps_the_signed_ones() {
    let root = text(Topic::Root);
    assert!(root.contains("positive number"), "{root}");
    assert!(root.contains("JSON keeps the stored"), "{root}");
    assert!(root.contains("a pavilion angle is negative"), "{root}");

    let sweep = text(Topic::Sweep);
    assert!(sweep.contains("Angles are positive numbers"), "{sweep}");
    assert!(sweep.contains("--from 39 --to 43"), "{sweep}");
    assert!(sweep.contains("A sign in front is ignored"), "{sweep}");
    assert!(
        !sweep.contains("Angles are signed like the tier"),
        "the old rule is gone: {sweep}"
    );
    assert!(
        !sweep.contains("pavilion angles are negative"),
        "the old rule is gone: {sweep}"
    );

    let info = text(Topic::Info);
    assert!(info.contains("standard code"), "{info}");
    assert!(info.contains("positive number"), "{info}");
}

#[test]
fn each_render_page_names_the_engine_flags() {
    let render = text(Topic::Render);
    assert!(render.contains("--stone-shadow on|off"));
    assert!(render.contains("--tray-reflection PERCENT"));
    assert!(
        render.contains("[--stone-pose TILT,TURN[,SPIN]]"),
        "the usage block lacks the flag"
    );
    let pose_flat = render.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        pose_flat.contains(
            "Stand the stone on the tray in this pose: TILT 0 to 180 degrees (90 stands \
             the table upright), TURN and SPIN 0 to 360. Written to the job as format 8. \
             Not for tilt-video."
        ),
        "{pose_flat}"
    );
    assert!(
        render.contains("[--tray-reflection PERCENT]"),
        "the usage block lacks the flag"
    );
    assert!(
        render.contains("[--stone-shadow on|off]"),
        "the usage block lacks the flag"
    );
    // Lines wrap, so compare the page with its white space folded.
    let flat = render.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(flat.contains("before the first sample"), "{flat}");
    assert_eq!(
        flat.matches("cannot serve (the stone shadow,").count(),
        1,
        "the path-cache list names the stone shadow: {flat}"
    );
    let engine_flags: &[&str] = &[
        "--engine",
        "--local",
        "--remote",
        "--cert-dir",
        "--compute",
        "--transfer",
        "--contribute-local",
        "--quiet",
        "--material",
        "--color-pattern",
        "--color-variant",
        "--highlights",
        "keep-color",
        "--meter",
        "--verbose",
    ];
    for (topic, own) in [
        (Topic::Render, "--out"),
        (Topic::TiltVideo, "--out-dir"),
        (Topic::TiltVideo, "--restart"),
    ] {
        let page = text(topic);
        assert!(page.contains(own), "{topic:?} page lacks {own}");
        for name in engine_flags {
            assert!(page.contains(name), "{topic:?} page lacks {name}");
        }
        assert!(page.contains("gpu feature"), "{topic:?}");
    }
}

/// Both render pages and the README say that `--color-pattern` changes the color only.
#[test]
fn the_pattern_help_says_what_stays() {
    let folded = |page: &str| page.split_whitespace().collect::<Vec<_>>().join(" ");
    for topic in [Topic::Render, Topic::TiltVideo] {
        let page = folded(&text(topic));
        assert!(
            page.contains(
                "Only the color changes: the job's Crystal Axis, haze and edge rounding stay."
            ),
            "{topic:?}: {page}"
        );
    }
    let readme = folded(include_str!("../../README.md"));
    assert!(readme.contains("only its color changes"));
}

/// The bullet "Scripts." of the README names what a script passes, with and without a
/// coordinator.
#[test]
fn the_readme_says_what_a_script_passes() {
    let readme = include_str!("../../README.md")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        readme.contains(
            "with `--local` and `--compute`, and with `--remote` and `--cert-dir` when a \
             coordinator is set at the top of the script"
        ),
        "{readme}"
    );
}

/// The page of `tilt-video` and the README say that `--restart` deletes the job's frames.
#[test]
fn the_texts_about_restart_are_true() {
    let folded = |page: &str| page.split_whitespace().collect::<Vec<_>>().join(" ");
    let page = folded(&text(Topic::TiltVideo));
    assert!(page.contains("--restart deletes this job's"), "{page}");
    let readme = folded(include_str!("../../README.md"));
    assert!(
        readme.contains("`--restart` deletes this job's frames first"),
        "{readme}"
    );
}

/// Help, refusals, README and module doc agree that a coordinator may share an adaptive render.
/// The texts are read from the source, so this runs in every build.
#[test]
fn no_text_says_that_an_adaptive_render_stays_on_this_computer() {
    let flat = |source: &str| {
        source
            .lines()
            .map(|line| {
                let line = line.trim();
                let line = line
                    .strip_prefix("//!")
                    .or_else(|| line.strip_prefix("///"))
                    .unwrap_or(line);
                line.strip_suffix('\\').unwrap_or(line)
            })
            .flat_map(str::split_whitespace)
            .collect::<Vec<_>>()
            .join(" ")
    };
    let help = flat(include_str!("../help.rs"));
    let texts = [
        help.clone(),
        flat(include_str!("../commands/render_job.rs")),
        flat(include_str!("../commands/render_job/checks.rs")),
        flat(include_str!("../../README.md")),
    ];
    for old in [
        "--adaptive renders on this computer only",
        "share is not adaptive",
        "The render stays on this computer",
        "Only for the path-traced renderer on this computer",
    ] {
        for text in &texts {
            assert!(!text.contains(old), "a text still says: {old}");
        }
    }
    assert_eq!(
        help.matches("a coordinator that has adaptive sampling takes a share of the tiles")
            .count(),
        2
    );
}

/// The pages of `render` and `tilt-video` use the screen's names and stay as narrow as the rest.
#[test]
fn the_help_names_the_renderers_and_the_coordinator_as_the_screen_does() {
    let longest = |topic: Topic| {
        text(topic)
            .lines()
            .map(|line| line.chars().count())
            .max()
            .unwrap_or(0)
    };
    let render_pages = [Topic::Render, Topic::TiltVideo];
    let widest = EVERY_TOPIC
        .into_iter()
        .filter(|topic| !render_pages.contains(topic))
        .map(longest)
        .max()
        .unwrap_or(0);
    for topic in render_pages {
        let page = text(topic)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        for words in [
            "spectral Path-Traced or deterministic Ray-Traced",
            "Also render on a coordinator. Needs --cert-dir.",
            "With a coordinator, whiten needs --transfer full.",
            "at the job's girdle width",
        ] {
            assert!(page.contains(words), "{topic:?} page lacks {words}");
        }
        assert!(longest(topic) <= widest, "{topic:?}: a line is too long");
    }
}

/// Every marker of `VERBOSE_PARTS` and `ADAPTIVE_PARTS` is replaced.
#[test]
fn the_build_parts_leave_no_marker() {
    for topic in EVERY_TOPIC {
        let page = text(topic);
        assert!(!page.contains('@'), "{topic:?}: a marker is left: {page}");
    }
}

/// A build without the `adaptive-sampling` feature has no adaptive flag, so no page names one
/// (nor the adaptive passes of `--verbose`).
#[cfg(not(feature = "adaptive-sampling"))]
#[test]
fn a_build_without_adaptive_sampling_names_no_adaptive_flag() {
    for topic in EVERY_TOPIC {
        let page = text(topic);
        for word in [
            "--adaptive",
            "--target-noise",
            "--min-spp",
            "--noise-metric",
            "--gpu-convergence",
            "adaptive passes",
        ] {
            assert!(!page.contains(word), "{topic:?} names {word}: {page}");
        }
    }
}

/// A build with the feature names every adaptive flag on both the `render` and the
/// `tilt-video` page, in the usage block and in the entries.
#[cfg(feature = "adaptive-sampling")]
#[test]
fn a_build_with_adaptive_sampling_names_every_adaptive_flag() {
    for topic in [Topic::Render, Topic::TiltVideo] {
        let page = text(topic);
        for flag in [
            "--adaptive",
            "--target-noise",
            "--min-spp",
            "--noise-metric",
            "--gpu-convergence",
        ] {
            assert!(page.matches(flag).count() >= 2, "{topic:?} lacks {flag}");
        }
        assert!(
            page.contains("[--adaptive] [--target-noise X]"),
            "{topic:?}"
        );
    }
}

/// Asserts that the page of every topic names each of its flags.
fn assert_pages_name_their_flags(flags: &[(Topic, &[&str])]) {
    for (topic, names) in flags {
        let page = text(*topic);
        for name in *names {
            assert!(page.contains(name), "{topic:?} page lacks {name}");
        }
    }
}

/// The option's own paragraph on the `metrics` page says that it adds a view and moves no
/// rating. Fails when the page says that a score follows the option.
#[test]
fn the_lighting_option_of_metrics_names_no_rating_that_follows_it() {
    let page = text(Topic::Metrics);
    let start = page.find("  --lighting NAME").expect("the option");
    let end = page.find("  --out FILE").expect("the next option");
    let words: Vec<&str> = page[start..end].split_whitespace().collect();
    let paragraph = words.join(" ");
    assert!(paragraph.contains("\"In this light\""), "{paragraph}");
    assert!(
        paragraph.contains("every rated figure and the CSV row stay under the grading tray"),
        "{paragraph}"
    );
    assert!(!page.contains("follow --lighting"));
}

#[test]
fn each_page_names_the_flags_its_command_takes() {
    let flags: [(Topic, &[&str]); 6] = [
        (Topic::Info, &["--json", "--out", "--out-dir", "--db"]),
        (Topic::Solve, &["--out", "--out-dir", "--json", "--db"]),
        (
            Topic::Metrics,
            &[
                "--material",
                "--ri",
                "--tilt",
                "--tilt-range",
                "--aset-grid",
                "--ri-range",
                "--sky",
                "--head",
                "--hard-head",
                "--precision",
                "--pattern",
                "--json",
                "--csv",
                "--lighting",
                "--out",
                "--out-dir",
            ],
        ),
        (
            Topic::Validate,
            &["--json", "--material", "--ri", "--out", "--out-dir"],
        ),
        (
            Topic::Optimize,
            &[
                "--preset",
                "--budget",
                "--starts",
                "--seed",
                "--vary-anchored",
                "--candidates",
                "--keep-look",
                "--share-tolerance",
                "--share-floor",
                "--share-view",
                "--row-search",
                "--row-share",
                "--out",
                "--out-dir",
            ],
        ),
        (
            Topic::Explore,
            &[
                "--material",
                "--ri",
                "--budget",
                "--rate-tilt",
                "--paths",
                "--seed",
                "--moves",
                "--families",
                "--block",
                "--keep-outline",
                "--keep-meets",
                "--add-facets",
                "--remove-merge",
                "--table-crown",
                "--json",
                "--csv",
                "--out",
                "--write-designs",
                "--quiet",
                "--db",
            ],
        ),
    ];
    assert_pages_name_their_flags(&flags);
}

/// The explore page lists every move type word and says what the tilt rows are headed, that
/// there is no `--lighting` and that it takes one design.
#[test]
fn the_explore_page_names_every_move_type_and_the_rated_tilt_heading() {
    let page = text(Topic::Explore);
    for (word, _) in crate::args::FAMILY_NAMES {
        assert!(page.contains(word), "the explore page lacks {word}");
    }
    for phrase in [
        "Rated tilt, to \u{b1}30\u{b0}",
        "tilt_rating_range_deg",
        "pattern_model_version",
        "no --lighting",
        "takes one design",
        "Meet-point appears only when no tier lacks a meet",
    ] {
        assert!(page.contains(phrase), "the explore page lacks {phrase:?}");
    }
    assert!(text(Topic::Root).contains("explore takes one design"));
}

#[test]
fn the_later_pages_name_the_flags_their_commands_take() {
    let flags: [(Topic, &[&str]); 7] = [
        (
            Topic::Materials,
            &[
                "--json",
                "--csv",
                "--markdown",
                "--sort",
                "--desc",
                "--filter",
                "--dispersion",
                "--bands",
                "--curves",
                "--out",
                "--db",
            ],
        ),
        (
            Topic::Retarget,
            &[
                "--material",
                "--ri",
                "--mode",
                "--crown-follow",
                "--crown-fraction",
                "--crown-ratio",
                "--range",
                "--no-keep-look",
                "--girdle-allowance",
                "--out",
                "--out-dir",
            ],
        ),
        (
            Topic::Sweep,
            &[
                "--tier",
                "--from",
                "--to",
                "--step",
                "--tilt",
                "--csv",
                "--out-dir",
            ],
        ),
        (
            Topic::SnapMeets,
            &[
                "--out",
                "--out-dir",
                "--dry-run",
                "--max-move",
                "--max-move-fraction",
                "--db",
            ],
        ),
        (Topic::Export, &["--format", "--out", "--out-dir"]),
        (
            Topic::Census,
            &[
                "--templates",
                "--fixtures",
                "--db",
                "--all",
                "--ids",
                "--limit",
                "--offset",
                "--targets",
                "--modes",
                "--crown",
                "--budget",
                "--timings",
                "--out",
                "--out-dir",
                "--json",
            ],
        ),
        (
            Topic::ImageCompare,
            &["--ref2", "--tonemap-from", "--error-png", "--json", "--out"],
        ),
    ];
    assert_pages_name_their_flags(&flags);
}
