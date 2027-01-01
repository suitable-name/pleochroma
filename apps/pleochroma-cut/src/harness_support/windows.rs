//! Every window of the app as the harness reaches it, and the one privacy check over all of them.
//!
//! The video harness uses [`scan_shown_windows`] for every check of what could be filmed or
//! saved: the health check of a step, each hold, the failure and
//! debug screenshots. There is one inventory, [`shown_windows`]; [`WINDOW_TYPES`] is checked
//! against the app's `.slint` sources, so a new window cannot be left out of it.

use super::{
    REGISTERED, holds::{Switch, SwitchHold}, paths_window, registered_drafts, survivors::Registered,
};
use crate::{
    MainWindow,
    bridge::render_thread::{PlanesOwner, RenderContext, held_stone_key},
    gui::solid_preview::preview_state::SolidPreviewState,
    harness_privacy::{self, ScreenGuard},
};
use pleochroma::{
    color::metrics::{OpticalImage, OpticalPixel},
    geometry::GpuFacetPlane,
};
use slint::{
    ComponentHandle,
    private_unstable_api::re_exports::{ItemRc, WindowInner},
};
use std::{
    cell::Cell,
    ops::ControlFlow,
    sync::{Arc, Mutex, Weak},
};
use uiprobe::view::WindowView;

#[cfg(test)]
mod tests;

/// The secondary windows the harness can reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecondaryWindow {
    /// The pop-out compare window.
    Compare,
    /// The Rough Planner window.
    RoughPlanner,
    /// The "Locate inclusion from photos" window.
    Locate,
    /// The camera-rig editor window.
    Rig,
    /// The rough color wizard.
    RoughColor,
    /// The help window.
    Help,
    /// The Color Pattern editor window.
    ColorPattern,
    /// The Material Reference window.
    MaterialReference,
    /// The popped-out Paths window.
    Paths,
}

impl SecondaryWindow {
    /// Every secondary window of the app: the inventory, in its order.
    pub const ALL: [Self; 9] = [
        Self::Help,
        Self::RoughPlanner,
        Self::RoughColor,
        Self::Compare,
        Self::Locate,
        Self::Rig,
        Self::ColorPattern,
        Self::MaterialReference,
        Self::Paths,
    ];

    /// The name of its `.slint` component.
    #[must_use]
    pub const fn type_name(self) -> &'static str {
        match self {
            Self::Compare => "CompareWindow",
            Self::RoughPlanner => "RoughPlannerWindow",
            Self::Locate => "LocateWindow",
            Self::Rig => "RigWindow",
            Self::RoughColor => "RoughColourWindow",
            Self::Help => "HelpWindow",
            Self::ColorPattern => "ColorPatternWindow",
            Self::MaterialReference => "MaterialReferenceWindow",
            Self::Paths => "PathsWindow",
        }
    }

    /// Its name in screenshot file names and the debug log.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Compare => "compare",
            Self::RoughPlanner => "rough-planner",
            Self::Locate => "locate",
            Self::Rig => "rig",
            Self::RoughColor => "rough-color",
            Self::Help => "help",
            Self::ColorPattern => "color-pattern",
            Self::MaterialReference => "material-reference",
            Self::Paths => "paths",
        }
    }

    /// What findings and errors call it.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Compare => "Compare",
            Self::RoughPlanner => "Rough Planner",
            Self::Locate => "Locate Inclusion",
            Self::Rig => "Camera Rig",
            Self::RoughColor => "Rough Color wizard",
            Self::Help => "Help",
            Self::ColorPattern => "Color Pattern",
            Self::MaterialReference => "Material Reference",
            Self::Paths => "Paths",
        }
    }

    /// The window with its element tree, when it is shown.
    #[must_use]
    pub fn shown_window(self) -> Option<ShownWindow> {
        match self {
            Self::Compare => self.entry(compare_window()),
            Self::RoughPlanner => self.entry(rough_planner_window()),
            Self::Locate => self.entry(locate_window()),
            Self::Rig => self.entry(rig_window()),
            Self::RoughColor => self.entry(rough_color_window()),
            Self::Help => self.entry(help_window()),
            Self::ColorPattern => self.entry(color_pattern_window()),
            Self::MaterialReference => self.entry(material_reference_window()),
            Self::Paths => self.entry(paths_window()),
        }
    }

    fn entry<C: ComponentHandle + 'static>(self, window: Option<C>) -> Option<ShownWindow> {
        entry(self.name(), self.label(), self.type_name(), window)
    }
}

