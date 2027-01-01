//! Inspect each occurrence, including repeated names and each separate action.

use super::reference::{ADVANCED_ONLY, is_drawn};
use pleochroma_editor::guide::{
    ALL_GROUPS, CMD_COMPARE, Goal, Group, Guide, GuideCategory, GuideStep, InspectorTab, Perform,
    Platform, StartingState, StepField,
};

#[derive(Default)]
pub struct Audit {
    pub names: Vec<String>,
    pub actions: Vec<String>,
    pub advanced: Vec<String>,
    pub advanced_count: usize,
}

// Keep the boundaries between runs. Removing a name could manufacture a verb
// or make the verb before a marked target point to a later word.
fn authored(step: &GuideStep, field: StepField, hide_controls: bool) -> String {
    let mut line = step.text(field).to_owned();
    let controls = step.control_ranges(field).filter(|_| hide_controls);
    for span in step.literal_ranges(field).chain(controls) {
        line.replace_range(span.clone(), &"#".repeat(span.len()));
    }
    line
}

fn has_word(text: &str, word: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric())
        .any(|part| part == word)
}

// Only controls with a reviewed location receive a panel constraint. Shared
// commands (Solve, Undo, etc.) and steps without panel evidence still require
// exact membership in the platform reference. This models editor contracts,
// not visibility, enabled state or a running application's navigation stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Panel {
    Tier,
    Material,
    Lighting,
    Preform,
    Optimize,
    History,
    Baseline,
}

impl Panel {
    // guide::{HIGHLIGHT_TARGETS, InspectorTab, Perform, Group}. A group can
    // unlock several panels, so only use an unambiguous single-panel lock.
    fn initial(step: &GuideStep) -> Option<Self> {
        match step.highlight_target.as_str() {
            "inspector_tier" | "tier_table" | "tiers_tab" => return Some(Self::Tier),
            "stone_tab" | "pattern_add_button" => return Some(Self::Material),
            "lighting_tab" => return Some(Self::Lighting),
            "preform_tab" => return Some(Self::Preform),
            "optimize_tab"
            | "paths_mode"
            | "paths_explore_button"
            | "paths_gallery"
            | "tune_accept_button" => return Some(Self::Optimize),
            "history_tab" => return Some(Self::History),
            "snapshot_button" | "compare_button" => return Some(Self::Baseline),
            _ => {}
        }
        match (&step.perform, &step.goal) {
            (Some(Perform::InspectorTab(tab)), _) | (_, Goal::InspectorTab(tab)) => {
                return Some(match tab {
                    InspectorTab::Tier => Self::Tier,
                    InspectorTab::Stone => Self::Material,
                    InspectorTab::Preform => Self::Preform,
                    InspectorTab::Optimize => Self::Optimize,
                    InspectorTab::History => Self::History,
                });
            }
            (
                Some(
                    Perform::Tier(_)
                    | Perform::AddConcaveTier(_)
                    | Perform::EditConcaveTier { .. }
                    | Perform::Steps(_),
                ),
                _,
            ) => return Some(Self::Tier),
            (Some(Perform::Material(_)), _) => return Some(Self::Material),
            (Some(Perform::Command(cmd)), _) if cmd == CMD_COMPARE => return Some(Self::Baseline),
            _ => {}
        }
        match step.allow.as_slice() {
            [Group::TierForm | Group::TierTable] => Some(Self::Tier),
            [Group::PreformTab] => Some(Self::Preform),
            [Group::DesignSettings] => Some(Self::Material),
            _ => None,
        }
    }

