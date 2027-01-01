//! Slint glue of the material editor's physics color mode.
//!
//! [`PhysicsState`] (pure, in `physics_state`) owns the recipe, the undo stack and the picked
//! color; this module wires the `PhysicscolorModel` callbacks to it, pushes the derived
//! [`PhysicsView`] into the model after every change, and runs the inverse solver on the
//! worker of `physics_solver` -- the UI thread only edits and renders, it never solves.
//!
//! The lists are brought up to date with `model_sync::sync_rows`: replacing a `for` model
//! mid-drag would recreate the delegates and cancel the slider drag in progress.

use std::{
    rc::Rc,
    sync::{Arc, Mutex},
};

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use pleochroma::{cast::f64_to_f32, optics::chromophore::ChromophoreCatalogue};

mod callbacks;
mod draft_optics;
mod pick;
mod solve;
use callbacks::{register_pick_callbacks, register_recipe_callbacks};
use draft_optics::{push_restored_optics, read_draft_optics};
use pick::pick_solve;
use solve::{dialog_closed, on_solved, start_progress_ticker};

use pleochroma_editor::material_editor::form::{
    CUSTOM_KEEP_COLOR_INDEX, absorption_rgb_for_color_index, color_index_for_absorption_rgb,
};

use super::{
    draft_session::DraftSession,
    physics_solver::{SolveFailure, SolverWorker},
    physics_state::{
        GrowthView, ModeSwatches, OpticsProposal, PATH_RANGE_MM, PHYSICS_COLOR_UI, PhysicsState,
        PhysicsView, SolveJob, color_section_view, path_range_hint,
    },
};
use crate::{
    MainWindow, PhysicsAddOption, PhysicsCheckReason, PhysicsFermiColumn, PhysicsFermiLevel,
    PhysicsFound, PhysicsRow, PhysicsTreatment, PhysicscolorModel, ViewportModel,
    bridge::render_thread::RenderContext,
    color_search::{box_of_elements, evals_of, items_of, stored_budget, stored_max_elements},
    gui::{model_sync::sync_rows, rough_colour::material_zones::size_relative_materials},
};

/// The dialog's physics state, shared by the callbacks and the save handler.
pub(in crate::gui) type SharedState = Arc<Mutex<PhysicsState>>;

/// Everything a callback needs; cheap to clone into each closure.
#[derive(Clone)]
struct Ctrl {
    state: SharedState,
    worker: Arc<SolverWorker>,
    ui: slint::Weak<MainWindow>,
    render_ctx: Arc<Mutex<RenderContext>>,
    /// The window's dialog drafts (the held body color).
    drafts: DraftSession,
    /// This window's solve-progress ticker.
    progress: ProgressTicker,
}

/// The timer that refreshes the progress line of a running solve: one per window, owned by the
/// window's [`Ctrl`] (so two windows tick independently, and it ends with the window's callbacks).
#[derive(Clone, Default)]
struct ProgressTicker(Rc<slint::Timer>);

fn lock(state: &SharedState) -> std::sync::MutexGuard<'_, PhysicsState> {
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

const fn color(rgb: [u8; 3]) -> slint::Color {
    slint::Color::from_rgb_u8(rgb[0], rgb[1], rgb[2])
}

/// `#rrggbb` text of `c` (the picker's hex field).
#[must_use]
pub fn format_hex(c: slint::Color) -> String {
    format!("#{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue())
}

/// `text` without the spaces around it and without one leading `#`.
fn hex_digits(text: &str) -> &str {
    let text = text.trim();
    text.strip_prefix('#').unwrap_or(text)
}

/// Parses `#rgb`/`#rrggbb` (one `#`, optional); `None` for anything else.
#[must_use]
pub fn parse_hex(text: &str) -> Option<[u8; 3]> {
    let digits: Vec<u8> = hex_digits(text)
        .chars()
        .map(|c| c.to_digit(16).and_then(|d| u8::try_from(d).ok()))
        .collect::<Option<_>>()?;
    match digits.as_slice() {
        [r, g, b] => Some([r * 17, g * 17, b * 17]),
        [r1, r2, g1, g2, b1, b2] => Some([r1 * 16 + r2, g1 * 16 + g2, b1 * 16 + b2]),
        _ => None,
    }
}

/// How far typed hex text is from a color: what the picker shows next to the field and
/// what gates Apply and Enter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HexDraft {
    /// `#rgb` or `#rrggbb`: it parses.
    Valid,
    /// Hex digits only but too few of them yet (also the empty field and a lone `#`).
    Incomplete,
    /// A character that is no hex digit, or more than six digits.
    Invalid,
}

