//! What the pointer is over in the rough model: the edge, corner, cut face or facet picked on
//! the frame on screen, the hint strip's line and the hover tooltip.

use super::{FACE_HINT, LOCKED_HINT, Tip, ViewPage, redraw, with_state, with_view};
use crate::{AppWindow, RoughPlanModel};
use pleochroma::cast::f32_to_u32;
use pleochroma_editor::rough_planner::{
    results::PALETTE,
    view::{
        camera::Picked,
        compose,
        picking::{PICK_RADIUS_PX, pick_box},
        pointer_look::{ToolHover, look_of},
        renderer::{Hover, camera_for},
        scene::{SceneKind, StoneInfo},
    },
};
use slint::{Color, ComponentHandle, ModelRc, SharedString, VecModel};

/// The facet under `cursor` (logical pixels) of the frame on screen.
///
/// Read from the pick buffer that came with the pixels on screen, and only while the image
/// area is still the one the frame was drawn for and the frame is of the scene shown.
fn facet_under(view: &ViewPage, serial: u64, cursor: (f32, f32)) -> Option<usize> {
    let shown = view.shown.as_ref()?;
    let area = view.area;
    if shown.pick.serial != serial || shown.area != area || !(area.0 > 0.0 && area.1 > 0.0) {
        return None;
    }
    shown.pick.facet_at(cursor.0 / area.0, cursor.1 / area.1)
}

/// What is under `cursor` (logical pixels) in the scene shown: a rough edge, corner, cut face
/// or facet in the model view, or a stone of the shown result in the result view.
pub(super) fn pick_at(view: &ViewPage, cursor: (f32, f32), armed: bool) -> Picked {
    let Some(scene) = &view.scene else {
        return Picked::Nothing;
    };
    let model = match &scene.kind {
        SceneKind::Model(model) => model,
        SceneKind::Fit(fit) => {
            // The stones on screen are not offered while another result's scene waits for its
            // meshes: the scene on screen is the previous one.
            if view.pending_result.is_some() {
                return Picked::Nothing;
            }
            return facet_under(view, scene.serial, cursor)
                .and_then(|facet| fit.stone_at_facet(facet))
                .map_or(Picked::Nothing, Picked::Stone);
        }
    };
    if armed {
        return facet_under(view, scene.serial, cursor).map_or(Picked::Nothing, Picked::Facet);
    }
    let Some(camera) = camera_for(view.display_pose()) else {
        return Picked::Nothing;
    };
    let area = view.area;
    if !(area.0 > 0.0 && area.1 > 0.0) {
        return Picked::Nothing;
    }
    let size = (f32_to_u32(area.0.round()), f32_to_u32(area.1.round()));
    if model.block
        && let Some(target) = pick_box(
            &camera,
            size,
            model.half_extents,
            &model.cut_planes,
            cursor,
            PICK_RADIUS_PX,
        )
    {
        return Picked::Box(target);
    }
    facet_under(view, scene.serial, cursor).map_or(Picked::Nothing, |facet| {
        Picked::picked_facet(model.cut_of_facet(facet))
    })
}

/// How the frame marks `picked` and what the hint strip says about it.
fn describe(view: &ViewPage, picked: Picked) -> (Hover, String) {
    match picked {
        Picked::Nothing | Picked::Surface => (Hover::None, String::new()),
        Picked::Box(target) => (Hover::Box(target), target.hint()),
        Picked::Facet(facet) => (Hover::Facet(facet), FACE_HINT.to_string()),
        Picked::Cut(cut) => (Hover::None, format!("Click to select cut {}", cut + 1)),
        Picked::Stone(stone) => {
            let hint = match view.scene.as_deref().map(|scene| &scene.kind) {
                Some(SceneKind::Fit(fit)) => fit.info.get(stone).map(StoneInfo::hint),
                _ => None,
            };
            (Hover::None, hint.unwrap_or_default())
        }
    }
}

/// "Click to cut the edge Top-Right" for the hint "Click to cut edge Top-Right".
fn box_tip_title(hint: &str) -> String {
    hint.replacen("cut edge ", "cut the edge ", 1)
        .replacen("cut corner ", "cut the corner ", 1)
}

/// The tooltip for what is under the pointer: a stone of the shown result (its design, weight,
/// size and place in the cut plan), or the hint of an edge, a corner, a face or a cut.
fn tip_for(
    view: &ViewPage,
    picked: Picked,
    hint: &str,
    stone_size: Option<[f64; 3]>,
) -> Option<Tip> {
    let accent = compose::OUTLINE;
    match picked {
        Picked::Nothing | Picked::Surface => None,
        Picked::Stone(stone) => {
            let SceneKind::Fit(fit) = &view.scene.as_deref()?.kind else {
                return None;
            };
            let info = fit.info.get(stone)?;
            let mut lines = Vec::new();
            lines.push(stone_size.map_or_else(
                || format!("{:.2} ct", info.carat),
                |s| {
                    format!(
                        "{:.2} ct \u{b7} {:.1} \u{d7} {:.1} \u{d7} {:.1} mm",
                        info.carat, s[0], s[1], s[2]
                    )
                },
            ));
            if let Some(position) = info.position {
                lines.push(format!(
                    "slab {}, bar {}, piece {}",
                    position.slab, position.bar, position.piece
                ));
            }
            if !info.note.is_empty() {
                lines.push(info.note.clone());
            }
            let group = fit.stone_group.get(stone).copied().unwrap_or(0);
            Some(Tip {
                title: format!("Stone {} \u{b7} {}", stone + 1, info.title),
                lines,
                color: PALETTE[group % PALETTE.len()],
            })
        }
        Picked::Box(_) => (!hint.is_empty()).then(|| Tip {
            title: box_tip_title(hint),
            lines: Vec::new(),
            color: accent,
        }),
        Picked::Facet(_) | Picked::Cut(_) => (!hint.is_empty()).then(|| Tip {
            title: hint.to_string(),
            lines: Vec::new(),
            color: accent,
        }),
    }
}

