//! The Rust half of the Stone tab's Inclusions, Play-of-Color and Abraded Edges groups
//! (`RenderEffectsModel`, `ui/models/render_effects.slint`).
//!
//! The values are the design's render effects. A change shows at once in the render context
//! ([`apply_live`]), and a debounced commit writes one undoable `Edit::SetRenderEffects` (see
//! `editor::callbacks::tier_actions::viewport_material`), which reads the controls through
//! [`physics_from_controls`] (called by `stone_effects::effects_from_controls`). This module
//! also holds:
//!
//! - the conversion of the groups' controls to and from the design ([`physics_from_controls`],
//!   [`push_physics`]);
//! - the groups' derived state: the material's presets, the Cat's-Eye wait for a Second Axis,
//!   whether the material has a Play-of-Color ([`refresh`]);
//! - the "Figures ignore ..." note the Checks strip, the Verdict and the Compare header share
//!   ([`push_figures_note`]);
//! - the silk directions the "Show Silk Directions" overlay draws ([`silk_directions`]).

use super::{crystal_axis_ui, edge_effects, inclusion_effects, stone_effects, structure_effects};
use crate::{
    CrystalAxisModel, MainWindow, RenderEffectsModel, SettingsModel,
    bridge::render_thread::RenderContext,
};
use glam::Vec3;
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{Design, StoneRenderEffects};
use pleochroma_editor::{
    compare_view::session::{figures_flags, figures_note_text, with_own_physics},
    inclusions::{self, InclusionControls},
    structure_card::{self, OWN_STRUCTURE_TEXT, PATTERN_LABELS, StructureControls},
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::sync::{Arc, Mutex};

/// The render physics of `base` with the three groups' controls applied: what the controls say
/// for the inclusions, the play-of-color and the abraded edges, keeping `base`'s own values where
/// a control still holds them. The other fields are the defaults (`with_physics_of` takes only
/// these three).
#[must_use]
pub(in crate::gui) fn physics_from_controls(
    ui: &MainWindow,
    base: &StoneRenderEffects,
) -> StoneRenderEffects {
    PhysicsControls::read(ui).to_effects(base)
}

pub(super) struct PhysicsControls {
    inclusions: InclusionControls,
    structure: StructureControls,
    edges: edge_effects::EdgeControls,
}

impl PhysicsControls {
    pub(super) fn read(ui: &MainWindow) -> Self {
        Self {
            inclusions: inclusion_effects::read_controls(ui),
            structure: structure_effects::read_controls(ui),
            edges: edge_effects::read_controls(ui),
        }
    }

    pub(super) fn to_effects(&self, base: &StoneRenderEffects) -> StoneRenderEffects {
        StoneRenderEffects {
            inclusions: inclusions::effects_from_controls(
                &self.inclusions,
                base.inclusions.as_ref(),
            ),
            structure: structure_card::effects_from_controls(
                &self.structure,
                base.structure.as_ref(),
            ),
            edge_abrasion: edge_effects::effects_from_controls(self.edges, &base.edge_abrasion),
            ..StoneRenderEffects::default()
        }
    }
}

/// Shows the render physics of `effects` in the three groups' controls.
pub(in crate::gui) fn push_physics(ui: &MainWindow, effects: &StoneRenderEffects) {
    inclusion_effects::write_controls(ui, &inclusions::controls_for(effects.inclusions.as_ref()));
    structure_effects::write_controls(
        ui,
        &structure_card::controls_for(effects.structure.as_ref()),
    );
    edge_effects::write_controls(ui, edge_effects::controls_for(&effects.edge_abrasion));
}

/// Recomputes the groups' derived state: the material's preset rows (and which wait for a Second
/// Axis), the note under the Inclusions, whether the Play-of-Color group is offered and its title.
/// Called when the groups are shown and whenever an input changed (the Crystal Axis watcher).
pub(in crate::gui) fn refresh(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let material = crystal_axis_ui::resolved_material(&RenderContext::lock(render_ctx));
    let name = material.as_ref().map_or("", |m| m.name.as_str());
    let model = ui.global::<RenderEffectsModel>();
    let effects = crystal_axis_ui::control_effects(ui);
    let rows = inclusions::preset_rows_for(&effects, name);
    inclusion_effects::show_preset_rows(ui, &rows);
    let chosen = model.get_inclusion_preset();
    model.set_inclusion_note(SharedString::from(inclusions::note_for(&rows, &chosen)));
    model.set_structure_available(structure_card::card_shown(name, &effects));
    let title = structure_card::title_for(name);
    model.set_structure_title(SharedString::from(title));
    model.set_structure_ray_traced_note(structure_card::ray_traced_note(title).into());
    // A custom material's own families and structure (authored in the Material Editor): shown as
    // read-only lines, and counted by the "Figures ignore ..." note.
    let own_families = material.as_ref().map_or(0, inclusions::own_family_count);
    model.set_inclusion_own_count(i32::try_from(own_families).unwrap_or(i32::MAX));
    model.set_inclusion_own_text(SharedString::from(inclusions::own_families_text(
        own_families,
    )));
    model.set_structure_own(
        material
            .as_ref()
            .is_some_and(structure_card::has_own_structure),
    );
    model.set_structure_own_text(SharedString::from(OWN_STRUCTURE_TEXT));
}

/// Makes the render trace the controls' current effects and queues their commit. Every control
/// of the three groups takes this path, so each change is one undo step.
fn apply_live(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let effects = stone_effects::effects_from_controls(ui, &StoneRenderEffects::default());
    {
        let mut ctx = RenderContext::lock(render_ctx);
        stone_effects::apply_effects_to_context(&mut ctx, &effects);
    }
    ui.global::<SettingsModel>().invoke_stone_effects_edited();
    // The overlay's refresh recomputes this module's derived state and the silk lines too.
    ui.global::<CrystalAxisModel>().invoke_overlay_changed();
}

/// An inclusion preset button (or "None", the empty name) was chosen.
fn choose_preset(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>, name: &str) {
    let material = crystal_axis_ui::resolved_material(&RenderContext::lock(render_ctx));
    let material_name = material.as_ref().map_or("", |m| m.name.as_str());
    let effects = crystal_axis_ui::control_effects(ui);
    let Some(next) = inclusions::choose_preset(&effects, material_name, name) else {
        return;
    };
    inclusion_effects::write_controls(ui, &inclusions::controls_for(next.inclusions.as_ref()));
    apply_live(ui, render_ctx);
}

/// Any Play-of-Color control changed. Switching it on starts from the material's own default.
fn structure_edited(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let now = structure_effects::read_controls(ui);
    // The picture's own state says whether the card was on before this change.
    let before = StructureControls {
        on: RenderContext::lock(render_ctx)
            .scene_effects
            .structure
            .is_some(),
        ..StructureControls::default()
    };
    let material = crystal_axis_ui::resolved_material(&RenderContext::lock(render_ctx));
    let name = material.as_ref().map_or("", |m| m.name.as_str());
    let next = structure_card::structure_edited(&before, now.clone(), name);
    if next != now {
        structure_effects::write_controls(ui, &next);
    }
    apply_live(ui, render_ctx);
}

/// The Reseed button: a new seed with every other value kept.
fn reseed(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let mut controls = structure_effects::read_controls(ui);
    if !controls.on {
        return;
    }
    structure_card::reseed(&mut controls);
    structure_effects::write_controls(ui, &controls);
    apply_live(ui, render_ctx);
}

/// Wires the callbacks of the three groups. Called once from
/// `render::material::setup_material_effect_override_callbacks`.
pub(in crate::gui) fn setup(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let model = ui.global::<RenderEffectsModel>();
    let labels: Vec<SharedString> = PATTERN_LABELS.map(SharedString::from).to_vec();
    model.set_structure_pattern_labels(ModelRc::new(VecModel::from(labels)));
    model
        .set_structure_own_ray_traced_note(structure_card::ray_traced_note("Play-of-Color").into());

    let (ctx, weak) = (Arc::clone(render_ctx), ui.as_weak());
    model.on_refresh(move || {
        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &ctx);
        }
    });

    let (ctx, weak) = (Arc::clone(render_ctx), ui.as_weak());
    model.on_inclusion_preset_chosen(move |name: SharedString| {
        if let Some(ui) = weak.upgrade() {
            choose_preset(&ui, &ctx, &name);
        }
    });

    let (ctx, weak) = (Arc::clone(render_ctx), ui.as_weak());
    model.on_inclusions_edited(move || {
        if let Some(ui) = weak.upgrade() {
            apply_live(&ui, &ctx);
        }
    });

    let (ctx, weak) = (Arc::clone(render_ctx), ui.as_weak());
    model.on_structure_edited(move || {
        if let Some(ui) = weak.upgrade() {
            structure_edited(&ui, &ctx);
        }
    });

    let (ctx, weak) = (Arc::clone(render_ctx), ui.as_weak());
    model.on_structure_reseed(move || {
        if let Some(ui) = weak.upgrade() {
            reseed(&ui, &ctx);
        }
    });

    let (ctx, weak) = (Arc::clone(render_ctx), ui.as_weak());
    model.on_edges_edited(move || {
        if let Some(ui) = weak.upgrade() {
            let controls = edge_effects::with_starting_wear(edge_effects::read_controls(&ui));
            edge_effects::write_controls(&ui, controls);
            apply_live(&ui, &ctx);
        }
    });

    // The silk directions are a view aid: nothing is saved. They ride the Crystal Axis overlay,
    // so switching them on switches that overlay on for the session.
    let weak = ui.as_weak();
    model.on_silk_toggled(move |show: bool| {
        if let Some(ui) = weak.upgrade() {
            if show {
                crystal_axis_ui::show_axis_for_session(&ui);
            }
            ui.global::<CrystalAxisModel>().invoke_overlay_changed();
        }
    });
}

