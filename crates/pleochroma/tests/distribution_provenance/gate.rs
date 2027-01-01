use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug)]
pub struct Node<'a> {
    pub(super) kind: &'a str,
    decision: &'a str,
    basis: &'a str,
    evidence: &'a str,
    reviewer: &'a str,
    notice: &'a str,
    pub(super) parents: Vec<&'a str>,
}

pub type Graph<'a> = BTreeMap<&'a str, Node<'a>>;

pub fn parse(text: &str) -> Graph<'_> {
    let mut graph = Graph::new();
    for line in text.lines().skip(1) {
        let [
            id,
            kind,
            decision,
            basis,
            evidence,
            reviewer,
            notice,
            parents,
        ]: [&str; 8] = line
            .split('\t')
            .collect::<Vec<_>>()
            .try_into()
            .expect("graph record width");
        let parents = parents
            .split(',')
            .filter(|parent| !parent.is_empty())
            .collect();
        let node = Node {
            kind,
            decision,
            basis,
            evidence,
            reviewer,
            notice,
            parents,
        };
        assert!(
            graph.insert(id, node).is_none(),
            "duplicate graph node {id}"
        );
    }
    graph
}

pub fn closure<'a>(graph: &Graph<'a>, roots: &[&'a str]) -> Result<BTreeSet<&'a str>, String> {
    fn visit<'a>(
        graph: &Graph<'a>,
        seen: &mut BTreeSet<&'a str>,
        active: &mut BTreeSet<&'a str>,
        id: &'a str,
    ) -> Result<(), String> {
        if seen.contains(id) {
            return Ok(());
        }
        let node = graph
            .get(id)
            .ok_or_else(|| format!("unclassified distribution input {id}"))?;
        check_node_shape(id, node)?;
        if !active.insert(id) {
            return Err(format!("cyclic distribution provenance at {id}"));
        }
        for parent in &node.parents {
            visit(graph, seen, active, parent)?;
        }
        assert!(active.remove(id));
        seen.insert(id);
        Ok(())
    }

    let mut seen = BTreeSet::new();
    let mut active = BTreeSet::new();
    for id in roots {
        visit(graph, &mut seen, &mut active, id)?;
    }
    Ok(seen)
}

pub fn verify_public(
    graph: &Graph<'_>,
    root: &str,
    contents: &[&str],
    notices: &str,
) -> Result<(), String> {
    let contents_set: BTreeSet<_> = contents.iter().copied().collect();
    if contents_set.len() != contents.len() {
        return Err("duplicate package content paths".into());
    }
    for id in contents {
        let node = graph
            .get(id)
            .ok_or_else(|| format!("unclassified distribution input {id}"))?;
        if node.kind == "private-source" {
            return Err(format!("private-source payload in the package: {id}"));
        }
    }

    let mut roots = vec![root];
    roots.extend(contents.iter().copied());
    let resolved = closure(graph, &roots)?;
    for id in resolved {
        let node = &graph[id];
        if root == "artifact:pleochroma-source"
            && node.kind == "embedded"
            && !contents_set.contains(id)
        {
            return Err(format!(
                "source package omits the required embedded input {id}"
            ));
        }
        check_public_node(id, node, notices)?;
    }
    Ok(())
}

fn check_node_shape(id: &str, node: &Node<'_>) -> Result<(), String> {
    if !matches!(
        node.kind,
        "original" | "private-source" | "embedded" | "generated" | "artifact"
    ) {
        return Err(format!(
            "unknown distribution node kind for {id}: {}",
            node.kind
        ));
    }
    if !matches!(node.decision, "held" | "approved" | "derived") || node.basis.trim().is_empty() {
        return Err(format!("invalid evidence or disposition for {id}"));
    }
    if node.kind == "original" {
        if !node.parents.is_empty() || node.decision == "derived" {
            return Err(format!(
                "original {id} requires an original-source decision"
            ));
        }
    } else if node.parents.is_empty() {
        return Err(format!("untraceable non-original distribution input {id}"));
    }
    Ok(())
}

fn check_public_node(id: &str, node: &Node<'_>, notices: &str) -> Result<(), String> {
    if node.decision == "held" {
        return Err(format!("unresolved distribution evidence for {id}"));
    }
    if node.decision == "approved"
        && (node.evidence.trim().is_empty()
            || node.reviewer.trim().is_empty()
            || node.notice.trim().is_empty())
    {
        return Err(format!("missing approval evidence or notice for {id}"));
    }
    for required in node.notice.split(" | ").filter(|notice| !notice.is_empty()) {
        if !notices.contains(required) {
            return Err(format!("missing attribution for {id}: {required}"));
        }
    }
    Ok(())
}
