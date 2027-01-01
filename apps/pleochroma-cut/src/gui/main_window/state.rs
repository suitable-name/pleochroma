//! The window's shared state: the design library, the Solid viewport's handles, the
//! persisted settings and the background render thread with its UI-thread receivers.

use super::custom_catalog::{CustomCatalog, publish_custom_catalog, read_custom_catalog};
use crate::gui::messages::MessageKind;
use crate::settings::persist::SaveNews;
use crate::{
    LibrarySessionModel, MainWindow, RemoteWorkerModel, ViewportModel,
    bridge::render_thread::{
        GPU_PREPARING_STATUS, RenderContext, ViewFigures, newest_only, spawn_render_thread,
    },
    gui::{
        remote::refresh_remote_ui,
        rough_colour::store::prune_orphans,
        show_toast,
        solid_preview::{
            diagram_wiring::{self, DiagramShown},
            preview_state::{
                DEFAULT_MESH_BOUNDING_RADIUS, FacetOwners, FrameGeometry, PickBuffer,
                SolidLastSolved, SolidPreviewState,
            },
        },
        solid_sink::SlintSolidSink,
        startup_settings::{
            OwnMaterialsAtStart, apply_loaded_settings, refresh_lighting_preset_options,
            stores_fallback,
        },
    },
    settings::{self, SettingsPersister, model::normalization::Corrections},
};
use pleochroma::color::metrics::{AsetAreaShares, GemOpticalMetrics};
use pleochroma_editor::figure_limits::{EXTINCTION_FLAG_PCT, WINDOWING_FLAG_PCT};
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::sync::{Arc, Mutex, Weak};

/// The Solid viewport's shared handles, created together by [`create_solid_view`] and
/// handed to the callbacks that read or write them.
pub(super) struct SolidView {
    /// The last rendered frame's per-pixel facet-picking buffer.
    pub(super) pick: Arc<Mutex<Option<PickBuffer>>>,
    /// The most-recent-resolved-mast cache.
    pub(super) last_solved: SolidLastSolved,
    /// The Solid view's facet id -> hover-text table.
    pub(super) hover_text: Arc<Mutex<Arc<Vec<String>>>>,
    /// The Solid view's facet id -> owning flat and concave tier tables.
    pub(super) facet_owners: Arc<Mutex<Arc<FacetOwners>>>,
    /// The frame on screen's mesh geometry, camera pose and raster size.
    pub(super) geometry: Arc<Mutex<Option<FrameGeometry>>>,
    /// The current solid's own bounding radius.
    pub(super) mesh_bounding_radius: Arc<Mutex<f64>>,
    /// The Design picture's solid-inspection preview controller.
    pub(super) preview_state: Arc<SolidPreviewState>,
}

/// What background readers can reopen, taken from the handle that actually opened.
pub(super) fn library_path_to_remember(db: &Database) -> Option<String> {
    db.path().map(str::to_owned)
}

