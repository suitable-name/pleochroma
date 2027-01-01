//! Delegate lifetime, idle work, and visible Solid images from a material edit.

use super::{
    TIER_PITCH, Watched, beside_the_angles,
    delegate_probe::{Viewport, observe, viewport},
    install_thousand_tiers, send_wheel, template_table, tier_list, wait_for_current_verdict,
};
use crate::support::{Ctx, HarnessApp, WindowView, app::pump, driving, effects::Credit, reach};
use pleochroma::geometry::meet_solver::{MAX_PLANES, MeetConstraint, plane_instance_count};
use pleochroma_cut::{
    EditorModel, MainWindow, ParametersModel, SolidPreviewModel, TierDelegateProbe, TierTableEntry,
    harness_effects::judges::scrolling::{Scrolled, walk_to},
    harness_routes::control::Control,
    harness_support::{
        self, SolidImages,
        tier_work::{self, Event, LiveRows, Probe, RenderWork},
    },
};
use pleochroma_cut_core::{
    Design,
    native::{DesignExtras, design_to_string},
};
use slint::{ComponentHandle, LogicalPosition, LogicalSize, Model, SharedString, VecModel};
use std::{fs, time::Duration};
use uiprobe::{AccessibleRole, ElementHandle, view::geometry::Rect};

const SCROLL_WAIT: Duration = Duration::from_secs(5);
const SETTLE: Duration = Duration::from_secs(60);
const IDLE_TICKS_MS: u64 = 800;

fn show_rows(
    ctx: &mut Ctx<'_>,
    label: &str,
    matches: impl Fn(&Viewport) -> bool,
) -> Option<Viewport> {
    let mut found = None;
    if let Err(why) = reach(label, SCROLL_WAIT, || {
        found = viewport(ctx.app).filter(&matches);
        found.is_some()
    }) {
        ctx.expect(false, "timeout", why);
    }
    found
}

fn visible_identity(row: usize) -> String {
    format!("harness:flat:{}", row - 1)
}

fn delegate_faults(
    view: &Viewport,
    live: &LiveRows,
    events: &[Event],
    mounts_per_row: usize,
) -> Vec<&'static str> {
    let visible = view.rows.iter().copied().map(visible_identity).collect();
    tier_work::delegate_faults(&visible, view.bound, live, events, mounts_per_row)
}

fn check_delegates(
    ctx: &mut Ctx<'_>,
    view: &Viewport,
    probe: &Probe,
    events: &[Event],
    mounts_per_row: usize,
    check: &str,
) -> bool {
    let live = probe.live();
    let faults = delegate_faults(view, &live, events, mounts_per_row);
    ctx.expect(faults.is_empty(), check, format!("{faults:?}: {view:?}, live {live:?}, events {events:?}"))
}

fn row_at_top(view: &Viewport) -> bool {
    view.rows.first() == Some(&1)
}

/// On a short scroll, overlapping stable identities keep their instances; the edge can change.
fn check_overlap(ctx: &mut Ctx<'_>, ui: &MainWindow, probe: &Probe) -> bool {
    let Some(at) = beside_the_angles(ctx.app) else {
        return ctx.expect(false, "large-list", "the tier list is not shown");
    };
    let before = probe.live();
    send_wheel(ui, at, -TIER_PITCH * 1.5);
    let Some(view) = show_rows(ctx, "the table scrolls by one row", |view| {
        view.rows.first().is_some_and(|&row| row > 1)
    }) else {
        return false;
    };
    let live = probe.live();
    let overlap: Vec<_> = before.iter().filter(|(_, row)| live.values().any(|id| id == *row)).collect();
    let reused = !overlap.is_empty()
        && overlap.iter().all(|(token, row)| live.get(*token) == Some(*row));
    let events = probe.take_events();
    let kept = ctx.expect(
        reused && events.iter().any(|event| matches!(event, Event::Dropped(..))),
        "large-revisit-overlap",
        format!("overlap {overlap:?}, after {live:?}, events {events:?}"),
    );
    let bounded = check_delegates(ctx, &view, probe, &events, 1, "large-revisit-overlap-live");
    send_wheel(ui, at, 60_000.0);
    let top = show_rows(ctx, "the table returns to the first tier", row_at_top);
    drop(probe.take_events());
    kept && bounded && top.is_some()
}

