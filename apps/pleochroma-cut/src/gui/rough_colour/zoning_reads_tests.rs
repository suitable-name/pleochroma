//! Reading and installing the stored material zones: batch reads list once, and every row is
//! installed by the shared rule.

use super::{
    material_zones::size_relative_materials,
    store::{
        AttachReport, ZoningRows, apply_stored_zoning, attach_zoning_from, attach_zoning_reporting,
        load_material_zoning, stored_zoning_of, with_stored_zoning,
    },
    test_store::{
        memory_library, store_relative_zones, store_zone_row, store_zones, watermelon,
    },
};
use anyhow::Result;
use pleochroma::optics::{
    materials::{AbsorptionUnit, GemMaterial},
    zoning::{ZoneShape, ZonedAbsorption},
};
use pleochroma_cut_core::rough_plan::zoned_plan::{ZONING_FORMAT_VERSION, make_relative};
use pleochroma_vault::{db::sqlite::Database, model::zoning::MaterialZoningRow};
use std::{
    cell::Cell,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use crate::bridge::render_thread::RenderContext;

/// A source that counts its listings. It offers no per-material read at all, so a batch that
/// asked the vault per material could not even be written against it.
struct Counting<'a> {
    db: &'a Database,
    listings: Cell<usize>,
}

impl ZoningRows for Counting<'_> {
    fn all_zonings(&self) -> Result<Vec<MaterialZoningRow>> {
        self.listings.set(self.listings.get() + 1);
        self.db.all_material_zonings()
    }
}

fn named(name: &str) -> GemMaterial {
    let mut material = GemMaterial::diamond();
    material.name = name.to_string();
    material
}

fn vault() -> Database {
    let db = memory_library();
    store_relative_zones(&db, "Layered", &watermelon(), 6.0);
    store_relative_zones(&db, "Banded", &watermelon(), 6.0);
    store_zones(&db, "Fixed", &watermelon());
    db
}

fn list() -> Vec<GemMaterial> {
    // Names differ in case from the stored rows: the vault compares them NOCASE.
    vec![
        named("layered"),
        named("FIXED"),
        named("Plain"),
        named("Banded"),
    ]
}

/// The vault install is the editor's `install_zoning`. Fails when an absolute row is
/// scaled, a relative row is not, a width of 0 is not the 7 mm default, or an unusable row
/// changes the material or says something else.
#[test]
fn stored_rows_install_through_the_shared_rule() {
    let db = vault();
    // "Fixed" holds a rod of radius 3 mm; "Layered" the same rod for a 6 mm stone,
    // half the stone's width.
    for (name, width, radius) in [
        ("Fixed", 13.0, 3.0),
        ("Fixed", 0.0, 3.0),
        ("Layered", 13.0, 6.5),
        ("Layered", 0.0, 3.5),
    ] {
        let material = with_stored_zoning(&db, named(name), width);
        let zoning = material.zoning.as_ref().expect("zoned");
        let ZoneShape::CoaxialCylinder { r_out, .. } = &zoning.zones[0].shape else {
            panic!("{:?}", zoning.zones[0].shape);
        };
        assert!((r_out - radius).abs() < 1e-9, "{name} at {width}: {r_out}");
        assert_eq!(material.absorption_unit, AbsorptionUnit::PerMm);
        assert_eq!(material.absorption, zoning.base.tensor);
    }

    for (name, version, expected) in [
        (
            "Broken",
            ZONING_FORMAT_VERSION,
            "The zones of 'Broken' cannot be used: the stored color is not readable: ",
        ),
        (
            "Newer",
            ZONING_FORMAT_VERSION + 1,
            "The zones of 'Newer' cannot be used: the stored color was written by a newer version",
        ),
    ] {
        db.save_material_zoning(&MaterialZoningRow {
            material_name: name.to_string(),
            zoned_json: "not zones".to_string(),
            relative_to_stone: false,
            version,
        })
        .unwrap();
        let row = db.load_material_zoning(name).unwrap().expect("the row");
        let framed = format!("{:#}", stored_zoning_of(&row).unwrap_err());
        assert!(
            framed.starts_with(&format!("The zones of '{name}' cannot be used: ")),
            "{framed}"
        );
        let mut material = named(name);
        let error = apply_stored_zoning(&db, &mut material, 7.0).unwrap_err();
        let message = format!("{error:#}");
        assert!(message.starts_with(expected), "{message}");
        assert_eq!(material, named(name), "the material is unchanged");
        // The read by name fails with the same frame, which names the stored row.
        let read = format!("{:#}", load_material_zoning(&db, &name.to_lowercase()).unwrap_err());
        assert!(
            read.starts_with(&format!("The zones of '{name}' cannot be used: ")),
            "{read}"
        );
    }
}

