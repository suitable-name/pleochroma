//! Typical zoning of the stone's species, applied in one step from the Color popup and the Stone
//! tab (`Zoning.apply_typical_pattern`).
//!
//! The pattern is built on the stone's color without a pattern ([`Target::own_material`]). The
//! saved colors of the material are read from the library, the colors of the pattern are matched
//! on a background thread (`color_pattern::solve_pattern_colors`), and it is applied through
//! the guarded `Port::apply_typical_pattern`: an open design takes it as one undo step, a preview
//! keeps it for the view only. A request ends with its design. A stone or material that changed
//! meanwhile is refused, never recolored. A Watermelon or Reverse Watermelon also turns the
//! Crystal Axis through the table, as watermelons are cut, within that step.

use crate::gui::messages::MessageKind;
#[cfg(feature = "ui-harness")]
use std::sync::atomic::{AtomicU64, Ordering};
use std::{
    cell::RefCell,
    sync::{Arc, atomic::AtomicBool},
};

use pleochroma::optics::materials::variants::ColorVariant;
use pleochroma_cut_core::material::pattern::{
    ColorPattern, TypicalPattern, typical_patterns, wants_axis_through_table,
};
use pleochroma_editor::{
    color_pattern::{
        solve_pattern_colors,
        stone::{NO_TYPICAL_ZONING_HINT, TYPICAL_COLORS_UNMATCHED_HINT, TypicalState},
    },
    lch_color::{face_up_path_mm, shown_stone_width_mm},
};
use slint::{ComponentHandle, SharedString};

use super::{Port, Target, chip_refusal, refresh_preview};
use crate::{
    CrystalAxisModel, MainWindow, Zoning,
    gui::{
        background::{Asked, CancelOnDrop, Lost, Question, run_in_background},
        color_pattern::{saved_zone_variants, zone_variants},
        model_sync::set_options,
        show_toast, vault_desk,
    },
};

/// What a request that could not end says first.
const NOT_APPLIED: &str = "The zoning could not be applied";

/// Writes `state` to the `Zoning` global. The list of chips keeps its model while the labels
/// are the same, so a chip keeps the keyboard.
pub(super) fn push(zoning: &Zoning<'_>, state: &TypicalState) {
    zoning.set_typical_pattern_species(state.species.as_str().into());
    let labels: Vec<SharedString> = state
        .labels
        .iter()
        .map(|label| SharedString::from(*label))
        .collect();
    set_options(&zoning.get_typical_pattern_labels(), &labels, |model| {
        zoning.set_typical_pattern_labels(model);
    });
    zoning.set_typical_pattern_index(state.index);
}

/// The newest typical zoning of the window: its question and the flag that stops its matching.
#[derive(Default)]
struct Typical {
    question: Question,
    running: Option<CancelOnDrop>,
}

crate::gui::window_local::window_local! {
    /// The state of a running request; its port travels in the continuation.
    static TYPICAL: Typical, holds: |_| false;
}

/// Numbers the matchings for the harness's gate.
#[cfg(feature = "ui-harness")]
static LANDING_NUMBER: AtomicU64 = AtomicU64::new(0);

/// Ends the running request: the design it was made for is replaced.
pub(in crate::gui::editor) fn drop_request() {
    TYPICAL.with_mut(|typical| {
        typical.question.withdraw();
        typical.running = None;
    });
}

/// Ends the running request with a Warning that says why.
fn end_with(ui: &MainWindow, message: &str) {
    ui.global::<Zoning>().set_typical_pattern_busy(false);
    TYPICAL.with_mut(|typical| typical.running = None);
    show_toast(ui, message, MessageKind::Warning);
}