/// On repeated distant jumps, every visit has its own live-row bound and its own mount counts.
fn revisit(ctx: &mut Ctx<'_>, ui: &MainWindow, probe: &Probe) -> bool {
    let Some(at) = beside_the_angles(ctx.app) else {
        return ctx.expect(false, "large-list", "the tier list is not shown");
    };
    let mut counts = Vec::new();
    let mut bounded = true;
    for _ in 0..4 {
        let start = probe.live();
        send_wheel(ui, at, -3_000.0);
        let Some(away) = show_rows(ctx, "the table reaches distant tiers", |view| {
            view.rows.first().is_some_and(|&row| row > view.bound)
        }) else {
            return false;
        };
        let mut events = probe.take_events();
        let away_instances = probe.live();
        let departed = start.keys().all(|token| !away_instances.contains_key(token));
        bounded &= ctx.expect(departed, "large-revisit-away",
            format!("a top-of-table delegate survived the jump: {events:?}"));
        bounded &= check_delegates(ctx, &away, probe, &events, 1, "large-revisit-away");
        send_wheel(ui, at, 60_000.0);
        let Some(top) = show_rows(ctx, "the table returns to the first tier", row_at_top) else {
            return false;
        };
        events.extend(probe.take_events());
        bounded &= check_delegates(ctx, &top, probe, &events, 2, "large-revisit");
        counts.push(events.iter().filter(|event| matches!(event, Event::Mounted(..))).count());
    }
    bounded & ctx.expect(
        counts.iter().all(|&count| count > 0) && counts.windows(2).skip(1).all(|pair| pair[0] == pair[1]),
        "large-revisit-steady",
        format!("mounts per trip: {counts:?}"),
    )
}

#[derive(Clone, Copy)]
struct RenderMark {
    invalidations: usize,
    images: usize,
}

impl RenderMark {
    fn new(observation: &SolidImages) -> Self {
        Self {
            invalidations: harness_support::replan_requests(0).len(),
            images: observation.mark(),
        }
    }

    fn since(self, observation: &SolidImages) -> RenderWork {
        RenderWork {
            invalidations: harness_support::replan_requests(self.invalidations),
            images: observation.generations_since(self.images),
        }
    }
}

fn idle(ctx: &mut Ctx<'_>, table: &Watched<TierTableEntry>, probe: &Probe, images: &SolidImages) -> bool {
    let marks = RenderMark::new(images);
    let Some(view) = viewport(ctx.app) else {
        return ctx.expect(false, "large-list", "the tier list is not shown");
    };
    table.forget();
    drop(probe.take_events());
    pump(IDLE_TICKS_MS);
    let events = probe.take_events();
    let work = marks.since(images);
    let traffic = table.traffic();
    let unchanged = ctx.expect(events.is_empty() && traffic == (0, 0)
        && work.faults(None).is_empty(), "large-revisit-idle",
        format!("idle events {events:?}, model traffic {traffic:?}, Solid work {work:?}"));
    unchanged & check_delegates(ctx, &view, probe, &events, 0, "large-revisit-idle-live")
}

impl<T: Clone + PartialEq + 'static> Watched<T> {
    /// Resets the actual repeater model with its same rows, forcing real delegate remounts.
    fn remount(&self) -> bool {
        let Some(model) = self.rows.as_any().downcast_ref::<VecModel<T>>() else {
            return false;
        };
        let rows: Vec<T> = (0..model.row_count()).filter_map(|row| model.row_data(row)).collect();
        model.set_vec(rows);
        true
    }
}

