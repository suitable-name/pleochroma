use super::matches_config_identity;

#[test]
fn legacy_budget_migration_keeps_all_other_config_checks() {
    let current = "RunConfig { label_capacity: 50000, label_memory_mib: 512, explore_std: 0.3 }";
    let legacy = "RunConfig { label_capacity: 50000, explore_std: 0.3 }";
    assert!(matches_config_identity(legacy, current, 512));
    assert!(!matches_config_identity(legacy, current, 4096));
    assert!(!matches_config_identity(
        &legacy.replace("50000", "50001"),
        current,
        512
    ));
    assert!(!matches_config_identity(
        &current.replace("512", "513"),
        current,
        512
    ));
}
