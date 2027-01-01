//! The library's facts about a custom material for the trial key: its stored default Crystal Axis
//! and its optics stamp. One [`Catalogue`] belongs to one window.
//!
//! The stamp is a digest of the whole library row with its stored
//! Color Pattern and color zones, so a custom material edited in place under one name (another
//! refractive index, dispersion, color, pattern or zones) is another
//! key and its old scores are not read as the new one's. A design that names no material is
//! stamped with the refractive index it is scored at (the schedule's), so an edit of that index
//! is another key too.
//!
//! The axes baked into a custom material cannot show whether its default was "set" (a default of
//! tilt 0 reads like none), so the library row is the source
//! (`LibraryMaterial::default_orientation`). A
//! trial recorded under one default must not read as the figures of another, so the key names it
//! (`pleochroma_editor::trials::scored_key`).
//!
//! The catalogue keeps the rows it last read with the materials revision
//! (`Database::materials_revision`) they were read at, and a key reads that memory only. The
//! rows are read once when the catalogue is made, at the start of the window. After that the
//! Trials timer calls [`Catalogue::follow`], which asks for news on the vault desk, one question
//! at a time: when the window's list of custom materials is another one, or when another program
//! may have changed them. The question goes over the write queue and the shared handle, because
//! the revision counts that handle's writes and reads `PRAGMA data_version`, which never move on
//! a connection opened for one read; the queue also puts it behind a save asked for before.
//! Until the answer is there the old rows stand. The state is carried by the windows' hubs (no
//! `static`, no `thread_local!`).