fn delegate_controls(ctx: &mut Ctx<'_>, ui: &MainWindow, table: &Watched<TierTableEntry>, probe: &Probe) {
    for _ in 0..3 {
        if !ctx.expect(table.remount(), "large-defect-fixture", "could not reset the tier model")
            || show_rows(ctx, "the reset table rebuilds its first page", row_at_top).is_none()
        {
            return;
        }
    }
    let Some(view) = viewport(ctx.app) else {
        ctx.expect(false, "large-defect-fixture", "the reset tier table disappeared");
        return;
    };
    let events = probe.take_events();
    let faults = delegate_faults(&view, &probe.live(), &events, 1);
    ctx.expect(faults == ["remounted"], "large-defect-seen",
        format!("repeated live remounts produced {faults:?}: {events:?}"));
    let global = ui.global::<TierDelegateProbe>();
    global.set_viewport_extension(TIER_PITCH * 4.0);
    pump(0);
    if let Some(view) = show_rows(ctx, "the table holds extra offscreen delegates", |view| {
        probe.live().len() > view.bound
    }) {
        let live = probe.live();
        let faults = delegate_faults(&view, &live, &probe.take_events(), 1);
        ctx.expect(faults == ["retained"], "large-defect-seen",
            format!("real delegates past the clipped table produced {faults:?}: {live:?}"));
    }
    global.set_viewport_extension(0.0);
    pump(0);
}

const fn material_control() -> Control<'static> {
    Control::named("Material").role(AccessibleRole::Combobox).inside_component("StoneTab")
}

fn open_stone_tab(app: &HarnessApp, ui: &MainWindow) -> Result<(), String> {
    let panel = ui.global::<ParametersModel>();
    if !panel.get_open() {
        driving::press(app, Control::named("Show the stone properties").role(AccessibleRole::Button))?
            .judge(panel.get_open());
    }
    if panel.get_panel_tab() != 1 {
        driving::press(app, Control::named("Stone").role(AccessibleRole::RadioButton)
            .inside_component("DesignPanel"))?.judge(panel.get_panel_tab() == 1);
    }
    driving::scroll_to(app, "ParametersPanel", material_control())
}

struct MaterialRow {
    element: ElementHandle,
    label: SharedString,
    at: (f32, f32),
}

struct MaterialChoices<'a> {
    ui: &'a MainWindow,
    view: WindowView,
    options: Vec<SharedString>,
}

impl MaterialChoices<'_> {
    fn popup(&self) -> Option<(Rect, Rect)> {
        let place = harness_support::open_popup(self.ui.window())?;
        let (x, y, width, height) = place.on_window();
        let screen = Rect::new(0.0, 0.0, self.view.size.0, self.view.size.1);
        let visible = Rect::new(x, y, width, height).intersect(&screen)?;
        Some((Rect::new(place.left, place.top, width, height), visible))
    }

    fn row(&self) -> Option<MaterialRow> {
        // Fluent keeps rows outside the popup's clipped viewport in the element tree.
        let (popup, visible) = self.popup()?;
        self.view.root.query_descendants().match_accessible_role(AccessibleRole::ListItem)
            .find_all().into_iter().find_map(|element| {
                let label = element.accessible_label()?;
                if element.accessible_enabled() == Some(false) || !self.options.contains(&label) {
                    return None;
                }
                let origin = element.absolute_position();
                let size = element.size();
                if !popup.contains(&Rect::new(origin.x, origin.y, size.width, size.height), 0.5) {
                    return None;
                }
                let at = driving::center(self.ui.window(), &element, self.view.size)?;
                let on_window = Rect::new(
                    at.0 - size.width / 2.0, at.1 - size.height / 2.0, size.width, size.height,
                );
                visible.contains(&on_window, 0.5).then_some(MaterialRow { element, label, at })
            })
    }
}

impl Scrolled for MaterialChoices<'_> {
    fn shows(&self) -> bool {
        self.row().is_some()
    }

    fn turn(&mut self, delta: f32) -> bool {
        let Some((_, visible)) = self.popup() else {
            return false;
        };
        let (x, y) = visible.center();
        send_wheel(self.ui, LogicalPosition::new(x, y), delta);
        pump(60);
        true
    }
}

