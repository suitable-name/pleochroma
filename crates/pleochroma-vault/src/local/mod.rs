//! Local import/export of the user's own design files, independent of any online source.
//!
//! Everything here only reads a file the user handed it directly. Nothing in this module
//! touches the network; see the crate doc for why that boundary is deliberate.
//!
//! # The key of a local design
//!
//! A local design's catalogue key is its file name: `local://<file_name>`. Content never enters
//! the key. An import settles what a file is against the row of its name with
//! [`reconcile_import`]: the same design again replaces the row (the owner's hand edits kept),
//! another design under a taken name is [`ImportTarget::OtherDesign`] and its caller stores it
//! under a free numbered name ([`free_local_name`], [`ImportedAsc::renamed`]). Names that differ
//! only in letter case or in the Unicode form of an accent are one name
//! (`Database::local_entry_id_for_file_name`).
//!
//! What stays as it is: a design imported again from a renamed file, or once as `.asc` and once
//! as `.psdd` under different names, gets a second row. Closing that needs an identity stored
//! with the row, which would change the urls and the derived ids of existing libraries.

use crate::model::{
    angle::AngleSetting, detail::FacetingDiagramDetail, entry::FacetingDiagramEntry,
    file::AttachedFile, frosting::StoredTierFrosting, preview::PreviewAxis,
    surface_finish::StoredSurfaceFinish,
};
use pleochroma_formats::{
    asc::{self, AscSchedule, AscTier},
    gcs::GcsTierFrosting,
};

mod design_file;
mod importer;
mod inclusion_effects;
mod measure;
mod naming;
mod native_design;
mod reimport;
#[cfg(test)]
mod reimport_tests;
mod same_design;
pub mod search;
mod surface_finish;

pub use design_file::{
    DesignFileKind, DesignFileText, converted_asc_file_name, design_attachment_position,
    design_file_to_asc_text,
};
pub use importer::{ImportFailure, ImportKind, ImportStage, ImportedBytes, import_bytes};
pub use inclusion_effects::{inclusion_effects_of, inclusion_effects_of_bytes};
pub use measure::{
    SolidMeasure, SolidSource, apply_measured_metadata, classify_shape_by_sides, fill_designer_info,
};
pub use naming::{file_name_key, free_local_name, numbered_name};
#[cfg(feature = "sqlite")]
pub use native_design::apply_imported_extras;
#[cfg(test)]
pub(crate) use native_design::tests::oriented_design_text;
pub use native_design::{
    apply_verified_design_file_meta, extras_of_bytes, import_native_design, is_native_design_name,
    native_design_attachment_position, preview_axis_of, preview_axis_of_bytes,
};
pub use reimport::{
    ImportTarget, holds_same_file, is_design_file_name, primary_design_attachment,
    reconcile_import, supplied_fields,
};
// Used only by the SQLite store's tests (`db::sqlite::tests::surface_finish`).
#[cfg(all(test, feature = "sqlite"))]
pub(crate) use surface_finish::tests::surface_design_text;
pub use surface_finish::{surface_finish_of, surface_finish_of_bytes};

/// `diagram_entries.source_id` every locally-imported `.asc` design is attributed to.
///
/// Distinguishes "the user's own file" from anything mirrored in from another
/// catalogue (see `db::sqlite`'s `source_id` column). Deliberately a plain string
/// literal: `source_id` is an open-ended column, and this crate must not grow a
/// dependency on whatever produces any other value for it.
pub const LOCAL_SOURCE_ID: &str = "local-import";

