//! A text field of the web app that claims the keyboard from the global shortcuts must also
//! answer the claim's probe.
//!
//! A field that is removed from the window while it has the keyboard (an `if`, a `for`, a
//! closed popup) never runs its `changed has-focus`, so its claim would stay and the shortcuts
//! would stay silent. No condition can be listed reliably, so every claiming field answers a
//! probe, only while it has the keyboard, and the window releases a claim nobody answers for.
//! These tests read the folded trees of the web app's UI. The desktop app has no claims: it
//! asks the Slint runtime what holds the keyboard.

use pleochroma_cut_test_support::app_source::{folded_tree, source, sources};
use pleochroma_rules::{SlintTree, SourceText, flat};

/// The call a field reports its focus with.
const REPORT: &str = "AppModel.report-text-focus(";
/// The property a field watches.
const PROBE: &str = "AppModel.focus-probe";
/// The call that answers the probe.
const ANSWER: &str = "AppModel.answer-text-focus();";
/// The flag that holds the claim.
const FLAG: &str = "AppModel.text-focus";

/// One call of [`REPORT`] that claims: its line, the handler it stands in and the field it
/// speaks for.
struct Claim {
    line: usize,
    handler: usize,
    field: Option<usize>,
}

/// The outermost block around `id`, or `id` itself.
fn component_of(tree: &SlintTree, id: usize) -> usize {
    tree.ancestors(id).last().copied().unwrap_or(id)
}

/// The block called `name`, in the component of `handler` where there is one.
fn named(tree: &SlintTree, handler: usize, name: &str) -> Option<usize> {
    let blocks = tree.blocks();
    let home = component_of(tree, handler);
    let called = |id: &usize| blocks[*id].name == name;
    (0..blocks.len())
        .filter(called)
        .find(|&id| component_of(tree, id) == home)
        .or_else(|| (0..blocks.len()).find(called))
}

fn claims(tree: &SlintTree) -> Vec<Claim> {
    let mut found = Vec::new();
    for (handler, block) in tree.blocks().iter().enumerate() {
        if !block.handler {
            continue;
        }
        for (at, _) in tree.text(handler).match_indices(REPORT) {
            let rest = &tree.text(handler)[at + REPORT.len()..];
            let argument = rest.split(')').next().unwrap_or_default().trim();
            if argument == "false" {
                continue;
            }
            let field = if argument == "self.has-focus" {
                block.parent
            } else {
                argument
                    .strip_suffix(".has-focus")
                    .and_then(|name| named(tree, handler, name))
            };
            found.push(Claim { line: block.line, handler, field });
        }
    }
    found
}

/// Whether `field` watches the probe and its handler for it answers.
fn answers(tree: &SlintTree, field: usize) -> bool {
    tree.bindings(field)
        .iter()
        .filter(|binding| binding.value == PROBE)
        .any(|binding| {
            let changed = format!("changed {}", binding.name);
            tree.descendants(field).iter().any(|&child| {
                let block = &tree.blocks()[child];
                block.parent == Some(field)
                    && block.handler
                    && block.name == changed
                    && flat(tree.text(child)).contains(ANSWER)
            })
        })
}

/// How many answers in `text` stand in `if self.has-focus { .. }` or `if <name>.has-focus`.
fn guarded(text: &str) -> usize {
    let guard = format!("has-focus {{ {ANSWER} }}");
    text.match_indices(&guard)
        .filter(|&(at, _)| {
            text[..at].strip_suffix('.').is_some_and(|before| {
                before
                    .trim_end_matches(|ch: char| ch.is_alphanumeric() || matches!(ch, '-' | '_'))
                    .ends_with("if ")
            })
        })
        .count()
}

