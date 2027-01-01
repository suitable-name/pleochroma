//! Selection scope shared by the CLI and the worker snapshot. Historical fields are booleans.

/// Whether workers cycle the train split or train on a fixed focus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(from = "bool", into = "bool")]
pub enum CorpusScope {
    #[default]
    All,
    Focus,
}

impl From<bool> for CorpusScope {
    fn from(corpus: bool) -> Self {
        if corpus { Self::All } else { Self::Focus }
    }
}

/// How a retarget episode chooses its target material.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(from = "bool", into = "bool")]
pub enum MaterialScope {
    #[default]
    Spectrum,
    Fixed,
}

impl From<bool> for MaterialScope {
    fn from(spectrum: bool) -> Self {
        if spectrum {
            Self::Spectrum
        } else {
            Self::Fixed
        }
    }
}

impl From<CorpusScope> for bool {
    fn from(scope: CorpusScope) -> Self {
        scope == CorpusScope::All
    }
}

impl From<MaterialScope> for bool {
    fn from(scope: MaterialScope) -> Self {
        scope == MaterialScope::Spectrum
    }
}
