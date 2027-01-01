//! A design the renderer of the batch cannot draw is skipped and named, not failed.

use super::{
    super::{BatchContext, run_local_lane},
    lane_run,
};
use crate::{
    MainWindow,
    gui::batch::{
        preview::wiring::{PreviewBatchOutcome, summary_line},
        stored_materials::StoredMaterials,
        test_records::{
            design_file_text, library_with_recolored_glowing_design, store_design_file,
        },
    },
};
use pleochroma::renderer::engine::{EngineSpec, RenderEngine};
use pleochroma_cut_core::material::MaterialSelection;
use slint::Weak;
use std::{
    collections::BTreeSet,
    sync::Mutex,
};

#[test]
fn a_design_ray_traced_cannot_draw_is_skipped_with_the_reason() {
    let (db, glow) = library_with_recolored_glowing_design();
    let text = design_file_text(
        MaterialSelection {
            name: Some("Quartz".to_string()),
            ..MaterialSelection::none()
        },
        Some(9.0),
        None,
    );
    let plain = store_design_file(
        &db.lock().expect("the database lock is not poisoned"),
        "plain.psdd",
        text.into_bytes(),
    );
    let materials = StoredMaterials::read(&db).expect("the library reads");
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        materials: &materials,
        engine: EngineSpec {
            engine: RenderEngine::RayTraced,
            ..EngineSpec::default()
        },
        preview_size: 16,
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    let ((), outcome) = lane_run(&ctx, &[glow, plain], (1, 0), |shared| {
        run_local_lane(shared, &Weak::<MainWindow>::default());
    });
    assert_eq!(
        (outcome.generated, outcome.failed, outcome.partial),
        (1, 0, 0)
    );
    let line = summary_line(
        &PreviewBatchOutcome {
            skipped: ctx.skipped.summary(),
            ..outcome
        },
        false,
    );
    assert_eq!(
        line,
        "Generated previews for 1 design. Skipped 1 design: 1 with a Physics color, which only \
         Path-Traced draws."
    );
    let guard = db.lock().expect("the database lock is not poisoned");
    assert_eq!(
        guard.get_preview_material(glow).expect("reads").as_deref(),
        Some("Glow Ruby")
    );
    let images = guard.get_preview_images(glow).expect("the preview row reads");
    drop(guard);
    assert_eq!((images.front, images.top), (None, None));
}