/// Whether the window's tooltip texts must be written for `tip`: it is not the tip they show
/// or the tooltip is hidden. Remembers `tip` as shown.
fn needs_rewrite(shown: &mut Option<Tip>, tip: &Tip, visible: bool) -> bool {
    let same = shown.as_ref() == Some(tip);
    if !same {
        *shown = Some(tip.clone());
    }
    !same || !visible
}

/// Shows `tip` beside the pointer at `at` (view coordinates), or hides the tooltip.
pub(super) fn show_tip(model: &RoughPlanModel<'_>, tip: Option<&Tip>, at: (f32, f32)) {
    let Some(tip) = tip else {
        with_view(|page| page.shown_tip = None);
        if model.get_hover_tip_visible() {
            model.set_hover_tip_visible(false);
        }
        return;
    };
    let visible = model.get_hover_tip_visible();
    let rewrite = with_view(|page| needs_rewrite(&mut page.shown_tip, tip, visible));
    if rewrite {
        let lines: Vec<SharedString> = tip.lines.iter().map(SharedString::from).collect();
        model.set_hover_tip_title(tip.title.as_str().into());
        model.set_hover_tip_lines(ModelRc::new(VecModel::from(lines)));
        model.set_hover_tip_color(Color::from_rgb_u8(tip.color[0], tip.color[1], tip.color[2]));
    }
    model.set_hover_tip_x(at.0);
    model.set_hover_tip_y(at.1);
    model.set_hover_tip_visible(true);
}

/// What the pointer's place looks like and says.
struct PointerLook {
    /// What the frame marks.
    mark: Hover,
    /// The line of the hint strip.
    hint: String,
    /// The tooltip beside the pointer, if any.
    tip: Option<Tip>,
}

impl PointerLook {
    /// Nothing marked, said or shown.
    const fn blank() -> Self {
        Self {
            mark: Hover::None,
            hint: String::new(),
            tip: None,
        }
    }
}

/// What is under `(x, y)` when no tool of the view claims the pointer.
fn look_below(ui: &AppWindow, x: f32, y: f32) -> PointerLook {
    let model = ui.global::<RoughPlanModel>();
    let armed = model.get_face_from_view_armed();
    let editable = !model.get_running();
    let inside = x >= 0.0 && y >= 0.0;
    let (picked, mark, hint, fit_result) = with_view(|page| {
        if !inside || page.dragging || page.press.held {
            (Picked::Nothing, Hover::None, String::new(), None)
        } else if page.model_shown() && !editable {
            let hint = LOCKED_HINT.to_string();
            (Picked::Nothing, Hover::None, hint, None)
        } else {
            let picked = pick_at(page, (x, y), armed);
            let (mark, hint) = describe(page, picked);
            (picked, mark, hint, page.fit_result)
        }
    });
    let stone_size = match picked {
        Picked::Stone(stone) => with_state(|state| {
            let layout = state.shown.as_ref()?.layouts.get(fit_result?)?;
            layout.stones.get(stone).map(|placed| placed.stone_size_mm)
        }),
        _ => None,
    };
    let tip = with_view(|page| tip_for(page, picked, &hint, stone_size));
    PointerLook { mark, hint, tip }
}

/// Writes `look` into the window: the tooltip beside `at`, the hint strip and the mark of the
/// frame.
fn show_look(ui: &AppWindow, look: &PointerLook, at: (f32, f32)) {
    let model = ui.global::<RoughPlanModel>();
    show_tip(&model, look.tip.as_ref(), at);
    if model.get_view_hint().as_str() != look.hint {
        model.set_view_hint(look.hint.as_str().into());
    }
    if with_view(|page| set_hover(page, look.mark)) {
        redraw(ui);
    }
}

/// The pointer moved over the image without a button (or left it, at a negative point).
pub(super) fn hover_at(ui: &AppWindow, x: f32, y: f32) {
    // Where the pointer is stays current also when a tool answers: the next lookup without a
    // move starts there.
    with_view(|page| page.pointer = (x >= 0.0 && y >= 0.0).then_some((x, y)));
    let tool: ToolHover = super::axis_gizmo::hover(ui, x, y);
    let only_hint = |hint: &'static str| PointerLook {
        hint: hint.to_string(),
        ..PointerLook::blank()
    };
    if let Some(look) = look_of(&tool, only_hint, || look_below(ui, x, y)) {
        show_look(ui, &look, (x, y));
    }
}

/// Looks up what is under the pointer again, where it last was: what a click means changed
/// while it stood still. A pointer that is outside gives the empty look.
pub(in crate::planner) fn click_meaning_changed(ui: &AppWindow) {
    let (x, y) = with_view(|page| page.pointer).unwrap_or((-1.0, -1.0));
    hover_at(ui, x, y);
}

/// Sets the hover mark, returning whether it changed.
fn set_hover(page: &mut ViewPage, mark: Hover) -> bool {
    let changed = page.hover != mark;
    page.hover = mark;
    changed
}
