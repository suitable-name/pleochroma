//! Pure parameter validation and frame-pose enumeration for the tilt video export.
//!
//! It covers the angle sweep (start/end/step), the resolution preset table, and the
//! zero-padded frame-numbering width. Free of any Slint or render dependency, so the
//! wiring in `mod.rs` and the frame loop in `frames.rs` use the same numbers the dialog shows.

use pleochroma::cast::{f64_to_i32, f64_to_u32};
use pleochroma_render_jobs::{
    job::{MAX_TILT_DEG, MIN_STEP_DEG, MIN_TILT_DEG},
    tilt,
};
use std::collections::{HashMap, hash_map::Entry};

mod plan;
pub use plan::FramePlan;
mod step;
pub use step::{TiltStep, TiltSweep, same_step, step_of_text, step_text, step_unfinished};

/// Largest step accepted; steps above `1.0` are a quick-preview allowance. The smallest is
/// the render job's own `MIN_STEP_DEG`, so a sweep the dialog accepts is one a job accepts.
pub const MAX_STEP_DEG: f64 = 5.0;
/// Frame count above which the dialog must ask the user to confirm before starting.
pub const CONFIRM_FRAME_THRESHOLD: usize = 2000;

/// Whether a run of so many frames asks before it starts.
#[must_use]
pub fn asks_first(frames: i32) -> bool {
    usize::try_from(frames).is_ok_and(|frames| frames > CONFIRM_FRAME_THRESHOLD)
}

/// Smallest tilt angle the video sweep accepts, in degrees: the render job's own bound.
pub const MIN_ANGLE_DEG: f64 = MIN_TILT_DEG;
/// Largest tilt angle the video sweep accepts, in degrees: the render job's own bound.
pub const MAX_ANGLE_DEG: f64 = MAX_TILT_DEG;

/// `step` when the tilt video dialogs take it.
///
/// # Errors
///
/// The sentence that names the range, for a step outside it or a number that is no step.
pub fn check_step_deg(step: f64) -> Result<f64, String> {
    if (MIN_STEP_DEG..=MAX_STEP_DEG).contains(&step) {
        Ok(step)
    } else {
        Err(format!(
            "The tilt step must be between {MIN_STEP_DEG} and {MAX_STEP_DEG} degrees."
        ))
    }
}

/// Clamps a requested sweep endpoint into `[MIN_ANGLE_DEG, MAX_ANGLE_DEG]`.
#[must_use]
pub const fn clamp_angle_deg(angle: f64) -> f64 {
    if angle.is_finite() {
        angle.clamp(MIN_ANGLE_DEG, MAX_ANGLE_DEG)
    } else {
        0.0
    }
}

#[cfg(test)]
std::thread_local! {
    /// How many pose lists this thread has made.
    static POSE_LISTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many pose lists this thread has made.
#[cfg(test)]
pub(super) fn poses_listed() -> usize {
    POSE_LISTS.with(std::cell::Cell::get)
}

/// One frame of a video: the sweep axis (an index into `PROFILE_AZIMUTHS_DEG`) and the
/// exact tilt about it, in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FramePose {
    pub axis_index: usize,
    pub tilt_deg: f64,
}

/// Every frame of a video over `axes`, in order.
///
/// One axis is one pass, `start -> end`. Several axes rock
/// through face-up, each `0 -> end -> start -> 0`, one after the other, so every joint is
/// the table-up pose and the video has no cut (the frame loop turns the image so that pose
/// looks the same on every axis, see `frames::axis_roll`). A pose shared by two legs, or by
/// two axes at face-up, is drawn once. Empty for an empty range (an end before the start)
/// or a step that is not positive.
#[must_use]
pub fn frame_poses(axes: &[usize], start_deg: f64, end_deg: f64, step_deg: f64) -> Vec<FramePose> {
    #[cfg(test)]
    POSE_LISTS.with(|lists| lists.set(lists.get() + 1));
    // The enumeration is the render job's (`tilt::pose_sequence`), the one the job file is
    // checked against; this only names each position's axis.
    tilt::pose_sequence(axes.len(), start_deg, end_deg, step_deg)
        .filter_map(|(position, tilt_deg)| {
            axes.get(position).map(|&axis_index| FramePose {
                axis_index,
                tilt_deg,
            })
        })
        .collect()
}