thread_local! {
    static IGNORED_LIBRARY_OPENINGS: Cell<usize> = const { Cell::new(0) };
}

/// How many first-open replies reached a window after it closed the waiting library session.
#[must_use]
pub fn ignored_library_openings() -> usize {
    IGNORED_LIBRARY_OPENINGS.get()
}

pub fn note_ignored_library_opening() {
    IGNORED_LIBRARY_OPENINGS.set(ignored_library_openings() + 1);
}

/// Called by `gui::build_main_window` once the window's render context exists, before the
/// library is open: starts the window's registration and remembers the context weakly.
pub fn register_render_context(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let registered = Registered {
        database: Weak::new(),
        window: ui.as_weak(),
        drafts: None,
        render_ctx: Some(Arc::downgrade(render_ctx)),
        solid_preview: None,
        editor_state: None,
    };
    REGISTERED.with(|cell| *cell.borrow_mut() = Some(registered));
}

/// Where the render context of the window built last lives, to tell one context from
/// another; `None` without a window. UI thread only.
#[must_use]
pub fn render_context_address() -> Option<usize> {
    registered_render_context().map(|ctx| Arc::as_ptr(&ctx).addr())
}

/// Remembers the Solid preview controller without extending the life of its workers.
pub fn register_solid_preview(preview: &Arc<SolidPreviewState>) {
    REGISTERED.with(|cell| {
        if let Some(registered) = cell.borrow_mut().as_mut() {
            registered.solid_preview = Some(Arc::downgrade(preview));
        }
    });
}

/// How many holders pause the live view of the window built last
/// (`RenderContext::export_active_count`); `None` without a window. UI thread only.
#[must_use]
pub fn live_view_holds() -> Option<u32> {
    registered_render_context().map(|ctx| RenderContext::lock(&ctx).export_active_count)
}

/// Whether the live picture of the window built last is traced
/// (`RenderContext::suspend.tab_visible`); `None` without a window. UI thread only.
#[must_use]
pub fn live_view_traced() -> Option<bool> {
    registered_render_context().map(|ctx| RenderContext::lock(&ctx).suspend.tab_visible)
}

/// Whether the window still holds an export as running. UI thread only.
#[must_use]
pub fn export_queue_held() -> bool {
    crate::gui::harness_export_queue_held()
}

static SMALL_CPU_VIEWPORT_TRACE: Switch = Switch::new();

/// Allows a small local CPU viewport trace for the lifetime of the guard.
pub fn allow_small_cpu_viewport_trace() -> SwitchHold {
    SMALL_CPU_VIEWPORT_TRACE.hold()
}

pub fn small_cpu_viewport_trace_held() -> bool {
    SMALL_CPU_VIEWPORT_TRACE.is_on()
}

/// Whether the traced picture on screen is of the current scene.
///
/// A frame of an earlier scene, delivered late, is not; `false` without a window. UI thread
/// only.
#[must_use]
pub fn traced_picture_current() -> bool {
    registered_render_context()
        .is_some_and(|ctx| RenderContext::lock(&ctx).traced_picture_is_current())
}

/// The generation of the current scene and that of the newest traced frame shown; `None`
/// without a window. UI thread only.
#[must_use]
pub fn picture_scenes() -> Option<(u64, u64)> {
    registered_render_context().map(|ctx| RenderContext::lock(&ctx).picture_scenes())
}

pub use crate::gui::{CompareSurface, SettledCompareView, harness_settled_view as settled_compare_view};

/// Why the comparison's pictures are not those of its present view yet, or `None` when they are:
/// both sides solved, the newest pair on screen and, in a traced view, both sides traced. UI
/// thread only.
#[must_use]
pub fn comparison_unsettled() -> Option<String> {
    crate::gui::harness_compare_unsettled()
}

/// Puts `planes` in place of the ones the main window's stone is traced from and returns the
/// ones it held; `None` without a window. UI thread only.
///
/// An empty list is what the viewport holds for a design that does not solve.
#[must_use]
pub fn swap_viewport_planes(planes: Arc<Vec<GpuFacetPlane>>) -> Option<Arc<Vec<GpuFacetPlane>>> {
    let render_ctx = registered_render_context()?;
    let mut ctx = RenderContext::lock(&render_ctx);
    Some(std::mem::replace(&mut ctx.active_planes, planes))
}

