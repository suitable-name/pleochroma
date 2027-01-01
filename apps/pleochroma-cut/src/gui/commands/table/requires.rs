//! The requirement lists that several commands of [`super::COMMANDS`] share.

use pleochroma_editor::{
    commands::{rules::Check, state::GuideGroup},
    long_jobs::LongJob,
};

// Requirement lists shared by several commands.
pub(super) const NONE: &[Check] = &[];
pub(super) const EDITOR: &[Check] = &[Check::Editor];
pub(super) const NEW_DESIGN: &[Check] = &[Check::Guide(GuideGroup::NewDesign), Check::Editor];
pub(super) const FILE_OPS: &[Check] = &[Check::Guide(GuideGroup::FileOps), Check::Editor];
pub(super) const FILE_OPS_DESIGN: &[Check] = &[
    Check::Guide(GuideGroup::FileOps),
    Check::Editor,
    Check::Design,
];
pub(super) const FILE_OPS_LIBRARY: &[Check] = &[
    Check::Guide(GuideGroup::FileOps),
    Check::Editor,
    Check::LibrarySelected,
];
/// Building a lesson from a library design: one is selected and none is being prepared.
pub(super) const BUILD_LIBRARY: &[Check] = &[Check::LibrarySelected, Check::BuildIdle];
/// The side panel's look tabs: a guide that locks the view tabs leaves them on the Design place.
pub(super) const PANEL: &[Check] = &[Check::PanelReachable, Check::Editor];
/// A control of the side panel that only the Advanced interface shows.
pub(super) const PANEL_ADVANCED: &[Check] = &[
    Check::PanelReachable,
    Check::Editor,
    Check::AdvancedShown,
];
/// Cutting Mode: a design with something to step through.
pub(super) const CUTTING_MODE: &[Check] = &[
    Check::Guide(GuideGroup::Advanced),
    Check::Design,
    Check::CuttingReady,
];
pub(super) const UNDO: &[Check] = &[
    Check::Guide(GuideGroup::History),
    Check::Editor,
    Check::CanUndo,
];
pub(super) const REDO: &[Check] = &[
    Check::Guide(GuideGroup::History),
    Check::Editor,
    Check::CanRedo,
];
// The Trials and Variants views of the History tab exist only in the Advanced interface.
pub(super) const HISTORY_VIEWS: &[Check] = &[
    Check::Guide(GuideGroup::History),
    Check::Editor,
    Check::AdvancedShown,
];
pub(super) const HISTORY_VIEWS_DESIGN: &[Check] = &[
    Check::Guide(GuideGroup::History),
    Check::Editor,
    Check::AdvancedShown,
    Check::Design,
];
pub(super) const ADVANCED: &[Check] = &[Check::Guide(GuideGroup::Advanced)];
pub(super) const ADVANCED_DESIGN: &[Check] = &[Check::Guide(GuideGroup::Advanced), Check::Design];
pub(super) const TO_SIMPLE: &[Check] = &[
    Check::Guide(GuideGroup::Advanced),
    Check::AdvancedInterfaceOn,
];
pub(super) const TO_ADVANCED: &[Check] =
    &[Check::Guide(GuideGroup::Advanced), Check::SimpleInterfaceOn];
