//! What "Accept" hands to its store job and what the job stores.

use super::{AcceptError, AcceptWork, fitted_views, write_fit};
use crate::gui::{
    rough_colour::{
        accept_guard::{ConflictKind, StoredConflict},
        store::{cached_views, load_rough_colour},
        test_store::{cached_photo, save_colour},
        wizard::{
            brush::BrushMode,
            compare::fixtures::sample_fit,
            fitwork::FitOutput,
            state::LoadedColour,
            test_fixtures::{cube, image, one_zone},
            work::PreparedView,
        },
    },
    rough_plan::{StoredPlan, stored_plan_mesh_id},
    vault_desk::Vault,
};
use glam::DVec3;
use pleochroma::optics::zoning::ZoneShape;
use pleochroma_cut_core::rough_plan::{
    RoughModel,
    colour_fit::forward::ViewPrediction,
    import_mesh,
    photometry::flag,
    saved::fixtures,
    zoned_plan::RoughColour,
};
use pleochroma_vault::db::sqlite::Database;
use std::sync::{Arc, Mutex, PoisonError, atomic::AtomicBool};

/// A library with one saved plan of the cube, the vault over it, and the views of a window.
struct Bench {
    db: Arc<Mutex<Database>>,
    vault: Vault,
    plan: i64,
    mesh_id: u64,
    prepared: Vec<Option<Arc<PreparedView>>>,
}

impl Bench {
    fn new() -> Self {
        let mesh = cube();
        let (base, _) = import_mesh(mesh.vertices(), mesh.triangles()).expect("a hull");
        let text = fixtures::write(&RoughModel::new(base, Vec::new()), &[]);
        let db = Database::new(Some(":memory:")).expect("an in-memory library");
        let plan = db
            .save_rough_plan("Plan", 1, &text, "s", 1)
            .expect("a plan");
        let Ok(StoredPlan::Mesh(mesh_id)) = stored_plan_mesh_id(Some(&text)) else {
            panic!("the plan names its mesh");
        };
        let db = Arc::new(Mutex::new(db));
        let view = |index| PreparedView::from_cache(index, "view", image(4, 3));
        let mut third = view(2);
        third.paint([1.5, 1.5], 0.75, BrushMode::Exclude);
        Self {
            vault: Vault::for_test(Arc::clone(&db), None),
            db,
            plan,
            mesh_id,
            prepared: vec![
                Some(Arc::new(view(0))),
                Some(Arc::new(view(1))),
                Some(Arc::new(third)),
            ],
        }
    }

    fn library<R>(&self, read: impl FnOnce(&Database) -> R) -> R {
        read(&self.db.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// What a click would hand over for `output`.
    fn work(&self, output: FitOutput, loaded: Option<LoadedColour>) -> AcceptWork {
        let views = fitted_views(&self.prepared, &output.fit.chosen_fit().view_ids);
        AcceptWork {
            plan_id: self.plan,
            mesh_id: self.mesh_id,
            views,
            output: Arc::new(output),
            loaded,
            replacing: false,
        }
    }

    fn loaded(&self) -> LoadedColour {
        LoadedColour {
            revision: self.library(|db| db.colour_revision(self.plan).expect("a revision")),
            plan_saved: false,
        }
    }

    fn views_stored(&self) -> Vec<u32> {
        self.library(|db| cached_views(db, self.plan).expect("the views"))
    }
}

/// A restored fit of `views`: no render.
fn restored(views: Vec<usize>) -> FitOutput {
    let mut fit = sample_fit();
    fit.fits[0].view_ids = views;
    FitOutput::from_stored(one_zone(), fit)
}

fn rendered(views: Vec<usize>) -> FitOutput {
    let picture = image(4, 3);
    let n = picture.grid.width * picture.grid.height;
    let mut output = restored(views);
    output.predictions = vec![ViewPrediction {
        view: 0,
        grid: picture.grid,
        rgb: vec![[0.3; 3]; n],
        valid: vec![true; n],
    }];
    output
}

#[test]
fn accept_stores_the_fitted_views_with_all_their_masks() {
    let bench = Bench::new();
    let work = bench.work(rendered(vec![0, 2]), None);
    assert_eq!(work.views.len(), 2);
    for (shared, slot) in work.views.iter().zip([0, 2]) {
        let held = bench.prepared[slot].as_ref().expect("a view");
        assert!(Arc::ptr_eq(shared, held), "slot {slot}");
    }
    let stored = write_fit(&bench.vault, work, &AtomicBool::new(false));
    assert!(stored.is_ok(), "{stored:?}");
    assert_eq!(bench.views_stored(), [0, 2]);
    let photo = |view| {
        bench
            .library(|db| cached_photo(db, bench.plan, view))
            .expect("a cached view")
    };
    assert!(photo(2).mask.has(1, 1, flag::USER));
    assert_eq!(photo(0).mask.count(flag::USER), 0);
    let colour = bench
        .library(|db| load_rough_colour(db, bench.plan))
        .expect("read")
        .expect("stored");
    assert!(colour.created > 0);
}

#[test]
fn a_store_job_that_cannot_go_on_stores_nothing() {
    let bench = Bench::new();
    let revision = || bench.library(|db| db.colour_revision(bench.plan).expect("a revision"));
    let run = |work: AcceptWork, cancelled: bool| {
        let before = revision();
        let answer = write_fit(&bench.vault, work, &AtomicBool::new(cancelled));
        assert_eq!(revision(), before, "{answer:?}");
        answer
    };

    let answer = run(bench.work(rendered(vec![0, 2]), None), true);
    assert_eq!(answer, Err(AcceptError::Stopped("Cancelled.".to_owned())));

    let mut bad = rendered(vec![0, 2]);
    bad.zoned.zones[0].shape = ZoneShape::HalfSpace {
        normal: DVec3::ZERO,
        offset: 0.0,
    };
    let answer = run(bench.work(bad, None), false);
    assert!(
        matches!(&answer, Err(AcceptError::Stopped(text)) if text.starts_with("Could not store the color: ")),
        "{answer:?}"
    );

    let mut other = bench.work(rendered(vec![0, 2]), None);
    other.mesh_id += 1;
    let answer = run(other, false);
    assert_eq!(
        answer,
        Err(AcceptError::Stopped(
            "The saved plan was made for another rough than the one that was fitted, so the color was not stored."
                .to_owned()
        ))
    );

    let first = write_fit(
        &bench.vault,
        bench.work(rendered(vec![0, 2]), None),
        &AtomicBool::new(false),
    );
    assert!(first.is_ok(), "{first:?}");
    let answer = run(bench.work(rendered(vec![0, 2]), None), false);
    assert!(
        matches!(
            &answer,
            Err(AcceptError::Conflict(StoredConflict {
                kind: ConflictKind::NotLoaded,
                ..
            }))
        ),
        "{answer:?}"
    );
}

#[test]
fn a_restored_fit_keeps_the_views_the_window_does_not_hold() {
    for (output, kept) in [
        (restored(vec![0]), vec![0, 3]),
        (rendered(vec![0]), vec![0]),
    ] {
        let bench = Bench::new();
        let colour = RoughColour::new(one_zone(), &sample_fit(), 1).expect("a color");
        let picture = image(4, 3);
        bench.library(|db| save_colour(db, bench.plan, &colour, &[(0, &picture), (3, &picture)]));
        let work = bench.work(output, Some(bench.loaded()));
        let stored = write_fit(&bench.vault, work, &AtomicBool::new(false));
        assert!(stored.is_ok(), "{stored:?}");
        assert_eq!(bench.views_stored(), kept);
    }
}
