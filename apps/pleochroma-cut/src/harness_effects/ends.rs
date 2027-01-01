//! Outcomes and finding text shared by the harnesses.

use std::{any::Any, fmt};

/// A machine or build requirement that prevents a scenario from running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Skip {
    MissingDesigns(Vec<&'static str>),
    FeatureOff(&'static str),
    NotOnThisMachine(String),
}

impl Skip {
    /// Names every unavailable design in the order requested.
    #[must_use]
    pub fn for_missing(designs: &[(&'static str, bool)]) -> Option<Self> {
        let missing: Vec<_> = designs
            .iter()
            .filter_map(|&(title, found)| (!found).then_some(title))
            .collect();
        (!missing.is_empty()).then_some(Self::MissingDesigns(missing))
    }
}

impl fmt::Display for Skip {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingDesigns(titles) => {
                let names: Vec<_> = titles.iter().map(|title| format!("{title:?}")).collect();
                write!(out, "needs the designs {} of the design library", names.join(", "))
            }
            Self::FeatureOff(name) => write!(out, "needs the build feature {name:?}"),
            Self::NotOnThisMachine(why) => out.write_str(why),
        }
    }
}

/// The note of a report about library states that ran without the published designs.
#[must_use]
pub fn library_note(missing: &Skip) -> String {
    format!("the library states run on other designs: {missing}")
}

/// A scenario's outcome after its body and cleanup finish.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScenarioEnd {
    Passed,
    Failed,
    Skipped(Skip),
}

impl ScenarioEnd {
    /// A finding takes precedence over a skip.
    #[must_use]
    pub fn of(new_findings: usize, skip: Option<Skip>) -> Self {
        if new_findings > 0 {
            Self::Failed
        } else {
            skip.map_or(Self::Passed, Self::Skipped)
        }
    }
}

/// Reads the text of a caught panic, or describes an opaque payload.
#[must_use]
pub fn panic_text(payload: &(dyn Any + Send)) -> String {
    crate::gui::background::panic_words(payload)
        .map_or_else(|| "a panic without a text".to_owned(), str::to_owned)
}

/// Uses the panic hook's entries when available, preserving their location information.
#[must_use]
pub fn abort_sentence(name: &str, recorded: &[String], payload: &str) -> String {
    let details = if recorded.is_empty() {
        payload.to_owned()
    } else {
        recorded.join(" | ")
    };
    format!("{name} aborted: {details}")
}

/// Describes an empty smoke pass or one that activated no controls.
#[must_use]
pub fn pass_problem(state: &str, enumerated: usize, activated: usize) -> Option<String> {
    (enumerated == 0 || activated == 0).then(|| {
        format!("the pass over {state:?} found {enumerated} control(s) and pressed {activated}")
    })
}

/// What an empty pass adds about the controls a dialog covers: nothing without one.
#[must_use]
pub fn covered_note(covered: usize) -> String {
    if covered == 0 {
        String::new()
    } else {
        format!(" ({covered} control(s) are covered by a dialog)")
    }
}

