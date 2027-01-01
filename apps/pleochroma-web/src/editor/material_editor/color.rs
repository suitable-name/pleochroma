//! The Gem Material Editor's "Pick..." color editor: the browser's L*C*h editor inside the card.
//!
//! "Pick..." opens one row per direction of the material the form's optics describe
//! (`pleochroma_editor::material_editor::host_material`), solved through the shared
//! `AxisEditor` by the figures Worker (`SolveRequest::BodyColor`, `JobKey::BodyColor`), with
//! the solve on the UI thread when no Worker is available or it fails (as the Stone tab's
//! color editor does). The rows start on the color the form holds (an earlier pick's rows or
//! the chosen swatch). Apply Color stores the solved rows in the form's `body_bands` (a
//! one-color material) or `body_rays` (a pleochroic one) and selects the swatch "Keep" (9);
//! Cancel closes the editor and leaves the form as it was.

use std::{
    cell::{Cell, RefCell},
    sync::atomic::AtomicBool,
};

use super::{edited, stored_record, update_form, with_form};
use crate::{MaterialEditorModel, app::Ctx};
use pleochroma::{
    cast::f64_to_f32,
    optics::{absorption::AbsorptionTensor, materials::AbsorptionUnit},
};
use pleochroma_cut_core::{
    MaterialSelection,
    material::{ColorMode, RayBandRows, pattern::rows_from_bands},
};
use pleochroma_editor::{
    color_pattern::colors::lch_to_rgb,
    lch_color::{axis_lch_from_tensor, face_up_path_mm, lch_from_srgb, solve_lch, swatch_bytes},
    material_editor::{
        CUSTOM_KEEP_COLOR_INDEX, MaterialForm, absorption_rgb_for_color_index,
        color_index_for_absorption_rgb, host_material,
    },
};
use pleochroma_web_core::{
    design_color::{AxisEditor, MATCHING_BADGE, stone_width_mm},
    host::Job,
    jobs::JobKey,
    solve::{BodyColorParams, SolveRequest, SolveResponse},
    solve_error::SolveError,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

thread_local! {
    /// Bumped by every solve request and by Cancel; an answer of an older request is ignored.
    static EPOCH: Cell<u64> = const { Cell::new(0) };
    /// The open picker's rows; `None` while the picker is closed.
    static EDITOR: RefCell<Option<AxisEditor>> = const { RefCell::new(None) };
}

/// A Slint string model.
fn strings<S: Into<SharedString>>(items: impl IntoIterator<Item = S>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        items.into_iter().map(Into::into).collect::<Vec<_>>(),
    ))
}

/// A Slint color model from sRGB `0..=1` triples.
fn colors_of(items: &[[f32; 3]]) -> ModelRc<slint::Color> {
    ModelRc::new(VecModel::from(
        items
            .iter()
            .map(|rgb| {
                let [r, g, b] = swatch_bytes(*rgb);
                slint::Color::from_rgb_u8(r, g, b)
            })
            .collect::<Vec<_>>(),
    ))
}

/// The stone width (mm) and the face-up solver path (mm) of the open design.
fn design_size(ctx: &Ctx) -> Option<(f64, f64)> {
    let app = ctx.state.try_borrow().ok()?;
    let design = &app.design.as_ref()?.session.design;
    Some((
        stone_width_mm(design),
        face_up_path_mm(design.girdle_diameter_mm),
    ))
}

/// The selection the picker opens its rows from: the form's chosen swatch (the stored color
/// for "Keep") and an earlier pick's band rows, which `seed_axis_lch` reads before the host's
/// own absorption.
fn seed_selection(form: &MaterialForm) -> MaterialSelection {
    let triple = if form.color_index == CUSTOM_KEEP_COLOR_INDEX {
        stored_record().map(|record| record.absorption_rgb)
    } else {
        Some(absorption_rgb_for_color_index(form.color_index))
    };
    MaterialSelection::none().with_body_color_bands(triple, form.body_bands.clone(), None)
}

/// Closes the picker's rows and cancels any solve still running for them.
pub(super) fn close() {
    EPOCH.with(|epoch| epoch.set(epoch.get() + 1));
    EDITOR.with(|editor| *editor.borrow_mut() = None);
}