use crate::{
    MainWindow,
    gui::{
        background::Lost,
        batch::stored_materials::row_stamp,
        optics::crystal_optics::library_material,
        vault_desk,
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{CrystalOrientation, MaterialSelection, StoneRenderEffects};
use pleochroma_editor::trials::scored_key;
use pleochroma_vault::{
    db::sqlite::{Database, MaterialsRevision},
    model::material::material_name_key,
};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

/// How long after a lost question the library is asked again.
const RETRY_AFTER_LOSS: Duration = Duration::from_secs(1);

/// What the library says about one custom material: its name, its stored default orientation
/// (if it has one) and the stamp of its row.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Known {
    name: String,
    orientation: Option<CrystalOrientation>,
    optics: String,
}

/// The custom materials as last read.
pub(super) type Defaults = Vec<Known>;

#[derive(Default)]
struct State {
    /// The materials revision `known` was read at.
    revision: Option<MaterialsRevision>,
    known: Defaults,
    /// How many times the rows were read from the library (the test of the cache).
    reads: u64,
    /// Whether a question is under way.
    asked: bool,
    /// The window's list of custom materials at the last question.
    last_list: Option<Arc<Vec<GemMaterial>>>,
    /// Whether another program may have changed the library since the last question.
    may_have_moved: bool,
    /// When the last question was lost.
    lost_at: Option<Instant>,
}

impl State {
    /// Whether the library is to be asked at `now`, with `list` as the window's list.
    fn is_due(&self, list: &Arc<Vec<GemMaterial>>, now: Instant) -> bool {
        if self.asked {
            return false;
        }
        self.last_list
            .as_ref()
            .is_none_or(|last| !Arc::ptr_eq(last, list))
            || self.may_have_moved
            || self
                .lost_at
                .is_some_and(|at| now.saturating_duration_since(at) >= RETRY_AFTER_LOSS)
    }
}

/// A window's view of the custom materials, shared by the hubs that build trial keys. Cloning
/// shares it.
#[derive(Clone, Default)]
pub(in crate::gui::editor) struct Catalogue {
    state: Rc<RefCell<State>>,
}

impl Catalogue {
    /// A catalogue of `db`'s custom materials, read now: made at the start of the window.
    pub(in crate::gui::editor) fn new(db: &Arc<Mutex<Database>>) -> Self {
        let catalogue = Self::default();
        let news = read_if_moved(&db.lock().unwrap_or_else(PoisonError::into_inner), None);
        catalogue.take(news);
        catalogue
    }

    /// The materials revision of the rows in memory. It does not touch the library.
    #[must_use]
    pub(in crate::gui::editor) fn held_revision(&self) -> Option<MaterialsRevision> {
        self.state.borrow().revision
    }

    /// Asks the library for news about the custom materials when the window's list of them is
    /// another one than at the last question, or another program may have changed them.
    pub(super) fn follow(&self, ui: &MainWindow, list: &Arc<Vec<GemMaterial>>, now: Instant) {
        if !self.state.borrow().is_due(list, now) {
            return;
        }
        let held = self.start_question(list);
        let state = Rc::downgrade(&self.state);
        vault_desk::write(
            ui,
            move |vault| vault.write(|db| read_if_moved(db, held)),
            move |_: &MainWindow, answer| {
                // The window may be gone, and its catalogue with it.
                if let Some(state) = state.upgrade() {
                    Self { state }.landed(answer);
                }
            },
        );
    }

    /// Notes that a question about `list` is under way; the revision to ask against.
    fn start_question(&self, list: &Arc<Vec<GemMaterial>>) -> Option<MaterialsRevision> {
        let mut state = self.state.borrow_mut();
        state.asked = true;
        state.last_list = Some(Arc::clone(list));
        state.may_have_moved = false;
        state.lost_at = None;
        state.revision
    }

    /// The answer of a question: it is over, also when it was lost; then the old rows stand
    /// and the question is due again a little later.
    fn landed(&self, answer: Result<Option<(MaterialsRevision, Defaults)>, Lost>) {
        self.state.borrow_mut().asked = false;
        if let Ok(news) = answer {
            self.take(news);
        } else {
            self.take(None);
            self.state.borrow_mut().lost_at = Some(Instant::now());
        }
    }

    /// Keeps the rows of `news`; `None` leaves the rows as they are.
    pub(super) fn take(&self, news: Option<(MaterialsRevision, Defaults)>) {
        let Some((revision, known)) = news else {
            return;
        };
        let mut state = self.state.borrow_mut();
        state.revision = Some(revision);
        state.known = known;
        state.reads += 1;
    }

    /// Another program may have changed the library: the next look asks it.
    #[cfg(any(test, not(feature = "ui-harness")))]
    pub(super) fn library_may_have_moved(&self) {
        self.state.borrow_mut().may_have_moved = true;
    }

    /// The stored default orientation of the custom material `selection` names: `None` for a
    /// built-in material, one with no stored default, or no name.
    #[cfg(test)]
    #[must_use]
    pub(super) fn orientation_of(
        &self,
        selection: &MaterialSelection,
    ) -> Option<CrystalOrientation> {
        self.facts(selection).0
    }

    /// The trial key of a design's material and effects, with the library's facts about a
    /// custom material (its stored default axis and its optics stamp) read once. `legacy_ri` is
    /// the schedule's refractive index (`design.meta.refractive_index`): a design that names no
    /// material is scored at it.
    #[must_use]
    pub(in crate::gui::editor) fn key_of(
        &self,
        selection: &MaterialSelection,
        effects: &StoneRenderEffects,
        legacy_ri: f64,
    ) -> String {
        let (orientation, optics) = self.facts(selection);
        // A built-in material keeps exactly the key it always had.
        scored_key(
            selection,
            effects,
            legacy_ri,
            orientation,
            optics.as_deref(),
        )
    }

    /// The stored default orientation and the optics stamp of the custom material `selection`
    /// names; `(None, None)` for a built-in material or no name.
    fn facts(&self, selection: &MaterialSelection) -> (Option<CrystalOrientation>, Option<String>) {
        let Some(name) = selection.name.as_deref() else {
            return (None, None);
        };
        let state = self.state.borrow();
        find(&state.known, name).map_or((None, None), |known| {
            (known.orientation, Some(known.optics.clone()))
        })
    }

    /// How many times the library's rows were read.
    #[cfg(test)]
    pub(super) fn reads(&self) -> u64 {
        self.state.borrow().reads
    }
}

/// The rows of `db` with the revision they were read at, unless `held` is still its revision
/// (or the read failed: the rows last read stand).
pub(super) fn read_if_moved(
    db: &Database,
    held: Option<MaterialsRevision>,
) -> Option<(MaterialsRevision, Defaults)> {
    let revision = db.materials_revision().ok()?;
    if held == Some(revision) {
        return None;
    }
    let (rows, patterns, zonings) = db
        .in_read_snapshot(|db| {
            Some((
                db.get_custom_materials().ok()?,
                db.all_material_patterns().ok()?,
                db.all_material_zonings().ok()?,
            ))
        })
        .ok()??;
    let patterns: BTreeMap<_, _> = patterns
        .iter()
        .map(|row| (material_name_key(&row.material_name), row))
        .collect();
    let zonings: BTreeMap<_, _> = zonings
        .iter()
        .map(|row| (material_name_key(&row.material_name), row))
        .collect();
    let known = rows
        .iter()
        .map(|row| {
            let key = material_name_key(&row.name);
            Known {
                name: row.name.clone(),
                orientation: library_material(row).default_orientation(),
                optics: row_stamp(
                    row,
                    patterns.get(&key).copied(),
                    zonings.get(&key).copied(),
                ),
            }
        })
        .collect();
    Some((revision, known))
}

/// The entry of `name` in `defaults` (case-insensitive, as the catalogue lookup is).
fn find<'a>(defaults: &'a Defaults, name: &str) -> Option<&'a Known> {
    defaults
        .iter()
        .find(|known| known.name.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests;
