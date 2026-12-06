//! `to_asc_string` round-trip tests, against real `.asc` files read from the design library
//! (`pleochroma_vault::test_designs`; a test skips itself without the library). `to_asc_string` is not
//! byte-identical to the original file, but `parse_asc(&to_asc_string(parse_asc(x)))`
//! must equal `parse_asc(x)` for every one of them.

use super::{
    super::{mark_reconstructed, parse_asc, parse_asc_bytes, to_asc_string},
    fixtures::{
        ASC_GIRDLE_NAMED_G, ASC_GIRDLE_NAMED_G_NO_NOTES, asc_for_fun, asc_large_texas_star,
        asc_round_trichecker_12, asc_shah_replica_no_names, assert_round_trips, real_sample,
    },
};
use std::fmt::Write as _;

#[test]
fn round_trips_real_sample() {
    let Some(text) = real_sample() else {
        return;
    };
    assert_round_trips(&text);
}

#[test]
fn round_trips_round_trichecker_12() {
    let Some(text) = asc_round_trichecker_12() else {
        return;
    };
    assert_round_trips(&text);
}

#[test]
fn round_trips_for_fun() {
    let Some(text) = asc_for_fun() else {
        return;
    };
    assert_round_trips(&text);
}

#[test]
fn round_trips_large_texas_star() {
    let Some(text) = asc_large_texas_star() else {
        return;
    };
    assert_round_trips(&text);
}

#[test]
fn round_trips_shah_replica_no_names() {
    let Some(text) = asc_shah_replica_no_names() else {
        return;
    };
    assert_round_trips(&text);
}

#[test]
fn round_trips_girdle_named_g() {
    assert_round_trips(ASC_GIRDLE_NAMED_G);
}

#[test]
fn round_trips_girdle_named_g_no_notes() {
    assert_round_trips(ASC_GIRDLE_NAMED_G_NO_NOTES);
}

#[test]
fn mark_reconstructed_prepends_marker_header_once() {
    let Some(text) = asc_for_fun() else {
        return;
    };
    let mut schedule = parse_asc(&text).expect("real sample must parse");
    let original_header_count = schedule.headers.len();

    mark_reconstructed(&mut schedule, "solved via MeetPointSolver");
    assert_eq!(schedule.headers.len(), original_header_count + 1);
    assert!(schedule.headers[0].starts_with("RECONSTRUCTED"));
    assert!(schedule.headers[0].contains("solved via MeetPointSolver"));

    // Calling it again must not stack a second marker.
    mark_reconstructed(&mut schedule, "a different note");
    assert_eq!(schedule.headers.len(), original_header_count + 1);
}

#[test]
fn round_trips_fractional_indices_and_wrapped_continuation() {
    // A hand-assembled but format-faithful case combining fractional indices with
    // a wrapped continuation line, to make sure to_asc_string's single-line-per-tier
    // output still round-trips even though the source used a continuation.
    let content = "GemCad 5.0\n\
                    g 96 0.0\n\
                    y 1 n\n\
                    I 1.72\n\
                    H Test\n\
                    a 90.000000 1.08976142 96 n G1 91 85 80 75 69 64 59 53 48 43 37 32 27 21 16\n\
                     11 5 G Or continuous girdle\n\
                    a -90.00 1.02050 88.8 7.2\n";
    assert_round_trips(content);
}

/// A small deterministic linear congruential generator (Knuth's MMIX constants).
struct Lcg(u64);

impl Lcg {
    /// The next 31 random bits.
    fn next_u31(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        u32::try_from(self.0 >> 33).expect("31 bits fit a u32")
    }

    /// The next value in `0.0..1.0`.
    fn unit(&mut self) -> f64 {
        f64::from(self.next_u31()) / 2_147_483_648.0
    }
}

/// 200 generated header-plus-tier texts, each parsed, written and parsed again. The
/// texts are built as text (not as hand-built schedules, whose name and `index_names`
/// would not compare equal), so `parse(write(s)) == s` is the whole contract.
#[test]
fn seeded_generated_schedules_round_trip() {
    let mut rng = Lcg(1);
    for case in 0..200 {
        let mut text = String::from("GemCad 5.0\ng 96 0.0\ny 1 n\nI 1.54\n");
        for k in 0..=(rng.next_u31() % 4) {
            let sign = if rng.unit() < 0.5 { 1.0 } else { -1.0 };
            let angle = sign * 88.9f64.mul_add(rng.unit(), 1.0);
            let mast = 1.9f64.mul_add(rng.unit(), 0.1);
            let _ = write!(text, "a {angle:.3} {mast:.3}");
            for _ in 0..=(rng.next_u31() % 5) {
                let _ = write!(text, " {}", 1 + rng.next_u31() % 96);
            }
            if rng.unit() < 0.5 {
                let _ = write!(text, " n P{k}");
            }
            text.push('\n');
        }
        let parsed = parse_asc(&text).unwrap_or_else(|e| panic!("case {case}: {e}\n{text}"));
        let written = to_asc_string(&parsed).expect("a parsed schedule is writable");
        let reparsed = parse_asc(&written)
            .unwrap_or_else(|e| panic!("case {case}: written text must parse: {e}\n{written}"));
        assert_eq!(
            reparsed, parsed,
            "case {case}\n{text}\n--- written ---\n{written}"
        );
    }
}

/// The corpus directory from `PLEOCHROMA_FORMAT_CORPUS_DIR`.
fn corpus_dir() -> std::path::PathBuf {
    std::env::var_os("PLEOCHROMA_FORMAT_CORPUS_DIR")
        .expect("set PLEOCHROMA_FORMAT_CORPUS_DIR to the fmt_probe directory")
        .into()
}

/// Every `.asc` file of the corpus that the reader accepts is written and read again
/// (the source warnings are not written, so they are cleared before the comparison).
#[test]
#[ignore = "reads the .asc corpus from PLEOCHROMA_FORMAT_CORPUS_DIR"]
fn corpus_asc_round_trips() {
    let mut files: Vec<_> = std::fs::read_dir(corpus_dir().join("asc"))
        .expect("corpus asc directory")
        .map(|entry| entry.expect("directory entry").path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("asc")))
        .collect();
    files.sort();
    let (mut parsed, mut failures) = (0usize, Vec::new());
    for path in &files {
        let Ok(mut expected) = parse_asc_bytes(&std::fs::read(path).expect("read .asc")) else {
            continue;
        };
        parsed += 1;
        expected.warnings.clear();
        match to_asc_string(&expected).map(|text| parse_asc(&text)) {
            Ok(Ok(reparsed)) if reparsed == expected => {}
            other => failures.push(format!("{}: {other:?}", path.display())),
        }
    }
    assert_eq!(failures, Vec::<String>::new());
    assert!(parsed > 0, "no .asc file parsed in {} files", files.len());
}
