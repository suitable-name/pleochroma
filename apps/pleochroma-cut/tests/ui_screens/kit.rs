//! The shot context and the driving helpers every shot shares: launching the app on the
//! library copy, waiting for long work and for the picture, finding elements, the pictures of
//! the inspector and of popups, the privacy scan.

use crate::{
    config::{Config, MISSING_LIBRARY},
    frame::{Pane, ScreenRect, find_inherits, rect_of},
    support::{
        Ctx, ElementHandle, WindowView,
        app::{pump, wait_until},
        library_source::relaunch_with_database,
        query::is_clickable_role,
        reach,
    },
};
use pleochroma_cut::{
    ActivityModel, BatchModel, CuttingModeModel, EditorModel, LibraryModel, MainWindow,
    RemoteWorkerModel, SettingsModel, SolidPreviewModel, ViewportModel,
    harness_privacy, harness_support,
};
use pleochroma_cut_test_support::{
    screen_rect::{self, Rect},
    screens_gate,
    shot_rules::{AcceptedTrace, LiveRender, LiveTrace, LiveTraceWatch, picture_needs},
    stall_watch::StallWatch,
};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{PointerEventButton, WindowEvent},
};
use std::time::{Duration, Instant};
use uiprobe::screenshot::{self, Shot};

/// The main window's logical size in every shot.
pub const MAIN_SIZE: (u32, u32) = (1920, 1152);
/// Physical pixels per logical pixel (`HiDPI` shots).
pub const SCALE: f32 = 2.0;
/// The window's logical size in the `_640` shots, the smallest size the app is designed for.
pub const SMALL_SIZE: (u32, u32) = (640, 480);
/// The narrowest window that still has room for the open figures card: 640 px wide.
pub const NARROW_SIZE: (u32, u32) = (640, 900);
/// The main window's logical size in the wide shots of the Paths view.
pub const WIDE_SIZE: (u32, u32) = (1440, 900);
/// The path cache folder the Preferences shots show: the app's Linux default, without a user
/// name.
pub const NEUTRAL_RENDER_CACHE: &str = "~/.config/pleochroma-cut/render_cache";
/// The least height of the inspector's shown part in a picture, logical pixels.
const MIN_INSPECTOR_PX: f32 = 150.0;
/// The scroll area of the Tiers tab's dock (`editor_view.slint`).
pub const DOCK_SCROLL: &str = "EditorView::dock_scroll";
/// The scroll area of the inspector's tab body (`editor_inspector.slint`).
pub const INSPECTOR_SCROLL: &str = "EditorInspector::inspector_scroll";
/// How long long work must stay finished before it counts as finished.
const MIN_SETTLE: Duration = Duration::from_millis(1500);
/// The bound of a wait for long work that keeps moving.
const LONGEST_WAIT: Duration = Duration::from_secs(3600);
/// How long the library copy may take to list its first design.
const LIBRARY_LOAD_SECS: u64 = 120;

/// Whether the element is a control a click activates (a button, tab, radio button ...).
#[must_use]
pub fn clickable(element: &ElementHandle) -> bool {
    element.accessible_role().is_some_and(is_clickable_role)
}

/// Activates the first clickable element labelled `label`; whether there was one.
#[must_use]
pub fn click_first(view: &WindowView, label: &str) -> bool {
    view.by_label(label)
        .into_iter()
        .find(clickable)
        .is_some_and(|element| {
            element.invoke_accessible_default_action();
            true
        })
}

/// Activates the last clickable element labelled `label` (an overlay comes after the window's
/// own content); whether there was one.
#[must_use]
pub fn click_last(view: &WindowView, label: &str) -> bool {
    view.by_label(label)
        .into_iter()
        .rev()
        .find(clickable)
        .is_some_and(|element| {
            element.invoke_accessible_default_action();
            true
        })
}

/// Moves the pointer to the middle of `element`, so its hover state shows.
pub fn hover_over(window: &slint::Window, element: &ElementHandle) {
    let (x, y) = Rect::of(element).center();
    window.dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(x, y),
    });
    pump(120);
}

/// Presses and releases the left button in the middle of `element`.
pub fn press_on(window: &slint::Window, element: &ElementHandle) {
    let (x, y) = Rect::of(element).center();
    let position = LogicalPosition::new(x, y);
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
    window.dispatch_event(WindowEvent::PointerReleased {
        position,
        button: PointerEventButton::Left,
    });
    pump(120);
}

/// Resizes a window to `logical` pixels at [`SCALE`] and lets the layout follow.
pub fn size_window<C: ComponentHandle>(component: &C, logical: (u32, u32)) {
    screenshot::set_window_size(component.window(), logical, SCALE);
    pump(300);
}

