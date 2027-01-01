//! Tests of Copy to Materials: the names, the outputs and the order of the copies.

use super::{
    copy::{
        Copies, CopyControl, CopyTools, Dialog, copies_of, copy_names, copy_output, copy_to_materials,
        preview_rows,
    },
    fixtures::{self, Sweep, in_renders, renders},
    load::load_from,
    material::JobMaterials,
    naming::NameTemplates,
    save::{EditDeps, install_deps},
    tests_save::{db, store},
    video_curves::placeholder_curves,
};
use crate::{
    JobCopyChoice,
    bridge::render_thread::RenderContext,
    gui::{vault_desk::Vault, window_local},
    settings::{SettingsFile, SettingsPersister},
};
use pleochroma::color::metrics::FIGURE_MODEL_VERSION;
use pleochroma_render_jobs::{
    RenderJobFile,
    job::{JobKind, OverlayMetric, OverlaySelection, format_for},
};
use pleochroma_vault::db::sqlite::Database;
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// A small still job of the default stone with one sample, writing into [`renders`].
fn still_job(label: &str) -> RenderJobFile {
    let mut job = fixtures::still();
    job.label = label.to_string();
    job.output = in_renders("rb57_quartz_4k.png");
    job.set_samples_per_pixel(1);
    job
}

/// A tilt video over two axes, -60 to 60 degrees, in [`renders`] under `<name>`.
fn video_job(name: &str) -> RenderJobFile {
    let mut job = fixtures::video(Sweep {
        axes: vec![0, 1],
        start: -60.0,
        end: 60.0,
        step: 1.0,
    });
    job.label = "Spin".to_string();
    job.output = in_renders(name);
    if let JobKind::TiltVideo(video) = &mut job.kind {
        video.video_name = name.to_string();
    }
    job
}

#[test]
fn queued_video_renaming_uses_the_captured_video_tokens() {
    use super::naming::resolve_job_name;
    use crate::{
        bridge::export_thread::TemplateContext,
        gui::tilt::video_export::template::{
            DEFAULT_VIDEO_TEMPLATE, VideoTemplateExtras, resolve_folder_name,
        },
    };

    let mut job = video_job("previous");
    job.design.title = "Renamed 🪨".into();
    let JobKind::TiltVideo(video) = &mut job.kind else {
        unreachable!("fixture is a video");
    };
    video.start_deg = -12.5;
    video.end_deg = 25.0;
    video.step_deg = 2.5;
    video.total_frames = 32;
    video.fps = 24;
    let context = TemplateContext {
        design: job.design.title.clone(),
        designer: String::new(),
        shape: String::new(),
        material: job.scene.material.name.clone(),
        ri: String::new(),
        width: job.scene.width,
        height: job.scene.height,
        spp: video.samples_per_pixel,
        bounces: job.scene.max_bounces,
        colorspace: video.color_space.label().into(),
        preset: String::new(),
        lighting: job.scene.lighting_preset.label().into(),
        yaw_deg: job.scene.yaw.to_degrees(),
        pitch_deg: job.scene.pitch.to_degrees(),
        distance: job.scene.distance,
        exposure: job.scene.exposure,
    };
    let extras = VideoTemplateExtras {
        axis_label: "0+45".into(),
        fps: 24,
        step_deg: 2.5,
        start_deg: -12.5,
        end_deg: 25.0,
        total_frames: 32,
    };
    let template = "{design}_axis{axis}_{fps}_{step}_{start}_{end}_{frames}";
    let name = resolve_job_name(&job, "{design}.png", template);
    assert_eq!(name, "Renamed 🪨_axis0+45_24_2.5_-12.5_25.0_32");
    assert_eq!(name, resolve_folder_name(template, &context, &extras));

    let unchanged = video_job("default");
    for template in [DEFAULT_VIDEO_TEMPLATE, ""] {
        let resolved = resolve_job_name(&unchanged, "{design}.png", template);
        assert!(resolved.contains("_axis0+45_"));
        assert!(!resolved.contains(['{', '}']));
    }
}

fn known() -> Vec<String> {
    ["Quartz", "Sapphire", "Spinel"].map(String::from).to_vec()
}