/// Stops the last window's viewport even when its Close request was refused.
pub fn stop_registered_viewport() {
    if let Some(ctx) = registered_render_context() {
        RenderContext::stop(&ctx);
    }
}

/// The main window's render context, while the window lives.
fn registered_render_context() -> Option<Arc<Mutex<RenderContext>>> {
    REGISTERED.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|registered| registered.render_ctx.as_ref())
            .and_then(Weak::upgrade)
    })
}

/// What the editor's render traces now; `None` without a window. UI thread only.
///
/// The text holds the material's name, the design's own material when the render follows one,
/// the note of an unusable one and the names of the custom materials the render knows.
#[must_use]
pub fn render_material() -> Option<String> {
    let render_ctx = registered_render_context()?;
    let ctx = RenderContext::lock(&render_ctx);
    let custom: Vec<&str> = ctx
        .custom_materials
        .iter()
        .map(|material| material.name.as_str())
        .collect();
    let text = format!(
        "{}|{:?}|{:?}|{custom:?}",
        ctx.material_name, ctx.material_override, ctx.material_unresolved
    );
    drop(custom);
    drop(ctx);
    Some(text)
}

/// The refractive index (sodium D line) of the material the picture traces now; `None` without a
/// window or when nothing resolves. UI thread only.
#[must_use]
pub fn traced_refractive_index() -> Option<f64> {
    let render_ctx = registered_render_context()?;
    let material = RenderContext::lock(&render_ctx).base_material().cloned();
    material.map(|material| crate::bridge::preview_render::material_ri_at_sodium_d(&material))
}

/// Puts a diagnostic map of 2 x 1 pixels, as a finished pass leaves it, on the window built
/// last; `false` without a window. UI thread only.
///
/// The left pixel is all windowing, the right one all brilliance. Nothing else is computed.
#[must_use]
pub fn seed_optical_map() -> bool {
    let Some(render_ctx) = registered_render_context() else {
        return false;
    };
    let pixel = |classes| OpticalPixel {
        hits: 1,
        classes,
        ..OpticalPixel::default()
    };
    let (left, right) = (pixel([1, 0, 0, 0]), pixel([0, 0, 1, 0]));
    crate::bridge::optical_overlay::seed_map(
        &render_ctx,
        OpticalImage {
            width: 2,
            height: 1,
            samples: 1,
            fire_computed: false,
            scint_computed: false,
            energy_computed: false,
            origin: [0, 0],
            pixels: vec![left, right],
            total: left,
        },
    );
    true
}

/// What the main window's picture holds: the library row it belongs to (`None` for another
/// owner) and its stone key, as a figures result names it. UI thread only.
#[must_use]
pub fn held_stone() -> Option<(Option<i64>, String)> {
    let render_ctx = registered_render_context()?;
    let ctx = RenderContext::lock(&render_ctx);
    let row = match ctx.planes_owner {
        PlanesOwner::Catalogue { entry_id } => Some(entry_id),
        _ => None,
    };
    let held = (row, held_stone_key(&ctx));
    drop(ctx);
    Some(held)
}

/// Reports a `width` x `height` traced picture of the current scene as shown in `ui`.
///
/// A UI harness run traces nothing (`disable_viewport_rendering`), and the optical overlay
/// waits for the picture of the scene it maps. The overlay traces its own map; only the
/// picture's arrival is stood in for. Call it again after the scene changed. UI thread only.
pub fn land_beauty_frame(ui: &MainWindow, width: u32, height: u32) {
    let Some(render_ctx) = registered_render_context() else {
        return;
    };
    let generation = RenderContext::lock(&render_ctx).scene_generation();
    crate::bridge::optical_overlay::displayed(ui, &render_ctx, generation, width, height);
}

/// `window` when it is currently shown. Windows the app only hides when "closed" (compare,
/// planner, wizard) count as closed then; the others are dropped on close.
pub(super) fn shown<T: ComponentHandle>(window: Option<T>) -> Option<T> {
    window.filter(|w| w.window().is_visible())
}

/// A clone of the live compare window, or `None` when it was never created or is closed.
#[must_use]
pub fn compare_window() -> Option<crate::CompareWindow> {
    shown(crate::gui::harness_compare_window())
}

