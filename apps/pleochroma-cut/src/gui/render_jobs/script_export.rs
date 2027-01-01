//! "Export Script...": the unfinished jobs written to a new folder as a PowerShell script,
//! a shell script or both, with one job file per job, so another computer can render them
//! with `pleochroma-cli`.
//!
//! The layout (`render-jobs-YYYY-MM-DD-HHMM/`, with `jobs/`, `jobs/assets/` and the
//! scripts) is built by the pure [`build_bundle`], which is tested without a window or a
//! disk. The picker is the thin part around it on the window thread. After the folder was
//! chosen, reading the queue, the HDR copies and the writes run on a background thread, so a
//! long queue or a large HDR map never freezes the window.

use super::{
    convert::{engines_of, job_state},
    tray_notice::{TrayDrop, job_named, summary, toast_kind, with_notice},
    wiring::Deps,
};
use crate::{
    MainWindow, RenderJobsModel, ScriptExportPhase,
    bridge::render_thread::RenderContext,
    gui::{
        background::{run_in_background, settled},
        messages::MessageKind,
        pickers::{PickerKind, PickerRequest, pick},
        show_toast,
        tutorial_events::raise,
        vault_desk::{self, Vault},
    },
    local_time::WallClock,
    publish::{stage_folder_in, write_failed_sentence},
    settings::{WorkerSettings, model::SET_UP_COORDINATOR},
};
use pleochroma_editor::guide::viewing_events::RENDER_SCRIPT_EXPORTED;
use pleochroma_net::messages::{content_hash, hash_hex};
use pleochroma_render_jobs::{
    JobKind, LocalEngines, RenderJobFile, codec, format_for,
    paths::{job_file_name, reserve_unique_file, reserve_unique_folder},
    script::{
        ASSETS_DIR, JOBS_DIR, RENDERS_DIR, RemoteArgs, ScriptCommand, ScriptFlavor, ScriptJob,
        ScriptSettings, script_bytes,
    },
};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// What is told when the queue holds no job to export.
const NOTHING_TO_EXPORT: &str = "There are no unfinished jobs to export.";

/// What a script folder is built with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleOptions {
    /// The scripts to write (each flavor once).
    pub flavors: Vec<ScriptFlavor>,
    /// The engines of the rendering computer, written at the top of the scripts.
    pub engines: LocalEngines,
    /// The remote worker the scripts use, or `None` to render on one computer.
    pub remote: Option<RemoteArgs>,
    /// Put the finished pictures and videos in `renders/` beside the script.
    pub outputs_beside: bool,
    /// The comment line with the export date and version.
    pub header_note: String,
}

/// The files of one script folder, with paths relative to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundle {
    /// The job files and the scripts, as bytes to write.
    pub files: Vec<(PathBuf, Vec<u8>)>,
    /// The HDR maps to copy: `(source file, destination, content hash in hex)`. One entry
    /// per hash, however many jobs use the map.
    pub hdr_copies: Vec<(PathBuf, PathBuf, String)>,
}

/// `render-jobs-YYYY-MM-DD-HHMM` for `(year, month, day, hour, minute)`.
pub fn bundle_folder_name(now: (i64, u32, u32, u32, u32)) -> String {
    let (year, month, day, hour, minute) = now;
    format!("render-jobs-{year:04}-{month:02}-{day:02}-{hour:02}{minute:02}")
}

