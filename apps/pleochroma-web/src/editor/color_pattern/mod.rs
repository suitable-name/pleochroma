//! The browser Color Pattern dialog: its state, the shared session and the page glue.
//!
//! The dialog mirrors the desktop Color Pattern Editor window
//! (`apps/pleochroma-cut/ui/color_pattern_window.slint` and its `components/color_pattern/` parts)
//! and drives the same shared rules (`pleochroma_editor::color_pattern::session::PatternSession`):
//!
//! - this file: the open session and the dispatch of a dialog callback as a `PatternAction`;
//! - `save.rs`: the effects of a save and the two targets;
//! - `callbacks.rs`: the registration of every `ColorPatternModel` callback;
//! - `rename.rs`: the open rename of a layer, applied before every action;
//! - `push.rs`: the session into the dialog (`push::present`), ports of the desktop `view.rs` and
//!   gallery `push`;
//! - `stage.rs`: the stage pictures -- Stone is a Path-Traced render of the open design on the
//!   render pool under the `Borrower::PatternStage` lease (320 px square, 64 samples, progressive
//!   frames tonemapped with `display::live_rgba`, restarted 250 ms after each edit), Slice and
//!   Crystal are CPU rasters (`cross_section::render_slice_styled`, `render_rod`) at the stage's
//!   size up to 512 px with the slice handles over them (ports of the desktop `preview.rs` and
//!   `pointer_actions.rs`);
//! - `colors.rs`: the unsolved colors through `SolveRequest::PatternColors` on the figures
//!   Worker's `JobKey::PatternColors` job (port of the desktop solver hand-off in `actions.rs`);
//! - `picker.rs`: the color picker popover (port of the desktop `picker.rs`);
//! - `presets.rs`: the saved presets in the `pattern_presets` `IndexedDB` store (port of the
//!   desktop `gallery_actions.rs` and `store.rs` presets).
//!
//! After each `PatternSession::apply` the outcome is routed by
//! `pleochroma_web_core::pattern_route::route`: the outcome's event is raised, a validated
//! pattern is stored at its target (the custom-material library for a material target, one
//! design edit for the stone target), and only after a successful store are `PATTERN_SAVED`
//! raised and the saved toast shown.
//!
//! A stone save goes to the stone the dialog opened on or nowhere (`stone::commit_on_source`);
//! a Done that changes nothing only closes. A material save is written while the page goes on:
//! when it lands, the library is taken over in any case, but the dialog closes, the toast shows
//! and the lesson hears of it only while the same dialog still holds the stored pattern (and
//! the lesson still stands on the step it saved in).

mod callbacks;
mod colors;
mod picker;
mod presets;
mod push;
mod rename;
mod save;
mod stage;

pub use pleochroma_web_core::pattern_route::{Effect, route};

use crate::{
    AppWindow, ColorPatternModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    editor::{guide::raise, stone::saved_variants},
};
use pleochroma::{
    optics::materials::{GemMaterial, variants::ColorVariant},
    renderer::engine::RenderEngine,
};
use pleochroma_cut_core::material::{
    MaterialLookup,
    pattern::{ColorPattern, OwnColor, allowed_rank},
};
use pleochroma_editor::{
    color_pattern::{
        cross_section::Handle,
        model::is_narrow,
        order::LayerId,
        own::own_color,
        pictures::{PlaneCache, TileThumbs},
        session::{
            Close, NoticeKind, PatternAction, PatternContext, PatternSession, PatternTarget,
        },
        stage_messages::StageMessages,
        stone::takes_two_colors,
        zone_variants,
    },
    guide::viewing_events as events,
    lch_color::face_up_path_mm,
    material_editor::host_material,
    material_lookup::EditorMaterialLookup,
};
use pleochroma_web_core::{
    design_color::stone_width_mm,
    jobs::JobKey,
    stone_tab::{StoneSource, stone_material, stone_source},
};
use slint::{ComponentHandle, Timer, TimerMode};
use std::{cell::RefCell, time::Duration};

/// A handle being dragged over the Slice picture.
pub(super) struct Drag {
    /// The layer the handle belongs to.
    pub layer: LayerId,
    /// The handle at the moment the drag began.
    pub handle: Handle,
    /// The drag has changed the pattern (the colors may need solving).
    pub started: bool,
}