fn radius(zoning: &ZonedAbsorption) -> f64 {
    let ZoneShape::CoaxialCylinder { r_out, .. } = zoning.zones[0].shape else {
        panic!("the rod is a cylinder");
    };
    r_out
}

/// A width change scales the zones in memory, also while another thread holds the library.
#[test]
fn a_width_change_touches_no_library() {
    let db = Arc::new(Mutex::new(vault()));
    let mut materials = list();
    let report = attach_zoning_reporting(&db.lock().unwrap(), &mut materials, 6.5);
    let mut ctx = RenderContext {
        custom_materials: Arc::new(materials),
        ..Default::default()
    };
    ctx.relative_zones.replace_all(report.relative);

    let (locked, held) = mpsc::channel();
    let (release, release_asked) = mpsc::channel::<()>();
    let (dropped, released) = mpsc::channel::<()>();
    let holder = std::thread::spawn({
        let db = Arc::clone(&db);
        move || {
            let guard = db.lock().unwrap();
            locked.send(()).unwrap();
            let _ = release_asked.recv_timeout(Duration::from_secs(30));
            drop(guard);
            let _ = dropped.send(());
        }
    });
    held.recv().unwrap();
    ctx.stone_width_mm = 13.0;
    assert!(size_relative_materials(&mut ctx));
    assert!(released.try_recv().is_err(), "the library is still held");
    let zoning = ctx.custom_materials[0].zoning.as_ref().expect("zones");
    assert!((radius(zoning) - 6.5).abs() < 1e-9);
    let _ = release.send(());
    holder.join().unwrap();
}

/// A source whose listing fails.
struct Locked;

impl ZoningRows for Locked {
    fn all_zonings(&self) -> Result<Vec<MaterialZoningRow>> {
        Err(anyhow::anyhow!("locked"))
    }
}

/// Attaching zones to a material list lists the table once, every material ends as the
/// per-material path leaves it, and the report holds the unit zones of the rows that scale.
#[test]
fn attaching_zones_to_a_list_reads_the_zoning_table_once() {
    let db = vault();
    db.save_material_zoning(&MaterialZoningRow {
        material_name: "Broken".to_string(),
        zoned_json: "not zones".to_string(),
        relative_to_stone: true,
        version: ZONING_FORMAT_VERSION,
    })
    .unwrap();
    let mut soft = make_relative(&watermelon(), 6.0).expect("a unit rod");
    soft.boundary_softness_mm = 100.0;
    store_zone_row(&db, "Soft", &soft, true);
    let source = Counting {
        db: &db,
        listings: Cell::new(0),
    };
    let mut batch = list();
    batch.push(named("Broken"));
    batch.push(named("Soft"));
    let report = attach_zoning_from(&source, &mut batch, 13.0);
    assert_eq!(source.listings.get(), 1);
    assert_eq!(report.attached, 3);
    let keys: Vec<&str> = report.relative.keys().map(String::as_str).collect();
    assert_eq!(keys, ["banded", "layered", "soft"]);
    for unit in report.relative.values() {
        assert!((radius(unit) - 0.5).abs() < 1e-9);
    }
    let skipped: Vec<&str> = report.skipped.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(skipped, ["Broken"], "the sizing of the list tells the other one");
    for material in &batch {
        let per_material = with_stored_zoning(&db, named(&material.name), 13.0);
        assert_eq!(material.zoning, per_material.zoning, "{}", material.name);
    }
    assert!(batch[2].zoning.is_none(), "a plain material stays plain");
    assert!(batch[5].zoning.is_none(), "zones that do not fit are not installed");

    let unread = attach_zoning_from(&Locked, &mut list(), 7.0);
    assert_eq!(unread.skipped.len(), 1);
    assert_eq!(unread.skipped[0].0, "");
    assert!(unread.relative.is_empty());

    let empty = memory_library();
    assert_eq!(
        attach_zoning_reporting(&empty, &mut list(), 7.0),
        AttachReport::default()
    );
}