/// Where a finished picture or video goes beside the scripts: `../renders/<name>` from
/// the job's folder, made unique within the bundle.
fn beside_output(output: &str, is_video: bool, taken: &mut Vec<PathBuf>) -> String {
    let name = Path::new(output).file_name().map_or_else(
        || "output".to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let candidate = Path::new("..").join(RENDERS_DIR).join(name);
    let unique = if is_video {
        reserve_unique_folder(&candidate, taken, &|_| false)
    } else {
        reserve_unique_file(&candidate, taken, &|_| false)
    };
    taken.push(unique.clone());
    unique.to_string_lossy().replace('\\', "/")
}

/// Builds the script folder for `jobs` (in queue order).
///
/// - Each job file is named `NN-label.job.json` and holds the job with its paths made
///   relative to the `jobs` folder: an HDR map becomes `assets/<hash>.hdr` (one copy per
///   hash), and with `outputs_beside` the output becomes `../renders/<name>`.
/// - The scripts list the jobs in order.
///
/// # Errors
///
/// No jobs, a job that cannot be written, or a value a script cannot hold.
pub fn build_bundle(jobs: Vec<RenderJobFile>, options: &BundleOptions) -> Result<Bundle, String> {
    if jobs.is_empty() {
        return Err(NOTHING_TO_EXPORT.to_string());
    }
    let total = jobs.len();
    let mut files = Vec::new();
    let mut hdr_copies: Vec<(PathBuf, PathBuf, String)> = Vec::new();
    let mut script_jobs = Vec::with_capacity(total);
    let mut taken_outputs = Vec::new();
    for (index, mut job) in jobs.into_iter().enumerate() {
        let file_name = job_file_name(index + 1, total, &job.label);
        if let Some(hdr) = job.hdr.as_mut() {
            let sha = hdr.sha256_hex.clone();
            if !hdr_copies.iter().any(|(_, _, other)| *other == sha) {
                hdr_copies.push((
                    PathBuf::from(&hdr.path),
                    Path::new(JOBS_DIR)
                        .join(ASSETS_DIR)
                        .join(format!("{sha}.hdr")),
                    sha.clone(),
                ));
            }
            // Relative to the job file, which is inside `jobs`.
            hdr.path = format!("{ASSETS_DIR}/{sha}.hdr");
        }
        let is_video = matches!(job.kind, JobKind::TiltVideo(_));
        if options.outputs_beside {
            job.output = beside_output(&job.output, is_video, &mut taken_outputs);
        }
        // A row stored by an older version carries the format of its day; the file says what
        // its content needs now.
        job.format = format_for(&job);
        let text = codec::to_text(&job).map_err(|error| error.to_string())?;
        script_jobs.push(ScriptJob {
            command: if is_video {
                ScriptCommand::TiltVideo
            } else {
                ScriptCommand::Render
            },
            job_file: format!("{JOBS_DIR}/{file_name}"),
            label: job.label.clone(),
        });
        files.push((Path::new(JOBS_DIR).join(&file_name), text.into_bytes()));
    }
    let settings = ScriptSettings {
        engines: options.engines,
        remote: options.remote.clone(),
        header_note: options.header_note.clone(),
    };
    for flavor in &options.flavors {
        let bytes =
            script_bytes(*flavor, &script_jobs, &settings).map_err(|error| error.to_string())?;
        files.push((PathBuf::from(flavor.file_name()), bytes));
    }
    Ok(Bundle { files, hdr_copies })
}

/// Writes `bundle` into `folder`, checking each copied HDR map is still the file the job
/// was made with.
///
/// `folder` receives the bytes; `shown` is the folder the cutter will see, named in the
/// sentences of a failed write.
fn write_all(folder: &Path, shown: &Path, bundle: &Bundle) -> Result<(), String> {
    for (source, destination, sha) in &bundle.hdr_copies {
        let bytes = fs::read(source).map_err(|error| {
            format!(
                "The HDR map {} could not be read: {error}",
                source.display()
            )
        })?;
        if hash_hex(&content_hash(&bytes)) != *sha {
            return Err(format!(
                "The HDR map {} changed since the job was added.",
                source.display()
            ));
        }
        put(folder, shown, destination, &bytes)?;
    }
    for (relative, bytes) in &bundle.files {
        put(folder, shown, relative, bytes)?;
    }
    Ok(())
}

/// Writes `bytes` to `relative` inside `folder`, making the folders on the way.
fn put(folder: &Path, shown: &Path, relative: &Path, bytes: &[u8]) -> Result<(), String> {
    let path = folder.join(relative);
    path.parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(&path, bytes))
        .map_err(|error| write_failed_sentence(&shown.join(relative), &error))
}

/// Builds the script folder inside `base` and writes it. Returns the new folder and how many
/// jobs it holds.
///
/// The folder appears complete or not at all.
pub(super) fn write_bundle(
    base: &Path,
    jobs: Vec<RenderJobFile>,
    options: &BundleOptions,
    now: WallClock,
) -> Result<(PathBuf, usize), String> {
    let count = jobs.len();
    let bundle = build_bundle(jobs, options)?;
    let (year, month, day, hour, minute, _) = now.civil();
    let name = bundle_folder_name((year, month, day, hour, minute));
    let folder = write_into_new_folder(base, &name, |folder| {
        write_all(folder, &base.join(&name), &bundle)
    })?;
    Ok((folder, count))
}

/// Lets `write` fill a staged folder inside `base`, then puts it in place under `name`, or
/// under the first free numbered form of it.
fn write_into_new_folder(
    base: &Path,
    name: &str,
    write: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<PathBuf, String> {
    fs::create_dir_all(base)
        .map_err(|error| format!("Could not create {}: {error}", base.display()))?;
    let mut stage = stage_folder_in(base)
        .map_err(|error| write_failed_sentence(&base.join(name), &error))?;
    write(stage.path())?;
    let mut suffix = 1_u32;
    loop {
        let target = base.join(numbered(name, suffix));
        match stage.publish_new(&target) {
            Ok(()) => return Ok(target),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                stage = error.into_parts().1;
            }
            Err(error) => return Err(write_failed_sentence(&target, &error.into_parts().0)),
        }
        suffix += 1;
    }
}

