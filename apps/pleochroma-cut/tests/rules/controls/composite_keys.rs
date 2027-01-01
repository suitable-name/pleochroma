//! Evidence that a clicked Slint row is controlled by another component's keyboard scope.

use pleochroma_cut_test_support::app_source::{folded_tree, source};
use pleochroma_rules::{SlintTree, SourceText, Syntax};

mod routes;

pub(super) struct Area {
    pub path: &'static str,
    pub component: &'static str,
    /// The parser's normalized id. An unnamed area still needs a unique exact handler.
    pub name: &'static str,
    pub enabled: Option<&'static str>,
    pub click: &'static str,
}

pub(super) struct Contract {
    pub area: Area,
    pub slint: &'static [SlintProof],
    pub rust: &'static [RustProof],
}

pub(super) struct SlintProof {
    pub path: &'static str,
    pub component: &'static str,
    pub node: Node,
    pub facts: &'static [&'static str],
}

pub(super) struct RustProof {
    pub path: &'static str,
    pub function: &'static str,
    pub facts: &'static [&'static str],
}

pub(super) enum Node {
    Component,
    Named(&'static str, &'static str),
    /// A persistent named child next to a repeater, never a repeated row's own focus stop.
    Direct(&'static str, &'static str, &'static str),
    /// A named focus scope's direct key handler, not a nested widget's handler.
    Keys(&'static str),
    /// The repeated control, the source model, and the focus scope that owns it if named.
    Row(&'static str, &'static str, &'static str),
    /// One actual control, potentially a non-repeated sibling of a list.
    Child(&'static str, &'static str),
}

/// Uses the scanner's Slint identifier spelling and keeps whole literal tokens. Literal
/// whitespace and Rust identifiers are significant to a proof.
fn proof_tokens(path: &str, text: &str) -> Vec<(String, bool)> {
    let source = SourceText::new(path, text).expect("a proof uses the source language");
    let slint = source.syntax() == Syntax::Slint;
    let mut literals = source.string_spans().iter().peekable();
    let code = source.code();
    let folded = source.folded();
    let mut chars = source
        .text()
        .char_indices()
        .zip(folded.chars())
        .zip(code.chars())
        .map(|(((at, _), shown), code)| (at, shown, code))
        .peekable();
    let mut tokens = Vec::new();
    while let Some((at, shown, code)) = chars.next() {
        if let Some(span) = literals.next_if(|span| span.start == at) {
            let mut literal = String::from(shown);
            while let Some((_, next, _)) = chars.next_if(|(at, _, _)| *at < span.end) {
                literal.push(next);
            }
            while literals.next_if(|nested| nested.start < span.end).is_some() {}
            tokens.push((literal, false));
        } else if !shown.is_whitespace() {
            let is_code = !code.is_whitespace();
            let mut token = String::from(shown);
            if is_code && (shown.is_alphanumeric() || shown == '_') {
                let allows_hyphen = slint && (shown.is_alphabetic() || shown == '_');
                while let Some((_, next, _)) = chars.next_if(|&(_, next, syntax)| {
                    !syntax.is_whitespace()
                        && (next.is_alphanumeric() || next == '_' || (allows_hyphen && next == '-'))
                }) {
                    token.push(next);
                }
            }
            tokens.push((token, is_code));
        }
    }
    tokens
}

fn facts_hold(path: &str, body: &str, facts: &[&str]) -> bool {
    let observed = proof_tokens(path, body);
    facts.iter().all(|fact| {
        let expected = proof_tokens(path, fact);
        !expected.is_empty()
            && observed
                .windows(expected.len())
                .any(|part| part == expected)
    })
}

fn only(mut matching: impl Iterator<Item = usize>) -> Option<usize> {
    let first = matching.next()?;
    matching.next().is_none().then_some(first)
}

fn component(tree: &SlintTree, name: &str) -> Option<usize> {
    only(
        tree.blocks()
            .iter()
            .enumerate()
            .filter_map(|(id, block)| (block.component.as_deref() == Some(name)).then_some(id)),
    )
}

fn child_handler(tree: &SlintTree, parent: usize, name: &str) -> Option<usize> {
    only(tree.descendants(parent).into_iter().filter(|&id| {
        let block = &tree.blocks()[id];
        block.parent == Some(parent) && block.handler && block.name == name
    }))
}

fn enabled_matches(tree: &SlintTree, id: usize, area: &Area) -> bool {
    let mut bindings = tree
        .bindings(id)
        .into_iter()
        .filter(|binding| binding.name == "enabled");
    match (bindings.next(), area.enabled) {
        (None, None) => true,
        (Some(binding), Some(expected)) => {
            bindings.next().is_none()
                && proof_tokens(area.path, &binding.value) == proof_tokens(area.path, expected)
        }
        _ => false,
    }
}

fn matched_area(tree: &SlintTree, area: &Area) -> Option<usize> {
    let root = component(tree, area.component)?;
    only(tree.descendants(root).into_iter().filter(|&id| {
        let block = &tree.blocks()[id];
        block.kind == "TouchArea"
            && block.name == area.name
            && tree.condition(id).is_none()
            && enabled_matches(tree, id, area)
            && child_handler(tree, id, "clicked").is_some_and(|handler| {
                proof_tokens(area.path, tree.text(handler)) == proof_tokens(area.path, area.click)
            })
    }))
}

fn inside(tree: &SlintTree, id: usize, scope: &str) -> bool {
    scope.is_empty()
        || tree.ancestors(id).into_iter().any(|parent| {
            let block = &tree.blocks()[parent];
            block.kind == "FocusScope" && block.name == scope
        })
}

fn proof_node(tree: &SlintTree, root: usize, path: &str, node: &Node) -> Option<usize> {
    let named = |kind, name| {
        only(tree.descendants(root).into_iter().filter(|&id| {
            let block = &tree.blocks()[id];
            block.kind == kind && block.name == name
        }))
    };
    match *node {
        Node::Component => Some(root),
        Node::Named(kind, name) => named(kind, name),
        Node::Direct(parent, kind, name) => {
            let outer = named("Rectangle", parent)?;
            let child = named(kind, name)?;
            (tree.blocks()[child].parent == Some(outer)).then_some(child)
        }
        Node::Keys(scope) => child_handler(tree, named("FocusScope", scope)?, "key-pressed"),
        Node::Row(kind, model, scope) => only(tree.descendants(root).into_iter().filter(|&id| {
            tree.blocks()[id].kind == kind
                && inside(tree, id, scope)
                && tree
                    .repeated_model(id)
                    .is_some_and(|found| proof_tokens(path, &found) == proof_tokens(path, model))
        })),
        Node::Child(kind, scope) => only(tree.descendants(root).into_iter().filter(|&id| {
            tree.blocks()[id].kind == kind
                && inside(tree, id, scope)
                && tree.repeated_model(id).is_none()
        })),
    }
}

fn slint_holds(proof: &SlintProof, fetch: &impl Fn(&str) -> SourceText) -> bool {
    let tree = folded_tree(&fetch(proof.path));
    component(&tree, proof.component)
        .and_then(|root| proof_node(&tree, root, proof.path, &proof.node))
        .is_some_and(|node| facts_hold(proof.path, tree.text(node), proof.facts))
}

fn rust_holds(proof: &RustProof, fetch: &impl Fn(&str) -> SourceText) -> bool {
    crate::settle::spoken_body(&fetch(proof.path), proof.function)
        .is_some_and(|body| facts_hold(proof.path, &body, proof.facts))
}

fn route_holds(contract: &Contract, fetch: &impl Fn(&str) -> SourceText) -> bool {
    contract.slint.iter().all(|proof| slint_holds(proof, fetch))
        && contract.rust.iter().all(|proof| rust_holds(proof, fetch))
}

/// Returns true for one actual matched touch area. Call before deduplicating breaches by
/// component, so that another touched area cannot inherit the row's proof.
pub(super) fn forwarded(tree: &SlintTree, path: &str, name: &str, line: usize) -> bool {
    routes::CONTRACTS.iter().any(|contract| {
        let area = &contract.area;
        area.path == path
            && area.component == name
            && matched_area(tree, area).is_some_and(|id| tree.blocks()[id].line == line)
            && pleochroma_rules::mouse_only(tree)
                .iter()
                .filter(|hit| hit.component == name && hit.line == line)
                .count()
                == 1
            && route_holds(contract, &source)
    })
}

#[test]
fn the_composite_contracts_each_still_prove_a_real_touch_area() {
    for contract in routes::CONTRACTS {
        let file = source(contract.area.path);
        let tree = folded_tree(&file);
        let hits = pleochroma_rules::mouse_only(&tree);
        let id = matched_area(&tree, &contract.area).unwrap_or_else(|| {
            panic!(
                "{} lost its exact area in {}",
                contract.area.component,
                file.path()
            )
        });
        let block = &tree.blocks()[id];
        assert!(
            hits.iter()
                .any(|hit| hit.line == block.line && hit.component == contract.area.component),
            "{}: a composite contract is stale",
            file.path()
        );
        for proof in contract.slint {
            assert!(
                slint_holds(proof, &source),
                "{}: {}",
                proof.path,
                proof.component
            );
        }
        for proof in contract.rust {
            assert!(
                rust_holds(proof, &source),
                "{}: {}",
                proof.path,
                proof.function
            );
        }
        assert!(
            forwarded(&tree, file.path(), contract.area.component, block.line),
            "{}: the folded scanner did not recognize {}",
            file.path(),
            contract.area.component
        );
    }
}

#[test]
fn changing_dispatch_or_losing_the_keyboard_path_invalidates_the_composite_proof() {
    let contract = routes::CONTRACTS
        .iter()
        .find(|item| item.area.component == "HistoryRowView")
        .expect("the history contract");
    let file = source(contract.area.path);
    assert!(route_holds(contract, &source));
    for (old, new) in [
        ("root.go_to(entry.position);", "root.go_to(0);"),
        (
            "root.go_to(root.effective_cursor);",
            "root.move_cursor(root.effective_cursor);",
        ),
        (
            "root.move_cursor(0);",
            "root.move_cursor(HistoryModel.step_count);",
        ),
        (
            "if root.usable {\n            HistoryModel.jump(position);",
            "if true {\n            HistoryModel.jump(position);",
        ),
    ] {
        let edited = file.text().replacen(old, new, 1);
        assert_ne!(edited, file.text());
        let mutated = |path: &str| {
            if path == contract.area.path {
                SourceText::new(path, &edited).expect("a Slint sample")
            } else {
                source(path)
            }
        };
        assert!(!route_holds(contract, &mutated), "{old}");
    }
}

#[test]
fn the_folded_path_card_requires_its_exact_guard_and_click() {
    const GUARD: &str = "card_touch := TouchArea {\n        enabled: ";
    let contract = routes::CONTRACTS
        .iter()
        .find(|item| item.area.component == "PathCard")
        .expect("the Paths gallery card contract");
    let file = source(contract.area.path);
    let tree = folded_tree(&file);
    let area = matched_area(&tree, &contract.area).expect("the card's touch area");
    assert!(!forwarded(
        &tree,
        "elsewhere.slint",
        "PathCard",
        tree.blocks()[area].line
    ));

    let original_guard = format!("{GUARD}!root.is_base;");
    for (before, after) in [
        (original_guard.as_str(), format!("{GUARD}root.is_base;")),
        (original_guard.as_str(), format!("{GUARD}!root.is - base;")),
        ("root.focus_selection();", "root.clicked();".to_owned()),
    ] {
        let edited = file.text().replacen(before, &after, 1);
        assert_ne!(edited, file.text());
        let sample = SourceText::new(file.path(), &edited).expect("a Slint sample");
        let folded = folded_tree(&sample);
        let hit = pleochroma_rules::mouse_only(&folded)
            .into_iter()
            .find(|hit| hit.component == contract.area.component)
            .expect("the card still has a touch hit");
        assert!(
            !forwarded(&folded, file.path(), &hit.component, hit.line),
            "{after}"
        );
    }
}

#[test]
fn literal_text_and_different_rust_identifiers_cannot_prove_dispatch() {
    let statement = r#"if root.identity != "" { root.pick(); }"#;
    assert!(facts_hold("sample.slint", statement, &[statement]));
    assert!(!facts_hold(
        "sample.slint",
        r#"if root.identity != "other" { root.pick(); }"#,
        &[statement]
    ));
    assert!(!facts_hold(
        "sample.slint",
        r#"text: "root.pick();";"#,
        &["root.pick();"]
    ));
    assert!(!facts_hold(
        "sample.rs",
        "state.read_only();",
        &["state.read-only();"]
    ));
    assert!(facts_hold(
        "sample.slint",
        "root.pick-row();",
        &["root.pick_row();"]
    ));
    assert!(!facts_hold(
        "sample.slint",
        "root.pick - row();",
        &["root.pick_row();"]
    ));
    assert!(!facts_hold(
        "sample.slint",
        r#"text: "tier_key";"#,
        &[r#"text: "tier-key";"#]
    ));
    assert!(!facts_hold(
        "sample.slint",
        r#"text: "tier  key";"#,
        &[r#"text: "tier key";"#]
    ));
}

#[test]
fn a_second_clicked_area_in_the_same_component_keeps_its_breach() {
    let contract = routes::CONTRACTS
        .iter()
        .find(|item| item.area.component == "HistoryRowView")
        .expect("the history contract");
    let file = source(contract.area.path);
    let edited = file.text().replacen(
        "touch := TouchArea {",
        "other := TouchArea { clicked => { root.chosen(); } }\n        touch := TouchArea {",
        1,
    );
    let sample = SourceText::new(file.path(), &edited).expect("a Slint sample");
    let tree = folded_tree(&sample);
    let hits: Vec<_> = pleochroma_rules::mouse_only(&tree)
        .into_iter()
        .filter(|hit| hit.component == contract.area.component)
        .collect();
    assert_eq!(hits.len(), 2);
    assert_eq!(
        hits.iter()
            .filter(|hit| forwarded(&tree, file.path(), &hit.component, hit.line))
            .count(),
        1
    );

    let same_line = file.text().replacen(
        "touch := TouchArea {",
        "other := TouchArea { clicked => { root.save_variant(); } } touch := TouchArea {",
        1,
    );
    let sample = SourceText::new(file.path(), &same_line).expect("a Slint sample");
    let tree = folded_tree(&sample);
    let hits: Vec<_> = pleochroma_rules::mouse_only(&tree)
        .into_iter()
        .filter(|hit| hit.component == contract.area.component)
        .collect();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].line, hits[1].line);
    assert!(
        hits.iter()
            .all(|hit| !forwarded(&tree, file.path(), &hit.component, hit.line))
    );
}