    // TierEntry and MeetKind, Group's tier commands, the reviewed desktop
    // controls in reference, and the inspector locations in guide::PARKED_FILES.
    // These constraints can only reject an otherwise approved platform name.
    fn owner(name: &str, platform: Platform) -> Option<Self> {
        match name {
            "Angle"
            | "Angle (deg)"
            | "Indices"
            | "Name"
            | "Meets"
            | "New Tier"
            | "Scale"
            | "Scale Value"
            | "Add This Tier"
            | "Add Tier"
            | "Save Tier"
            | "Girdle Facet Preset"
            | "Girdle Facet Preset (90°, Scale = 1)"
            | "Exact Scale Value"
            | "Exact Scale Value (Scale segment)"
            | "Named Facet(s)"
            | "Unspecified Vertex"
            | "Cheater Offset"
            | "Cheater Offset (deg)"
            | "Complete Orbit"
            | "Adopt All"
            | "Steps / Mirror"
            | "Adopt Sel."
            | "Rotate Up"
            | "Rotate Down"
            | "Rotate <"
            | "Rotate >"
            | "Remove Relation"
            | "Remove relation"
            | "Add Concave Tier"
            | "Save Concave Tier"
            | "Cut to Depth (mm)"
            | "Facet Names" => Some(Self::Tier),
            "Set Material"
            | "Material Menu"
            | "New/Edit Material..."
            | "Material Name"
            | "RI Override"
            | "Preview As..."
            | "Coefficients"
            | "Copy From"
            | "Per-Axis Curves"
            | "Curves"
            | "Add Pattern..."
            | "Sellmeier, 3 Terms"
            | "Glass (N-BK7)"
            | "Material Details..."
            | "Inclusion Haze"
            | "Frosted Girdle"
            | "Girdle & Edges" => Some(Self::Material),
            "Specific Gravity Override"
            | "SG (carat estimate only)"
            | "Specific Gravity Used"
            | "Eff. RI"
            | "SG"
            | "Girdle offset"
            | "Apply Preform" => Some(Self::Preform),
            // The browser has separate Render Settings for glare and shadow.
            "Surface Glare" | "Head Shadow" | "Spin" if platform == Platform::Desktop => {
                Some(Self::Lighting)
            }
            "Tune"
            | "Paths"
            | "Explore Paths"
            | "Evaluation Budget / Seed"
            | "Polish"
            | "Budget"
            | "Candidates"
            | "MIN"
            | "MAX"
            | "Reset Ranges"
            | "Only Selected Tiers"
            | "Vary Anchored Tiers"
            | "Vary Anchored Tiers (Keeps Each Facet's Girdle Edge)"
            | "Look at This Design"
            | "Apply This Candidate"
            | "Back to Paths"
            | "All Paths" => Some(Self::Optimize),
            // Saving a variant is also available on the Stone tab.
            "Trials" | "Variants" | "Compare Pictures" | "Compare Text" | "Compare to Current" => {
                Some(Self::History)
            }
            "Compare Visually..." => Some(Self::Baseline),
            _ => None,
        }
    }

    fn destination(name: &str, platform: Platform) -> Option<Self> {
        match name {
            "Tier" | "Tiers" | "+ Add Tier" | "+ Add Concave Tier" | "Tier Table Menu" => {
                Some(Self::Tier)
            }
            "Stone"
            | "Stone Properties..."
            | "Stone Properties... (Ctrl+Alt+1)"
            | "Material"
            | "Gem Material Editor" => Some(Self::Material),
            "Lighting" if platform == Platform::Desktop => Some(Self::Lighting),
            "Preform" => Some(Self::Preform),
            "Optimize" | "Optimize Angles..." => Some(Self::Optimize),
            "History" => Some(Self::History),
            "Baseline" => Some(Self::Baseline),
            _ => None,
        }
    }
}

// A caption in an overview of several tabs does not open them. Follow a
// marked route or a menu edge. The strings around a mark have literals masked.
fn navigates(before: &str, after: &str) -> bool {
    let word = before
        .split_whitespace()
        .rev()
        .find(|word| !word.eq_ignore_ascii_case("the"))
        .unwrap_or_default();
    before.trim_end().ends_with('>')
        || after.trim_start().starts_with('>')
        || (before.trim().is_empty() && after.trim_start().starts_with(':'))
        || matches!(
            word.to_ascii_lowercase().as_str(),
            ">" | "open"
                | "click"
                | "select"
                | "choose"
                | "pick"
                | "tap"
                | "in"
                | "on"
                | "from"
                | "to"
                | "then"
        )
}

// A menu path names a parent as well as an item. Check only the immediate
// edge, so opening the Stone tab from View does not bind later clicks to View.
fn menu_item(parent: &str, item: &str) -> bool {
    match parent {
        "Baseline" => matches!(item, "Compare..." | "Set as Baseline"),
        "View" => matches!(
            item,
            "Stone Properties..." | "Stone Properties... (Ctrl+Alt+1)"
        ),
        "Help" => matches!(
            item,
            "User Manual" | "User Guide" | "Tutorials..." | "Guided Walkthrough"
        ),
        "File" => matches!(
            item,
            "New Design..."
                | "New Design... (Alt+N)"
                | "Open"
                | "Open..."
                | "Open... (Ctrl+O)"
                | "Save"
                | "Load Selected"
                | "Export Edited .asc..."
                | "Library..."
                | "Library... (Alt+L)"
                | "Save to Library"
                | "Save Design (.psdd)"
                | "Save .asc"
                | "Export .gcs"
                | "Download Cutting Sheet (HTML)"
                | "Download Cutting Sheet (PDF)"
                | "Download Diagram PNG"
                | "Export PNG..."
                | "Render Jobs..."
        ),
        _ => true,
    }
}