/// What is wrong with the claims of one file, as line and reason.
fn problems(tree: &SlintTree) -> Vec<(usize, &'static str)> {
    let mut found = Vec::new();
    for claim in claims(tree) {
        match claim.field {
            None => found.push((claim.line, "reports a focus this rule cannot follow")),
            Some(field) if !answers(tree, field) => {
                found.push((claim.line, "claims and never answers"));
            }
            Some(_) => {}
        }
    }
    for (handler, block) in tree.blocks().iter().enumerate() {
        if !block.handler {
            continue;
        }
        let text = flat(tree.text(handler));
        if text.matches(ANSWER).count() > guarded(&text) {
            found.push((block.line, "answers without looking at the focus"));
        }
    }
    found
}

/// The lines of the `init` handlers that give a claiming field the focus and do not report it:
/// that focus runs no `changed has-focus`.
fn silent_at_creation(tree: &SlintTree) -> Vec<usize> {
    let claimed = claims(tree);
    let blocks = tree.blocks();
    let claims_itself = |field: usize| {
        claimed
            .iter()
            .any(|claim| claim.field == Some(field) && blocks[claim.handler].parent == Some(field))
    };
    let mut lines = Vec::new();
    for (handler, block) in blocks.iter().enumerate() {
        let text = tree.text(handler);
        if !block.handler || block.name != "init" || text.contains(REPORT) {
            continue;
        }
        let silent = text.match_indices(".focus();").any(|(at, _)| {
            let target = text[..at]
                .rsplit(|ch: char| !(ch.is_alphanumeric() || matches!(ch, '-' | '_')))
                .next()
                .unwrap_or_default();
            let field = if target == "self" {
                block.parent
            } else {
                named(tree, handler, target)
            };
            field.is_some_and(claims_itself)
        });
        if silent {
            lines.push(block.line);
        }
    }
    lines
}

/// Whether `line` writes a claim by hand, which only the model may do.
fn writes_the_claim(line: &str) -> bool {
    line.match_indices(FLAG).any(|(at, _)| {
        line[at + FLAG.len()..]
            .trim_start()
            .strip_prefix('=')
            .is_some_and(|value| {
                !value.starts_with('=') && !value.trim_start().starts_with("false")
            })
    })
}

#[test]
fn every_claiming_field_of_the_web_app_answers_the_probe() {
    let mut read = 0;
    let mut wrong = Vec::new();
    for file in sources("../pleochroma-web/ui", "slint") {
        let path = file.path();
        if path.ends_with("models/app_model.slint") {
            continue;
        }
        let tree = folded_tree(&file);
        read += claims(&tree).len();
        for (line, reason) in problems(&tree) {
            wrong.push(format!("{path}:{line} {reason}"));
        }
        for line in silent_at_creation(&tree) {
            wrong.push(format!("{path}:{line} takes the focus unreported"));
        }
        for (number, line) in file.folded().lines().enumerate() {
            if writes_the_claim(line) {
                wrong.push(format!("{path}:{} writes the claim itself", number + 1));
            }
        }
    }
    assert!(read > 30, "only {read} claims were read");
    assert_eq!(wrong, [] as [String; 0]);
    let window = source("../pleochroma-web/ui/app.slint").code();
    assert!(
        window.contains("AppModel.check-text-focus()"),
        "app.slint checks no claim"
    );
}

const PROBE_LINE: &str = "property <int> claim-probe: AppModel.focus-probe;";
const GUARDED: &str =
    "changed claim-probe => { if self.has-focus { AppModel.answer-text-focus(); } }";
const CLAIM: &str = "changed has-focus => { AppModel.report-text-focus(self.has-focus); }";

fn sample_tree(text: &str) -> SlintTree {
    folded_tree(&SourceText::new("a.slint", text).unwrap_or_else(|| panic!("read sample")))
}

fn problems_of(body: &str) -> Vec<(usize, &'static str)> {
    problems(&sample_tree(&format!(
        "component A inherits Rectangle {{\n{body}\n}}"
    )))
}

