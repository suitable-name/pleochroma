//! [`WebApp`]: everything the browser app knows, held once in an
//! `Rc<RefCell<WebApp>>` ([`super::Ctx::state`]). The UI is refreshed from it by the
//! small `push_*` functions in [`super::push`]; nothing reads state back out of the
//! Slint window except the values the user just edited there.
//!
//! The loaded design itself ([`DesignState`], [`DesignSource`]) is
//! `pleochroma_web_core::design_state`, and the last solve with the rule that keeps it current
//! ([`SolveState`], [`StepKind`]) is `pleochroma_web_core::solve_state`: both are tested natively.

use super::settings::{RenderSettings, WebPreferences};
use crate::render::viewport::ViewState;
use pleochroma::{
    geometry::meet_solver::SolvedTier,
    optics::{materials::GemMaterial, raytracer::surface::FacetingMachine},
};
use pleochroma_cut_core::{Design, crystal_axis::ColorPresetMemo, native::CustomMaterialSnapshot};
use pleochroma_web_core::{
    custom_material_store::StoredCustomMaterial,
    design_meta::uuid_v4_from_bytes,
    document_material::{
        FileMaterial, PrintedMaterial, adopt_stored_material, file_material, library_holds,
        printed_material,
    },
    settings::DEFAULT_AUTO_SOLVE_BUDGET_MS,
};
pub use pleochroma_web_core::{
    design_state::{DesignSource, DesignState},
    solve_state::{SolveState, StepKind},
};

use super::view_solve::ViewSolve;

/// An uploaded `.hdr` environment map, held for the renderer, which sends it to the
/// render Workers and the analysis Worker to decode. Checked against the browser caps on
/// upload (see `crate::io::hdr`).
pub struct HdrUpload {
    /// The file name, shown in the render view.
    pub name: String,
    /// The raw file bytes.
    pub bytes: Vec<u8>,
    /// Width in texels, from the header.
    pub width: u32,
    /// Height in texels, from the header.
    pub height: u32,
}

/// A stored material that was added to the open document.
pub struct Held {
    /// The name the design selects it by.
    pub name: String,
    /// What the cutter has to be warned of; `None` when the material was taken as it is.
    pub problem_note: Option<String>,
}