/// Opens a folded figures card with its own button (on a view under 900 px it starts folded,
/// whatever the preference says) and waits until the card is open.
///
/// # Errors
///
/// The card does not open.
pub fn unfold_card(sc: &Sc<'_, '_>) -> Result<(), String> {
    if click_first(&sc.view(), "Show Figures") {
        pump(500);
    }
    reach("the open figures card", Duration::from_secs(5), || {
        sc.view().try_find("Fold Figures").is_some()
    })
}

/// A narrow window of `size` with the side panel folded: the panel lies under the picture
/// there and leaves it no room for a card.
pub fn narrow_on_picture(sc: &Sc<'_, '_>, size: (u32, u32)) {
    size_window(sc.ctx.app.ui(), size);
    sc.fold_panel();
    pump(500);
}

/// What shows of the inspector in the Tiers tab's dock.
///
/// # Errors
///
/// The dock or the inspector is not on screen, or less than [`MIN_INSPECTOR_PX`] of it shows.
pub fn inspector_crop(sc: &Sc<'_, '_>) -> Result<Rect, String> {
    let ui = sc.ui();
    let pane = Pane::by_id(&ui, "MainWindow", DOCK_SCROLL)?;
    screen_rect::shown_part(
        "the inspector",
        rect_of(&sc.view(), "EditorInspector")?,
        pane.rect(),
        MIN_INSPECTOR_PX,
    )
}

/// The inspector as far as the dock shows it, cropped out of the window.
///
/// # Errors
///
/// As [`inspector_crop`], private text is visible, or the capture fails.
pub fn inspector_shot(sc: &Sc<'_, '_>) -> Result<Shot, String> {
    let shot = sc.snap_aside()?;
    Ok(inspector_crop(sc)?.crop(&shot))
}

/// Whether a "Path tracing" activity is running in `ui`.
#[must_use]
pub fn trace_running(ui: &MainWindow) -> bool {
    ui.global::<ActivityModel>()
        .get_activities()
        .iter()
        .any(|activity| activity.kind.as_str() == "trace")
}

/// The effective Local choice also covers a window with no remote worker configured.
fn local_live_compute(ui: &MainWindow) -> bool {
    ui.global::<SettingsModel>().get_live_compute_effective_index() == 0
}

fn live_render(ui: &MainWindow) -> LiveRender {
    let viewport = ui.global::<ViewportModel>();
    LiveRender {
        has_picture: viewport.get_has_render(),
        current: harness_support::traced_picture_current(),
        running: trace_running(ui),
        done: viewport.get_render_samples_done(),
        target: viewport.get_render_samples_target(),
    }
}

fn local_live_trace(ui: &MainWindow) -> LiveTrace {
    LiveTrace {
        display: live_render(ui),
        scene: harness_support::picture_scenes().map(|(current, _)| current),
        displayed_frame: harness_support::render_generation(),
        local: local_live_compute(ui),
        accepted: harness_support::verdicts::accepted_live_frame().map(|frame| AcceptedTrace {
            scene: frame.scene,
            frame: frame.frame,
            samples: frame.samples,
            target: frame.target,
            converged: frame.converged,
        }),
    }
}

/// Defines two shot functions from one `fn(&mut Sc, bool)`: `$full` at the normal window size
/// and `$small` with `small == true` (the function calls [`Sc::small`] when it is set).
macro_rules! sized_shots {
    ($doc:literal, $full:ident, $small:ident, $run:ident) => {
        crate::kit::sized_shots!(
            $doc,
            "The same state with the window at 640 x 480.",
            $full,
            $small,
            $run
        );
    };
    ($doc:literal, $small_doc:literal, $full:ident, $small:ident, $run:ident) => {
        #[doc = $doc]
        ///
        /// # Errors
        ///
        /// The state is not reached, or the capture fails.
        pub fn $full(sc: &mut crate::kit::Sc<'_, '_>) -> Result<uiprobe::screenshot::Shot, String> {
            $run(sc, false)
        }

        #[doc = $doc]
        ///
        #[doc = $small_doc]
        ///
        /// # Errors
        ///
        /// The state is not reached, or the capture fails.
        pub fn $small(
            sc: &mut crate::kit::Sc<'_, '_>,
        ) -> Result<uiprobe::screenshot::Shot, String> {
            $run(sc, true)
        }
    };
}
pub(crate) use sized_shots;

