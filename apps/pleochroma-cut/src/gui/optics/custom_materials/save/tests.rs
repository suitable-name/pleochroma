//! The last guard of a save.

use super::{
    super::{
        tests::{form, setup},
        transaction::SideRows,
    },
    apply_custom_material_save, write_side_rows,
};
use crate::gui::rough_colour::material_zones::SaveZones;
use glam::Vec3;
use pleochroma::optics::materials::{GemMaterial, MaterialProblem};
use rusqlite::Connection;

#[test]
fn a_material_the_renderer_refuses_is_not_stored() {
    let (directory, db, ctx) = setup();
    apply_custom_material_save(&db, &ctx, form("Mine", 3, "")).expect("saves");
    let sql = Connection::open(directory.path().join("vault.sqlite")).expect("the vault");
    let conn = sql.unchecked_transaction().expect("a transaction");
    let side = SideRows::read(&conn, "Mine").expect("readable");
    let zones = SaveZones {
        name: "Mine",
        source: "Mine",
        bands: None,
        relative_to_stone: None,
        stone_width_mm: 7.0,
    };
    let write = |material: &mut GemMaterial| {
        write_side_rows(&conn, side.clone(), &zones, material, &[], false)
            .map(drop)
            .map_err(|error| error.to_string())
    };
    let mut material = GemMaterial::new_custom("Mine", 1.70, 0.02, 0.0, [0.0; 3]);
    assert_eq!(write(&mut material), Ok(()));
    material.c_axis = Vec3::ZERO;
    assert_eq!(
        write(&mut material),
        Err(format!(
            "The material cannot be drawn: {}.",
            MaterialProblem::CrystalAxis
        ))
    );
}