/// Everything the browser app knows. See the module doc comment.
pub struct WebApp {
    /// The loaded design, `None` until one is created, opened or restored.
    pub design: Option<DesignState>,
    /// The last solve of [`Self::design`].
    pub solve: SolveState,
    /// The masts the views draw from while [`Self::solve`] does not cover the design.
    pub view_solve: ViewSolve,
    /// Set by [`Self::replace_design`] and taken by the next `auto_solve`: an opened design
    /// is solved once whatever the auto-solve budget, so that only edits leave one unsolved.
    pub open_solve_due: bool,
    /// The custom materials the page offers: the stored library loaded at start-up
    /// ([`Self::custom_records`]) and, while its document is open, the material the open
    /// design's file carries, by name; the material combo lists them with the built-ins in one
    /// alphabetical order.
    pub custom_materials: Vec<GemMaterial>,
    /// The stored custom-material library as read at start-up and as the Material Editor
    /// keeps it: one record per material, the source to prefill from, overwrite in and delete
    /// from. Empty when `IndexedDB` is unavailable.
    pub custom_records: Vec<StoredCustomMaterial>,
    /// Material, lighting, exposure, light direction, backdrop, bounces, samples,
    /// camera and the current view tab.
    pub settings: RenderSettings,
    /// The choices of the Preferences dialog, stored in the settings payload with
    /// [`Self::settings`] and applied to the window at start-up.
    pub preferences: WebPreferences,
    /// The Faceting Machine preference: where the polishing scratches on a finished facet
    /// point. Stored in the settings payload with [`Self::settings`] and edited in the
    /// Preferences dialog's Faceting Machine section (`editor::settings::machine`).
    pub faceting_machine: FacetingMachine,
    /// The render target size and camera pose the renderer uses.
    pub view: ViewState,
    /// The Render view's logical size in logical pixels, as `AppModel.render-size-changed` last
    /// reported it: the letterbox `views::surface_overlay` maps the Render tab's marks through.
    pub render_view_size: (f32, f32),
    /// An uploaded environment map, if any.
    pub hdr: Option<HdrUpload>,
    /// The view of a render job that shows, if any, with the look it replaced. Never
    /// stored: a reload starts with the person's own.
    pub job_view: Option<crate::render::job_view::JobView>,
    /// Whether the Crystal Axis overlay also draws the stone's silk directions ("Show Silk
    /// Directions" on the Stone tab's Clarity card): a session-only view aid, never saved with
    /// the design or the settings (the desktop's `RenderEffectsModel.show_silk_directions`).
    pub show_silk_directions: bool,
    /// The tier selected in the tier list and the Solid / Diagram views. A plain selection
    /// also empties `EditorSession::multi_selected`. The views
    /// redraw on their own when this or the multi-selection changes; call
    /// `crate::views::request_refresh` for an immediate redraw.
    pub selected_tier: Option<usize>,
    /// The auto-solve budget in milliseconds (the dock's "Auto-solve" combo: Off, 150 ms,
    /// 300 ms, 1 s, 3 s; persisted in the settings payload). After an edit a debounced
    /// re-solve is scheduled while the design's own last solve took less than this; `0`
    /// is off, and an edited design then reads "stale" until Solve is pressed.
    pub auto_solve_budget_ms: u32,
    /// Counts the wholesale design replacements (New, Open, Load, library open): the
    /// generation counter continues across them, so the Solid and Diagram views compare
    /// this to know the stone they drew belongs to a design that is gone
    /// (`pleochroma_web_core::solid_refresh::DesignEpoch`).
    pub design_epoch: u64,
    /// The color-named Crystal Axis presets of the materials the page shows its document
    /// with: the Stone tab and the Rough Planner share it (the planner holds a clone).
    pub color_presets: ColorPresetMemo,
    /// Counts the presses of "Set as Baseline": a press that is still waiting for a solve
    /// sets nothing once a newer one was made (`editor::baseline::set_from_design_now`).
    pub baseline_intent: u64,
}

impl WebApp {
    /// A fresh app with restored (or default) `settings` and no design.
    #[must_use]
    pub fn new(settings: RenderSettings) -> Self {
        let view = ViewState::from_settings(&settings);
        Self {
            design: None,
            solve: SolveState::NotSolved,
            view_solve: ViewSolve::NONE,
            open_solve_due: false,
            custom_materials: Vec::new(),
            custom_records: Vec::new(),
            settings,
            preferences: WebPreferences::DEFAULT,
            faceting_machine: FacetingMachine::DEFAULT,
            view,
            render_view_size: (800.0, 600.0),
            hdr: None,
            job_view: None,
            show_silk_directions: false,
            selected_tier: None,
            auto_solve_budget_ms: DEFAULT_AUTO_SOLVE_BUDGET_MS,
            design_epoch: 0,
            color_presets: ColorPresetMemo::default(),
            baseline_intent: 0,
        }
    }

    /// The current design's generation, or `None` without a design.
    #[must_use]
    pub fn generation(&self) -> Option<u64> {
        self.design.as_ref().map(|d| d.session.current_generation())
    }

    /// The solve a view draws from: the design's own where it covers the design as it is
    /// now, else the views' own ([`Self::view_solve`]) where that one does.
    #[must_use]
    pub fn drawn_solve(&self) -> &SolveState {
        let current = self.generation();
        let covers = |state: &SolveState| {
            matches!(
                state,
                SolveState::Solved { generation, .. } | SolveState::Failed { generation, .. }
                    if Some(*generation) == current
            )
        };
        if !covers(&self.solve) && covers(&self.view_solve.state) {
            &self.view_solve.state
        } else {
            &self.solve
        }
    }