#[test]
fn the_label_suffix_is_replaced_not_stacked() {
    let source = still_job("Round Brilliant 57 · Quartz");
    let (label, video_name) = copy_names(&source, "Sapphire", &known());
    assert_eq!(label, "Round Brilliant 57 · Sapphire");
    assert_eq!(video_name, None);

    let plain = still_job("Curves job");
    assert_eq!(
        copy_names(&plain, "Sapphire", &known()).0,
        "Curves job · Sapphire"
    );
}

#[test]
fn a_video_copy_gets_its_own_video_name() {
    let source = video_job("spin · Quartz");
    let (_, video_name) = copy_names(&source, "Spinel", &known());
    assert_eq!(video_name.as_deref(), Some("spin · Spinel"));
}

#[test]
fn a_video_copy_to_a_material_with_a_slash_gets_a_usable_folder_name() {
    let known = ["Quartz", "Sapphire", "Garnet 50/50"]
        .map(String::from)
        .to_vec();
    let (label, video_name) =
        copy_names(&video_job("spin · Quartz"), "Garnet 50/50", &known);
    assert_eq!(label, "Spin · Garnet 50/50");
    assert_eq!(video_name.as_deref(), Some("spin · Garnet 50_50"));

    let again = copy_names(&video_job("spin · Garnet 50_50"), "Sapphire", &known).1;
    assert_eq!(again.as_deref(), Some("spin · Sapphire"));

    let still = copy_names(&still_job("Spin"), "Garnet 50/50", &known).1;
    assert_eq!(still, None);

    let raw = copy_names(&video_job("spin · Garnet 50/50"), "Sapphire", &known).1;
    assert_eq!(raw.as_deref(), Some("spin · Sapphire"));
}

#[test]
fn a_video_copy_gets_its_own_folder_beside_the_source() {
    let source = video_job("spin · Quartz");
    let first = copy_output(&video_job("spin · Sapphire"), "");
    let second = copy_output(&video_job("spin · Spinel"), "");
    assert_eq!(first, renders().join("spin · Sapphire"));
    assert_ne!(first, second);
    assert_ne!(first, PathBuf::from(&source.output));
    assert_eq!(first.parent(), Path::new(&source.output).parent());
}

#[test]
fn a_picture_copy_takes_the_template_name_as_it_is() {
    assert_eq!(
        copy_output(&still_job("x"), "rb57 v1.2.png"),
        renders().join("rb57 v1.2.png")
    );
    assert_eq!(
        copy_output(&video_job("spin"), ""),
        renders().join("spin")
    );
    let mut bare = still_job("x");
    bare.output = "a.png".to_string();
    assert_eq!(
        copy_output(&bare, "rb57 v1.2.png"),
        PathBuf::from("rb57 v1.2.png")
    );
}

/// A tick goes on and off; the source's own material and an unknown name stay unticked.
#[test]
fn a_tick_goes_on_and_off_and_never_on_the_jobs_own_material() {
    let names = known();
    let mut dialog = Dialog::new(
        super::tests_material::still_job("Quartz", false),
        names,
        Vec::new(),
    );
    assert!(dialog.toggle("Spinel"));
    assert!(dialog.toggle("Sapphire"));
    assert_eq!(dialog.picked(), ["Sapphire", "Spinel"]);
    assert!(dialog.toggle("Spinel"));
    assert_eq!(dialog.picked(), ["Sapphire"]);
    assert!(!dialog.toggle("Quartz"));
    assert!(!dialog.toggle("Nowhere"));
    assert_eq!(dialog.picked(), ["Sapphire"]);
}

pub(super) fn copy_tools(still: &str) -> CopyTools {
    CopyTools {
        materials: JobMaterials::of(&RenderContext::default()),
        names: NameTemplates {
            still: still.to_string(),
            video: String::new(),
        },
    }
}

/// [`video_job`] that draws a value on its frames and names every pose.
fn drawn_video_job(name: &str) -> RenderJobFile {
    let mut job = video_job(name);
    if let JobKind::TiltVideo(video) = &mut job.kind {
        video.overlay = OverlaySelection::default().with(OverlayMetric::Brilliance, true);
    }
    job.format = format_for(&job);
    job
}

fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned())
}

#[test]
fn the_preview_numbers_names_against_the_queue_and_the_list() {
    let tools = copy_tools("gem");
    let source = still_job("Stone");
    let both = ["Sapphire".to_string(), "Spinel".to_string()];
    let probes = Cell::new(0);
    let run = |picked: &[String], taken: Vec<PathBuf>, on_disk: &str, source: &RenderJobFile| {
        probes.set(0);
        let exists = |path: &Path| {
            probes.set(probes.get() + 1);
            file_name_of(path) == on_disk
        };
        preview_rows(&tools, source, picked, taken, &exists, &|| true).expect("wanted")
    };
    let names = |preview: &[crate::JobCopyPreview]| {
        preview
            .iter()
            .map(|row| row.file_name.to_string())
            .collect::<Vec<_>>()
    };

    let free = run(&both, Vec::new(), "", &source);
    assert_eq!(names(&free.rows), ["gem.png", "gem (2).png"]);
    assert!(probes.get() <= 2, "{}", probes.get());
    let queued = run(&both, vec![renders().join("gem.png")], "", &source);
    assert_eq!(names(&queued.rows), ["gem (2).png", "gem (3).png"]);
    let on_disk = run(&both, Vec::new(), "gem.png", &source);
    assert_eq!(names(&on_disk.rows), ["gem (2).png", "gem (3).png"]);

    let four = ["Sapphire", "Nowhere", "Gone", "Spinel"].map(String::from);
    let refused = run(&four, Vec::new(), "", &source);
    assert_eq!(refused.rows.len(), 2);
    let refusal = refused.refusal.unwrap_or_default();
    assert!(refusal.contains("Nowhere") && !refusal.contains("Gone"), "{refusal}");

    let asked = Cell::new(0);
    let unwanted = preview_rows(&tools, &source, &both, Vec::new(), &|_| false, &|| {
        asked.set(asked.get() + 1);
        asked.get() == 1
    });
    assert!(unwanted.is_none());

    let none = run(&[], Vec::new(), "", &source);
    assert!(none.rows.is_empty() && none.refusal.is_none());

    let video = drawn_video_job("spin");
    let one = run(&both[..1], Vec::new(), "", &video);
    assert_eq!(names(&one.rows), ["spin \u{b7} Sapphire"]);
}

#[test]
fn the_copy_preview_names_the_material_in_its_label() {
    let source = still_job("Pentalume \u{b7} Quartz");
    let both = ["Sapphire".to_string(), "Spinel".to_string()];
    let preview = preview_rows(
        &copy_tools("gem"),
        &source,
        &both,
        Vec::new(),
        &|_| false,
        &|| true,
    )
    .expect("wanted");
    assert_eq!(preview.rows.len(), 2);
    for (row, material) in preview.rows.iter().zip(&both) {
        assert!(row.label.contains(material.as_str()), "{}", row.label);
    }
}

/// A library in memory that holds a still "Stone" writing into `folder` and a later job.
fn library_in(folder: &Path) -> (Vault, Arc<Mutex<Database>>, i64, i64, RenderJobFile) {
    let db = db();
    let mut source = still_job("Stone");
    source.output = folder.join("stone.png").to_string_lossy().into_owned();
    let mut later = still_job("Later");
    later.output = folder.join("later.png").to_string_lossy().into_owned();
    let first = store(&db, &source);
    let last = store(&db, &later);
    let db = Arc::new(Mutex::new(db));
    (
        Vault::for_test(Arc::clone(&db), None),
        db,
        first,
        last,
        source,
    )
}

fn queue_order(db: &Arc<Mutex<Database>>) -> Vec<i64> {
    db.lock()
        .expect("the vault")
        .list_render_jobs()
        .expect("lists")
        .iter()
        .map(|meta| meta.job_id)
        .collect()
}

