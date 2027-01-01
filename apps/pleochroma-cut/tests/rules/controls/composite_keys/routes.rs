//! The concrete dispatch, keyboard actions, bounds and guards of the composite controls.

use super::{Area, Contract, Node, RustProof, SlintProof};

const OPTIMIZE_ROW: &str = "ui/components/editor_inspector/candidate_row.slint";
const OPTIMIZE: &str = "ui/components/editor_inspector/optimize_tab/results.slint";
const HISTORY: &str = "ui/components/editor_inspector/history_tab.slint";
const PATHS: &str = "ui/components/editor_inspector/paths_view.slint";
const PATH_CARD: &str = "ui/components/path_card.slint";
const GALLERY: &str = "ui/components/paths_gallery.slint";
const TRIALS: &str = "ui/components/editor_inspector/trials_view.slint";
const RETARGET_ROW: &str = "ui/components/retarget_dialog/parts.slint";
const RETARGET: &str = "ui/components/retarget_dialog/optimize_section.slint";
const SWEEP: &str = "ui/components/sweep_dialog/sweep_table.slint";
const SWEEP_BRIDGE: &str = "src/gui/editor/sweep/mod.rs";
const SWEEP_STATE: &str = "../../crates/pleochroma-editor/src/sweep/dialog/state.rs";
const TIERS: &str = "ui/components/editor_tier_table.slint";
const TIER_ROW: &str = "ui/components/editor_tier_table/tier_table_row.slint";
const ANGLE: &str = "ui/components/editor_tier_table/tier_angle_cell.slint";
const NORMAL_TIER_DELEGATE: &str = "ui/components/editor_tier_table/delegate.slint";
const HARNESS_TIER_DELEGATE: &str = "tests/ui_harness/tier_delegate.slint";

const fn area(
    path: &'static str,
    component: &'static str,
    name: &'static str,
    enabled: Option<&'static str>,
    click: &'static str,
) -> Area {
    Area {
        path,
        component,
        name,
        enabled,
        click,
    }
}

const fn slint(
    path: &'static str,
    component: &'static str,
    node: Node,
    facts: &'static [&'static str],
) -> SlintProof {
    SlintProof {
        path,
        component,
        node,
        facts,
    }
}

const fn rust(
    path: &'static str,
    function: &'static str,
    facts: &'static [&'static str],
) -> RustProof {
    RustProof {
        path,
        function,
        facts,
    }
}