/// One design file (`.asc`, `.psdd`, or a converted `.gem`/`.gcs`), parsed and packaged for
/// storage with `db::sqlite::Database::save_design`.
pub struct ImportedAsc {
    /// Library entry metadata.
    pub entry: FacetingDiagramEntry,
    /// Full design detail.
    pub detail: FacetingDiagramDetail,
    /// The catalogue row this file's own text says it was derived from.
    ///
    /// Read from a [`SOURCE_ENTRY_FOOTNOTE_PREFIX`] footnote, so a re-import becomes a version
    /// of that row rather than a same-titled duplicate. `None` when there is no such footnote.
    /// The id is never guessed from a title or file name, and it is not checked here: the
    /// caller confirms the row still exists before recording it with
    /// `db::sqlite::Database::set_derived_from_entry_id`.
    pub derived_from_entry_id: Option<i64>,
    /// Row state that lives outside the entry and detail rows (tags, the ignored mark,
    /// the Rough Planner exclusion, the frosting). Empty for a plain `.asc`; a design
    /// (`.psdd`) file fills it from its `[meta]` table and its tiers, and a `.gcs`
    /// import fills the frosting ([`ImportedAsc::with_frosting`]). Written with
    /// [`apply_imported_extras`] once the row exists.
    pub extras: ImportedExtras,
}

/// The row state a design file's `[meta]` carries that is stored beside the entry and
/// detail rows rather than in them -- see [`ImportedAsc::extras`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImportedExtras {
    /// The design's tags, trimmed, de-duplicated and sorted.
    pub tags: Vec<String>,
    /// The owner marked the design ignored.
    pub ignored: bool,
    /// The design is excluded from the Rough Planner's candidate set.
    pub planner_excluded: bool,
    /// Which of the four render-state fields below the source file can state at all; see
    /// [`ExtrasStated`]. [`apply_imported_extras`] writes only the fields the source states.
    pub stated: ExtrasStated,
    /// The frosted tiers and facets the source file states, by tier position and facet slot
    /// (`.asc` has no notation for it): a `.gcs` file's, or a design file's own. Unlike the
    /// marks above, [`apply_imported_extras`] REPLACES the row's frosting with it when
    /// [`Self::stated`] covers it, so a re-import that states no frosting clears the old one.
    pub frosting: Vec<StoredTierFrosting>,
    /// The crystal axis the design file sets for its stone (`None` while its override is off).
    /// [`apply_imported_extras`] REPLACES the row's with it when [`Self::stated`] is
    /// [`ExtrasStated::Design`], like the frosting, so the cached-render fingerprints follow the
    /// file.
    pub preview_axis: Option<PreviewAxis>,
    /// The surface finish the design file states for its tiers and facet edges (empty while it
    /// states none). [`apply_imported_extras`] REPLACES the row's with it when [`Self::stated`] is
    /// [`ExtrasStated::Design`], like the frosting, so a library thumbnail follows the file.
    pub surface_finish: StoredSurfaceFinish,
    /// The text of the inclusion and play-of-color choice the design file states (`None` while it
    /// states neither). [`apply_imported_extras`] REPLACES the row's with it when
    /// [`Self::stated`] is [`ExtrasStated::Design`], like the surface finish, so a library
    /// thumbnail follows the file.
    pub inclusion_effects: Option<String>,
}

/// How much of a row's render state an import's source file can state.
///
/// A source that cannot state a field must not clear what the row already holds for it: a plain
/// `.asc` has no notation for frosting, the crystal axis, the surface finish or the inclusion
/// choice, so re-importing one over a row the editor saved leaves all four alone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum ExtrasStated {
    /// The source states none of the four (a plain `.asc`).
    #[default]
    Nothing,
    /// The source states the frosting only (a `.gcs` file).
    Frosting,
    /// The source is a design file: it states all four, an empty one meaning "none".
    Design,
}

impl ImportedAsc {
    /// This import with the frosting a converted `.gcs` file stated (`frosting` as
    /// `ConvertedDesign::frosting` / [`DesignFileText::frosting`] carry it) recorded in
    /// [`Self::extras`], so [`apply_imported_extras`] stores it with the row.
    #[must_use]
    pub fn with_frosting(mut self, frosting: &[(usize, GcsTierFrosting)]) -> Self {
        self.extras.frosting = StoredTierFrosting::from_gcs(frosting);
        self.extras.stated = self.extras.stated.max(ExtrasStated::Frosting);
        self
    }