/// Creates the Solid viewport's shared handles and its preview controller, and wires the
/// Diagram mode's hover/click callbacks onto them.
pub(super) fn create_solid_view(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
) -> SolidView {
    // The Design picture's solid-inspection preview controller (`gui::solid_preview::preview_state`).
    // Its worker thread starts on the first `request_redraw`, so a session that never opens the
    // Solid view never pays for one.
    //
    // The last frame's facet-picking buffer and the most-recently-resolved mast. Written by
    // `SlintSolidSink::apply` and read by the editor's hover, click and edit callbacks; plain
    // shared handles, so the sink can write them from the worker's callback.
    let solid_pick: Arc<Mutex<Option<PickBuffer>>> = Arc::new(Mutex::new(None));
    let solid_last_solved: SolidLastSolved = Arc::new(Mutex::new(None));
    // Diagram mode's own diagram on screen (its facet, tooth and panel answers with the labels
    // and owners of the same stone), kept apart from the Solid view's (see `SlintSolidSink`).
    let diagram_shown: DiagramShown = Arc::new(Mutex::new(None));
    // The Solid view's facet id -> hover-text and owning-tier tables, from every frame. Read by
    // the hover and click callbacks in `gui::editor::callbacks::tier_actions::solid_picking`
    // through `SolidPickState`.
    let solid_hover_text: Arc<Mutex<Arc<Vec<String>>>> = Arc::default();
    let solid_facet_owners: Arc<Mutex<Arc<FacetOwners>>> = Arc::default();
    // The current solid's bounding radius, written by each frame (`SlintSolidSink::apply`) and
    // read by the camera's orbit-zoom clamp and "Fit" pose. Starts at the frame fallback.
    let mesh_bounding_radius: Arc<Mutex<f64>> = Arc::new(Mutex::new(DEFAULT_MESH_BOUNDING_RADIUS));
    // The frame on screen's mesh geometry, camera pose and raster size, written with
    // `solid_pick` and read by the manipulation handles through `SolidPickState::geometry`.
    let solid_geometry: Arc<Mutex<Option<FrameGeometry>>> = Arc::new(Mutex::new(None));
    // The sink is built first and the controller takes it, so the sink learns its controller
    // afterwards (`SlintSolidSink::preview_state`).
    let sink_preview_state: Arc<Mutex<std::sync::Weak<SolidPreviewState>>> =
        Arc::new(Mutex::new(std::sync::Weak::new()));
    let solid_preview_state = SolidPreviewState::new(Arc::new(SlintSolidSink {
        preview_state: Arc::clone(&sink_preview_state),
        ui: ui.as_weak(),
        pick: Arc::clone(&solid_pick),
        last_solved: Arc::clone(&solid_last_solved),
        diagram: Arc::clone(&diagram_shown),
        hover_text: Arc::clone(&solid_hover_text),
        facet_owners: Arc::clone(&solid_facet_owners),
        render_ctx: Arc::clone(render_ctx),
        mesh_bounding_radius: Arc::clone(&mesh_bounding_radius),
        geometry: Arc::clone(&solid_geometry),
    }));
    *sink_preview_state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::downgrade(&solid_preview_state);
    // The pointer is mapped onto the raster of the frame the sink last stored.
    solid_preview_state.attach_frame_geometry(Arc::clone(&solid_geometry));
    // Diagram mode's hover and click callbacks. Unlike the Solid view's, they need no
    // `gui::editor` access (see `solid_preview::diagram_wiring`); they drive
    // `SolidPreviewState::request_facet_overlay`.
    diagram_wiring::setup_diagram_hover_and_click_callbacks(
        ui,
        &diagram_shown,
        &solid_preview_state,
    );
    // Double-click on a diagram panel: enlarge it, or go back to all three.
    diagram_wiring::setup_diagram_double_click_callback(ui, &diagram_shown);
    SolidView {
        pick: solid_pick,
        last_solved: solid_last_solved,
        hover_text: solid_hover_text,
        facet_owners: solid_facet_owners,
        geometry: solid_geometry,
        mesh_bounding_radius,
        preview_state: solid_preview_state,
    }
}