/// What a shot needs: the app (on the library copy) and the run's configuration.
pub struct Sc<'a, 'b> {
    /// The running app, the profile and the report.
    pub ctx: &'a mut Ctx<'b>,
    /// The run's configuration.
    pub cfg: &'a Config,
    /// The design the last [`Sc::select_design`] click is opening, for the exact waits.
    pub opening: std::cell::Cell<Option<crate::nav::Opening>>,
    /// Whether this launch renders with the raised quality of [`Sc::publish_quality`].
    pub quality_raised: std::cell::Cell<bool>,
    /// `SettingsModel.resolution_index` as the launch left it.
    pub first_resolution: std::cell::Cell<i32>,
}

impl Sc<'_, '_> {
    /// Shrinks the main window to [`SMALL_SIZE`] (the `_640` shots), at [`SCALE`].
    pub fn small(&self) {
        size_window(self.ctx.app.ui(), SMALL_SIZE);
    }

    /// [`Self::small`], then the picture's pane.
    ///
    /// At [`SMALL_SIZE`] the Design place shows one pane at a time: the side panel once a design
    /// is open, and the pane switch of the status strip picks the picture. A shot of something
    /// in the picture (the figures card, the side-by-side comparison) asks for that pane the way
    /// the switch does (`EditorModel.request_pane`).
    pub fn small_on_picture(&self) {
        self.small();
        pump(300);
        self.ui().global::<EditorModel>().invoke_request_pane(0);
        pump(300);
    }

    /// A strong handle on the main window.
    #[must_use]
    pub fn ui(&self) -> MainWindow {
        self.ctx.app.ui().clone_strong()
    }

    /// Records a line in the report that is not a finding.
    pub fn note(&mut self, text: impl Into<String>) {
        self.ctx.report.note(text);
    }

    /// Pumps until `condition` holds or `secs` of real time pass.
    pub fn wait(secs: u64, condition: impl FnMut() -> bool) -> bool {
        wait_until(Duration::from_secs(secs), condition)
    }

    /// Relaunches the app on a copy of the library, sizes the window for the shots, waits for
    /// the list and declines the start-up batch offers.
    ///
    /// # Errors
    ///
    /// No library is configured, the app does not start, or the list stays empty.
    pub fn prepare(&mut self) -> Result<(), String> {
        let library = self
            .cfg
            .library
            .clone()
            .ok_or_else(|| MISSING_LIBRARY.to_owned())?;
        relaunch_with_database(self.ctx, &library)?;
        self.quality_raised.set(false);
        self.first_resolution
            .set(self.ui().global::<SettingsModel>().get_resolution_index());
        size_window(self.ctx.app.ui(), MAIN_SIZE);
        self.close_gestures_card();
        let ui = self.ui();
        let listed = Self::wait(LIBRARY_LOAD_SECS, || {
            ui.global::<LibraryModel>().get_diagram_list().row_count() > 0
        });
        if !listed {
            return Err(format!(
                "the library copy lists no design after {LIBRARY_LOAD_SECS} s"
            ));
        }
        let batch = ui.global::<BatchModel>();
        // The offers may or may not come; a late one is dismissed before each capture.
        if Self::wait(2, || {
            batch.get_preview_visible() || batch.get_tilt_visible()
        }) {
            for _ in 0..3 {
                if batch.get_preview_visible() {
                    batch.invoke_preview_dismiss_offer();
                }
                if batch.get_tilt_visible() {
                    batch.invoke_tilt_dismiss_offer();
                }
                pump(200);
            }
        }
        pump(300);
        self.ctx.app.clear_notice();
        Ok(())
    }

    /// Opens the Paths view by the same transition as the segment.
    pub fn open_paths(&self) {
        pleochroma_cut::gui::harness_show_paths_view(&self.ui());
        pump(500);
    }

    /// Raises the live view to the configured sample count and the largest resolution, once per
    /// launch: only a shot that traces a picture needs them.
    pub fn publish_quality(&self) {
        if self.quality_raised.replace(true) {
            return;
        }
        self.apply_samples();
        self.apply_resolution();
        pump(300);
        self.ctx.app.clear_notice();
    }

    /// Renders the live view at the largest resolution pill (1920 x 1080) instead of the
    /// default 800 x 600: the shots are taken at [`SCALE`], where an 800 x 600 trace is
    /// stretched more than threefold and its noise shows as blocks.
    fn apply_resolution(&self) {
        let ui = self.ui();
        let settings = ui.global::<SettingsModel>();
        if settings.get_resolution_index() != 3 {
            settings.set_resolution_index(3);
            settings.invoke_resolution_changed(1920, 1080);
        }
    }