    /// This import under another file name: the url becomes `local://<new_file_name>` and the
    /// attachments that carry the old name carry the new one. That is the attachment holding the
    /// original file and, for a converted `.gem` or `.gcs`, the generated `.asc` beside it (named
    /// after the new file as [`converted_asc_file_name`] names it); a `gem_file` naming the old
    /// file names the new one. Nothing else changes: the title, the angle table and the bytes stay.
    ///
    /// An import whose file is another design under a taken name ([`ImportTarget::OtherDesign`])
    /// is stored this way under the name [`free_local_name`] found.
    #[must_use]
    pub fn renamed(mut self, new_file_name: &str) -> Self {
        let old_file_name = self
            .entry
            .url
            .strip_prefix("local://")
            .unwrap_or(&self.entry.url)
            .to_owned();
        let converted = DesignFileKind::from_file_name(&old_file_name)
            .is_some_and(|kind| kind != DesignFileKind::Asc);
        let old_converted = converted_asc_file_name(&old_file_name);
        let new_converted = converted_asc_file_name(new_file_name);
        for file in &mut self.detail.attached_files {
            if file.name == old_file_name {
                new_file_name.clone_into(&mut file.name);
            } else if converted && file.name == old_converted {
                file.name.clone_from(&new_converted);
            }
        }
        if self.detail.gem_file.as_deref() == Some(old_file_name.as_str()) {
            self.detail.gem_file = Some(new_file_name.to_owned());
        }
        self.entry.url = format!("local://{new_file_name}");
        self
    }
}

/// The footnote-line prefix that records the catalogue row a `.asc` was derived from.
///
/// `gui::editor::native_io` writes it into a saved or exported `.asc`'s footnotes when the
/// design has a known catalogue row; [`parse_source_entry_footnote`] reads it back. It is a
/// plain `.asc` footnote (the `F` record of `pleochroma_formats::asc`) rather than a
/// design-file field, so it survives a bare "Export .asc" and needs no change to the native
/// design format.
pub const SOURCE_ENTRY_FOOTNOTE_PREFIX: &str = "Pleochroma-Source-Entry-Id: ";

/// Builds the one footnote line [`parse_source_entry_footnote`] reads back.
///
/// `gui::editor::native_io` pushes this into `Design::meta.footnotes`, replacing any earlier
/// stamp, before writing a `.asc` for a design with a known `entry_id`.
#[must_use]
pub fn format_source_entry_footnote(entry_id: i64) -> String {
    format!("{SOURCE_ENTRY_FOOTNOTE_PREFIX}{entry_id}")
}

/// The first [`SOURCE_ENTRY_FOOTNOTE_PREFIX`]-prefixed footnote in `footnotes`, parsed
/// back into the `diagram_entries.id` it names.
///
/// `None` when no such footnote is present, or its remainder doesn't parse as a plain
/// integer (a hand-edited or corrupted file, treated as "no recorded provenance"
/// rather than an error: there is nothing to import over this).
#[must_use]
pub fn parse_source_entry_footnote(footnotes: &[String]) -> Option<i64> {
    footnotes
        .iter()
        .find_map(|f| f.strip_prefix(SOURCE_ENTRY_FOOTNOTE_PREFIX))
        .and_then(|rest| rest.trim().parse().ok())
}