impl Port {
    /// Applies entry `index` of the stone's typical patterns: builds it on the stone's own
    /// color, matches its colors in the background and then applies it. The error is the
    /// sentence for why it cannot start; a later failure is reported as a toast.
    pub(super) fn apply_typical(&self, ui: &MainWindow, index: usize) -> Result<(), String> {
        let target = self.capture()?;
        let entry = *typical_patterns(&target.material.name)
            .get(index)
            .ok_or_else(|| NO_TYPICAL_ZONING_HINT.to_owned())?;
        let cancel = CancelOnDrop::new();
        let flag = cancel.shared();
        // The newer request cancels the older one and takes over its busy state.
        let asked = TYPICAL.with_mut(|typical| {
            typical.running = Some(cancel);
            typical.question.ask()
        });
        ui.global::<Zoning>().set_typical_pattern_busy(true);
        let name = target.material.name.clone();
        let port = self.clone();
        vault_desk::read(
            ui,
            asked.clone(),
            move |vault| vault.read(|db| saved_zone_variants(db, &name)),
            move |ui: &MainWindow, saved| match saved {
                Err(lost) => end_with(ui, &lost.sentence(NOT_APPLIED)),
                Ok(saved) => match port.typical_job(&target, entry, &saved) {
                    Err(message) => end_with(ui, &message),
                    Ok((pattern, path_mm)) => {
                        start_matching(ui, port, asked, target, pattern, path_mm, flag);
                    }
                },
            },
        );
        Ok(())
    }

    /// The pattern of `entry` on the stone `target` with the cutter's `saved` colors, and the
    /// light path its colors are matched at. The error is the sentence for a stone whose own
    /// color cannot be read.
    fn typical_job(
        &self,
        target: &Target,
        entry: TypicalPattern,
        saved: &[ColorVariant],
    ) -> Result<(ColorPattern, f64), String> {
        let width = shown_stone_width_mm(target.width);
        // The species' color variants that fit this stone: a zone whose color is one of them (the
        // rubellite core of a tourmaline, the yellow rim of a parti-color sapphire) takes it.
        let variants = zone_variants(&target.material, saved);
        // The stone's own color per direction: a pleochroic stone never gets a one-color zone.
        let own = self.own_color(target, width, &variants)?;
        Ok((
            entry.for_stone_on(&own, &variants),
            face_up_path_mm(Some(width)),
        ))
    }
}

/// Starts matching the colors of `pattern` for the request `asked`; `cancel` stops it.
fn start_matching(
    ui: &MainWindow,
    port: Port,
    asked: Asked,
    target: Target,
    pattern: ColorPattern,
    path_mm: f64,
    cancel: Arc<AtomicBool>,
) {
    let expected = RefCell::new(target);
    #[cfg(feature = "ui-harness")]
    let number = {
        let number = LANDING_NUMBER.fetch_add(1, Ordering::SeqCst) + 1;
        crate::harness_support::STONE_ZONING_LANDINGS.opened(number);
        number
    };
    run_in_background(
        "typical-zoning",
        ui,
        move || solve_pattern_colors(pattern, path_mm, &cancel),
        move |ui: &MainWindow, solved| {
            #[cfg(feature = "ui-harness")]
            crate::harness_support::STONE_ZONING_LANDINGS.deliver(number, ui, move |ui| {
                let kept = asked.still_wanted();
                land(ui, &port, &asked, &expected, solved);
                kept
            });
            #[cfg(not(feature = "ui-harness"))]
            land(ui, &port, &asked, &expected, solved);
        },
    );
}

/// The colors of the request `asked` are matched (`Ok(None)`: they could not be): applies the
/// pattern to the stone it was made for. A stone that was left takes nothing and nothing is
/// said.
fn land(
    ui: &MainWindow,
    port: &Port,
    asked: &Asked,
    expected: &RefCell<Target>,
    solved: Result<Option<ColorPattern>, Lost>,
) {
    // A newer request or a replaced design: the busy state is not this one's any more.
    if !asked.still_wanted() {
        return;
    }
    ui.global::<Zoning>().set_typical_pattern_busy(false);
    TYPICAL.with_mut(|typical| typical.running = None);
    if port.left_behind(&expected.borrow()) {
        return;
    }
    let message = match solved {
        Err(lost) => lost.sentence(NOT_APPLIED),
        Ok(None) => TYPICAL_COLORS_UNMATCHED_HINT.to_owned(),
        Ok(Some(pattern)) => {
            let on_design = expected.borrow().design.is_some();
            let through_table = wants_axis_through_table(&pattern);
            match port.apply_typical_pattern(expected, pattern) {
                Ok(()) => {
                    // A watermelon is cut across c, so its rings show face up only with the
                    // Crystal Axis through the table. A design already has it (one step with the
                    // pattern); the preset shows the axis, raises its lesson event and turns a
                    // preview's.
                    if through_table {
                        ui.global::<CrystalAxisModel>()
                            .invoke_geometry_preset_chosen(0);
                    }
                    refresh_preview(ui, on_design);
                    return;
                }
                Err(why) => chip_refusal(&why).to_owned(),
            }
        }
    };
    show_toast(ui, &message, MessageKind::Warning);
}

