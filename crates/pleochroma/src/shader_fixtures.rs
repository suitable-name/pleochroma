//! Host tests exercise generated shader consumers without writing GPU units in CPU builds.

pub use pleochroma_build::bisect::{BISECT_PATCHES, Operations};

#[cfg(not(feature = "gpu"))]
pub fn generated() -> &'static std::collections::BTreeMap<String, String> {
    use std::{collections::BTreeMap, sync::OnceLock};

    use pleochroma_build::{shader_emit, shader_inputs};

    static UNITS: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    UNITS.get_or_init(|| {
        let mut units = BTreeMap::new();
        let request = crate::SHADER_REQUESTED_TRANSFORMS.join(",");
        shader_emit::generate(
            &|name| shader_inputs::embedded(name).to_owned(),
            &mut |name, source| {
                units.insert(name.to_owned(), source);
            },
            true,
            &request,
        )
        .expect("validated shader transformations");
        units
    })
}

macro_rules! shader_test_source {
    ($name:expr) => {{
        #[cfg(feature = "gpu")]
        {
            include_str!(concat!(env!("OUT_DIR"), "/", $name))
        }
        #[cfg(not(feature = "gpu"))]
        {
            $crate::shader_fixtures::generated()
                .get($name)
                .unwrap_or_else(|| panic!("missing generated shader {}", $name))
                .as_str()
        }
    }};
}

pub(crate) use shader_test_source;

mod tests;