impl HexDraft {
    /// The value `PhysicscolorModel.hex_state` hands to the picker: 0 valid, 1 incomplete,
    /// 2 invalid.
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::Valid => 0,
            Self::Incomplete => 1,
            Self::Invalid => 2,
        }
    }
}

/// Classifies the text of the picker's hex field. Agrees with [`parse_hex`]: `Valid` exactly
/// when it parses.
#[must_use]
pub fn hex_draft(text: &str) -> HexDraft {
    if parse_hex(text).is_some() {
        return HexDraft::Valid;
    }
    let t = hex_digits(text);
    if t.chars().all(|c| c.is_ascii_hexdigit()) && t.chars().count() < 6 {
        HexDraft::Incomplete
    } else {
        HexDraft::Invalid
    }
}

fn push_swatches(model: &PhysicscolorModel<'_>, view: &PhysicsView) {
    let white = [255, 255, 255];
    let set = |s: Option<&ModeSwatches>| -> [slint::Color; 4] {
        s.map_or_else(
            || [color(white); 4],
            |s| {
                [
                    color(s.unpol),
                    color(s.o),
                    color(s.e),
                    color(s.beta.unwrap_or(s.e)),
                ]
            },
        )
    };
    let d = set(view.d65.as_ref());
    let a = set(view.a.as_ref());
    model.set_d65_unpol(d[0]);
    model.set_d65_o(d[1]);
    model.set_d65_e(d[2]);
    model.set_d65_beta(d[3]);
    model.set_a_unpol(a[0]);
    model.set_a_o(a[1]);
    model.set_a_e(a[2]);
    model.set_a_beta(a[3]);
    model.set_has_beta(view.host.has_beta);
    if let Some((d65, a)) = view.stone {
        model.set_show_stone(true);
        model.set_stone_d65(color(d65));
        model.set_stone_a(color(a));
    } else {
        model.set_show_stone(false);
    }
    model.set_stone_text(view.stone_text.clone().into());
    model.set_fluorescence_text(view.fluorescence_text.clone().into());
    model.set_quench_text(view.quench_text.clone().into());
    model.set_has_glow(view.glow.is_some());
    if let Some([uv365, uv395]) = &view.glow {
        model.set_glow365(color(uv365.srgb));
        model.set_glow365_text(uv365.text.clone().into());
        model.set_glow395(color(uv395.srgb));
        model.set_glow395_text(uv395.text.clone().into());
    }
}

/// Pushes what the dialog's color area shows (toggle, recipe section, Fantasy controls, note).
fn push_section(model: &PhysicscolorModel<'_>, mode_is_physics: bool) {
    let section = color_section_view(PHYSICS_COLOR_UI, mode_is_physics);
    #[cfg(feature = "ui-harness")]
    let held = crate::harness_support::physics_section_held();
    #[cfg(not(feature = "ui-harness"))]
    let held = false;
    let physics_shown = section.shows_physics_section() || held;
    model.set_show_mode_toggle(section.shows_mode_toggle() || held);
    model.set_show_physics_section(physics_shown);
    model.set_show_fantasy_section(section.shows_fantasy_section());
    model.set_show_recipe_note(section.shows_recipe_note());
}

