//! `metrics --sky`, `--head`, `--hard-head` and `--precision` as the parser reads them.

use super::{Command, MetricsArgs, SkyName, SkyOptions, parse};

fn argv(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

fn metrics(line: &str) -> MetricsArgs {
    match parse(&argv(line)) {
        Ok(Command::Metrics(args)) => args,
        other => panic!("{line}: {other:?}"),
    }
}

fn refusal(line: &str) -> String {
    parse(&argv(line)).expect_err(line)
}

fn options(sky: SkyName, head_deg: f32, hard_head: bool) -> SkyOptions {
    SkyOptions {
        sky,
        head_deg,
        hard_head,
    }
}

/// C13/01: fails when a flag is not read, a default differs, or no flag asks for figures.
#[test]
fn the_sky_and_head_options_have_their_defaults() {
    let plain = metrics("metrics a.psdd");
    assert_eq!(plain.sky, None);
    assert!(!plain.precision);
    assert!(metrics("metrics a.psdd --precision").precision);
    assert_eq!(
        metrics("metrics a.psdd --sky fading-dome").sky,
        Some(options(SkyName::FadingDome, 16.0, false))
    );
    assert_eq!(
        metrics("metrics a.psdd --head 10").sky,
        Some(options(SkyName::Standard, 10.0, false))
    );
    assert_eq!(
        metrics("metrics a.psdd --hard-head --head 0 --sky even-dome").sky,
        Some(options(SkyName::EvenDome, 0.0, true))
    );
    for (word, sky) in [
        ("standard", SkyName::Standard),
        ("walk-around", SkyName::WalkAround),
        ("even-dome", SkyName::EvenDome),
        ("fading-dome", SkyName::FadingDome),
        ("mid-dome", SkyName::MidDome),
    ] {
        let args = metrics(&format!("metrics a.psdd --sky {word} --csv"));
        assert_eq!(args.sky, Some(options(sky, 16.0, false)), "{word}");
    }
}

/// C13/01: fails when an angle the head shadow would clamp, an unknown sky, a hard head on one
/// of the program's own motions or a CSV without a place for the figures is accepted.
#[test]
fn an_invalid_angle_or_combination_is_refused() {
    for angle in ["-1", "2.5", "88.5", "nan", "wide"] {
        let message = refusal(&format!("metrics a.psdd --head {angle}"));
        assert!(message.starts_with("--head "), "{angle}: {message}");
    }
    assert_eq!(
        metrics("metrics a.psdd --head 3").sky.map(|s| s.head_deg),
        Some(3.0)
    );
    assert_eq!(
        metrics("metrics a.psdd --head 88").sky.map(|s| s.head_deg),
        Some(88.0)
    );
    assert!(refusal("metrics a.psdd --sky dome").contains("expected one of"));
    for line in [
        "metrics a.psdd --hard-head",
        "metrics a.psdd --sky standard --hard-head",
        "metrics a.psdd --hard-head --sky walk-around",
    ] {
        assert!(refusal(line).starts_with("--hard-head needs"), "{line}");
    }
    for flags in ["--precision", "--sky even-dome", "--head 10"] {
        let line = format!("metrics a.psdd --ri-range --csv {flags}");
        assert!(refusal(&line).contains("table of the range"), "{line}");
        assert!(metrics(&format!("metrics a.psdd --ri-range --json {flags}")).ri_range);
    }
}
