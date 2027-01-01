//! A batch works on the local library, so every menu entry and button that starts one for library
//! rows is switched off while a remote library is shown.

use pleochroma_cut_test_support::app_source::sources;
use pleochroma_rules::{SlintTree, SourceText};

/// The callbacks that start a batch for library rows.
const CALLS: [&str; 3] = [
    "LibraryModel.generate_previews_for_entry(",
    "LibraryModel.compute_tilt_curves_for_entry(",
    "LibraryModel.compute_missing_tilt_curves(",
];

/// The gate an entry's `enabled` binding reads.
const GATE: &str = "RemoteWorkerModel.library_is_remote";

/// What the entries of one file do: the calls found, and the lines of those without the gate.
#[derive(Default)]
struct Found {
    calls: Vec<&'static str>,
    ungated: Vec<usize>,
}

/// Looks at the innermost handler blocks of `source` that make one of the calls.
fn entries(source: &SourceText) -> Found {
    let tree = SlintTree::new(source);
    let blocks = tree.blocks();
    let mut found = Found::default();
    for (id, block) in blocks.iter().enumerate().filter(|(_, block)| block.handler) {
        let inner_handler_calls = |call: &str| {
            tree.descendants(id)
                .into_iter()
                .any(|child| blocks[child].handler && tree.text(child).contains(call))
        };
        for call in CALLS {
            if !tree.text(id).contains(call) || inner_handler_calls(call) {
                continue;
            }
            found.calls.push(call);
            let element = tree
                .ancestors(id)
                .into_iter()
                .find(|&outer| !blocks[outer].kind.is_empty() && !blocks[outer].handler);
            let gated = element.is_some_and(|element| {
                tree.bindings(element)
                    .iter()
                    .any(|binding| binding.name == "enabled" && binding.value.contains(GATE))
            });
            if !gated {
                found.ungated.push(block.line);
            }
        }
    }
    found
}

#[test]
fn every_batch_entry_is_off_while_a_remote_library_is_shown() {
    for (binding, ungated) in [("enabled: !RemoteWorkerModel.library_is_remote;", 0), ("", 1)] {
        let text = format!(
            "component A {{ MenuItem {{\n{binding}\n\
             activated => {{ LibraryModel.generate_previews_for_entry(1); }}\n}} }}"
        );
        let sample = SourceText::new("sample.slint", &text).expect("a Slint sample");
        let found = entries(&sample);
        assert_eq!(found.calls.len(), 1, "{binding}");
        assert_eq!(found.ungated.len(), ungated, "{binding}");
    }

    let mut calls = Vec::new();
    let mut ungated = Vec::new();
    for file in sources("ui", "slint") {
        let found = entries(&file);
        calls.extend(found.calls);
        ungated.extend(
            found
                .ungated
                .into_iter()
                .map(|line| format!("{}:{line}", file.path())),
        );
    }
    assert!(ungated.is_empty(), "{ungated:?}");
    for call in CALLS {
        assert!(calls.contains(&call), "no entry makes the call {call}");
    }
}
