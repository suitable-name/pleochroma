//! Angle sweeps in the solve Worker: the Angle Sweep dialog's One Tier and Two Tiers
//! sweeps as Worker jobs (`SolveRequest::AngleSweep`, `SolveRequest::TwoTierSweep`).
//!
//! # Same sweep as the desktop
//!
//! [`run_angle_sweep`] runs `pleochroma_editor::sweep::sweep_tier_angle` and
//! [`run_two_tier_sweep`] runs `pleochroma_editor::sweep::sweep_two_tier_angles` on the
//! design the design file holds, with the tiers and angles of the dialog's plan and the
//! tilt-averaging option the page chose. The material is the design's own selection
//! resolved against the catalog with the session's custom materials
//! (`pleochroma_editor::material_lookup::design_stone_material`), as the desktop's sweep
//! job resolves it; the sweep sizes it for every row's own solved stone and scores under
//! the grading tray, so a sweep row and an Optimize candidate compare directly.
//!
//! The wire types in the private `data` module mirror the editor's plan and outcome
//! types field for field: each `From<&EditorType>` and `to_editor` pair destructures
//! every field, so a new editor field fails to compile there. Counts travel as `u64`,
//! the way [`crate::solve::OptimizeResultData`] carries its counts.
//!
//! # One lane, progress and cancel
//!
//! A web sweep always runs on one worker (`SweepOptions { workers: 1 }`): the browser
//! has no thread to spare. Each finished row (or cell) reports through
//! [`crate::solve::SolveHooks::on_job`] as a [`crate::solve::JobProgress`] whose message
//! is the dialog's running status (`dialog::running_status` /
//! `dialog2d::running_status`), whose fraction is the share of rows (or cells) done and
//! whose stage is 0. The Worker's hook throttles those reports and polls the job's cancel
//! URL from them. A sweep stopped by `SolveHooks::cancel` still answers
//! [`crate::solve::SolveResponse::AngleSwept`] (or
//! [`crate::solve::SolveResponse::TwoTierSwept`]) with the rows (or cells) it finished
//! and `cancelled` set. A plan that no longer fits the design answers
//! [`crate::solve::SolveResponse::AnalysisFailed`] with the editor's own refusal
//! sentence; it never panics.

mod data;
mod run;

pub use data::{
    RowMetricsData, Sweep2dCellData, Sweep2dOutcomeData, Sweep2dParams, Sweep2dPlanData,
    SweepOutcomeData, SweepParams, SweepPlanData, SweepRowData, TiltAveragesData,
};
pub use run::{run_angle_sweep, run_two_tier_sweep};

#[cfg(test)]
mod tests;
