//! The `push_*` renderers that copy the retarget view model into the Slint window.
//!
//! The view model is Slint-free (`pleochroma_editor::retarget::view`, shared with the web app).
//! The renderers write the properties of `RetargetModel`.

use crate::{
    MainWindow, RetargetCandidateItem, RetargetModel, RetargetRisk, RetargetRowItem,
    gui::editor::stale::{self, ResultKind},
};
use pleochroma_cut_core::{MaterialSelection, Risk, optimize::display_score};
use pleochroma_editor::{
    material_lookup::StoneMaterial,
    retarget::{
        search::{CandidateKind, CandidateRole, SearchCandidate, SearchReport},
        validity::ValidityStatus,
    },
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

pub(super) use pleochroma_editor::retarget::view::{
    CheckView, RetargetRowView, RetargetView, RowRisk, plan_view,
};

/// One option of a finished Optimize search as the candidate list shows it: every number
/// already formatted, so the Slint side only places text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CandidateRowView {
    /// 1 for the best option.
    pub(super) rank: i32,
    /// Where the option came from.
    pub(super) label: String,
    /// The combined score as a person reads it: `100 - loss`, higher is better.
    pub(super) score: String,
    /// The part of the face that is see-through.
    pub(super) windowing: String,
    /// Light that comes back through the stone to the eye.
    pub(super) brilliance: String,
    /// The part of the face that reads dark.
    pub(super) extinction: String,
    /// The share of the rough the finished stone gives up.
    pub(super) yield_loss: String,
    /// Whether the option can be applied ([`option_is_eligible`]).
    pub(super) valid: bool,
    /// `Valid` or `Not valid`.
    pub(super) verdict: String,
    /// Whether the option changes the design's look (`RetargetValidity::keeps_look`).
    pub(super) look_changed: bool,
}

/// The words for what an option is best at.
const fn role_text(role: CandidateRole) -> &'static str {
    match role {
        CandidateRole::BestOptics => "Best optics within limits",
        CandidateRole::Closest => "Closest to original",
        CandidateRole::Balanced => "Balanced",
    }
}

/// Whether an option can back an Apply: its verdict is Valid. The one rule behind the list's
/// verdict column, the summary's count and the pick.
pub(super) fn option_is_eligible(candidate: &SearchCandidate) -> bool {
    candidate.validity.status == ValidityStatus::Valid
}

/// The option a finished search picks for the cutter: the first eligible one, or `None` when
/// no option is.
pub(super) fn first_eligible(candidates: &[SearchCandidate]) -> Option<usize> {
    candidates.iter().position(option_is_eligible)
}

/// The list rows for `candidates`, in the report's order: the options that keep the design's
/// look first, each group best first.
pub(super) fn candidate_row_views(candidates: &[SearchCandidate]) -> Vec<CandidateRowView> {
    candidates
        .iter()
        .enumerate()
        .map(|(index, candidate)| {
            let origin = match candidate.kind {
                CandidateKind::Shift => "Shift result".to_string(),
                CandidateKind::Partial { percent } => {
                    format!("Part of the Shift change ({percent} %)")
                }
                CandidateKind::Whole => "Whole change of the critical angle".to_string(),
                CandidateKind::Optimized => "Searched angles".to_string(),
            };
            // The role comes from the search's own frontier selection, not from the position
            // in the list: an option that is neither the best, the closest nor the balanced
            // one is named by its origin alone.
            let label = match candidate.role.filter(|_| candidate.preservation.is_some()) {
                Some(role) => format!("{} - {origin}", role_text(role)),
                None => origin,
            };
            let valid = option_is_eligible(candidate);
            let verdict = if valid { "Valid" } else { "Not valid" };
            CandidateRowView {
                rank: i32::try_from(index + 1).unwrap_or(i32::MAX),
                label,
                score: format!("{:.1}", display_score(candidate.numbers.score)),
                windowing: format!("{:.1} %", candidate.numbers.windowing_pct),
                brilliance: format!("{:.1} %", candidate.numbers.brilliance_pct),
                extinction: format!("{:.1} %", candidate.numbers.extinction_pct),
                yield_loss: format!("{:.1} %", candidate.numbers.yield_loss_pct),
                valid,
                verdict: verdict.to_string(),
                look_changed: candidate.validity.keeps_look() == Some(false),
            }
        })
        .collect()
}