/// Pushes `view` (and a pending optics `proposal`) into the Slint model.
fn push_view(ui: &MainWindow, view: &PhysicsView, proposal: Option<&OpticsProposal>) {
    let model = ui.global::<PhysicscolorModel>();
    model.set_active(view.active);
    push_section(&model, view.active);
    model.set_dirty(view.edit.dirty);
    model.set_mode_error(view.mode_error.clone().unwrap_or_default().into());
    model.set_host_index(i32::try_from(view.host_index).unwrap_or(0));
    model.set_banner_visible(view.banner.is_some());
    model.set_banner_text(view.banner.clone().unwrap_or_default().into());
    model.set_data_updated(view.host.data_updated);
    model.set_view_fractions(view.display.view_fractions);
    model.set_strength(f64_to_f32(view.strength));
    model.set_reference_path_mm(view.reference_path_mm);
    model.set_path_hint(view.path_hint.clone().into());
    model.set_solving(view.solving);
    model.set_solve_progress(view.progress_text.clone().into());
    model.set_can_stop(view.can_stop);
    model.set_can_undo(view.edit.can_undo);
    model.set_can_redo(view.edit.can_redo);
    model.set_optics_locked(view.active && view.host.optics_locked);
    model.set_color_change_text(view.color_change_text.clone().into());
    model.set_has_target(view.target.is_some());
    if let Some(t) = view.target {
        model.set_target_color(color(t));
    }
    model.set_match_text(view.match_text.clone().into());
    model.set_match_warn(view.display.match_warn);
    model.set_note_text(view.note_text.clone().into());
    push_swatches(&model, view);
    push_lists(&model, view);
    push_growth(&model, view.growth.as_ref());
    match proposal {
        Some(OpticsProposal::Host(p)) => {
            model.set_prefill_ri(p.ri);
            model.set_prefill_dispersion(p.dispersion);
            model.set_prefill_birefringence(p.birefringence);
            model.set_prefill_sg(p.specific_gravity);
            model.set_prefill_crystal_system_idx(p.crystal_system_idx);
            model.set_prefill_optical_character_idx(p.optical_character_idx);
            model.set_prefill_biaxial_delta(p.biaxial_delta);
            model.set_prefill_serial(model.get_prefill_serial() + 1);
        }
        Some(&OpticsProposal::Mix {
            ri,
            specific_gravity,
        }) => {
            model.set_prefill_ri(ri);
            model.set_prefill_sg(specific_gravity);
            model.set_mix_serial(model.get_mix_serial() + 1);
        }
        None => {}
    }
}

/// An index for a Slint `int` (a small list position).
fn index(i: usize) -> i32 {
    i32::try_from(i).unwrap_or(0)
}

/// Pushes the Growth Chemistry section: the choices, the readout, the chart and the crystal
/// check. `None` (a host without a Fermi model) hides the section and empties its lists.
fn push_growth(model: &PhysicscolorModel<'_>, growth: Option<&GrowthView>) {
    let empty = GrowthView::default();
    let g = growth.unwrap_or(&empty);
    model.set_growth_available(growth.is_some());
    model.set_growth_on(g.on);
    model.set_growth_index(index(g.growth));
    model.set_atmosphere_index(index(g.atmosphere));
    model.set_fermi_fixed(g.fixed);
    let (level, gap) = (f64_to_f32(g.fermi_ev), f64_to_f32(g.band_gap_ev));
    model.set_fermi_level_ev(level);
    if gap > 0.0 {
        model.set_band_gap_ev(gap);
    }
    model.set_fermi_readout(g.readout.clone().into());
    model.set_fermi_reach(g.reach.clone().into());
    model.set_fermi_has_estimated(g.has_estimated);
    model.set_check_verdict(index(g.verdict));
    model.set_check_text(g.verdict_text.clone().into());
    model.set_total_text(g.total_text.clone().into());
    model.set_total_slider(f64_to_f32(g.total_pos));
    push_chart(model, g);
}

/// The element columns of the Fermi chart.
fn column_rows(g: &GrowthView) -> Vec<PhysicsFermiColumn> {
    g.columns
        .iter()
        .map(|c| PhysicsFermiColumn {
            element: c.element.clone().into(),
            caption: c.caption.clone().into(),
            estimated: c.estimated,
        })
        .collect()
}

/// The transition levels of the Fermi chart.
fn level_rows(g: &GrowthView) -> Vec<PhysicsFermiLevel> {
    g.levels
        .iter()
        .map(|l| PhysicsFermiLevel {
            column: index(l.column),
            ev: f64_to_f32(l.ev),
            label: l.label.clone().into(),
            estimated: l.estimated,
        })
        .collect()
}