/// Picks the same popup entry again when `name` is set, or a different visible material.
fn pick_material(app: &HarnessApp, ui: &MainWindow, name: Option<&str>) -> Result<String, String> {
    let editor = ui.global::<EditorModel>();
    let options = editor.get_material_combo_options();
    let current = usize::try_from(editor.get_material_combo_index()).ok();
    let candidates = options.iter().enumerate().skip(1).take(options.row_count().saturating_sub(2))
        .filter(|(index, option)| name.map_or_else(|| Some(*index) != current, |wanted| option.as_str() == wanted))
        .map(|(_, option)| option)
        .collect();
    let combo_credit = driving::pointer_press(app, material_control())?;
    let view = app.main_view();
    let expanded = |wanted| material_control().find_all(&view).iter()
        .any(|element| element.accessible_expanded() == Some(wanted));
    combo_credit.judge(expanded(true));
    if !expanded(true) {
        return Err("the Material picker did not open".to_owned());
    }
    let mut list = MaterialChoices { ui, view: view.clone(), options: candidates };
    if list.options.is_empty() || !walk_to(&mut list) {
        return Err(format!("the Material picker has no reachable entry for {name:?} (index {current:?})"));
    }
    let row = list.row().ok_or("the visible Material row disappeared")?;
    let credit = Credit::pressed(&view.root, &row.element);
    driving::click_at(ui.window(), row.at.0, row.at.1);
    let chosen = expanded(false) && harness_support::editor_stone_state()
        .and_then(|(_, material)| material)
        .is_some_and(|held| held.as_str() == row.label.as_str());
    credit.judge(chosen);
    if chosen {
        Ok(row.label.to_string())
    } else {
        Err(format!("the design did not take material {:?}", row.label))
    }
}

fn solid_settled(ui: &MainWindow) -> bool {
    let solid = ui.global::<SolidPreviewModel>();
    !ui.global::<EditorModel>().get_solve_running()
        && solid.get_has_solid()
        && solid.get_image_current()
        && harness_support::solid_view_unsettled().is_none()
}

/// Use as many real single-index tiers as the solver accepts alongside the original cut.
/// Coincident copies of one reference facet keep the template's outer shape.
fn largest_renderable_design(mut design: Design) -> Result<Design, String> {
    let mut reference = design.tiers.iter().find(|tier| {
        matches!(tier.constraint, MeetConstraint::ScaleReference(_)) && !tier.indices.is_empty()
    }).cloned().ok_or("the template has no indexed reference tier")?;
    reference.indices.truncate(1);
    reference.detached.clear();
    let used = plane_instance_count(&design.meet_tier_inputs());
    let remaining = MAX_PLANES.checked_sub(used).filter(|&room| room > 0)
        .ok_or("the template leaves no room for extra tiers at the solver's plane cap")?;
    design.tiers.extend((0..remaining).map(|extra| {
        let mut tier = reference.clone();
        tier.name = format!("List fixture {extra}");
        tier
    }));
    design.ensure_tier_ids();
    if plane_instance_count(&design.meet_tier_inputs()) != MAX_PLANES {
        return Err("the large native fixture did not fill the solver's plane budget".into());
    }
    Ok(design)
}

fn load_render_fixture(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<usize> {
    let fixture = harness_support::editor_design()
        .ok_or_else(|| "the editor has no template to enlarge".to_owned())
        .and_then(largest_renderable_design)
        .and_then(|design| {
            let path = ctx.scratch_file("large_render_fixture.psdd");
            let text = design_to_string(&design, None, &DesignExtras::default())
                .map_err(|why| why.to_string())?;
            fs::write(&path, text).map_err(|why| why.to_string())?;
            Ok((path, design.tiers.len()))
        });
    let (path, rows) = match fixture {
        Ok(fixture) => fixture,
        Err(why) => {
            ctx.expect(false, "large-render-fixture", why);
            return None;
        }
    };
    let editor = ui.global::<EditorModel>();
    let before = harness_support::design_revision().map(|(epoch, _)| epoch);
    let opened = || harness_support::design_revision().is_some_and(|(epoch, _)| Some(epoch) != before);
    harness_support::queue_picker_path(path);
    editor.invoke_open_native();
    if !ctx.wait_for("the large native design opens or asks about unsaved edits", SETTLE, || {
        opened() || editor.get_unsaved_dialog_open()
    }) {
        return None;
    }
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
    }
    if !ctx.wait_for("the large native design's Solid picture lands", SETTLE, || {
        opened() && editor.get_tiers().row_count() == rows && solid_settled(ui)
    }) {
        return None;
    }
    wait_for_current_verdict(ctx, ui, "the current large native design's verdict lands").then_some(rows)
}