/// One open Color Pattern dialog.
pub(super) struct Open {
    /// The identity of this open dialog: work started for an earlier one is dropped.
    pub id: u64,
    /// The shared editing session.
    pub session: PatternSession,
    /// What Save stores the pattern into.
    pub target: PatternTarget,
    /// The stone the dialog opened on, for the stone target.
    stone_source: Option<StoneSource>,
    /// A save of this dialog is being written to the library.
    saving: bool,
    /// This dialog put a color solve on the figures Worker.
    pub requested_colors: bool,
    /// The material the stone is shown in.
    pub host: GemMaterial,
    /// The highest color rank a zone may have on the stone.
    pub rank: pleochroma::optics::materials::variants::TensorRank,
    /// The raw saved color variants of the browser (for the session's context).
    pub user_variants: Vec<ColorVariant>,
    /// The variants that fit this stone (what the From Variant list and picker chips show).
    pub variants: Vec<ColorVariant>,
    /// The stone's own color per direction, which typical thumbnails are built on.
    pub own: OwnColor,
    /// The stone width the pattern resolves at, millimeters.
    pub stone_width_mm: f64,
    /// The light path colors are solved and shown for, millimeters.
    pub path_mm: f64,
    /// Whether a design is on view (the Stone view and `design_preview_available`).
    pub design_on_view: bool,
    /// The header title: the material's name, or `<material> — This Stone`.
    pub title: String,
    /// The presets the cutter saved, readable.
    pub saved_presets: Vec<(String, ColorPattern)>,
    /// Stored presets this build cannot read.
    pub unreadable_presets: Vec<(String, presets::PresetState)>,
    /// The open color picker.
    picker: Option<picker::PickerState>,
    /// The handles over the Slice picture.
    pub handles: Vec<Handle>,
    /// The handle being dragged.
    pub drag: Option<Drag>,
    /// The handle under the pointer.
    pub hover: Option<usize>,
    /// `ColorPatternModel.render_state`: 0 idle, 1 refining, 2 updating.
    pub render_state: i32,
    /// Why the Stone render failed, and what the Ray-Traced picture leaves out.
    pub messages: StageMessages,
    /// The engine of the last scene handed to the renderer (the status chip names it).
    pub engine: RenderEngine,
    /// The last Stone render frame.
    pub design_image: Option<slint::Image>,
    /// The picture area the stage was last drawn for, logical pixels.
    pub drawn_area: (f32, f32),
    /// Gallery thumbnails, one per tile.
    pub thumbs: TileThumbs<slint::Image>,
    /// The picker's planes used last.
    pub planes: PlaneCache<slint::Image>,
    /// The picker's hue strip.
    pub hue_strip: Option<slint::Image>,
}

/// Everything the Color Pattern dialog remembers between callbacks.
struct Runtime {
    open: Option<Open>,
    next_id: u64,
    /// Watches the window's size: the `narrow` flag and redraws on resize, and retries the
    /// stage lease when the Stone view wants the render pool.
    tick: Timer,
    /// Waits a moment after the last change of the picked color before it is solved.
    picker_timer: Timer,
}

thread_local! {
    static RUNTIME: RefCell<Runtime> = RefCell::new(Runtime {
        open: None,
        next_id: 1,
        tick: Timer::default(),
        picker_timer: Timer::default(),
    });
}

/// Runs `f` on the open dialog; `None` while the dialog is closed.
pub(super) fn with_open<R>(f: impl FnOnce(&mut Open) -> R) -> Option<R> {
    RUNTIME.with(|rt| rt.try_borrow_mut().ok()?.open.as_mut().map(f))
}

/// The session's stone context for an open dialog.
pub(super) fn context(open: &Open) -> PatternContext<'_> {
    PatternContext {
        host: &open.host,
        rank: open.rank,
        user_variants: &open.user_variants,
        presets: &open.saved_presets,
        unreadable: &open.unreadable_presets,
        stone_width_mm: open.stone_width_mm,
        own: None,
    }
}

