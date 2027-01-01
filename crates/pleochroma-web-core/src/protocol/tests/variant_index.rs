//! One table of the wire index of every `SolveRequest`, `SolveResponse`, `ToWorker` and
//! `FromWorker` variant.
//!
//! A plan that appends a variant adds its arm (the compiler asks for it) and a sample with
//! the next index. It never raises `PROTOCOL_VERSION` (see its doc).

use glam::Vec3;
use pleochroma::{
    color::metrics::{PatternFigures, TiltMeans, TiltWindow},
    geometry::{meet_solver::VerificationScore, tool::ToolPrimitive},
    observation::{Observation, ObservationCoverage, ObservationStatus},
    renderer::engine::{EngineSpec, RayOptions, RenderEngine},
};
use pleochroma_cut_core::{
    design::CutMeets,
    explore::{
        BaseSummary, ExploreConfig, ExploreObservations, ExploreOptions, ExploreResult,
        GirdleState, MaterialFacts, PathFigures, PathId, ScoredOn, SenseInputs, SenseResult,
        ShapeFigures, TableUpFigures, TriedSummary,
    },
    material::pattern::{PatternAxis, TemplateId, template},
    rough_plan::{RoughBase, RoughModel, readout::ReadoutRequest},
    yield_metrics::YieldReport,
};

use super::*;
use crate::{
    scene::EffectsSpec,
    solve::{
        AsetSharesData, BodyColorParams, BodyColorResultData, DeepSolveParams, DeepSolveResultData,
        ExploreParams, ExploredData, FurtherFrom, MeasuredPatternData, PatternFiguresData,
        PatternMapsData, PatternParams, PatternSubjectData, PrintedTargetsData, RoughAnswer, SideMapsData,
        RoughJob, ScoreParams, ScoredDesignData, SenseParams, SensedData, SolvedTierData,
        StrategyData, Sweep2dOutcomeData, Sweep2dParams, Sweep2dPlanData, SweepOutcomeData,
        SweepParams, SweepPlanData, TableUpData, VerificationScoresData, VerifiedReportData,
    },
};

/// The index of `request` in [`SolveRequest`]'s postcard encoding.
fn solve_request_index(request: &SolveRequest) -> u8 {
    match request {
        SolveRequest::Solve => 0,
        SolveRequest::Optimize { .. } => 1,
        SolveRequest::Retarget { .. } => 2,
        SolveRequest::Metrics { .. } => 3,
        SolveRequest::Tilt { .. } => 4,
        SolveRequest::BodyColor { .. } => 5,
        SolveRequest::MetricsWithTools { .. } => 6,
        SolveRequest::TiltWithTools { .. } => 7,
        SolveRequest::DeepSolve { .. } => 8,
        SolveRequest::AngleSweep { .. } => 9,
        SolveRequest::TwoTierSweep { .. } => 10,
        SolveRequest::ScoreDesign { .. } => 11,
        SolveRequest::MeasurePattern { .. } => 12,
        SolveRequest::PatternColors { .. } => 13,
        SolveRequest::ExploreSense { .. } => 14,
        SolveRequest::ExplorePaths { .. } => 15,
        SolveRequest::MeasureTableUp { .. } => 16,
        SolveRequest::RoughPlanner(_) => 17,
    }
}

/// The index of `response` in [`SolveResponse`]'s postcard encoding.
fn solve_response_index(response: &SolveResponse) -> u8 {
    match response {
        SolveResponse::Solved(_) => 0,
        SolveResponse::InvalidDesign { .. } => 1,
        SolveResponse::Cancelled => 2,
        SolveResponse::Optimized(_) => 3,
        SolveResponse::AnalysisFailed { .. } => 4,
        SolveResponse::Retargeted(_) => 5,
        SolveResponse::Metrics(_) => 6,
        SolveResponse::TiltCurves(_) => 7,
        SolveResponse::BodyColor(_) => 8,
        SolveResponse::DeepSolved(_) => 9,
        SolveResponse::AngleSwept(_) => 10,
        SolveResponse::TwoTierSwept(_) => 11,
        SolveResponse::DesignScored(_) => 12,
        SolveResponse::PatternMeasured(_) => 13,
        SolveResponse::PatternColors(_) => 14,
        SolveResponse::ExploreSensed(_) => 15,
        SolveResponse::ExploredPaths(_) => 16,
        SolveResponse::TableUpMeasured(_) => 17,
        SolveResponse::RoughPlanner(_) => 18,
    }
}

