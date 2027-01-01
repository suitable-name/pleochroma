//! "Add to Queue" in the export dialog: the same steps as "Start Export", up to the point
//! where it would render, then one render job per picture instead.
//!
//! The steps mirror `gui::render::render_export::wiring` (claim the dialog, read it, export
//! folder, HDR maps, finished stone, scene capture, preset fan-out, file names) and reuse its
//! pieces, so a queued picture is named and lit exactly like one exported directly. The pure helper
//! [`wanted_outputs`] is tested without a window; a job's label is
//! [`pleochroma_render_jobs::names`]'. The names are reserved against the disk and the queue in
//! `add.rs`, on a worker, when the jobs are written.

use super::{add::add_in_background, controller::unix_now, wiring::Deps};
use crate::{
    ExportModel, MainWindow,
    bridge::{
        export_thread::{SceneSnapshot, filename_template::resolve_export_name},
        render_thread::DesignNames,
    },
    gui::{
        messages::MessageKind,
        render::render_export::{
            claim::{self, DialogClaim, Preparing},
            map_files::{self, MapFiles},
            preset_maps::{Residency, Step, decode_map, land, next_step},
            queue::{
                ExportJob, ExportSettingsView, apply_export_bounce_cap,
                template_context,
            },
            request::{StillArgs, StillRequest},
            stone_measures::{StoneMeasures, Wanted, measure_then},
            wiring::{design_naming, fan_out, resolve_export_dir_then},
        },
        tutorial_events::raise,
    },
};
use pleochroma_editor::guide::viewing_events::RENDER_JOB_ADDED;
use pleochroma_render_jobs::{RenderJobFile, job::DesignInfo, names::still_label};
use slint::ComponentHandle;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
};

/// "Add to Queue": claims the dialog, reads it, finds the export folder, the maps and the
/// finished stone, and adds one job per picture. Nothing is added when anything is refused.
pub(super) fn add_still_jobs(ui: &MainWindow, deps: &Deps, args: StillArgs) {
    let claim = match DialogClaim::take(ui, Preparing::Add) {
        Ok(claim) => claim,
        Err(refusal) => {
            refusal.show(ui);
            return;
        }
    };
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let still = match StillRequest::read(ui, &deps.settings_store, args) {
        Ok(still) => still,
        Err(message) => {
            claim::refuse(ui, &message);
            return;
        }
    };
    let deps = deps.clone();
    let settings_store = deps.settings_store.clone();
    resolve_export_dir_then(ui, &settings_store, move |ui, dir| {
        folder_chosen(ui, deps, still, claim, dir);
    });
}

/// The export folder is known: looks at the HDR maps.
fn folder_chosen(
    ui: &MainWindow,
    deps: Deps,
    still: StillRequest,
    claim: DialogClaim,
    dir: Option<PathBuf>,
) {
    // A cancelled press has its status written by the cancel.
    if !claim.still_wanted() {
        return;
    }
    let Some(export_dir) = dir else {
        let model = ui.global::<ExportModel>();
        model.set_has_error(false);
        model.set_status_message("Nothing was added.".into());
        return;
    };
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let presets = still.presets.clone();
    let request = AddRequest { still, export_dir };
    map_files::look_then(ui, &presets, move |ui, files| {
        maps_checked(ui, deps, request, claim, files);
    });
}

/// The maps were looked at: prepares the finished stone.
fn maps_checked(
    ui: &MainWindow,
    deps: Deps,
    request: AddRequest,
    claim: DialogClaim,
    files: Result<MapFiles, String>,
) {
    if !claim.still_wanted() {
        return;
    }
    let files = match files {
        Ok(files) => files,
        Err(message) => {
            claim::refuse(ui, &message);
            return;
        }
    };
    let render_ctx = deps.render_ctx.clone();
    crate::gui::editor::finished_stone_then(
        ui,
        &render_ctx,
        |ui| {
            let model = ui.global::<ExportModel>();
            model.set_has_error(false);
            model.set_status_message("Preparing the finished stone...".into());
        },
        move |ui, finished| {
            if !claim.still_wanted() {
                return;
            }
            match finished {
                Ok(finished) => {
                    continue_add(ui, deps, request, files, claim, finished.as_ref());
                }
                // The design does not solve, or changed while its stone was prepared.
                Err(withheld) => claim::refuse(
                    ui,
                    &withheld.message(crate::gui::editor::Refused::AddToQueue),
                ),
            }
        },
    );
}

/// What the second half of "Add to Queue" needs beyond the window and the dependencies.
struct AddRequest {
    /// The dialog's values as they were at the click.
    still: StillRequest,
    export_dir: PathBuf,
}

