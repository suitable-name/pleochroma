//! What a re-import does to the stored row of the same design. Each field of the row is settled
//! by three rules, in this order:
//!
//! 1. A field in the row's `hand_edits` keeps its stored value, the title included.
//! 2. Otherwise a value the fresh file has wins.
//! 3. Otherwise the fresh file has none: the stored value is dropped when the row's
//!    `file_fields` says the last imported file supplied it, and kept when it did not.

use crate::model::{
    detail::FacetingDiagramDetail,
    entry::{FacetingDiagramEntry, FullDiagramRecord},
    field_set::FieldSet,
    file::AttachedFile,
};

use super::{
    DesignFileKind, design_attachment_position, is_native_design_name, naming,
    native_design_attachment_position,
    same_design::{self, Proof, Sameness},
};

/// The attachment of `files` a stored entry opens from, if there is one.
///
/// A self-contained `.psdd` design file first, else the first
/// `.asc`, else the first `.gem`, else the first `.gcs`. Other attachments (PDFs, images)
/// are never a design.
#[must_use]
pub fn primary_design_attachment(files: &[AttachedFile]) -> Option<&AttachedFile> {
    let names = || files.iter().map(|file| file.name.as_str());
    native_design_attachment_position(names())
        .or_else(|| design_attachment_position(names()).map(|(position, _)| position))
        .and_then(|position| files.get(position))
}

/// Whether `file_name` names a design file: a `.psdd`, `.asc`, `.gem` or `.gcs`.
///
/// A re-import reads only these attachments of the stored row ([`holds_same_file`],
/// [`reconcile_import`]); a caller that loads the stored row for it can leave every other
/// attachment (PDFs, images) out of the record it passes.
#[must_use]
pub fn is_design_file_name(file_name: &str) -> bool {
    native_design_attachment_position([file_name]).is_some()
        || design_attachment_position([file_name]).is_some()
}

/// Whether the stored entry already holds every design file `detail` would store.
///
/// Each attachment that is a design file ([`is_design_file_name`]) is there under the same file
/// name with exactly the same bytes. No other attachment of `stored` is read.
///
/// A fresh parse with no design-file attachment is never the same file. A schedule imported with
/// its design file beside it has both, and both must match: an edited `.asc` next to an unchanged
/// `.psdd` is a different file.
#[must_use]
pub fn holds_same_file(detail: &FacetingDiagramDetail, stored: &FullDiagramRecord) -> bool {
    let mut fresh_designs = detail
        .attached_files
        .iter()
        .filter(|file| is_design_file_name(&file.name))
        .peekable();
    fresh_designs.peek().is_some()
        && fresh_designs.all(|fresh| {
            stored
                .attached_files
                .iter()
                .any(|file| file.name == fresh.name && file.content == fresh.content)
        })
}

/// Whether two file names are design files of one kind: both `.psdd`, or both `.asc`, `.gem` or
/// `.gcs` alike. Letter case of the extension does not matter.
fn same_design_file_kind(a: &str, b: &str) -> bool {
    let native = |name: &str| native_design_attachment_position([name]).is_some();
    if native(a) || native(b) {
        return native(a) && native(b);
    }
    matches!(
        (DesignFileKind::from_file_name(a), DesignFileKind::from_file_name(b)),
        (Some(x), Some(y)) if x == y
    )
}

/// Whether `stored` holds every design file `detail` would store, by kind and bytes: the file
/// NAME is not compared, because a row of a numbered family (`round (2).asc`) holds the bytes
/// of a file that arrives as `round.asc`. A fresh parse with no design file is never the same.
fn holds_same_bytes(detail: &FacetingDiagramDetail, stored: &FullDiagramRecord) -> bool {
    let mut fresh_designs = detail
        .attached_files
        .iter()
        .filter(|file| is_design_file_name(&file.name))
        .peekable();
    fresh_designs.peek().is_some()
        && fresh_designs.all(|fresh| {
            stored.attached_files.iter().any(|file| {
                same_design_file_kind(&file.name, &fresh.name) && file.content == fresh.content
            })
        })
}