/// Runs `f` with the open session borrowed mutably and its stone context built from the
/// dialog's other fields.
pub(super) fn with_context<R>(
    open: &mut Open,
    f: impl FnOnce(&mut PatternSession, &PatternContext<'_>) -> R,
) -> R {
    let Open {
        session,
        host,
        rank,
        user_variants,
        saved_presets,
        unreadable_presets,
        stone_width_mm,
        ..
    } = open;
    let pctx = PatternContext {
        host,
        rank: *rank,
        user_variants,
        presets: saved_presets,
        unreadable: unreadable_presets,
        stone_width_mm: *stone_width_mm,
        own: None,
    };
    f(session, &pctx)
}

/// Whether `ui` is narrow right now.
pub(super) fn window_narrow(ui: &AppWindow) -> bool {
    let window = ui.window();
    is_narrow(window.size().width, window.scale_factor())
}

/// What opens the dialog resolves from the app: the host material, stone width, whether a
/// design is on view and the header title.
struct Opening {
    host: GemMaterial,
    stone_width_mm: f64,
    design_on_view: bool,
    title: String,
    stone_source: Option<StoneSource>,
}

/// Resolves the host of `target` from the app state and the open Material Editor.
fn resolve(ctx: &Ctx, target: &PatternTarget) -> Option<Opening> {
    let app = ctx.state.borrow();
    let custom = &app.custom_materials;
    let design_width = app
        .design
        .as_ref()
        .map(|state| stone_width_mm(&state.session.design));
    let default_width = f64::from(pleochroma::render_setup::PHYSICS_DEFAULT_STONE_WIDTH_MM);
    match target {
        PatternTarget::Material { name } => {
            let from_form = crate::editor::material_editor::with_form(|form| {
                form.name
                    .eq_ignore_ascii_case(name)
                    .then(|| host_material(form))
            })
            .flatten();
            let host = from_form.or_else(|| EditorMaterialLookup::new(custom).lookup(name))?;
            let title = host.name.clone();
            Some(Opening {
                host,
                stone_width_mm: design_width.unwrap_or(default_width),
                design_on_view: app.design.is_some(),
                title,
                stone_source: None,
            })
        }
        PatternTarget::Stone => {
            let session = &app.design.as_ref()?.session;
            let design = &session.design;
            let host = stone_material(design, custom)?;
            let title = format!("{} \u{2014} This Stone", host.name);
            let source = stone_source(design, custom, app.design_epoch)?;
            Some(Opening {
                host,
                stone_width_mm: design_width.unwrap_or(default_width),
                design_on_view: true,
                title,
                stone_source: Some(source),
            })
        }
    }
}

/// Opens the Color Pattern dialog for `target` on `start` (the pattern it edits).
pub fn open(ctx: &Ctx, target: PatternTarget, start: ColorPattern) {
    if ctx.ui.upgrade().is_none() {
        return;
    }
    let open_now = RUNTIME.with(|rt| rt.borrow().open.is_some());
    if open_now {
        show_message(
            ctx,
            MessageKind::Warning,
            "Finish or cancel the open Color Pattern editor first.",
        );
        return;
    }
    let Some(opening) = resolve(ctx, &target) else {
        show_message(
            ctx,
            MessageKind::Error,
            "The stone's material could not be resolved.",
        );
        return;
    };
    let Opening {
        host,
        stone_width_mm,
        design_on_view,
        title,
        stone_source,
    } = opening;
    let rank = allowed_rank(&host, takes_two_colors(&host));
    let saved_raw = saved_variants();
    let variants = zone_variants(&host, rank, &saved_raw);
    let path_mm = face_up_path_mm(Some(stone_width_mm));
    let (saved_presets, unreadable_presets) = presets::cached();
    let own = own_color(&host, None, &variants, start.base_lch(), stone_width_mm);
    let pctx = PatternContext {
        host: &host,
        rank,
        user_variants: &saved_raw,
        presets: &saved_presets,
        unreadable: &unreadable_presets,
        stone_width_mm,
        own: Some(&own),
    };
    let session = PatternSession::new(start, target.clone(), design_on_view, &pctx);
    RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        let id = rt.next_id;
        rt.next_id += 1;
        rt.open = Some(Open {
            id,
            session,
            target,
            stone_source,
            saving: false,
            requested_colors: false,
            host,
            rank,
            user_variants: saved_raw,
            variants,
            own,
            stone_width_mm,
            path_mm,
            design_on_view,
            title,
            saved_presets,
            unreadable_presets,
            picker: None,
            handles: Vec::new(),
            drag: None,
            hover: None,
            render_state: 0,
            messages: StageMessages::default(),
            engine: RenderEngine::default(),
            design_image: None,
            drawn_area: (0.0, 0.0),
            thumbs: TileThumbs::default(),
            planes: PlaneCache::default(),
            hue_strip: None,
        });
    });
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<ColorPatternModel>().set_open(true);
    }
    crate::editor::material_editor::pattern_changed(ctx);
    colors::ensure(ctx);
    push::present(ctx);
    stage::refresh(ctx);
    raise(ctx, events::PATTERN_EDITOR_OPENED);
}