/// The design names and file name template every picture of one "Add to Queue" shares.
struct Naming {
    names: DesignNames,
    template: String,
}

/// What is captured of the finished stone before it is measured.
struct ReadyAdd {
    base_scene: SceneSnapshot,
    names: DesignNames,
    files: MapFiles,
    claim: DialogClaim,
}

/// The second half, once the finished stone is known: captures the scene and the design names
/// and has the stone measured.
fn continue_add(
    ui: &MainWindow,
    deps: Deps,
    request: AddRequest,
    files: MapFiles,
    claim: DialogClaim,
    finished: Option<&pleochroma_solid::preview::StoneGeometryBuf>,
) {
    // Captured for the job's own engine, so the render physics follow it and not the engine the
    // view shows.
    let mut base_scene = match SceneSnapshot::capture_finished_for_engine(
        &deps.render_ctx,
        finished,
        request.still.params.engine,
    ) {
        Ok(scene) => apply_export_bounce_cap(scene, request.still.params.max_bounces),
        Err(reason) => {
            claim::refuse(ui, &reason);
            return;
        }
    };
    base_scene.engine = request.still.params.engine;
    base_scene.optical_diagnostics = request.still.diagnostics;
    let ready = ReadyAdd {
        names: design_naming(ui, &deps.render_ctx),
        base_scene,
        files,
        claim,
    };
    let wanted = Wanted::of(&request.still.presets);
    let stone = ready.base_scene.clone();
    measure_then(ui, &stone, wanted, move |ui, measures| {
        stone_measured(ui, &deps, request, ready, measures);
    });
}

/// The stone is measured: fans the presets out, names the files, builds and stores the jobs.
fn stone_measured(
    ui: &MainWindow,
    deps: &Deps,
    request: AddRequest,
    ready: ReadyAdd,
    measures: Result<StoneMeasures, String>,
) {
    if !ready.claim.still_wanted() {
        return;
    }
    let measures = match measures {
        Ok(measures) => measures,
        Err(message) => {
            claim::refuse(ui, &message);
            return;
        }
    };
    let ReadyAdd {
        base_scene,
        names,
        files,
        claim,
    } = ready;
    let aspect =
        request.still.params.width.max(1) as f32 / request.still.params.height.max(1) as f32;
    // The pictures keep the HDR maps their presets name as references: each map is decoded on
    // the lane of the pictures only while its job is built, and released after the last job
    // naming it.
    let jobs = fan_out(
        &request.still.presets,
        &base_scene,
        &deps.mesh_bounding_radius,
        aspect,
        &files,
        &measures,
    );
    finish_add(ui, request, names, jobs, claim);
}

/// The jobs of one "Add to Queue" being built one picture at a time.
struct AddRun {
    request: AddRequest,
    naming: Naming,
    now: i64,
    /// The pictures still to build.
    todo: VecDeque<ExportJob>,
    /// The place each picture of `todo` would like, in its order.
    outputs: VecDeque<PathBuf>,
    prepared: Vec<RenderJobFile>,
    residency: Residency,
    /// Holds the dialog until the jobs are stored.
    claim: DialogClaim,
}

/// The last half of "Add to Queue": checks the pictures, names the files, then builds and stores
/// the jobs.
fn finish_add(
    ui: &MainWindow,
    request: AddRequest,
    names: DesignNames,
    jobs: VecDeque<ExportJob>,
    claim: DialogClaim,
) {
    let size = [request.still.params.width, request.still.params.height];
    if let Some(reason) = jobs
        .iter()
        .find_map(|job| crate::bridge::optical_overlay::export::still_refusal(&job.scene, size))
    {
        claim::refuse(ui, &reason);
        return;
    }
    let naming = Naming {
        names,
        template: request.still.template.clone(),
    };

    // Build every job before storing any, so a refusal adds nothing.
    let now = unix_now();
    let outputs = match wanted_outputs(&request, &jobs, &naming) {
        Ok(outputs) => outputs,
        Err(message) => {
            claim::refuse(ui, &message);
            return;
        }
    };
    let run = AddRun {
        request,
        naming,
        now,
        todo: jobs,
        outputs: outputs.into(),
        prepared: Vec::new(),
        residency: Residency::default(),
        claim,
    };
    build_next(ui, run);
}

