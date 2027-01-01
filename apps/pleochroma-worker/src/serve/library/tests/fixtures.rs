//! Shared test fixtures for `serve::library`'s tests: a populated throwaway database
//! every topic file in this folder seeds its assertions against.

use crate::test_support::temp::TempDir;
use pleochroma_vault::{
    db::sqlite::Database,
    model::{detail::FacetingDiagramDetail, entry::FacetingDiagramEntry, file::AttachedFile},
};
use std::path::{Path, PathBuf};

/// The path of a throwaway library file inside a temp folder that goes with it: the folder (and
/// the file, its WAL and its shared-memory file) is removed when this drops.
///
/// It derefs to the path of the file, which does not exist until a test creates it.
pub(super) struct TempLibrary {
    path: PathBuf,
    _dir: TempDir,
}

impl std::ops::Deref for TempLibrary {
    type Target = PathBuf;

    fn deref(&self) -> &PathBuf {
        &self.path
    }
}

impl AsRef<Path> for TempLibrary {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

/// A library path in a fresh temp folder, labelled `label`; nothing is created at it.
pub(super) fn fresh_library_path(label: &str) -> TempLibrary {
    let dir = TempDir::new(label);
    TempLibrary {
        path: dir.join("library.sqlite"),
        _dir: dir,
    }
}

/// Builds a fresh, populated temp database (read-write) and returns the path;
/// callers reopen it `Database::open_read_only`. Tests never touch
/// `facet_diagrams.sqlite`, only their own throwaway temp files.
pub(super) fn populated_temp_db() -> TempLibrary {
    let path = fresh_library_path("library-populated");
    let path_str = path.to_str().unwrap();
    let db = Database::new(Some(path_str)).unwrap();

    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Round Brilliant".to_string(),
                url: "https://example.test/diagram/1".to_string(),
                design_id: "RB-1".to_string(),
            },
            "facetdiagrams.org",
        )
        .unwrap();

    let mut detail = FacetingDiagramDetail {
        page_url: "https://example.test/diagram/1".to_string(),
        shape: Some("Round".to_string()),
        refractive_index: Some("2.417".to_string()),
        attached_files: vec![AttachedFile {
            name: "schedule.pdf".to_string(),
            url: "https://example.test/schedule.pdf".to_string(),
            content: vec![1, 2, 3, 4, 5],
        }],
        ..Default::default()
    };
    detail.angle_settings_table = vec![pleochroma_vault::model::angle::AngleSetting {
        order_index: 0,
        facet: "P1".to_string(),
        angle: "41.0".to_string(),
        index: "96".to_string(),
        notes: String::new(),
        ..Default::default()
    }];
    db.save_diagram_detail(&detail, entry_id).unwrap();

    path
}
