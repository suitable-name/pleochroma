//! Wires the picture toolbar's color control to the active design and view.

use std::{
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{MaterialSelection, material::VariantChoice};
use slint::{ComponentHandle as _, ModelRc, VecModel};

use super::{
    ControlInput, DesignColorPort, OWN_COLOR, PICTURE_SHOWS_DESIGN, Pick, applicable_view_color,
    color_list, control_view, legacy_note, list_view, pick_for_entry, push_list, push_view,
    remember, remembered_entry, restored_view_color, shown_selection, store_view_color,
    update_context, view_host,
};
use crate::{
    MainWindow, ViewportModel,
    bridge::render_thread::{ColorTarget, RenderContext, ViewColor},
    gui::{messages::MessageKind, show_toast},
    settings::SettingsPersister,
};

/// What the control reads from the render context in one lock.
struct RenderColorState {
    /// Who a pick changes right now.
    target: ColorTarget,
    /// The traced material defines its own color (a physics recipe).
    physics: bool,
    /// The traced material has color zones.
    zoned: bool,
    /// The view-only color.
    view_color: Option<ViewColor>,
    /// The stone size the render uses (`0.0` = not set).
    stone_width_mm: f32,
    /// The strip of zone colors of a zoned material.
    zone_colors: Vec<[f32; 3]>,
    /// The material whose colors the control offers.
    host: Option<GemMaterial>,
}

impl RenderColorState {
    /// Reads the state under one lock of the render context.
    fn read(render_ctx: &Arc<Mutex<RenderContext>>) -> Self {
        let ctx = RenderContext::lock(render_ctx);
        Self {
            target: ctx.color_target(),
            physics: ctx.physics_color(),
            zoned: ctx.zoned_material(),
            view_color: ctx.view_body_color.clone(),
            stone_width_mm: ctx.stone_width_mm,
            zone_colors: ctx.zone_swatch_colors(),
            host: ctx.color_host(),
        }
    }
}

/// Recomputes the control from the render context and the open design.
pub(super) fn refresh(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>, port: &DesignColorPort) {
    let RenderColorState {
        target,
        physics,
        zoned,
        view_color,
        stone_width_mm,
        zone_colors,
        host,
    } = RenderColorState::read(render_ctx);
    // The Material chip's strip of zone colors (empty: the single dot).
    ui.global::<ViewportModel>()
        .set_render_color_zone_swatches(ModelRc::new(VecModel::from(
            zone_colors
                .into_iter()
                .map(|[r, g, b]| slint::Color::from_rgb_f32(r, g, b))
                .collect::<Vec<_>>(),
        )));
    let design = if target == ColorTarget::Design {
        let Some(current) = (port.current)() else {
            return;
        };
        current
    } else {
        MaterialSelection::none()
    };
    let view = applicable_view_color(view_color, host.as_ref())
        .as_ref()
        .map_or_else(MaterialSelection::none, ViewColor::as_selection);
    let shown = shown_selection(target, physics || zoned, &design, &view);
    let saved = host
        .as_ref()
        .map_or_else(Vec::new, |host| (port.saved_variants)(&host.name));
    let list = color_list(host.as_ref(), &saved, &shown);
    remember(&list);
    push_list(
        ui,
        &list_view(&list, stone_width_mm),
        legacy_note(&shown, host.as_ref()),
    );
    push_view(
        ui,
        &control_view(&ControlInput {
            target,
            physics,
            zoned,
            shown: &shown,
            items: &list.items,
            host: Some(&list.host),
            stone_width_mm,
        }),
    );
    ui.global::<crate::Zoning>().invoke_refresh_stone_pattern();
}

/// Applies a pick where it belongs right now: the open design (one undo step) or the view
/// setting (remembered), then refreshes the control. `false` when nothing was carried out: the
/// material defines its own color, or the design refused the edit (after its message).
pub(super) fn apply_pick(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    port: &DesignColorPort,
    pick: &Pick,
) -> bool {
    let (target, own_color) = {
        let ctx = RenderContext::lock(render_ctx);
        (
            ctx.color_target(),
            ctx.physics_color() || ctx.zoned_material(),
        )
    };
    if own_color {
        // The control is greyed out for these (physics recipe, color zones); never recolor
        // a material's own color.
        return false;
    }
    let mut carried_out = true;
    match target {
        ColorTarget::Design => {
            if let Err(message) = (port.apply)(pick.change()) {
                show_toast(ui, &message, MessageKind::Error);
                carried_out = false;
            }
        }
        ColorTarget::View => store_view_color(render_ctx, pick.view_color()),
    }
    refresh(ui, render_ctx, port);
    carried_out
}

/// Applies a color from the color editor as the view-only color.
///
/// A variant (the per-axis Custom
/// Color, or a picked variant) keeps every direction of a pleochroic stone, a legacy color is the
/// triple every consumer can show plus the seven-band rows, which win in the render. It never
/// becomes an edit of the design: when the picture shows the design by now, it is refused with
/// the reason.
///
/// # Errors
///
/// The sentence for the cutter: the material defines its own color, or the picture shows the
/// open design.
pub fn apply_view_color(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    port: &DesignColorPort,
    color: ViewColor,
) -> Result<(), &'static str> {
    let (target, own_color) = {
        let ctx = RenderContext::lock(render_ctx);
        (
            ctx.color_target(),
            ctx.physics_color() || ctx.zoned_material(),
        )
    };
    if own_color {
        return Err(OWN_COLOR);
    }
    match target {
        ColorTarget::Design => Err(PICTURE_SHOWS_DESIGN),
        ColorTarget::View => {
            store_view_color(render_ctx, Some(color));
            refresh(ui, render_ctx, port);
            Ok(())
        }
    }
}