/// Builds the next picture of `run`: its map is decoded first when it names one, and a map that
/// fails refuses the whole add, by name. When none is left, stores them all.
fn build_next(ui: &MainWindow, mut run: AddRun) {
    if !run.claim.still_wanted() {
        return;
    }
    match next_step(&mut run.todo, &mut run.residency) {
        None => store_prepared(ui, run),
        Some(Step::Ready(job)) => build_one(ui, run, &job),
        Some(Step::Decode {
            mut job,
            path,
            needed_later,
        }) => decode_map(ui, path, move |ui, result| {
            if !run.claim.still_wanted() {
                return;
            }
            land(&mut run.residency, &mut job, result, needed_later);
            build_one(ui, run, &job);
        }),
    }
}

/// Builds the stored job of `job`, the picture whose turn it is, and goes on with the next. A
/// picture whose map cannot be read refuses the whole add.
fn build_one(ui: &MainWindow, mut run: AddRun, job: &ExportJob) {
    if let Some(line) = job.refusal_line() {
        claim::refuse(ui, &format!("Nothing was added. {line}"));
        return;
    }
    let Some(output) = run.outputs.pop_front() else {
        claim::refuse(ui, "Nothing was added. A picture has no output file.");
        return;
    };
    match prepare_one(&run.request, &run.naming, job, &output, run.now) {
        Ok(prepared) => {
            run.prepared.push(prepared);
            build_next(ui, run);
        }
        Err(message) => claim::refuse(ui, &message),
    }
}

/// Writes the built jobs on a worker. From here on the add cannot be cancelled.
fn store_prepared(ui: &MainWindow, run: AddRun) {
    // Cancel has written the status.
    if !run.claim.begin_storing(ui) {
        return;
    }
    let AddRun {
        prepared,
        claim,
        now,
        ..
    } = run;
    let total = prepared.len();
    add_in_background(ui, prepared, now, move |ui, answer| {
        // Before the end is said, so that the dialog is free by then.
        drop(claim);
        land_added(ui, total, answer);
    });
}

/// Says how the add ended.
fn land_added(ui: &MainWindow, total: usize, answer: Result<Vec<i64>, String>) {
    match answer {
        Ok(_) => {
            let message = format!(
                "Added {total} render {} to the queue. Start {} from File > Render Jobs...",
                if total == 1 { "job" } else { "jobs" },
                if total == 1 { "it" } else { "them" },
            );
            let model = ui.global::<ExportModel>();
            model.set_has_error(false);
            model.set_status_message(message.as_str().into());
            crate::gui::show_toast(ui, &message, MessageKind::Info);
            raise(ui, RENDER_JOB_ADDED);
        }
        Err(sentence) => claim::refuse(ui, &format!("Nothing was added. {sentence}")),
    }
}

/// One job per picture of `jobs`, every picture ready (its map decoded, if it names one).
#[cfg(test)]
fn prepare_jobs(
    request: &AddRequest,
    jobs: &VecDeque<ExportJob>,
    naming: &Naming,
    now: i64,
) -> Result<Vec<RenderJobFile>, String> {
    let outputs = wanted_outputs(request, jobs, naming)?;
    jobs.iter()
        .zip(&outputs)
        .map(|(job, output)| prepare_one(request, naming, job, output, now))
        .collect()
}

/// The place each picture of `jobs` would like: the export folder plus its name from the
/// filename template.
fn wanted_outputs(
    request: &AddRequest,
    jobs: &VecDeque<ExportJob>,
    naming: &Naming,
) -> Result<Vec<PathBuf>, String> {
    // A picture whose preset's HDR map is missing is refused with its name, and nothing is
    // added, as for every other refusal.
    if let Some(line) = jobs.iter().find_map(ExportJob::refusal_line) {
        return Err(format!("Nothing was added. {line}"));
    }
    let params = request.still.params;
    let colorspace = request.still.color_space.label();
    Ok(jobs
        .iter()
        .map(|job| {
            let context = template_context(
                &naming.names,
                ExportSettingsView {
                    width: params.width,
                    height: params.height,
                    spp: params.samples_per_pixel,
                    bounces: params.max_bounces,
                    colorspace,
                },
                job,
            );
            request
                .export_dir
                .join(resolve_export_name(&naming.template, &context))
        })
        .collect())
}

/// The stored job of one ready picture, frozen and encoded.
fn prepare_one(
    request: &AddRequest,
    naming: &Naming,
    job: &ExportJob,
    output: &Path,
    now: i64,
) -> Result<RenderJobFile, String> {
    let params = request.still.params;
    let label = still_label(
        &naming.names.title,
        &job.preset_label,
        params.width,
        params.height,
    );
    super::convert::build_still_job(
        &super::convert::StillJobInputs {
            scene: &job.scene,
            params,
            color_space: request.still.color_space,
            remote: &request.still.remote,
            output,
            label,
            design: DesignInfo {
                title: naming.names.title.clone(),
                designer: naming.names.designer.clone(),
                shape: naming.names.shape.clone(),
                ri: naming.names.ri.clone(),
                material: job.scene.material.name.clone(),
            },
            preset_label: job.preset_label.clone(),
            adaptive: request.still.adaptive,
            path_cache: request.still.path_cache,
        },
        now,
    )
}

