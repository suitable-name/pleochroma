//! The limit on the two ends of a stated refractive-index range.

use super::{meta::RiRangeChoice, tests::sample, *};

/// Extra point of lane LA1 (the limit of `limits::in_range`): fails when a stated end beyond
/// 1e6 is taken over, when one at the limit is not, or when reading, saving or setting the
/// choice the file already states drops what was written.
#[test]
fn a_stated_range_beyond_the_limit_is_not_taken_over_and_stays_in_the_file() {
    let meta_with = |low: toml::Value, high: toml::Value| {
        let mut meta = DesignMetadata::default();
        meta.unknown.insert("ri_min".to_string(), low);
        meta.unknown.insert("ri_max".to_string(), high);
        meta
    };
    let float = toml::Value::Float;
    let designer = |low, high| RiRangeChoice::Designer { low, high };
    let cases: [(toml::Value, toml::Value, RiRangeChoice, &[&str]); 6] = [
        (float(1.5), float(1e6), designer(1.5, Some(1e6)), &[]),
        (
            float(1e6),
            toml::Value::Integer(1_000_000),
            designer(1e6, Some(1e6)),
            &[],
        ),
        (
            float(1.5),
            float(1_000_001.0),
            designer(1.5, None),
            &["ri_max"],
        ),
        (
            float(1.5),
            toml::Value::Integer(1_000_001),
            designer(1.5, None),
            &["ri_max"],
        ),
        (
            float(1_000_001.0),
            float(2.0),
            RiRangeChoice::Off,
            &["ri_min"],
        ),
        (
            float(-1e300),
            float(f64::INFINITY),
            RiRangeChoice::Off,
            &["ri_min", "ri_max"],
        ),
    ];
    for (low, high, expected, unused) in cases {
        let mut meta = meta_with(low, high);
        let written = meta.unknown.clone();
        assert_eq!(meta.ri_range_choice(), expected, "{written:?}");
        assert_eq!(meta.unused_ri_range_keys(), unused, "{written:?}");

        meta.set_ri_range_choice(expected);
        assert_eq!(meta.unknown, written, "the stated choice changes nothing");
        let text = to_string(&sample().with_meta(meta)).expect("writes");
        assert_eq!(parse(&text).expect("reads").meta.unknown, written);
    }

    // Another choice replaces the range.
    let mut meta = meta_with(float(1.5), float(1_000_001.0));
    meta.set_ri_range_choice(designer(1.6, None));
    assert_eq!(meta.ri_range_choice(), designer(1.6, None));
    assert!(!meta.unknown.contains_key("ri_max"));
}
