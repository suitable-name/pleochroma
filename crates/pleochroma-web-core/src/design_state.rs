//! [`DesignState`]: the loaded design and what a save needs to write it back.
//!
//! That is everything the desktop would write -- its editor session, where it came from
//! ([`DesignSource`]), the `[meta]` table and attachments of a design file, the custom material
//! that file carries, and the file the design was opened from or last saved to ([`SavedFile`]).
//!
//! Plain data over `EditorSession`, no window and no DOM, so it is tested natively. The page's
//! `app::state::WebApp` holds one.

use crate::{document_material::CarriedMaterial, storage_keys};
use pleochroma_cut_core::native::{AttachmentBlob, CompatColorMemo, DesignMetadata};
pub use pleochroma_editor::raw_text::view::SavedKind;
use pleochroma_editor::{EditorSession, embedded_material::EmbeddedMaterial};
use pleochroma_vault::model::design_key::resolve_design_uuid;

/// The longest value, in characters, the dock's design-info text shows for one field.
const INFO_VALUE_CHARS: usize = 200;

/// The file a design was opened from or last saved to, as "Edit as Text"'s
/// "Compare With..." reads it.
///
/// It holds the file's name, which kind of file it is (which decides how the comparison reads
/// the text) and the file's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedFile {
    /// The file name the browser reported or the download was named (`round.psdd`,
    /// `round.asc`).
    pub name: String,
    /// The kind of file: a `.psdd` design file or bare `.asc` cutting instructions.
    pub kind: SavedKind,
    /// The file's text as it was opened or saved.
    pub text: String,
}

impl SavedFile {
    /// The saved file `name` of `kind`, with its `text`.
    #[must_use]
    pub fn new(kind: SavedKind, name: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            kind,
            text: text.into(),
        }
    }
}

/// Where the current design came from, for the status strip and the dock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesignSource {
    /// A New Design from the gallery; carries the template's card name.
    Template(String),
    /// A bare `.asc` file.
    Asc,
    /// A self-contained `.psdd` design file, no `.asc`.
    DesignFile,
    /// A `.gem` or `.gcs` design converted to `.asc`; carries `".gem"`/`".gcs"`.
    Converted(&'static str),
    /// Restored after a reload (this tab's `sessionStorage`) or after a restart (the
    /// `IndexedDB` autosave).
    Restored,
}

impl DesignSource {
    /// The short label the status strip and the dock show.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Template(name) => format!("New design: {name}"),
            Self::Asc => "Opened .asc".to_string(),
            Self::DesignFile => "Opened design file".to_string(),
            Self::Converted(ext) => format!("Converted from {ext}"),
            Self::Restored => "Restored from autosave".to_string(),
        }
    }
}

/// The name-based UUID name of a design file opened in the browser.
///
/// The name is `browser-file:<file name>#<sha256 of the text>`. Passed to
/// [`DesignState::with_design_uuid`] as the catalogue url, so reopening the unchanged file
/// finds its side data (its lighting) until a Save writes the id into the file.
#[must_use]
pub fn browser_file_url(name: &str, text: &str) -> String {
    format!(
        "browser-file:{name}#{}",
        storage_keys::sha256_hex(text.as_bytes())
    )
}

/// The loaded design and everything a save needs to write it back the way the
/// desktop would.
pub struct DesignState {
    /// The design, its undo/redo history, selection and dirty tracking.
    pub session: EditorSession,
    /// The design's `.asc` name (`round.asc`), `None` for a New design never saved.
    pub asc_filename: Option<String>,
    /// Where it came from.
    pub source: DesignSource,
    /// The custom materials this document holds under selection names of their own, kept as
    /// long as it is open: the opened file's, and those stored designs (variants) brought in.
    /// Empty when every material is a built-in or the library's.
    pub carried: Vec<CarriedMaterial>,
    /// The `[meta]` table a design file carried (empty for any other source, apart from the
    /// UUID [`Self::with_design_uuid`] assigns at open), written back on the next save with
    /// a fresh `modified_at`; unknown keys included.
    pub metadata: DesignMetadata,
    /// The attachments a design file carried: the bytes are kept as read and written back
    /// on the next save, and the loader makes every name writable.
    pub attachments: Vec<AttachmentBlob>,
    /// The `.psdd` design file or bare `.asc` file the design was opened from or last saved
    /// to ("Compare With... > Saved File on Disk" reads it); `None` for a design with no
    /// such file behind it yet -- a template, a converted or restored design, or one
    /// opened from the library. A bare Save .asc or Save to Library leaves it unchanged.
    pub saved_file: Option<SavedFile>,
    /// The legacy color triple of the design's color variant, solved once for the saves and
    /// autosaves of this document.
    pub compat_color: CompatColorMemo,
}

impl DesignState {
    /// A design with no file behind it yet.
    #[must_use]
    pub fn new(session: EditorSession, source: DesignSource) -> Self {
        Self {
            session,
            asc_filename: None,
            source,
            carried: Vec::new(),
            metadata: DesignMetadata::default(),
            attachments: Vec::new(),
            saved_file: None,
            compat_color: CompatColorMemo::default(),
        }
    }