/// What an import of a freshly parsed file does to the row stored under its url.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportTarget {
    /// No row has this file's url: it is stored as a new entry.
    Absent,
    /// A row has this url and already holds a design file with exactly these bytes: nothing is
    /// written.
    Identical,
    /// A row has this url and the file is a newer version of its design: the row is replaced,
    /// its fields settled by the three rules of this module.
    Replaced,
    /// A row has this url but the file is another design that happens to share the file name.
    /// Nothing was changed: the caller stores the file under a free numbered name
    /// ([`free_local_name`](super::free_local_name), [`ImportedAsc::renamed`](super::ImportedAsc::renamed))
    /// and reconciles it again.
    OtherDesign,
}

/// The fields of a fresh parse that hold a value.
///
/// These are the title (an entry always has one) and every field of the detail that
/// [`reconcile_import`] settles, when its text is not blank (a number, a flag or an image when
/// it is there).
///
/// An import takes this from the fresh parse BEFORE [`reconcile_import`] merges the stored row
/// into it, and gives it to `Database::save_design_with_extras`, which stores it as the row's
/// `file_fields` for the next re-import to read.
#[must_use]
pub fn supplied_fields(entry: &FacetingDiagramEntry, detail: &FacetingDiagramDetail) -> FieldSet {
    let mut set = FieldSet::EMPTY;
    set.insert_if(!entry.title.trim().is_empty(), FieldSet::TITLE);
    set.insert_if(!detail.page_url.trim().is_empty(), FieldSet::PAGE_URL);
    set.insert_if(
        detail.diagram_image_name.is_some() || detail.diagram_image_data.is_some(),
        FieldSet::DIAGRAM_IMAGE,
    );
    set.insert_if(detail.mirror_symmetry.is_some(), FieldSet::MIRROR_SYMMETRY);
    for (field, value) in text_fields(detail) {
        set.insert_if(has_text(value), field);
    }
    set
}

/// Whether `value` holds text other than white space.
fn has_text(value: Option<&str>) -> bool {
    value.is_some_and(|text| !text.trim().is_empty())
}

/// The text fields of `detail` that are settled one by one, each with its [`FieldSet`] bit and
/// its text. The same list as [`text_pairs`].
fn text_fields(detail: &FacetingDiagramDetail) -> [(FieldSet, Option<&str>); 19] {
    [
        (
            FieldSet::COMPETITION_DIAGRAM,
            detail.competition_diagram.as_deref(),
        ),
        (FieldSet::LW_RATIO, detail.lw_ratio.as_deref()),
        (
            FieldSet::REFRACTIVE_INDEX,
            detail.refractive_index.as_deref(),
        ),
        (FieldSet::INDEX_GEAR, detail.index_gear.as_deref()),
        (FieldSet::VOLUME, detail.volume.as_deref()),
        (FieldSet::FACETS_COUNT, detail.facets_count.as_deref()),
        (FieldSet::SHAPE, detail.shape.as_deref()),
        (FieldSet::DESIGNER_INFO, detail.designer_info.as_deref()),
        (FieldSet::HW_RATIO, detail.hw_ratio.as_deref()),
        (FieldSet::TW_RATIO, detail.tw_ratio.as_deref()),
        (FieldSet::UW_RATIO, detail.uw_ratio.as_deref()),
        (FieldSet::PW_RATIO, detail.pw_ratio.as_deref()),
        (FieldSet::CW_RATIO, detail.cw_ratio.as_deref()),
        (FieldSet::SYMMETRY_ORDER, detail.symmetry_order.as_deref()),
        (FieldSet::DESIGNER, detail.designer.as_deref()),
        (FieldSet::SOURCE_CITATION, detail.source_citation.as_deref()),
        (FieldSet::PDF_FILE, detail.pdf_file.as_deref()),
        (FieldSet::GEM_FILE, detail.gem_file.as_deref()),
        (FieldSet::SHAPE_CATEGORY, detail.shape_category.as_deref()),
    ]
}