// Each Compare ends its own menu scope. Only marked menus supply evidence,
// including a baseline named after the command in the generated comparison.
fn compare_matches(
    step: &GuideStep,
    field: StepField,
    at: usize,
    name: &str,
    panel: Option<Panel>,
) -> bool {
    if name != "Compare..." {
        return true;
    }
    let line = step.text(field);
    let mut before = (false, false);
    let mut after = (false, false);
    for span in step.control_ranges(field) {
        let control = &line[span.clone()];
        if span.start == at {
            continue;
        }
        if control == "Compare..." {
            if span.start > at {
                break;
            }
            before = (false, false);
        } else {
            let menus = if span.start < at {
                &mut before
            } else {
                &mut after
            };
            menus.0 |= control == "Baseline";
            menus.1 |= control == "Optimize";
        }
    }
    let menus = if before == (false, false) {
        after
    } else {
        before
    };
    match menus {
        (true, false) | (false, true) => true,
        (false, false) => matches!(panel, Some(Panel::Baseline | Panel::Optimize)),
        (true, true) => false,
    }
}

// Recognize shortcut-like suffixes even when malformed. Only a documented
// full caption or its exact base with the same shortcut outside the mark works.
fn shortcut(after: &str) -> Option<&str> {
    let tail = after.trim_start().strip_prefix('(')?;
    let value = tail.split(')').next()?.trim().to_ascii_lowercase();
    let function_key = value
        .strip_prefix('f')
        .is_some_and(|n| n.parse::<u8>().is_ok());
    if !function_key
        && !value.contains('+')
        && !matches!(value.as_str(), "enter" | "esc" | "tab" | "space" | "delete")
    {
        return None;
    }
    Some(after.split_inclusive(')').next().unwrap_or(after))
}

fn bad_shortcut(name: &str, after: &str, names: &[&str]) -> bool {
    let Some(suffix) = shortcut(after) else {
        return false;
    };
    let full = format!("{name}{suffix}");
    !names.contains(&full.as_str()) || shortcut(&after[suffix.len()..]).is_some()
}

// A closing reading step can list the available Meets alternatives. Only
// the final, explicitly qualified alternative is informational. A recipe,
// a direct instruction, or a literal standing in for list syntax fails closed.
fn optional_scale(guide: &Guide, step: &GuideStep, field: StepField, at: usize) -> bool {
    if !step.is_manual()
        || step.perform.is_some()
        || !step.highlight_target.is_empty()
        || step.allow != ALL_GROUPS
        || !guide
            .steps
            .last()
            .is_some_and(|last| std::ptr::eq(last, step))
        || !matches!(field, StepField::Action(i) if i + 1 == step.actions.len())
    {
        return false;
    }
    let line = authored(step, field, false);
    let mut end = 0;
    for (count, span) in step.control_ranges(field).enumerate() {
        let between = line[end..span.start].trim();
        if span.start == at {
            return count >= 2
                && matches!(between, "or" | ", or")
                && line[span.end..].trim() == "in the Advanced interface.";
        }
        if count == 0 {
            if !between.ends_with(':') || !has_word(between, "Meets") {
                return false;
            }
        } else if !matches!(between, "," | "or" | ", or") {
            return false;
        }
        if !matches!(&line[span.clone()], "Facets" | "Vertex" | "Center Point") {
            return false;
        }
        end = span.end;
    }
    false
}

