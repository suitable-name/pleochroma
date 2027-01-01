//! The text of an exported schedule (`.asc` or `.gcs`): the format, the file name, the write to
//! the approved target and the sentence on how exactly the file keeps the meets.

use crate::publish::FinalTarget;
use pleochroma_cut_core::native::RiRangeChoice;
use pleochroma_editor::files::write_refusal;

/// Which file format "Export Edited .asc..." / "Export as Gem Cut Studio (.gcs)..."
/// writes the edited schedule in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gui::editor::native_io) enum ScheduleFormat {
    /// `.asc` cutting instructions (`pleochroma_formats::asc::to_asc_string`).
    Asc,
    /// Gem Cut Studio `.gcs` (`pleochroma_formats::gcs::to_gcs_string`), written from the
    /// published Gem Cut Studio 1.1 file description.
    Gcs,
}

impl ScheduleFormat {
    /// The format's file extension, without the dot.
    pub(in crate::gui::editor::native_io) const fn extension(self) -> &'static str {
        match self {
            Self::Asc => "asc",
            Self::Gcs => "gcs",
        }
    }
}

/// The file text `schedule` is written as in `format`.
///
/// `frosting` is the design's frosted tiers and facets (`Design::gcs_frosting_spec`): a `.gcs`
/// keeps them, a `.asc` has no notation for them and ignores the list. An empty list writes
/// the text a design without frosting always got.
///
/// `ri_range` is the design's RI range choice: a `.gcs` states a designer's range in its
/// `<info>` element, and writes nothing for Off or the Pleochroma estimate (an estimate is never
/// put into a file). A `.asc` has no place for a range and ignores it.
///
/// # Errors
///
/// A toast-ready message naming the format and the writer's error.
pub(in crate::gui::editor::native_io) fn schedule_file_text_with_frosting(
    schedule: &pleochroma_formats::asc::AscSchedule,
    format: ScheduleFormat,
    frosting: &[(usize, pleochroma_formats::gcs::GcsTierFrosting)],
    ri_range: RiRangeChoice,
) -> Result<String, String> {
    match format {
        ScheduleFormat::Asc => pleochroma_formats::asc::to_asc_string(schedule)
            .map_err(|e| write_refusal(".asc", &e)),
        ScheduleFormat::Gcs => {
            pleochroma_formats::gcs::to_gcs_string_with_ri_range(schedule, frosting, ri_range)
                .map_err(|e| write_refusal(".gcs", &e))
        }
    }
}

/// `file_name` with one final `.asc` (any case) replaced by `format`'s extension (`round.asc` ->
/// `round.gcs`); every other name gets the extension appended, so a dot in it is kept.
pub(in crate::gui::editor::native_io) fn file_name_for_format(
    file_name: &str,
    format: ScheduleFormat,
) -> String {
    let stem = file_name
        .len()
        .checked_sub(".asc".len())
        .and_then(|cut| file_name.split_at_checked(cut))
        .filter(|(_, end)| end.eq_ignore_ascii_case(".asc"))
        .map_or(file_name, |(stem, _)| stem);
    format!("{stem}.{}", format.extension())
}

/// The toast sentence on how exactly the written file keeps the schedule's meets: the file
/// text is read back with the format's own reader and compared with `schedule`. Starts with a
/// space, to follow the sentence before it. Solves two stones, so call it off the UI thread.
fn precision_note(
    schedule: &pleochroma_formats::asc::AscSchedule,
    text: &str,
    format: ScheduleFormat,
) -> String {
    let reopened = match format {
        ScheduleFormat::Asc => pleochroma_formats::asc::parse_asc(text).map_err(|e| e.to_string()),
        ScheduleFormat::Gcs => pleochroma_formats::gcs::parse_gcs(text)
            .map(|gcs| pleochroma_formats::gcs::gcs_to_asc_schedule(&gcs))
            .map_err(|e| e.to_string()),
    };
    match reopened.and_then(|reopened| {
        pleochroma_cut_core::meet_preservation::check_schedule_precision(schedule, &reopened)
            .map_err(|e| e.to_string())
    }) {
        Ok(facts) => format!(" {}", facts.summary()),
        Err(reason) => format!(
            " Meet precision is not certified: {}. Keep the native design for exact authoring.",
            reason.trim_end_matches('.')
        ),
    }
}

/// The worker half of a schedule export: writes `schedule` to the approved `target` and returns
/// the sentence on how exactly the written file keeps the meets.
pub(in crate::gui::editor::native_io) fn write_schedule_file(
    schedule: &pleochroma_formats::asc::AscSchedule,
    format: ScheduleFormat,
    frosting: &[(usize, pleochroma_formats::gcs::GcsTierFrosting)],
    ri_range: RiRangeChoice,
    target: &FinalTarget,
) -> Result<String, String> {
    let text = schedule_file_text_with_frosting(schedule, format, frosting, ri_range)?;
    target.write(text.as_bytes())?;
    Ok(precision_note(schedule, &text, format))
}