/// Loads the custom gemstone materials from the library into the render context and the
/// material picker, drops the side rows whose owner is gone, and says what could not be read.
pub(super) fn apply_custom_materials(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) -> OwnMaterialsAtStart {
    // Synchronous: `apply_loaded_settings` looks the stored material choice up in
    // `RenderContext::custom_materials`, so the rows must be in first. The library list and
    // filter options load on a worker instead (`load_filter_options_and_initial_list`).
    crate::gui::rough_colour::material_zones::register_vault(db);
    // A relative-to-stone material is scaled to the width of the stone on the picture (0 at
    // start-up: the default); publishing sizes the list for the render context's width, and
    // `material_zones::size_relative_materials` does so again when the width changes.
    let width_mm = f64::from(crate::gui::render::stone_width::shown_width(render_ctx));
    let guard = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Err(error) = prune_orphans(&guard) {
        tracing::warn!("Rough color: orphaned rows were not pruned: {error:#}");
    }
    let read = read_custom_catalog(&guard, width_mm);
    drop(guard);
    let (catalog, own, failure) = match read {
        Ok(catalog) => {
            let own = OwnMaterialsAtStart {
                read_failed: false,
                damaged: catalog.damaged.clone(),
            };
            (catalog, own, None)
        }
        Err(error) => {
            tracing::warn!("The own materials could not be read: {error:#}");
            let own = OwnMaterialsAtStart {
                read_failed: true,
                damaged: Vec::new(),
            };
            let said = format!(
                "Your own materials could not be read: {error:#}. They are missing from the \
                 lists until the next start."
            );
            // The empty catalog is published too: until then the picker holds no material.
            (CustomCatalog::default(), own, Some(said))
        }
    };
    let embedded = crate::gui::editor::native_io::embedded_material_aliases();
    publish_custom_catalog(ui, render_ctx, &embedded, catalog);
    if let Some(said) = failure {
        show_toast(ui, &said, MessageKind::Error);
    }
    own
}

/// Loads the persisted settings and starts the debounced settings writer.
pub(super) fn load_settings(ui: &MainWindow) -> anyhow::Result<Arc<SettingsPersister>> {
    let settings_path = settings::store::default_settings_path();
    // Copies the legacy settings only into an absent destination before classifying it.
    settings::store::migrate_legacy_settings_if_needed(&settings_path);
    let (settings_store, outcome, corrections) =
        SettingsPersister::load_for_session(settings_path.clone())
            .map_err(|error| anyhow::anyhow!("Could not start the settings writer: {error}"))?;
    let settings_store = Arc::new(settings_store);
    if let Some(notice) = corrections_notice(&corrections) {
        ui.global::<crate::SettingsRecoveryModel>()
            .set_corrections(notice.into());
    }
    SettingsPersister::install_for_this_thread(&settings_store);
    // A save that fails (a read-only folder, a full disk) or holds something back is shown,
    // not only logged.
    let notice = super::settings_recovery::RecoveryNotice::new(settings_path);
    let failures = ui.as_weak();
    let told = notice.clone();
    // Weak: the writer keeps the handler, so a strong handle would keep it alive for ever.
    let persister = Arc::downgrade(&settings_store);
    settings_store.set_news_handler(move |news| {
        let notice = told.clone();
        let persister = persister.clone();
        let _ = failures.upgrade_in_event_loop(move |ui| {
            show_save_news(&ui, &news, &notice, &persister);
        });
    });
    super::settings_recovery::wire(ui, &settings_store, notice, outcome);
    Ok(settings_store)
}

/// The text and kind of the message for what a save had to tell; `None` for the news that the
/// recovery notice shows.
fn save_news_message(news: &SaveNews) -> Option<(&str, MessageKind)> {
    match news {
        SaveNews::Failed(sentence) => Some((sentence, MessageKind::Error)),
        SaveNews::NotAsAsked(sentence) => Some((sentence, MessageKind::Warning)),
        SaveNews::Stopped => Some((
            "Settings are no longer saved. Save your design and restart Pleochroma Cut.",
            MessageKind::Error,
        )),
        SaveNews::NeedsRecovery | SaveNews::Resumed => None,
    }
}

fn show_save_news(
    ui: &MainWindow,
    news: &SaveNews,
    notice: &super::settings_recovery::RecoveryNotice,
    settings: &Weak<SettingsPersister>,
) {
    match news {
        SaveNews::NeedsRecovery => {
            if let Some(settings) = settings.upgrade() {
                notice.needs_recovery(ui, &settings);
            }
        }
        SaveNews::Resumed => super::settings_recovery::resumed(ui),
        SaveNews::Failed(_) | SaveNews::NotAsAsked(_) | SaveNews::Stopped => {
            if let Some((text, kind)) = save_news_message(news) {
                show_toast(ui, text, kind);
            }
        }
    }
}