/// One sentence on what a finished search found.
pub(super) fn search_summary_line(report: &SearchReport) -> String {
    let eligible: Vec<&SearchCandidate> = report
        .candidates
        .iter()
        .filter(|candidate| option_is_eligible(candidate))
        .collect();
    let count = eligible.len();
    if count == 0 {
        // A Shift that changes no angle starts the search from the design itself, which is no
        // option: finding nothing then means the design is the best stone the search saw.
        if report.candidates.is_empty() && report.shift_changes_nothing() {
            return "Nothing better than the design as it is was found. To change the material only, switch to 1. Shift and press Apply."
                .to_string();
        }
        // Say why: the first option's own verdict (the missing-baseline sentence included, as
        // `refuse_options_without_baseline` makes it the first reason).
        return report.candidates.first().map_or_else(
            || "No valid candidate was found.".to_string(),
            |first| {
                format!(
                    "No valid candidate was found. The first candidate: {}",
                    first.validity.headline()
                )
            },
        );
    }
    let counted = if count == 1 {
        "1 valid candidate".to_string()
    } else {
        format!("{count} valid candidates")
    };
    let with_look = |kept: bool| {
        eligible
            .iter()
            .any(|candidate| candidate.validity.keeps_look() == Some(kept))
    };
    let order = match (with_look(true), with_look(false)) {
        (true, true) => {
            "the ones that keep the design's look first, each group best score first (higher is better)"
        }
        (false, true) if count == 1 => "with a changed look",
        (false, true) => "best score first (higher is better), each with a changed look",
        _ => "best score first (higher is better)",
    };
    format!(
        "{counted}, {order}. The search used {} steps.",
        report.evaluations
    )
}

/// Pushes the candidate list into `RetargetModel.candidates`.
pub(super) fn push_candidates(ui: &MainWindow, rows: Vec<CandidateRowView>) {
    let items: Vec<RetargetCandidateItem> = rows
        .into_iter()
        .map(|row| RetargetCandidateItem {
            rank: row.rank,
            label: row.label.into(),
            score: row.score.into(),
            windowing: row.windowing.into(),
            brilliance: row.brilliance.into(),
            extinction: row.extinction.into(),
            yield_loss: row.yield_loss.into(),
            valid: row.valid,
            verdict: row.verdict.into(),
            look_changed: row.look_changed,
        })
        .collect();
    ui.global::<RetargetModel>()
        .set_candidates(ModelRc::new(VecModel::from(items)));
}

/// A model of strings from any list of text.
pub(super) fn string_model<I, S>(items: I) -> ModelRc<SharedString>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    ModelRc::new(VecModel::from(
        items
            .into_iter()
            .map(|item| SharedString::from(item.as_ref()))
            .collect::<Vec<_>>(),
    ))
}

/// Pushes [`CheckView`] into `RetargetModel`'s `validity_*`/`strategy_text`/
/// `metrics_cells` -- the validity line, its further reasons, how the masts were chosen
/// and the nine cells of the optical comparison table (empty when there is nothing to
/// show). Called with [`CheckView::default`] to hide the whole block.
pub(super) fn push_check_view(ui: &MainWindow, view: &CheckView) {
    let strings = |lines: &[String]| {
        ModelRc::new(VecModel::from(
            lines
                .iter()
                .map(|line| SharedString::from(line.as_str()))
                .collect::<Vec<_>>(),
        ))
    };
    let model = ui.global::<RetargetModel>();
    model.set_validity_state(view.state.code());
    model.set_validity_text(view.headline.as_str().into());
    model.set_validity_details(strings(view.details.as_slice()));
    model.set_strategy_text(view.strategy.as_str().into());
    model.set_metrics_cells(strings(view.metrics.as_slice()));
}