fn needs_advanced(
    guide: &Guide,
    step: &GuideStep,
    field: StepField,
    at: usize,
    name: &str,
    panel: Option<Panel>,
) -> bool {
    // The Steps / Mirror ladder's Generate is gated. Preview batch also has
    // a Generate button and does not require the tier table's Advanced mode.
    if name == "Generate" && panel != Some(Panel::Tier) {
        return false;
    }
    if name == "Scale" && optional_scale(guide, step, field, at) {
        return false;
    }
    // The Surface Finish pill of the Solid toolbar and its Show menu entry are listed by view
    // mode and editing rights only (solid_viewport/show_menu.slint, ShowState.shown[3]), not by
    // GuideModel.shows_advanced(). The tier form's list of the same name is Advanced.
    if name == "Surface Finish" && step.highlight_target == "solid_viewport" {
        return false;
    }
    if !matches!(
        name,
        "Scale" | "Exact Scale Value" | "Exact Scale Value (Scale segment)"
    ) {
        return ADVANCED_ONLY.contains(&name);
    }
    // build_this_design_tests/tiers documents the Rich Teaching Design's Table:
    // Simple already lists the entry when editing this pinned depth.
    if guide.id == "tiers-arithmetic"
        && step.title == "Calculate a scale value"
        && guide.starting_state == StartingState::Template(5)
        && let Some(Perform::Tier(entry)) = &step.perform
        && entry.edit.as_deref() == Some("Table")
        && matches!(entry.meets, Some((2, _)))
    {
        return false;
    }
    // steps::TIER_STEP_EXACT. A preset can fill the entry itself. Merely
    // mentioning it cannot waive a manual choice in an action or another field.
    let preset = "Girdle Facet Preset";
    let explanation = authored(step, field, false);
    let before = explanation[..at].trim_end().to_ascii_lowercase();
    let described = field == StepField::Why
        && ["preset sets", "preset fills"].iter().any(|phrase| {
            before.rsplit_once(*phrase).is_some_and(|(_, rest)| {
                matches!(rest.trim(), "" | "meets to" | "meets:" | "meets with")
            })
        });
    let used = (0..step.actions.len()).any(|i| {
        let action = StepField::Action(i);
        let line = authored(step, action, false);
        step.field_control_names(action).contains(&preset)
            && ["Click ", "Choose ", "Use "]
                .iter()
                .any(|verb| line.starts_with(&format!("{verb}{preset}")))
    });
    !(described && used)
}

fn explains_advanced(step: &GuideStep) -> bool {
    let why = authored(step, StepField::Why, false);
    let prose = authored(step, StepField::Why, true).to_ascii_lowercase();
    has_word(&why, "Advanced")
        && prose.split(|c: char| !c.is_alphanumeric()).any(|word| {
            matches!(
                word,
                "show"
                    | "shows"
                    | "shown"
                    | "hide"
                    | "hides"
                    | "hidden"
                    | "reveals"
                    | "exposes"
                    | "unlock"
                    | "unlocks"
                    | "enables"
                    | "needed"
                    | "required"
                    | "available"
                    | "visible"
                    | "because"
                    | "access"
            )
        })
}

// A keyboard gesture or a named tier row is data, not a button caption. F2 is bound in
// apps/pleochroma-cut/src/gui/editor/shortcuts.rs ("F2", edit the angle in place) and in the
// web tier table (tier_table.slint, Key.F2); Escape in shortcuts.rs ("Escape") and in
// tier_angle_cell.slint (Key.Escape). S (Slice tool) and F (flip a slice) are Viewport rows of
// the same shortcuts.rs (keys: "S", keys: "F").
fn gesture(target: &str) -> bool {
    let first = target.split_whitespace().next().unwrap_or_default();
    let key = first.trim_end_matches(['.', ',', ':', ')']);
    matches!(
        key,
        "Enter"
            | "Esc"
            | "Escape"
            | "Space"
            | "Up"
            | "Down"
            | "Tab"
            | "F1"
            | "F2"
            | "F5"
            | "S"
            | "F"
    ) || ["Ctrl+", "Alt+", "Shift+"]
        .iter()
        .any(|&prefix| key.starts_with(prefix))
        || target
            .split_whitespace()
            .take_while(|word| word.starts_with(char::is_uppercase) || word.starts_with("row"))
            .any(|word| word.trim_end_matches(['.', ',', ':']) == "row")
}

// Catch even unknown targets in direct instructions, and coordinated controls
// such as "Click [[File]] > New Design..." where the verb isn't repeated.
fn unmarked_action(line: &str, names: &[&str]) -> bool {
    // An arrow ("before -> after") is prose, not the ">" of a menu path.
    let spaced = line.replace("->", "-").replace('>', " > ");
    let mut words = spaced.split_whitespace();
    let mut instruction = false;
    while let Some(word) = words.next() {
        let verb = word.trim_matches(['(', ',', '.', ':']).to_ascii_lowercase();
        let direct = matches!(
            verb.as_str(),
            "click"
                | "double-click"
                | "right-click"
                | "press"
                | "choose"
                | "select"
                | "open"
                | "tap"
                | "pick"
                | ">"
        );
        instruction |= direct;
        if !direct && !matches!(verb.as_str(), "then" | "and" | "or") {
            continue;
        }
        let mut target = words.clone().peekable();
        while matches!(
            target.peek().copied(),
            Some("the" | "first" | "second" | "on")
        ) {
            target.next();
        }
        if target.peek().is_none_or(|first| first.starts_with('#')) {
            continue;
        }
        let rest = target.collect::<Vec<_>>().join(" ");
        // A bare ellipsis stands for an icon button in prose ("the ... button"), not a name.
        let ellipsis = rest
            .split_whitespace()
            .next()
            .is_some_and(|word| word.chars().all(|c| c == '.'));
        let known = instruction
            && !ellipsis
            && names
                .iter()
                .filter(|name| !name.starts_with(char::is_lowercase))
                .any(|name| {
                    let Some(prefix) = rest.get(..name.len()) else {
                        return false;
                    };
                    let next = rest[name.len()..].chars().next();
                    if prefix == *name {
                        return !next.is_some_and(char::is_alphanumeric);
                    }
                    // A direct verb may name a caption in lower case ("click solve."), but
                    // only as the whole target: longer lowercase prose such as "the angle of
                    // the row" or "the full list" is not the caption.
                    let ends_target =
                        next.is_none_or(|c| matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')'));
                    direct && prefix.eq_ignore_ascii_case(name) && ends_target
                });
        // A named tier row ("the Pavilion Main row") is data even when its first word is
        // also a drawn caption (the Pavilion pill, the Table quick-add item).
        if (known || (direct && rest.starts_with(['+', '…']))) && !gesture(&rest) {
            return true;
        }
        if instruction
            && rest
                .trim_start_matches(['"', '\''])
                .starts_with(char::is_uppercase)
            && !gesture(&rest)
        {
            return true;
        }
    }
    false
}