/// For every frame of `poses`, the earlier frame that shows the same picture, if any: the same
/// axis at the same tilt. A rocking axis passes every angle between Start and End twice and
/// face-up three times, so about half of a multi-axis video repeats an earlier frame; the frame
/// loop renders no picture for those and writes no file (`frames::render_frames_tapped`).
///
/// Only the same axis counts. Face-up looks alike on every axis (`frames::axis_roll`), but each
/// axis's camera is turned by a computed angle, so its pixels are not guaranteed to match.
#[must_use]
pub fn earlier_same_frame(poses: &[FramePose]) -> Vec<Option<usize>> {
    let mut first_of: HashMap<(usize, i64), usize> = HashMap::with_capacity(poses.len());
    poses
        .iter()
        .enumerate()
        .map(
            |(index, pose)| match first_of.entry((pose.axis_index, tilt_key(pose.tilt_deg))) {
                Entry::Occupied(first) => Some(*first.get()),
                Entry::Vacant(slot) => {
                    slot.insert(index);
                    None
                }
            },
        )
        .collect()
}

/// A tilt as a whole number of millionths of a degree: the outward and the return leg reach
/// the same angle by different sums, which may differ in the last bits.
fn tilt_key(tilt_deg: f64) -> i64 {
    // A tilt is within ±90 degrees, so its millionths fit an i32 (and so an i64) by far.
    i64::from(f64_to_i32((tilt_deg * 1e6).round()))
}

/// How many frames of the video are rendered, not copied.
///
/// It is the number of frames that repeat no earlier one ([`earlier_same_frame`]), worked out
/// without listing the poses. One axis is one pass. Every axis of a rocking video shows the same
/// angles, so those of one rock are counted once.
#[must_use]
pub fn rendered_pose_count(axes: usize, sweep: TiltSweep) -> usize {
    let frames = tilt::frame_count(sweep.start_deg, sweep.end_deg, sweep.step.degrees());
    if axes == 0 || frames == 0 {
        return 0;
    }
    if axes == 1 {
        return frames;
    }
    let (start, end) = (tilt_key(sweep.start_deg), tilt_key(sweep.end_deg));
    if start == 0 && end == 0 {
        return 1;
    }
    axes.saturating_mul(rocked_angles(
        start,
        end,
        i64::from(sweep.step.millionths()),
    ))
}

/// How many different angles one rock `0 -> end -> start -> 0` shows. All angles are in
/// millionths of a degree.
fn rocked_angles(start: i64, end: i64, step: i64) -> usize {
    let on_the_way_back = |angle| on_leg(end, start, step, angle);
    let back = leg(end, start, step).count();
    let out = leg(0, end, step)
        .filter(|&angle| !on_the_way_back(angle))
        .count();
    let home = leg(start, 0, step)
        .filter(|&angle| !on_the_way_back(angle) && !on_leg(0, end, step, angle))
        .count();
    back + out + home
}

/// The angles of the leg from `from` to `to`: every whole step from `from`, then exactly `to`
/// (as [`tilt::leg_angles`]).
fn leg(from: i64, to: i64, step: i64) -> impl Iterator<Item = i64> {
    let signed = if to < from { -step } else { step };
    (0..whole_steps(from, to, step))
        .map(move |index| from + signed * index)
        .chain(std::iter::once(to))
}

/// How many angles of a leg lie before its pinned end.
fn whole_steps(from: i64, to: i64, step: i64) -> i64 {
    // The count of the frame loop, which allows a millionth of a step.
    let count = tilt::frame_count(0.0, degrees_of((to - from).abs()), degrees_of(step));
    i64::try_from(count).map_or(i64::MAX, |count| (count - 1).max(0))
}

/// Millionths of a degree as degrees.
fn degrees_of(millionths: i64) -> f64 {
    // A span of the sweep is at most 180 degrees, so its millionths fit an i32 by far.
    f64::from(i32::try_from(millionths).unwrap_or(i32::MAX)) / 1e6
}

/// Whether the leg from `from` to `to` visits `angle`.
fn on_leg(from: i64, to: i64, step: i64, angle: i64) -> bool {
    let along = if to < from {
        from - angle
    } else {
        angle - from
    };
    angle == to || (along >= 0 && along % step == 0 && along / step < whole_steps(from, to, step))
}

/// The sweep of the angles and the typed step, `None` for a text that is no step.
fn typed_sweep(start_deg: f32, end_deg: f32, step_text: &str) -> Option<TiltSweep> {
    step_of_text(step_text)
        .ok()
        .map(|step| TiltSweep::of(f64::from(start_deg), f64::from(end_deg), step))
}