pub(super) const TIER_FORM: &[Check] = &[Check::Guide(GuideGroup::TierForm), Check::Design];
pub(super) const CONCAVE_TIER: &[Check] = &[Check::Guide(GuideGroup::ConcaveTier), Check::Design];
pub(super) const TIER_TABLE: &[Check] = &[Check::Guide(GuideGroup::TierTable), Check::Design];
pub(super) const TIER_ACTION: &[Check] = &[
    Check::Guide(GuideGroup::TierTable),
    Check::Design,
    Check::TierSelected,
];
// The tier builders of the Add menu and the row menu (culet, break, split, merge): the Tier form's
// lock, like Add Tier; the row ones also need a selected flat tier.
pub(super) const TIER_BUILDER: &[Check] = &[Check::Guide(GuideGroup::TierForm), Check::Design];
pub(super) const TIER_BUILDER_ROW: &[Check] = &[
    Check::Guide(GuideGroup::TierForm),
    Check::Design,
    Check::TierSelected,
    Check::FlatTierSelected,
];
pub(super) const SOLVE: &[Check] = &[
    Check::Guide(GuideGroup::Solve),
    Check::Editor,
    Check::Design,
    Check::CanStart(LongJob::Solve),
];
pub(super) const SOLVE_SETTING: &[Check] = &[Check::Guide(GuideGroup::Solve)];
pub(super) const DEEP_SOLVE: &[Check] = &[
    Check::Guide(GuideGroup::Advanced),
    Check::Design,
    Check::CanStart(LongJob::DeepSolve),
    Check::DeepSolveAvailable,
];
pub(super) const OPTIMIZE: &[Check] = &[
    Check::Guide(GuideGroup::Advanced),
    Check::Design,
    Check::CanStart(LongJob::Optimize),
    Check::OptimizeAvailable,
];
/// Explore Paths: a Paths run adds and removes tiers, so it needs no free angle.
pub(super) const EXPLORE_PATHS: &[Check] = &[
    Check::Guide(GuideGroup::Advanced),
    Check::Design,
    Check::CanStart(LongJob::DesignPaths),
];
/// The tilt curves of the open design, a run like the other long ones.
pub(super) const TILT_CURVES: &[Check] = &[
    Check::Guide(GuideGroup::Advanced),
    Check::Design,
    Check::CanStart(LongJob::TiltCurves),
];
pub(super) const VIEW_TABS: &[Check] = &[Check::Guide(GuideGroup::ViewTabs), Check::Editor];
/// The still export: it opens on the Design place and writes a file.
pub(super) const EXPORT_RENDER: &[Check] = &[
    Check::Guide(GuideGroup::ViewTabs),
    Check::Guide(GuideGroup::FileOps),
    Check::Editor,
];
pub(super) const INSPECTOR_TIER: &[Check] = &[Check::Guide(GuideGroup::TierForm), Check::Editor];
pub(super) const INSPECTOR_PREFORM: &[Check] =
    &[Check::Guide(GuideGroup::PreformTab), Check::Editor];
pub(super) const INSPECTOR_OPTIMIZE: &[Check] =
    &[Check::Guide(GuideGroup::Advanced), Check::Editor];
pub(super) const SLICE: &[Check] = &[
    Check::Editor,
    Check::Design,
    Check::NotDiagramView,
    Check::NotCleanPicture,
];
pub(super) const MATERIAL_EDITOR: &[Check] = &[Check::Guide(GuideGroup::DesignSettings)];
// The render jobs' view commands: the guide's tab lock first, then what the command needs.
pub(super) const JOBS_LOAD_VIEW: &[Check] = &[Check::Guide(GuideGroup::ViewTabs), Check::HasJobs];
pub(super) const JOBS_BACK_TO_VIEW: &[Check] =
    &[Check::Guide(GuideGroup::ViewTabs), Check::JobViewShown];
pub(super) const JOBS_UPDATE_FROM_VIEW: &[Check] =
    &[Check::Guide(GuideGroup::ViewTabs), Check::JobViewCanUpdate];
// The material's RI chart and check set, and the library's RI range batch.
pub(super) const RI_CHART: &[Check] = &[Check::Guide(GuideGroup::Advanced), Check::Design];
pub(super) const CHECK_SET: &[Check] =
    &[Check::Guide(GuideGroup::Advanced), Check::CanQueueCheckSet];
pub(super) const RI_RANGE_BATCH: &[Check] = &[
    Check::Guide(GuideGroup::Advanced),
    Check::CanStart(LongJob::RiRangeBatch),
];