/// What the start says about the settings: the values that use their defaults, the copy of
/// the file as it was and the adjusted values, then each further sentence on a line of its
/// own. `None` when there is nothing to say.
fn corrections_notice(corrections: &Corrections) -> Option<String> {
    let mut sentences = Vec::new();
    if !corrections.unread().is_empty() {
        sentences.push(format!(
            "These settings could not be read and use their defaults: {}.",
            name_list(corrections.unread())
        ));
    }
    if let Some(path) = corrections.original() {
        sentences.push(format!("The original file is kept as {}.", path.display()));
    }
    if !corrections.adjusted().is_empty() {
        sentences.push(format!(
            "Adjusted settings: {}.",
            name_list(corrections.adjusted())
        ));
    }
    let mut lines = Vec::new();
    if !sentences.is_empty() {
        lines.push(sentences.join(" "));
    }
    lines.extend_from_slice(corrections.sentences());
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// The first eight names, and how many more there are.
fn name_list(names: &[String]) -> String {
    let shown = names.len().min(8);
    let mut list = names[..shown].join(", ");
    if shown < names.len() {
        use std::fmt::Write as _;
        let _ = write!(list, ", and {} more", names.len() - shown);
    }
    list
}

pub(super) fn apply_settings(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &SettingsPersister,
    own: &OwnMaterialsAtStart,
) {
    let loaded_settings = settings_store.snapshot();
    let replaced = apply_loaded_settings(ui, render_ctx, &loaded_settings, own);
    let may_exist = own.may_hold(&loaded_settings.settings.selected_material);
    let temporary = ui.global::<LibrarySessionModel>().get_temporary();
    if let Some(name) = replaced
        && stores_fallback(true, may_exist, temporary)
    {
        settings_store.update(|file| name.clone_into(&mut file.settings.selected_material));
    }
    refresh_lighting_preset_options(ui, &loaded_settings.presets);
    // Remote rendering: the "Remote coordinator" form and every transfer default,
    // restored from the last saved configuration (a legacy multi-worker list was already
    // folded into the single endpoint by `settings::store::load_for_session`).
    refresh_remote_ui(ui, loaded_settings.settings.remote.as_ref());
    ui.global::<RemoteWorkerModel>()
        .set_denoise_enabled(loaded_settings.settings.lighting_flags.denoise_enabled);
}

/// The Zones (ASET-style) bar parts of `shares` in percent: red, green, blue and dark (Leak plus
/// Lost), the order `ViewportModel.aset_shares` carries.
fn zone_parts(shares: &AsetAreaShares) -> [f32; 4] {
    [
        shares.red_pct,
        shares.green_pct,
        shares.blue_pct,
        shares.dark_pct(),
    ]
}

/// The line under the zones legend that splits the Dark share, as the card prints it:
/// `Dark = Leak 9 % + Lost 12 %`.
fn zone_split_text(shares: &AsetAreaShares) -> String {
    format!(
        "Dark = Leak {:.0} % + Lost {:.0} %",
        shares.leak_pct, shares.lost_pct
    )
}

/// The Zones (ASET-style) line of the copied figures text:
/// `Zones (ASET-style): Red 44.0% · Green 19.0% · Blue 16.1% · Dark 20.9% (Leak 9.0%, Lost 11.9%)`.
fn zone_copy_line(shares: &AsetAreaShares) -> String {
    format!(
        "Zones (ASET-style): Red {:.1}% \u{b7} Green {:.1}% \u{b7} Blue {:.1}% \u{b7} Dark {:.1}% (Leak {:.1}%, Lost {:.1}%)",
        shares.red_pct,
        shares.green_pct,
        shares.blue_pct,
        shares.dark_pct(),
        shares.leak_pct,
        shares.lost_pct
    )
}

/// Pushes the Contrast figure and the Zones (ASET-style) shares to `ViewportModel`; `None` (not
/// measured) hides the Contrast row and the zones block. The shares model is replaced only when a
/// value changed, because one result after another often carries the same shares.
fn push_zone_figures(ui: &MainWindow, shares: Option<&AsetAreaShares>) {
    let viewport = ui.global::<ViewportModel>();
    let Some(shares) = shares else {
        viewport.set_contrast(-1.0);
        if viewport.get_aset_shares().row_count() != 0 {
            viewport.set_aset_shares(ModelRc::default());
            viewport.set_aset_split_text(slint::SharedString::new());
            viewport.set_aset_copy_text(slint::SharedString::new());
        }
        return;
    };
    viewport.set_contrast(shares.contrast);
    let parts = zone_parts(shares);
    let split = slint::SharedString::from(zone_split_text(shares));
    let copy = slint::SharedString::from(zone_copy_line(shares));
    let current = viewport.get_aset_shares();
    let unchanged = current.row_count() == parts.len()
        && viewport.get_aset_split_text() == split
        && viewport.get_aset_copy_text() == copy
        && parts.iter().enumerate().all(|(index, part)| {
            current
                .row_data(index)
                .is_some_and(|shown| shown.to_bits() == part.to_bits())
        });
    if !unchanged {
        viewport.set_aset_shares(ModelRc::new(VecModel::from(parts.to_vec())));
        viewport.set_aset_split_text(split);
        viewport.set_aset_copy_text(copy);
    }
}

/// Pushes one metrics update of the render thread to the UI: the figures, the zone figures and
/// the doubling.
fn push_viewport_metrics(ui: &MainWindow, metrics: &GemOpticalMetrics) {
    // A stone with no geometry has placeholder figures, not measurements: it is left in the
    // state the window starts in (zeros, no zone figures, no Doubling). The card reads
    // `figures_measured` (`view_card`) and prints none of the zeros.
    let measured = metrics.measured;
    let (brilliance_pct, windowing_pct, extinction_pct) = if measured {
        (
            metrics.brilliance_pct,
            metrics.windowing_pct,
            metrics.extinction_pct,
        )
    } else {
        (0.0, 0.0, 0.0)
    };
    // Fire can be measured where Scintillation alone could not.
    let fire_index = if metrics.fire_measured {
        metrics.fire_index
    } else {
        0.0
    };
    let scintillation_pct = if metrics.fire_and_scintillation_measured {
        metrics.scintillation_pct
    } else {
        0.0
    };
    ui.global::<ViewportModel>()
        .set_brilliance_pct(brilliance_pct);
    ui.global::<ViewportModel>().set_fire_index(fire_index);
    ui.global::<ViewportModel>()
        .set_scintillation_pct(scintillation_pct);
    ui.global::<ViewportModel>()
        .set_windowing_pct(windowing_pct);
    ui.global::<ViewportModel>()
        .set_extinction_pct(extinction_pct);
    push_zone_figures(ui, metrics.aset.as_ref().filter(|_| measured));
    crate::gui::render::crystal_axis_ui::push_doubling(
        ui,
        // Not a number: no Doubling row, instead of a measured-looking 0.0.
        if measured {
            metrics.doubling_arcmin
        } else {
            f32::NAN
        },
    );
}

mod view_card;

/// Puts one result of the view card on the window: its figures, then its words.
fn push_view_figures(ui: &MainWindow, figures: &ViewFigures) {
    push_viewport_metrics(ui, &figures.metrics);
    view_card::push_card_words(ui, figures);
}

/// The window's receiver of the view card's results: both paths of the render thread reach
/// the card through it. The card is written once for a result, and a result older than one
/// it has taken is dropped.
fn view_receiver() -> impl Fn(&MainWindow, ViewFigures) + Send + Clone + 'static {
    newest_only(push_view_figures)
}

