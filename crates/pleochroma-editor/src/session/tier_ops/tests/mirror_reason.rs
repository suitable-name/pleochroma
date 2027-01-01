//! Why a tier cannot be mirrored to the other block.

use super::*;
use crate::test_support::{brilliant_session, with_target};
use pleochroma_cut_core::TierTarget;

#[test]
fn the_mirror_refusal_names_the_reason() {
    let agrees = |session: &EditorSession, index: usize, expected: Option<&str>| {
        assert_eq!(
            session.mirror_refusal(index).as_deref(),
            expected,
            "tier {index}"
        );
        assert_eq!(session.can_mirror_tier(index), expected.is_none(), "tier {index}");
    };
    let session = brilliant_session();
    agrees(&session, 5, None);
    agrees(&session, 1, None);
    agrees(
        &session,
        4,
        Some("Girdle is a girdle tier, so it has no other block to mirror to."),
    );
    agrees(
        &session,
        session.design.tiers.len(),
        Some("Only a flat tier can be mirrored to the other block."),
    );
    for target in [
        TierTarget::TableWidthMm(3.2),
        TierTarget::TableWidthRatio(0.55),
    ] {
        let mut session = brilliant_session();
        with_target(&mut session, 0, target);
        session.design.tiers[0].name = "Table".to_string();
        agrees(
            &session,
            0,
            Some(
                "Table sets the table width, which only the crown has. Give it another depth rule before you mirror it.",
            ),
        );
    }
}
