//! The long jobs both front ends know, which of them may run together and what is said when one
//! may not start.
//!
//! Runs on the design (the first group) exclude each other in both directions, themselves
//! included, except that the rough plan and a Solve leave each other alone. The helpers that
//! start by themselves wait for every run and for each other and hold nothing up. The library
//! batches exclude each other and an import excludes only a second import.

/// One long job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LongJob {
    /// A Solve.
    Solve,
    /// A Deep Solve.
    DeepSolve,
    /// An Optimize run.
    Optimize,
    /// A Design Paths run.
    DesignPaths,
    /// An Angle Sweep, one tier or two.
    AngleSweep,
    /// The search of Retarget.
    RetargetSearch,
    /// The tilt curves of the open design (the button "Tilt Batch").
    TiltCurves,
    /// Re-score Trials.
    TrialScores,
    /// Measure the Pattern.
    PatternMeasure,
    /// The rough plan.
    RoughPlan,
    /// The small sweep of the Tune view.
    TuneSweep,
    /// The figures of the Baseline strip.
    BaselineFigures,
    /// The preview image batch of the library.
    PreviewBatch,
    /// The tilt curve batch of the library.
    TiltBatch,
    /// The RI range batch of the library.
    RiRangeBatch,
    /// An import into the library.
    LibraryImport,
}

/// What a job works on, which decides what it may run beside.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JobGroup {
    /// A run on the open design that the cutter started.
    DesignRun,
    /// Figures that draw themselves.
    Helper,
    /// A batch over the whole library.
    LibraryBatch,
    /// An import into the library.
    Import,
}

impl LongJob {
    /// Every job, in the order of the groups.
    pub const ALL: [Self; 16] = [
        Self::Solve,
        Self::DeepSolve,
        Self::Optimize,
        Self::DesignPaths,
        Self::AngleSweep,
        Self::RetargetSearch,
        Self::TiltCurves,
        Self::TrialScores,
        Self::PatternMeasure,
        Self::RoughPlan,
        Self::TuneSweep,
        Self::BaselineFigures,
        Self::PreviewBatch,
        Self::TiltBatch,
        Self::RiRangeBatch,
        Self::LibraryImport,
    ];

    /// The group of the job.
    #[must_use]
    pub const fn group(self) -> JobGroup {
        match self {
            Self::Solve
            | Self::DeepSolve
            | Self::Optimize
            | Self::DesignPaths
            | Self::AngleSweep
            | Self::RetargetSearch
            | Self::TiltCurves
            | Self::TrialScores
            | Self::PatternMeasure
            | Self::RoughPlan => JobGroup::DesignRun,
            Self::TuneSweep | Self::BaselineFigures => JobGroup::Helper,
            Self::PreviewBatch | Self::TiltBatch | Self::RiRangeBatch => JobGroup::LibraryBatch,
            Self::LibraryImport => JobGroup::Import,
        }
    }

    /// The kind of the job, as its status-strip chip carries it.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Solve => "solve",
            Self::DeepSolve => "deep_solve",
            Self::Optimize => "optimize",
            Self::DesignPaths => "explore",
            Self::AngleSweep => "angle_sweep",
            Self::RetargetSearch => "retarget_optimize",
            Self::TiltCurves => "tilt_curves",
            Self::TrialScores => "trial_scores",
            Self::PatternMeasure => "pattern_measure",
            Self::RoughPlan => "rough_plan",
            Self::TuneSweep => "tune_sweep",
            Self::BaselineFigures => "baseline_figures",
            Self::PreviewBatch => "preview_batch",
            Self::TiltBatch => "tilt_batch",
            Self::RiRangeBatch => "ri_range_batch",
            Self::LibraryImport => "library_import",
        }
    }

    /// The name of the job as it stands inside a sentence.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Solve => "Solve",
            Self::DeepSolve => "Deep Solve",
            Self::Optimize => "Optimize",
            Self::DesignPaths => "Design Paths",
            Self::AngleSweep => "the Angle Sweep",
            Self::RetargetSearch => "the Retarget search",
            Self::TiltCurves => "the Tilt Batch",
            Self::TrialScores => "Re-score Trials",
            Self::PatternMeasure => "Measure the Pattern",
            Self::RoughPlan => "the rough plan",
            Self::TuneSweep => "the Tune sweep",
            Self::BaselineFigures => "the Baseline figures",
            Self::PreviewBatch => "the preview batch",
            Self::TiltBatch => "the tilt-curve batch",
            Self::RiRangeBatch => "the RI range batch",
            Self::LibraryImport => "the import",
        }
    }

    /// Why a command waits while this job runs.
    #[must_use]
    pub fn wait_reason(self) -> String {
        format!("Wait for {} to finish", self.name())
    }

    /// The hint of a control that is dim while this job runs.
    #[must_use]
    pub fn disabled_hint(self) -> String {
        format!("Disabled while {} is running.", self.name())
    }

    /// The answer to a start that this job stands in the way of.
    #[must_use]
    pub fn refusal(self) -> String {
        let name = self.name_at_the_start();
        format!("{name} is running. Wait for it to finish or cancel it first.")
    }

    /// What a question says about this job before the design it runs on is replaced.
    #[must_use]
    pub fn cancel_warning(self) -> String {
        let name = self.name_at_the_start();
        format!("{name} is running on this design. It ends without a result when you continue.")
    }

    /// The name of the job as it starts a sentence.
    fn name_at_the_start(self) -> String {
        let mut letters = self.name().chars();
        letters.next().map_or_else(String::new, |first| {
            first.to_uppercase().chain(letters).collect()
        })
    }
}

/// Whether `running` stands in the way of starting `wanted`.
#[must_use]
pub const fn blocks(running: LongJob, wanted: LongJob) -> bool {
    match (running.group(), wanted.group()) {
        (JobGroup::DesignRun, JobGroup::DesignRun) => !matches!(
            (running, wanted),
            (LongJob::RoughPlan, LongJob::Solve) | (LongJob::Solve, LongJob::RoughPlan)
        ),
        (JobGroup::DesignRun, JobGroup::Helper) => !matches!(running, LongJob::RoughPlan),
        (JobGroup::Helper, JobGroup::Helper)
        | (JobGroup::LibraryBatch, JobGroup::LibraryBatch)
        | (JobGroup::Import, JobGroup::Import) => true,
        _ => false,
    }
}

/// The first of `running`, in start order, that stands in the way of `wanted`.
#[must_use]
pub fn blocking(wanted: LongJob, running: &[LongJob]) -> Option<LongJob> {
    running.iter().copied().find(|&job| blocks(job, wanted))
}

#[cfg(test)]
mod tests;
