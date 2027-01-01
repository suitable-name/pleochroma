use super::*;
use crate::gui::{
    editor::{
        callbacks::test_window::{TestWindow, round_brilliant},
        native_io,
        state::EmbeddedMaterial,
    },
    rough_colour::{
        store::{
            adopt_fixtures::{request as adopt_request, rows},
            stage_adoption,
        },
        test_store::{adopt_stone, watermelon},
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{PreformSpec, native::CustomMaterialSnapshot};
use pleochroma_cut_ui_units::on_ui_thread;
use std::cell::Cell;

/// The name the fixtures of the adoption give their material.
const MELON: &str = "Melon - Round color";
const GLASS: &str = "Glass (from design file)";

/// Puts a stone for `entry_id` where it waits for its design to land, for the tests of the
/// loads.
pub(in super::super) fn hold_pending(entry_id: i64) {
    PENDING.set(Some(request(entry_id, None)));
}

fn request(entry_id: i64, preform: Option<PreformSpec>) -> PlannedStoneRequest {
    PlannedStoneRequest {
        stone: PlannedStone {
            entry_id,
            title: "Oval".to_owned(),
            preform,
            girdle_mm: 6.5,
            orientation: None,
            axis_plan: None,
            result_number: 3,
            stone_number: 1,
        },
        material: None,
        use_color: false,
        design_revision: Some(5),
        results_current: None,
    }
}

fn vault() -> Database {
    Database::new(Some(":memory:")).expect("an in-memory vault")
}

fn staged_in(db: &Database, width_mm: f64) -> StagedAdoption {
    let rough = watermelon();
    let host = GemMaterial::diamond();
    stage_adoption(db, &adopt_request(&rough, &host, width_mm)).expect("stages")
}

fn pending_entry() -> Option<i64> {
    PENDING.with(|cell| cell.as_ref().map(|request| request.stone.entry_id))
}

fn selecting_entry() -> Option<i64> {
    SELECTING.with(|cell| cell.as_ref().map(|request| request.stone.entry_id))
}

fn bench_of(window: &TestWindow) -> Bench {
    Bench {
        state: Rc::clone(&window.state),
        render_ctx: Arc::clone(&window.render_ctx),
        preview_state: Arc::clone(&window.preview_state),
        solid_last_solved: Arc::clone(&window.solid_last_solved),
    }
}

#[test]
fn the_answer_of_the_write_decides_what_happens_to_the_stone() {
    let full = || Some("Disk full.".to_owned());
    let rows = [
        (full(), true, true, None, AfterWrite::Tell("Disk full.".to_owned())),
        (
            full(),
            false,
            false,
            Some(RESULTS_CHANGED),
            AfterWrite::Tell("Disk full.".to_owned()),
        ),
        (
            None,
            false,
            true,
            None,
            AfterWrite::TakeBack(BUSY_EDIT_TEXT.to_owned()),
        ),
        (
            None,
            true,
            false,
            None,
            AfterWrite::TakeBack(DESIGN_MOVED.to_owned()),
        ),
        (
            None,
            true,
            false,
            Some(RESULTS_CHANGED),
            AfterWrite::TakeBack(DESIGN_MOVED.to_owned()),
        ),
        (
            None,
            true,
            true,
            Some(RESULTS_CHANGED),
            AfterWrite::TakeBack(RESULTS_CHANGED.to_owned()),
        ),
        (None, true, true, None, AfterWrite::Apply),
    ];
    for (failed, settled, same_design, stale, expected) in rows {
        assert_eq!(after_write(failed, settled, same_design, stale), expected);
    }
    assert_eq!(
        DESIGN_MOVED,
        "The design changed before the planned stone was applied, so nothing was applied. Open the \
         stone again."
    );
}

#[test]
fn the_message_says_that_an_earlier_color_was_replaced() {
    let plain = "Opened 'Oval' as stone 1 of layout #3: width 6.50 mm only";
    let colored = "Opened 'Oval' as stone 1 of layout #3: width 6.50 mm, color \
                   'Melon - Round color'";
    let asked = |material| {
        let mut asked = request(41, None);
        asked.material = material;
        asked
    };
    assert_eq!(success_text(&asked(None), None), plain);

    let db = vault();
    let fresh = asked(Some(staged_in(&db, 7.0)));
    assert_eq!(success_text(&fresh, Some(MELON)), colored);

    let rough = watermelon();
    let host = GemMaterial::diamond();
    adopt_stone(&db, &adopt_request(&rough, &host, 5.0)).expect("an earlier color");
    let again = asked(Some(staged_in(&db, 7.0)));
    assert_eq!(
        success_text(&again, Some(MELON)),
        format!("{colored}, which replaces the color made earlier")
    );
    // The editor applied no material.
    assert_eq!(success_text(&again, None), plain);
}

#[test]
fn an_adoption_is_written_and_read_back_in_one_job() {
    let db = vault();
    let staged = staged_in(&db, 7.0);
    let (_, catalog) =
        write_adoption(&staged, &db, 6.5, read_custom_catalog).expect("written and read");
    let melon = catalog
        .materials
        .iter()
        .find(|material| material.name == MELON)
        .expect("the catalog lists the color material");
    assert!(melon.zoning.is_some());
    assert_eq!(rows(&db).0.len(), 1);

    // A read that fails after the commit takes the write back.
    let db = vault();
    let staged = staged_in(&db, 7.0);
    let before = rows(&db);
    let failing = |db: &Database, _: f64| -> anyhow::Result<CustomCatalog> {
        assert!(db.get_custom_material(MELON).expect("reads").is_some());
        anyhow::bail!("The table is damaged.")
    };
    let error = write_adoption(&staged, &db, 6.5, failing).expect_err("the read failed");
    assert!(format!("{error:#}").contains("The table is damaged."));
    assert_eq!(rows(&db), before);

    // A destination that changed since staging is not written and nothing is read.
    let db = vault();
    let staged = staged_in(&db, 7.0);
    let rough = watermelon();
    let host = GemMaterial::diamond();
    adopt_stone(&db, &adopt_request(&rough, &host, 5.0)).expect("another window");
    let unread = |_: &Database, _: f64| -> anyhow::Result<CustomCatalog> {
        panic!("nothing is read after a refused commit")
    };
    let error = write_adoption(&staged, &db, 6.5, unread).expect_err("refused");
    assert!(format!("{error:#}").contains("changed while"));
}

#[test]
fn a_planned_stone_is_refused_when_the_materials_cannot_be_read() {
    let library = || {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("library.sqlite");
        let db = Database::new(path.to_str()).expect("a vault");
        (folder, db)
    };
    let stored = |db: &Database| db.get_custom_material(MELON).expect("reads");

    let (_folder, db) = library();
    let staged = staged_in(&db, 7.0);
    let before = stored(&db);
    let failing = |_: &Database, _: f64| -> anyhow::Result<CustomCatalog> {
        Err(anyhow::anyhow!("disk full"))
    };
    let error = write_adoption(&staged, &db, 7.0, failing).expect_err("the read failed");
    assert_eq!(
        format!("{error:#}"),
        "The planned stone was not applied: your own materials could not be read. disk full"
    );
    assert_eq!(stored(&db), before);

    let (_folder, db) = library();
    let staged = staged_in(&db, 7.0);
    let (_, catalog) =
        write_adoption(&staged, &db, 7.0, read_custom_catalog).expect("written and read");
    assert!(stored(&db).is_some());
    assert!(catalog.materials.iter().any(|material| material.name == MELON));
}

#[test]
fn a_color_that_cannot_be_taken_back_is_said() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("library.sqlite");
    let db = Database::new(path.to_str()).expect("a vault");
    let rough = watermelon();
    let host = GemMaterial::diamond();
    adopt_stone(&db, &adopt_request(&rough, &host, 7.0)).expect("adopts");
    let staged = staged_in(&db, 5.0);

    // The read fails, and the library refuses the write that would put the material back.
    let failing = |_: &Database, _: f64| -> anyhow::Result<CustomCatalog> {
        rusqlite::Connection::open(&path)?.execute_batch(
            "CREATE TRIGGER no_insert BEFORE INSERT ON custom_gem_materials \
             BEGIN SELECT RAISE(ABORT, 'full'); END; \
             CREATE TRIGGER no_update BEFORE UPDATE ON custom_gem_materials \
             BEGIN SELECT RAISE(ABORT, 'full'); END;",
        )?;
        anyhow::bail!("The table is damaged.")
    };
    let error = write_adoption(&staged, &db, 6.5, failing).expect_err("both failed");
    let said = format!("{error:#}");
    assert!(said.contains("could not be put back"), "{said}");
    assert!(said.contains("The table is damaged."), "{said}");
}

#[test]
fn a_stone_with_a_color_is_not_applied_before_the_library_answered() {
    on_ui_thread(|| {
        let piece = || Some(PreformSpec::block(3.0, 1.5, 3.0));

        let id = |window: &TestWindow| window.state.borrow().current_design_id();

        let window = TestWindow::on(round_brilliant());
        let before = id(&window);
        apply_pending(&window.ui, bench_of(&window), request(41, piece()));
        let (text, kind) = window.message();
        assert!(text.starts_with("Opened 'Oval'"), "{text}");
        assert_eq!(kind, "success");
        assert_ne!(id(&window), before);
        assert!(window.state.borrow_mut().undo().expect("one step").is_some());
        assert!(id(&window) == before, "width and preform are one step");

        let window = TestWindow::on(round_brilliant());
        let before = id(&window);
        let mut stale = request(41, piece());
        stale.results_current = Some(Box::new(|| false));
        apply_pending(&window.ui, bench_of(&window), stale);
        assert_eq!(
            window.message(),
            (RESULTS_CHANGED.to_owned(), "error".to_owned())
        );
        assert_eq!(id(&window), before);

        let window = TestWindow::on(round_brilliant());
        let before = id(&window);
        let held = window.state.borrow_mut();
        apply_pending(&window.ui, bench_of(&window), request(41, piece()));
        drop(held);
        assert_eq!(
            window.message(),
            (BUSY_EDIT_TEXT.to_owned(), "error".to_owned())
        );
        assert_eq!(id(&window), before);

        let window = TestWindow::on(round_brilliant());
        window.state.borrow_mut().has_design = false;
        apply_pending(&window.ui, bench_of(&window), request(41, piece()));
        assert_eq!(
            window.message().0,
            "The design is not open in the editor, so the planned stone was not applied."
        );
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_embedded_material_survives_the_hand_off() {
    on_ui_thread(|| {
        let window = TestWindow::on(round_brilliant());
        let embedded = EmbeddedMaterial {
            selection_name: GLASS.to_owned(),
            native_name: "Glass".to_owned(),
            snapshot: Arc::new(CustomMaterialSnapshot::new(
                1.52, 0.01, 0.0, None, "Cubic", "Isotropic",
            )),
        };
        {
            let mut state = window.state.borrow_mut();
            let extras = std::mem::take(&mut state.file_extras);
            state.file_extras = extras.with_embedded_material(Some(embedded));
        }
        native_io::remember_editor_state(&window.state);
        let mut glass = GemMaterial::diamond();
        glass.name = GLASS.to_owned();
        RenderContext::lock(&window.render_ctx).custom_materials = Arc::new(vec![glass]);
        adopt_link::register_render_context(&window.render_ctx);
        let render = adopt_link::prepare_render().expect("a render context");

        let db = vault();
        let committed = staged_in(&db, 7.0).commit(&db).expect("commits");
        let mut melon = GemMaterial::diamond();
        melon.name = MELON.to_owned();
        let catalog = CustomCatalog {
            materials: vec![melon],
            ..CustomCatalog::default()
        };
        let asked_for = window.state.borrow().current_design_id();
        land_adoption(
            &window.ui,
            &bench_of(&window),
            &request(41, None),
            &render,
            &asked_for,
            Ok(Ok((committed, catalog))),
        );

        let names = || -> Vec<String> {
            RenderContext::lock(&window.render_ctx)
                .custom_materials
                .iter()
                .map(|material| material.name.clone())
                .collect()
        };
        assert_eq!(names(), [MELON, GLASS]);
        assert_eq!(
            window.state.borrow().design.material.name.as_deref(),
            Some(MELON)
        );
        assert!(window.state.borrow_mut().undo().expect("one step").is_some());
        assert_eq!(names(), [MELON, GLASS]);
        crate::gui::editor::release_window_state();
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_request_is_taken_only_by_the_design_it_names() {
    PENDING.set(Some(request(41, None)));
    assert!(take_for(Some(41)).is_some());
    assert_eq!(pending_entry(), None, "taking it empties the slot");
    assert!(take_for(Some(41)).is_none(), "it is applied once");
}

#[test]
fn any_other_load_drops_the_request() {
    PENDING.set(Some(request(41, None)));
    assert!(take_for(Some(42)).is_none());
    assert_eq!(pending_entry(), None);

    // A remote design (no local row) and a file the person opened never match.
    PENDING.set(Some(request(41, None)));
    assert!(take_for(None).is_none());
    assert_eq!(pending_entry(), None);
}

#[test]
fn cancelling_the_guard_drops_the_request() {
    SELECTING.set(Some(request(40, None)));
    PENDING.set(Some(request(41, None)));
    clear();
    assert_eq!(selecting_entry(), None);
    assert_eq!(pending_entry(), None);
    assert!(take_for(Some(41)).is_none());
}

#[test]
fn the_detail_commit_moves_the_matching_selection_to_pending() {
    SELECTING.set(Some(request(41, None)));
    assert_eq!(
        promote_selection(42, "5"),
        Promotion::NotWaiting,
        "another design's detail leaves it waiting"
    );
    assert_eq!(selecting_entry(), Some(41));
    assert_eq!(pending_entry(), None);
    assert_eq!(promote_selection(41, "5"), Promotion::Promoted);
    assert_eq!(selecting_entry(), None);
    assert_eq!(pending_entry(), Some(41));
    assert_eq!(
        promote_selection(41, "5"),
        Promotion::NotWaiting,
        "the commit is taken once"
    );
}

/// The revision is checked again before the stone is installed; fails when a design saved again
/// after the worker read it takes the old width and preform.
#[test]
fn a_design_saved_again_after_the_stone_was_computed_is_not_loaded() {
    SELECTING.set(Some(request(41, None)));
    assert_eq!(promote_selection(41, "6"), Promotion::DesignChanged);
    assert_eq!(selecting_entry(), None, "the request is dropped");
    assert_eq!(pending_entry(), None);
    assert!(take_for(Some(41)).is_none());
}

/// The planner moved on while the editor asked about unsaved changes. Checking the design's
/// revision alone applies the old stone.
#[test]
fn a_stone_of_results_that_changed_is_refused() {
    let current = Rc::new(Cell::new(true));
    let seen = Rc::clone(&current);
    let mut waiting = request(41, None);
    assert_eq!(stale_refusal(&waiting), None);
    waiting.results_current = Some(Box::new(move || seen.get()));
    assert_eq!(stale_refusal(&waiting), None);
    current.set(false);
    assert_eq!(stale_refusal(&waiting), Some(RESULTS_CHANGED));
}

#[test]
fn clearing_the_selection_drops_both_waits() {
    SELECTING.set(Some(request(41, None)));
    PENDING.set(Some(request(42, None)));
    selection_cleared();
    assert_eq!(selecting_entry(), None);
    assert_eq!(pending_entry(), None);
}

#[test]
fn a_load_the_person_starts_drops_a_request_left_behind() {
    SELECTING.set(Some(request(40, None)));
    PENDING.set(Some(request(41, None)));
    // The planner's own Load Selected keeps its request.
    while_opening(load_selected_invoked);
    assert_eq!(selecting_entry(), Some(40));
    assert_eq!(pending_entry(), Some(41));
    assert!(!OPENING.with(|opening| *opening), "the flag is down again");
    // The Load Selected button does not.
    load_selected_invoked();
    assert_eq!(selecting_entry(), None);
    assert_eq!(pending_entry(), None);
}