/// Parses one `.asc` file's `content` (text the caller already holds -- this function
/// does no file I/O of its own) into an [`ImportedAsc`] ready to save into the local
/// library.
///
/// The stored `.asc` attachment is the UTF-8 encoding of `content`. A caller that read the
/// file from disk should call [`import_asc_bytes`] instead, which keeps the file's original
/// bytes. A text-only caller, such as the editor saving a design it just wrote, has no
/// other bytes to keep.
///
/// `file_name` is used only for the title fallback and the synthetic URL/attachment name.
///
/// The synthetic `url` (`local://<file_name>`) is what `diagram_entries.url`'s `UNIQUE`
/// constraint dedupes against, so re-importing a file with the same name updates that
/// design in place, as a remote source's page URL does on a re-sync. [`reconcile_import`]
/// tells the same design from another one that only shares the name.
///
/// `design_file`, when the caller found a `<stem>.psdd` design file beside the `.asc` on
/// disk, is attached as a second [`AttachedFile`]. Without it an import loses every field
/// only the design file carries (authored meet constraints, preform, detached facets,
/// material and RI override). `gui::editor::loading::design_from_full_record` prefers the
/// attached design file when both attachments are present.
///
/// # Errors
///
/// Returns a human-readable message if `pleochroma_formats::asc::parse_asc` fails to parse
/// `content` (e.g. empty input, or a malformed required header field).
pub fn import_asc(
    file_name: &str,
    content: &str,
    design_file: Option<(&str, &[u8])>,
) -> Result<ImportedAsc, String> {
    build_import(file_name, content, content.as_bytes(), design_file).map(|(imported, _)| imported)
}

/// [`import_asc`] for a file's raw `bytes`: parses the text [`asc::decode_asc_bytes`]
/// reads out of them, but attaches the ORIGINAL `bytes` unchanged.
///
/// The decoding strips a UTF-8 byte-order mark, accepts Windows-1252, and reads a lone
/// carriage return as a line break.
///
/// Keeping the file as it came off disk makes a later export byte-for-byte. A Windows-1252
/// file (a legacy `0xB0` degree sign in a header, say) would otherwise come back as UTF-8
/// that `GemCad` renders as mojibake. Every reader of the attachment decodes it with
/// [`asc::decode_asc_bytes`], which accepts both the original bytes and the UTF-8 text that
/// [`import_asc`] stores.
///
/// # Errors
///
/// Exactly [`import_asc`]'s: the decoded text must parse as `.asc`.
pub fn import_asc_bytes(
    file_name: &str,
    bytes: &[u8],
    design_file: Option<(&str, &[u8])>,
) -> Result<ImportedAsc, String> {
    import_asc_bytes_noted(file_name, bytes, design_file).map(|(imported, _)| imported)
}

/// [`import_asc_bytes`], and the notes the `.asc` reader made while reading the file: the
/// lines it skipped and the records it saw twice (`AscSchedule::warnings`).
///
/// # Errors
///
/// Exactly [`import_asc`]'s.
fn import_asc_bytes_noted(
    file_name: &str,
    bytes: &[u8],
    design_file: Option<(&str, &[u8])>,
) -> Result<(ImportedAsc, Vec<String>), String> {
    let content = asc::decode_asc_bytes(bytes);
    build_import(file_name, &content, bytes, design_file)
}

/// The shared body of [`import_asc`]/[`import_asc_bytes`]: parses `content` and stores
/// `attachment` (the bytes the `.asc` attachment row keeps) beside the parsed metadata. The
/// second value is the reader's own warnings about the file.
fn build_import(
    file_name: &str,
    content: &str,
    attachment: &[u8],
    design_file: Option<(&str, &[u8])>,
) -> Result<(ImportedAsc, Vec<String>), String> {
    let schedule = asc::parse_asc(content).map_err(|e| e.to_string())?;

    let mut attached_files = vec![AttachedFile {
        name: file_name.to_string(),
        url: String::new(),
        content: attachment.to_vec(),
    }];
    if let Some((design_name, design_content)) = design_file {
        attached_files.push(AttachedFile {
            name: design_name.to_string(),
            url: String::new(),
            content: design_content.to_vec(),
        });
    }
    let imported = catalogue_rows(
        file_name,
        strip_asc_extension(file_name),
        &schedule,
        attached_files,
    );
    Ok((imported, schedule.warnings))
}

