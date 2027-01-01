//! Tests of cutting mode's index wheel: where the marks sit, the ticks and the scale, the
//! ticked indices and the scale of odd and fine gears.

use super::{apply, plan_of, round_brilliant, round_brilliant_with_indexless_star, step_named};
use crate::cutting_mode::{
    dial::{
        BOX, IndexWheel, MAX_LABELLED_MARKS, MAX_MINOR_TICKS, MarkedIndex, major_step, major_teeth,
        minor_stride,
    },
    display::{marked_caption, wheel_caption},
    progress::Progress,
};

#[test]
fn the_wheel_for_an_indexless_step_has_no_spokes_or_marks() {
    let plan = plan_of(&round_brilliant_with_indexless_star());
    assert_eq!(plan.gear_teeth, 96);
    let mut progress = Progress::default();
    for name in ["Table", "Culet", "Star"] {
        let step = step_named(&plan, name);
        assert_eq!(
            wheel_caption(plan.gear_teeth, step),
            "96-tooth index wheel, no index for this step",
            "{name}"
        );
        for _ in 0..2 {
            let wheel = IndexWheel::new(plan.gear_teeth, step, &progress);
            assert!(wheel.spokes.is_empty(), "{name}");
            assert!(wheel.marks.is_empty(), "{name}");
            assert_eq!(wheel.major_ticks.matches('M').count(), 16, "{name}");
            assert_eq!(wheel.minor_ticks.matches('M').count(), 80, "{name}");
            let changes = progress.toggle_done(step);
            apply(&mut progress, &changes);
        }
    }
}

#[test]
fn the_wheel_puts_position_zero_at_the_top_and_counts_clockwise() {
    let plan = plan_of(&round_brilliant());
    let progress = Progress::default();
    // Main facets sit at 0, 12, 24, ... on the 96-tooth gear.
    let wheel = IndexWheel::new(plan.gear_teeth, step_named(&plan, "Crown Main"), &progress);
    assert_eq!(wheel.marks.len(), 8);

    let top = &wheel.marks[0];
    assert!((top.x - 0.5).abs() < 1e-5, "{}", top.x);
    assert!((top.y - 0.12).abs() < 1e-5, "{}", top.y);
    // Position 24 of 96 is a quarter turn: 3 o'clock.
    let right = &wheel.marks[2];
    assert!((right.x - 0.88).abs() < 1e-5, "{}", right.x);
    assert!((right.y - 0.5).abs() < 1e-5, "{}", right.y);
    // Position 48 is the bottom.
    let bottom = &wheel.marks[4];
    assert!((bottom.x - 0.5).abs() < 1e-5 && (bottom.y - 0.88).abs() < 1e-5);
    assert_eq!(top.label, "96", "tooth 0 is written as the tooth count");
    assert_eq!(wheel.marks[1].label, "12");
}

#[test]
fn the_wheel_writes_tooth_zero_as_the_tooth_count() {
    let plan = plan_of(&round_brilliant());
    let step = step_named(&plan, "Crown Main");
    let wheel = IndexWheel::new(96, step, &Progress::default());
    assert_eq!(wheel.marks[0].label, "96");
    assert_eq!(wheel.scale[0].label, "96");
    assert_eq!(wheel.scale[1].label, "6");
}

#[test]
fn the_wheel_draws_ticks_spokes_and_the_scale() {
    let plan = plan_of(&round_brilliant());
    let step = step_named(&plan, "Crown Main");
    let wheel = IndexWheel::new(96, step, &Progress::default());

    // Every sixth tooth is major (16 arcs), the other 80 are minor.
    assert_eq!(wheel.major_ticks.matches('M').count(), 16);
    assert_eq!(wheel.minor_ticks.matches('M').count(), 80);
    assert_eq!(wheel.spokes.matches('M').count(), step.indices.len());
    assert_eq!(wheel.scale.len(), 16);
    assert_eq!(wheel.scale[1].label, "6");
}

#[test]
fn the_wheel_marks_ticked_indices_and_drops_labels_when_crowded() {
    let plan = plan_of(&round_brilliant());
    let step = step_named(&plan, "Girdle");
    assert_eq!(step.indices.len(), 16);
    let mut progress = Progress::default();
    let changes = progress.toggle_chip(step, 2);
    apply(&mut progress, &changes);

    let wheel = IndexWheel::new(96, step, &progress);
    assert_eq!(wheel.marks.len(), 16);
    assert!(wheel.marks[2].ticked && !wheel.marks[0].ticked);
    assert!(
        wheel.marks.iter().all(|mark| !mark.label.is_empty()),
        "16 are still labelled"
    );

    let mut many = step.clone();
    many.indices.push(many.indices[0].clone());
    let wheel = IndexWheel::new(96, &many, &Progress::default());
    assert!(
        wheel.marks.iter().all(|mark| mark.label.is_empty()),
        "17 are not"
    );
}