#[test]
fn a_run_of_copies_is_placed_in_order_and_counts_itself() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let (vault, db, id, later, source) = library_in(folder.path());
    let materials = ["Sapphire".to_string(), "Spinel".to_string()];
    let mut seen = Vec::new();

    let Copies { made, refusal } = copy_to_materials(
        &vault,
        &copy_tools("{material}"),
        id,
        &source,
        &materials,
        CopyControl {
            next: &mut |made| {
                seen.push(made);
                true
            },
            current: &mut || true,
        },
    );

    assert_eq!(refusal, None);
    assert_eq!(seen, [0, 1]);
    let names: Vec<&str> = made.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["Sapphire", "Spinel"]);
    assert_eq!(queue_order(&db), [id, made[0].1, made[1].1, later]);
    let mut tokens = vec![source.token];
    for (name, copy) in &made {
        let (meta, job) = load_from(&db.lock().expect("the vault"), *copy).expect("loads");
        assert_eq!(
            meta.output_path,
            folder
                .path()
                .join(format!("{name}.png"))
                .to_string_lossy()
        );
        assert_eq!(&job.design.material, name);
        tokens.push(job.token);
    }
    tokens.sort();
    tokens.dedup();
    assert_eq!(tokens.len(), 3);
}

#[test]
fn a_run_stops_where_it_is_told_or_refused() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let (vault, _db, id, _, source) = library_in(folder.path());
    let tools = copy_tools("{material}");
    let run = |materials: &[&str], stop_at: usize| {
        let materials: Vec<String> = materials.iter().map(|name| (*name).to_string()).collect();
        copy_to_materials(
            &vault,
            &tools,
            id,
            &source,
            &materials,
            CopyControl { next: &mut |made| made < stop_at, current: &mut || true },
        )
    };

    let stopped = run(&["Sapphire", "Spinel"], 1);
    assert_eq!((stopped.made.len(), stopped.refusal), (1, None));
    let refused = run(&["Sapphire", "Nowhere", "Spinel"], 9);
    assert_eq!(refused.made.len(), 1);
    assert!(refused.refusal.unwrap_or_default().contains("Nowhere"));
    assert_eq!(run(&["Sapphire"], 0), Copies::default());
    assert_eq!(run(&[], 9), Copies::default());
}

#[test]
fn a_video_copy_measures_its_own_curves() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let db = db();
    let mut source = drawn_video_job("clip");
    source.output = folder.path().join("clip").to_string_lossy().into_owned();
    if let JobKind::TiltVideo(video) = &mut source.kind {
        let flat = pleochroma_render_jobs::job::MetricCurvesData {
            brilliance: vec![0.5; 181],
            windowing: vec![0.25; 181],
            extinction: vec![0.125; 181],
        };
        video.set_curves(vec![flat.clone(), flat], FIGURE_MODEL_VERSION);
    }
    source.format = format_for(&source);
    let id = store(&db, &source);
    let db = Arc::new(Mutex::new(db));
    let vault = Vault::for_test(Arc::clone(&db), None);

    let copies = copy_to_materials(
        &vault,
        &copy_tools("gem"),
        id,
        &source,
        &["Sapphire".to_string()],
        CopyControl { next: &mut |_| true, current: &mut || true },
    );

    assert_eq!(copies.refusal, None);
    let (_, job) =
        load_from(&db.lock().expect("the vault"), copies.made[0].1).expect("loads");
    let video = job.video().expect("a video");
    assert!(video.curves.is_some());
    assert_eq!(video.more_curves.len(), 1);
    assert_eq!(video.curves_model, FIGURE_MODEL_VERSION);
    assert_eq!(job.validate(), Ok(()));
}

#[test]
fn the_checklist_follows_the_search() {
    let names = ["Quartz", "Ruby", "Sapphire"].map(String::from).to_vec();
    let mut dialog = Dialog::new(still_job("Stone"), names, vec!["Ruby".to_string()]);
    let row = |name: &str, ticked: bool| JobCopyChoice {
        name: name.into(),
        ticked,
    };
    let all = vec![
        row("Quartz", false),
        row("Ruby", true),
        row("Sapphire", false),
    ];
    for (query, expected) in [
        ("", all.clone()),
        ("  ", all),
        ("RU", vec![row("Ruby", true)]),
        ("xyz", Vec::new()),
    ] {
        dialog.query = query.to_string();
        assert_eq!(dialog.choices(), expected, "{query:?}");
    }
}