// --- The "Figures ignore ..." note --------------------------------------------------------

/// Shows the note for `design` in `RenderEffectsModel` (empty while none of the three is on).
/// Called on every editor refresh, so a surface finish edit updates it too.
pub(in crate::gui) fn push_figures_note(ui: &MainWindow, design: &Design) {
    let model = ui.global::<RenderEffectsModel>();
    // The material's own families and structure draw too; `refresh` keeps these two current.
    let [inclusions, surface, structure] = with_own_physics(
        figures_flags(design),
        model.get_inclusion_own_count() > 0,
        model.get_structure_own(),
    );
    let note = figures_note_text(inclusions, surface, structure);
    model.set_figures_note(SharedString::from(note.as_deref().unwrap_or("")));
    model.set_figures_note_suffix(SharedString::from(
        note.map_or_default(|text| format!(" {text}")),
    ));
}

// --- The silk directions ----------------------------------------------------------------

/// The directions of the stone's inclusion families in the stone frame (unit vectors, either
/// sign), for the "Show Silk Directions" overlay. Empty while the toggle is off, no preset is
/// on, or the preset resolves to nothing for the traced material. A random-needle family has no
/// direction and gives none.
#[must_use]
pub(in crate::gui) fn silk_directions(ui: &MainWindow, material: &GemMaterial) -> Vec<Vec3> {
    if !ui.global::<RenderEffectsModel>().get_show_silk_directions() {
        return Vec::new();
    }
    inclusions::silk_directions(material.clone(), &crystal_axis_ui::control_effects(ui))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::{Edit, InclusionEffects, StructureEffects};
    use pleochroma_cut_test_support::app_source::source;
    use pleochroma_editor::EditorSession;

    /// The shipped code asks the shared rule whether the card is offered and keeps no
    /// condition of its own.
    #[test]
    fn the_stone_tab_asks_the_shared_rule_for_the_card() {
        let code = source("src/gui/render/physics_effects_ui.rs")
            .without_test_items(&[])
            .code();
        assert!(code.contains("card_shown("), "{code}");
        assert!(!code.contains("structure_kind"), "{code}");
    }

    /// A material, whether the design's choice is on, and what the card then does.
    struct CardCase {
        material: &'static str,
        on: bool,
        offered: bool,
        title: &'static str,
    }

    const fn card_case(
        material: &'static str,
        on: bool,
        offered: bool,
        title: &'static str,
    ) -> CardCase {
        CardCase {
            material,
            on,
            offered,
            title,
        }
    }

    /// The card is offered for the three structure materials and for a choice that is on.
    #[test]
    fn the_card_is_offered_for_a_structure_material_or_a_switched_on_choice() {
        const ROWS: [CardCase; 5] = [
            card_case("Diamond", false, false, "Play-of-Color"),
            card_case("Precious Opal (White)", false, true, "Play-of-Color"),
            card_case("Precious Opal (Black)", false, true, "Play-of-Color"),
            card_case("Labradorite", false, true, "Schiller"),
            card_case("Diamond", true, true, "Play-of-Color"),
        ];
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let ctx = Arc::new(Mutex::new(RenderContext::default()));
            let model = ui.global::<RenderEffectsModel>();
            for CardCase {
                material,
                on,
                offered,
                title,
            } in ROWS
            {
                ctx.lock().expect("the context").material_name = String::from(material);
                model.set_structure_on(on);
                refresh(&ui, &ctx);
                assert_eq!(
                    model.get_structure_available(),
                    offered,
                    "{material}, on: {on}"
                );
                assert_eq!(model.get_structure_title(), title, "{material}");
            }
        });
    }

    #[test]
    fn a_materials_own_physics_counts_in_the_note() {
        let own = with_own_physics([false, true, false], true, true);
        assert_eq!(own, [true, true, true]);
        assert_eq!(
            figures_note_text(own[0], own[1], own[2]).as_deref(),
            Some("Figures ignore Inclusions, Surface Finish and Play-of-Color.")
        );
        assert_eq!(
            with_own_physics([false; 3], false, false),
            [false, false, false]
        );
        let only_families = with_own_physics([false; 3], true, false);
        assert_eq!(
            figures_note_text(only_families[0], only_families[1], only_families[2]).as_deref(),
            Some("Figures ignore Inclusions.")
        );
    }

    /// The groups' choices commit as ONE undoable edit, and an unchanged write-back is no edit.
    #[test]
    fn the_three_groups_commit_as_one_undo_step() {
        let mut session = EditorSession::fresh();
        let effects = StoneRenderEffects {
            inclusions: InclusionEffects::of_preset("Fine Silk"),
            structure: Some(StructureEffects::from_spec(
                &pleochroma::optics::inclusions::bragg::StructureSpec::default_for("Labradorite")
                    .expect("spec"),
            )),
            edge_abrasion: pleochroma_cut_core::EdgeAbrasionEffects {
                width: 0.02,
                alpha: 0.3,
                halo_rq_nm: 0.0,
            },
            ..StoneRenderEffects::default()
        };
        let edit = pleochroma_editor::stone_look::effects_edit(&session.design, effects)
            .expect("a change");
        assert!(matches!(edit, Edit::SetRenderEffects { .. }));
        session.apply(edit).expect("the effects apply");
        assert!(pleochroma_editor::stone_look::effects_edit(&session.design, effects).is_none());
        session.undo().expect("undoes").expect("something to undo");
        assert!(session.design.render_effects.is_default());
    }
}