/// A clone of the live Rough Planner window, or `None` when never created or closed.
#[must_use]
pub fn rough_planner_window() -> Option<crate::RoughPlannerWindow> {
    shown(crate::gui::harness_planner_window())
}

/// A clone of the live locate window, or `None` when never created or closed.
#[must_use]
pub fn locate_window() -> Option<crate::LocateWindow> {
    shown(crate::gui::harness_locate_window())
}

/// A clone of the live rig window, or `None` when never created or closed.
#[must_use]
pub fn rig_window() -> Option<crate::RigWindow> {
    shown(crate::gui::harness_rig_window())
}

/// A clone of the live rough color wizard window, or `None` when never created or closed.
#[must_use]
pub fn rough_color_window() -> Option<crate::RoughColourWindow> {
    shown(crate::gui::rough_colour::wizard::host::harness_window())
}

/// A clone of the live help window, or `None` when never created or closed.
#[must_use]
pub fn help_window() -> Option<crate::HelpWindow> {
    shown(crate::gui::help::harness_window())
}

/// A clone of the live Material Reference window, or `None` when never created or closed.
#[must_use]
pub fn material_reference_window() -> Option<crate::MaterialReferenceWindow> {
    shown(crate::gui::harness_material_reference_window())
}

/// How often the Material Reference built its rows, asked for a page and built the weight
/// alone; `None` before it was first opened.
#[must_use]
pub fn material_reference_work() -> Option<(u32, u32, u32)> {
    crate::gui::harness_material_reference_work()
}

/// Tells the Material Reference that the custom materials or their colors changed.
pub fn material_reference_materials_changed() {
    crate::gui::harness_material_reference_materials_changed();
}

/// A clone of the live Color Pattern window, or `None` when never created or closed.
#[must_use]
pub fn color_pattern_window() -> Option<crate::ColorPatternWindow> {
    shown(registered_drafts().and_then(|drafts| crate::gui::harness_color_pattern_window(&drafts)))
}

/// Installs a synthetic two-zone model snapshot for the variant readback unit test.
#[cfg(test)]
pub fn seed_pattern_variant_readback_fixture(
    model: &crate::ColorPatternModel<'_>,
    row: i32,
    variants: [&str; 2],
    index: i32,
    caption: &str,
) {
    use crate::PatternZoneRow;
    use slint::{ModelRc, VecModel};

    model.set_zone_rows(ModelRc::new(VecModel::from(vec![
        PatternZoneRow { id: 21, name: "Core".into(), ..PatternZoneRow::default() },
        PatternZoneRow { id: 0, name: "Rim".into(), selected: true, ..PatternZoneRow::default() },
    ])));
    model.set_selected_row(row);
    model.set_variant_labels(ModelRc::new(VecModel::from(vec![
        "Custom color".into(),
        variants[0].into(),
        variants[1].into(),
    ])));
    model.set_variant_index(index);
    model.set_variant_caption(caption.into());
}

/// How many Stone renders the app's Color Pattern editor has asked for.
#[must_use]
pub fn color_pattern_renders() -> u32 {
    registered_drafts().map_or(0, |drafts| crate::gui::harness_color_pattern_renders(&drafts))
}

/// Opens the Color Pattern window on a seeded Watermelon pattern (solved colors, no vault row),
/// as the material dialog's Edit Pattern button would for a stored one.
pub fn open_color_pattern_window(ui: &crate::MainWindow) {
    if let Some(drafts) = registered_drafts() {
        crate::gui::harness_open_color_pattern(ui, &drafts);
    }
}

/// One main window's Color Pattern editor, as the harness drives it.
///
/// It is the window and the drafts
/// that hold its editor. [`Self::first`] is the app's window; [`Self::second`] is a further main
/// window (a bare `MainWindow` on the first one's vault) with editor state of its own.
pub struct PatternSide {
    ui: crate::MainWindow,
    drafts: crate::gui::HarnessDrafts,
}

impl PatternSide {
    /// The window the app built, while it lives.
    #[must_use]
    pub fn first() -> Option<Self> {
        let ui = REGISTERED.with(|cell| {
            cell.borrow()
                .as_ref()
                .and_then(|registered| registered.window.upgrade())
        })?;
        Some(Self {
            ui,
            drafts: registered_drafts()?,
        })
    }

