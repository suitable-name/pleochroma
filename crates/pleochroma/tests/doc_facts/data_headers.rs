//! Rows of the header comments of `data/*.toml`: each states a fact of a data file and
//! compares it with the loader.

use pleochroma::optics::chromophore::ChromophoreCatalogue;

use crate::support::{
    Doc, assert_same, crate_root, leading_uint, numbers, source_const, source_number,
};

/// The number of the line `data_version = N` of a data file.
fn data_version_key(doc: &Doc) -> u64 {
    doc.text()
        .lines()
        .find_map(|line| line.strip_prefix("data_version = "))
        .and_then(leading_uint)
        .expect("the data file has a data_version key")
}

/// The newest `# data_version N` of the chromophore header is the file's own
/// `data_version` key and the version the loaded catalogue reports.
#[test]
fn chromophore_header_names_the_catalogue_data_version() {
    let doc = Doc::open("data/chromophores.toml");
    let newest = doc
        .text()
        .lines()
        .filter_map(|line| line.strip_prefix("# data_version "))
        .filter_map(leading_uint)
        .max()
        .expect("the header describes at least one data_version");
    assert_eq!(newest, data_version_key(&doc), "header against the key");
    assert_eq!(
        newest,
        u64::from(ChromophoreCatalogue::global().data_version),
        "header against the loaded catalogue"
    );
}

/// The schema version in the `color_variants.toml` header is the file's key, the loader's
/// supported version and the key of every group file, and the group file it names exists.
#[test]
fn color_variants_header_names_the_supported_data_version() {
    let doc = Doc::open("data/color_variants.toml");
    let stated = doc.uint_after("Schema (data_version ");
    assert_eq!(stated, data_version_key(&doc), "header against the key");
    assert_same(
        "COLOR_VARIANTS_DATA_VERSION",
        stated,
        source_number(
            "src/optics/materials/variants/data.rs",
            "COLOR_VARIANTS_DATA_VERSION",
        ),
    );
    doc.require("`color_variants/corundum_spinel_chrysoberyl.toml`");
    let mut groups = 0;
    let folder = crate_root().join("data/color_variants");
    for entry in std::fs::read_dir(&folder)
        .expect("the group folder exists")
        .flatten()
    {
        let name = entry.file_name().to_string_lossy().into_owned();
        if std::path::Path::new(&name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
        {
            groups += 1;
            let group = Doc::open(&format!("data/color_variants/{name}"));
            assert_eq!(data_version_key(&group), stated, "the key of {name}");
        }
    }
    assert!(groups >= 6, "the group files are found: {groups}");
    assert!(folder.join("corundum_spinel_chrysoberyl.toml").exists());
}

/// The band limits of the `color_variants.toml` header (8 bands a ray, centres in
/// 250 to 1300 nm) are the validator's constants.
#[test]
fn color_variants_header_band_limits_are_the_validator_constants() {
    let doc = Doc::open("data/color_variants.toml");
    let path = "src/optics/materials/variants/validate.rs";
    assert_same(
        "MAX_VARIANT_BANDS",
        doc.uint_after("At most "),
        source_number("src/renderer/buffers/material.rs", "MAX_ABSORPTION_BANDS"),
    );
    assert_eq!(
        source_const(path, "MAX_VARIANT_BANDS"),
        "MAX_ABSORPTION_BANDS"
    );
    let stated = numbers(doc.between("A band centre lies # in ", " nm"));
    assert_eq!(
        stated,
        [
            source_number(path, "MIN_BAND_CENTRE_NM"),
            source_number(path, "MAX_BAND_CENTRE_NM")
        ]
    );
}