#[cfg(feature = "ui-harness")]
mod harness_view;
#[cfg(not(feature = "ui-harness"))]
use self::view_receiver as render_thread_receiver;
#[cfg(feature = "ui-harness")]
use harness_view::render_thread_receiver;
#[cfg(feature = "ui-harness")]
pub use harness_view::{HarnessResult, HarnessViewReceiver, harness_push_view_metrics};

/// Gives the figures card the limits above which it flags Windowing and Extinction.
fn push_figure_flag_limits(ui: &MainWindow) {
    let viewport = ui.global::<ViewportModel>();
    viewport.set_windowing_flag_pct(WINDOWING_FLAG_PCT);
    viewport.set_extinction_flag_pct(EXTINCTION_FLAG_PCT);
}

/// Spawns the background spectral ray tracer and the UI-thread closures that receive its
/// frames, metrics and status texts.
pub(super) fn spawn_viewport_render_thread(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    push_figure_flag_limits(ui);
    crate::bridge::optical_overlay::setup(ui, render_ctx);
    // The GPU kernels compile in the background from now on, Ray-Traced first; the viewport
    // renders on the backends that build warms.
    crate::bridge::shader_cache::start(ui, render_ctx);
    // Spawn Background Multi-Threaded Physically Based Spectral Raytracer
    let ui_weak_render = ui.as_weak();
    let render_ctx_frame_push = render_ctx.clone();
    let started = spawn_render_thread(
        ui_weak_render,
        render_ctx.clone(),
        move |ui: &MainWindow,
              img: slint::SharedPixelBuffer<slint::Rgba8Pixel>,
              scene_generation: u64| {
            // Every frame is shown, even one whose scene generation has since moved on: during a
            // drag the generation changes faster than frames are traced, so dropping stale
            // frames would freeze the picture. The overlay keeps its own staleness gate. Only a
            // frame older than one already on screen (a late callback behind a newer remote
            // image) is dropped; the same gate records the frame as the
            // traced picture, with the arrangement of its own scene generation.
            if !crate::gui::solid_sink::note_traced_frame(
                ui,
                &render_ctx_frame_push,
                scene_generation,
            ) {
                return;
            }
            crate::bridge::optical_overlay::displayed(
                ui,
                &render_ctx_frame_push,
                scene_generation,
                img.width(),
                img.height(),
            );
            // The view's background takes the border color of the frame, so no bars show.
            crate::gui::render::backdrop_color::push_backdrop(
                ui,
                img.as_bytes(),
                img.width(),
                img.height(),
            );
            ui.global::<ViewportModel>()
                .set_render_image(crate::bridge::pixel_buffer::rgba_image(img));
            ui.global::<ViewportModel>().set_has_render(true);
            #[cfg(feature = "ui-harness")]
            crate::harness_support::note_frame_landed();
        },
        render_thread_receiver(),
        // Pushes `ViewportGpu`'s self-healing status text
        // (empty while healthy) to `ViewportModel.gpu_status_text` -- see
        // `spawn_render_thread`'s own `update_gpu_status` doc comment. Preparing the GPU
        // renderer is no fault, so it stays out of the graphics-status banner; the render stage
        // says the trace is being prepared.
        |ui: &MainWindow, text: slint::SharedString| {
            let shown = if text.as_str() == GPU_PREPARING_STATUS {
                slint::SharedString::new()
            } else {
                text
            };
            ui.global::<ViewportModel>().set_gpu_status_text(shown);
        },
        // Pushes why there is no picture to `ViewportModel.trace_refusal` (`LiveLoop::publish_refusal`).
        |ui: &MainWindow, text: slint::SharedString| {
            ui.global::<ViewportModel>().set_trace_refusal(text);
        },
        // Pushes the note of a valid picture to `ViewportModel.trace_note` (`LiveLoop::publish_notes`).
        |ui: &MainWindow, text: slint::SharedString| {
            ui.global::<ViewportModel>().set_trace_note(text);
        },
    );
    if let Err(error) = started {
        let what = "The live render could not start";
        let sentence = crate::gui::thread_start::refusal_sentence(what, &error);
        // There is no picture without this thread: the line that says why nothing is traced.
        let text = format!("{sentence} Restart the program to try again.");
        ui.global::<ViewportModel>().set_trace_refusal(text.into());
    }
}

