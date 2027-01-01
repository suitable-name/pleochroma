//! Verify measured claims in their manual sections and timing claims in consumer controls.

use pleochroma::color::metrics::CANONICAL_LIGHTING_PRESET;
use pleochroma_cut::gui::help::manual;
use pleochroma_cut_test_support::markdown::{flat, section_lines};

const CATALOGUE: &str = include_str!("../../docs/manual/02-catalogue-and-viewing.md");
const OPTIMIZE: &str = include_str!("../../docs/manual/08-deep-solve-optimize-adopt.md");
const SWEEPS: &str = include_str!("../../docs/manual/21-angle-sweeps.md");
const FIGURES: &str = include_str!("../../docs/manual/32-how-the-figures-are-measured.md");
const CLI_SWEEP: &str = include_str!("../../../pleochroma-cli/src/help.rs");
const CLI_METRICS: &str = include_str!("../../../pleochroma-cli/src/help/pages_metrics.rs");
const SWEEP_ARGS: &str = include_str!("../../../pleochroma-cli/src/args/types/explore.rs");
const METRICS_ARGS: &str = include_str!("../../../pleochroma-cli/src/args/types/metrics.rs");
const GRAPH: &str = include_str!("../../ui/components/performance_graph_dialog.slint");
const CHART: &str = include_str!("../../ui/components/performance_graph/tilt_curve_chart.slint");
const BATCH: &str = include_str!("../../ui/components/tilt_batch_dialog.slint");
const SWEEP_FORM: &str = include_str!("../../../../crates/pleochroma-editor/src/sweep/form.rs");

fn between<'a>(text: &'a str, begin: &str, end: &str) -> &'a str {
    let (_, after) = text
        .split_once(begin)
        .unwrap_or_else(|| panic!("missing start {begin:?}"));
    let (body, _) = after
        .split_once(end)
        .unwrap_or_else(|| panic!("missing end {end:?}"));
    body
}

fn paragraph(chapter: &str, heading: &str, marker: &str) -> Option<String> {
    let lines = section_lines(chapter, heading);
    let mut matches = lines
        .split(|line| line.trim().is_empty())
        .filter(|lines| !lines.is_empty())
        .map(|lines| flat(&lines.join(" ")))
        .filter(|para| para.contains(marker));
    let found = matches.next()?;
    matches.next().is_none().then_some(found)
}

fn claim(text: &str, lead: &str, value: &str, after: &str) -> bool {
    text.split_once(lead).is_some_and(|(_, tail)| {
        tail.starts_with(&format!("{value}{after}")) && !tail.contains(lead)
    })
}

fn seconds() -> String {
    let number = between(SWEEP_FORM, "const TILT_ROW_SECONDS: f64 = ", ";");
    let parsed = number
        .parse::<f64>()
        .expect("a numeric editor reference in seconds");
    assert_eq!(
        parsed.to_bits(),
        29.5_f64.to_bits(),
        "the slowest reference median, 29.722664 s for rutile, rounded to the nearest half second"
    );
    parsed.to_string()
}

fn manual_claims(value: &str) {
    for (chapter, heading, marker, lead, after) in [
        (
            CATALOGUE,
            "The Picture of the Stone",
            "**Optical performance readout:**",
            "On the 16-thread Linux reference system, a full four-axis Tilt Chart sweep of 721 views took about ",
            " seconds.",
        ),
        (
            FIGURES,
            "Reading the Tilt Chart",
            "While it computes the curves",
            "On the 16-thread Linux reference system, one full sweep across the four axes took about ",
            " seconds. While it computes the curves",
        ),
        (
            SWEEPS,
            "Averaging the Tilt Performance",
            "They cost a full tilt sweep, 721 views, for every angle.",
            "A single full sweep took about ",
            " seconds on the 16-thread Linux reference system. A row traced on one thread takes longer",
        ),
        (
            SWEEPS,
            "Two Tiers: Crown Against Pavilion",
            "**Tilt averages.**",
            "Each pair costs a full tilt sweep of 721 views. A single full sweep took about ",
            " seconds on the 16-thread Linux reference system. A pair traced on one thread takes longer.",
        ),
        (
            OPTIMIZE,
            "How Fast Is It",
            "Every candidate evaluated during the search itself",
            "A full tilt sweep took about ",
            " seconds on the 16-thread Linux reference system, so one such scoring",
        ),
    ] {
        let own = paragraph(chapter, heading, marker)
            .unwrap_or_else(|| panic!("{heading} must have one paragraph on {marker}"));
        assert!(claim(&own, lead, value, after), "{heading}: {own}");
    }
}