    /// This design with its opening UUID settled by the desktop's rule
    /// ([`resolve_design_uuid`]).
    ///
    /// A valid stored id is kept exactly, a design with a `catalogue_url` (the library
    /// entry's url, or an opened file's [`browser_file_url`]) takes that url's name-based
    /// UUID, and anything else asks `fresh()` for a new one. The next Save writes the id
    /// into the file (`design_meta::stamped_for_save` keeps an id the design already has).
    #[must_use]
    pub fn with_design_uuid(
        mut self,
        catalogue_url: Option<&str>,
        fresh: impl FnOnce() -> String,
    ) -> Self {
        self.metadata.id = resolve_design_uuid(&self.metadata.id, catalogue_url, fresh);
        self
    }

    /// The saved file an opened design remembers: a picked or dropped `.psdd` design file
    /// ([`DesignSource::DesignFile`]) keeps the file's name and text as [`SavedKind::Design`],
    /// a bare `.asc` ([`DesignSource::Asc`]) as [`SavedKind::Asc`]; a template, converted or
    /// restored design (and a design opened from the library) remembers none.
    #[must_use]
    pub fn saved_file_for_opening(
        source: &DesignSource,
        name: &str,
        text: &str,
    ) -> Option<SavedFile> {
        match source {
            DesignSource::DesignFile => Some(SavedFile::new(SavedKind::Design, name, text)),
            DesignSource::Asc => Some(SavedFile::new(SavedKind::Asc, name, text)),
            DesignSource::Template(_) | DesignSource::Converted(_) | DesignSource::Restored => None,
        }
    }

    /// Remembers `file` as the design's saved file: the `.psdd` or `.asc` file a picked or
    /// dropped file was opened from ("Compare With..." reads it).
    pub fn remember_saved_file(&mut self, file: SavedFile) {
        self.saved_file = Some(file);
    }

    /// Remembers the design file `name` with the `text` File > Save Design just downloaded:
    /// "Compare With..."'s Saved File on Disk compares against it.
    pub fn remember_saved_design(&mut self, name: &str, text: &str) {
        self.saved_file = Some(SavedFile::new(SavedKind::Design, name, text));
    }

