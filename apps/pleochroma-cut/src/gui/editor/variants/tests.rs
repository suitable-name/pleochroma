//! Tests of the Variants view that need no display. The fixtures are here.
//!
//! - [`forms`]: when a form may open;
//! - [`jobs`]: how an answer finds the window's state.
//! - [`library`]: the library calls on an in-memory database.
//! - [`opening`]: a variant as one undo step.
//! - [`operations`]: a page that started over, the branch and a design that moved.
//! - [`pictures`]: the picture cache and the lazy rows.
//!
//! The rows, forms and text comparison are tested in the editor crate.

mod forms;
mod jobs;
mod library;
mod opening;
mod operations;
mod pictures;

use super::{
    Deps, Page,
    pictures::{CAPACITY, Pictures},
    rows_model::RowsModel,
    store::{self, SaveRequest, VariantName},
};
use crate::{
    bridge::render_thread::RenderContext,
    gui::{
        background::Question,
        editor::state::EditorState,
        solid_preview::preview_state::{NullSink, SolidPreviewState},
    },
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    ConstraintTier, Design, History, MaterialSelection, PreformSpec, ScheduleMeta,
};
use pleochroma_editor::{EditorSession, variants::capture::design_text};
use pleochroma_vault::{db::sqlite::Database, model::design_variant::VariantSummary};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

const UUID_A: &str = "6f1c2b7e-0a1d-4c8e-9b21-3d5e7f9a1c4b";
const UUID_B: &str = "0f9e8d7c-6b5a-4938-8271-605f4e3d2c1b";

// --- fixtures ------------------------------------------------------------------------------

/// The standard round brilliant, named Diamond.
pub(super) fn round_brilliant() -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.material = MaterialSelection {
        name: Some("Diamond".to_string()),
        ..MaterialSelection::default()
    };
    design
}

/// [`round_brilliant`] with the crown mains steepened from 34.5 to 37 degrees.
pub(super) fn steeper_crown() -> Design {
    let mut design = round_brilliant();
    let main = design
        .tiers
        .iter_mut()
        .find(|tier| tier.name == "Crown Main")
        .expect("the standard round brilliant has a Crown Main tier");
    main.angle_deg = 37.0;
    design
}

/// [`steeper_crown`] that also differs in material, rough, girdle size and rough offset.
fn changed_everywhere() -> Design {
    let mut design = steeper_crown();
    design.material = MaterialSelection {
        name: Some("Ruby".to_string()),
        ..MaterialSelection::default()
    };
    design.preform = PreformSpec::block(2.2, 1.0, 2.0);
    design.girdle_diameter_mm = Some(7.0);
    design.preform_y_offset = 0.05;
    design
}

/// [`round_brilliant`] with the Crown Main at `crown_main` degrees and the Upper Girdle
/// following it (`Upper Girdle = Crown Main + 6.5`).
pub(super) fn linked_brilliant(crown_main: f64) -> Design {
    let mut design = round_brilliant();
    let relation = design
        .parse_relation("[Crown Main] + 6.5")
        .expect("the relation reads");
    let upper_girdle = design.tier_ids[3];
    design.tier_relations.insert(upper_girdle, relation);
    design.tiers[2].angle_deg = crown_main;
    design.tiers[3].angle_deg = crown_main + 6.5;
    design
}

/// A design with no scale-reference anchor at all: it cannot solve.
fn unsolvable_design() -> Design {
    let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers.push(ConstraintTier {
        angle_deg: 30.0,
        name: "A".to_string(),
        indices: vec![0.0, 24.0, 48.0, 72.0],
        constraint: MeetConstraint::MeetExisting,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    design
}

fn memory_db() -> Database {
    Database::new(Some(":memory:")).expect("in-memory database")
}

fn summary(
    id: i64,
    name: &str,
    created_at: i64,
    parent: Option<i64>,
    note: Option<&str>,
) -> VariantSummary {
    VariantSummary {
        variant_id: id,
        design_uuid: UUID_A.to_owned(),
        name: name.to_owned(),
        parent_variant_id: parent,
        created_at,
        note: note.map(str::to_owned),
    }
}

/// Saves `design` as a variant of `uuid`, with a typed name, and returns its id.
fn save(
    db: &Database,
    uuid: &str,
    name: &str,
    design: &Design,
    parent: Option<i64>,
    now: i64,
) -> i64 {
    let text = design_text(design).expect("the design can be written");
    store::save(
        db,
        &SaveRequest {
            uuid,
            name: VariantName::Typed(name),
            note: None,
            design_text: &text,
            picture_png: None,
            parent,
            now,
        },
    )
    .expect("the variant is saved")
    .id
}

pub(super) fn session_of(design: Design) -> EditorSession {
    EditorSession::with_history(design, History::new())
}

/// The window's shared state around `state`, with no window behind it.
fn deps_for_test(state: EditorState) -> Rc<Deps> {
    let pictures = Rc::new(Pictures::new(CAPACITY));
    Rc::new(Deps {
        state: Rc::new(RefCell::new(state)),
        render_ctx: Arc::new(Mutex::new(RenderContext::default())),
        preview_state: SolidPreviewState::new(Arc::new(NullSink)),
        solid_last_solved: Arc::new(Mutex::new(None)),
        page: RefCell::new(Page::default()),
        rows: Rc::new(RowsModel::new(Rc::clone(&pictures))),
        pictures,
        asked: Question::default(),
    })
}