    /// Makes the live render's target the configured sample count (a power of two from 8 to
    /// 1024, the slider's range).
    fn apply_samples(&self) {
        let ui = self.ui();
        let exponent = self.cfg.spp.clamp(8, 1024).ilog2();
        let wanted = f32::from(u8::try_from(exponent).unwrap_or(8));
        let settings = ui.global::<SettingsModel>();
        if (settings.get_target_samples_exponent() - wanted).abs() > 0.4 {
            settings.set_target_samples_exponent(wanted);
            settings.invoke_target_samples_changed(i32::from(u8::try_from(exponent).unwrap_or(8)));
        }
    }

    /// Marks the gestures card ("IN THE VIEW") as seen, so that it is on no picture.
    ///
    /// The model's flag closes a card that was not touched; the callback also writes the
    /// settings of the harness profile, a throw-away copy.
    fn close_gestures_card(&self) {
        let ui = self.ui();
        let viewport = ui.global::<ViewportModel>();
        viewport.invoke_gestures_seen_set(true);
        viewport.set_gestures_seen(true);
        pump(300);
    }

    /// Waits (real time) for long work: `read` says whether it is done and how far it is.
    ///
    /// The wait goes on while the mark changes and gives up when it stands still for the
    /// configured timeout.
    ///
    /// # Errors
    ///
    /// The work stood still, or did not end within an hour; the message holds the last mark.
    pub fn until_done(
        &self,
        what: &str,
        mut read: impl FnMut() -> (bool, String),
    ) -> Result<(), String> {
        let started = Instant::now();
        StallWatch::new(MIN_SETTLE, self.cfg.render_timeout).run(
            what,
            LONGEST_WAIT,
            &mut || started.elapsed(),
            &mut || {
                pump(10);
                std::thread::sleep(Duration::from_millis(5));
            },
            &mut || {
                let (done, mark) = read();
                (
                    done,
                    harness_privacy::safe_text(&self.cfg.private_words, &mark, what),
                )
            },
        )
    }

    /// Waits until the traced live view shows the present scene with its target sample count.
    ///
    /// # Errors
    ///
    /// The render stands still, or never starts.
    pub fn wait_live(&self) -> Result<(), String> {
        let ui = self.ui();
        if local_live_compute(&ui) {
            return self.wait_local_live(&ui);
        }
        self.until_done("the live render", || {
            let live = live_render(&ui);
            let stage = ui.global::<ViewportModel>().get_render_progress_stage();
            let progress: Vec<f32> = ui
                .global::<ActivityModel>()
                .get_activities()
                .iter()
                .map(|row| row.progress)
                .collect();
            (live.finished(), live.mark(&stage, &progress))
        })?;
        pump(300);
        Ok(())
    }

