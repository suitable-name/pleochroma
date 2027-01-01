//! The library in a temporary folder, the design files and the synthetic rows of the tests.

use std::{fs, path::PathBuf, sync::Arc};

use pleochroma_vault::{
    local,
    model::{detail::FacetingDiagramDetail, entry::FacetingDiagramEntry},
};

use crate::{
    app_state::AppState,
    document::{asc_bytes, new_from_template, save_bytes},
    library::{EntryId, LibraryCard, LibraryHandle, LibraryQuery, LibraryState},
    platform::{AppDirs, PickedFile, Platform},
    platform_mock::{MockPlatform, unique_temp_dir},
};

/// A library in a temporary folder, removed when the fixture drops.
pub(in crate::library) struct Fixture {
    pub(super) root: PathBuf,
    pub(super) state: LibraryState,
    handle: Option<LibraryHandle>,
}

impl Fixture {
    pub(in crate::library) fn new() -> Self {
        let root = unique_temp_dir("library");
        let dirs = AppDirs {
            files: root.join("files"),
            cache: root.join("cache"),
        };
        let mut state = LibraryState::default();
        let handle = state.handle(&dirs).expect("the library opens");
        Self {
            root,
            state,
            handle: Some(handle),
        }
    }

    pub(in crate::library) fn h(&self) -> &LibraryHandle {
        self.handle.as_ref().expect("the handle is open")
    }

    /// The cached thumbnail files.
    pub(super) fn thumb_files(&self) -> Vec<PathBuf> {
        fs::read_dir(self.root.join("cache").join("thumbs")).map_or_else(
            |_| Vec::new(),
            |entries| entries.flatten().map(|entry| entry.path()).collect(),
        )
    }

    pub(in crate::library) fn all(&self) -> Vec<LibraryCard> {
        self.h()
            .search(&LibraryQuery::default(), 0, 5_000)
            .expect("searches")
            .0
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.handle = None;
        self.state.close();
        let _ = fs::remove_dir_all(&self.root);
    }
}

pub(in crate::library) fn picked(name: &str, bytes: &[u8]) -> PickedFile {
    PickedFile {
        display_name: name.to_owned(),
        bytes: bytes.to_vec(),
    }
}

/// The native design file and the `.asc` of template `index`, as the app saves them.
pub(in crate::library) fn template_files(index: usize) -> (PickedFile, PickedFile) {
    let mock = Arc::new(MockPlatform::default());
    let platform: Arc<dyn Platform> = mock;
    let mut state = AppState::new(platform);
    new_from_template(&mut state, index).expect("the template exists");
    let native = save_bytes(&mut state).expect("saves").file;
    let asc = asc_bytes(&state).expect("exports").file;
    (
        picked(&native.suggested_name, &native.bytes),
        picked(&asc.suggested_name, &asc.bytes),
    )
}

/// One synthetic row.
pub(super) struct Row<'a> {
    pub(super) title: &'a str,
    pub(super) shape: &'a str,
    pub(super) gear: u32,
    pub(super) ri: f64,
    pub(super) facets: &'a str,
    pub(super) designer: &'a str,
    pub(super) remote: bool,
}

impl<'a> Row<'a> {
    pub(super) const fn new(title: &'a str, shape: &'a str, gear: u32, ri: f64) -> Self {
        Self {
            title,
            shape,
            gear,
            ri,
            facets: "57",
            designer: "",
            remote: false,
        }
    }
}

pub(super) fn insert(handle: &LibraryHandle, row: &Row<'_>) -> EntryId {
    let database = handle.lock();
    let entry = FacetingDiagramEntry {
        title: row.title.to_owned(),
        url: if row.remote {
            format!("https://example.org/{}", row.title)
        } else {
            format!("local://{}.asc", row.title)
        },
        design_id: String::new(),
    };
    let detail = FacetingDiagramDetail {
        shape: Some(row.shape.to_owned()),
        index_gear: Some(row.gear.to_string()),
        refractive_index: Some(row.ri.to_string()),
        facets_count: Some(row.facets.to_owned()),
        designer_info: (!row.designer.is_empty()).then(|| row.designer.to_owned()),
        ..FacetingDiagramDetail::default()
    };
    let source = if row.remote {
        "facetdiagrams.org"
    } else {
        local::LOCAL_SOURCE_ID
    };
    database
        .save_design(&entry, &detail, source)
        .expect("the row saves")
}

/// Four rows: ids in insertion order.
pub(super) fn seed(handle: &LibraryHandle) -> [EntryId; 4] {
    let mut first = Row::new("Torbj\u{f6}rn Sphene", "Oval", 96, 1.9);
    first.facets = "55+6";
    first.designer = "Capps, Jerry; Lapidary Journal";
    let mut second = Row::new("Alpha Round", "Round", 64, 1.54);
    second.designer = "Smith, Ann";
    let third = Row::new("beta Round", "Round", 96, 1.76);
    let mut fourth = Row::new("Gamma Remote", "Round", 96, 1.54);
    fourth.remote = true;
    [
        insert(handle, &first),
        insert(handle, &second),
        insert(handle, &third),
        insert(handle, &fourth),
    ]
}

pub(super) fn ids(cards: &[LibraryCard]) -> Vec<EntryId> {
    cards.iter().map(|card| card.id).collect()
}

pub(super) fn query() -> LibraryQuery {
    LibraryQuery::default()
}

pub(super) fn found(fx: &Fixture, query: &LibraryQuery) -> (Vec<LibraryCard>, usize) {
    fx.h().search(query, 0, 100).expect("searches")
}

/// The native file of template 2 carrying template 1's `[meta].id`: the same design as
/// template 1's file under another title, so a save over its entry is an overwrite.
pub(super) fn second_title_same_design() -> (PickedFile, PickedFile) {
    let (native, _) = template_files(1);
    let (other, _) = template_files(2);
    let design_id = |bytes: &[u8]| {
        pleochroma_formats::native::design::parse(std::str::from_utf8(bytes).expect("UTF-8"))
            .expect("parses")
            .meta
            .id
    };
    let other = picked(
        &other.display_name,
        String::from_utf8(other.bytes.clone())
            .expect("a design file is UTF-8")
            .replace(&design_id(&other.bytes), &design_id(&native.bytes))
            .as_bytes(),
    );
    (native, other)
}

/// The native file of template `index` saved twice from one open design, the second time after an
/// edit of its header: both files name the same design (one `[meta]` id) and differ in their
/// bytes, and both carry the same file name.
pub(super) fn edited_pair(index: usize) -> (PickedFile, PickedFile) {
    let mock = Arc::new(MockPlatform::default());
    let platform: Arc<dyn Platform> = mock;
    let mut state = AppState::new(platform);
    new_from_template(&mut state, index).expect("the template exists");
    let first = save_bytes(&mut state).expect("saves").file;
    state
        .session
        .design
        .meta
        .headers
        .push("Edited after the first save".to_owned());
    let second = save_bytes(&mut state).expect("saves again").file;
    (
        picked(&first.suggested_name, &first.bytes),
        picked(&first.suggested_name, &second.bytes),
    )
}