/// Shows the picker's rows, swatches and badge, and the sliders of the active row.
fn push(ctx: &Ctx, with_sliders: bool) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<MaterialEditorModel>();
    let editor = EDITOR.with(|cell| cell.borrow().clone());
    let Some(editor) = editor else {
        return;
    };
    let preview = editor.preview();
    let several = editor.rows().len() > 1;
    if several {
        model.set_lch_axis_labels(strings(editor.labels()));
        model.set_lch_axis_captions(strings(preview.captions.clone()));
        model.set_lch_axis_hints(strings(editor.hints()));
        model.set_lch_axis_colors(colors_of(&preview.row_colors));
    } else {
        model.set_lch_axis_labels(strings(Vec::<String>::new()));
        model.set_lch_axis_captions(strings(Vec::<String>::new()));
        model.set_lch_axis_hints(strings(Vec::<String>::new()));
        model.set_lch_axis_colors(colors_of(&[]));
    }
    model.set_lch_axis_active(i32::try_from(editor.active()).unwrap_or(0));
    if with_sliders {
        let lch = editor.active_lch();
        model.set_lch_tone(f64_to_f32(lch[0]));
        model.set_lch_chroma(f64_to_f32(lch[1]));
        model.set_lch_hue(f64_to_f32(lch[2]));
    }
    let [r, g, b] = lch_to_rgb(editor.active_lch());
    model.set_lch_edited_color(slint::Color::from_rgb_u8(r, g, b));
    model.set_lch_swatches(colors_of(&preview.swatches));
    model.set_lch_swatch_labels(strings(preview.labels));
    model.set_lch_badge_text(preview.badge.into());
    model.set_lch_reachable(preview.reachable);
    model.set_lch_has_solution(editor.is_ready());
}

/// Solves every row that has no current answer and shows each one as it arrives. A newer
/// request wins: an older run stops at its next row.
fn solve_pending(ctx: &Ctx) {
    let Some((pending, path_mm)) = EDITOR.with(|cell| {
        let borrow = cell.borrow();
        let open = borrow.as_ref()?;
        Some((open.pending(), open.path_mm()))
    }) else {
        return;
    };
    let epoch = EPOCH.with(|epoch| {
        epoch.set(epoch.get() + 1);
        epoch.get()
    });
    if pending.is_empty() {
        push(ctx, false);
        return;
    }
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<MaterialEditorModel>();
        model.set_lch_badge_text(MATCHING_BADGE.into());
        // Apply waits for the answers.
        model.set_lch_has_solution(false);
    }
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        for (row, lch) in pending {
            // One row's solve: on the figures Worker, else (no Worker, or the Worker failed)
            // on the UI thread. Written inline: a named async function would hold the
            // page's (single-threaded) answer in a future that is not `Send`.
            let solve = 'solved: {
                let submitted = crate::workers::pool().map_or(None, |pool| {
                    pool.submit_job(Job {
                        key: JobKey::BodyColor {
                            row: u32::try_from(row).unwrap_or(u32::MAX),
                        },
                        design_toml: String::new(),
                        request: SolveRequest::BodyColor {
                            params: BodyColorParams { lch, path_mm },
                        },
                        progress: None,
                    })
                    .ok()
                });
                if let Some(answer) = submitted {
                    match answer.await {
                        Ok(SolveResponse::BodyColor(data)) => {
                            break 'solved Some(data.into_solve());
                        }
                        // A newer request for the row owns it; that run shows the answer.
                        Err(SolveError::Superseded) => return,
                        // Any other answer or error: the editor still works, so solve here.
                        _ => {}
                    }
                }
                solve_lch(lch, path_mm, &AtomicBool::new(false))
            };
            if EPOCH.with(Cell::get) != epoch {
                return;
            }
            if let Some(solve) = solve {
                EDITOR.with(|cell| {
                    if let Some(open) = cell.borrow_mut().as_mut() {
                        open.store_solve(row, solve);
                    }
                });
                push(&ctx, false);
            }
        }
    });
}

/// "Pick..." was clicked: opens the editor on the form's optics and color and starts the solve.
fn open_picker(ctx: &Ctx) {
    let Some(form) = with_form(Clone::clone) else {
        return;
    };
    let Some((width, path)) = design_size(ctx) else {
        return;
    };
    let host = host_material(&form);
    let mut editor = AxisEditor::open(&seed_selection(&form), Some(host), width, path);
    // A pleochroic form holds one row set per ray; read them like the single color otherwise.
    if let Some(rays) = form.body_rays.as_ref() {
        let rows = axis_lch_from_tensor(
            &rays.to_tensor(),
            AbsorptionUnit::PerMm,
            editor.rank(),
            width,
        );
        if rows.len() == editor.rows().len() {
            for (row, lch) in rows.into_iter().enumerate() {
                editor.select(row);
                editor.set_active_lch(lch);
            }
            editor.select(0);
        }
    }
    EDITOR.with(|cell| *cell.borrow_mut() = Some(editor));
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<MaterialEditorModel>().set_picker_open(true);
    }
    push(ctx, true);
    solve_pending(ctx);
}