    /// A second main window next to the first.
    #[must_use]
    pub fn second() -> Option<Self> {
        let first = Self::first()?;
        let drafts = crate::gui::harness_second_drafts(&first.drafts)?;
        let ui = crate::MainWindow::new().ok()?;
        Some(Self { ui, drafts })
    }

    /// Opens this window's Color Pattern editor on the seeded Watermelon pattern.
    pub fn open(&self) {
        crate::gui::harness_open_color_pattern(&self.ui, &self.drafts);
    }

    /// Closes this window's editor (and lets its session go).
    pub fn close(&self) {
        crate::gui::harness_close_color_pattern(&self.drafts);
    }

    /// This window's open Color Pattern window.
    #[must_use]
    pub fn window(&self) -> Option<crate::ColorPatternWindow> {
        shown(crate::gui::harness_color_pattern_window(&self.drafts))
    }
}

/// Whether the window exists and is visible.
#[must_use]
pub fn is_window_open(which: SecondaryWindow) -> bool {
    which.shown_window().is_some()
}

/// The component name of every `Window` the app declares, the main window first.
pub const WINDOW_TYPES: [&str; 10] = [
    "MainWindow",
    "HelpWindow",
    "RoughPlannerWindow",
    "RoughColourWindow",
    "CompareWindow",
    "LocateWindow",
    "RigWindow",
    "ColorPatternWindow",
    "MaterialReferenceWindow",
    "PathsWindow",
];

/// A live window component, whatever its type.
trait HasWindow {
    fn slint_window(&self) -> &slint::Window;
}

impl<C: ComponentHandle> HasWindow for C {
    fn slint_window(&self) -> &slint::Window {
        self.window()
    }
}

/// One shown window of the app.
pub struct ShownWindow {
    /// Its name in screenshot file names.
    pub name: &'static str,
    /// What findings and errors call it.
    pub label: &'static str,
    /// The element tree the privacy check reads (popups of the window included).
    pub view: WindowView,
    component: Box<dyn HasWindow>,
}

impl ShownWindow {
    /// The window itself, for a screenshot.
    #[must_use]
    pub fn window(&self) -> &slint::Window {
        self.component.slint_window()
    }
}

/// `window` as a [`ShownWindow`] when there is one.
fn entry<C: ComponentHandle + 'static>(
    name: &'static str,
    label: &'static str,
    type_name: &str,
    window: Option<C>,
) -> Option<ShownWindow> {
    let window = window?;
    Some(ShownWindow {
        name,
        label,
        view: WindowView::of(type_name, &window),
        component: Box::new(window),
    })
}

/// The main window and every secondary window of the app that is shown right now.
#[must_use]
pub fn shown_windows(ui: &MainWindow) -> Vec<ShownWindow> {
    let main = entry("main", "main", WINDOW_TYPES[0], Some(ui.clone_strong()));
    main.into_iter()
        .chain(
            SecondaryWindow::ALL
                .into_iter()
                .filter_map(SecondaryWindow::shown_window),
        )
        .collect()
}

/// The name of the window a pointer action went to.
///
/// The shown window that is `window`; else the main window for an action at the frame's origin;
/// else (an attached window's own handle) the only shown secondary window.
#[must_use]
pub fn window_name(shown: &[ShownWindow], window: &slint::Window, at_origin: bool) -> &'static str {
    if let Some(found) = shown.iter().find(|w| std::ptr::eq(w.window(), window)) {
        return found.name;
    }
    if at_origin {
        return "main";
    }
    let mut secondary = shown.iter().filter(|w| w.name != "main");
    match (secondary.next(), secondary.next()) {
        (Some(only), None) => only.name,
        _ => "secondary",
    }
}

/// Every label, description, placeholder text and field value of the elements of `view`.
#[must_use]
pub fn view_texts(view: &WindowView) -> Vec<String> {
    let mut texts = Vec::new();
    for element in view.elements() {
        for text in [
            element.accessible_label(),
            element.accessible_description(),
            element.accessible_placeholder_text(),
            element.accessible_value(),
        ]
        .into_iter()
        .flatten()
        {
            let text = text.to_string();
            if !text.trim().is_empty() {
                texts.push(text);
            }
        }
    }
    texts
}

/// What the privacy check read from one shown window.
#[derive(Clone, Debug)]
pub struct WindowReading {
    /// The window's name in a finding.
    pub label: &'static str,
    /// How many elements its tree has.
    pub elements: usize,
    /// How many elements each open popup of the window has.
    pub popups: Vec<usize>,
    /// Every text of its elements, open popups included.
    pub texts: Vec<String>,
}

