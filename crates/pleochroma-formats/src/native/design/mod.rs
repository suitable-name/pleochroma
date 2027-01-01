//! The self-contained `.psdd` design file (Pleochroma Suite Design Document) -- see
//! [`schema`] for the format, its tables and an example.
//!
//! [`parse`]/[`parse_verified`]/[`to_string`] are the codec, [`detect_kind`]/[`detect_kind_of_path`] tell
//! a design file from anything else, and [`is_design_path`]/[`design_path_for`] with
//! the `DESIGN_*` constants are the naming and media-type rules the apps share. Turning a
//! [`DesignFile`] into an editor design is `pleochroma-cut-core`'s `native` module.
//!
//! The plain-data types the vault and apps share are [`DesignMetadata`] (the `[meta]`
//! table) and [`AttachmentBlob`] (one `[[attachments]]` file with its bytes); the
//! stored-versus-recomputed field table is in [`schema`].

mod attachment;
mod base64;
mod codec;
mod effects_tables;
mod meta;
mod names;
mod numbers;
mod path;
mod schema;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_attachment_names;
#[cfg(test)]
mod tests_effects;
#[cfg(test)]
mod tests_file_edges;
#[cfg(test)]
mod tests_index_offset;
#[cfg(test)]
mod tests_leaves;
#[cfg(test)]
mod tests_meta;
#[cfg(test)]
mod tests_ri_range;
#[cfg(test)]
mod tests_table_numbers;

pub use attachment::{
    AttachmentBlob, AttachmentExtensions, AttachmentProblem, AttachmentRole, AttachmentTable,
    AttachmentsError, MAX_ATTACHMENT_BYTES, MAX_ATTACHMENT_MIME_BYTES, MAX_ATTACHMENT_NAME_BYTES,
    MAX_ATTACHMENTS, MAX_DESIGN_TEXT_BYTES, attachment_blobs, attachment_tables,
    mime_type_for_name, validate_attachments,
};
pub use codec::{
    DesignFileError, FileKind, check_header, detect_kind, detect_kind_of_head, parse,
    parse_structure, parse_verified, to_string, to_string_as_read, validate, validate_extras,
    validate_without_attachments,
};
pub use effects_tables::{InclusionEffectsTable, StructureEffectsTable};
pub use meta::{
    DesignMetadata, MAX_META_TAG_BYTES, MAX_META_TAGS, MAX_META_TEXT_BYTES, RiRangeChoice,
    is_iso8601_utc, is_uuid,
};
pub use names::{
    MAX_FILE_STEM_CHARS, extraction_safe_name, is_reserved_device_name, make_names_writable,
    portable_file_stem,
};
pub use path::{
    DESIGN_ACCEPT, DESIGN_EXTENSION, DESIGN_EXTENSION_DOTTED, DESIGN_FILE_DESCRIPTION,
    DESIGN_MIME_TYPE, DESIGN_READ_EXTENSIONS, design_path_for, design_path_for_sibling,
    detect_kind_of_path, is_design_path,
};
pub use schema::{
    CONCAVE_FRAME_V0, CONCAVE_FRAME_V1, CrystalAxisPlanTable, DESIGN_FORMAT, DESIGN_VERSION,
    DESIGN_VERSION_CONCAVE, DESIGN_VERSION_MEET_PICKS, DESIGN_VERSION_PLANES,
    DESIGN_VERSION_RELATIONS, DESIGN_VERSION_TARGET_KINDS, DesignFile, LEGACY_DESIGN_FORMAT,
    MAX_DESIGN_TIERS, RenderEffectsTable, ScheduleTable, is_design_format,
};