/// Settles a fresh parse against the record already stored under its url.
///
/// - No stored row: [`ImportTarget::Absent`].
/// - The record holds exactly the design files of `fresh` and `skip_identical` is set:
///   [`ImportTarget::Identical`], everything untouched.
/// - Different bytes, and the file is not the stored design (see below):
///   [`ImportTarget::OtherDesign`], everything untouched.
/// - Otherwise [`ImportTarget::Replaced`]: `entry` and `fresh` are settled against the record
///   by the three rules of this module.
///
/// # Is it the same design?
///
/// Only asked when the bytes differ. Decided from the primary design file of each side
/// ([`primary_design_attachment`]), in this order:
///
/// 1. Both are `.psdd` files and both state a `[meta].id`: the same id is the same design,
///    different ids are two designs.
/// 2. The fresh file carries the `Pleochroma-Source-Entry-Id` footnote of the stored row: the same
///    design.
/// 3. The title the fresh file states and the title the stored file states (read from the stored
///    file, not from the row, which the owner may have renamed) are equal after trimming and
///    case folding AND the cut structure of the two schedules agrees (the gear and, per tier,
///    its side and index positions, in any order): the same design; different titles or a
///    different cut are two designs.
///
/// A file on either side that cannot be read counts as the same design.
///
/// # What is read of `existing`
///
/// Its metadata fields, its hand-edit and file-field sets, and its design-file attachments
/// ([`is_design_file_name`]). Its other attachments are never read, so the record may be loaded
/// without them.
pub fn reconcile_import(
    entry: &mut FacetingDiagramEntry,
    fresh: &mut FacetingDiagramDetail,
    existing: Option<&FullDiagramRecord>,
    skip_identical: bool,
) -> ImportTarget {
    let Some(existing) = existing else {
        return ImportTarget::Absent;
    };
    if holds_same_file(fresh, existing) {
        if skip_identical {
            return ImportTarget::Identical;
        }
    } else if same_design::sameness(&fresh.attached_files, existing) == Sameness::Different {
        return ImportTarget::OtherDesign;
    }
    settle_row(entry, fresh, existing);
    ImportTarget::Replaced
}

/// What an import may do to the rows of a name family.
#[derive(Debug, Clone, Copy, Default)]
pub struct SettleRules<'a> {
    /// A file the row already holds leaves the row alone.
    pub skip_identical: bool,
    /// Rows another file of the same import stands for: only a design file with the row's own
    /// `[meta].id` replaces them.
    pub by_id_only: &'a [i64],
}

/// What a fresh file may do with one row of its name family.
enum Claim {
    /// The row holds these design files already.
    SameFiles,
    /// The file is a version of the row's design.
    SameDesign,
    /// The row is not this file's.
    No,
}

/// The file name of a local `url`.
fn local_name(url: &str) -> &str {
    url.strip_prefix("local://").unwrap_or(url)
}

/// What the file `fresh`, named `fresh_name`, may do with `row`.
///
/// A row of another kind (another extension) needs proof: an unreadable stored file is no proof
/// for a name of another kind, and a schedule without a design file must not take the design
/// file of a row away (its preform and authored meets). A row in `by_id_only` takes only a
/// design file with its own `[meta].id`.
fn claims_row(
    fresh_name: &str,
    fresh: &FacetingDiagramDetail,
    row: &FullDiagramRecord,
    by_id_only: &[i64],
) -> Claim {
    if holds_same_bytes(fresh, row) {
        return Claim::SameFiles;
    }
    let other_kind = naming::other_extension(fresh_name, local_name(&row.url));
    let protected = by_id_only.contains(&row.entry_id);
    let claimed = match same_design::sameness(&fresh.attached_files, row) {
        Sameness::Same(proof) => {
            (!protected || proof == Proof::DesignId)
                && (!other_kind
                    || has_design_document(&fresh.attached_files)
                    || !has_design_document(&row.attached_files))
        }
        Sameness::Unknown => !other_kind && !protected,
        Sameness::Different => false,
    };
    if claimed {
        Claim::SameDesign
    } else {
        Claim::No
    }
}

/// Whether `files` hold a `.psdd`.
fn has_design_document(files: &[AttachedFile]) -> bool {
    files.iter().any(|file| is_native_design_name(&file.name))
}

