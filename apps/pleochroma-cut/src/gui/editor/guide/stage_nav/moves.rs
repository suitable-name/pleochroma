//! What stands between the window and the stage of a guide step: a list of moves.
//!
//! Plain data and pure functions, with no Slint types. The hint of "Show Me Where" is made from
//! the list and the click carries it out, so the two cannot disagree.

use crate::gui::parameters_dock::PanelTab;
use pleochroma_editor::guide::{InspectorTab, LibraryPanel, Stage, StageView, TargetPlace};

/// Who holds the picture, as far as a stage cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Picture {
    /// The editor's design or the placeholder: the Tiers tab draws the editor.
    Editors,
    /// Another stone while a design is open: the picture can be given back.
    Lent,
    /// Another stone and no design open: the Tiers tab draws a read-only list.
    Foreign,
}

impl Picture {
    /// The holder of the picture, from whether it shows another stone than the editor's and
    /// whether a design is open.
    pub(super) const fn of(other_stone: bool, has_design: bool) -> Self {
        match (other_stone, has_design) {
            (false, _) => Self::Editors,
            (true, true) => Self::Lent,
            (true, false) => Self::Foreign,
        }
    }
}

/// What the window shows, as far as a stage can ask for it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shown {
    /// The Design place is on screen.
    pub(super) design_place: bool,
    /// Who holds the picture.
    pub(super) picture: Picture,
    /// The library list is unfolded.
    pub(super) library_open: bool,
    /// The inspector's tab, or `None` while the inspector is folded.
    pub(super) inspector: Option<InspectorTab>,
    /// The tier table is unfolded.
    pub(super) tier_table_open: bool,
    /// The side panel's tab, or `None` while the panel is folded.
    pub(super) panel: Option<PanelTab>,
    /// The pane on screen in the one-pane layout (0 the picture, 1 the side panel), or `None`
    /// while both show or the Design place is away.
    pub(super) pane: Option<i32>,
}

/// One thing to change so that the window shows what a step asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Move {
    /// Go to the Design place.
    ShowDesignPlace,
    /// Give the picture back to the open design.
    GiveBackPicture,
    /// Fold the library list.
    FoldLibrary,
    /// Open the library list.
    OpenLibrary,
    /// Open this tab of the inspector.
    OpenInspector(InspectorTab),
    /// Unfold the inspector and leave its tab alone.
    UnfoldInspector,
    /// Unfold the tier table.
    UnfoldTierTable,
    /// Open this tab of the side panel.
    OpenPanel(PanelTab),
    /// Show this pane of the one-pane layout (0 the picture, 1 the side panel).
    ShowPane(i32),
}

/// What a stage needs of the side panel.
#[derive(Debug, PartialEq, Eq)]
enum PanelNeed {
    /// The stage does not care which tab is open.
    Nothing,
    /// This tab, unfolded.
    Exactly(PanelTab),
    /// Any of the three look tabs (Stone, Lighting, Render), unfolded.
    AnyLookTab,
}

/// The side panel tab of the parameters tab named `tab`.
fn look_tab(tab: &str) -> PanelTab {
    match tab {
        "lighting" => PanelTab::Lighting,
        "render_output" => PanelTab::Render,
        _ => PanelTab::Stone,
    }
}

/// The side panel tab a stage needs. A stage that names a parameters tab wants it; otherwise a
/// stage that asks for the Tiers view or has its controls in the tier editor wants the Tiers tab,
/// and one that asks for the Look view wants a look tab.
fn panel_need(
    tiers_stage: bool,
    look_stage: bool,
    parameters_tab: Option<&str>,
    tier_editor_stage: bool,
) -> PanelNeed {
    let fallback = if tiers_stage || tier_editor_stage {
        PanelNeed::Exactly(PanelTab::Tiers)
    } else if look_stage {
        PanelNeed::AnyLookTab
    } else {
        PanelNeed::Nothing
    };
    parameters_tab.map_or(fallback, |tab| PanelNeed::Exactly(look_tab(tab)))
}

/// Whether the stage names a part of the tier editor (an inspector tab, the tier table, the
/// design settings).
pub(super) const fn tier_parts(stage: &Stage) -> bool {
    stage.inspector_tab.is_some() || stage.expand_tier_table || stage.expand_settings
}

/// The pane of the one-pane layout that holds the control of a step; `None`: neither, or no
/// matter.
pub(super) const fn pane_of(place: TargetPlace, has_design: bool) -> Option<i32> {
    match (place, has_design) {
        (TargetPlace::Elsewhere, _) => None,
        (TargetPlace::Picture, _) | (TargetPlace::StartCardsOrTiers, false) => Some(0),
        (TargetPlace::SidePanel(_), _) | (TargetPlace::StartCardsOrTiers, true) => Some(1),
    }
}

