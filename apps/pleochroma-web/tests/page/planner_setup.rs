//! What the Rough Planner page tests share: small designs of their own, the library they are
//! imported into, the screen and its controls, and what was posted to the planner Worker or
//! stored.
//!
//! Two things have no control in the page under test and are model callbacks here: opening
//! the planner (an item of the window's menu bar) and importing the test designs (the
//! library screen's importer, setup only).

use std::sync::atomic::AtomicBool;

use pleochroma_cut_core::{
    design::{ConcaveTier, ConcaveTool, ToolMotion},
    native::{DesignExtras, DesignMetadata, design_to_string},
};
use pleochroma_vault::model::file::AttachedFile;
use pleochroma_web::{
    ConfirmModel, LibraryModel, RoughPlanModel,
    harness::{
        Page,
        database::{Key, Value},
    },
};
use pleochroma_web_core::{
    library_measure::design_of_attachments,
    library_record::{LibraryEntry, PlannerMeasureRecord},
    protocol::{FromWorker, ToWorker},
    solve::{
        SolveHooks, SolveRequest,
        rough::{DesignSource, PlanRequest, RoughAnswer, RoughJob, handle},
    },
};
use slint::{ComponentHandle, Model};

use crate::designs::center_points;

/// The label of the unit box of the scan card.
pub const UNIT_BOX: &str = "Unit of the Numbers in a Mesh File";

/// The center-point design `number` as a design file with its own identity and title, its
/// pavilion at `pavilion_deg` degrees, with a ball cut into one crown corner when `carved`.
pub fn design(number: u32, pavilion_deg: f64, carved: bool) -> String {
    let files = [AttachedFile {
        name: "fixture.psdd".to_owned(),
        url: String::new(),
        content: center_points(pavilion_deg).into_bytes(),
    }];
    let mut design = design_of_attachments(&files).expect("the fixture design reads");
    if carved {
        design.concave_tiers.push(ConcaveTier {
            name: "Dimple".to_owned(),
            angle_deg: 45.0,
            indices: vec![0.0],
            instructions: String::new(),
            tool: ConcaveTool::Sphere,
            tool_azimuth_deg: 0.0,
            displacement: [0.0; 3],
            diameter_ratio: 0.4,
            tool_angle_deg: None,
            motion: ToolMotion::Plunge,
        });
        design.ensure_concave_tier_ids();
    }
    let metadata = DesignMetadata {
        id: format!("00000000-0000-4000-8000-{number:012}"),
        title: format!("Planner test {number}"),
        ..DesignMetadata::default()
    };
    let extras = DesignExtras {
        metadata: Some(&metadata),
        ..DesignExtras::default()
    };
    design_to_string(&design, None, &extras).expect("the design saves")
}

/// Lets timers pass and every job of the solve Workers, the planner's among them, finish.
pub fn finish(page: &Page) {
    for _ in 0..3 {
        page.wait_ms(400);
        page.workers().finish_solves();
    }
}

/// Imports the design text `design` as the file `file`, as Import Designs does.
pub fn import(page: &Page, file: &str, design: &str) {
    page.pick_file(file, design.as_bytes().to_vec());
    page.ui().global::<LibraryModel>().invoke_import_files();
    finish(page);
}

/// The stored library entry of the imported file `file`.
pub fn entry(page: &Page, file: &str) -> LibraryEntry {
    page.storage()
        .records("entries")
        .iter()
        .filter_map(|(_, record)| record.field("summary")?.as_text())
        .filter_map(|json| serde_json::from_str::<LibraryEntry>(json).ok())
        .find(|entry| entry.item.url.ends_with(file))
        .unwrap_or_else(|| panic!("{file} is in the library"))
}

/// The key and stored record of the library entry of `file`.
pub fn entry_record(page: &Page, file: &str) -> (Key, Value) {
    let design_id = Value::Text(entry(page, file).design_id);
    page.storage()
        .records("entries")
        .into_iter()
        .find(|(_, record)| record.field("design_id") == Some(&design_id))
        .unwrap_or_else(|| panic!("{file} has a record"))
}

/// The stored planner measurement of the design `design_id`.
pub fn measure(page: &Page, design_id: &str) -> Option<PlannerMeasureRecord> {
    let wanted = Key::Text(format!("{design_id}/planner"));
    page.storage()
        .records("side")
        .into_iter()
        .find(|(key, _)| *key == wanted)
        .and_then(|(_, record)| {
            let json = record.field("json").and_then(Value::as_text)?;
            serde_json::from_str(json).ok()
        })
}

pub fn planner(page: &Page) -> RoughPlanModel<'_> {
    page.ui().global::<RoughPlanModel>()
}

/// Opens the Rough Planner as Library > Plan Rough... does.
pub fn open_planner(page: &Page) {
    planner(page).invoke_open_planner();
    page.settle();
}

/// Scrolls the control labelled `label` into view and clicks it.
pub fn press_control(page: &Page, label: &str) {
    page.scroll_into_view(label);
    page.click_control(label);
}

/// Types `text` over what the field labelled `label` holds and presses Return.
pub fn type_into(page: &Page, label: &str, text: &str) {
    press_control(page, label);
    page.press("Ctrl+A");
    page.type_text(text);
    page.press("Return");
    page.settle();
}

/// Types a `x` x 15 x 10 mm block into the Rough card.
pub fn block(page: &Page, x: &str) {
    type_into(page, "Rough X (mm)", x);
    type_into(page, "Rough Y (mm)", "15");
    type_into(page, "Rough Z (mm)", "10");
    finish(page);
}

/// Clicks Plan, answering the question about unsaved layouts when it comes.
pub fn press_plan(page: &Page) {
    page.click("Plan");
    if page.ui().global::<ConfirmModel>().get_open() {
        page.click("Replace");
    }
}

