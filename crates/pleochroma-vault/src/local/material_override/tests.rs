//! Tests of the design-file material override hash.

use super::*;
use crate::local::{
    ExtrasStated, extras_of_bytes, import_native_design,
    native_design::tests::{design_file_of, sample_tier},
};
use pleochroma_formats::native::design;

fn file_with(edit: impl FnOnce(&mut DesignFile)) -> DesignFile {
    let mut file = design_file_of(vec![sample_tier("P1", -41.0)]);
    edit(&mut file);
    file
}

fn text_of(file: &DesignFile) -> String {
    design::to_string(file).expect("serializes")
}

/// The text of a design file whose `[material]` table sets the body color `rgb` (no override
/// when `None`), for the vault's storage tests.
#[cfg(feature = "sqlite")]
pub fn override_design_text(rgb: Option<[f64; 3]>) -> String {
    text_of(&file_with(|f| f.material.body_color_override = rgb))
}

/// A file that states no override hashes to `0`, which adds nothing to a
/// fingerprint; any override, and only an override, makes the hash non-zero and moves it.
#[test]
fn the_override_hash_is_zero_without_an_override_and_moves_with_each_one() {
    let plain = file_with(|_| {});
    assert_eq!(material_override_hash_of(&plain), 0);

    let yellow = file_with(|f| f.material.body_color_override = Some([0.2, 0.4, 2.8]));
    let green = file_with(|f| f.material.body_color_override = Some([0.2, 2.8, 0.4]));
    let bands =
        file_with(|f| f.material.body_color_bands_override = Some(vec![[550.0, 60.0, 0.3]]));
    let hashes = [
        material_override_hash_of(&yellow),
        material_override_hash_of(&green),
        material_override_hash_of(&bands),
    ];
    assert!(hashes.iter().all(|hash| *hash != 0), "{hashes:?}");
    assert_ne!(hashes[0], hashes[1], "an edited color moves the hash");
    assert_ne!(hashes[0], hashes[2]);

    // The name and the specific gravity draw nothing: they are not part of the hash.
    let named = file_with(|f| {
        f.material.body_color_override = Some([0.2, 0.4, 2.8]);
        f.material.name = Some("Sapphire".to_owned());
        f.material.specific_gravity_override = Some(4.0);
    });
    assert_eq!(material_override_hash_of(&named), hashes[0]);
}

/// The hash of the stored bytes is the hash of the file, so the import
/// and the render-time fill of an old row agree; bytes that are no design file state nothing.
#[test]
fn the_hash_of_stored_bytes_equals_the_hash_of_the_file_and_an_import_carries_it() {
    let yellow = file_with(|f| f.material.body_color_override = Some([0.2, 0.4, 2.8]));
    let text = text_of(&yellow);
    assert_eq!(
        material_override_hash_of_bytes(text.as_bytes()),
        Some(material_override_hash_of(&yellow))
    );
    assert_eq!(material_override_hash_of_bytes(b"not a design"), None);

    let imported = import_native_design("yellow.psdd", text.as_bytes()).expect("imports");
    assert_eq!(imported.extras.stated, ExtrasStated::Design);
    assert_eq!(
        imported.extras.material_override,
        material_override_hash_of(&yellow)
    );
    assert_eq!(
        extras_of_bytes(text.as_bytes()).map(|extras| extras.material_override),
        Some(material_override_hash_of(&yellow))
    );
}