/// The rule itself: every way to claim without a guarded answer.
#[test]
fn a_field_that_claims_without_answering_is_found() {
    const NEVER: &str = "claims and never answers";
    let answering = format!("LineEdit {{\n{PROBE_LINE}\n{GUARDED}\n{CLAIM}\n}}");
    let silent = format!("LineEdit {{\n{CLAIM}\n}}");
    let commented = answering.replace(
        "{ if self.has-focus { AppModel.answer-text-focus(); } }",
        "{ /* if self.has-focus { AppModel.answer-text-focus(); } */ }",
    );
    let unguarded = answering.replace(
        GUARDED,
        "changed claim-probe => { AppModel.answer-text-focus(); }",
    );
    let after_a_url = format!("Text {{ text: \"https://a.b\"; }} LineEdit {{ {CLAIM} }}");
    let underscores = silent.replace("report-text-focus", "report_text_focus");
    let neighbor = format!("{answering}\n{silent}");
    let released = "LineEdit { accepted => { AppModel.report-text-focus(false); } }";
    let forwarded =
        "Form { focus-changed(focused) => { AppModel.report-text-focus(focused); } }";
    let form = format!(
        "init => {{ edit.focus(); AppModel.report-text-focus(edit.has-focus); }}\n\
         edit := LineEdit {{\n{PROBE_LINE}\n{GUARDED}\n{CLAIM}\n}}"
    );
    let at_creation = answering.replace(
        CLAIM,
        &format!(
            "{CLAIM}\ninit => {{ self.focus(); AppModel.report-text-focus(self.has-focus); \
             if self.has-focus {{ AppModel.answer-text-focus(); }} }}"
        ),
    );
    for body in [answering.as_str(), released, &form, &at_creation] {
        assert_eq!(problems_of(body), [] as [(usize, &str); 0], "{body}");
    }
    for (body, line) in [(&silent, 3), (&commented, 5), (&after_a_url, 2), (&underscores, 3)] {
        assert_eq!(problems_of(body), [(line, NEVER)], "{body}");
    }
    assert_eq!(
        problems_of(&unguarded),
        [(4, "answers without looking at the focus")]
    );
    assert_eq!(problems_of(&neighbor), [(8, NEVER)]);
    assert_eq!(
        problems_of(forwarded),
        [(2, "reports a focus this rule cannot follow")]
    );
}

/// A field focused while it is created reports that focus, whether its own `init` or the one
/// of the element around it takes it.
#[test]
fn a_claiming_field_focused_at_creation_unreported_is_found() {
    let quiet = format!("LineEdit {{\ninit => {{ self.focus(); }}\n{CLAIM}\n}}\n");
    let reported = quiet.replace(
        "self.focus(); }",
        "self.focus(); AppModel.report-text-focus(self.has-focus); }",
    );
    let around =
        format!("Row {{\ninit => {{ name.focus(); }}\nname := LineEdit {{\n{CLAIM}\n}}\n}}\n");
    // The control: a key scope that takes the focus around a claiming field claims nothing.
    let scope =
        format!("FocusScope {{\ninit => {{ self.focus(); }}\nLineEdit {{\n{CLAIM}\n}}\n}}\n");
    let unknown = around.replace("name.focus()", "other.focus()");
    for (sample, lines) in [
        (quiet, &[2][..]),
        (reported, &[]),
        (around, &[2]),
        (scope, &[]),
        (unknown, &[]),
    ] {
        assert_eq!(silent_at_creation(&sample_tree(&sample)), lines, "{sample}");
    }
}

#[test]
fn the_claim_itself_is_written_by_no_field() {
    for (text, writes) in [
        ("AppModel.text-focus = true;", true),
        ("AppModel.text_focus = self.has-focus;", true),
        ("AppModel.text-focus = false;", false),
        ("if AppModel.text-focus == true { }", false),
    ] {
        let folded = SourceText::new("a.slint", text)
            .unwrap_or_else(|| panic!("read sample"))
            .folded();
        assert_eq!(writes_the_claim(&folded), writes, "{text}");
    }
}