fn stable_identities(ui: &MainWindow) -> Vec<SharedString> {
    ui.global::<EditorModel>().get_tier_form_identities().iter().collect()
}

fn check_real_table(ctx: &mut Ctx<'_>, ui: &MainWindow, identities: &[SharedString]) -> bool {
    let editor = ui.global::<EditorModel>();
    ctx.expect(
        editor.get_tiers().row_count() == identities.len()
            && editor.get_table_rows().row_count() >= identities.len()
            && stable_identities(ui).as_slice() == identities,
        "large-native-identities",
        "the material action did not preserve the real large design's tier table",
    )
}

fn layout_progress(ui: &MainWindow) -> [i32; 3] {
    let model = ui.global::<SolidPreviewModel>();
    [
        model.get_viewport_layout_revision(),
        model.get_viewport_layout_submitted(),
        model.get_viewport_layout_applied(),
    ]
}

/// The current layout must pass both the Slint debounce and the deferred resize handler before the
/// worker queue can tell us that everything has landed.
fn wait_for_material_view(ctx: &mut Ctx<'_>, ui: &MainWindow, phase: &str) -> bool {
    let ready = reach(phase, SETTLE, || {
        let [layout, submitted, applied] = layout_progress(ui);
        layout == submitted && submitted == applied && solid_settled(ui)
    });
    match ready {
        Ok(()) => true,
        Err(why) => ctx.expect(
            false,
            "large-material-view",
            format!("{why}. Layout revisions (current, submitted, applied) {:?}, Solid work {:?}",
                layout_progress(ui), harness_support::solid_view_unsettled()),
        ),
    }
}

/// Count delivered rasters and actual invalidations through one visible edit and its repeated pick.
fn change_once(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    images: &SolidImages,
    identities: &[SharedString],
) -> bool {
    if let Err(why) = open_stone_tab(ctx.app, ui) {
        ctx.expect(false, "large-change", why);
        return false;
    }
    if !wait_for_material_view(ctx, ui, "the Solid viewport is ready for the edit") {
        return false;
    }
    let solid = ui.global::<SolidPreviewModel>();
    let before_covers = (solid.get_frame_top_cover(), solid.get_frame_bottom_cover());
    let Some(before) = harness_support::editor_generation() else {
        ctx.expect(false, "large-change", "the editor has no design generation");
        return false;
    };
    let mark = RenderMark::new(images);
    let name = match pick_material(ctx.app, ui, None) {
        Ok(name) => name,
        Err(why) => {
            ctx.expect(false, "large-change", why);
            return false;
        }
    };
    if !ctx.wait_for("the material's new picture lands", SETTLE, || {
        harness_support::editor_generation().is_some_and(|generation| generation != before
            && images.generations_since(mark.images).contains(&generation)) && solid_settled(ui)
    }) {
        return false;
    }
    let Some(changed) = harness_support::editor_generation() else {
        ctx.expect(false, "large-change", "the edited design lost its generation");
        return false;
    };
    if !wait_for_current_verdict(ctx, ui, "the changed material's current verdict lands")
        || !wait_for_material_view(ctx, ui, "the changed material and final framing land")
    {
        return false;
    }
    let work = mark.since(images);
    if !ctx.expect(
        changed != before
            && work.invalidations == [changed]
            && images.edit_frames_match(mark.images, changed, before_covers, ui),
        "large-change-redraws-once",
        format!(
            "picking {name}: generation {before} to {changed}: {work:?}; covers {before_covers:?} to {:?}; {}",
            (solid.get_frame_top_cover(), solid.get_frame_bottom_cover()),
            images.describe_since(mark.images),
        ),
    ) {
        return false;
    }
    if !check_real_table(ctx, ui, identities) {
        return false;
    }
    let initial_rasters = images.describe_since(mark.images);
    let no_op = RenderMark::new(images);
    let before_repeat = layout_progress(ui);
    if let Err(why) = pick_material(ctx.app, ui, Some(&name)) {
        ctx.expect(false, "large-no-op-redraws-nothing", why);
        return false;
    }
    pump(0);
    if !wait_for_material_view(ctx, ui, "the Solid viewport settles after the repeated pick") {
        return false;
    }
    let repeat = no_op.since(images);
    let after_repeat = harness_support::editor_generation();
    ctx.expect(
        after_repeat == Some(changed)
            && repeat.faults(None).is_empty()
            && layout_progress(ui) == before_repeat,
        "large-no-op-redraws-nothing",
        format!(
            "the same material again: generation {changed} to {after_repeat:?}, {repeat:?}, \
             layout {before_repeat:?} to {:?}, last size {:?}; repeated pick rasters {}; initial pick rasters {}",
            layout_progress(ui),
            images.last_size(),
            images.describe_since(no_op.images),
            initial_rasters,
        ),
    );
    if !check_real_table(ctx, ui, identities) {
        return false;
    }

    for axis in [ResizeAxis::Width, ResizeAxis::Height] {
        resize_control(ctx, ui, images, changed, &work, axis);
    }
    true
}