/// The entry and detail rows for a design whose cutting data is `schedule` and whose
/// stored files are `attached_files`: the title is the schedule's first non-blank
/// header, else `fallback_title`; the url is `local://<file_name>`.
fn catalogue_rows(
    file_name: &str,
    fallback_title: &str,
    schedule: &AscSchedule,
    attached_files: Vec<AttachedFile>,
) -> ImportedAsc {
    let title = schedule
        .headers
        .first()
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| fallback_title.to_string());

    let entry = FacetingDiagramEntry {
        title,
        url: format!("local://{file_name}"),
        design_id: String::new(),
    };
    let detail = FacetingDiagramDetail {
        angle_settings_table: angle_settings_from_tiers(&schedule.tiers),
        attached_files,
        refractive_index: Some(schedule.refractive_index.to_string()),
        index_gear: Some(schedule.gear_teeth_abs().to_string()),
        facets_count: Some(facets_count_text(&schedule.tiers)),
        symmetry_order: Some(schedule.symmetry_order.to_string()),
        mirror_symmetry: Some(schedule.mirror),
        ..FacetingDiagramDetail::default()
    };
    ImportedAsc {
        entry,
        detail,
        derived_from_entry_id: parse_source_entry_footnote(&schedule.footnotes),
        extras: ImportedExtras::default(),
    }
}

/// `file_name` without a trailing `.asc`, whatever its letter case; the whole name otherwise.
fn strip_asc_extension(file_name: &str) -> &str {
    file_name
        .len()
        .checked_sub(".asc".len())
        .filter(|&at| file_name.is_char_boundary(at))
        .filter(|&at| file_name[at..].eq_ignore_ascii_case(".asc"))
        .map_or(file_name, |at| &file_name[..at])
}

/// Whether `tier` is a girdle tier: it carries the exact 90.0 angle from the file, and any
/// other angle is a crown or pavilion tier.
#[expect(
    clippy::float_cmp,
    reason = "a girdle tier carries the exact 90.0 angle from the file"
)]
fn is_girdle_tier(tier: &AscTier) -> bool {
    tier.angle_deg.abs() == 90.0
}

/// The facet-count text a catalogue row stores for `tiers`: the main planes, a plus sign and
/// the girdle planes (`"57+16"`), or the bare main count for a design without girdle tiers.
///
/// A tier with no index counts as one plane, as [`AscSchedule::facet_plane_count`] counts it.
fn facets_count_text(tiers: &[AscTier]) -> String {
    let planes = |tier: &AscTier| tier.indices.len().max(1);
    let girdle: usize = tiers
        .iter()
        .filter(|tier| is_girdle_tier(tier))
        .map(planes)
        .sum();
    let main: usize = tiers
        .iter()
        .filter(|tier| !is_girdle_tier(tier))
        .map(planes)
        .sum();
    if girdle == 0 {
        main.to_string()
    } else {
        format!("{main}+{girdle}")
    }
}

/// The angle text a row stores for `tier`: the magnitude with a degree sign, and a minus sign
/// in front of a pavilion tier so the side survives the round trip through the table.
fn angle_text(tier: &AscTier) -> String {
    if tier.angle_deg < 0.0 && !is_girdle_tier(tier) {
        format!("-{}\u{b0}", tier.angle_deg.abs())
    } else {
        format!("{}\u{b0}", tier.angle_deg.abs())
    }
}

