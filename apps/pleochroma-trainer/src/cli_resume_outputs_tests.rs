use super::*;

const ROLES: [Role; 13] = [
    Role::Stats,
    Role::Weights,
    Role::Progress,
    Role::Evaluation,
    Role::Coverage,
    Role::Latest,
    Role::RunDirectory,
    Role::Numbered,
    Role::Best,
    Role::Database,
    Role::DatabaseJournal,
    Role::Corpus,
    Role::WarmStart,
];

fn shared_subject(role: Role, other: Role, parent: &Path) -> PathBuf {
    if role.family() {
        return parent.join("shared");
    }
    if role.tree() {
        return parent.join("root");
    }
    match other {
        Role::Numbered => parent.join("shared-iter0042.json"),
        Role::Best => parent.join("shared-best-validation-v3.0123456789abcdef.json"),
        Role::RunDirectory | Role::Corpus => parent.join("root").join("occupied"),
        _ => parent.join("shared"),
    }
}

#[test]
fn same_physical_subject_conflicts_for_every_reachable_writer_role_pair() {
    let dir = tempfile::tempdir().unwrap();
    let both_tree = dir.path().join("root");
    let nested = both_tree.join("nested");
    for (index, left) in ROLES.iter().enumerate() {
        for right in &ROLES[index..] {
            let base = if (left.tree() && right.family()) || (right.tree() && left.family()) {
                &both_tree
            } else {
                dir.path()
            };
            let left_path = if left.tree() && right.family() {
                both_tree.clone()
            } else {
                shared_subject(*left, *right, base)
            };
            let right_path = if right.tree() && left.family() {
                both_tree.clone()
            } else {
                shared_subject(*right, *left, base)
            };
            let a = empty(*left, &left_path);
            let b = empty(*right, &right_path);
            let disjoint_families = left.family() && right.family() && left != right;
            let collision = (left.writes() || right.writes()) && !disjoint_families;
            let result = a.overlaps(&b);
            assert_eq!(
                result.is_err(),
                collision,
                "{left:?} / {right:?}: {result:?}"
            );
            if let Err(error) = result {
                let reason = error.to_string();
                assert!(
                    reason.contains(&format!("{left:?}")) && reason.contains(&format!("{right:?}"))
                );
            }
        }
    }

    assert!(
        empty(Role::Numbered, &nested.join("candidate"))
            .overlaps(&empty(
                Role::Coverage,
                &nested.join("candidate-iter5.json").join("report.json")
            ))
            .is_err()
    );
    assert!(
        empty(Role::Latest, &nested.join("manifest"))
            .overlaps(&empty(
                Role::Stats,
                &nested.join("manifest").join("progress.json")
            ))
            .is_err()
    );
}

fn empty(role: Role, path: &Path) -> Claim {
    Claim {
        role,
        path: key(path),
        names: Vec::new(),
        ids: Vec::new(),
    }
}

#[cfg(unix)]
#[test]
fn symbolic_input_alias_conflicts_with_an_explicit_output() {
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("published.ckpt.json");
    let link = dir.path().join("read-only-model.json");
    fs::write(&original, b"model").unwrap();
    std::os::unix::fs::symlink(&original, &link).unwrap();
    let weights = Claim::new(Role::Weights, &original).unwrap();
    let warm = Claim::new(Role::WarmStart, &link).unwrap();
    let details = weights.overlaps(&warm).unwrap_err().to_string();
    assert!(details.contains("Weights") && details.contains("WarmStart"));
    assert_eq!(fs::read(original).unwrap(), b"model");
}

#[cfg(windows)]
#[test]
fn case_equivalent_absent_outputs_conflict() {
    let dir = tempfile::tempdir().unwrap();
    let a = empty(Role::Weights, &dir.path().join("run.ckpt.json"));
    let b = empty(Role::Stats, &dir.path().join("RUN.CKPT.JSON"));
    assert!(a.overlaps(&b).is_err());
}