/// Applies the per-axis Custom Color `choice` (`lch_color::custom_choice`) as the view-only color
/// of the viewed material: [`apply_view_color`] with a variant color named after the host.
///
/// # Errors
///
/// The sentences of [`apply_view_color`].
pub fn apply_view_choice(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    port: &DesignColorPort,
    choice: VariantChoice,
) -> Result<(), &'static str> {
    let material = view_host(render_ctx).map_or_else(String::new, |host| host.name);
    apply_view_color(
        ui,
        render_ctx,
        port,
        ViewColor::from_variant(material, choice),
    )
}

/// Wires the toolbar's "Color" control: pushes the list, restores the remembered view color, and
/// registers the model's callbacks.
///
/// `port` is the editor's side of the design color (see [`DesignColorPort`]).
pub fn setup_render_body_color_callbacks(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    port: &Rc<DesignColorPort>,
) {
    // Restore the remembered view color (variant, or the legacy triple and band rows) and the
    // link state the context mirrors.
    let saved = SettingsPersister::installed_for_this_thread().and_then(|persister| {
        let settings = persister.snapshot().settings;
        let variant = settings.render_view_variant();
        restored_view_color(
            settings.render_body_color_override,
            settings.render_body_color_bands,
            variant,
        )
    });
    let linked = ui.global::<ViewportModel>().get_viewport_material_linked();
    update_context(&mut RenderContext::lock(render_ctx), |ctx| {
        ctx.view_body_color = saved;
        ctx.follows.material_linked = linked;
    });

    let model = ui.global::<ViewportModel>();

    let (ui_weak, ctx, port_refresh) = (ui.as_weak(), Arc::clone(render_ctx), Rc::clone(port));
    model.on_render_color_refresh(move || {
        if let Some(ui) = ui_weak.upgrade() {
            refresh(&ui, &ctx, &port_refresh);
        }
    });

    // The view's material link moved: the render pipeline mirrors it (it decides whether the
    // view color or the design's own color applies), then the control follows.
    let (ui_weak, ctx, port_link) = (ui.as_weak(), Arc::clone(render_ctx), Rc::clone(port));
    model.on_render_color_context_changed(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let linked = ui.global::<ViewportModel>().get_viewport_material_linked();
        update_context(&mut RenderContext::lock(&ctx), |c| {
            c.follows.material_linked = linked;
        });
        refresh(&ui, &ctx, &port_link);
    });

    // A row was clicked: the position is in the list the popup last showed.
    let (ui_weak, ctx, port_pick) = (ui.as_weak(), Arc::clone(render_ctx), Rc::clone(port));
    model.on_render_color_chosen(move |index| {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let Some((entry, variants)) = remembered_entry(index) else {
            return;
        };
        let Some(pick) = pick_for_entry(&entry, &variants) else {
            return;
        };
        // A refusal has said why already.
        let _ = apply_pick(&ui, &ctx, &port_pick, &pick);
    });

    refresh(ui, render_ctx, port);
}