/// The findings of the crystal check.
fn reason_rows(g: &GrowthView) -> Vec<PhysicsCheckReason> {
    g.reasons
        .iter()
        .map(|r| PhysicsCheckReason {
            text: r.text.clone().into(),
            source: r.source.clone().into(),
            verdict: index(r.verdict),
        })
        .collect()
}

/// Pushes the Fermi chart's columns and levels and the crystal check's reasons.
fn push_chart(model: &PhysicscolorModel<'_>, g: &GrowthView) {
    sync_rows(
        &model.get_fermi_columns(),
        column_rows(g),
        |row| row.element.clone(),
        |fresh| model.set_fermi_columns(fresh),
    );
    sync_rows(
        &model.get_fermi_levels(),
        level_rows(g),
        |row| (row.column, row.label.clone()),
        |fresh| model.set_fermi_levels(fresh),
    );
    sync_rows(
        &model.get_check_reasons(),
        reason_rows(g),
        |row| row.text.clone(),
        |fresh| model.set_check_reasons(fresh),
    );
}

/// The display names of the hosts, in catalog order.
fn host_names(catalogue: &ChromophoreCatalogue) -> Vec<SharedString> {
    catalogue
        .hosts
        .iter()
        .map(|h| SharedString::from(&h.name))
        .collect()
}

/// Pushes the component rows, add options, treatments and found recipes of `view`.
fn push_lists(model: &PhysicscolorModel<'_>, view: &PhysicsView) {
    let rows: Vec<PhysicsRow> = view
        .rows
        .iter()
        .map(|r| PhysicsRow {
            id: r.id.clone().into(),
            label: r.label.clone().into(),
            amount_text: r.amount_text.clone().into(),
            slider: f64_to_f32(r.slider),
            fraction: f64_to_f32(r.fraction),
            fraction_text: r.fraction_text.clone().into(),
            locked: r.locked,
            estimated: r.estimated,
            confidence: r.confidence.clone().into(),
            tier: r.tier.clone().into(),
            sources: r.sources.clone().into(),
        })
        .collect();
    sync_rows(
        &model.get_rows(),
        rows,
        |row| row.id.clone(),
        |fresh| model.set_rows(fresh),
    );
    let options: Vec<PhysicsAddOption> = view
        .add_options
        .iter()
        .map(|o| PhysicsAddOption {
            id: o.id.clone().into(),
            label: o.label.clone().into(),
            enabled: o.enabled,
            reason: o.reason.clone().into(),
        })
        .collect();
    sync_rows(
        &model.get_add_options(),
        options,
        |row| row.id.clone(),
        |fresh| model.set_add_options(fresh),
    );
    let treatments: Vec<PhysicsTreatment> = view
        .treatments
        .iter()
        .map(|t| PhysicsTreatment {
            id: t.id.clone().into(),
            name: t.name.clone().into(),
            conditions: t.conditions.clone().into(),
            active: t.active,
        })
        .collect();
    sync_rows(
        &model.get_treatments(),
        treatments,
        |row| row.id.clone(),
        |fresh| model.set_treatments(fresh),
    );
    let found: Vec<PhysicsFound> = view
        .found
        .iter()
        .map(|f| PhysicsFound {
            label: f.label.clone().into(),
            delta_text: f.delta_text.clone().into(),
            current: f.current,
        })
        .collect();
    sync_rows(
        &model.get_found(),
        found,
        |row| row.label.clone(),
        |fresh| model.set_found(fresh),
    );
}

impl Ctrl {
    /// Runs `edit` on the state, pushes the resulting view, and hands any solver job to the
    /// worker -- never blocking on the solve.
    fn edit(
        &self,
        edit: impl FnOnce(&mut PhysicsState, &ChromophoreCatalogue) -> Option<SolveJob>,
    ) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        self.refresh_stone_width();
        let cat = ChromophoreCatalogue::global();
        let (view, prefill, restore) = {
            let mut state = lock(&self.state);
            if let Some(optics) = read_draft_optics(&ui) {
                state.note_optics(optics);
            }
            if let Some(job) = edit(&mut state, cat) {
                let generation = job.generation;
                match self.worker.submit(job) {
                    Ok(()) => start_progress_ticker(self),
                    Err(lost) => {
                        state.finish_solve(generation, Err(SolveFailure::Lost(lost)), cat);
                    }
                }
            }
            (state.view(cat), state.take_prefill(), state.take_restore())
        };
        push_view(&ui, &view, prefill.as_ref());
        if let Some(restore) = restore {
            push_restored_optics(&ui, restore);
        }
    }

    fn refresh_stone_width(&self) {
        let mm = self
            .render_ctx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .stone_width_mm;
        lock(&self.state).stone_width_mm = mm;
    }
}