fn angle_settings_from_tiers(tiers: &[AscTier]) -> Vec<AngleSetting> {
    let mut g_count = 0usize;
    let mut c_count = 0usize;
    let mut p_count = 0usize;
    tiers
        .iter()
        .enumerate()
        .map(|(order_index, tier)| {
            let is_girdle = is_girdle_tier(tier);
            let is_culet = tier.is_culet();
            let is_table = tier.angle_deg == 0.0 && !is_culet;
            let is_crown = tier.angle_deg > 0.0;

            let facet = if tier.name.is_empty() {
                if is_girdle {
                    g_count += 1;
                    format!("G{g_count}")
                } else if is_table {
                    "Table".to_string()
                } else if is_crown {
                    c_count += 1;
                    format!("C{c_count}")
                } else if is_culet {
                    "Culet".to_string()
                } else {
                    p_count += 1;
                    format!("P{p_count}")
                }
            } else {
                let trimmed = tier.name.trim();
                let is_digits = !trimmed.is_empty() && trimmed.chars().all(|c| c.is_ascii_digit());
                let is_single_letter = trimmed.len() == 1
                    && trimmed
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_alphabetic());
                if is_girdle {
                    g_count += 1;
                    if trimmed.eq_ignore_ascii_case("g")
                        || trimmed.eq_ignore_ascii_case("girdle")
                        || is_digits
                    {
                        format!("G{g_count}")
                    } else {
                        tier.name.clone()
                    }
                } else if is_table {
                    "Table".to_string()
                } else if is_culet || trimmed.eq_ignore_ascii_case("culet") {
                    "Culet".to_string()
                } else if is_crown {
                    c_count += 1;
                    // A bare digit or letter is a position, not a name: both count the crown
                    // tiers in file order, so "1" and "A" cannot give the same label.
                    if is_single_letter || is_digits {
                        format!("C{c_count}")
                    } else {
                        tier.name.clone()
                    }
                } else {
                    // Pavilion
                    p_count += 1;
                    if is_digits {
                        format!("P{trimmed}")
                    } else {
                        tier.name.clone()
                    }
                }
            };

            AngleSetting {
                order_index: u32::try_from(order_index).expect("a design never has 2^32 tiers"),
                facet,
                angle: angle_text(tier),
                index: tier
                    .indices
                    .iter()
                    .map(f64::to_string)
                    .collect::<Vec<_>>()
                    .join(", "),
                notes: tier.notes.clone(),
                ..Default::default()
            }
        })
        .collect()
}

/// What [`reconstruct_asc_schedule_checked`] rebuilds a schedule from: the stored columns of
/// one design.
#[derive(Debug, Clone, Copy)]
pub struct ReconstructInput<'a> {
    /// The design's title, written as the schedule's first header.
    pub title: &'a str,
    /// The refractive index column, `None` when the row has none.
    pub refractive_index: Option<&'a str>,
    /// The index the schedule carries when the row has none. The caller picks it and tells
    /// the user: it must be finite and above 1, or the call is an error.
    pub fallback_refractive_index: f64,
    /// The gear-tooth count column.
    pub index_gear: Option<&'a str>,
    /// The symmetry-order column; a missing, unparsable or out-of-range value reads as `1`.
    pub symmetry_order: Option<&'a str>,
    /// The mirror-symmetry column; a missing value reads as `false`.
    pub mirror: Option<bool>,
    /// The angle-settings table.
    pub angle_settings: &'a [AngleSetting],
}

/// A schedule rebuilt by [`reconstruct_asc_schedule_checked`].
#[derive(Debug, Clone, PartialEq)]
pub struct ReconstructedSchedule {
    /// The schedule, marked with [`asc::mark_reconstructed`].
    pub schedule: AscSchedule,
    /// `true` when the row had no refractive index and the schedule carries the caller's
    /// fallback instead.
    pub refractive_index_missing: bool,
}