/// The check set's copies are the jobs the material edit makes, held in memory.
#[test]
fn a_copy_in_memory_is_the_job_the_dialog_would_make() {
    let temp = tempfile::tempdir().expect("a temporary settings folder");
    install_deps(EditDeps {
        render_ctx: Arc::new(Mutex::new(RenderContext::default())),
        settings_store: Arc::new(SettingsPersister::spawn(
            temp.path().join("settings.toml"),
            SettingsFile::default(),
        )),
    });
    let mut source = super::tests_material::still_job("Sapphire", false);
    source.label = "Pentalume \u{b7} check \u{b7} table up \u{b7} Daylight \u{b7} Sapphire".into();
    let wanted = ["Quartz", "Cubic Zirconia"].map(String::from);

    let copies = copies_of(&source, &wanted).expect("the copies are made");
    assert_eq!(copies.len(), 2);
    let mut tokens = vec![source.token.clone()];
    for (copy, material) in copies.iter().zip(&wanted) {
        assert!(
            copy.label.ends_with(&format!(" \u{b7} {material}")),
            "{}",
            copy.label
        );
        assert_eq!(&copy.scene.material.name, material);
        assert_eq!(&copy.design.material, material);
        assert_eq!(copy.validate(), Ok(()));
        tokens.push(copy.token.clone());
    }
    tokens.sort();
    tokens.dedup();
    assert_eq!(tokens.len(), 3);

    let refused = copies_of(&source, &["Nowhere".to_string()]).expect_err("no such material");
    assert!(refused.contains("Nowhere"), "{refused}");
    assert_eq!(copies_of(&source, &[]), Ok(Vec::new()));

    window_local::release_all();
    assert_eq!(
        copies_of(&source, &wanted[..1]),
        Err("Copy to Materials is not set up.".to_string())
    );
}

#[test]
fn placeholder_curves_have_one_full_set_per_axis() {
    let curves = placeholder_curves(2);
    assert_eq!(curves.len(), 2);
    for curve in &curves {
        assert_eq!(curve.brilliance.len(), 181);
        assert_eq!(curve.windowing.len(), 181);
        assert_eq!(curve.extinction.len(), 181);
    }
}

#[test]
fn a_run_that_stopped_leaves_only_the_missing_materials_ticked() {
    let names = ["Quartz", "Ruby", "Sapphire", "Spinel"]
        .map(String::from)
        .to_vec();
    let mut dialog = Dialog::new(still_job("Stone"), names.clone(), names[1..].to_vec());
    for made in [
        vec!["Ruby".to_string(), "Sapphire".to_string()],
        Vec::new(),
        vec!["Nowhere".to_string()],
    ] {
        dialog.untick(&made);
        assert_eq!(dialog.picked(), ["Spinel"], "{made:?}");
    }
}

#[test]
fn the_message_of_the_last_run_stands_before_the_previews() {
    let names = ["Quartz", "Spinel"].map(String::from).to_vec();
    let mut dialog = Dialog::new(still_job("Stone"), names, Vec::new());
    dialog.refusal = "r".to_string();
    assert_eq!(dialog.message(), "r");
    dialog.note = "n".to_string();
    assert_eq!(dialog.message(), "n");
    assert!(dialog.toggle("Spinel"));
    assert_eq!(dialog.message(), "r");
    dialog.note = "n".to_string();
    assert!(!dialog.toggle("Nowhere"));
    assert_eq!(dialog.message(), "n");
}

/// The picked list follows the checklist order whatever order the ticks came in, and the source's
/// material is the job's own.
#[test]
fn the_dialog_lists_picked_materials_in_checklist_order() {
    let names = vec![
        "Quartz".to_string(),
        "Sapphire".to_string(),
        "Spinel".to_string(),
    ];
    let dialog = Dialog::new(
        still_job("Stone"),
        names,
        vec!["Spinel".to_string(), "Quartz".to_string()],
    );
    assert_eq!(dialog.picked(), vec!["Quartz", "Spinel"]);
    assert_eq!(
        dialog.source_material(),
        still_job("Stone").scene.material.name
    );
}
