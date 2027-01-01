//! The controls of the Remote Coordinator dialog.

use pleochroma_cut_test_support::app_source::{folded_tree, source, sources};
use pleochroma_rules::SlintTree;

use crate::hits;

/// The cross only opens the question; the question's answer is the one caller.
#[test]
fn only_the_question_removes_a_coordinator() {
    let mut callers = Vec::new();
    for file in sources("ui", "slint") {
        for hit in hits("remove-coordinator", &file, &["remove_remote()"]) {
            if !hit.text.starts_with("callback ") {
                callers.push(hit.path);
            }
        }
    }
    assert_eq!(callers.len(), 1, "{callers:?}");

    // The blocks that hold the call are nested, so the last one is the innermost.
    let tree = folded_tree(&source(&callers[0]));
    let innermost = (0..tree.blocks().len())
        .rfind(|&id| tree.text(id).contains("remove-remote()"))
        .expect("a block holds the call");
    assert!(
        tree.ancestors(innermost)
            .iter()
            .any(|&id| tree.blocks()[id].kind == "ConfirmActionDialog")
    );
}

/// The result of a connection test is shown by one component, which both places use.
#[test]
fn only_the_test_row_reads_the_connection_test() {
    let tree = SlintTree::new(&source("ui/components/remote_worker_dialog.slint"));
    let blocks = tree.blocks();
    let reads = |id: usize| {
        let asked = "RemoteWorkerModel.connection_test";
        tree.bindings(id)
            .iter()
            .any(|binding| binding.value.contains(asked))
            || tree.condition(id).is_some_and(|test| test.contains(asked))
    };
    let in_the_row = |id: usize| {
        std::iter::once(id)
            .chain(tree.ancestors(id))
            .any(|at| blocks[at].component.as_deref() == Some("ConnectionTestRow"))
    };
    let readers: Vec<_> = (0..blocks.len()).filter(|&id| reads(id)).collect();
    assert_ne!(readers, [] as [usize; 0]);
    assert!(readers.iter().all(|&id| in_the_row(id)), "{readers:?}");
    let uses = blocks
        .iter()
        .filter(|block| block.kind == "ConnectionTestRow")
        .count();
    assert_eq!(uses, 2);
}