/// Rebuilds an [`AscSchedule`] from a saved design's angle-settings table, for a caller that
/// writes the result out or opens it: the schedule it returns always writes and parses back
/// through the `.asc` reader.
///
/// This is for exporting a design that has no original `.asc` attachment (for example one
/// whose schedule came from a scraped HTML table).
///
/// Mast distances are not recoverable from an angle/index table (only a real `.asc` file's
/// `a` records carry them; see the `pleochroma_formats::asc` module doc). Every tier's `mast`
/// is therefore `0.0`, and index-wheel metadata beyond the gear-tooth count is defaulted. The
/// schedule is always marked via [`asc::mark_reconstructed`], so it cannot pass for a verified,
/// hand-authored one.
///
/// Returns `Ok(None)` when `angle_settings` holds no flat row (nothing to export).
///
/// A missing refractive index takes [`ReconstructInput::fallback_refractive_index`] and is
/// reported in [`ReconstructedSchedule::refractive_index_missing`], so the caller can say so.
/// The symmetry order and mirror flag come from the row's columns. A pavilion tier's side is read
/// from the sign the import stored on its angle text. Index lists split on `,`, space and `;`,
/// and a run joined by `-` (scraped index wheels) is cut at the dashes; an index with a leading
/// `-` keeps its sign.
///
/// The gear-tooth count falls back to `96` (`GemCad`'s usual index wheel) without an error when
/// the text is missing or not a number. A count the `.asc` reader refuses (zero, or above
/// [`asc::AscParseError::MAX_GEAR_TEETH`]) is an error.
///
/// # Errors
///
/// Returns `Err` naming the offending tier (facet name and order index) if that tier's
/// `angle` text fails to parse, or naming the offending text if `refractive_index` is
/// present but is not a finite number above 1. Also an error when the fallback refractive index
/// is not a finite number above 1, and for a gear count of zero or beyond the reader's limit.
/// Never fails for a missing or unparsable `index_gear`, or for an individual index within a
/// tier's index-wheel text that fails to parse: that index is left out and named in the
/// schedule's `warnings`.
pub fn reconstruct_asc_schedule_checked(
    input: &ReconstructInput<'_>,
) -> Result<Option<ReconstructedSchedule>, String> {
    let ReconstructInput {
        title,
        refractive_index,
        fallback_refractive_index,
        index_gear,
        symmetry_order,
        mirror,
        angle_settings,
    } = *input;
    // A concave row (one that carries a tool) is not a flat facet: reading it as one
    // would invent a plane the stone does not have.
    let mut flat = angle_settings
        .iter()
        .filter(|a| a.tool.is_none())
        .peekable();
    if flat.peek().is_none() {
        return Ok(None);
    }
    if !valid_refractive_index(fallback_refractive_index) {
        return Err(format!(
            "the stand-in refractive index {fallback_refractive_index} is not a number above 1"
        ));
    }

    let mut tiers = Vec::with_capacity(angle_settings.len());
    let mut warnings = Vec::new();
    for a in flat {
        tiers.push(reconstructed_tier(a, &mut warnings)?);
    }

    let refractive_index_missing = refractive_index.is_none();
    let refractive_index = match refractive_index {
        None => fallback_refractive_index,
        Some(r) => {
            let value = r
                .trim()
                .parse::<f64>()
                .map_err(|_| format!("refractive index '{r}' is not a valid number"))?;
            if !valid_refractive_index(value) {
                return Err(format!(
                    "refractive index '{r}' is not a finite number above 1"
                ));
            }
            value
        }
    };

    // A missing/unparsable gear-tooth count is deliberately NOT an error here -- see this
    // function's doc comment -- but a parsed one the `.asc` reader refuses is.
    let gear_teeth = index_gear
        .and_then(|g| g.trim().parse::<i32>().ok())
        .unwrap_or(96);
    if gear_teeth == 0 || gear_teeth.unsigned_abs() > asc::AscParseError::MAX_GEAR_TEETH {
        return Err(format!(
            "gear tooth count {gear_teeth} is not between 1 and {}",
            asc::AscParseError::MAX_GEAR_TEETH
        ));
    }
    let symmetry_order = symmetry_order
        .and_then(|s| s.trim().parse::<u32>().ok())
        .filter(|order| (1..=asc::AscParseError::MAX_GEAR_TEETH).contains(order))
        .unwrap_or(1);

    let mut schedule = AscSchedule {
        gemcad_version: "5.0".to_string(),
        gear_teeth,
        gear_reference_angle: 0.0,
        symmetry_order,
        mirror: mirror.unwrap_or(false),
        refractive_index,
        headers: vec![title.to_string()],
        footnotes: Vec::new(),
        tiers,
        warnings,
        line_ending: asc::AscLineEnding::default(),
    };
    asc::mark_reconstructed(
        &mut schedule,
        "exported from a stored angle/index table, not an original .asc file -- mast \
         distances and index-wheel/symmetry metadata beyond the gear-tooth count were \
         not part of that table and are placeholders",
    );
    Ok(Some(ReconstructedSchedule {
        schedule,
        refractive_index_missing,
    }))
}