    /// The read-only "Design info" text for the dock: title, designer, source, notes,
    /// tags and licence, one line each for the fields that are set; empty when none is.
    #[must_use]
    pub fn info_text(&self) -> String {
        let meta = &self.metadata;
        let source = if meta.source_citation.is_empty() {
            &meta.source_url
        } else {
            &meta.source_citation
        };
        let tags = meta.tags.join(", ");
        [
            ("Title", meta.title.as_str()),
            ("Designer", meta.designer.as_str()),
            ("Source", source.as_str()),
            ("Notes", meta.notes.as_str()),
            ("Tags", tags.as_str()),
            ("License", meta.license.as_str()),
        ]
        .iter()
        .filter(|(_, value)| !value.is_empty())
        .map(|(label, value)| {
            if value.chars().count() > INFO_VALUE_CHARS {
                let head: String = value.chars().take(INFO_VALUE_CHARS).collect();
                format!("{label}: {head}...")
            } else {
                format!("{label}: {value}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
    }

    /// The design with its material under the name files state: what the keys of stored data
    /// about this stone (the cutting marks) are taken from.
    #[must_use]
    pub fn native_named_design(&self) -> pleochroma_cut_core::Design {
        let mut design = self.session.design.clone();
        if let Some(embedded) = self.embedded() {
            embedded.restore_native_name(&mut design);
        }
        design
    }

    /// The document's own material the open design is cut from, when it is cut from one.
    #[must_use]
    pub fn embedded(&self) -> Option<&EmbeddedMaterial> {
        self.embedded_named(self.session.design.material.name.as_deref())
    }

    /// The document's own material selected as `name`, for a design that is not the open one
    /// (a trial, a path, a variant).
    #[must_use]
    pub fn embedded_named(&self, name: Option<&str>) -> Option<&EmbeddedMaterial> {
        self.carried
            .iter()
            .map(|carried| &carried.embedded)
            .find(|embedded| Some(embedded.selection_name.as_str()) == name)
    }

    /// The name the status strip shows: the `.asc` name, else "Untitled design".
    #[must_use]
    pub fn display_name(&self) -> String {
        self.asc_filename
            .clone()
            .unwrap_or_else(|| "Untitled design".to_string())
    }

    /// The `.asc` name a save proposes (`pleochroma_editor::files::suggested_asc_file_name`).
    #[must_use]
    pub fn save_asc_name(&self) -> String {
        pleochroma_editor::files::suggested_asc_file_name(
            self.asc_filename.as_deref(),
            &self.session.design.meta.headers,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_editor::loading::{parse_new_design_form, parse_preform_form};

    /// An empty design with no carried material, built the way New Design builds one.
    fn design_state() -> DesignState {
        let preform = parse_preform_form(1, "1.50", "1.00", "1.50", 96).expect("preform");
        let spec = parse_new_design_form(96, preform, "8", true, 0).expect("spec");
        DesignState::new(
            EditorSession::from_template(spec, 0),
            DesignSource::Template("Empty".to_string()),
        )
    }

    #[test]
    fn the_saved_file_follows_open_and_save_design() {
        // One built the way `commit_opened` builds it for an opened `.psdd`: the file's
        // name and text kept, as a design file.
        let text = "format = \"pleochroma-design\"\n";
        let opened =
            DesignState::saved_file_for_opening(&DesignSource::DesignFile, "stone.psdd", text)
                .expect("an opened design file is the saved file");
        assert_eq!(opened.name, "stone.psdd");
        assert_eq!(opened.kind, SavedKind::Design);
        assert_eq!(opened.text, text);
        let mut state = design_state();
        assert!(
            state.saved_file.is_none(),
            "a design from a template has no saved file"
        );
        state.remember_saved_file(opened);
        let kept = state.saved_file.as_ref().expect("the opened file is kept");
        assert_eq!(
            (kept.name.as_str(), kept.kind, kept.text.as_str()),
            ("stone.psdd", SavedKind::Design, text)
        );

        // Save Design replaces it with the downloaded design file's name and text.
        state.remember_saved_design("round.psdd", "downloaded");
        let saved = state.saved_file.as_ref().expect("the saved design is kept");
        assert_eq!(
            (saved.name.as_str(), saved.kind, saved.text.as_str()),
            ("round.psdd", SavedKind::Design, "downloaded")
        );

        // A bare `.asc` remembers its own kind; a template, converted or restored design
        // remembers nothing.
        let asc = DesignState::saved_file_for_opening(&DesignSource::Asc, "round.asc", "g 96 0.0")
            .expect("an opened .asc is the saved file");
        assert_eq!(
            (asc.name.as_str(), asc.kind, asc.text.as_str()),
            ("round.asc", SavedKind::Asc, "g 96 0.0")
        );
        for source in [
            DesignSource::Template("Empty".to_string()),
            DesignSource::Converted(".gcs"),
            DesignSource::Restored,
        ] {
            assert!(
                DesignState::saved_file_for_opening(&source, "stone.psdd", text).is_none(),
                "{source:?} must remember no saved file"
            );
        }
    }

    const FILE_ID: &str = "0b9e6a4e-5f1d-4c7a-9a52-1e3f7d8c2b10";

    fn fresh_one() -> String {
        crate::design_meta::uuid_v4_from_bytes([1; 16])
    }

    fn fresh_other() -> String {
        crate::design_meta::uuid_v4_from_bytes([2; 16])
    }

    #[test]
    fn every_opened_design_has_a_uuid() {
        let asc_text = "g 96 0.0\n";
        let from_file = || {
            design_state().with_design_uuid(Some(&browser_file_url("round.asc", asc_text)), || {
                panic!("the file url decides the UUID")
            })
        };
        let first = from_file();
        assert!(
            pleochroma_formats::native::design::is_uuid(&first.metadata.id),
            "an .asc opened from disk has a UUID: {}",
            first.metadata.id
        );
        assert_eq!(
            first.metadata.id,
            from_file().metadata.id,
            "the same text and name give the same UUID"
        );
        let other_text = design_state()
            .with_design_uuid(Some(&browser_file_url("round.asc", "g 96 1.0\n")), || {
                panic!("the file url decides the UUID")
            });
        assert_ne!(
            first.metadata.id, other_text.metadata.id,
            "another text is another design"
        );

        let template = design_state().with_design_uuid(None, fresh_one);
        assert_eq!(template.metadata.id, fresh_one());
        let next = design_state().with_design_uuid(None, fresh_other);
        assert_ne!(
            template.metadata.id, next.metadata.id,
            "a template asks for a fresh UUID on every open"
        );

        let mut stored = design_state();
        stored.metadata.id = FILE_ID.to_string();
        let kept = stored.with_design_uuid(Some("local://round.asc"), || {
            panic!("a valid stored id decides the UUID")
        });
        assert_eq!(kept.metadata.id, FILE_ID);
        let upper = FILE_ID.to_ascii_uppercase();
        let mut stored_upper = design_state();
        stored_upper.metadata.id.clone_from(&upper);
        assert_eq!(
            stored_upper.with_design_uuid(None, fresh_one).metadata.id,
            upper,
            "a stored id is kept exactly as written"
        );
    }

    #[test]
    fn a_browser_file_url_names_the_content() {
        let one = browser_file_url("round.asc", "g 96 0.0\n");
        let again = browser_file_url("round.asc", "g 96 0.0\n");
        let other_text = browser_file_url("round.asc", "g 96 1.0\n");
        let other_name = browser_file_url("oval.asc", "g 96 0.0\n");
        assert_eq!(one, again, "the same name and text give the same url");
        assert_ne!(one, other_text, "two texts give two urls");
        assert_ne!(one, other_name, "two names give two urls");
        assert_eq!(
            one,
            format!(
                "browser-file:round.asc#{}",
                storage_keys::sha256_hex(b"g 96 0.0\n")
            )
        );
    }
}