/// The index of `message` in [`ToWorker`]'s postcard encoding.
fn to_worker_index(message: &ToWorker) -> u8 {
    match message {
        ToWorker::Init { .. } => 0,
        ToWorker::SetScene { .. } => 1,
        ToWorker::HdrMap { .. } => 2,
        ToWorker::ClearHdr => 3,
        ToWorker::TraceChunk { .. } => 4,
        ToWorker::Solve { .. } => 5,
        ToWorker::Cancel { .. } => 6,
        ToWorker::Picture { .. } => 7,
        ToWorker::WatchCancel { .. } => 8,
        ToWorker::GpuCompile { .. } => 9,
        ToWorker::TraceFullPass { .. } => 10,
        ToWorker::SetGeometryScene { .. } => 11,
        ToWorker::SetEngine { .. } => 12,
        ToWorker::SetEffects { .. } => 13,
        ToWorker::OpticalTile { .. } => 14,
        ToWorker::PatternStack { .. } => 15,
    }
}

/// The index of `message` in [`FromWorker`]'s postcard encoding.
fn from_worker_index(message: &FromWorker) -> u8 {
    match message {
        FromWorker::Loaded { .. } => 0,
        FromWorker::Ready { .. } => 1,
        FromWorker::ChunkResult { .. } => 2,
        FromWorker::ChunkDropped { .. } => 3,
        FromWorker::SceneError { .. } => 4,
        FromWorker::HdrLoaded { .. } => 5,
        FromWorker::HdrError { .. } => 6,
        FromWorker::Progress { .. } => 7,
        FromWorker::SolveResult { .. } => 8,
        FromWorker::Error { .. } => 9,
        FromWorker::Picture { .. } => 10,
        FromWorker::PictureFailed { .. } => 11,
        FromWorker::ChunkAborted { .. } => 12,
        FromWorker::GpuAdapter { .. } => 13,
        FromWorker::GpuUnavailable { .. } => 14,
        FromWorker::GpuCompiled { .. } => 15,
        FromWorker::GpuCompileFailed { .. } => 16,
        FromWorker::FullPassResult { .. } => 17,
        FromWorker::GpuLost { .. } => 18,
        FromWorker::OpticalTile { .. } => 19,
        FromWorker::OpticalFailed { .. } => 20,
        FromWorker::PatternStack { .. } => 21,
        FromWorker::ChunkResultIncomplete { .. } => 22,
        FromWorker::FullPassResultIncomplete { .. } => 23,
    }
}

mod samples;

use samples::{solve_request_samples, solve_response_samples, to_worker_samples};

/// Every index from 0 on, with none skipped or repeated.
fn assert_dense(mut indexes: Vec<u8>, what: &str) {
    indexes.sort_unstable();
    for (position, index) in indexes.iter().enumerate() {
        let expected = u8::try_from(position).expect("fits in a byte");
        assert_eq!(*index, expected, "{what} wire indexes: {indexes:?}");
    }
}

/// The first byte of each message's postcard encoding is the variant's index in the
/// exhaustive table above.
#[test]
fn every_message_keeps_its_wire_index() {
    let mut indexes = Vec::new();
    for request in solve_request_samples() {
        let bytes = postcard::to_allocvec(&request).expect("encodes");
        let index = solve_request_index(&request);
        assert_eq!(bytes[0], index, "{request:?}");
        indexes.push(index);
    }
    assert_dense(indexes, "SolveRequest");

    let mut indexes = Vec::new();
    for response in solve_response_samples() {
        let bytes = postcard::to_allocvec(&response).expect("encodes");
        let index = solve_response_index(&response);
        assert_eq!(bytes[0], index, "{response:?}");
        indexes.push(index);
    }
    assert_dense(indexes, "SolveResponse");

    let mut indexes = Vec::new();
    for message in to_worker_samples() {
        let bytes = encode_to_worker(&message).expect("encodes");
        let index = to_worker_index(&message);
        assert_eq!(bytes[0], index, "{message:?}");
        indexes.push(index);
    }
    assert_dense(indexes, "ToWorker");

    let mut indexes = Vec::new();
    for message in super::render_and_solve_messages()
        .into_iter()
        .chain(super::gpu_messages())
    {
        let bytes = encode_from_worker(&message).expect("encodes");
        let index = from_worker_index(&message);
        assert_eq!(bytes[0], index, "{message:?}");
        indexes.push(index);
    }
    assert_dense(indexes, "FromWorker");
}