/// The `.asc` tier of one flat angle-settings row, with the sign of its angle settled.
///
/// Returns `Err` naming the tier when its angle text is not a number. An index the row holds
/// that is not a number goes to `warnings` instead.
fn reconstructed_tier(a: &AngleSetting, warnings: &mut Vec<String>) -> Result<AscTier, String> {
    let angle_deg = parse_angle_deg(&a.angle).ok_or_else(|| {
        format!(
            "tier '{}' (order index {}): angle '{}' is not a valid number",
            a.facet, a.order_index, a.angle
        )
    })?;
    // A zero angle is the table unless its sign says culet (see
    // `AscTier::angle_deg`); the scraped table marks a culet by its index or
    // facet text instead, so carry that onto the sign.
    let is_culet_row = a.index.trim().eq_ignore_ascii_case("culet")
        || a.facet.to_ascii_lowercase().contains("culet");
    let is_pavilion_row = a.facet.trim().to_ascii_uppercase().starts_with("PF")
        || (a.facet.trim().to_ascii_uppercase().starts_with('P')
            && a.facet
                .trim()
                .chars()
                .nth(1)
                .is_some_and(|c| c.is_ascii_digit()))
        || a.facet.to_ascii_lowercase().contains("pavilion");
    let angle_deg = if angle_deg == 0.0 && is_culet_row {
        -0.0
    } else if angle_deg > 0.0 && angle_deg < 90.0 && is_pavilion_row {
        -angle_deg
    } else {
        angle_deg
    };
    Ok(AscTier {
        angle_deg,
        mast: 0.0,
        name: a.facet.clone(),
        indices: parse_index_list(a, warnings),
        index_names: Vec::new(),
        notes: a.notes.clone(),
    })
}

/// The indices a row's index text names.
///
/// Entries are separated by `,`, a space or `;`. An entry that is a number keeps its sign, so
/// `-3` is the negative index. An entry that is not a number on its own and holds `-` between
/// digits is a scraped wheel run (`96-08-16`) and is cut at each `-`; a leading `-` of such an
/// entry is the sign of its first index. An entry of dashes alone is a separator. Anything else
/// that is not a finite number is left out and named in `warnings`.
fn parse_index_list(a: &AngleSetting, warnings: &mut Vec<String>) -> Vec<f64> {
    let mut indices = Vec::new();
    let mut note_unreadable = |text: &str| {
        warnings.push(format!(
            "tier '{}' (order index {}): index '{text}' is not a number and was left out",
            a.facet, a.order_index
        ));
    };
    let entries = a.index.split([',', ' ', ';']).map(str::trim);
    for entry in entries.filter(|s| !s.is_empty()) {
        if let Ok(value) = entry.parse::<f64>() {
            if value.is_finite() {
                indices.push(value);
            } else {
                note_unreadable(entry);
            }
            continue;
        }
        let (negative, body) = entry
            .strip_prefix('-')
            .map_or((false, entry), |rest| (true, rest));
        for (position, part) in body.split('-').filter(|p| !p.is_empty()).enumerate() {
            match part.parse::<f64>() {
                Ok(value) if value.is_finite() => {
                    indices.push(if negative && position == 0 {
                        -value
                    } else {
                        value
                    });
                }
                _ => note_unreadable(part),
            }
        }
    }
    indices
}

/// Whether `value` is a refractive index the `.asc` reader accepts: finite and above 1.
fn valid_refractive_index(value: f64) -> bool {
    value.is_finite() && value > 1.0
}

fn parse_angle_deg(angle: &str) -> Option<f64> {
    angle.trim().trim_end_matches('\u{b0}').trim().parse().ok()
}

#[cfg(test)]
mod tests;