/// Checks the windows in order and then the text of each message card.
///
/// # Errors
///
/// A window or popup that has no element to read, or the place that shows private text. The
/// sentence names the window and the kind of thing, never the text or the word.
pub fn privacy_verdict(
    words: &[String],
    windows: &[WindowReading],
    messages: &[String],
) -> Result<(), String> {
    for window in windows {
        let label = window.label;
        if window.elements == 0 {
            return Err(format!("the {label} window cannot be inspected"));
        }
        if window.popups.contains(&0) {
            return Err(format!("a popup of the {label} window cannot be inspected"));
        }
        let place = format!("the {label} window");
        let found = window
            .texts
            .iter()
            .find_map(|text| harness_privacy::finding(words, text, &place));
        if let Some(finding) = found {
            return Err(finding);
        }
    }
    messages
        .iter()
        .find_map(|text| harness_privacy::finding(words, text, "a message"))
        .map_or(Ok(()), Err)
}

/// The number of elements of each open popup of `window`.
fn popup_elements(window: &slint::Window) -> Vec<usize> {
    let inner = WindowInner::from_pub(window);
    let popups = inner.active_popups();
    popups
        .iter()
        .map(|popup| {
            let root = ItemRc::new_root(popup.component.clone());
            let mut found = 0;
            let mut count = |item: &ItemRc| {
                found += item.element_count().unwrap_or_default();
                ControlFlow::<()>::Continue(())
            };
            let _ = count(&root);
            let _ = root.visit_descendants(&mut count);
            found
        })
        .collect()
}

/// The shown windows, only when [`privacy_verdict`] passes over what they show.
///
/// Reads each window and every message before returning the windows for capture.
///
/// # Errors
///
/// The finding of [`privacy_verdict`].
pub fn scan_shown_windows(ui: &MainWindow, words: &[String]) -> Result<Vec<ShownWindow>, String> {
    let windows = shown_windows(ui);
    let readings: Vec<WindowReading> = windows
        .iter()
        .map(|window| WindowReading {
            label: window.label,
            elements: window.view.elements().len(),
            popups: popup_elements(window.window()),
            texts: view_texts(&window.view),
        })
        .collect();
    privacy_verdict(words, &readings, &super::shown_messages())?;
    Ok(windows)
}

/// The guard a recording asks before it writes a frame: [`scan_shown_windows`] of `ui`.
#[must_use]
pub fn screen_guard(ui: &MainWindow, words: &[String]) -> ScreenGuard {
    let ui = ui.as_weak();
    let words = words.to_vec();
    ScreenGuard::new(move || {
        let ui = ui
            .upgrade()
            .ok_or_else(|| "the main window is gone".to_owned())?;
        scan_shown_windows(&ui, &words).map(drop)
    })
}

/// One picture of every shown window, taken only after the privacy check passed. All are taken
/// before any is returned, so a later failure cannot leave a partial set.
///
/// # Errors
///
/// The finding of the check (with "failure screenshots skipped"), or `capture`'s own error.
pub fn capture_checked<P>(
    ui: &MainWindow,
    words: &[String],
    mut capture: impl FnMut(&ShownWindow) -> Result<P, String>,
) -> Result<Vec<(&'static str, P)>, String> {
    scan_shown_windows(ui, words)
        .map_err(|finding| format!("{finding}; failure screenshots skipped"))?
        .iter()
        .map(|window| Ok((window.name, capture(window)?)))
        .collect()
}

/// [`capture_checked`], then `reserve` the folder and `write` each picture into it. Nothing is
/// reserved or written when the check or a capture fails.
///
/// # Errors
///
/// The finding of the check, or the error of `capture`, `reserve` or `write`.
pub fn save_checked<P, D>(
    ui: &MainWindow,
    words: &[String],
    capture: impl FnMut(&ShownWindow) -> Result<P, String>,
    reserve: impl FnOnce() -> Result<D, String>,
    mut write: impl FnMut(&mut D, &'static str, P) -> Result<(), String>,
) -> Result<D, String> {
    let pictures = capture_checked(ui, words, capture)?;
    let mut folder = reserve()?;
    for (name, picture) in pictures {
        write(&mut folder, name, picture)?;
    }
    Ok(folder)
}