    fn wait_local_live(&self, ui: &MainWindow) -> Result<(), String> {
        let started = Instant::now();
        let mut watch = LiveTraceWatch::new(MIN_SETTLE, self.cfg.render_timeout);
        let mut finished = || {
            let trace = local_live_trace(ui);
            watch.look(started.elapsed(), trace).map_err(|why| {
                let stage = ui.global::<ViewportModel>().get_render_progress_stage();
                let mark = trace.display.mark(&stage, &[]);
                let mark = harness_privacy::safe_text(
                    &self.cfg.private_words,
                    &mark,
                    "the live render",
                );
                format!("the live render: {why} (last: {mark}, accepted: {:?})", trace.accepted)
            })
        };
        loop {
            if finished()? {
                pump(300);
                if finished()? {
                    return Ok(());
                }
            }
            pump(10);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Waits until what the main window shows is drawn: the Solid picture or the Diagram at the
    /// size of its view, and the traced picture with all its samples.
    ///
    /// # Errors
    ///
    /// One of them does not come.
    pub fn settle_picture(&self) -> Result<(), String> {
        let ui = self.ui();
        let shown = find_inherits(&self.view(), "SolidViewportView").is_some();
        let cutting = ui.global::<CuttingModeModel>();
        let needs = picture_needs(
            cutting.get_open(),
            shown,
            ui.global::<SolidPreviewModel>().get_view_mode(),
        );
        if cutting.get_open() {
            // The page asks for the picture of its step only once it has reported its size; the
            // wait below sees a picture that is already asked for.
            crate::support::reach("the picture of the step", Duration::from_secs(60), || {
                cutting.get_stone_drawn()
            })?;
        }
        if needs.solid {
            crate::support::settle_solid_view(&ui)?;
        }
        if needs.sized {
            self.settle_solid()?;
        }
        if needs.traced {
            self.wait_live()?;
        }
        Ok(())
    }

    /// Refuses a shot that would show private text.
    ///
    /// # Errors
    ///
    /// `view` shows the user's name or part of a profile path.
    pub fn privacy(&self, view: &WindowView) -> Result<(), String> {
        // The model strings supplement the view for text with no accessible element.
        let texts = screens_gate::texts_to_check(&view.name, harness_support::view_texts(view), || {
            self.model_texts()
        });
        screens_gate::refuse_private(
            &view.name,
            &texts,
            |text, place| self.cfg.private_finding(text, place),
        )
    }

    /// The strings of the main window's models that a visible text shows, for text that no
    /// element carries: the library's status line, search text and import result, the editor's
    /// last saved path and the status of its solvers, and the names, address summaries and
    /// status texts of the remote workers.
    fn model_texts(&self) -> Vec<String> {
        let ui = self.ui();
        let library = ui.global::<LibraryModel>();
        let editor = ui.global::<EditorModel>();
        let worker = ui.global::<RemoteWorkerModel>();
        screens_gate::non_blank([
            library.get_status_message().to_string(),
            library.get_search_text().to_string(),
            library.get_import_result_text().to_string(),
            editor.get_last_saved_path().to_string(),
            editor.get_optimize_status().to_string(),
            editor.get_deep_solve_status().to_string(),
            editor.get_deep_solve_hint().to_string(),
            worker.get_pair_name().to_string(),
            worker.get_pair_address_summary().to_string(),
            worker.get_pair_error().to_string(),
            worker.get_endpoint_address_summary().to_string(),
            worker.get_rediscovery_status().to_string(),
            worker.get_mirror_status_text().to_string(),
            worker.get_claimed_address().to_string(),
            worker.get_served_by_worker_name().to_string(),
        ])
    }

    /// Waits for the picture ([`Self::settle_picture`]), then captures the main window as
    /// [`Self::snap_aside`] does.
    ///
    /// # Errors
    ///
    /// The picture does not come, private text is visible, or the capture fails.
    pub fn snap_main(&self) -> Result<Shot, String> {
        self.ctx.app.clear_notice();
        self.dismiss_unasked();
        self.settle_picture()?;
        self.capture()
    }

    /// Captures the main window without waiting for its picture. For a crop that holds nothing
    /// of the picture: a dialog's card, the side panel, the inspector.
    ///
    /// # Errors
    ///
    /// Private text is visible, or the capture fails.
    pub fn snap_aside(&self) -> Result<Shot, String> {
        self.capture()
    }

    /// Hides the toast, closes the dialogs no shot asks for, checks the privacy rule and
    /// captures the main window.
    fn capture(&self) -> Result<Shot, String> {
        self.ctx.app.clear_notice();
        self.dismiss_unasked();
        pump(150);
        let view = self.ctx.app.main_view();
        self.privacy(&view)?;
        let ui = self.ctx.app.ui();
        harness_support::scan_shown_windows(ui, &self.cfg.private_words)?;
        screenshot::capture(ui.window())
    }

    /// Closes what can open by itself during a shot and is never part of one: the start-up
    /// batch offers, which can arrive after [`Self::prepare`] stopped waiting for them, and the
    /// anchor explainer a failed solve opens once per session. Their scrim would dim the shot.
    fn dismiss_unasked(&self) {
        let ui = self.ui();
        let batch = ui.global::<BatchModel>();
        if batch.get_preview_visible() {
            batch.invoke_preview_dismiss_offer();
        }
        if batch.get_tilt_visible() {
            batch.invoke_tilt_dismiss_offer();
        }
        let editor = ui.global::<EditorModel>();
        if editor.get_anchor_explainer_open() {
            editor.set_anchor_explainer_open(false);
        }
    }

    /// [`Self::snap_aside`], cropped to the popup that is open on top of the main window.
    ///
    /// # Errors
    ///
    /// No popup is open, private text is visible, or the capture fails.
    pub fn snap_popup(&self) -> Result<Shot, String> {
        let shot = self.snap_aside()?;
        let place = harness_support::open_popup(self.ctx.app.ui().window())
            .ok_or_else(|| "no popup is open".to_owned())?;
        let (x, y, w, h) = place.on_window();
        Ok(Rect { x, y, w, h }.crop(&shot))
    }

    /// Checks the privacy rule and captures a secondary window.
    ///
    /// # Errors
    ///
    /// Private text is visible, or the capture fails.
    pub fn snap_window<C: ComponentHandle>(
        &self,
        name: &str,
        component: &C,
    ) -> Result<Shot, String> {
        pump(150);
        let view = WindowView::of(name, component);
        self.privacy(&view)?;
        screenshot::capture(component.window())
    }

    /// The main window as a queryable view.
    #[must_use]
    pub fn view(&self) -> WindowView {
        self.ctx.app.main_view()
    }
}
