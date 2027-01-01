use super::failure::{Failure, RefusedAction};
use super::{
    PhysicsState, SolveJob, SolveKind, SolveSummary, Target, prefill::recipe_proposal,
    progress_line, refresh, same_items,
};
use crate::gui::optics::physics_solver::SolveFailure;
use pleochroma::optics::chromophore::{
    ChromophoreCatalogue, ColorRecipe, PhysicsSolveError, SolveProgress, SolveResult,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

impl PhysicsState {
    // ---- solver ----

    /// Cancels the in-flight solve (if any) and bumps the generation, so a late result is dropped.
    pub fn cancel_solves(&mut self) {
        if let Some(token) = self.cancel.take() {
            token.store(true, Ordering::SeqCst);
        }
        self.progress = None;
        self.asks.stop_asked = false;
        self.generation += 1;
        self.solving = false;
        self.solving_kind = None;
        self.pending_history = None;
        self.failure = None;
    }

    pub(super) fn begin_solve(
        &mut self,
        kind: SolveKind,
        lab: [f64; 3],
        srgb: Option<[u8; 3]>,
        catalogue: &ChromophoreCatalogue,
    ) -> SolveJob {
        let previous = self.pending_history.take().or_else(|| self.snapshot());
        self.cancel_solves();
        self.pending_history = previous;
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(Arc::clone(&cancel));
        let progress = Arc::new(SolveProgress::new());
        self.progress = Some(Arc::clone(&progress));
        self.found.clear();
        self.summary = None;
        self.solving = true;
        self.solving_kind = Some(kind);
        self.target = srgb.map(|srgb| Target { lab, srgb });
        let locked: Vec<(String, f64)> = self.recipe().map_or_default(|r| {
            r.entries
                .iter()
                .filter(|e| self.locked.contains(&e.id))
                .map(|e| (e.id.clone(), e.amount))
                .collect()
        });
        SolveJob {
            generation: self.generation,
            host: self.host_id.clone(),
            target_lab: lab,
            reference_path_mm: self.reference_path_mm(),
            locked,
            fermi: self
                .recipe()
                .map_or_else(
                    || Self::default_fermi(&self.host_id, catalogue),
                    |r| r.fermi,
                ),
            max_evals: self.search_evals,
            max_items: self.search_max_items,
            cancel,
            progress,
        }
    }

    /// The user picked `srgb` as the target color: the job that solves for it.
    pub fn pick(&mut self, srgb: [u8; 3], catalogue: &ChromophoreCatalogue) -> SolveJob {
        let lab = pleochroma::color::body_color::srgb_to_lab(srgb.map(|c| f64::from(c) / 255.0));
        self.begin_solve(SolveKind::Pick, lab, Some(srgb), catalogue)
    }

    /// Applies the current outcome and clears its busy state. A failed solve keeps the
    /// current recipe and undo history. Returns false for a stale or cancelled job.
    pub fn finish_solve(
        &mut self,
        generation: u64,
        result: Result<SolveResult, SolveFailure>,
        catalogue: &ChromophoreCatalogue,
    ) -> bool {
        if generation != self.generation || !self.solving {
            return false;
        }
        self.solving = false;
        self.solving_kind = None;
        self.cancel = None;
        self.progress = None;
        let stopped = std::mem::take(&mut self.asks.stop_asked);
        if let Err(failure) = result.and_then(|result| {
            self.install_solution(result, stopped, catalogue)
                .map_err(SolveFailure::from)
        }) {
            self.pending_history = None;
            self.failure = Some(match failure {
                SolveFailure::Solver(PhysicsSolveError::NoVerifiedRecipe { .. }) if stopped => {
                    Failure::Stopped
                }
                other => Failure::Search(other),
            });
        }
        true
    }

    fn install_solution(
        &mut self,
        result: SolveResult,
        stopped: bool,
        catalogue: &ChromophoreCatalogue,
    ) -> Result<(), PhysicsSolveError> {
        let path = self.reference_path_mm();
        if !path.is_finite() || path <= 0.0 {
            return Err(PhysicsSolveError::InvalidReferencePath);
        }
        let at_path = |mut recipe: ColorRecipe| -> Result<ColorRecipe, PhysicsSolveError> {
            recipe.reference_path_mm = path;
            refresh(&mut recipe, catalogue)
                .map_err(|_| PhysicsSolveError::RecipeDidNotResolve)?;
            Ok(recipe)
        };
        let recipe = at_path(result.recipe)?;
        // The answer and alternatives must all resolve at the editor's current path.
        let found = std::iter::once(Ok(recipe.clone()))
            .chain(
                result
                    .alternatives
                    .into_iter()
                    .map(|other| at_path(other.recipe)),
            )
            .collect::<Result<_, _>>()?;
        self.install(recipe, catalogue);
        self.found = found;
        self.summary = Some(SolveSummary {
            capped: result.capped,
            stopped,
        });
        Ok(())
    }

    /// Makes `recipe` the recipe: the old one goes on the undo stack. A first recipe or another
    /// host proposes the whole optics form, another mix of end members its index and gravity.
    pub(super) fn install(&mut self, recipe: ColorRecipe, catalogue: &ChromophoreCatalogue) {
        self.failure = None;
        let proposal = catalogue
            .host(&recipe.host)
            .and_then(|host| recipe_proposal(host, self.recipe(), &recipe));
        if let Some(previous) = self.pending_history.take() {
            self.history.push(previous);
        } else {
            self.push_history();
        }
        self.host_id.clone_from(&recipe.host);
        self.mode.last_recipe = Some(recipe);
        self.drop_stray_locks();
        if let Some(proposal) = proposal {
            self.propose(proposal);
        }
    }

    /// Makes recipe `index` of the last solve's list the recipe, as one undo step.
    ///
    /// `false` when the list has no such recipe, or it is the recipe already.
    pub fn choose_found(&mut self, index: usize, catalogue: &ChromophoreCatalogue) -> bool {
        let Some(mut recipe) = self.found.get(index).cloned() else {
            return false;
        };
        if self
            .recipe()
            .is_some_and(|current| same_items(current, &recipe))
        {
            return false;
        }
        recipe.reference_path_mm = self.reference_path_mm();
        if refresh(&mut recipe, catalogue).is_err() {
            self.failure = Some(Failure::Refused(RefusedAction::Choose));
            return false;
        }
        if self.solving {
            self.cancel_solves();
        }
        self.drag_origin = None;
        self.install(recipe, catalogue);
        true
    }

    /// Asks the solve in flight to end with the closest recipe it has found (the Stop button).
    /// Its result arrives like any other. `false` when no solve is running.
    pub fn stop_solve(&mut self) -> bool {
        let Some(progress) = self.progress.as_ref().filter(|_| self.solving) else {
            return false;
        };
        progress.stop();
        self.asks.stop_asked = true;
        true
    }

    /// Whether there is a solve in flight that has not been asked to stop.
    #[must_use]
    pub const fn can_stop(&self) -> bool {
        self.solving && self.progress.is_some() && !self.asks.stop_asked
    }

    /// The progress line of the solve in flight ([`progress_line`]); empty when none runs.
    #[must_use]
    pub fn progress_text(&self) -> String {
        let Some(progress) = self.progress.as_ref().filter(|_| self.solving) else {
            return String::new();
        };
        let lead = if self.solving_kind == Some(SolveKind::InitialFromFantasy) {
            "Fitting your current fantasy color into this host..."
        } else {
            "Solving..."
        };
        progress_line(lead, &progress.snapshot(), self.asks.stop_asked)
    }
}