/// How many poses the chosen axes produce, 0 for a text that is no step. With no choices, use
/// the chart's one axis.
pub(super) fn frame_count(start_deg: f32, end_deg: f32, step_text: &str, chosen: &[i32]) -> i32 {
    typed_sweep(start_deg, end_deg, step_text).map_or(0, |sweep| {
        let axes = super::axis_order(chosen.iter().copied()).len().max(1);
        i32::try_from(sweep.frame_count(axes)).unwrap_or(i32::MAX)
    })
}

/// How many of those poses need to be rendered over the same axes, 0 for a text that is no
/// step.
pub(super) fn rendered_frame_count(
    start_deg: f32,
    end_deg: f32,
    step_text: &str,
    chosen: &[i32],
) -> i32 {
    typed_sweep(start_deg, end_deg, step_text).map_or(0, |sweep| {
        let axes = super::axis_order(chosen.iter().copied()).len().max(1);
        i32::try_from(sweep.rendered_count(axes)).unwrap_or(i32::MAX)
    })
}

/// How many decimal digits `total_frames` needs so every frame's zero-padded filename
/// (`frame_00001.png`) is exactly as wide as the LAST one -- e.g. `18001` frames need
/// width `5`.
#[must_use]
pub fn frame_number_digits(total_frames: usize) -> usize {
    total_frames.max(1).to_string().len()
}

/// One PNG frame's filename inside the export's frame subfolder, zero-padded to
/// [`frame_number_digits`] of `total_frames` -- `index` is 1-based (`frame_00001.png`
/// for the first frame), matching the `frame_%0Nd.png` pattern of the ffmpeg command in the
/// export's `README.txt`.
#[must_use]
pub fn frame_file_name(index_one_based: usize, total_frames: usize) -> String {
    let digits = frame_number_digits(total_frames);
    format!("frame_{index_one_based:0digits$}.png")
}

/// One of the fixed resolution presets `TiltVideoExportModel.resolution_preset` indexes
/// into: seven square presets (128..8192), then five 16:9 presets (720p..8K) -- kept in
/// lock-step with the combo box's item order in
/// `performance_graph/tilt_video_export_section.slint`.
pub const RESOLUTION_PRESETS: &[(u32, u32)] = &[
    (128, 128),
    (256, 256),
    (512, 512),
    (1024, 1024),
    (2048, 2048),
    (4096, 4096),
    (8192, 8192),
    (1280, 720),
    (1920, 1080),
    (2560, 1440),
    (3840, 2160),
    (7680, 4320),
];
/// The `resolution_preset` index meaning "Custom" (`custom_width`/`custom_height`) --
/// one past the end of [`RESOLUTION_PRESETS`].
pub const CUSTOM_RESOLUTION_INDEX: i32 = crate::settings::model::CUSTOM_VIDEO_RESOLUTION_INDEX;

// The index above is the table's length (a const context has no `try_from` to derive it).
const _: () = assert!(RESOLUTION_PRESETS.len() == 12);

/// Resolves `preset_index`/`custom_width`/`custom_height` into the pixel size to render.
///
/// A custom size is clamped to `[128, 8192]` per axis and then rounded to even (see
/// `video_dimension`); the fixed [`RESOLUTION_PRESETS`] are already even.
#[must_use]
pub fn resolve_resolution(preset_index: i32, custom_width: i32, custom_height: i32) -> (u32, u32) {
    if let Some(&preset) = usize::try_from(preset_index)
        .ok()
        .and_then(|index| RESOLUTION_PRESETS.get(index))
    {
        preset
    } else {
        (
            crate::settings::model::video_dimension(
                u32::try_from(custom_width).unwrap_or_default(),
            ),
            crate::settings::model::video_dimension(
                u32::try_from(custom_height).unwrap_or_default(),
            ),
        )
    }
}

/// The most 16 x 16 blocks one picture of an H.264 video may have (level 6.2, the highest).
const MAX_H264_BLOCKS: u32 = 139_264;