#[cfg(test)]
mod tests {
    use super::super::EditorState;
    use super::super::tests::{design_stone, solved};
    use super::*;
    use crate::bridge::render_thread::{PlanesOwner, RenderContext};
    use crate::gui::editor::callbacks::clear_analysis_results;
    use pleochroma::optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::{AbsorptionUnit, GemMaterial, variants::VariantProvenance},
    };
    use pleochroma_cut_core::{
        MaterialSelection,
        material::pattern::{ColorRef, TemplateId, apply_color_pattern},
    };
    use pleochroma_cut_ui_units::{Calls, on_ui_thread};
    use pleochroma_editor::color_pattern::stone::state_of;
    use slint::Model;
    use std::{cell::Cell, rc::Rc, sync::atomic::Ordering};

    fn target(name: &str, pattern: Option<ColorPattern>) -> Target {
        let material = GemMaterial::by_name(name).expect("built in");
        Target {
            owner: PlanesOwner::Catalogue { entry_id: 1 },
            rendered: material.clone(),
            material,
            custom: Arc::default(),
            width: 7.0,
            design: None,
            epoch: 0,
            pattern,
        }
    }

    #[test]
    fn a_run_that_is_let_go_stops_its_work() {
        use crate::gui::window_local::release_all;

        let install = || {
            let cancel = CancelOnDrop::new();
            let flag = cancel.shared();
            TYPICAL.with_mut(|typical| typical.running = Some(cancel));
            flag
        };

        let replaced = install();
        TYPICAL.with_mut(|typical| typical.running = None);
        assert!(replaced.load(Ordering::SeqCst));

        let released = install();
        release_all();
        assert!(released.load(Ordering::SeqCst));
    }

    fn window() -> MainWindow {
        MainWindow::new().expect("the window is built")
    }

    /// A question of this window's typical zoning, as a press of a chip asks it.
    fn ask() -> Asked {
        TYPICAL.with_mut(|typical| typical.question.ask())
    }

    #[test]
    fn an_unchanged_species_keeps_its_list_of_chips() {
        on_ui_thread(|| {
            let ui = window();
            let zoning = ui.global::<Zoning>();
            push(&zoning, &state_of("Sapphire", None));
            let kept = zoning.get_typical_pattern_labels();
            let banded = solved("Sapphire", 1);
            push(&zoning, &state_of("Sapphire", Some(&banded)));
            assert_eq!(zoning.get_typical_pattern_labels(), kept);
            assert_eq!(zoning.get_typical_pattern_index(), 1);

            push(&zoning, &state_of("Tourmaline", None));
            let other = zoning.get_typical_pattern_labels();
            assert_ne!(other, kept);
            assert_eq!(other.row_count(), 4);

            push(&zoning, &TypicalState::default());
            assert_eq!(zoning.get_typical_pattern_labels().row_count(), 0);
            assert_eq!(zoning.get_typical_pattern_species(), "");
            assert_eq!(zoning.get_typical_pattern_index(), -1);
        });
    }

    #[test]
    fn a_typical_job_takes_the_saved_colors_it_was_given() {
        let stone = design_stone("Sapphire");
        let entry = typical_patterns("Sapphire")[1];
        let sapphire = target("Sapphire", None);
        let (pattern, path_mm) = stone
            .port
            .typical_job(&sapphire, entry, &[])
            .expect("the job");
        assert_eq!(
            pattern.base.color.variant_key(),
            Some("sapphire.golden_yellow")
        );
        assert_eq!(path_mm.to_bits(), face_up_path_mm(Some(7.0)).to_bits());

        let mine = ColorVariant {
            key: "user.mine".to_owned(),
            label: "Mine".to_owned(),
            material: "Sapphire".to_owned(),
            absorption: AbsorptionTensor::uniaxial(
                vec![AbsorptionBand::energy(540.0, 3000.0, 0.6)],
                vec![AbsorptionBand::energy(450.0, 3000.0, 0.3)],
            ),
            unit: AbsorptionUnit::PerMm,
            reference_path_mm: 7.0,
            provenance: VariantProvenance::User,
        };
        let (with_mine, _) = stone
            .port
            .typical_job(&sapphire, entry, &[mine])
            .expect("the job");
        assert_eq!(with_mine.base.color, pattern.base.color);

        let glass = GemMaterial::new_custom("House Glass", 1.6, 0.0, 0.0, [0.1, 0.2, 0.4]);
        let mut house = target("Sapphire", None);
        house.material = glass.clone();
        house.rendered = glass;
        RenderContext::lock(&stone.ctx).active_planes = Arc::default();
        assert_eq!(
            stone.port.typical_job(&house, entry, &[]).map(|_| ()),
            Err("Wait for the stone geometry before editing its color pattern.".to_owned())
        );
    }

    #[test]
    fn a_zoning_request_ends_with_its_design() {
        on_ui_thread(|| {
            let ui = window();
            let stone = design_stone("Sapphire");
            let asked = ask();
            let cancel = CancelOnDrop::new();
            let flag = cancel.shared();
            TYPICAL.with_mut(|typical| typical.running = Some(cancel));
            let zoning = ui.global::<Zoning>();
            zoning.set_typical_pattern_busy(true);
            let expected = RefCell::new(stone.port.capture().expect("the stone is on view"));

            stone
                .state
                .borrow_mut()
                .replace_wholesale(EditorState::fresh());
            assert!(flag.load(Ordering::SeqCst));
            assert!(!asked.still_wanted());
            // Nothing runs any more: a second replacement finds nothing to end.
            stone
                .state
                .borrow_mut()
                .replace_wholesale(EditorState::fresh());

            clear_analysis_results(&ui);
            assert!(!zoning.get_typical_pattern_busy());

            zoning.set_typical_pattern_busy(true);
            let solved = Ok(Some(solved("Sapphire", 0)));
            land(&ui, &stone.port, &asked, &expected, solved);
            assert!(zoning.get_typical_pattern_busy(), "a newer request's state");
            assert_eq!(ui.get_toast_message(), "");
            assert_eq!(stone.state.borrow().history_position(), 0);
        });
    }

    #[test]
    fn the_answer_of_the_matching_is_applied_or_said() {
        #[derive(Clone, Copy, PartialEq)]
        enum Meanwhile {
            Nothing,
            MaterialChanged,
            StateHeld,
        }
        /// The answer of the matching, what happens meanwhile and the sentence said.
        type Row<'a> = (Result<Option<ColorPattern>, Lost>, Meanwhile, &'a str);
        on_ui_thread(|| {
            let entry = || Ok(Some(solved("Sapphire", 0)));
            let lost = Lost::Panicked.sentence("The zoning could not be applied");
            let rows: [Row<'_>; 5] = [
                (entry(), Meanwhile::Nothing, ""),
                (
                    Ok(None),
                    Meanwhile::Nothing,
                    "The colors of this zoning could not be matched.",
                ),
                (Err(Lost::Panicked), Meanwhile::Nothing, &lost),
                (
                    entry(),
                    Meanwhile::MaterialChanged,
                    "The stone changed while its colors were matched. Choose the zoning again.",
                ),
                (
                    entry(),
                    Meanwhile::StateHeld,
                    "The design is busy. Try again in a moment.",
                ),
            ];
            for (solved, meanwhile, said) in rows {
                let ui = window();
                let stone = design_stone("Sapphire");
                let zoning = ui.global::<Zoning>();
                assert_eq!(
                    stone.port.apply_typical(&ui, 99),
                    Err(NO_TYPICAL_ZONING_HINT.to_owned())
                );
                assert!(!zoning.get_typical_pattern_busy());
                let expected = RefCell::new(stone.port.capture().expect("the stone is on view"));
                let asked = ask();
                zoning.set_typical_pattern_busy(true);
                if meanwhile == Meanwhile::MaterialChanged {
                    stone.state.borrow_mut().design.material.name = Some("Ruby".to_owned());
                }
                let held =
                    (meanwhile == Meanwhile::StateHeld).then(|| stone.state.borrow_mut());
                land(&ui, &stone.port, &asked, &expected, solved);
                drop(held);
                assert_eq!(ui.get_toast_message(), said);
                assert!(!zoning.get_typical_pattern_busy());
                let applied = usize::from(said.is_empty());
                assert_eq!(stone.state.borrow().history_position(), applied, "{said}");
            }
        });
    }

    #[test]
    fn a_watermelon_turns_the_crystal_axis_once() {
        on_ui_thread(|| {
            let ui = window();
            let stone = design_stone("Tourmaline");
            let chosen = Calls::<i32>::default();
            ui.global::<CrystalAxisModel>()
                .on_geometry_preset_chosen(chosen.sink());
            for (index, expected_calls) in [(0, vec![0]), (2, Vec::new())] {
                let expected = RefCell::new(stone.port.capture().expect("the stone is on view"));
                let asked = ask();
                let pattern = solved("Tourmaline", index);
                land(&ui, &stone.port, &asked, &expected, Ok(Some(pattern)));
                assert_eq!(chosen.take(), expected_calls, "entry {index}");
            }
        });
    }

    #[test]
    fn a_preview_that_was_left_takes_no_pattern_and_says_nothing() {
        on_ui_thread(|| {
            let ui = window();
            let stone = design_stone("Sapphire");
            let owner = |entry_id| {
                RenderContext::lock(&stone.ctx).planes_owner =
                    PlanesOwner::Catalogue { entry_id };
            };
            let refreshes = Rc::new(Cell::new(0));
            let counted = Rc::clone(&refreshes);
            ui.global::<crate::ViewportModel>()
                .on_render_color_refresh(move || counted.set(counted.get() + 1));
            owner(12);
            let expected = RefCell::new(stone.port.capture().expect("the stone is on view"));
            let pattern = solved("Sapphire", 0);
            let shown = || {
                RenderContext::lock(&stone.ctx)
                    .current_view_color_pattern()
                    .cloned()
            };

            owner(13);
            let asked = ask();
            land(&ui, &stone.port, &asked, &expected, Ok(Some(pattern.clone())));
            assert_eq!(ui.get_toast_message(), "");
            assert_eq!(shown(), None);
            assert_eq!(refreshes.get(), 0);

            owner(12);
            let asked = ask();
            land(&ui, &stone.port, &asked, &expected, Ok(Some(pattern.clone())));
            assert_eq!(shown(), Some(pattern));
            assert_eq!(refreshes.get(), 1);
        });
    }

    #[test]
    fn the_variants_of_a_sapphire_make_its_parti_color_rim_a_variant() {
        let sapphire = GemMaterial::by_name("Sapphire").expect("built in");
        let variants = zone_variants(&sapphire, &[]);
        assert!(
            variants
                .iter()
                .any(|variant| variant.key == "sapphire.golden_yellow")
        );
        let entry = typical_patterns("Sapphire")[1];
        assert_eq!(entry.template, TemplateId::PartiColor);
        let pattern = entry.for_stone([40.0, 45.0, 265.0], &variants);
        // The rim takes the Golden Yellow first; the Yellow is its fallback.
        assert_eq!(
            pattern.base.color.variant_key(),
            Some("sapphire.golden_yellow")
        );
        // The blue core is the Sapphire's Material Default, so nothing is left to solve.
        assert_eq!(
            pattern.zones[0].color.variant_key(),
            Some("sapphire.default")
        );
        assert_eq!(pattern.unsolved_colors(), [] as [ColorRef; 0]);
    }

    #[test]
    fn the_own_color_of_a_stone_ignores_the_pattern_it_has() {
        let pattern = solved("Sapphire", 0);
        let plain = GemMaterial::sapphire();
        let zoned = apply_color_pattern(plain.clone(), &pattern, 7.0).expect("applies");
        assert!(zoned.zoning.is_some());

        // A design: its selection is resolved again with the pattern dropped.
        let mut design = target("Sapphire", Some(pattern.clone()));
        design.material = zoned.clone();
        design.rendered = zoned.clone();
        design.design = Some(pleochroma_editor::color_pattern::stone::StoneSource {
            epoch: 1,
            selection: MaterialSelection::none().with_color_pattern(Some(pattern.clone())),
            traced: zoned.clone(),
            width_mm: 7.0,
        });
        let own = design.own_material();
        assert!(
            own.zoning.is_none(),
            "the pattern is not part of the own color"
        );
        assert_eq!(own.name, "Sapphire");

        // A preview with a pattern: the untinted source. Without one: what it renders.
        let mut preview = target("Sapphire", Some(pattern));
        preview.rendered = zoned;
        assert_eq!(preview.own_material(), preview.material);
        let mut bare = target("Sapphire", None);
        bare.rendered = plain.with_body_color([0.1, 0.2, 0.4]);
        assert_eq!(bare.own_material(), bare.rendered);
    }
}