#[cfg(test)]
mod naming_tests {
    use super::*;
    use crate::bridge::{
        export_thread::{ExportParams, RemoteSelection},
        render_thread::RenderContext,
    };
    use pleochroma::color::ColorSpace;
    use std::sync::Mutex;

    #[test]
    fn capturing_queued_stills_keeps_unicode_and_an_existing_png_extension() {
        let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let template = ["{", "design", "}"].concat();
        let request = AddRequest {
            still: StillRequest {
                params: ExportParams {
                    engine: scene.engine,
                    width: 16,
                    height: 16,
                    samples_per_pixel: 1,
                    max_bounces: 4,
                },
                adaptive: None,
                path_cache: None,
                color_space: ColorSpace::Srgb,
                remote: RemoteSelection::local_only(),
                presets: Vec::new(),
                template: template.clone(),
                diagnostics: None,
            },
            export_dir: dir.path().to_path_buf(),
        };
        let jobs = VecDeque::from([ExportJob::ready(scene, String::new())]);
        for (design, expected) in [
            ("é", "é.png"),
            ("éabc", "éabc.png"),
            ("🪨abc", "🪨abc.png"),
            ("é.PnG", "é.PnG"),
        ] {
            let naming = Naming {
                names: DesignNames {
                    title: design.into(),
                    ..DesignNames::default()
                },
                template: template.clone(),
            };
            let prepared = prepare_jobs(&request, &jobs, &naming, 0).unwrap();
            let output = Path::new(&prepared[0].output);
            assert_eq!(output.file_name().unwrap(), expected);
            assert_eq!(output.parent(), Some(dir.path()));
        }

        let mut refused = ExportJob::ready(jobs[0].scene.clone(), "Mood".to_owned());
        refused.refusal = Some("gone".into());
        let naming = Naming {
            names: DesignNames::default(),
            template,
        };
        let answer = prepare_jobs(&request, &VecDeque::from([refused]), &naming, 0);
        assert_eq!(
            answer.map(|jobs| jobs.len()),
            Err("Nothing was added. Mood: gone".to_owned())
        );
    }
}

#[cfg(test)]
mod landing_tests {
    use super::*;
    use crate::{MessageModel, gui::messages};
    use pleochroma_cut_ui_units::on_ui_thread;
    use std::sync::{Arc, Mutex};

    #[test]
    fn the_dialog_says_whether_the_jobs_were_added() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            messages::install(&ui);
            let model = ui.global::<ExportModel>();
            let said = || {
                (
                    model.get_status_message().to_string(),
                    model.get_has_error(),
                )
            };

            land_added(&ui, 1, Ok(vec![4]));
            assert_eq!(
                said(),
                (
                    "Added 1 render job to the queue. Start it from File > Render Jobs..."
                        .to_owned(),
                    false
                )
            );
            land_added(&ui, 3, Ok(vec![4, 5, 6]));
            assert_eq!(
                said(),
                (
                    "Added 3 render jobs to the queue. Start them from File > Render Jobs..."
                        .to_owned(),
                    false
                )
            );
            land_added(&ui, 3, Err("No room.".into()));
            assert_eq!(said(), ("Nothing was added. No room.".to_owned(), true));

            let dir = tempfile::tempdir().expect("temp dir");
            let settings = crate::settings::SettingsPersister::spawn(
                dir.path().join("settings.json"),
                crate::settings::SettingsFile::default(),
            );
            let deps = Deps {
                render_ctx: Arc::new(Mutex::new(
                    crate::bridge::render_thread::RenderContext::default(),
                )),
                settings_store: Arc::new(settings),
                mesh_bounding_radius: Arc::new(Mutex::new(1.0)),
                adding_video: std::rc::Rc::default(),
            };
            let held = DialogClaim::take(&ui, Preparing::Add);
            assert!(held.is_ok());
            add_still_jobs(
                &ui,
                &deps,
                StillArgs {
                    width: 16,
                    height: 16,
                    samples: 1,
                    color_space_index: 0,
                    compute_target_index: 0,
                    max_bounces: 4,
                },
            );
            assert_eq!(model.get_status_message(), "");
            assert_eq!(
                ui.global::<MessageModel>().get_text(),
                "The pictures are still being added to the queue. Wait for that or cancel it."
            );
        });
    }
}