/// Closes the dialog and lets go of the stage and its work.
pub(super) fn close(ctx: &Ctx) {
    let requested_colors = RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        rt.picker_timer.stop();
        rt.open.take().is_some_and(|open| open.requested_colors)
    });
    stage::release(ctx);
    // The Stone tab's typical solve shares this lane: only the dialog's own work is canceled.
    if requested_colors {
        crate::figures::cancel(JobKey::PatternColors);
    }
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<ColorPatternModel>();
        model.set_open(false);
        model.set_picker_open(false);
        // What was open for a layer belongs to this session's numbers.
        model.set_rename_id(-1);
        model.set_drag_id(-1);
        model.set_menu_id(-1);
    }
    crate::editor::material_editor::pattern_changed(ctx);
}

/// Registers the dialog's callbacks and the timers its stage and picker use. Call once from
/// `editor::wire`.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    callbacks::wire(ui, ctx);
    let c = ctx.clone();
    RUNTIME.with(|rt| {
        rt.borrow_mut()
            .tick
            .start(TimerMode::Repeated, Duration::from_millis(200), move || {
                stage::tick(&c);
            });
    });
    presets::load(ctx);
}

/// Raises the guide event a Color Pattern outcome or its save route names: the shared session
/// names `PATTERN_TEMPLATE_PICKED` when a Watermelon tile is picked and
/// `PATTERN_WATERMELON_SAVED` when that Watermelon is saved to a material, and the route names
/// `PATTERN_SAVED` once the pattern is stored. Any other name is raised as given.
fn raise_event(ctx: &Ctx, name: &str) {
    match name {
        events::PATTERN_TEMPLATE_PICKED => raise(ctx, events::PATTERN_TEMPLATE_PICKED),
        events::PATTERN_SAVED => raise(ctx, events::PATTERN_SAVED),
        events::PATTERN_WATERMELON_SAVED => raise(ctx, events::PATTERN_WATERMELON_SAVED),
        other => raise(ctx, other),
    }
}

/// Shows the outcome's message, raises the outcome's guide event, and on a validated Save
/// stores the pattern at its target first.
pub(super) fn act(ctx: &Ctx, action: PatternAction) {
    rename::settle(ctx);
    let now_ms = crate::platform::epoch_ms();
    // A handle drag keeps the handle under the pointer.
    let dragged = matches!(action, PatternAction::DragHandle { .. });
    // Every other action ends a drag.
    let keeps_drag = action.keeps_drag();
    let Some(outcome) = with_open(|open| {
        if !keeps_drag {
            open.drag = None;
        }
        let outcome = with_context(open, |session, pctx| session.apply(action, pctx, now_ms));
        if outcome.ends_pick {
            open.picker = None;
        }
        if outcome.changed && !dragged {
            open.hover = None;
        }
        outcome
    }) else {
        return;
    };
    if let Some((kind, message)) = outcome.notice() {
        let kind = match kind {
            NoticeKind::Info => MessageKind::Info,
            NoticeKind::Warning => MessageKind::Warning,
        };
        show_message(ctx, kind, message);
    }
    let Some(target) = with_open(|open| open.session.target().clone()) else {
        return;
    };
    let effects = route(&outcome, &target);
    let close_after = outcome.close;
    if let Some(pattern) = outcome.save.clone() {
        save::run(ctx, &target, pattern, close_after, &effects);
    } else {
        for effect in effects {
            if let Effect::Raise(name) = effect {
                raise_event(ctx, name);
            }
        }
        if close_after == Some(Close::Now) {
            close(ctx);
            return;
        }
    }
    let changed = outcome.changed;
    if changed {
        colors::ensure(ctx);
    }
    push::present(ctx);
    if changed {
        stage::refresh(ctx);
    }
}