    /// [`Self::drawn_solve`]'s tiers when it covers the current generation: the masts of the
    /// stone on screen, which all that describes that stone reads.
    #[must_use]
    pub fn drawn_solved(&self) -> Option<&[SolvedTier]> {
        self.drawn_solve().current_solved(self.generation())
    }

    /// The cached solve's tiers when it matches the current generation.
    #[must_use]
    pub fn current_solved(&self) -> Option<&[SolvedTier]> {
        self.solve.current_solved(self.generation())
    }

    /// Keeps a finished solve current after the step the design just took, when that step
    /// only changed a finish; the rule is `SolveState::keep_after_step`'s. A shown Deep Solve
    /// verdict is re-stamped along with it ([`crate::editor::deep_solve::keep_current`]).
    ///
    /// Call it once, right after the step, before the views and the auto-solve look at the
    /// state. [`StepKind`] says which history entry holds the edit the step ran.
    pub fn keep_solve_after_step(&mut self, step: StepKind) -> bool {
        self.solve.keep_after_step(
            self.design.as_ref(),
            step,
            crate::editor::deep_solve::keep_current,
        )
    }

    /// Keeps a finished solve current after a History-tab jump that walked `finish_only`
    /// steps only (`JumpOutcome::finish_only`); the rule is `SolveState::keep_after_jump`'s.
    /// Call it once, right after the jump, and only when the jump succeeded and moved.
    pub fn keep_solve_after_jump(&mut self, finish_only: bool) -> bool {
        self.solve.keep_after_jump(
            self.design.as_ref(),
            finish_only,
            crate::editor::deep_solve::keep_current,
        )
    }

    /// Installs `design` in place of the current one (continuing the generation
    /// counter, so any in-flight job sees the change) and forgets the old solve. A design
    /// whose `[meta] id` is missing or not a UUID gets a fresh version-4 one, so every open
    /// design has the id its saved variants are kept under.
    ///
    /// The design just opened is the new Baseline: the Baseline store holds it as
    /// `Origin::Opened` and the first solve of its generation fills its masts. The trials
    /// kept for the design before are cleared with it.
    pub fn replace_design(&mut self, mut design: DesignState) {
        let _ = pleochroma_web_core::design_meta::ensure_design_id(
            &mut design.metadata,
            super::stamp::random_id_bytes(),
        );
        if let Some(previous) = &self.design {
            design.session.continue_generation_from(&previous.session);
        }
        self.exchange_carried_material(&mut design);
        self.design_epoch += 1;
        let epoch = self.design_epoch;
        let awaiting = design.session.current_generation();
        let label = pleochroma_editor::view_model::yield_report::design_label_text(
            design.asc_filename.as_deref(),
        );
        self.design = Some(design);
        self.solve = SolveState::NotSolved;
        self.open_solve_due = true;
        self.selected_tier = None;
        if let Some(opened) = self.design.as_ref() {
            crate::editor::baseline::install_opened(
                &opened.session.design,
                epoch,
                awaiting,
                &label,
            );
        }
        // The trials kept for the design before are gone with it.
        crate::editor::trials::clear();
    }

    /// What `.asc`, `.gcs`, the cutting sheets and Cutting Mode print of the open document
    /// `state`: its material under the name its file states, with that material's data as it is
    /// now.
    ///
    /// # Errors
    ///
    /// The design names a carried material whose data this build cannot use.
    pub fn printed_material(&self, state: &DesignState) -> Result<PrintedMaterial, String> {
        printed_material(
            &state.session.design,
            state.embedded(),
            &self.custom_records,
            &self.custom_materials,
        )
    }

    /// The catalogue without the materials the open document holds itself: what a newly opened
    /// file's selection name must not collide with.
    #[must_use]
    pub fn catalogue_without_carried(&self) -> Vec<GemMaterial> {
        let held = self.design.as_ref();
        self.custom_materials
            .iter()
            .filter(|gem| held.is_none_or(|state| state.embedded_named(Some(&gem.name)).is_none()))
            .cloned()
            .collect()
    }

