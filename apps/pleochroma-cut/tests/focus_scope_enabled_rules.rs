//! A `FocusScope` that turns disabled keeps the keyboard focus it has, and Slint still hands it
//! every key. So each key handler of a scope whose `enabled` can change has to look at it, or a
//! greyed-out control keeps answering Space, Return and the arrow keys.
//!
//! The rule reads the `.slint` sources of every front end and of the shared kit. A handler looks
//! at `enabled` when it names `self.enabled`, or the very expression the scope binds to it. A
//! component that inherits `FocusScope` can have `enabled` set by any user, so its own handler
//! has to look at it too, and may name `root.enabled`.

use pleochroma_cut_test_support::app_source::{folded_tree, holds_tokens, sources};
use pleochroma_rules::{SlintTree, SourceText, slint_heirs};

/// The `.slint` trees the rule covers, from this crate's folder.
const TREES: [&str; 5] = [
    "ui",
    "../pleochroma-web/ui",
    "../pleochroma-worker/ui",
    "../pleochroma-mobile-android/ui",
    "../../crates/pleochroma-ui-kit/ui",
];

/// The handlers that take keys.
const HANDLERS: [&str; 4] = [
    "key-pressed",
    "key-released",
    "capture-key-pressed",
    "capture-key-released",
];

/// What the rule found in one set of sources.
#[derive(Default)]
struct Verdict {
    /// Each key handler of a scope whose `enabled` can change, as `file:line handler`.
    judged: Vec<String>,
    /// Those that do not look at it.
    deaf: Vec<String>,
}

/// Judges the handlers of the scope `id`.
fn judge_scope(path: &str, tree: &SlintTree, id: usize, verdict: &mut Verdict) {
    let declares = tree.blocks()[id].component.is_some();
    let bound = tree
        .bindings(id)
        .into_iter()
        .find(|binding| binding.name == "enabled");
    let can_change = declares
        || bound.as_ref().is_some_and(|binding| {
            binding.two_way || (binding.value != "true" && binding.value != "false")
        });
    if !can_change {
        return;
    }
    for child in tree.descendants(id) {
        let handler = &tree.blocks()[child];
        if handler.parent != Some(id)
            || !handler.handler
            || !HANDLERS.contains(&handler.name.as_str())
        {
            continue;
        }
        let text = tree.text(child);
        let looks = holds_tokens(text, "self.enabled")
            || bound
                .as_ref()
                .is_some_and(|binding| holds_tokens(text, &binding.value))
            || (declares && holds_tokens(text, "root.enabled"));
        let entry = format!("{path}:{} {}", handler.line, handler.name);
        if !looks {
            verdict.deaf.push(entry.clone());
        }
        verdict.judged.push(entry);
    }
}

fn judge(sources: &[SourceText]) -> Verdict {
    let trees: Vec<SlintTree> = sources.iter().map(folded_tree).collect();
    let scopes = slint_heirs(&trees, "FocusScope");
    let mut verdict = Verdict::default();
    for (source, tree) in sources.iter().zip(&trees) {
        for (id, block) in tree.blocks().iter().enumerate() {
            if scopes.contains(&block.kind) {
                judge_scope(source.path(), tree, id, &mut verdict);
            }
        }
    }
    verdict
}

/// Fails when a key handler of any front end or of the kit ignores that its scope is disabled.
#[test]
fn every_key_handler_of_a_scope_that_can_be_disabled_looks_at_it() {
    let all: Vec<SourceText> = TREES
        .iter()
        .flat_map(|tree| sources(tree, "slint"))
        .collect();
    let verdict = judge(&all);
    for start in [
        "ui/",
        "../pleochroma-web/ui/",
        "../../crates/pleochroma-ui-kit/ui/components/kit/press.slint",
    ] {
        assert!(
            verdict.judged.iter().any(|entry| entry.starts_with(start)),
            "no key handler was judged under {start}"
        );
    }
    assert_eq!(
        verdict.deaf,
        [] as [String; 0],
        "name `self.enabled` in the handler"
    );
}

