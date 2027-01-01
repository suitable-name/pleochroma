//! Tests of what a video run refuses (`video_run`).

use crate::{
    series_table::scenario_name_for,
    video_run::{frame_rate, unmatched},
};

fn owned(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

#[test]
fn a_word_that_selects_nothing_is_named() {
    let names = owned(&["video:welcome-tour", "video:worked-example"]);
    let cases: &[(&[&str], &[&str])] = &[
        (&[], &[]),
        (&["welcome"], &[]),
        (&["welcome", "workd"], &["workd"]),
        (&["Welcome"], &["Welcome"]),
        (&["welcom-tour", "q"], &["welcom-tour", "q"]),
        (&["video:"], &[]),
    ];
    for &(wanted, expected) in cases {
        let wanted = owned(wanted);
        assert_eq!(unmatched(&wanted, &names), expected, "{wanted:?}");
    }
    assert_eq!(unmatched(&owned(&["a"]), &[]), ["a"]);

    for (word, expected) in [
        ("Pentalume Sapphire", &[][..]),
        ("Pentalum Sapphire", &["Pentalum Sapphire"][..]),
    ] {
        let wanted = owned(&[word]);
        let names = [scenario_name_for(
            "pentalume",
            &["", "Pentalume_Sapphire"],
            &wanted,
        )];
        assert_eq!(unmatched(&wanted, &names), expected, "{word}");
    }
}

#[test]
fn an_unusable_frame_rate_is_refused() {
    for text in [None, Some(""), Some("  ")] {
        assert_eq!(frame_rate(text, 30), Ok(30), "{text:?}");
    }
    for (text, rate) in [("24", 24), (" 60 ", 60), ("30", 30)] {
        assert_eq!(frame_rate(Some(text), 30), Ok(rate), "{text}");
    }
    for text in ["23", "61", "120", "0", "-30", "abc", "29.97"] {
        let refused = frame_rate(Some(text), 30);
        assert!(
            refused.as_ref().is_err_and(|error| error.contains(text)),
            "{text}: {refused:?}"
        );
    }
    assert_eq!(
        frame_rate(Some(" 120 "), 30),
        Err(
            "PLEOCHROMA_VIDEOS_FPS is \"120\"; it takes a whole number from 24 to 60"
                .to_owned()
        )
    );
}