fn preset_rgb_for(idx: i32) -> Option<[f32; 3]> {
    (idx != CUSTOM_KEEP_COLOR_INDEX).then(|| absorption_rgb_for_color_index(idx))
}

fn idx_for_rgb(rgb: [f32; 3]) -> i32 {
    color_index_for_absorption_rgb(rgb).unwrap_or(CUSTOM_KEEP_COLOR_INDEX)
}

/// Rebuilds the physics state from the selected custom material (every dialog open).
fn open_dialog(ctrl: &Ctrl) {
    let Some(ui) = ctrl.ui.upgrade() else {
        return;
    };
    let vm = ui.global::<ViewportModel>();
    let valid = vm.get_selected_custom_material_valid();
    let (json, rgb, name) = if valid {
        let rgb = vm.get_selected_custom_material_rgb();
        let rgb = [
            rgb.row_data(0).unwrap_or(0.0),
            rgb.row_data(1).unwrap_or(0.0),
            rgb.row_data(2).unwrap_or(0.0),
        ];
        // The material the editor was opened on (the Material Reference's Edit Material... or
        // Duplicate as Custom...), else the design's own.
        let edited = vm.get_material_editor_edit_name();
        let name = if edited.is_empty() {
            vm.get_view_material_name()
        } else {
            edited
        };
        (
            vm.get_selected_custom_material_color_recipe_json()
                .to_string(),
            rgb,
            name.to_string(),
        )
    } else {
        (String::new(), [0.0; 3], String::new())
    };
    let stone = ctrl
        .render_ctx
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .stone_width_mm;
    let cat = ChromophoreCatalogue::global();
    let (view, recipe_rgb) = {
        let mut state = lock(&ctrl.state);
        state.cancel_solves();
        let generation = state.generation;
        *state = PhysicsState::open(&json, rgb, &name, stone, cat, generation);
        state.search_evals = evals_of(stored_budget());
        state.search_max_items = items_of(stored_max_elements());
        (state.view(cat), state.recipe_rgb())
    };
    // A recipe's color is what "Keep" stands for when the material has no other.
    if let Some(rgb) = recipe_rgb {
        ctrl.drafts.offer_recipe(rgb);
    }
    push_view(&ui, &view, None);
    // The two search settings belong to the app: the fields show the stored ones at every
    // open.
    let model = ui.global::<PhysicscolorModel>();
    model.set_search_budget(stored_budget().to_string().into());
    model.set_search_budget_error(SharedString::new());
    model.set_search_max_elements(box_of_elements(stored_max_elements()));
    push_keep(&ui, &ctrl.drafts);
}

/// Shows the "Keep" swatch while the dialog holds a color that no swatch stands for, with the
/// hint that says which color it is.
pub(super) fn push_keep(ui: &MainWindow, drafts: &DraftSession) {
    let from = drafts.kept_from();
    let model = ui.global::<PhysicscolorModel>();
    model.set_keep_offered(from.is_some());
    model.set_keep_hint(from.map_or_else(SharedString::default, |from| from.hint().into()));
}

fn set_mode(ctrl: &Ctrl, physics: bool, preset_idx: i32) -> i32 {
    let mut new_idx = preset_idx;
    let mut fantasy = None;
    ctrl.edit(|s, cat| {
        let job = s.set_mode(physics, preset_rgb_for(preset_idx), cat);
        if !physics {
            new_idx = idx_for_rgb(s.mode.fantasy_rgb);
            fantasy = Some(s.mode.fantasy_rgb);
        }
        job
    });
    // A recipe's color that no swatch stands for: the held rows belong to another color then.
    if let Some(rgb) = fantasy
        && new_idx == CUSTOM_KEEP_COLOR_INDEX
        && ctrl.drafts.color().triple.map(|held| held.map(f32::to_bits)) != Some(rgb.map(f32::to_bits))
    {
        ctrl.drafts.hold_recipe(rgb);
    }
    if let Some(ui) = ctrl.ui.upgrade() {
        push_keep(&ui, &ctrl.drafts);
    }
    new_idx
}