/// Settles a fresh parse against the whole name family of its file name.
///
/// `family` holds the rows
/// of the name and of its numbered names in all four design kinds
/// (`Database::local_family_for_file_name`), in any order of the kinds.
///
/// - An empty family: [`ImportTarget::Absent`], no row.
/// - The candidates are the rows of the file's own kind in the order given, then the rows of
///   another kind in the order given. The first candidate that holds the same design files (same
///   kind and bytes, names aside): [`ImportTarget::Identical`] on that row, or
///   [`ImportTarget::Replaced`] when [`SettleRules::skip_identical`] is not set.
/// - Else the first candidate the file may claim as its design (the rules of
///   [`reconcile_import`]; a row of another kind only with proof, a row in
///   [`SettleRules::by_id_only`] only by its id): [`ImportTarget::Replaced`] on that row, `entry`
///   and `fresh` settled against it. A caller stores the file under the name of that row, so a
///   numbered row keeps its url.
/// - Else [`ImportTarget::OtherDesign`], no row: nothing was changed.
pub fn reconcile_import_among<'a>(
    entry: &mut FacetingDiagramEntry,
    fresh: &mut FacetingDiagramDetail,
    family: &'a [FullDiagramRecord],
    rules: &SettleRules<'_>,
) -> (ImportTarget, Option<&'a FullDiagramRecord>) {
    if family.is_empty() {
        return (ImportTarget::Absent, None);
    }
    let fresh_name = local_name(&entry.url).to_owned();
    let other =
        |row: &&FullDiagramRecord| naming::other_extension(&fresh_name, local_name(&row.url));
    let candidates = family
        .iter()
        .filter(|row| !other(row))
        .chain(family.iter().filter(&other));
    let mut same = None;
    for row in candidates {
        match claims_row(&fresh_name, fresh, row, rules.by_id_only) {
            Claim::SameFiles => {
                if rules.skip_identical {
                    return (ImportTarget::Identical, Some(row));
                }
                settle_row(entry, fresh, row);
                return (ImportTarget::Replaced, Some(row));
            }
            Claim::SameDesign => {
                same.get_or_insert(row);
            }
            Claim::No => {}
        }
    }
    if let Some(row) = same {
        settle_row(entry, fresh, row);
    }
    same.map_or((ImportTarget::OtherDesign, None), |row| {
        (ImportTarget::Replaced, Some(row))
    })
}

/// Settles `entry` and `fresh` against the row they replace: a hand-edited title stays.
fn settle_row(
    entry: &mut FacetingDiagramEntry,
    fresh: &mut FacetingDiagramDetail,
    existing: &FullDiagramRecord,
) {
    if existing.hand_edits.contains(FieldSet::TITLE) {
        entry.title.clone_from(&existing.title);
    }
    settle_detail(fresh, existing);
}

/// Settles the fields of the row being replaced into the fresh detail, by the three rules of
/// this module: a hand-edited field keeps its stored value, otherwise a value of the fresh file
/// wins, otherwise the stored value is dropped when the last file supplied it and kept when it
/// did not. A plain `.asc` import supplies no designer, source, competition, PDF, `.gem`, image,
/// `page_url` or shape-category field, so a stored value there stays unless the last file
/// supplied it. `angle_settings_table` and `attached_files` are never touched: those two are
/// the whole point of a re-import and always come from the fresh file.
fn settle_detail(fresh: &mut FacetingDiagramDetail, existing: &FullDiagramRecord) {
    let rules = Rules {
        hand_edits: existing.hand_edits,
        file_fields: existing.file_fields,
    };

    let supplied = !fresh.page_url.trim().is_empty();
    let mut page_url = supplied.then(|| std::mem::take(&mut fresh.page_url));
    let stored_page_url = (!existing.page_url.is_empty()).then_some(&existing.page_url);
    rules.settle(FieldSet::PAGE_URL, &mut page_url, stored_page_url, supplied);
    fresh.page_url = page_url.unwrap_or_default();

    // The image is one field: its name and its bytes come from the same side.
    let supplied = fresh.diagram_image_name.is_some() || fresh.diagram_image_data.is_some();
    match rules.pick(FieldSet::DIAGRAM_IMAGE, supplied) {
        Pick::Fresh => {}
        Pick::Stored => {
            fresh
                .diagram_image_name
                .clone_from(&existing.diagram_image_name);
            fresh
                .diagram_image_data
                .clone_from(&existing.diagram_image_data);
        }
        Pick::Dropped => {
            fresh.diagram_image_name = None;
            fresh.diagram_image_data = None;
        }
    }

    let supplied = fresh.mirror_symmetry.is_some();
    rules.settle(
        FieldSet::MIRROR_SYMMETRY,
        &mut fresh.mirror_symmetry,
        existing.mirror_symmetry.as_ref(),
        supplied,
    );

    for (field, value, stored) in text_pairs(fresh, existing) {
        let supplied = has_text(value.as_deref());
        rules.settle(field, value, stored, supplied);
    }
}