/// What the click pass over a state is limited to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// The whole window.
    Window,
    /// The component of this type name; it must be on screen.
    Component(&'static str),
    /// An overlay reached by the controls its opener added.
    Popup(&'static str),
    /// A native popup menu, identified by its accessible title and mounted item tree.
    Menu(&'static str),
}

impl Scope {
    /// Why the state did not bring its scope.
    ///
    /// `shown`: the component is on screen with a control; `added`: how many kinds of control
    /// the open step added to the window.
    #[must_use]
    pub fn problem(self, state: &str, shown: bool, added: usize) -> Option<String> {
        match self {
            // Native menus are checked directly against the owning popup tree.
            Self::Window | Self::Menu(_) => None,
            Self::Component(name) => {
                (!shown).then(|| format!("the state {state:?} does not show {name}"))
            }
            Self::Popup(name) => (added == 0).then(|| {
                format!("the state {state:?} opened no popup {name}: no control was added")
            }),
        }
    }
}

/// Brings the app to the named state, launching it first when the host owns that step.
///
/// # Errors
///
/// The launch error as returned, or the requested state's name and why it was not reached.
pub fn reach_state<A>(
    app: &mut A,
    label: &str,
    host_launches: bool,
    launch: impl FnOnce(&mut A) -> Result<(), String>,
    prepare: impl FnOnce(&mut A) -> Result<(), String>,
) -> Result<(), String> {
    if host_launches {
        launch(app)?;
    }
    prepare(app).map_err(|why| format!("the state {label:?} was not reached: {why}"))
}

/// What a press asks of a control. A list box can only be opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PressAction {
    Default,
    Expand,
}

/// Selects the accessibility action for the control's role.
#[must_use]
pub const fn press_action(list_box: bool) -> PressAction {
    if list_box {
        PressAction::Expand
    } else {
        PressAction::Default
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_on_a_list_box_opens_it() {
        assert_eq!(press_action(false), PressAction::Default);
        assert_eq!(press_action(true), PressAction::Expand);
        let driver = include_str!("../harness_kit/driving/press.rs");
        assert!(driver.contains("press_action("));
        assert!(driver.contains("invoke_accessible_expand_action()"));
    }

    #[test]
    fn a_restore_launches_once_and_names_the_state_it_missed() {
        let cases = [
            (true, Ok(()), Ok(()), Ok(()), &["launch", "prepare"][..]),
            (false, Ok(()), Ok(()), Ok(()), &["prepare"][..]),
            (true, Err("no window"), Ok(()), Err("no window"), &["launch"][..]),
            (true, Ok(()), Err("the library list is empty"),
                Err("the state \"library\" was not reached: the library list is empty"),
                &["launch", "prepare"][..]),
            (false, Ok(()), Err("no design"),
                Err("the state \"library\" was not reached: no design"), &["prepare"][..]),
        ];
        for (host_launches, launched, prepared, expected, order) in cases {
            let mut steps = Vec::new();
            let reached = reach_state(
                &mut steps,
                "library",
                host_launches,
                |app| {
                    app.push("launch");
                    launched.map_err(str::to_owned)
                },
                |app| {
                    app.push("prepare");
                    prepared.map_err(str::to_owned)
                },
            );
            assert_eq!(reached, expected.map_err(str::to_owned));
            assert_eq!(steps, order);
        }
    }

    #[test]
    fn any_finding_beats_a_skip() {
        let missing = Skip::MissingDesigns(vec!["Shah (Replica)", "For Fun"]);
        assert_eq!(ScenarioEnd::of(0, None), ScenarioEnd::Passed);
        assert_eq!(ScenarioEnd::of(1, None), ScenarioEnd::Failed);
        assert_eq!(ScenarioEnd::of(3, Some(missing.clone())), ScenarioEnd::Failed);
        assert_eq!(
            ScenarioEnd::of(0, Some(missing.clone())),
            ScenarioEnd::Skipped(missing.clone())
        );
        assert_eq!(missing.to_string(), "needs the designs \"Shah (Replica)\", \"For Fun\" of the design library");
        assert_eq!(Skip::FeatureOff("physical-color").to_string(), "needs the build feature \"physical-color\"");
        assert_eq!(Skip::NotOnThisMachine("no graphics card".into()).to_string(), "no graphics card");
        assert_eq!(
            Skip::for_missing(&[("A", true), ("B", false), ("C", false)]),
            Some(Skip::MissingDesigns(vec!["B", "C"]))
        );
        assert_eq!(Skip::for_missing(&[("A", true), ("B", true)]), None);
        assert_eq!(Skip::for_missing(&[]), None);

        let one = Skip::for_missing(&[("For Fun", false)]).map(|skip| skip.to_string());
        assert_eq!(
            one.as_deref(),
            Some("needs the designs \"For Fun\" of the design library")
        );
        assert_eq!(Skip::for_missing(&[("For Fun", true)]), None);
    }

    #[test]
    fn the_report_names_the_missing_designs_once() {
        let one = Skip::MissingDesigns(vec!["For Fun"]);
        assert_eq!(
            Some(library_note(&one).as_str()),
            Some(
                "the library states run on other designs: needs the designs \"For Fun\" of the \
                 design library"
            )
        );
        let two = Skip::MissingDesigns(vec!["Large Texas Star", "For Fun"]);
        assert_eq!(
            Some(library_note(&two).as_str()),
            Some(
                "the library states run on other designs: needs the designs \"Large Texas \
                 Star\", \"For Fun\" of the design library"
            )
        );
    }

    #[test]
    fn a_pass_that_pressed_nothing_is_a_problem() {
        assert_eq!(
            pass_problem("start", 0, 0).as_deref(),
            Some("the pass over \"start\" found 0 control(s) and pressed 0")
        );
        assert_eq!(
            pass_problem("start", 5, 0).as_deref(),
            Some("the pass over \"start\" found 5 control(s) and pressed 0")
        );
        assert_eq!(pass_problem("start", 5, 1), None);
    }

    #[test]
    fn an_empty_pass_says_how_many_controls_a_dialog_covers() {
        assert_eq!(covered_note(0), "");
        assert_eq!(covered_note(3), " (3 control(s) are covered by a dialog)");
        let told = pass_problem("start", 0, 0).map(|problem| problem + &covered_note(3));
        assert_eq!(
            told.as_deref(),
            Some(
                "the pass over \"start\" found 0 control(s) and pressed 0 (3 control(s) are \
                 covered by a dialog)"
            )
        );
    }

    #[test]
    fn a_scope_that_did_not_come_is_named() {
        let component = Scope::Component("ShortcutOverlay");
        let popup = Scope::Popup("ImportDialog");
        let missing = "the state \"Import popup\" does not show ShortcutOverlay";
        let unopened =
            "the state \"Import popup\" opened no popup ImportDialog: no control was added";
        let cases = [
            (Scope::Window, false, 0, None),
            (component, true, 0, None),
            (component, false, 0, Some(missing)),
            (component, false, 1, Some(missing)),
            (popup, false, 1, None),
            (popup, false, 0, Some(unopened)),
            (popup, true, 0, Some(unopened)),
        ];
        for (scope, shown, added, expected) in cases {
            assert_eq!(
                scope.problem("Import popup", shown, added).as_deref(),
                expected,
                "{scope:?} {shown} {added}"
            );
        }
    }

    #[test]
    fn a_panic_is_told_with_its_text() {
        assert_eq!(panic_text(&"a"), "a");
        assert_eq!(panic_text(&String::from("b")), "b");
        assert_eq!(panic_text(&7_i32), "a panic without a text");
        assert_eq!(
            abort_sentence("s", &["[main] a".into(), "[w] b".into()], "p"),
            "s aborted: [main] a | [w] b"
        );
        assert_eq!(abort_sentence("s", &[], "p"), "s aborted: p");
    }
}