/// A plain mark, not ticked.
fn mark(value: f64, text: &str) -> MarkedIndex {
    MarkedIndex {
        value,
        text: text.to_string(),
        ticked: false,
    }
}

#[test]
fn the_wheel_of_plain_marks_equals_the_wheel_of_a_step() {
    let plan = plan_of(&round_brilliant());
    for step in &plan.steps {
        let mut progress = Progress::default();
        if step.indices.len() >= 2 {
            let changes = progress.toggle_chip(step, 1);
            apply(&mut progress, &changes);
        }
        let marks: Vec<MarkedIndex> = step
            .indices
            .iter()
            .enumerate()
            .map(|(chip, index)| MarkedIndex {
                value: index.value,
                text: index.text.clone(),
                ticked: progress.chip_ticked(step, chip),
            })
            .collect();
        assert_eq!(
            IndexWheel::of_marks(96, &marks),
            IndexWheel::new(96, step, &progress),
            "{}",
            step.code
        );
    }

    let halves = [mark(11.0, "11"), mark(11.5, "11.50"), mark(12.0, "12")];
    let wheel = IndexWheel::of_marks(96, &halves);
    assert_eq!(wheel.marks.len(), 3);
    let [first, middle, last] = [wheel.marks[0].x, wheel.marks[1].x, wheel.marks[2].x];
    assert!(
        middle > first.min(last) && middle < first.max(last),
        "{first} {middle} {last}"
    );
    let labels: Vec<&str> = wheel.marks.iter().map(|m| m.label.as_str()).collect();
    assert_eq!(labels, ["11", "11.50", "12"]);

    let none = IndexWheel::of_marks(0, &[mark(1.0, "1")]);
    assert!(none.marks.is_empty() && none.scale.is_empty() && none.spokes.is_empty());
    assert!(none.minor_ticks.is_empty() && none.major_ticks.is_empty());

    let bare = IndexWheel::of_marks(96, &[]);
    assert_eq!(bare.major_ticks.matches('M').count(), 16);
    assert_eq!(bare.minor_ticks.matches('M').count(), 80);
    assert_eq!(bare.scale.len(), 16);
    assert!(bare.spokes.is_empty() && bare.marks.is_empty());

    let crowded: Vec<MarkedIndex> = (0..17).map(|n| mark(f64::from(n), "1")).collect();
    let wheel = IndexWheel::of_marks(96, &crowded);
    assert_eq!(wheel.marks.len(), 17);
    assert!(wheel.marks.iter().all(|m| m.label.is_empty()));

    assert_eq!(
        marked_caption(96, 0),
        "96-tooth index wheel, no index for this step"
    );
    assert_eq!(marked_caption(96, 1), "96-tooth index wheel, 1 index marked");
    assert_eq!(
        marked_caption(96, 2),
        "96-tooth index wheel, 2 indices marked"
    );
}

/// Up to [`MAX_LABELLED_MARKS`] marks are numbered and one more drops every number; a gear of
/// up to [`MAX_MINOR_TICKS`] teeth has a tick per tooth and a finer one a tick every few.
#[test]
fn the_limits_of_the_wheel_are_what_the_chapter_says() {
    let marks: Vec<MarkedIndex> = (0_u32..)
        .take(MAX_LABELLED_MARKS + 1)
        .map(|tooth| mark(f64::from(tooth), "1"))
        .collect();
    let full = IndexWheel::of_marks(96, &marks[..MAX_LABELLED_MARKS]);
    assert_eq!(full.marks.len(), MAX_LABELLED_MARKS);
    assert!(full.marks.iter().all(|m| !m.label.is_empty()));
    let crowded = IndexWheel::of_marks(96, &marks);
    assert_eq!(crowded.marks.len(), MAX_LABELLED_MARKS + 1);
    assert!(crowded.marks.iter().all(|m| m.label.is_empty()));

    for gear in [MAX_MINOR_TICKS, MAX_MINOR_TICKS + 1, 360] {
        let wheel = IndexWheel::of_marks(gear, &[]);
        let minor = wheel.minor_ticks.matches('M').count();
        let ticks = minor + wheel.major_ticks.matches('M').count();
        let ticks = u32::try_from(ticks).expect("a tick count");
        if gear == MAX_MINOR_TICKS {
            assert_eq!(ticks, gear, "gear {gear}");
        } else {
            assert!(ticks < gear, "gear {gear}: {ticks} ticks");
        }
        assert!(
            u32::try_from(minor).expect("a tick count") <= MAX_MINOR_TICKS,
            "gear {gear}: {minor} minor ticks"
        );
    }
}