fn tilt_flag(text: &str) -> String {
    let mut lines = text
        .lines()
        .skip_while(|line| !line.trim_start().starts_with("--tilt "));
    let first = lines.next().expect("the page has a real --tilt option");
    let continuation = lines.take_while(|line| !line.trim_start().starts_with("--"));
    flat(
        &std::iter::once(first)
            .chain(continuation)
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn tilt_doc(text: &str) -> String {
    let (before, tail) = text
        .split_once("pub tilt: bool,")
        .expect("the tilt flag has a field");
    assert!(
        !tail.contains("pub tilt: bool,"),
        "the tilt field is ambiguous"
    );
    let mut lines: Vec<_> = before
        .lines()
        .rev()
        .skip_while(|line| line.trim().is_empty())
        .map_while(|line| line.trim_start().strip_prefix("///"))
        .collect();
    lines.reverse();
    flat(&lines.join(" "))
}

fn cli_claims(value: &str) {
    let metrics = between(CLI_METRICS, "const METRICS: &str =", "\";");
    let sweep = between(CLI_SWEEP, "const SWEEP: &str =", "\";");
    for (place, text, lead, after) in [
        (
            "metrics --help",
            tilt_flag(metrics),
            "four axes). One sweep took about ",
            " s on the 16-thread Linux reference system.",
        ),
        (
            "sweep --help",
            tilt_flag(sweep),
            "every row. One full sweep took about ",
            " s on the 16-thread Linux reference system. A row traced on one thread takes longer.",
        ),
        (
            "MetricsArgs::tilt",
            tilt_doc(METRICS_ARGS),
            "report the tilt to window. One full sweep took about ",
            " s on the 16-thread Linux reference system.",
        ),
        (
            "SweepArgs::tilt",
            tilt_doc(SWEEP_ARGS),
            "every row. One full sweep took about ",
            " s on the 16-thread Linux reference system. A row traced on one thread takes longer.",
        ),
    ] {
        assert!(claim(&text, lead, value, after), "{place}: {text}");
    }
}

fn dialog_claims(value: &str) {
    let switcher = between(
        GRAPH,
        "// 3.5. Tilt Axis Switcher.",
        "for label[idx] in root.axis_labels",
    );
    let (narrow, wide) = switcher
        .split_once("if !root.narrow: HorizontalLayout {")
        .expect("separate narrow and wide captions");
    for caption in [narrow, wide] {
        let loading = between(
            caption,
            "if root.extra_axes_loading: Text {",
            "font-size: 10px;",
        );
        assert!(
            claim(
                loading,
                "text: \"(sweeping \u{b1}90\u{b0} across all 4 axes, Linux reference ~",
                value,
                " s)\";"
            ),
            "{loading}"
        );
    }
    assert!(
        claim(wide, "// reference time is ~", value, " s."),
        "{wide}"
    );

    let chart = between(CHART, "text: root.extra_axes_loading", ": root.problem");
    assert!(
        claim(
            chart,
            "Sweeping \u{b1}90\u{b0} across all 4 axes (181 points x 4, Linux reference ~",
            value,
            " s)..."
        ),
        "{chart}"
    );
    let batch = between(
        BATCH,
        "if root.confirming: VerticalLayout {",
        "if !root.confirming: VerticalLayout {",
    );
    assert!(
        claim(
            batch,
            "This takes much longer than making preview images. One full sweep took ~",
            value,
            " s on the 16-thread Linux reference system. Batch throughput depends on the workers.",
        ),
        "{batch}"
    );
}

#[test]
fn the_sweep_time_is_one_number_everywhere() {
    let value = seconds();
    manual_claims(&value);
    cli_claims(&value);
    dialog_claims(&value);

    let one_tier = paragraph(
        SWEEPS,
        "Averaging the Tilt Performance",
        "They cost a full tilt sweep",
    )
    .expect("one timing paragraph for a single tier");
    let lead = "A single full sweep took about ";
    let after = " seconds on the 16-thread Linux reference system.";
    assert!(claim(&one_tier, lead, &value, after));
    assert!(!claim(
        &one_tier.replace(&value, "1.5"),
        lead,
        &value,
        after
    ));
    assert!(!claim(
        &one_tier.replace("seconds", "milliseconds"),
        lead,
        &value,
        after
    ));
    let relocated = format!(
        "### Averaging the Tilt Performance\n\nThey cost a full tilt sweep for every angle.\n\n\
         {lead}{value}{after}"
    );
    let own = paragraph(
        &relocated,
        "Averaging the Tilt Performance",
        "They cost a full tilt sweep",
    )
    .expect("the timing's original paragraph still exists");
    assert!(!claim(&own, lead, &value, after));

    for source in [
        CLI_SWEEP,
        CLI_METRICS,
        SWEEP_ARGS,
        METRICS_ARGS,
        GRAPH,
        CHART,
        BATCH,
        SWEEP_FORM,
    ]
    .into_iter()
    .chain(manual::CHAPTERS.iter().map(|chapter| chapter.source))
    {
        for placeholder in [
            concat!("{", "owner"),
            "{SWEEP_S}",
            "{ROW_S}",
            "{OPTIMIZE_S}",
            "{BASE_MS}",
            "{STACK_MS}",
            "{FULL_S}",
            "{STEADY}",
        ] {
            assert!(
                !source.contains(placeholder),
                "owner timing placeholder {placeholder}"
            );
        }
    }
}

const BRILLIANCE_HEADING: &str = "The Picture of the Stone";
const BRILLIANCE_MARKER: &str = "**How steady is Brilliance?**";

fn brilliance_measurement(chapter: &str, bound: &str) -> Option<String> {
    let light = CANONICAL_LIGHTING_PRESET.title();
    let lead = format!(
        "{BRILLIANCE_MARKER} Under **{light}** lighting with a 16\u{b0} head shadow, \
         shifting the 48 × 48 grid by half a cell changed face-up Brilliance by at most "
    );
    let after = concat!(
        " percentage points in at least 95% of the 3,076 library designs with paired readings. ",
        "Of the 3,303 designs considered, 227 had no paired reading and were excluded.",
    );
    let own = paragraph(chapter, BRILLIANCE_HEADING, BRILLIANCE_MARKER)?;
    (own.starts_with(&lead)
        && own.len() == lead.len() + bound.len() + after.len()
        && claim(&own, &lead, bound, after)
        && chapter.matches(BRILLIANCE_MARKER).count() == 1)
        .then_some(own)
}

fn brilliance_claims() {
    // Paired absolute differences are ranked in ten-thousandths of a percentage point.
    const PAIRED: u32 = 3_076;
    const P95_TICKS: u32 = 29_891;
    assert_eq!((PAIRED * 95).div_ceil(100), 2_923);
    let tenths = P95_TICKS.div_ceil(1_000);
    let bound = format!("{}.{}", tenths / 10, tenths % 10);
    let measured = brilliance_measurement(CATALOGUE, &bound)
        .expect("one face-up Brilliance measurement with its paired population and rounded bound");

    for (from, to) in [
        ("at least 95%", "on average"),
        ("48 × 48", "24 × 24"),
        ("half a cell", "one cell"),
        ("percentage points", "percent"),
        (
            "Grading Tray (D65 Hemisphere + Head Shadow)",
            "Light Tent + Black Cards",
        ),
        ("3,076", "3,303"),
        ("227", "0"),
        (bound.as_str(), "2.9"),
    ] {
        let changed = measured.replace(from, to);
        assert_ne!(changed, measured);
        let sample = format!("## {BRILLIANCE_HEADING}\n\n{changed}");
        assert!(
            brilliance_measurement(&sample, &bound).is_none(),
            "{sample}"
        );
    }

    let elsewhere = measured.replacen(BRILLIANCE_MARKER, "", 1);
    let sample = format!("## {BRILLIANCE_HEADING}\n\n{BRILLIANCE_MARKER}\n\n{elsewhere}");
    assert!(brilliance_measurement(&sample, &bound).is_none());
    let wrong_heading = format!("## {BRILLIANCE_HEADING}\n\nReadings\n\n## Other\n\n{measured}");
    assert!(brilliance_measurement(&wrong_heading, &bound).is_none());
    let duplicate = format!("## {BRILLIANCE_HEADING}\n\n{measured}\n\n{measured}");
    assert!(brilliance_measurement(&duplicate, &bound).is_none());
}

#[test]
fn the_measured_sentences_are_in_the_manual() {
    const HEADING: &str = "How Fast Is It";
    const MARKER: &str = "the **Balanced** objective";
    const MEASURED: &str = concat!(
        "On the 16-thread Linux reference system, the **Balanced** objective on a ",
        "12-tier round brilliant in rutile took about ",
    );
    const CONTRACT: &str = concat!(
        " seconds with Fast search, polish and Full scoring. The run used one ",
        "start, requested three candidates, and completed 195 logical evaluations with a budget of 200.",
    );

    let value = seconds();
    manual_claims(&value);
    let measured =
        paragraph(OPTIMIZE, HEADING, MARKER).expect("one end-to-end Balanced measurement");
    assert!(claim(&measured, MEASURED, "171.5", CONTRACT), "{measured}");
    assert!(!claim(
        &measured.replace("171.5", "29.5"),
        MEASURED,
        "171.5",
        CONTRACT
    ));
    assert!(!claim(
        &measured.replace("seconds", "milliseconds"),
        MEASURED,
        "171.5",
        CONTRACT
    ));

    let unrelated =
        format!("### {HEADING}\n\nThe {MARKER} is described here.\n\n## Other\n\n{measured}");
    let own =
        paragraph(&unrelated, HEADING, MARKER).expect("the unrelated example has a real heading");
    assert!(!claim(&own, MEASURED, "171.5", CONTRACT));

    brilliance_claims();
}
