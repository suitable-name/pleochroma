//! Valid choices of dataset input, with the three historical fields preserved on disk.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "DatasetFlags", into = "DatasetFlags")]
pub enum DatasetSource {
    #[default]
    Library,
    Directory {
        path: String,
        with_library: bool,
    },
    Fixture,
}

impl DatasetSource {
    pub(crate) const fn uses_library(&self) -> bool {
        matches!(
            self,
            Self::Library
                | Self::Directory {
                    with_library: true,
                    ..
                }
        )
    }

    pub(crate) fn directory(&self) -> Option<&str> {
        match self {
            Self::Directory { path, .. } => Some(path),
            _ => None,
        }
    }
}

/// Also serves as the parser's accumulator while flags can arrive in any order.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct DatasetFlags {
    pub(super) fixture: bool,
    pub(super) design_dir: Option<String>,
    pub(super) include_library: bool,
}

impl TryFrom<DatasetFlags> for DatasetSource {
    type Error = &'static str;

    fn try_from(flags: DatasetFlags) -> Result<Self, Self::Error> {
        match (flags.fixture, flags.design_dir, flags.include_library) {
            (true, Some(_), _) | (true, None, true) => {
                Err("--fixture cannot be combined with --design-dir or --include-library")
            }
            (true, None, false) => Ok(Self::Fixture),
            (false, Some(path), with_library) => Ok(Self::Directory { path, with_library }),
            (false, None, true) => Err("--include-library requires --design-dir"),
            (false, None, false) => Ok(Self::Library),
        }
    }
}

impl From<DatasetSource> for DatasetFlags {
    fn from(source: DatasetSource) -> Self {
        match source {
            DatasetSource::Library => Self::default(),
            DatasetSource::Fixture => Self {
                fixture: true,
                ..Self::default()
            },
            DatasetSource::Directory { path, with_library } => Self {
                fixture: false,
                design_dir: Some(path),
                include_library: with_library,
            },
        }
    }
}
