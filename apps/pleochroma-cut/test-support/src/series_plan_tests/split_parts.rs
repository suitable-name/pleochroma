//! Tests of a video filmed in parts: where it is cut, and when a cut is refused.

use super::{REGION, glide, region_shot, sample, whole_shot};
use crate::{
    series_encode::parts,
    series_plan::{Event, Track, plan},
};

fn opening_step(t: u64, title: &str) -> Event {
    Event::Step {
        t,
        title: title.to_owned(),
        detail: String::new(),
        opens_part: true,
    }
}

/// The sample up to the shot of the stone, then what the director films around a cut and a
/// second part.
fn split_sample() -> Track {
    let mut events = sample().events;
    events.truncate(8);
    events.extend([
        whole_shot(8100),
        opening_step(10_700, "C1 Ten bezels"),
        region_shot(12_500, REGION),
        glide(13_100, 13_900, 1300.0, 340.0),
        whole_shot(15_000),
    ]);
    Track {
        frames: 510,
        events,
        ..sample()
    }
}

#[test]
fn a_split_design_opens_and_closes_every_part_on_the_resting_window() {
    let two = parts(&split_sample()).expect("two parts");
    assert_eq!(two.len(), 2);
    assert_eq!((two[0].first_frame, two[0].track.frames), (0, 321));
    assert_eq!((two[1].first_frame, two[1].track.frames), (321, 189));
    assert_eq!(two[0].track.footer, "Part 1 of 2 \u{b7} pleochroma.com");
    assert_eq!(two[1].track.footer, "Part 2 of 2 \u{b7} pleochroma.com");
    // Nothing is added to a part.
    assert_eq!(two[0].track.events.len(), 9);
    assert_eq!(two[1].track.events.len(), 4);

    let first = plan(&two[0].track);
    assert_eq!(first.wholes, [(0, 1400), (8100, 10_700)]);
    assert!((first.camera_at(8099.0).x - 489.0).abs() < 1e-6);
    let second = plan(&two[1].track);
    assert_eq!(second.end_ms, 6300);
    assert_eq!(second.wholes, [(0, 1800), (4300, 6300)]);
    assert_eq!(
        second.steps,
        [(0, "C1 Ten bezels".to_owned(), String::new())]
    );

    let bare = Track {
        footer: String::new(),
        ..split_sample()
    };
    let bare = parts(&bare).expect("two parts");
    assert_eq!(bare[0].track.footer, "Part 1 of 2");
    assert_eq!(bare[1].track.footer, "Part 2 of 2");
}

#[test]
fn a_cut_without_a_rest_is_refused() {
    // The position of the closing whole shot and of the second part's region shot.
    const CLOSING: usize = 8;
    const REGION_AT: usize = 10;
    let mut no_closing = split_sample();
    no_closing.events.remove(CLOSING);
    let mut late_closing = split_sample();
    late_closing.events[CLOSING] = whole_shot(10_000);
    let mut early_region = split_sample();
    early_region.events[REGION_AT] = region_shot(10_700, REGION);
    for track in [no_closing, late_closing, early_region] {
        assert_eq!(
            parts(&track),
            Err(
                "the part that starts with \"C1 Ten bezels\" does not start and end on the \
                 resting whole window"
                    .to_owned()
            )
        );
    }
}

#[test]
fn a_log_without_a_filmed_pause_is_one_video() {
    let text = serde_json::to_string(&sample()).expect("a track is plain data");
    let key = r#""detail":"","opens_part":false"#;
    assert_eq!(text.matches(key).count(), 1, "{text}");
    let text = text.replace(key, r#""detail":"","cut":true"#);
    let back: Track = serde_json::from_str(&text).expect("it reads");
    assert!(back.events.iter().all(|event| !matches!(
        event,
        Event::Step {
            opens_part: true,
            ..
        }
    )));
    let one = parts(&back).expect("one part");
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].track, back);
    assert_eq!(one[0].first_frame, 0);
}

#[test]
fn a_mark_outside_the_film_makes_no_part() {
    let mut at_start = sample();
    for event in &mut at_start.events {
        if let Event::Step {
            t: 0, opens_part, ..
        } = event
        {
            *opens_part = true;
        }
    }
    assert_eq!(parts(&at_start).expect("one part").len(), 1);

    let mut at_end = sample();
    at_end.events.push(opening_step(12_000, "After the end"));
    assert_eq!(parts(&at_end).expect("one part").len(), 1);

    let mut twice = split_sample();
    twice.events.insert(10, opening_step(10_710, "Again"));
    let two = parts(&twice).expect("two parts");
    let frames: Vec<u64> = two.iter().map(|part| part.track.frames).collect();
    assert_eq!(frames, [321, 189]);
}