/// The teeth a wheel's tick path commands stand for: each `M x y L x y ` is a tick from an
/// inner radius out to the ring, and the ring end's angle around the centre gives its tooth.
fn tick_teeth(path: &str, gear_teeth: u32) -> Vec<u32> {
    path.split("L ")
        .skip(1)
        .map(|segment| {
            let mut parts = segment.split_whitespace();
            let x: f64 = parts.next().expect("an x").parse().expect("a number");
            let y: f64 = parts.next().expect("a y").parse().expect("a number");
            let angle = (x - BOX / 2.0).atan2(-(y - BOX / 2.0));
            let turn = angle.rem_euclid(std::f64::consts::TAU) / std::f64::consts::TAU;
            let position = turn * f64::from(gear_teeth);
            let tooth: u32 = format!("{position:.0}").parse().expect("a tooth number");
            tooth % gear_teeth
        })
        .collect()
}

/// The scale numbers of `wheel` as the teeth they sit on, in order, with tooth 0 written as
/// the gear's tooth count.
fn scale_teeth(wheel: &IndexWheel, gear_teeth: u32) -> Vec<u32> {
    wheel
        .scale
        .iter()
        .map(|entry| {
            let number: u32 = entry.label.parse().expect("a number");
            if number == gear_teeth { 0 } else { number }
        })
        .collect()
}

/// The wheel's scale numbers sit on the gear's even arcs, and on a gear without them they
/// never crowd tooth 0: every pair of neighbouring numbers around the wheel is at least half
/// a major step apart, and a gear of twelve teeth or more has at least six numbers.
#[test]
fn the_wheel_scale_never_crowds_tooth_zero() {
    assert_eq!(major_step(96), 6);
    assert_eq!(major_step(64), 4);
    assert_eq!(major_step(80), 5);
    assert_eq!(major_step(72), 6);
    assert_eq!(major_step(97), 8, "a prime has no even arcs");
    assert_eq!(major_step(5), 1);

    let plan = plan_of(&round_brilliant());
    let step = &plan.steps[0];
    for gear in [73_u32, 85, 86, 94, 97, 98, 400] {
        let wheel = IndexWheel::new(gear, step, &Progress::default());
        let teeth = scale_teeth(&wheel, gear);
        let spacing = major_step(gear);
        assert!(teeth.len() >= 6, "gear {gear}: {} numbers", teeth.len());
        assert_eq!(teeth[0], 0, "gear {gear} numbers tooth 0");
        for (position, &tooth) in teeth.iter().enumerate() {
            let next = teeth.get(position + 1).copied().unwrap_or(gear);
            assert!(
                2 * (next - tooth) >= spacing,
                "gear {gear}: teeth {tooth} and {next} are closer than half a step of {spacing}"
            );
        }
    }
    for (gear, count) in [(96_u32, 16_usize), (64, 16), (80, 16), (72, 12)] {
        let wheel = IndexWheel::new(gear, step, &Progress::default());
        assert_eq!(wheel.scale.len(), count, "gear {gear}");
    }

    let empty = IndexWheel::new(0, step, &Progress::default());
    assert!(empty.marks.is_empty() && empty.minor_ticks.is_empty() && empty.scale.is_empty());

    // A fine gear draws every few teeth only, never more than 192 minor ticks.
    let fine = IndexWheel::new(360, step, &Progress::default());
    assert!(fine.minor_ticks.matches('M').count() <= 192);

    // A position past the gear wraps round, as the ring does.
    let mut wrapped = step.clone();
    wrapped.indices[0].value = 96.0;
    let wheel = IndexWheel::new(96, &wrapped, &Progress::default());
    assert!((wheel.marks[0].x - 0.5).abs() < 1e-5);
}

/// The minor ticks of a fine gear sit on multiples of a stride that divides the major step, so
/// no minor tick lands beside a major one, and the wheel draws at most 192 minor ticks.
#[test]
fn minor_ticks_divide_the_major_step() {
    let plan = plan_of(&round_brilliant());
    let step = &plan.steps[0];
    for (gear, expected) in [(360_u32, 2_u32), (400, 5)] {
        let spacing = major_step(gear);
        let stride = minor_stride(gear, spacing);
        assert_eq!(stride, expected, "gear {gear}");
        assert!(
            spacing.is_multiple_of(stride),
            "gear {gear}: the stride {stride} does not divide the step {spacing}"
        );
        let wheel = IndexWheel::new(gear, step, &Progress::default());
        let minors = tick_teeth(&wheel.minor_ticks, gear);
        assert_eq!(minors.len(), wheel.minor_ticks.matches('M').count());
        assert!(
            minors.len() <= 192,
            "gear {gear}: {} minor ticks",
            minors.len()
        );
        let majors = major_teeth(gear);
        for tooth in minors {
            assert!(
                tooth.is_multiple_of(stride),
                "gear {gear}: the minor tick {tooth} is not a multiple of {stride}"
            );
            assert!(
                !majors.contains(&tooth),
                "gear {gear}: the minor tick {tooth} sits on a major tick"
            );
        }
    }
}