/// Save All, `name` typed into the name row, Return; returns the new plan's id.
pub fn save_as(page: &Page, name: &str) -> i32 {
    press_control(page, "Save All");
    type_into(page, "Plan Name", name);
    finish(page);
    saved_id(page, name)
}

/// The id of the saved plan named `name`.
pub fn saved_id(page: &Page, name: &str) -> i32 {
    planner(page)
        .get_saved_plans()
        .iter()
        .find(|row| row.name == name)
        .unwrap_or_else(|| panic!("a saved plan is named {name}"))
        .id
}

/// Opens the saved plan `name` from the Saved Plans tab, as a double click on its card does.
pub fn open_saved(page: &Page, name: &str) {
    page.click_control("Saved Plans");
    page.scroll_into_view(name);
    page.double_click(name);
    page.settle();
}

/// The downloaded text of the saved plan `name`, through its card's Export.
pub fn export(page: &Page, name: &str) -> String {
    page.click_control("Saved Plans");
    press_control(page, &format!("Menu of {name}"));
    page.click("Export");
    page.settle();
    let download = page.downloads().pop().expect("a download");
    String::from_utf8(download.bytes).expect("a text file")
}

/// Every message waiting at a Worker.
fn waiting(page: &Page) -> Vec<ToWorker> {
    let workers = page.workers();
    let _ = workers.boot();
    workers
        .alive()
        .iter()
        .flat_map(|worker| workers.inbox(worker.id))
        .collect()
}

/// The plan jobs waiting at the planner Worker.
pub fn posted_plans(page: &Page) -> Vec<PlanRequest> {
    waiting(page)
        .into_iter()
        .filter_map(|message| match message {
            ToWorker::Solve {
                request: SolveRequest::RoughPlanner(RoughJob::Plan(plan)),
                ..
            } => Some(*plan),
            _ => None,
        })
        .collect()
}

/// Answers the waiting Worker jobs one at a time until `posted` holds: a lane takes one job
/// at a time, so a later job is posted only once the earlier ones are answered.
pub fn answer_until(page: &Page, posted: impl Fn(&Page) -> bool) {
    for _ in 0..8 {
        if posted(page) {
            return;
        }
        let workers = page.workers();
        let _ = workers.boot();
        for worker in workers.alive() {
            if !workers.inbox(worker.id).is_empty() {
                let _ = workers.run_next(worker.id);
            }
        }
        page.settle();
    }
}

/// The designs of the mesh jobs waiting at the planner Worker.
pub fn posted_meshes(page: &Page) -> Vec<(i64, DesignSource)> {
    waiting(page)
        .into_iter()
        .filter_map(|message| match message {
            ToWorker::Solve {
                request: SolveRequest::RoughPlanner(RoughJob::DesignMeshes { designs }),
                ..
            } => Some(designs),
            _ => None,
        })
        .flatten()
        .collect()
}

/// The candidate entry ids of the one posted plan job.
pub fn posted_ids(page: &Page) -> Vec<i64> {
    let plans = posted_plans(page);
    assert_eq!(plans.len(), 1, "one plan job is posted");
    plans[0].job.ids.clone()
}

/// Computes the oldest waiting job of the planner Worker, delivers it and returns the reply.
pub fn run_one(page: &Page, wanted: fn(&ToWorker) -> bool) -> FromWorker {
    let workers = page.workers();
    let _ = workers.boot();
    // A job's cancel URL is posted ahead of it, so the wanted job need not be the first
    // message.
    let watch = |message: &ToWorker| matches!(message, ToWorker::WatchCancel { .. });
    let id = workers
        .alive()
        .iter()
        .find(|worker| {
            workers
                .inbox(worker.id)
                .iter()
                .find(|message| !watch(message))
                .is_some_and(wanted)
        })
        .expect("the job is waiting")
        .id;
    while workers.inbox(id).first().is_some_and(watch) {
        let _ = workers.run_next(id);
    }
    let held = workers.compute_next(id).expect("the job computes");
    let message = held.message().expect("the job answers");
    workers.deliver(held);
    message
}

pub const fn is_plan(message: &ToWorker) -> bool {
    matches!(
        message,
        ToWorker::Solve {
            request: SolveRequest::RoughPlanner(RoughJob::Plan(_)),
            ..
        }
    )
}

pub const fn is_meshes(message: &ToWorker) -> bool {
    matches!(
        message,
        ToWorker::Solve {
            request: SolveRequest::RoughPlanner(RoughJob::DesignMeshes { .. }),
            ..
        }
    )
}

/// The volume of the closed triangle mesh, by the divergence theorem.
pub fn volume(mesh: &pleochroma::geometry::stone_metrics::SolidMesh) -> f64 {
    let at = |index: u32| mesh.positions[usize::try_from(index).expect("a small mesh")];
    let six: f64 = mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|&[a, b, c]| at(a).dot(at(b).cross(at(c))))
        .sum();
    (six / 6.0).abs()
}

/// The volume of the mesh the Worker's own job builds from the design text `design`.
pub fn file_volume(design: String) -> f64 {
    let files = vec![AttachedFile {
        name: "oracle.psdd".to_owned(),
        url: String::new(),
        content: design.into_bytes(),
    }];
    let job = RoughJob::DesignMeshes {
        designs: vec![(1, DesignSource::Files(files))],
    };
    let cancel = AtomicBool::new(false);
    let RoughAnswer::Meshes(meshes) = handle(job, &SolveHooks::quiet(&cancel)) else {
        panic!("expected the mesh");
    };
    volume(meshes[0].1.as_ref().expect("a closed design"))
}