/// The size an MP4 of `width` x `height` frames is written in.
///
/// A size inside the H.264 limit is returned as it is. A larger one is scaled down with its
/// shape kept, each side rounded down to a multiple of 16.
#[must_use]
pub fn playable_size(width: u32, height: u32) -> (u32, u32) {
    if width.div_ceil(16).saturating_mul(height.div_ceil(16)) <= MAX_H264_BLOCKS {
        return (width, height);
    }
    let scale =
        (f64::from(MAX_H264_BLOCKS) * 256.0 / (f64::from(width) * f64::from(height))).sqrt();
    let side = |side: u32| (f64_to_u32(f64::from(side) * scale) / 16).max(1) * 16;
    (side(width), side(height))
}

/// The note under the resolution of a video whose MP4 is smaller than its frames, else empty.
#[must_use]
pub fn size_note(width: u32, height: u32) -> String {
    let written = playable_size(width, height);
    if written == (width, height) {
        return String::new();
    }
    format!(
        "If an MP4 is made, it is scaled to {} x {} to fit this app's H.264 frame size limit. \
         The full-size PNG frames are kept.",
        written.0, written.1
    )
}

/// The `fps_index` pill (0/1/2) -> the actual frame rate.
#[must_use]
pub const fn resolve_fps(fps_index: i32) -> u32 {
    match fps_index {
        0 => 24,
        2 => 60,
        _ => 30,
    }
}

/// The bounce-ladder pill index -> the actual max-bounce cap, read off the one ladder
/// (`settings::model::BOUNCE_LADDER`) every picker shares. An index off the ends is limited to
/// the nearest rung.
#[must_use]
pub const fn resolve_max_bounces(bounce_index: i32) -> u32 {
    crate::settings::model::nearest_bounce_cap(bounce_index)
}

pub(super) fn resolve_displayed_bounces(index: i32, custom: i32) -> u32 {
    if index == -1 {
        crate::settings::model::displayed_bounce_cap(index, custom)
    } else {
        resolve_max_bounces(index)
    }
}