/// `name` for 1, else `name (2)`, `name (3)`, ...
fn numbered(name: &str, suffix: u32) -> String {
    if suffix == 1 {
        name.to_string()
    } else {
        format!("{name} ({suffix})")
    }
}

/// The jobs that are not Done or Cancelled, in queue order.
///
/// The whole queue is read and decoded on the worker, over a read-only connection of its own
/// (one snapshot).
fn collect_unfinished(vault: &Vault) -> Result<Unfinished, String> {
    vault
        .read(|db| db.in_read_snapshot(unfinished_in))
        .map_err(|error| format!("The render job list could not be read: {error}"))?
}

/// The unfinished jobs as the script's job files hold them.
#[derive(Debug, PartialEq)]
struct Unfinished {
    /// The jobs, in queue order.
    jobs: Vec<RenderJobFile>,
    /// Each job whose stored text holds a tray option its file leaves out: its label and the
    /// options.
    switched_off: Vec<(String, TrayDrop)>,
}

/// [`collect_unfinished`] on the connection it chose.
fn unfinished_in(db: &Database) -> Result<Unfinished, String> {
    let metas = db
        .list_render_jobs()
        .map_err(|error| format!("The render job list could not be read: {error}"))?;
    let mut jobs = Vec::new();
    let mut switched_off = Vec::new();
    for meta in metas
        .iter()
        .filter(|meta| !job_state(meta.state).is_terminal())
    {
        let row = db
            .get_render_job(meta.job_id)
            .map_err(|error| format!("The job \"{}\" could not be read: {error}", meta.label))?
            .ok_or_else(|| format!("The job \"{}\" is gone.", meta.label))?;
        let (mut job, notes) = codec::from_text_with_notes(&row.snapshot)
            .map_err(|error| format!("The job \"{}\" could not be read: {error}", meta.label))?;
        // The row keeps its stored text, so every export leaves the options out again and
        // says so again.
        switched_off.extend(TrayDrop::of(notes).map(|dropped| (meta.label.clone(), dropped)));
        // A row queued before format 5 kept its color zones in a side table; the script's job
        // file must carry them, or the command line would render the base color alone.
        crate::gui::rough_colour::store::complete_job_zoning(db, meta.job_id, &mut job).map_err(
            |error| {
                format!(
                    "The color zones of the job \"{}\" could not be read: {error:#}",
                    meta.label
                )
            },
        )?;
        jobs.push(job);
    }
    Ok(Unfinished { jobs, switched_off })
}

pub(super) fn header_note(clock: WallClock) -> String {
    format!(
        "Exported {} {} by Pleochroma Cut {}.",
        clock.date_text(),
        clock.time_text(),
        env!("CARGO_PKG_VERSION")
    )
}

/// What an export did.
#[derive(Debug, PartialEq, Eq)]
enum Exported {
    /// The script folder was written.
    Written {
        /// The new folder.
        folder: PathBuf,
        /// How many jobs it holds.
        jobs: usize,
        /// How many scripts it holds.
        scripts: usize,
        /// Each job that lost a tray option: its label and the options.
        switched_off: Vec<(String, TrayDrop)>,
    },
    /// The queue holds no unfinished job (any more).
    NothingToExport,
}

/// Reads the queue and writes the script folder into `base`. Runs on a worker.
fn export_into(
    vault: &Vault,
    base: &Path,
    options: &BundleOptions,
    now: WallClock,
) -> Result<Exported, String> {
    let Unfinished { jobs, switched_off } = collect_unfinished(vault)?;
    if jobs.is_empty() {
        return Ok(Exported::NothingToExport);
    }
    let (folder, count) = write_bundle(base, jobs, options, now)?;
    Ok(Exported::Written {
        folder,
        jobs: count,
        scripts: options.flavors.len(),
        switched_off,
    })
}

/// The script types and the coordinator that the two rows of pills stand for: `flavor` is the
/// row "Script Type", `target` the row "Render On".
///
/// # Errors
///
/// The sentence that no coordinator is set up, when `target` needs one.
fn script_choices(
    flavor: i32,
    target: i32,
    worker: Option<WorkerSettings>,
) -> Result<(Vec<ScriptFlavor>, Option<RemoteArgs>), &'static str> {
    let flavors = match flavor {
        1 => vec![ScriptFlavor::PowerShell],
        2 => vec![ScriptFlavor::Sh],
        _ => vec![ScriptFlavor::PowerShell, ScriptFlavor::Sh],
    };
    if target != 1 && target != 2 {
        return Ok((flavors, None));
    }
    let Some(worker) = worker else {
        return Err(SET_UP_COORDINATOR);
    };
    let remote = RemoteArgs {
        address: worker.address,
        cert_dir: worker.cert_dir,
        remote_only: target == 2,
    };
    Ok((flavors, Some(remote)))
}