/// A slider was let go: the active row takes the new target and is solved again.
fn edited_lch(ctx: &Ctx, tone: f32, chroma: f32, hue: f32) {
    EDITOR.with(|cell| {
        if let Some(open) = cell.borrow_mut().as_mut() {
            open.set_active_lch([f64::from(tone), f64::from(chroma), f64::from(hue)]);
        }
    });
    push(ctx, false);
    solve_pending(ctx);
}

/// The hue/saturation/brightness picker returned a color: converted to L*C*h and solved.
fn picked(ctx: &Ctx, picked: slint::Color) {
    let lch = lch_from_srgb(
        [picked.red(), picked.green(), picked.blue()].map(|channel| f64::from(channel) / 255.0),
    );
    EDITOR.with(|cell| {
        if let Some(open) = cell.borrow_mut().as_mut() {
            open.set_active_lch(lch);
        }
    });
    push(ctx, true);
    solve_pending(ctx);
}

/// A direction row was picked: the sliders show and edit that row.
fn axis_selected(ctx: &Ctx, row: i32) {
    EDITOR.with(|cell| {
        if let Some(open) = cell.borrow_mut().as_mut() {
            open.select(usize::try_from(row).unwrap_or(0));
        }
    });
    push(ctx, true);
}

/// The solved rows as the form's body-color rows: per-ray rows for a pleochroic host, the
/// seven-band rows for a one-color one.
fn solved_rows(tensor: &AbsorptionTensor) -> (Option<Vec<[f32; 3]>>, Option<RayBandRows>) {
    if tensor.pleochroic() {
        (None, RayBandRows::from_tensor(tensor))
    } else {
        let rows = rows_from_bands(&tensor.o_ray);
        ((!rows.is_empty()).then_some(rows), None)
    }
}

/// "Apply Color": stores the solved rows and their face-up legacy triple in the form (as a
/// Fantasy color recipe, keeping any parked recipe) and selects the swatch the triple matches,
/// or "Keep" when it matches none.
fn apply(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let Some((choice, triple)) = EDITOR.with(|cell| {
        let borrow = cell.borrow();
        let editor = borrow.as_ref()?;
        Some((editor.choice()?, editor.legacy_triple()?))
    }) else {
        return;
    };
    let (bands, rays) = solved_rows(&choice.absorption);
    let color_index = color_index_for_absorption_rgb(triple).unwrap_or(CUSTOM_KEEP_COLOR_INDEX);
    update_form(|form| {
        form.body_bands = bands;
        form.body_rays = rays;
        form.color_index = color_index;
        let mut mode = ColorMode::from_json(form.color_recipe_json.trim())
            .unwrap_or_else(|| ColorMode::fantasy(triple));
        mode.set_fantasy_rgb(triple);
        mode.switch_to_fantasy();
        if let Ok(json) = mode.try_to_json() {
            form.color_recipe_json = json;
        }
    });
    super::keep_pick();
    let model = ui.global::<MaterialEditorModel>();
    model.set_color_index(color_index);
    model.set_picker_open(false);
    close();
    edited(ctx);
}

/// "Cancel": closes the picker and leaves the form as it was.
fn cancel(ctx: &Ctx) {
    close();
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<MaterialEditorModel>().set_picker_open(false);
    }
}

/// Registers the picker's callbacks.
pub(super) fn wire(ui: &crate::AppWindow, ctx: &Ctx) {
    let model = ui.global::<MaterialEditorModel>();
    let c = ctx.clone();
    model.on_pick_open(move || open_picker(&c));
    let c = ctx.clone();
    model.on_pick_edited(move |tone, chroma, hue| edited_lch(&c, tone, chroma, hue));
    let c = ctx.clone();
    model.on_pick_picked(move |color| picked(&c, color));
    let c = ctx.clone();
    model.on_pick_axis_selected(move |row| axis_selected(&c, row));
    let c = ctx.clone();
    model.on_pick_apply(move || apply(&c));
    let c = ctx.clone();
    model.on_pick_cancel(move || cancel(&c));
}
