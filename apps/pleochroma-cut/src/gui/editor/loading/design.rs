//! Resolves a [`Design`] from a catalogue entry's full record, preferring an attached
//! self-contained `.psdd` design file.
//!
//! A real attached schedule comes next, and the angle-table placeholder reconstruction last.
//! The bare-`.asc` half (`design_from_asc_text`, [`LoadedDesign`]) lives in
//! `pleochroma_editor::loading`, shared with the web app.

use pleochroma::geometry::stone_metrics::ExternalProportions;
use pleochroma_cut_core::{
    Design,
    native::{
        CustomMaterialSnapshot, DesignLoadError, DesignMetadata, RiRangeChoice, design_from_str,
    },
};
use pleochroma_editor::loading::{
    LoadedDesign, default_preform_for_schedule, design_from_asc_text,
};
use pleochroma_vault::{
    local::{
        DesignFileKind, ReconstructError, ReconstructInput, ReconstructedSchedule,
        STAND_IN_REFRACTIVE_INDEX, design_attachment_position, reconstruct_asc_schedule_checked,
    },
    model::{entry::FullDiagramRecord, file::AttachedFile},
};
use tracing::warn;

/// Why [`design_from_attachment`] could not produce a design.
///
/// `concave` marks a failure of the concave (fantasy-cut) tiers a file carries. It
/// must never be answered with a fallback to the planar schedule or the angle
/// table: those drop the concave tiers, and the next Save would then destroy them
/// for good. The caller surfaces it as a load failure instead.
#[derive(Debug)]
pub(super) struct AttachmentError {
    /// A ready, human-readable message.
    pub message: String,
    /// Whether the cause is an unusable concave tier (no fallback is acceptable).
    pub concave: bool,
}

impl AttachmentError {
    pub(super) const fn plain(message: String) -> Self {
        Self {
            message,
            concave: false,
        }
    }
}

/// A catalogue design and the exact embedded material its native attachment supplied.
pub(in crate::gui::editor) struct AttachedDesign {
    pub(in crate::gui::editor) loaded: LoadedDesign,
    pub(in crate::gui::editor) custom_material: Option<CustomMaterialSnapshot>,
    pub(in crate::gui::editor) native_attachment: bool,
}

impl AttachedDesign {
    /// `loaded` for a source that carries no material snapshot (a bare `.asc`, a converted
    /// `.gem`/`.gcs`).
    pub(in crate::gui::editor) const fn without_snapshot(loaded: LoadedDesign) -> Self {
        Self {
            loaded,
            custom_material: None,
            native_attachment: false,
        }
    }
}