/// The `done`/`total` frame counts (`run::report_progress`'s inputs) as a `0.0..=1.0` fraction.
///
/// The dialog's progress bar and the status strip's `ActivityChip` both show this value, so they
/// always agree. `total.max(1)` keeps a zero-frame request from dividing by zero.
#[must_use]
pub fn export_progress_fraction(done: usize, total: usize) -> f32 {
    done as f32 / total.max(1) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_test_support::app_source::{parts, source};

    mod count;

    #[test]
    fn an_mp4_never_exceeds_the_largest_h264_picture() {
        let blocks = |(width, height): (u32, u32)| width.div_ceil(16) * height.div_ceil(16);
        for (asked, written, count) in [
            ((1920, 1080), (1920, 1080), 8_160),
            ((7680, 4320), (7680, 4320), 129_600),
            ((8192, 4352), (8192, 4352), 139_264),
            ((8192, 4368), (8176, 4352), 138_992),
            ((8192, 5000), (7632, 4656), 138_807),
            ((8192, 8192), (5968, 5968), 139_129),
            ((8192, 8190), (5968, 5968), 139_129),
            ((8190, 8192), (5968, 5968), 139_129),
            ((128, 128), (128, 128), 64),
        ] {
            assert_eq!(playable_size(asked.0, asked.1), written, "{asked:?}");
            assert_eq!(blocks(written), count, "{asked:?}");
        }
        for &(width, height) in RESOLUTION_PRESETS {
            let written = playable_size(width, height);
            assert!(blocks(written) <= MAX_H264_BLOCKS, "{width}x{height}");
            assert_eq!((written.0 % 2, written.1 % 2), (0, 0), "{width}x{height}");
            if (width, height) != (8192, 8192) {
                assert_eq!(written, (width, height));
            }
        }
    }

    #[test]
    fn the_note_names_the_smaller_size_before_the_render() {
        let note = |size: &str| {
            format!(
                "If an MP4 is made, it is scaled to {size} to fit this app's H.264 frame size \
                 limit. The full-size PNG frames are kept."
            )
        };
        assert_eq!(size_note(8192, 8192), note("5968 x 5968"));
        assert_eq!(size_note(8192, 5000), note("7632 x 4656"));
        assert_eq!(size_note(8192, 4368), note("8176 x 4352"));
        assert_eq!(size_note(8192, 4352), "");
        assert_eq!(size_note(3840, 2160), "");
    }

    #[test]
    fn the_long_run_limit_is_the_constants() {
        for (frames, asks) in [
            (-1, false),
            (0, false),
            (2000, false),
            (2001, true),
            (i32::MAX, true),
        ] {
            assert_eq!(asks_first(frames), asks, "{frames}");
        }
        assert_eq!(CONFIRM_FRAME_THRESHOLD, 2000);
    }

    #[test]
    fn the_frame_counts_follow_the_number_of_chosen_axes() {
        let cases: &[(&[i32], i32, i32)] = &[
            (&[3], 5, 5),
            (&[0, 2], 17, 10),
            (&[], 5, 5),
            (&[1, 1], 5, 5),
            (&[-1], 5, 5),
        ];
        for &(chosen, frames, rendered) in cases {
            assert_eq!(frame_count(-10.0, 10.0, "5", chosen), frames);
            assert_eq!(rendered_frame_count(-10.0, 10.0, "5", chosen), rendered);
        }
    }

    #[test]
    fn a_typed_step_counts_its_frames() {
        for (start, end, text, chosen, frames) in [
            (-90.0, 90.0, "1", &[][..], 181),
            (-90.0, 90.0, "0.25", &[], 721),
            (-90.0, 90.0, "0,25", &[], 721),
            (-90.0, 90.0, "5", &[], 37),
            (-90.0, 90.0, "0.01", &[], 18_001),
            (-90.0, 90.0, "0.1", &[0, 2], 7_201),
            (-90.0, 90.0, "abc", &[], 0),
            (-90.0, 90.0, "", &[], 0),
            (-90.0, 90.0, "0", &[], 0),
            (-90.0, 90.0, "0.009", &[], 0),
            (-90.0, 90.0, "5.01", &[], 0),
            (10.0, -10.0, "1", &[], 0),
        ] {
            assert_eq!(frame_count(start, end, text, chosen), frames, "{text:?}");
        }
        for (text, chosen, rendered) in [
            ("0.25", &[][..], 721),
            ("0.1", &[0, 2], 3_602),
            ("abc", &[0, 2], 0),
        ] {
            assert_eq!(
                rendered_frame_count(-90.0, 90.0, text, chosen),
                rendered,
                "{text:?}"
            );
        }
    }

    #[test]
    fn export_progress_fraction_is_zero_before_any_frame() {
        assert_eq!(export_progress_fraction(0, 181), 0.0);
    }

    #[test]
    fn export_progress_fraction_is_one_on_the_last_frame() {
        assert_eq!(export_progress_fraction(181, 181), 1.0);
    }

    #[test]
    fn export_progress_fraction_is_proportional_partway_through() {
        assert_eq!(export_progress_fraction(50, 200), 0.25);
    }

    #[test]
    fn export_progress_fraction_never_divides_by_zero_for_a_degenerate_total() {
        assert_eq!(export_progress_fraction(0, 0), 0.0);
        assert_eq!(export_progress_fraction(5, 0), 5.0);
    }

    // The frame count, the frame angle and the leg enumeration are the render job's
    // (`pleochroma_render_jobs::tilt`) and are tested there.

    #[test]
    fn one_axis_is_the_plain_start_to_end_pass() {
        let poses = frame_poses(&[2], -10.0, 10.0, 5.0);
        let tilts: Vec<f64> = poses.iter().map(|pose| pose.tilt_deg).collect();
        assert_eq!(tilts, vec![-10.0, -5.0, 0.0, 5.0, 10.0]);
        assert!(poses.iter().all(|pose| pose.axis_index == 2));
        assert_eq!(
            tilt::pose_count(&[2_usize], -90.0, 90.0, 0.01),
            tilt::frame_count(-90.0, 90.0, 0.01)
        );
    }

    /// The poses this module lists and the count the job file is checked against are one
    /// enumeration: they cannot differ for any axes.
    #[test]
    fn the_listed_poses_are_as_many_as_the_jobs_own_count() {
        for axes in [&[2_usize][..], &[0, 2], &[0, 1, 3]] {
            for (start, end, step) in [(-10.0, 10.0, 5.0), (-30.0, 25.0, 0.3), (10.0, 20.0, 10.0)] {
                assert_eq!(
                    frame_poses(axes, start, end, step).len(),
                    tilt::pose_count(axes, start, end, step)
                );
            }
        }
    }

    /// Two axes rock through face-up: `0 -> end -> start -> 0` each, no pose twice in a
    /// row, and every joint between legs and axes is table-up or a range end.
    #[test]
    fn several_axes_rock_through_face_up_without_repeating_a_pose() {
        let poses = frame_poses(&[0, 2], -10.0, 10.0, 5.0);
        let tilts: Vec<(usize, f64)> = poses
            .iter()
            .map(|pose| (pose.axis_index, pose.tilt_deg))
            .collect();
        let one_axis = |axis| {
            vec![
                (axis, 0.0),
                (axis, 5.0),
                (axis, 10.0),
                (axis, 5.0),
                (axis, 0.0),
                (axis, -5.0),
                (axis, -10.0),
                (axis, -5.0),
                (axis, 0.0),
            ]
        };
        let mut expected = one_axis(0);
        // The second axis starts table-up, where the first one ended: drawn once.
        expected.extend(one_axis(2).into_iter().skip(1));
        assert_eq!(tilts, expected);
        assert_eq!(tilt::pose_count(&[0, 2], -10.0, 10.0, 5.0), 17);
    }

    /// The way back of a rocking axis repeats the outward angles and face-up repeats on every
    /// leg: each repeat names the first frame of its pose, on the same axis only.
    #[test]
    fn a_rocked_angle_repeats_the_first_frame_of_its_pose_on_the_same_axis_only() {
        let poses = frame_poses(&[0, 2], -10.0, 10.0, 5.0);
        // Axis 0: 0, 5, 10, 5, 0, -5, -10, -5, 0; axis 2 without its table-up start: 5, 10, 5,
        // 0, -5, -10, -5, 0.
        assert_eq!(
            earlier_same_frame(&poses),
            vec![
                None,
                None,
                None,
                Some(1),
                Some(0),
                None,
                None,
                Some(5),
                Some(0),
                None,
                None,
                Some(9),
                None,
                None,
                None,
                Some(13),
                Some(12),
            ]
        );
        let rendered = |axes, degrees: f64, step| {
            let sweep = TiltSweep::of(-degrees, degrees, TiltStep::nearest(step));
            rendered_pose_count(axes, sweep)
        };
        assert_eq!(rendered(2, 10.0, 5.0), 10);
        // A step of 0.1 reaches the same angles by different sums on the way back.
        assert_eq!(tilt::pose_count(&[0, 1], -1.0, 1.0, 0.1), 81);
        assert_eq!(rendered(2, 1.0, 0.1), 42);
        // One axis is one pass: nothing repeats.
        assert_eq!(rendered(1, 90.0, 1.0), 181);
        assert_eq!(tilt::pose_count(&[3], -90.0, 90.0, 1.0), 181);
    }

    #[test]
    fn a_rock_lands_exactly_on_the_ends_and_on_face_up() {
        let poses = frame_poses(&[0, 1], -30.0, 25.0, 0.3);
        for target in [25.0, -30.0, 0.0] {
            assert!(
                poses
                    .iter()
                    .any(|pose| (pose.tilt_deg - target).abs() < 1e-12),
                "the rock must visit {target} exactly"
            );
        }
        assert_eq!(poses.last().map(|pose| pose.tilt_deg), Some(0.0));
        // A leg's last frame is pinned to its end, so its final gap is under two steps.
        for pair in poses.windows(2) {
            assert!((pair[1].tilt_deg - pair[0].tilt_deg).abs() < 0.6);
        }
    }

    #[test]
    fn a_rock_with_a_range_on_one_side_of_face_up_still_starts_and_ends_table_up() {
        let tilts: Vec<f64> = frame_poses(&[0, 2], 10.0, 20.0, 10.0)
            .iter()
            .map(|pose| pose.tilt_deg)
            .collect();
        assert_eq!(
            tilts,
            vec![0.0, 10.0, 20.0, 10.0, 0.0, 10.0, 20.0, 10.0, 0.0]
        );
    }

    #[test]
    fn an_empty_range_gives_no_poses_for_any_axis_count() {
        assert_eq!(frame_poses(&[0], 10.0, -10.0, 1.0), [] as [FramePose; 0]);
        assert_eq!(frame_poses(&[0, 1], 10.0, -10.0, 1.0), [] as [FramePose; 0]);
        assert_eq!(frame_poses(&[0, 1], -10.0, 10.0, 0.0), [] as [FramePose; 0]);
    }

    #[test]
    fn frame_number_digits_matches_the_last_frames_own_width() {
        assert_eq!(frame_number_digits(181), 3);
        assert_eq!(frame_number_digits(18001), 5);
        assert_eq!(frame_number_digits(1), 1);
        assert_eq!(frame_number_digits(0), 1);
    }

    #[test]
    fn frame_file_name_zero_pads_to_the_total_width() {
        assert_eq!(frame_file_name(1, 181), "frame_001.png");
        assert_eq!(frame_file_name(181, 181), "frame_181.png");
        assert_eq!(frame_file_name(7, 18001), "frame_00007.png");
    }

    #[test]
    fn a_step_outside_the_range_is_refused_with_the_range() {
        for step in [MIN_STEP_DEG, MAX_STEP_DEG, 1.0] {
            assert_eq!(check_step_deg(step), Ok(step));
        }
        let sentence =
            format!("The tilt step must be between {MIN_STEP_DEG} and {MAX_STEP_DEG} degrees.");
        assert_eq!(
            sentence,
            "The tilt step must be between 0.01 and 5 degrees."
        );
        for step in [0.009_999, 5.000_001, f64::NAN] {
            assert_eq!(check_step_deg(step), Err(sentence.clone()), "{step}");
        }
    }

    #[test]
    fn the_step_labels_name_the_bounds_of_the_rule() {
        let label = format!("Step (°, {MIN_STEP_DEG}-{MAX_STEP_DEG:.1})");
        assert_eq!(label, "Step (°, 0.01-5.0)");
        let path = "ui/components/tilt_step.slint";
        assert!(
            source(path)
                .literals()
                .iter()
                .any(|literal| literal.text == label),
            "{path} names {label}"
        );
        for dialog in [
            "ui/components/render_jobs/job_edit_dialog.slint",
            "ui/components/performance_graph/tilt_video_export_section.slint",
        ] {
            assert!(
                parts(dialog)
                    .iter()
                    .any(|part| part.code().contains("TiltStepField {")),
                "{dialog} takes its step label from {path}"
            );
        }
    }

    #[test]
    fn resolve_resolution_uses_the_preset_table_in_range() {
        assert_eq!(resolve_resolution(0, 999, 999), (128, 128));
        assert_eq!(resolve_resolution(8, 999, 999), (1920, 1080));
    }

    #[test]
    fn resolve_resolution_falls_back_to_clamped_custom_dimensions() {
        assert_eq!(
            resolve_resolution(CUSTOM_RESOLUTION_INDEX, 64, 20000),
            (128, 8192)
        );
        assert_eq!(resolve_resolution(-1, 500, 500), (500, 500));
    }

    /// libx264 refuses an odd width or height with `yuv420p`, so an odd custom size is rounded
    /// down to the next even one before it is rendered.
    #[test]
    fn resolve_resolution_rounds_an_odd_custom_dimension_down_to_even() {
        assert_eq!(resolve_resolution(-1, 501, 723), (500, 722));
        // An odd dimension right at the upper clamp bound must round down, not
        // overflow past `MAX_VIDEO_DIM` by rounding up instead.
        assert_eq!(resolve_resolution(-1, 8191, 8191), (8190, 8190));
    }

    #[test]
    fn resolve_fps_covers_all_three_pills_and_falls_back_to_30() {
        assert_eq!(resolve_fps(0), 24);
        assert_eq!(resolve_fps(1), 30);
        assert_eq!(resolve_fps(2), 60);
        assert_eq!(resolve_fps(99), 30);
    }

    #[test]
    fn resolve_max_bounces_covers_the_full_six_rung_ladder() {
        assert_eq!(resolve_max_bounces(0), 4);
        assert_eq!(resolve_max_bounces(1), 8);
        assert_eq!(resolve_max_bounces(2), 12);
        assert_eq!(resolve_max_bounces(3), 24);
        assert_eq!(resolve_max_bounces(4), 64);
        assert_eq!(resolve_max_bounces(5), 128);
    }

    /// The tilt-video dialog keeps no ladder of its own: every pill index resolves to the
    /// rung `BOUNCE_LADDER` holds, and an index off either end is limited to the nearest.
    #[test]
    fn resolve_max_bounces_reads_the_one_ladder() {
        use crate::settings::model::BOUNCE_LADDER;
        for (index, rung) in BOUNCE_LADDER.iter().enumerate() {
            let index = i32::try_from(index).expect("a small index");
            assert_eq!(resolve_max_bounces(index), *rung);
        }
        assert_eq!(resolve_max_bounces(-3), BOUNCE_LADDER[0]);
        assert_eq!(
            resolve_max_bounces(99),
            BOUNCE_LADDER[BOUNCE_LADDER.len() - 1]
        );
    }
}