#[derive(Clone, Copy, Debug)]
enum ResizeAxis {
    Height,
    Width,
}

impl ResizeAxis {
    fn target(self, before: LogicalSize) -> LogicalSize {
        match self {
            // Height keeps the window on the same side of the dock's width breakpoint.
            Self::Height => LogicalSize::new(before.width, before.height + 192.0),
            Self::Width => LogicalSize::new(before.width + 96.0, before.height),
        }
    }

    const fn changed(self, before: (u32, u32), after: (u32, u32)) -> bool {
        match self {
            Self::Height => after.1 > before.1,
            // A wider window can move the dock beside the viewport and make the viewport narrower.
            Self::Width => after.0 != before.0,
        }
    }
}

fn dock_geometry(root: &ElementHandle) -> String {
    let span = |kind| {
        let element = root.query_descendants().match_inherits(kind).find_first()?;
        let location = element.absolute_position();
        Some((location.x, location.y, element.size().width))
    };
    format!(
        "inspector {:?}, library {:?}, library rail {:?}",
        span("DesignPanel"),
        span("DiagramListView"),
        span("CollapsedLibraryRail"),
    )
}

fn viewport_pixels(width: f32, height: f32, scale: f32) -> (u32, u32) {
    let device_pixels = |extent| pleochroma::cast::f32_to_u32(extent * scale);
    (device_pixels(width), device_pixels(height))
}

fn resize_control(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    images: &SolidImages,
    generation: u64,
    work: &RenderWork,
    axis: ResizeAxis,
) {
    let extra = RenderMark::new(images);
    let window = ui.window();
    let scale = window.scale_factor();
    let root = ctx.app.main_view().root;
    let solid = ui.global::<SolidPreviewModel>();
    let layout = || {
        let size = root.query_descendants().match_inherits("SolidViewportView").find_first()?.size();
        Some(viewport_pixels(size.width, size.height, scale))
    };
    let published = || viewport_pixels(solid.get_viewport_width(), solid.get_viewport_height(), scale);
    let before = published();
    if !ctx.expect(
        layout() == Some(before) && images.last_size() == Some(before),
        "large-resize-fixture",
        format!("{axis:?}: window {:?}, viewport {:?}, published {before:?}, raster {:?}",
            window.size(), layout(), images.last_size()),
    ) {
        return;
    }

    let old_window = window.size();
    let old_dock = dock_geometry(&root);
    let target = axis.target(old_window.to_logical(scale));
    let target_pixels = target.to_physical(scale);
    window.set_size(target);
    let new_extent = || {
        layout().filter(|&size| window.size() == target_pixels && axis.changed(before, size))
    };
    let ready = reach("the window resize changes the mounted Solid viewport", SCROLL_WAIT, || {
        new_extent().is_some()
    })
    .and_then(|()| reach("a current resize frame fits the viewport", SETTLE, || {
        new_extent().is_some_and(|size| {
            size == published() && images.delivered_resize_since(extra.images, generation, size)
        }) && solid_settled(ui) && {
            let [revision, submitted, applied] = layout_progress(ui);
            revision == submitted && submitted == applied
        }
    }));
    let injected = extra.since(images);
    if let Err(why) = ready {
        ctx.expect(false, "large-resize", format!(
            "{axis:?}: {why}. Window {old_window:?} to {:?} (requested {target_pixels:?}), viewport {before:?} to {:?}, published {:?}, raster {:?}, dock {old_dock} to {}, Solid work {injected:?}, image current {}, unsettled {:?}; {}",
            window.size(), layout(), published(), images.last_size(), dock_geometry(&root),
            solid.get_image_current(), harness_support::solid_view_unsettled(),
            images.describe_since(extra.images),
        ));
        return;
    }
    let combined = RenderWork {
        invalidations: [work.invalidations.as_slice(), injected.invalidations.as_slice()].concat(),
        images: [work.images.as_slice(), injected.images.as_slice()].concat(),
    };
    let faults = combined.faults(Some(generation));
    ctx.expect(
        injected.images == [generation] && injected.invalidations.is_empty()
            && combined.invalidations == [generation]
            && faults == ["images"] && harness_support::editor_generation() == Some(generation),
        "large-defect-seen",
        format!("{axis:?}: the resized viewport's extra delivery produced {faults:?}: {combined:?}; {}",
            images.describe_since(extra.images)),
    );
}