impl Audit {
    fn check_field(
        &mut self,
        guide: &Guide,
        step: &GuideStep,
        field: StepField,
        platform: Platform,
        names: &[&str],
        active: &mut Option<Panel>,
    ) -> usize {
        let at = format!("{platform:?} {} / {:?} / {field:?}", guide.id, step.title);
        let text = step.text(field);
        if matches!(field, StepField::Action(_))
            && unmarked_action(&authored(step, field, true), names)
        {
            self.actions
                .push(format!("{at}: unmarked control in {text:?}"));
        }
        let line = authored(step, field, false);
        let mut panel = *active;
        let mut previous = None;
        let mut count = 0;
        for span in step.control_ranges(field) {
            count += 1;
            let name = &text[span.clone()];
            let after = &line[span.end..];
            let wrong_menu = previous.is_some_and(|(parent, end)| {
                line[end..span.start].trim() == ">" && !menu_item(parent, name)
            });
            let owner = Panel::owner(name, platform);
            let wrong_panel = panel.zip(owner).is_some_and(|(here, owner)| here != owner);
            if name.contains("{}")
                || !is_drawn(names, name)
                || wrong_menu
                || wrong_panel
                || !compare_matches(step, field, span.start, name, panel)
                || bad_shortcut(name, after, names)
            {
                self.names.push(format!(
                    "{at}: unverified control {name:?} (panel {panel:?}) in {text:?}"
                ));
            } else if navigates(&line[..span.start], after) {
                // A scoped button can establish a context if none was given.
                // Only a navigation control can change an established panel.
                panel = Panel::destination(name, platform).or(panel).or(owner);
            }
            previous = Some((name, span.end));
            if platform == Platform::Desktop
                && needs_advanced(guide, step, field, span.start, name, panel)
            {
                self.advanced_count += 1;
                if !step.allow.contains(&Group::Advanced) {
                    self.advanced
                        .push(format!("{at}: {name:?} needs Group::Advanced"));
                }
                if !explains_advanced(step) {
                    self.advanced
                        .push(format!("{at}: {name:?} needs a why explaining Advanced"));
                }
            }
        }
        // Numbered actions are sequential. A panel discussed in the check
        // or explanation must not change the context of other fields.
        if matches!(field, StepField::Action(_)) {
            *active = panel;
        }
        count
    }
}

pub fn inspect(
    guides: &[Guide],
    platform: Platform,
    names: &[&str],
    migration_exceptions: &[&str],
) -> Audit {
    let mut audit = Audit::default();
    if names.is_empty() {
        audit.names.push(format!("{platform:?}: empty reference"));
    }
    // Final coverage has no exemptions. Never skip a field, even for an entry
    // still present in an old migration list.
    for entry in migration_exceptions {
        audit
            .names
            .push(format!("{platform:?}: stale exception {entry}"));
    }
    let mut count = 0;
    for guide in guides {
        let before = count;
        for step in &guide.steps {
            let mut active = Panel::initial(step);
            for field in step.fields() {
                count += audit.check_field(guide, step, field, platform, names, &mut active);
            }
        }
        if guide.category == GuideCategory::BuildThisDesign && before == count {
            audit
                .names
                .push(format!("{platform:?} {}: no marked controls", guide.id));
        }
    }
    if count == 0 {
        audit
            .names
            .push(format!("{platform:?}: no marked controls"));
    }
    audit
}