/// The dialog's state for what the Risk column of a row says.
pub(super) const fn risk_item(risk: RowRisk) -> RetargetRisk {
    match risk {
        RowRisk::NotChanged => RetargetRisk::NotChanged,
        RowRisk::NoMeasure => RetargetRisk::NoMeasure,
        RowRisk::Rated(Risk::Safe) => RetargetRisk::Safe,
        RowRisk::Rated(Risk::Marginal) => RetargetRisk::Marginal,
        RowRisk::Rated(Risk::Windows) => RetargetRisk::Windows,
    }
}

/// The table's rows as the dialog draws them -- the only place a `RetargetRowView` becomes
/// a real `RetargetRowItem`.
pub(super) fn retarget_row_items(rows: Vec<RetargetRowView>) -> Vec<RetargetRowItem> {
    rows.into_iter()
        .map(|r| RetargetRowItem {
            // First: it borrows the whole row, before the fields below are moved out.
            place: r.place_text().into(),
            tier_index: i32::try_from(r.tier_index).unwrap_or(i32::MAX),
            block: r.block.into(),
            name: r.name.into(),
            old_angle: r.old_angle.into(),
            new_angle: r.new_angle.into(),
            margin: r.margin.into(),
            risk: risk_item(r.risk),
            risk_label: r.risk.label().into(),
        })
        .collect()
}

/// Pushes the view into `RetargetModel.rows` and `notes`.
///
/// A row the retarget leaves alone arrives as `RetargetRisk::NotChanged` and the dialog greys
/// it.
pub(super) fn push_retarget_view(ui: &MainWindow, view: RetargetView) {
    let rows = retarget_row_items(view.rows);
    ui.global::<RetargetModel>()
        .set_rows(ModelRc::new(VecModel::from(rows)));
    ui.global::<RetargetModel>()
        .set_notes(ModelRc::new(VecModel::from(
            view.notes
                .into_iter()
                .map(SharedString::from)
                .collect::<Vec<_>>(),
        )));
}

/// The material list exactly as the dialog shows it. The editor's `TargetForm` resolves the
/// picked index against this list, so a catalogue change since the list was shown is refused
/// instead of silently naming another material.
pub(super) fn shown_target_options(ui: &MainWindow) -> Vec<String> {
    use slint::Model as _;
    ui.global::<RetargetModel>()
        .get_material_options()
        .iter()
        .map(|option| option.to_string())
        .collect()
}

/// Pushes the target material readout. Also clears `RetargetModel.target_material_error`
/// (see [`push_target_error`]): reaching this function means `material::resolve_target_selection`
/// succeeded, so an earlier parse error is cleared.
pub(super) fn push_target_readout(
    ui: &MainWindow,
    selection: &MaterialSelection,
    target: &StoneMaterial,
) {
    ui.global::<RetargetModel>()
        .set_target_material_name(super::material::target_display_name(selection).into());
    ui.global::<RetargetModel>()
        .set_target_material_ri(format!("{:.4}", target.n_d()).into());
    ui.global::<RetargetModel>()
        .set_target_critical_angle(format!("{:.2}\u{b0}", target.critical_angle_deg()).into());
    ui.global::<RetargetModel>()
        .set_target_material_error("".into());
}

/// Shows `message` when the RI override text fails to parse. It goes into
/// `RetargetModel.target_material_error` (shown above the proposal table), and `rows`/`notes`
/// are cleared so nothing on screen implies a proposal was built against that text. The readout
/// above the error keeps the last valid target, to match the banner's wording.
pub(super) fn push_target_error(ui: &MainWindow, message: &str) {
    ui.global::<RetargetModel>()
        .set_target_material_error(message.into());
    super::optimize_run::clear_probe(ui);
    // No proposal is shown, so no verdict applies.
    super::check_run::reset_check(ui);
    push_retarget_view(ui, RetargetView::default());
    // The table is empty, so there is nothing to badge.
    stale::clear(ui, ResultKind::Retarget);
}