/// The two sets of the stored row that decide, with the order of the three rules.
struct Rules {
    hand_edits: FieldSet,
    file_fields: FieldSet,
}

/// Where the value of a field comes from after a re-import.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pick {
    /// The fresh file's value stays.
    Fresh,
    /// The stored row's value replaces it.
    Stored,
    /// The field is empty.
    Dropped,
}

impl Rules {
    /// The three rules for `field`; `supplied` says whether the fresh file has a value for it.
    const fn pick(&self, field: FieldSet, supplied: bool) -> Pick {
        if self.hand_edits.contains(field) {
            Pick::Stored
        } else if supplied {
            Pick::Fresh
        } else if self.file_fields.contains(field) {
            Pick::Dropped
        } else {
            Pick::Stored
        }
    }

    /// Settles one field: `value` is the fresh file's, `stored` the row's, `supplied` whether
    /// the fresh file has a value.
    fn settle<T: Clone>(
        &self,
        field: FieldSet,
        value: &mut Option<T>,
        stored: Option<&T>,
        supplied: bool,
    ) {
        match self.pick(field, supplied) {
            Pick::Fresh => {}
            Pick::Stored => *value = stored.cloned(),
            Pick::Dropped => *value = None,
        }
    }
}

/// Every text field of `fresh` that is settled one by one, with its [`FieldSet`] bit and the
/// stored row's value of it. The same list as [`text_fields`].
const fn text_pairs<'a>(
    fresh: &'a mut FacetingDiagramDetail,
    existing: &'a FullDiagramRecord,
) -> [(FieldSet, &'a mut Option<String>, Option<&'a String>); 19] {
    [
        (
            FieldSet::COMPETITION_DIAGRAM,
            &mut fresh.competition_diagram,
            existing.competition_diagram.as_ref(),
        ),
        (
            FieldSet::LW_RATIO,
            &mut fresh.lw_ratio,
            existing.lw_ratio.as_ref(),
        ),
        (
            FieldSet::REFRACTIVE_INDEX,
            &mut fresh.refractive_index,
            existing.refractive_index.as_ref(),
        ),
        (
            FieldSet::INDEX_GEAR,
            &mut fresh.index_gear,
            existing.index_gear.as_ref(),
        ),
        (
            FieldSet::VOLUME,
            &mut fresh.volume,
            existing.volume.as_ref(),
        ),
        (
            FieldSet::FACETS_COUNT,
            &mut fresh.facets_count,
            existing.facets_count.as_ref(),
        ),
        (FieldSet::SHAPE, &mut fresh.shape, existing.shape.as_ref()),
        (
            FieldSet::DESIGNER_INFO,
            &mut fresh.designer_info,
            existing.designer_info.as_ref(),
        ),
        (
            FieldSet::HW_RATIO,
            &mut fresh.hw_ratio,
            existing.hw_ratio.as_ref(),
        ),
        (
            FieldSet::TW_RATIO,
            &mut fresh.tw_ratio,
            existing.tw_ratio.as_ref(),
        ),
        (
            FieldSet::UW_RATIO,
            &mut fresh.uw_ratio,
            existing.uw_ratio.as_ref(),
        ),
        (
            FieldSet::PW_RATIO,
            &mut fresh.pw_ratio,
            existing.pw_ratio.as_ref(),
        ),
        (
            FieldSet::CW_RATIO,
            &mut fresh.cw_ratio,
            existing.cw_ratio.as_ref(),
        ),
        (
            FieldSet::SYMMETRY_ORDER,
            &mut fresh.symmetry_order,
            existing.symmetry_order.as_ref(),
        ),
        (
            FieldSet::DESIGNER,
            &mut fresh.designer,
            existing.designer.as_ref(),
        ),
        (
            FieldSet::SOURCE_CITATION,
            &mut fresh.source_citation,
            existing.source_citation.as_ref(),
        ),
        (
            FieldSet::PDF_FILE,
            &mut fresh.pdf_file,
            existing.pdf_file.as_ref(),
        ),
        (
            FieldSet::GEM_FILE,
            &mut fresh.gem_file,
            existing.gem_file.as_ref(),
        ),
        (
            FieldSet::SHAPE_CATEGORY,
            &mut fresh.shape_category,
            existing.shape_category.as_ref(),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, content: &[u8]) -> AttachedFile {
        AttachedFile {
            name: name.to_owned(),
            url: String::new(),
            content: content.to_vec(),
        }
    }

    fn fresh_with(files: Vec<AttachedFile>) -> FacetingDiagramDetail {
        FacetingDiagramDetail {
            attached_files: files,
            ..FacetingDiagramDetail::default()
        }
    }

    /// A stored record holding `files`, with the hand-entered fields a cutter types.
    fn stored_with(files: Vec<AttachedFile>) -> FullDiagramRecord {
        FullDiagramRecord {
            entry_id: 7,
            title: "Old".to_owned(),
            url: "local://a.asc".to_owned(),
            design_id: None,
            page_url: "https://example.org/a".to_owned(),
            diagram_image_name: Some("a.png".to_owned()),
            diagram_image_data: Some(vec![1, 2, 3]),
            competition_diagram: Some("Cup".to_owned()),
            lw_ratio: Some("1.5".to_owned()),
            refractive_index: Some("1.54".to_owned()),
            index_gear: Some("96".to_owned()),
            volume: Some("0.7".to_owned()),
            facets_count: Some("57".to_owned()),
            shape: Some("Oval".to_owned()),
            designer_info: Some("Ada; Journal".to_owned()),
            hw_ratio: None,
            tw_ratio: None,
            uw_ratio: None,
            pw_ratio: None,
            cw_ratio: None,
            symmetry_order: None,
            mirror_symmetry: Some(true),
            designer: Some("Ada".to_owned()),
            source_citation: None,
            pdf_file: Some("a.pdf".to_owned()),
            gem_file: None,
            shape_category: Some("Fancy".to_owned()),
            angle_settings: Vec::new(),
            attached_files: files,
            frosting: Vec::new(),
            hand_edits: FieldSet::EMPTY,
            file_fields: FieldSet::EMPTY,
        }
    }

    /// The order the docs of `design_file.rs` and `reimport.rs` state: `.psdd`, else the
    /// first `.asc`, else `.gem`, else `.gcs`.
    #[test]
    fn the_primary_attachment_prefers_a_design_file_then_asc_then_gem_then_gcs() {
        let files = vec![
            file("note.pdf", b"p"),
            file("a.gcs", b"c"),
            file("a.gem", b"g"),
            file("a.asc", b"s"),
            file("a.psdd", b"d"),
        ];
        assert_eq!(primary_design_attachment(&files).unwrap().name, "a.psdd");
        assert_eq!(
            primary_design_attachment(&files[..4]).unwrap().name,
            "a.asc"
        );
        assert_eq!(
            primary_design_attachment(&files[..3]).unwrap().name,
            "a.gem"
        );
        assert_eq!(
            primary_design_attachment(&files[..2]).unwrap().name,
            "a.gcs"
        );
        assert!(primary_design_attachment(&files[..1]).is_none());
        assert!(primary_design_attachment(&[]).is_none());
    }

    #[test]
    fn the_same_name_with_the_same_bytes_is_the_same_file_and_other_bytes_are_not() {
        let stored = stored_with(vec![file("a.asc", b"one"), file("a.psdd", b"two")]);
        assert!(holds_same_file(
            &fresh_with(vec![file("a.asc", b"one")]),
            &stored
        ));
        assert!(!holds_same_file(
            &fresh_with(vec![file("a.asc", b"changed")]),
            &stored
        ));
        assert!(!holds_same_file(
            &fresh_with(vec![file("b.asc", b"one")]),
            &stored
        ));
        assert!(!holds_same_file(&fresh_with(Vec::new()), &stored));
    }

    /// Every design file of the fresh parse must match, not one of them: an edited `.asc`
    /// beside an unchanged `.psdd` is not the same file.
    #[test]
    fn an_edited_schedule_beside_an_unchanged_design_file_is_not_the_same_file() {
        let stored = stored_with(vec![file("a.asc", b"one"), file("a.psdd", b"two")]);
        let both_same = fresh_with(vec![file("a.asc", b"one"), file("a.psdd", b"two")]);
        assert!(holds_same_file(&both_same, &stored));
        let schedule_edited = fresh_with(vec![file("a.asc", b"edited"), file("a.psdd", b"two")]);
        assert!(!holds_same_file(&schedule_edited, &stored));
        // A PDF or image is not a design file: only the design files decide.
        let with_pdf = fresh_with(vec![file("a.asc", b"one"), file("new.pdf", b"x")]);
        assert!(holds_same_file(&with_pdf, &stored));
    }

    /// A stored record loaded without its PDFs and images settles exactly as the whole one does.
    #[test]
    fn the_stored_rows_other_attachments_do_not_change_the_answer() {
        let full = stored_with(vec![
            file("a.asc", b"one"),
            file("a.psdd", b"two"),
            file("big.pdf", b"x"),
        ]);
        let mut slim = full.clone();
        slim.attached_files
            .retain(|attached| is_design_file_name(&attached.name));
        assert_eq!(slim.attached_files.len(), 2, "the PDF is left out");
        for files in [
            vec![file("a.asc", b"one")],
            vec![file("a.asc", b"changed")],
            vec![file("big.pdf", b"x")],
        ] {
            let fresh = fresh_with(files);
            assert_eq!(
                holds_same_file(&fresh, &full),
                holds_same_file(&fresh, &slim)
            );
        }
        assert!(is_design_file_name("A.PSDD") && is_design_file_name("b.Gem"));
        assert!(!is_design_file_name("big.pdf"));
    }

    #[test]
    fn a_fresh_value_wins_and_a_blank_one_keeps_the_stored_hand_entered_value() {
        let stored = stored_with(Vec::new());
        let mut fresh = FacetingDiagramDetail {
            shape: Some("Round".to_owned()),
            lw_ratio: Some("1".to_owned()),
            page_url: String::new(),
            ..FacetingDiagramDetail::default()
        };
        settle_detail(&mut fresh, &stored);
        assert_eq!(fresh.shape.as_deref(), Some("Round"), "fresh wins");
        assert_eq!(fresh.lw_ratio.as_deref(), Some("1"), "fresh wins");
        assert_eq!(fresh.volume.as_deref(), Some("0.7"));
        assert_eq!(fresh.designer_info.as_deref(), Some("Ada; Journal"));
        assert_eq!(fresh.designer.as_deref(), Some("Ada"));
        assert_eq!(fresh.competition_diagram.as_deref(), Some("Cup"));
        assert_eq!(fresh.page_url, "https://example.org/a");
        assert_eq!(fresh.diagram_image_name.as_deref(), Some("a.png"));
        assert_eq!(fresh.diagram_image_data.as_deref(), Some(&[1, 2, 3][..]));
        assert_eq!(fresh.mirror_symmetry, Some(true));
        assert_eq!(fresh.shape_category.as_deref(), Some("Fancy"));
        assert_eq!(fresh.pdf_file.as_deref(), Some("a.pdf"));
        assert!(fresh.attached_files.is_empty(), "attachments never carry");
    }
}