/// The moves that bring the window `shown` to `stage`, in the order they are made.
/// `any_inspector_tab` says that the step waits for an inspector tab, so no tab is asked for.
/// `target_pane` is the pane that holds the step's control ([`pane_of`]).
pub(super) fn moves(
    stage: &Stage,
    any_inspector_tab: bool,
    target_pane: Option<i32>,
    shown: &Shown,
) -> Vec<Move> {
    let mut moves = Vec::new();
    let tier_parts = tier_parts(stage);

    if !shown.design_place
        && (stage.view != StageView::Either || tier_parts || stage.parameters_tab.is_some())
    {
        moves.push(Move::ShowDesignPlace);
    }
    if (stage.view == StageView::Tiers || tier_parts) && shown.picture == Picture::Lent {
        moves.push(Move::GiveBackPicture);
    }
    match stage.library {
        LibraryPanel::Hidden if shown.library_open => moves.push(Move::FoldLibrary),
        LibraryPanel::Shown if !shown.library_open => moves.push(Move::OpenLibrary),
        LibraryPanel::Hidden | LibraryPanel::Shown | LibraryPanel::Keep => {}
    }
    // With no design open and another stone on the picture, neither the inspector nor the tier
    // table is drawn.
    if shown.picture != Picture::Foreign {
        if any_inspector_tab {
            if shown.inspector.is_none() {
                moves.push(Move::UnfoldInspector);
            }
        } else if let Some(tab) = stage.inspector_tab
            && shown.inspector != Some(tab)
        {
            moves.push(Move::OpenInspector(tab));
        }
        if stage.expand_tier_table && !shown.tier_table_open {
            moves.push(Move::UnfoldTierTable);
        }
    }
    match panel_need(
        stage.view == StageView::Tiers,
        stage.view == StageView::Look,
        stage.parameters_tab,
        tier_parts,
    ) {
        PanelNeed::Exactly(tab) if shown.panel != Some(tab) => moves.push(Move::OpenPanel(tab)),
        PanelNeed::AnyLookTab if matches!(shown.panel, None | Some(PanelTab::Tiers)) => {
            moves.push(Move::OpenPanel(PanelTab::Stone));
        }
        PanelNeed::Exactly(_) | PanelNeed::AnyLookTab | PanelNeed::Nothing => {}
    }
    if let Some(pane) = target_pane
        && shown.pane.is_some_and(|current| current != pane)
    {
        moves.push(Move::ShowPane(pane));
    }
    moves
}

/// What one move says in the hint, starting with a small letter.
fn text(step: Move) -> String {
    match step {
        Move::ShowDesignPlace => "go to the Design place".to_owned(),
        Move::GiveBackPicture => "show your own design".to_owned(),
        Move::FoldLibrary => "fold the library list".to_owned(),
        Move::OpenLibrary => "open the library list".to_owned(),
        Move::OpenInspector(tab) => format!("open the inspector's {} tab", tab.label()),
        Move::UnfoldInspector => "unfold the inspector".to_owned(),
        Move::UnfoldTierTable => "unfold the tier table".to_owned(),
        Move::OpenPanel(tab) => format!("open the side panel's {} tab", tab.label()),
        Move::ShowPane(0) => "show the picture".to_owned(),
        Move::ShowPane(_) => "show the side panel".to_owned(),
    }
}

/// The sentence of "Show Me Where" for `moves`, or `None` when there is nothing to show. An open
/// library list alone only takes room, so it raises no button; the click still folds it with
/// the other moves.
pub(super) fn hint(moves: &[Move]) -> Option<String> {
    if moves == [Move::FoldLibrary] {
        return None;
    }
    let texts: Vec<String> = moves.iter().map(|&step| text(step)).collect();
    let (last, head) = texts.split_last()?;
    let mut sentence = if head.is_empty() {
        last.clone()
    } else {
        format!("{} and {last}", head.join(", "))
    };
    if let Some(first) = sentence.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    Some(sentence)
}

/// The hint the guide shows now: none for a step that is done and about to move on, so a step
/// that sends the learner elsewhere does not flash the button.
pub(super) fn verdict(step_done: bool, revisiting: bool, moves: &[Move]) -> Option<String> {
    if step_done && !revisiting {
        return None;
    }
    hint(moves)
}

#[cfg(test)]
mod tests;