/// The parsers a library design is read with; a test puts others in their place.
#[derive(Clone, Copy)]
pub(super) struct Readers {
    native: fn(&str) -> Result<pleochroma_cut_core::native::LoadedDesign, DesignLoadError>,
    schedule: fn(&str, &str, Option<&str>) -> Result<LoadedDesign, String>,
    rebuild: fn(&ReconstructInput<'_>) -> Result<Option<ReconstructedSchedule>, ReconstructError>,
    gcs_range: fn(&[u8]) -> RiRangeChoice,
}

/// The parsers the app reads a library design with.
pub(super) const READERS: Readers = Readers {
    native: design_from_str,
    schedule: design_from_asc_text,
    rebuild: reconstruct_asc_schedule_checked,
    gcs_range: gcs_bytes_ri_range,
};

/// Runs `read` on the attachment `name`; a panic is that attachment's error.
fn guarded<T>(
    name: &str,
    read: impl FnOnce() -> Result<T, AttachmentError>,
) -> Result<T, AttachmentError> {
    crate::gui::background::guarded("converting an attached design file", read).unwrap_or_else(
        |text| {
            Err(AttachmentError::plain(format!(
                "'{name}': internal error: {text}"
            )))
        },
    )
}

/// The refractive-index range a `.gcs` file states in its `<info>` element, as the designer's own
/// statement ([`RiRangeChoice::Designer`]), or [`RiRangeChoice::Off`] when the bytes do not read as
/// a `.gcs` or state no range.
///
/// For the `.gcs` beside an `.asc`, which is not the file that opens: an `.asc` schedule has no
/// place for the range. A reader that panics states no range.
fn gcs_bytes_ri_range(bytes: &[u8]) -> RiRangeChoice {
    crate::gui::background::guarded("reading the RI range of a .gcs file", || {
        pleochroma_formats::gcs::parse_gcs_bytes(bytes).map_or(RiRangeChoice::Off, |design| {
            pleochroma_formats::gcs::gcs_ri_range_choice(&design)
        })
    })
    .unwrap_or(RiRangeChoice::Off)
}

/// The range the first `.gcs` attached to `full` states, or [`RiRangeChoice::Off`].
///
/// A library import of a `.gcs` attaches the converted `.asc` first and the original `.gcs` beside
/// it, and the `.asc` is what opens, so the range is looked for in the `.gcs` beside it.
fn attached_gcs_ri_range(full: &FullDiagramRecord, readers: &Readers) -> RiRangeChoice {
    full.attached_files
        .iter()
        .filter(|file| DesignFileKind::from_file_name(&file.name) == Some(DesignFileKind::Gcs))
        .map(|file| (readers.gcs_range)(&file.content))
        .find(|choice| *choice != RiRangeChoice::Off)
        .unwrap_or(RiRangeChoice::Off)
}

/// Reads the preferred native attachment, retaining the cause if it is unusable.
fn design_from_design_attachment(
    full: &FullDiagramRecord,
    readers: &Readers,
) -> Option<Result<AttachedDesign, AttachmentError>> {
    let names = full.attached_files.iter().map(|f| f.name.as_str());
    let attached =
        &full.attached_files[pleochroma_vault::local::native_design_attachment_position(names)?];
    Some(guarded(&attached.name, || {
        read_native(full, attached, readers)
    }))
}

/// The design of the native attachment `attached`, under the name of the schedule beside it.
fn read_native(
    full: &FullDiagramRecord,
    attached: &AttachedFile,
    readers: &Readers,
) -> Result<AttachedDesign, AttachmentError> {
    let text = std::str::from_utf8(&attached.content).map_err(|e| {
        AttachmentError::plain(format!("'{}' is not UTF-8 ({e})", attached.name))
    })?;
    let loaded = match (readers.native)(text) {
        Ok(loaded) => loaded,
        Err(e @ DesignLoadError::ConcaveTier { .. }) => {
            return Err(AttachmentError {
                message: format!(
                    "'{}': its concave tiers cannot be loaded, and the design was not opened \
                     so they are not lost on the next save: {e}",
                    attached.name
                ),
                concave: true,
            });
        }
        Err(e) => {
            return Err(AttachmentError::plain(format!(
                "'{}' could not be opened ({e})",
                attached.name
            )));
        }
    };
    let schedule =
        design_attachment_position(full.attached_files.iter().map(|f| f.name.as_str()))
            .map(|(position, kind)| (&full.attached_files[position], kind));
    let (asc_filename, original_asc_text) = match schedule {
        Some((file, DesignFileKind::Asc)) => (
            file.name.clone(),
            Some(pleochroma_formats::asc::decode_asc_bytes(&file.content).into_owned()),
        ),
        Some((file, _)) => (
            pleochroma_vault::local::converted_asc_file_name(&file.name),
            None,
        ),
        None => (
            pleochroma_vault::local::converted_asc_file_name(&attached.name),
            None,
        ),
    };
    Ok(AttachedDesign {
        loaded: LoadedDesign {
            used_placeholder: super::is_reconstructed(&loaded.design),
            design: loaded.design,
            // What the native loader set aside or repaired, as the reader's displayable notes.
            warnings: loaded.load_notes,
            asc_filename: Some(asc_filename),
            original_asc_text,
            // Kept so a Save from this design writes the file's own `[meta]` and
            // attachments back instead of dropping them.
            metadata: loaded.metadata,
            attachments: loaded.attachments,
        },
        custom_material: loaded.restorable_custom_material,
        native_attachment: true,
    })
}

/// Native attachments are authoritative. A corrupt file may supply a detached recovery via the
/// legacy schedule, while a rejected concave tier stops the load even when a schedule exists.
pub(super) fn design_from_attachment(
    full: &FullDiagramRecord,
    readers: &Readers,
) -> Option<Result<AttachedDesign, AttachmentError>> {
    match design_from_design_attachment(full, readers) {
        Some(Ok(native)) => Some(Ok(native)),
        Some(Err(error)) if error.concave => Some(Err(error)),
        Some(Err(native_error)) => match design_from_schedule_attachment(full, readers) {
            Some(Ok(mut recovered)) => {
                super::mark_recovered(&mut recovered.loaded.design, &native_error.message);
                Some(Ok(recovered))
            }
            Some(Err(schedule_error)) => Some(Err(AttachmentError::plain(format!(
                "{}. The cutting instructions beside it could not be read either ({})",
                native_error.message, schedule_error.message
            )))),
            None => Some(Err(native_error)),
        },
        None => design_from_schedule_attachment(full, readers),
    }
}

fn design_from_schedule_attachment(
    full: &FullDiagramRecord,
    readers: &Readers,
) -> Option<Result<AttachedDesign, AttachmentError>> {
    let (position, kind) =
        design_attachment_position(full.attached_files.iter().map(|f| f.name.as_str()))?;
    let attached = &full.attached_files[position];
    Some(guarded(&attached.name, || {
        read_schedule(full, attached, kind, readers)
    }))
}

/// Converts, parses and frosts the cutting instructions `attached`.
fn read_schedule(
    full: &FullDiagramRecord,
    attached: &AttachedFile,
    kind: DesignFileKind,
    readers: &Readers,
) -> Result<AttachedDesign, AttachmentError> {
    let named = |e: String| AttachmentError::plain(format!("'{}': {e}", attached.name));
    let file =
        pleochroma_vault::local::design_file_to_asc_text(&attached.name, kind, &attached.content)
            .map_err(|e| named(e.to_string()))?;
    if !file.warnings.is_empty() {
        warn!(
            "Attached '{}' on diagram #{} converted with notes: {:?}",
            attached.name, full.entry_id, file.warnings
        );
    }
    // `.asc` has no notation for frosting. The rows the library stored with the entry (what a
    // `.gcs` import or a saved design file recorded) win; a `.gcs` attachment that is read
    // here states its own.
    let frosting = if full.frosting.is_empty() {
        file.frosting
    } else {
        pleochroma_vault::model::frosting::StoredTierFrosting::to_gcs(&full.frosting)
    };
    let mut loaded = (readers.schedule)(
        &file.asc_file_name,
        &file.asc_text,
        full.lw_ratio.as_deref(),
    )
    .map_err(named)?;
    loaded.design.apply_imported_frosting(&frosting);
    carry_ri_range(&mut loaded, file.ri_range);
    Ok(AttachedDesign::without_snapshot(loaded))
}

/// Records the range a `.gcs` states: a schedule has no place for it, so it travels in the
/// design's `[meta]` (the choice "From File").
fn carry_ri_range(loaded: &mut LoadedDesign, range: RiRangeChoice) {
    if range != RiRangeChoice::Off {
        loaded.metadata.set_ri_range_choice(range);
    }
}

/// What a load toast appends for what the loader set aside or repaired, in the words the
/// browser and the phone use too.
pub(in crate::gui::editor) use pleochroma_cut_core::native::load_notes_suffix;

/// Returns the design without the editor's optional embedded material snapshot.
pub(in crate::gui::editor) fn design_from_full_record(
    full: &FullDiagramRecord,
) -> Result<LoadedDesign, String> {
    load_catalogue_design(full).map(|attachment| attachment.loaded)
}

/// The design of a library record: its attached file, else the angle table.
///
/// A damaged record does not make it panic: every parser runs under a guard.
///
/// # Errors
///
/// A sentence naming every reason when nothing of the record can be opened.
pub(in crate::gui::editor) fn load_catalogue_design(
    full: &FullDiagramRecord,
) -> Result<AttachedDesign, String> {
    load_with(full, &READERS)
}

/// [`load_catalogue_design`] with the parsers of `readers`.
fn load_with(full: &FullDiagramRecord, readers: &Readers) -> Result<AttachedDesign, String> {
    let recovery_error = match design_from_attachment(full, readers) {
        Some(Ok(mut attached)) => {
            let names = full.attached_files.iter().map(|f| f.name.as_str());
            let from_asc = !attached.native_attachment
                && matches!(
                    design_attachment_position(names),
                    Some((_, DesignFileKind::Asc))
                );
            if from_asc {
                let range = attached_gcs_ri_range(full, readers);
                carry_ri_range(&mut attached.loaded, range);
            }
            return Ok(attached);
        }
        Some(Err(error)) if error.concave => return Err(error.message),
        Some(Err(error)) => Some(error.message),
        None => None,
    };
    let file_error = recovery_error.as_deref();
    crate::gui::background::guarded("rebuilding a design from its angle table", || {
        reconstruct_catalogue_design(full, file_error, readers)
    })
    .unwrap_or_else(|text| {
        Err(unreadable_table(
            file_error,
            &format!("internal error: {text}"),
        ))
    })
    .map(AttachedDesign::without_snapshot)
}

/// Why nothing could be opened: the design file's error first, when there was one.
fn no_design(file_error: Option<&str>, alone: String, after_file: &str) -> String {
    file_error.map_or(alone, |error| {
        format!("{}. {after_file}", error.trim_end_matches('.'))
    })
}

/// [`no_design`] for an angle table that cannot be read because of `cause`.
fn unreadable_table(file_error: Option<&str>, cause: &str) -> String {
    no_design(
        file_error,
        format!("This design's angle table could not be read: {cause}"),
        &format!("This design's angle table could not be read either: {cause}"),
    )
}

fn reconstruct_catalogue_design(
    full: &FullDiagramRecord,
    recovery_error: Option<&str>,
    readers: &Readers,
) -> Result<LoadedDesign, String> {
    let rebuilt = (readers.rebuild)(&ReconstructInput {
        title: &full.title,
        refractive_index: full.refractive_index.as_deref(),
        fallback_refractive_index: STAND_IN_REFRACTIVE_INDEX,
        index_gear: full.index_gear.as_deref(),
        symmetry_order: full.symmetry_order.as_deref(),
        mirror: full.mirror_symmetry,
        angle_settings: &full.angle_settings,
    })
    .map_err(|e| unreadable_table(recovery_error, &e.to_string()))?
    .ok_or_else(|| {
        no_design(
            recovery_error,
            "This design has no cutting-instructions data to load.".to_owned(),
            "This design has no other cutting instructions.",
        )
    })?;
    if rebuilt.refractive_index_missing {
        warn!(
            "Diagram #{} has no refractive index; the loaded design carries {STAND_IN_REFRACTIVE_INDEX}.",
            full.entry_id
        );
    }
    let schedule = rebuilt.schedule;
    let preform = default_preform_for_schedule(&schedule, full.lw_ratio.as_deref());
    let mut design = Design::from_asc_schedule(preform, &schedule);
    if let Some(error) = recovery_error {
        super::mark_recovered(&mut design, error);
    }
    Ok(LoadedDesign {
        design,
        // A rebuilt angle table has no reader; the recovery notice rides on the design itself.
        warnings: Vec::new(),
        used_placeholder: true,
        asc_filename: None,
        original_asc_text: None,
        metadata: DesignMetadata::default(),
        attachments: Vec::new(),
    })
}

/// Builds Deep Solve's external verification targets from a catalogue entry's printed
/// proportion columns (see `solve_meet_points_verified` for why they are used). `volume`,
/// `lw_ratio`, `cw_ratio`, `pw_ratio` and `hw_ratio` map onto `ExternalProportions`' `vol_w3`,
/// `lw`, `cw`, `pw` and `hw`.
///
/// Returns `None` when none of the five columns holds a usable positive, finite number: with
/// nothing printed there is no signal to score against, so Deep Solve must be disabled (see
/// `super::view::deep_solve_hint`).
pub(in crate::gui::editor) fn external_proportions_from_full_record(
    full: &FullDiagramRecord,
) -> Option<ExternalProportions> {
    fn parse(value: Option<&String>) -> Option<f64> {
        value
            .map(String::as_str)?
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v: &f64| v.is_finite() && *v > 0.0)
    }
    let props = ExternalProportions {
        vol_w3: parse(full.volume.as_ref()),
        lw: parse(full.lw_ratio.as_ref()),
        cw: parse(full.cw_ratio.as_ref()),
        pw: parse(full.pw_ratio.as_ref()),
        hw: parse(full.hw_ratio.as_ref()),
    };
    (props.vol_w3.is_some()
        || props.lw.is_some()
        || props.cw.is_some()
        || props.pw.is_some()
        || props.hw.is_some())
    .then_some(props)
}

#[cfg(test)]
mod tests;