pub(super) fn revisits_and_changes(ctx: &mut Ctx<'_>) {
    let Some(ui) = template_table(ctx) else {
        return;
    };
    if !ctx.wait_for("the template's Solid view settles", SETTLE, || solid_settled(&ui)) {
        return;
    }
    let probe = observe(&ui);
    pump(0);
    drop(probe.take_events());
    let images = harness_support::observe_solid_images();
    let Some(table) = install_thousand_tiers(&ui) else {
        ctx.expect(false, "large-tiers", "the design has no tier to copy");
        return;
    };
    let Some(top) = show_rows(ctx, "the first page of the thousand tiers appears", row_at_top) else {
        return;
    };
    let events = probe.take_events();
    if !check_delegates(ctx, &top, &probe, &events, 1, "large-live-rows") {
        return;
    }
    let visits = RenderMark::new(&images);
    if !check_overlap(ctx, &ui, &probe) || !revisit(ctx, &ui, &probe) {
        return;
    }
    if !ctx.wait_for("the Solid viewport settles after scrolling", SETTLE, || solid_settled(&ui)) {
        return;
    }
    let work = visits.since(&images);
    ctx.expect(work.faults(None).is_empty(), "large-revisit-redraws",
        format!("tier scrolling caused Solid work: {work:?}"));
    if !idle(ctx, &table, &probe, &images) {
        return;
    }
    delegate_controls(ctx, &ui, &table, &probe);
    let Some(rows) = load_render_fixture(ctx, &ui) else {
        return;
    };
    let identities = stable_identities(&ui);
    if !ctx.expect(identities.len() == rows && identities.iter().all(|identity| !identity.is_empty()),
        "large-native-identities", "the native fixture has no stable identity for every tier")
    {
        return;
    }
    let material_checked = change_once(ctx, &ui, &images, &identities);
    let tiers = Control::named("Tiers").role(AccessibleRole::RadioButton).inside_component("DesignPanel");
    match driving::press(ctx.app, tiers) {
        Ok(credit) => credit.judge(tier_list(ctx.app).is_some()),
        Err(why) => {
            ctx.expect(false, "large-native-tiers-visible", why);
        }
    }
    ctx.expect(tier_list(ctx.app).is_some() && probe.live().values().any(|identity| {
        identities.iter().any(|stored| stored.as_str() == identity)
    }), "large-native-tiers-visible", "the edited native design's tiers did not return");
    check_real_table(ctx, &ui, &identities);
    if material_checked
        && !wait_for_current_verdict(ctx, &ui, "the edited native design's final verdict is current")
    {
        return;
    }
    ctx.check_health("large tier tables and material pictures");
}