fn host_selected(ctrl: &Ctrl, index: i32) {
    ctrl.edit(|s, cat| {
        if let Some(host) = usize::try_from(index).ok().and_then(|i| cat.hosts.get(i)) {
            s.select_host(&host.id, cat);
        }
        None
    });
}

/// Shows the state after a pattern color was accepted.
pub(super) fn push_pattern_color(ui: &MainWindow, state: &SharedState) {
    let view = lock(state).view(ChromophoreCatalogue::global());
    push_view(ui, &view, None);
}

/// The L*C*h editor's "Apply Color" sets the fantasy RGB. The seven-band rows are held
/// separately by the dialog until Save.
fn fixed_color_picked(ctrl: &Ctrl, rgb: [f32; 3]) {
    let Some(ui) = ctrl.ui.upgrade() else {
        return;
    };
    let view = {
        let mut s = lock(&ctrl.state);
        s.set_fantasy_pick(rgb);
        s.view(ChromophoreCatalogue::global())
    };
    push_view(&ui, &view, None);
    let model = ui.global::<PhysicscolorModel>();
    model.set_fantasy_idx(idx_for_rgb(rgb));
    model.set_fantasy_serial(model.get_fantasy_serial() + 1);
    push_keep(&ui, &ctrl.drafts);
}

/// A preset swatch (or a template's color) was chosen: returns the swatch to select.
///
/// A swatch replaces the held color; "Keep" puts the kept one back, triple and rows. Without a
/// kept color "Keep" answers the swatch of the held triple. The physics state takes the triple:
/// with the physics editor hidden and a recipe in force the choice replaces the recipe's color
/// with that fixed color (the existing switch-to-Fantasy path,
/// [`PhysicsState::choose_fixed_color`], which keeps the recipe in the saved JSON).
fn color_preset_chosen(ctrl: &Ctrl, idx: i32) -> i32 {
    let shown = choose_preset(ctrl, idx);
    if let Some(ui) = ctrl.ui.upgrade() {
        push_keep(&ui, &ctrl.drafts);
    }
    shown
}

/// The choice of [`color_preset_chosen`]; returns the swatch to select.
fn choose_preset(ctrl: &Ctrl, idx: i32) -> i32 {
    let over_recipe =
        color_section_view(PHYSICS_COLOR_UI, lock(&ctrl.state).is_physics()).shows_recipe_note();
    let rgb = if idx == CUSTOM_KEEP_COLOR_INDEX {
        let Some(kept) = ctrl.drafts.choose_keep() else {
            return ctrl.drafts.color().triple.map_or(0, idx_for_rgb);
        };
        kept.triple.unwrap_or_default()
    } else {
        let rgb = absorption_rgb_for_color_index(idx);
        ctrl.drafts.preset_chosen(rgb);
        if !over_recipe {
            return idx;
        }
        rgb
    };
    ctrl.edit(|s, _| {
        if over_recipe {
            s.choose_fixed_color(rgb);
        } else {
            s.set_fixed_rgb(rgb);
        }
        None
    });
    idx
}

/// Applies the physics recipe held in `ctx.pending_color_choice`; returns the material's name.
///
/// This is the "keep the physics recipe" answer for an opened file whose top-level color an
/// older build edited: the recipe's material replaces the edited one and the material renders
/// from its recipe again. `None` when nothing was pending.
pub(in crate::gui) fn keep_pending_recipe(ctx: &mut RenderContext) -> Option<String> {
    let (name, recipe_material, recipe_glow) = ctx.pending_color_choice.take()?;
    let materials = Arc::make_mut(&mut ctx.custom_materials);
    if let Some(pos) = materials
        .iter()
        .position(|m| m.name.eq_ignore_ascii_case(&name))
    {
        materials[pos] = recipe_material;
    }
    ctx.set_custom_material_physics(&name, true);
    ctx.set_custom_material_fluorescence(&name, recipe_glow);
    // The recipe's material was built at the width of the opening. Entering the same unit
    // zones again says that this entry has to be sized again.
    if let Some(unit) = ctx.relative_zones.get(&name).cloned() {
        ctx.relative_zones.set(&name, Some(unit));
        size_relative_materials(ctx);
    }
    ctx.dirty = true;
    Some(name)
}