    /// Takes the open document's own materials out of the catalogue and puts `next`'s in.
    /// A new design that selects one of the old document's keeps it.
    fn exchange_carried_material(&mut self, next: &mut DesignState) {
        if let Some(old) = self.design.as_ref() {
            for carried in &old.carried {
                let name = &carried.embedded.selection_name;
                self.custom_materials.retain(|gem| gem.name != *name);
                if next.embedded().is_none()
                    && carried.embedded.is_selected_by(&next.session.design)
                {
                    next.carried.push(carried.clone());
                }
            }
        }
        self.custom_materials.extend(
            next.carried
                .iter()
                .filter_map(|carried| carried.optics.clone()),
        );
    }

    /// Gives the open document the material `data` a stored design (a variant) carries, naming
    /// `design`'s material as the document selects it. Returns what was added when the
    /// document did not hold that material yet.
    pub fn hold_stored_material(
        &mut self,
        design: &mut Design,
        data: Option<CustomMaterialSnapshot>,
    ) -> Option<Held> {
        let state = self.design.as_mut()?;
        let taken = adopt_stored_material(
            design,
            data,
            &self.custom_records,
            &state.carried,
            &self.custom_materials,
            || uuid_v4_from_bytes(super::stamp::random_id_bytes()),
        )?;
        self.custom_materials.extend(taken.material.optics.clone());
        let name = taken.material.embedded.selection_name.clone();
        let problem_note = taken.problem.then_some(taken.note);
        state.carried.push(taken.material);
        Some(Held { name, problem_note })
    }

    /// Takes a material [`Self::hold_stored_material`] added out of the document again.
    pub fn release_stored_material(&mut self, selection_name: &str) {
        if let Some(state) = self.design.as_mut() {
            state
                .carried
                .retain(|carried| carried.embedded.selection_name != selection_name);
        }
        self.custom_materials
            .retain(|gem| gem.name != selection_name);
    }

    /// What a file of `design`, which is the open document's or one of its variants', names
    /// and carries.
    ///
    /// # Errors
    ///
    /// The sentence for a library material whose color or pattern cannot be written.
    pub fn design_file_material(&self, design: &Design) -> Result<FileMaterial, String> {
        let embedded = self
            .design
            .as_ref()
            .and_then(|state| state.embedded_named(design.material.name.as_deref()));
        file_material(design, embedded, &self.custom_records)
    }

    /// Moves the open design onto the library's material when the library, arrived after the
    /// design (a reload restores the design first), holds a carried material's very data.
    /// Returns whether it did. A design that already has undo or redo steps keeps what it
    /// carries: those steps name it.
    pub fn adopt_library_material(&mut self) -> bool {
        let Some(state) = self.design.as_mut() else {
            return false;
        };
        let history = state.session.history();
        if history.len_undo() > 0 || history.len_redo() > 0 {
            return false;
        }
        let (held, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut state.carried)
            .into_iter()
            .partition(|carried| library_holds(&self.custom_records, &carried.embedded));
        state.carried = kept;
        if held.is_empty() {
            return false;
        }
        for carried in &held {
            let embedded = &carried.embedded;
            self.custom_materials
                .retain(|gem| gem.name != embedded.selection_name);
            embedded.restore_native_name(&mut state.session.design);
        }
        // The Baseline kept at the open names the material too.
        let label = pleochroma_editor::view_model::yield_report::design_label_text(
            state.asc_filename.as_deref(),
        );
        crate::editor::baseline::install_opened(
            &state.session.design,
            self.design_epoch,
            state.session.current_generation(),
            &label,
        );
        true
    }

    /// The stored library record of the custom material called `name` (ignoring ASCII case),
    /// or `None` when the library holds none of that name.
    #[must_use]
    pub fn custom_record(&self, name: &str) -> Option<&StoredCustomMaterial> {
        self.custom_records
            .iter()
            .find(|stored| stored.record.name.eq_ignore_ascii_case(name))
    }
}