#[cfg(test)]
mod library_path_tests {
    use super::*;

    /// The path the start remembers is the one the opened handle reports: none for an in-memory
    /// library.
    #[test]
    fn the_remembered_library_path_is_the_one_the_handle_reports() {
        let memory = Database::new(Some(":memory:")).expect("the in-memory library opens");
        assert_eq!(library_path_to_remember(&memory), None);

        // The library is declared after its folder, so it is closed before the folder goes.
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("library.sqlite");
        let on_disk = Database::new(path.to_str()).expect("the on-disk library opens");
        let remembered = library_path_to_remember(&on_disk).expect("a file handle has a path");
        assert_eq!(Some(remembered.as_str()), on_disk.path());
        assert!(remembered.ends_with("library.sqlite"), "{remembered}");
    }

    #[test]
    fn opening_the_library_remembers_the_opened_path() {
        let directory = tempfile::tempdir().unwrap();
        let wanted = directory.path().join("vault.sqlite");
        let db = super::super::library_session::open_original(&wanted).unwrap();
        super::super::remember_library_path(library_path_to_remember(&db));
        assert_eq!(super::super::db_path().as_deref(), db.path());
        super::super::remember_library_path(None);
        let inaccessible = directory.path();
        assert!(super::super::library_session::open_original(inaccessible).is_err());
        assert_eq!(super::super::db_path(), None);
    }
}