/// The two explicit answers to the color-conflict question. The
/// question has no third, dismissing outcome: the dialog cannot be dismissed, and only these two
/// values leave `pending_color_choice`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gui) enum ConflictAnswer {
    /// Keep Physics Recipe: the recipe's material replaces the edited one.
    KeepRecipe,
    /// Use Edited Color: the recipe is dropped.
    UseEdited,
}

/// Applies `answer` to the pending recipe once; returns the material's name, `None` when nothing
/// was pending.
pub(in crate::gui) fn answer_pending(
    ctx: &mut RenderContext,
    answer: ConflictAnswer,
) -> Option<String> {
    match answer {
        ConflictAnswer::KeepRecipe => keep_pending_recipe(ctx),
        ConflictAnswer::UseEdited => ctx.pending_color_choice.take().map(|(name, _, _)| name),
    }
}

fn color_conflict_resolved(ctrl: &Ctrl, keep_recipe: bool) {
    let Some(ui) = ctrl.ui.upgrade() else {
        return;
    };
    ui.global::<PhysicscolorModel>()
        .set_color_conflict_name(SharedString::new());
    let answer = if keep_recipe {
        ConflictAnswer::KeepRecipe
    } else {
        ConflictAnswer::UseEdited
    };
    let name = answer_pending(&mut RenderContext::lock(&ctrl.render_ctx), answer);
    if let Some(name) = name
        && crate::gui::editor::native_io::resolve_embedded_color(&name, keep_recipe)
    {
        ui.global::<crate::EditorModel>().invoke_recompute_dirty();
    }
}

/// Registers every `PhysicscolorModel` callback.
///
/// Returns the state the callbacks edit: the save handler asks it, at save time, whether the
/// color can be stored.
pub(in crate::gui) fn setup_physics_callbacks(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    drafts: &DraftSession,
) -> SharedState {
    let state: SharedState = Arc::new(Mutex::new(PhysicsState::open(
        "",
        [0.0; 3],
        "",
        0.0,
        ChromophoreCatalogue::global(),
        0,
    )));
    drafts.remember_physics(&state);
    let worker = {
        let state = Arc::clone(&state);
        let ui_weak = ui.as_weak();
        Arc::new(SolverWorker::new(move |outcome| {
            on_solved(&ui_weak, &state, outcome);
        }))
    };
    let ctrl = Ctrl {
        state: Arc::clone(&state),
        worker,
        ui: ui.as_weak(),
        render_ctx: Arc::clone(render_ctx),
        drafts: drafts.clone(),
        progress: ProgressTicker::default(),
    };
    let m = ui.global::<PhysicscolorModel>();
    // Whether this build shows the physics editor (the `physical-color` feature). Every
    // callback below is registered either way: the Fantasy picker's hex helpers and the save
    // path's physics state depend on them, and skipping them would save a material's recipe away.
    m.set_ui_enabled(PHYSICS_COLOR_UI);
    m.set_path_min_mm(PATH_RANGE_MM.0);
    m.set_path_max_mm(PATH_RANGE_MM.1);
    m.set_path_range_hint(path_range_hint().into());
    let names = host_names(ChromophoreCatalogue::global());
    m.set_host_names(ModelRc::new(VecModel::from(names)));

    let c = ctrl.clone();
    m.on_dialog_opened(move || open_dialog(&c));
    let c = ctrl.clone();
    m.on_dialog_closed(move || dialog_closed(&c));
    let c = ctrl.clone();
    m.on_set_mode(move |physics, idx| set_mode(&c, physics, idx));
    let c = ctrl.clone();
    m.on_host_selected(move |i| host_selected(&c, i));
    register_recipe_callbacks(&m, &ctrl);
    register_pick_callbacks(&m, &ctrl);
    state
}

#[cfg(test)]
mod tests;