/// The sentence of an export that closing the app would lose.
pub(super) fn risk_text(phase: ScriptExportPhase) -> Option<String> {
    (phase == ScriptExportPhase::Writing).then(|| {
        "A script folder is still being written. If you close now, it is not made.".to_owned()
    })
}

/// Marks what the folder dialog led to: a cancelled dialog ends the export.
fn folder_chosen(ui: &MainWindow, dir: Option<PathBuf>) -> Option<PathBuf> {
    let phase = if dir.is_some() {
        ScriptExportPhase::Writing
    } else {
        ScriptExportPhase::Idle
    };
    ui.global::<RenderJobsModel>().set_script_phase(phase);
    dir
}

/// "Choose Folder and Export": asks for the folder, then reads the queue and writes the script
/// folder in the background. A second call while one export runs does nothing.
pub(super) fn export_script(ui: &MainWindow, deps: &Deps) {
    let model = ui.global::<RenderJobsModel>();
    if model.get_script_phase() != ScriptExportPhase::Idle {
        return;
    }
    if model.get_script_job_count() == 0 {
        show_toast(ui, NOTHING_TO_EXPORT, MessageKind::Info);
        return;
    }
    let settings = deps.settings_store.snapshot().settings;
    let choices = script_choices(
        model.get_script_flavor_index(),
        model.get_script_target_index(),
        settings.remote_worker(),
    );
    let (flavors, remote) = match choices {
        Ok(choices) => choices,
        Err(message) => {
            show_toast(ui, message, MessageKind::Error);
            return;
        }
    };
    let engines = engines_of(RenderContext::lock(&deps.render_ctx).local_compute_target);
    let outputs_beside = model.get_script_outputs_beside();
    let start_at =
        (!settings.export_directory.is_empty()).then(|| PathBuf::from(&settings.export_directory));
    model.set_script_phase(ScriptExportPhase::Choosing);
    pick(
        ui,
        PickerRequest {
            kind: PickerKind::PickFolder,
            title: Some("Choose Where to Put the Script Folder".to_string()),
            filters: Vec::new(),
            default_file_name: None,
            start_at,
        },
        move |ui, dir| {
            // Closing the picker changes nothing.
            let Some(dir) = folder_chosen(ui, dir) else {
                return;
            };
            let now = WallClock::now();
            let options = BundleOptions {
                flavors,
                engines,
                remote,
                outputs_beside,
                header_note: header_note(now),
            };
            let Some(vault) = vault_desk::vault() else {
                let message = "The render job list could not be read: the library is not open.";
                finish(ui, Err(message.to_owned()));
                return;
            };
            run_in_background(
                "render-job-script",
                ui,
                move || {
                    #[cfg(feature = "ui-harness")]
                    let _ = crate::harness_support::SCRIPT_WRITES.wait();
                    export_into(&vault, &dir, &options, now)
                },
                |ui, answer| finish(ui, settled(answer, "The script could not be written")),
            );
        },
    );
}

/// The sentence of a written script folder.
fn exported_text(
    folder: &Path,
    jobs: usize,
    scripts: usize,
    switched_off: &[(String, TrayDrop)],
) -> String {
    let written = format!(
        "Exported {jobs} {} and the run-render-jobs {} to {}.",
        if jobs == 1 { "job" } else { "jobs" },
        if scripts == 1 { "script" } else { "scripts" },
        folder.display()
    );
    let notice = summary(
        switched_off,
        |label| format!("the exported copy of {}", job_named(label)),
        |count| format!("the exported copies of {count} jobs"),
    );
    with_notice(written, notice.as_deref())
}

/// Back on the UI thread: the export is over. Says what happened, and closes the section after
/// a written folder.
fn finish(ui: &MainWindow, result: Result<Exported, String>) {
    let model = ui.global::<RenderJobsModel>();
    model.set_script_phase(ScriptExportPhase::Idle);
    match result {
        Ok(Exported::Written {
            folder,
            jobs,
            scripts,
            switched_off,
        }) => {
            model.set_script_open(false);
            show_toast(
                ui,
                &exported_text(&folder, jobs, scripts, &switched_off),
                toast_kind(MessageKind::Success, !switched_off.is_empty()),
            );
            raise(ui, RENDER_SCRIPT_EXPORTED);
        }
        Ok(Exported::NothingToExport) => show_toast(ui, NOTHING_TO_EXPORT, MessageKind::Info),
        Err(message) => show_toast(ui, &message, MessageKind::Error),
    }
}

#[cfg(test)]
mod publication_tests;