#[cfg(test)]
mod tests {
    use super::{Corrections, corrections_notice};
    use std::path::PathBuf;

    fn owned(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    fn corrections(unread: &[&str], original: Option<&str>, adjusted: &[&str]) -> Corrections {
        let mut all =
            Corrections::from_reading(owned(unread), Vec::new(), original.map(PathBuf::from));
        all.append(Corrections::from_reading(Vec::new(), owned(adjusted), None));
        all
    }

    #[test]
    fn the_notice_names_the_values_and_the_copy() {
        let full = corrections(
            &["settings.backdrop", "presets[8].exposure"],
            Some("/c/s.corrupt-1"),
            &["settings.exposure"],
        );
        assert_eq!(
            corrections_notice(&full).expect("a notice"),
            "These settings could not be read and use their defaults: settings.backdrop, \
             presets[8].exposure. The original file is kept as /c/s.corrupt-1. \
             Adjusted settings: settings.exposure."
        );
        assert_eq!(
            full.names(),
            ["settings.backdrop", "presets[8].exposure", "settings.exposure"]
        );
        assert_eq!(
            corrections_notice(&corrections(&["settings.backdrop"], None, &[])).as_deref(),
            Some("These settings could not be read and use their defaults: settings.backdrop.")
        );
        assert_eq!(
            corrections_notice(&corrections(&[], None, &["settings.exposure"])).as_deref(),
            Some("Adjusted settings: settings.exposure.")
        );
        assert_eq!(corrections_notice(&corrections(&[], None, &[])), None);
        let names: Vec<String> = (0..10).map(|n| format!("s.k{n}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let ten = corrections_notice(&corrections(&names, None, &[])).expect("a notice");
        assert!(ten.ends_with("s.k7, and 2 more."), "{ten}");
        let eight = corrections_notice(&corrections(&names[..8], None, &[])).expect("a notice");
        assert!(eight.ends_with("s.k7.") && !eight.contains("more"), "{eight}");
    }

    #[test]
    fn the_notice_joins_names_and_sentences() {
        let notice = |names: &[&str], sentences: &[&str]| {
            let mut report = Corrections::from_reading(Vec::new(), owned(names), None);
            for sentence in sentences {
                report.tell((*sentence).to_owned());
            }
            corrections_notice(&report)
        };
        let one = ["settings.exposure"];
        let adjusted = "Adjusted settings: settings.exposure.";
        assert_eq!(notice(&[], &[]), None);
        assert_eq!(notice(&one, &[]).as_deref(), Some(adjusted));
        assert_eq!(notice(&[], &["S."]).as_deref(), Some("S."));
        assert_eq!(notice(&one, &["S."]), Some(format!("{adjusted}\nS.")));
        assert_eq!(notice(&[], &["S.", "S2."]).as_deref(), Some("S.\nS2."));
        let names: Vec<String> = (0..10).map(|n| format!("s.k{n}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        assert_eq!(
            notice(&names, &[]),
            Some(format!(
                "Adjusted settings: {}, and 2 more.",
                names[..8].join(", ")
            ))
        );
    }
}

#[cfg(test)]
mod zone_tests {
    use super::*;

    fn shares(leak: f32, lost: f32) -> AsetAreaShares {
        AsetAreaShares {
            red_pct: 44.0,
            green_pct: 19.0,
            blue_pct: 16.0,
            leak_pct: leak,
            lost_pct: lost,
            contrast: 27.0,
        }
    }

    #[test]
    fn the_zone_bar_parts_end_with_the_dark_share() {
        let parts = zone_parts(&shares(9.0, 12.0));
        assert_eq!(parts, [44.0, 19.0, 16.0, 21.0]);
    }

    #[test]
    fn the_copy_line_carries_every_zone_with_one_decimal() {
        assert_eq!(
            zone_copy_line(&shares(9.04, 11.86)),
            "Zones (ASET-style): Red 44.0% \u{b7} Green 19.0% \u{b7} Blue 16.0% \u{b7} Dark 20.9% (Leak 9.0%, Lost 11.9%)"
        );
    }

    #[test]
    fn the_dark_split_line_reads_as_the_card_prints_it() {
        assert_eq!(
            zone_split_text(&shares(9.04, 11.86)),
            "Dark = Leak 9 % + Lost 12 %"
        );
    }
}

#[cfg(test)]
mod save_news_tests {
    use super::super::settings_recovery::{RESUMED, RecoveryNotice};
    use super::*;
    use crate::SettingsRecoveryModel;
    use pleochroma_cut_ui_units::on_ui_thread;

    #[test]
    fn each_kind_of_save_news_has_its_message() {
        let failed = SaveNews::Failed("x".into());
        assert_eq!(save_news_message(&failed), Some(("x", MessageKind::Error)));
        let held = SaveNews::NotAsAsked("y".into());
        assert_eq!(save_news_message(&held), Some(("y", MessageKind::Warning)));
        assert!(save_news_message(&SaveNews::NeedsRecovery).is_none());
        assert!(save_news_message(&SaveNews::Resumed).is_none());
    }

    #[test]
    fn the_message_of_a_dead_writer_says_what_to_do() {
        let said = "Settings are no longer saved. Save your design and restart Pleochroma Cut.";
        assert_eq!(
            save_news_message(&SaveNews::Stopped),
            Some((said, MessageKind::Error))
        );
    }

    #[test]
    fn a_question_without_a_writer_is_dropped() {
        on_ui_thread(|| {
            let ui = MainWindow::new().unwrap();
            let model = ui.global::<SettingsRecoveryModel>();
            let notice = RecoveryNotice::new("settings.toml".into());
            let gone = Weak::new();

            show_save_news(&ui, &SaveNews::NeedsRecovery, &notice, &gone);
            assert!(!model.get_notice_visible());
            assert!(!model.get_busy());
            assert_eq!(ui.get_toast_message(), "");

            model.set_notice_visible(true);
            show_save_news(&ui, &SaveNews::Resumed, &notice, &gone);
            assert_eq!(model.get_message(), RESUMED);
            assert_eq!(ui.get_toast_message(), "");
        });
    }
}
