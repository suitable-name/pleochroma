//! Independent reads of the physics design files and their source row.

use super::{MATERIAL, save_as};
use crate::support::Ctx;
use pleochroma_cut::harness_support;
use pleochroma_cut_core::{Design, native::{LoadedDesign, design_from_str}};
use pleochroma_vault::{
    db::sqlite::Database,
    local::{SourceStamp, format_source_stamp, primary_design_attachment},
};
use std::fs;

/// Saves the original design and verifies both the native document and its library source.
pub(super) fn save_and_verify_first(
    ctx: &mut Ctx<'_>,
    file: &str,
    expected: &Design,
) -> Option<(LoadedDesign, SourceStamp)> {
    let saved = read_physics_save(ctx, file)?;
    let stamp = match source_stamp(ctx, file) {
        Ok(stamp) => stamp,
        Err(why) => {
            ctx.expect(false, "native-physics-source", why);
            return None;
        }
    };
    let material = saved.restorable_custom_material.as_ref();
    ctx.expect(
        saved.design.material.name.as_deref() == Some(MATERIAL)
            && &saved.design == expected
            && saved.design.tier_ids_eq(expected)
            && material.is_some_and(|snapshot| snapshot.color_recipe.is_some()),
        "native-physics-design",
        format!("the saved design names {:?}, snapshot {material:?}", saved.design.material.name),
    );
    Some((saved, stamp))
}

/// Reads the design and embedded material written by Save As.
fn read_physics_save(ctx: &mut Ctx<'_>, file: &str) -> Option<LoadedDesign> {
    let path = save_as(ctx, file)?;
    fs::read_to_string(path)
        .map_err(|error| error.to_string())
        .and_then(|text| design_from_str(&text).map_err(|error| error.to_string()))
        .inspect_err(|error| {
            ctx.expect(false, "saved", format!("cannot read {file}: {error}"));
        })
        .ok()
}

/// Finds the local row that holds this exact native attachment and reads its provenance.
fn source_stamp(ctx: &Ctx<'_>, file: &str) -> Result<SourceStamp, String> {
    let path = ctx.scratch_file(file);
    let bytes = fs::read(&path).map_err(|error| error.to_string())?;
    let schedule = path.with_extension("asc");
    let name = schedule.file_name().and_then(|name| name.to_str()).ok_or("no schedule name")?;
    let path = harness_support::database_path();
    let path = path.to_str().ok_or("the library path is not UTF-8")?;
    let db = Database::open_read_only(path).map_err(|error| error.to_string())?;
    let entries = db.local_family_for_file_name(name).map_err(|error| error.to_string())?;
    let [id] = entries.as_slice() else {
        return Err(format!("expected one local entry for {name}, found {entries:?}"));
    };
    let entry = db.get_diagram_with_design_files(*id)
        .map_err(|error| error.to_string())?
        .ok_or("the native save has no library row")?;
    let attached = primary_design_attachment(&entry.attached_files)
        .ok_or("the library row has no primary design attachment")?;
    if attached.name != file || attached.content != bytes {
        return Err(format!("library row {id} does not contain the exact {file} from Save As"));
    }
    db.source_stamp_for_entry(*id).map_err(|error| error.to_string())
}

pub(super) fn verify_resaved(ctx: &mut Ctx<'_>, saved: LoadedDesign, stamp: &SourceStamp) {
    let Some(resaved) = read_physics_save(ctx, "physics_default_reopened.psdd") else {
        return;
    };
    let mut expected = saved.design;
    // The second save derives from the library row that now holds the first file.
    expected.meta.footnotes.extend(format_source_stamp(stamp));
    ctx.expect(
        resaved.design.material.name.as_deref() == Some(MATERIAL),
        "reopened-native-material-name",
        format!("the resaved design names {:?}", resaved.design.material.name),
    );
    ctx.expect(
        resaved.design == expected && resaved.design.tier_ids_eq(&expected),
        "reopened-native-design",
        format!(
            "expected footnotes {:?}, got {:?}; tier identities match: {}",
            expected.meta.footnotes, resaved.design.meta.footnotes,
            resaved.design.tier_ids_eq(&expected),
        ),
    );
    ctx.expect(
        resaved.restorable_custom_material == saved.restorable_custom_material,
        "reopened-physics-optics",
        format!(
            "expected {:?}, got {:?}",
            saved.restorable_custom_material, resaved.restorable_custom_material,
        ),
    );
}