pub(super) const CONTRACTS: &[Contract] = &[
    Contract {
        area: area(
            PATH_CARD,
            "PathCard",
            "card-touch",
            Some("!root.is_base"),
            "root.select_card(); root.focus_selection();",
        ),
        slint: &[
            slint(
                PATH_CARD,
                "PathCard",
                Node::Named("", "select-card"),
                &["if !root.is_base { root.clicked(); }"],
            ),
            slint(
                GALLERY,
                "GridCard",
                Node::Component,
                &["clicked => { root.choose_path(root.i); }"],
            ),
            slint(
                GALLERY,
                "PathsGallery",
                Node::Row("GridCard", "row.count", ""),
                &[
                    "k: row.first + c;",
                    "focus_selection => { grid_focus.focus(); }",
                    "choose_path(index) => { area.select_path(index); }",
                ],
            ),
            slint(
                GALLERY,
                "PathsGallery",
                Node::Direct("area", "FocusScope", "grid-focus"),
                &[
                    "enabled: !root.detail && PathsModel.cards.length > 0;",
                    "focus-on-click: false;",
                ],
            ),
            slint(
                GALLERY,
                "PathsGallery",
                Node::Direct("area", "ListView", "grid-scroll"),
                &["for c in row.count: GridCard"],
            ),
            slint(
                GALLERY,
                "PathsGallery",
                Node::Keys("grid-focus"),
                &[
                    "if !self.enabled || !self.has-focus { return reject; }",
                    "if event.text == Key.Home { area.select_path(0); }",
                    "if event.text == Key.End { area.select_path(PathsModel.cards.length - 1); }",
                    "if event.text == Key.LeftArrow { area.step_path(-1); }",
                    "if event.text == Key.RightArrow { area.step_path(1); }",
                    "if event.text == Key.UpArrow { area.step_path(-root.cols); }",
                    "if event.text == Key.DownArrow { area.step_path(root.cols); }",
                    "if event.text == Key.Space || event.text == Key.Return { area.step_path(0); }",
                ],
            ),
            slint(
                GALLERY,
                "PathsGallery",
                Node::Named("", "select-path"),
                &[
                    "if index >= 0 && index < PathsModel.cards.length {",
                    "PathsModel.select(index); grid_scroll.show_selected();",
                ],
            ),
            slint(
                GALLERY,
                "PathsGallery",
                Node::Named("", "step-path"),
                &[
                    "let current = PathsModel.selected;",
                    "let count = PathsModel.cards.length;",
                    "area.select_path(current < 0 || current >= count ? 0 : Math.clamp(current + delta, 0, count - 1));",
                ],
            ),
        ],
        rust: &[],
    },
    Contract {
        area: area(
            OPTIMIZE_ROW,
            "CandidateRowView",
            "row-touch",
            Some("root.active"),
            "root.clicked();",
        ),
        slint: &[
            slint(
                OPTIMIZE,
                "OptimizeResults",
                Node::Named("FocusScope", "list-focus"),
                &["enabled: root.unlocked;"],
            ),
            slint(
                OPTIMIZE,
                "OptimizeResults",
                Node::Keys("list-focus"),
                &[
                    "if !self.enabled { return reject; }",
                    "if event.text == Key.DownArrow { if OptimizeModel.selected_candidate < OptimizeModel.candidate_rows.length - 1 { root.pick(OptimizeModel.selected_candidate + 1); }",
                    "if event.text == Key.UpArrow { if OptimizeModel.selected_candidate >= 0 { root.pick(OptimizeModel.selected_candidate - 1); }",
                ],
            ),
            slint(
                OPTIMIZE,
                "OptimizeResults",
                Node::Child("CandidateRowView", "list-focus"),
                &[
                    "item: OptimizeModel.baseline_row;",
                    "active: root.unlocked && !OptimizeModel.results_stale;",
                    "clicked => { list_focus.focus(); root.pick(-1); }",
                ],
            ),
            slint(
                OPTIMIZE,
                "OptimizeResults",
                Node::Row(
                    "CandidateRowView",
                    "OptimizeModel.candidate_rows",
                    "list-focus",
                ),
                &[
                    "item: candidate_row;",
                    "active: root.unlocked && !OptimizeModel.results_stale;",
                    "clicked => { list_focus.focus(); root.pick(index); }",
                ],
            ),
            slint(
                OPTIMIZE,
                "OptimizeResults",
                Node::Named("", "pick"),
                &[
                    "if OptimizeModel.results_stale { return; } OptimizeModel.select_candidate(index);",
                ],
            ),
        ],
        rust: &[],
    },
    Contract {
        area: area(
            HISTORY,
            "HistoryRowView",
            "touch",
            Some("root.usable"),
            "root.chosen();",
        ),
        slint: &[
            slint(
                HISTORY,
                "HistorySteps",
                Node::Component,
                &[
                    "property <bool> usable: EditorModel.enabled && GuideModel.allows_history();",
                    "property <int> effective_cursor: root.cursor_position >= 0 ? min(root.cursor_position, HistoryModel.step_count) : HistoryModel.current_position;",
                ],
            ),
            slint(
                HISTORY,
                "HistorySteps",
                Node::Keys("scope"),
                &[
                    "if event.text == Key.UpArrow { root.move_cursor(root.effective_cursor + 1);",
                    "if event.text == Key.DownArrow { root.move_cursor(root.effective_cursor - 1);",
                    "if event.text == Key.Home { root.move_cursor(HistoryModel.step_count);",
                    "if event.text == Key.End { root.move_cursor(0);",
                    "if event.text == Key.Return || event.text == Key.Space { root.go_to(root.effective_cursor);",
                ],
            ),
            slint(
                HISTORY,
                "HistorySteps",
                Node::Named("", "move-cursor"),
                &[
                    "root.cursor_position = max(0, min(position, HistoryModel.step_count));",
                    "root.show_position(root.cursor_position);",
                ],
            ),
            slint(
                HISTORY,
                "HistorySteps",
                Node::Named("", "go-to"),
                &["if root.usable { HistoryModel.jump(position); }"],
            ),
            slint(
                HISTORY,
                "HistorySteps",
                Node::Row("HistoryRowView", "HistoryModel.rows", "scope"),
                &[
                    "step: entry;",
                    "usable: root.usable;",
                    "reachable: root.effective_cursor == entry.position;",
                    "chosen => { scope.focus(); root.cursor_position = -1; root.go_to(entry.position); }",
                ],
            ),
        ],
        rust: &[],
    },
    Contract {
        area: area(
            PATHS,
            "PathLine",
            "",
            Some("root.enabled"),
            "root.clicked();",
        ),
        slint: &[
            slint(
                PATHS,
                "PathsView",
                Node::Named("FocusScope", "path-focus"),
                &["enabled: root.unlocked;"],
            ),
            slint(
                PATHS,
                "PathsView",
                Node::Keys("path-focus"),
                &[
                    "if !self.enabled { return reject; }",
                    "if event.text == Key.DownArrow { if PathsModel.selected < PathsModel.cards.length - 1 { PathsModel.select(PathsModel.selected + 1); }",
                    "if event.text == Key.UpArrow { if PathsModel.selected > 0 { PathsModel.select(PathsModel.selected - 1); }",
                ],
            ),
            slint(
                PATHS,
                "PathsView",
                Node::Row("PathLine", "PathsModel.cards", "path-focus"),
                &[
                    "index: i;",
                    "enabled: root.unlocked;",
                    "clicked => { path_focus.focus(); PathsModel.select(i); }",
                ],
            ),
        ],
        rust: &[],
    },
    Contract {
        area: area(
            TRIALS,
            "TrialFigure",
            "",
            Some("root.cell.tooltip != \"\""),
            "root.clicked();",
        ),
        slint: &[
            slint(
                TRIALS,
                "TrialLine",
                Node::Row("TrialFigure", "root.entry.cells", ""),
                &[
                    "cell: figure;",
                    "clicked => { if root.usable && !root.baseline { root.chosen(); } }",
                ],
            ),
            slint(
                TRIALS,
                "TrialLine",
                Node::Named("FocusScope", "row-focus"),
                &["enabled: root.usable && !root.baseline;"],
            ),
            slint(
                TRIALS,
                "TrialLine",
                Node::Keys("row-focus"),
                &[
                    "if !self.enabled { return reject; }",
                    "if event.text == Key.Space || event.text == Key.Return { root.chosen(); return accept; }",
                ],
            ),
            slint(
                TRIALS,
                "TrialsView",
                Node::Component,
                &["property <bool> usable: EditorModel.enabled && GuideModel.allows_history();"],
            ),
            slint(
                TRIALS,
                "TrialsView",
                Node::Row("TrialLine", "TrialsModel.rows", ""),
                &[
                    "entry: trial;",
                    "usable: root.usable;",
                    "chosen => { TrialsModel.select(trial.number); }",
                ],
            ),
        ],
        rust: &[],
    },
    Contract {
        area: area(
            RETARGET_ROW,
            "CandidateRow",
            "cand-touch",
            Some("root.active"),
            "root.clicked();",
        ),
        slint: &[
            slint(
                RETARGET,
                "OptimizeSection",
                Node::Named("FocusScope", "cand-focus"),
                &["enabled: !RetargetModel.is_busy;"],
            ),
            slint(
                RETARGET,
                "OptimizeSection",
                Node::Keys("cand-focus"),
                &[
                    "if !self.enabled { return reject; }",
                    "if event.text == Key.DownArrow { if RetargetModel.selected_candidate < RetargetModel.candidates.length - 1 { RetargetModel.select_candidate(RetargetModel.selected_candidate + 1); }",
                    "if event.text == Key.UpArrow { if RetargetModel.selected_candidate > 0 { RetargetModel.select_candidate(RetargetModel.selected_candidate - 1); }",
                    "if event.text == Key.Space { if RetargetModel.selected_candidate < 0 { RetargetModel.select_candidate(0); }",
                ],
            ),
            slint(
                RETARGET,
                "OptimizeSection",
                Node::Row("CandidateRow", "RetargetModel.candidates", "cand-focus"),
                &[
                    "item: cand;",
                    "active: !RetargetModel.is_busy;",
                    "clicked => { cand_focus.focus(); RetargetModel.select_candidate(index); }",
                ],
            ),
        ],
        rust: &[],
    },
    Contract {
        area: area(SWEEP, "SweepTableRow", "row-touch", None, "root.clicked();"),
        slint: &[
            slint(
                SWEEP,
                "SweepTable",
                Node::Keys("table-focus"),
                &[
                    "if event.text == Key.DownArrow { SweepModel.step_row(1); return accept; }",
                    "if event.text == Key.UpArrow { SweepModel.step_row(0); return accept; }",
                    "if event.text == Key.Home { SweepModel.step_row(2); return accept; }",
                    "if event.text == Key.End { SweepModel.step_row(3); return accept; }",
                ],
            ),
            slint(
                SWEEP,
                "SweepTable",
                Node::Row("SweepTableRow", "SweepModel.rows", "table-focus"),
                &[
                    "item: entry;",
                    "clicked => { table_focus.focus(); SweepModel.select_row(i); }",
                ],
            ),
        ],
        rust: &[
            rust(
                SWEEP_BRIDGE,
                "fn setup_sweep_callbacks(",
                &[
                    "model.on_select_row(move |row| c.select_row(row));",
                    "model.on_step_row(move |code| c.step_row(code));",
                ],
            ),
            rust(
                SWEEP_BRIDGE,
                "fn select_row(",
                &["self.dialog.borrow_mut().select(index)"],
            ),
            rust(
                SWEEP_BRIDGE,
                "fn step_row(",
                &[
                    "RowStep::from_code(code)",
                    "self.dialog.borrow_mut().step_selection(step)",
                ],
            ),
            rust(
                SWEEP_STATE,
                "fn select(",
                &["if index < self.rows().len() { self.selected = Some(index);"],
            ),
            rust(
                SWEEP_STATE,
                "fn from_code(",
                &[
                    "0 => Some(Self::Previous),",
                    "1 => Some(Self::Next),",
                    "2 => Some(Self::First),",
                    "3 => Some(Self::Last),",
                ],
            ),
            rust(
                SWEEP_STATE,
                "fn step_selection(",
                &[
                    "let Some(last) = self.rows().len().checked_sub(1) else { return false; };",
                    "(RowStep::First, _) | (RowStep::Previous | RowStep::Next, None) => 0,",
                    "(RowStep::Last, _) => last,",
                    "(RowStep::Previous, Some(at)) => at.saturating_sub(1),",
                    "(RowStep::Next, Some(at)) => at.saturating_add(1).min(last),",
                    "self.selected = Some(target);",
                ],
            ),
        ],
    },
    Contract {
        area: area(ANGLE, "TierAngleCell", "area", None, "root.picked();"),
        slint: &[
            slint(
                ANGLE,
                "TierAngleCell",
                Node::Named("TouchArea", "area"),
                &[
                    "double-clicked => { if root.plain_press { if root.editable {",
                    "root.begin_edit();",
                ],
            ),
            slint(
                ANGLE,
                "TierAngleCell",
                Node::Component,
                &[
                    "property <bool> wanted: root.identity != \"\" && TierCellEdit.requested == root.identity;",
                    "changed wanted => { root.take_focus_request(); }",
                    "init => { root.take_focus_request(); }",
                ],
            ),
            slint(
                ANGLE,
                "TierAngleCell",
                Node::Named("", "take-focus-request"),
                &[
                    "if !root.wanted { return; } TierCellEdit.requested = \"\";",
                    "if root.editable { if root.relation != \"\" { root.explain_driven(); } else { root.begin_edit(); } }",
                ],
            ),
            slint(
                NORMAL_TIER_DELEGATE,
                "TierDelegate",
                Node::Component,
                &["@children"],
            ),
            slint(
                HARNESS_TIER_DELEGATE,
                "TierDelegate",
                Node::Component,
                &["@children"],
            ),
            slint(
                TIER_ROW,
                "TierTableRow",
                Node::Named("TierAngleCell", "angle-cell"),
                &[
                    "index: root.item.index;",
                    "editable: root.unlocked && root.item.kind == 0;",
                    "picked() => { root.pick(); }",
                ],
            ),
            slint(
                TIER_ROW,
                "TierTableRow",
                Node::Named("", "pick"),
                &[
                    "root.keyboard_focus_index = root.item.index;",
                    "else { root.tier_selected(root.item.index); }",
                    "root.request_focus_return();",
                ],
            ),
            slint(
                TIERS,
                "EditorTierTable",
                Node::Named("FocusScope", "table-focus"),
                &["enabled: EditorModel.tiers.length > 0;"],
            ),
            slint(
                TIERS,
                "EditorTierTable",
                Node::Keys("table-focus"),
                &[
                    "if !self.enabled { return reject; }",
                    "if event.text == Key.DownArrow { root.keyboard_focus_index = root.keyboard_focus_index < 0 ? 0 : Math.min(root.keyboard_focus_index + 1, EditorModel.tiers.length - 1); root.tier_selected(root.keyboard_focus_index);",
                    "if event.text == Key.UpArrow { root.keyboard_focus_index = root.keyboard_focus_index <= 0 ? 0 : root.keyboard_focus_index - 1; root.tier_selected(root.keyboard_focus_index);",
                    "if event.text == Key.Home { root.keyboard_focus_index = 0; root.tier_selected(root.keyboard_focus_index);",
                    "if event.text == Key.End { root.keyboard_focus_index = EditorModel.tiers.length - 1; root.tier_selected(root.keyboard_focus_index);",
                    "if event.text == Key.F2 { if root.keyboard_focus_index >= 0 && root.keyboard_focus_index < EditorModel.tiers.length && GuideModel.allows_tier_table() { root.reveal_cursor();",
                    "if EditorModel.tiers[root.keyboard_focus_index].kind == 1 { TierTableModel.explain_concave_angle(); } else { TierCellEdit.requested = EditorModel.tier_form_identities[root.keyboard_focus_index]; }",
                ],
            ),
            slint(
                TIERS,
                "EditorTierTable",
                Node::Row("TierDelegate", "EditorModel.table_rows", "table-focus"),
                &[
                    "item: EditorModel.tiers[entry.tier];",
                    "EditorModel.tier_form_identities[entry.tier]",
                    "keyboard_focus_index <=> root.keyboard_focus_index;",
                    "tier_selected(idx) => { root.tier_selected(idx); }",
                    "request_focus_return => { table_focus.focus(); }",
                ],
            ),
            slint(
                TIERS,
                "EditorTierTable",
                Node::Component,
                &[
                    "changed tier_count => { if root.keyboard_focus_index >= root.tier_count { root.keyboard_focus_index = root.tier_count - 1; } }",
                    "if TierCellEdit.requested != EditorModel.tier_form_identities[root.keyboard_focus_index] { TierCellEdit.requested = \"\"; }",
                ],
            ),
        ],
        rust: &[
            rust(
                "build.rs",
                "fn library_paths(",
                &[
                    "if ui_harness { \"tests/ui_harness/tier_delegate.slint\" } else { \"ui/components/editor_tier_table/delegate.slint\" }",
                    "paths.insert(\"tier-delegate\".to_owned(), delegate.into());",
                ],
            ),
            rust(
                "test-support/ui-units/build.rs",
                "fn library_paths(",
                &[
                    "paths.insert(\"tier-delegate\".to_owned(), \"../../ui/components/editor_tier_table/delegate.slint\".into(),);",
                ],
            ),
        ],
    },
];