/// The rule's own failing samples: a handler that ignores `enabled`, one that only mentions it
/// in a comment or in a string, and an inheriting component.
#[test]
fn a_handler_that_ignores_enabled_is_found() {
    let ignores = inside_a(
        "FocusScope { enabled: root.live; key-pressed(event) => { root.go(); accept } }",
    );
    let comment = inside_a(
        "s := FocusScope { enabled: root.live; key-pressed(event) => {\n\
         // self.enabled\ndebug(\"self.enabled {\");\naccept } }",
    );
    let inherited =
        "component Scope inherits FocusScope {\n    key-pressed(event) => { accept }\n}".to_owned();
    let over_two_lines = inside_a(
        "FocusScope { enabled: root.live\n&& root.shown; key-pressed(event) => { \
         if root.live { accept } else { reject } } }",
    );
    let longer_name = inside_a(
        "FocusScope { enabled: root.live; key-pressed(event) => { \
         if root.live_mode { accept } else { reject } } }",
    );
    let two_way =
        inside_a("FocusScope { enabled <=> root.live; key-pressed(event) => { accept } }");
    let second_handler = inside_a(
        "FocusScope { enabled: root.live; key-pressed(event) => { \
         if self.enabled { accept } else { reject } } \
         capture-key-pressed(event) => { accept } }",
    );
    for (sample, judged) in [
        (&ignores, 1),
        (&comment, 1),
        (&inherited, 1),
        (&over_two_lines, 1),
        (&longer_name, 1),
        (&two_way, 1),
        (&second_handler, 2),
    ] {
        let verdict = verdict_of(sample);
        assert_eq!(verdict.judged.len(), judged, "{sample}");
        assert_eq!(verdict.deaf.len(), 1, "{sample}");
    }
    assert!(verdict_of(&second_handler).deaf[0].ends_with("capture-key-pressed"));
}

fn inside_a(body: &str) -> String {
    format!("component A inherits Rectangle {{\n{body}\n}}")
}

fn verdict_of(sample: &str) -> Verdict {
    judge(&[SourceText::new("a.slint", sample).unwrap_or_else(|| panic!("read sample"))])
}

/// The passing controls: a guard by `self.enabled` or by the bound expression, a constant or
/// absent `enabled`, and an `enabled` that belongs to a child.
#[test]
fn a_handler_that_looks_at_enabled_and_a_scope_that_cannot_change_pass() {
    let guarded = inside_a(
        "FocusScope { enabled: root.live && root.shown; key-pressed(event) => { \
         if !self.enabled { return reject; } accept } }\n\
         FocusScope { enabled: root.live; key-pressed(event) => { \
         if root.live { accept } else { reject } } }",
    );
    let fixed = inside_a(
        "FocusScope { enabled: true; key-pressed(event) => { accept } }\n\
         FocusScope { key-pressed(event) => { accept } TouchArea { enabled: root.live; } }",
    );
    let folded_names = inside_a(
        "FocusScope { enabled: root.a_b; key-pressed(event) => { \
         if root.a-b { accept } else { reject } } }",
    );
    let over_two_lines = inside_a(
        "FocusScope { enabled: root.live\n&& root.shown; key-pressed(event) => { \
         if root.live && root.shown { accept } else { reject } } }",
    );
    let by_root = "component S inherits FocusScope { key-pressed(event) => { \
                   if !root.enabled { return reject; } accept } }"
        .to_owned();
    let used = "component S inherits FocusScope { }\ncomponent T inherits Rectangle { \
                S { enabled: root.on; key-released(event) => { \
                if self.enabled { accept } else { reject } } } }"
        .to_owned();
    let off = inside_a("FocusScope { enabled: false; key-pressed(event) => { accept } }");
    for (sample, judged) in [
        (guarded, 2),
        (fixed, 0),
        (folded_names, 1),
        (over_two_lines, 1),
        (by_root, 1),
        (used, 1),
        (off, 0),
    ] {
        let verdict = verdict_of(&sample);
        assert_eq!(verdict.judged.len(), judged, "{sample}");
        assert_eq!(verdict.deaf, [] as [String; 0], "{sample}");
    }
}
