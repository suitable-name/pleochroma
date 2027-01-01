//! Why a design cannot be put in place of the open one, and the sentence for the action that
//! asked.

const EXHAUSTED: &str = "No new tier identity is available. Open the variant as its own design.";
const INEXACT: &str = "The design cannot be put back exactly as this variant was saved.";

/// Why [`super::replacement_edit`] gives no edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplacementRefusal {
    /// A tier list and its identity list differ in length.
    IdentityMissing,
    /// Two tiers hold the same identity.
    IdentityShared,
    /// No unused identity is left to hand out.
    IdentitiesExhausted,
    /// The open design's next identity is already taken.
    UnsafeCounter,
    /// The two designs use different concave frames.
    OtherConcaveFrame,
    /// The editor cannot deliver exactly the asked design.
    Inexact,
    /// The file writer or the editor refused the design; its own words.
    Refused(String),
}

/// The action that asked for the replacement; it decides the words of a refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplacementSource {
    /// Opening a saved variant.
    Variant,
    /// Restore Trial.
    Trial,
    /// Applying a design path.
    DesignPath,
    /// A command on a tier, such as Split Tier.
    TierCommand,
}

impl ReplacementSource {
    /// What the sentence calls the thing that was asked for.
    const fn it(self) -> &'static str {
        match self {
            Self::Variant => "this variant",
            Self::Trial => "this trial",
            Self::DesignPath => "this path",
            Self::TierCommand => "this change",
        }
    }
}

impl ReplacementRefusal {
    /// The sentence for the cutter who asked through `source`.
    #[must_use]
    pub fn sentence(&self, source: ReplacementSource) -> String {
        let variant = source == ReplacementSource::Variant;
        let fixed = match self {
            Self::IdentityMissing => {
                "Each tier must have exactly one identity. Check the tier lists."
            }
            Self::IdentityShared => "Two tiers share an identity. Check the tier lists.",
            Self::UnsafeCounter => "The next tier identity is unsafe. Check the open design.",
            Self::IdentitiesExhausted if variant => EXHAUSTED,
            Self::IdentitiesExhausted => {
                "The design has used up its tier identities, so nothing was changed. Save it, \
                 close it and open it again."
            }
            Self::OtherConcaveFrame if variant => {
                "The concave frame differs; open the variant as its own design instead."
            }
            Self::OtherConcaveFrame => "The concave frame differs, so nothing was changed.",
            Self::Inexact if variant => INEXACT,
            Self::Inexact => {
                "The design cannot be changed to exactly this result, so nothing was changed."
            }
            Self::Refused(error) => {
                return format!("The design cannot take {}. {error}", source.it());
            }
        };
        fixed.to_owned()
    }
}
