//! Tests of the trial key's library facts: the per-window catalogue, when it asks the library
//! for news, and the keys it builds (the optics stamp itself is tested in the editor crate).

use super::*;
use crate::gui::editor::trials::test_support::{material_row, save_material};
use pleochroma_vault::model::zoning::{MaterialPatternRow, MaterialZoningRow};

/// Lands the news `db` has for `catalogue`, as the answer of a question does.
fn reread(db: &Mutex<Database>, catalogue: &Catalogue) {
    let held = catalogue.held_revision();
    let news = read_if_moved(&db.lock().expect("the vault is free"), held);
    catalogue.take(news);
}

fn named(name: &str) -> MaterialSelection {
    MaterialSelection {
        name: Some(name.to_owned()),
        ..MaterialSelection::none()
    }
}

/// A vault with "My Quartz" saved, and the catalogue of it.
fn library() -> (Arc<Mutex<Database>>, Catalogue) {
    let db = Database::new(Some(":memory:")).expect("an in-memory library");
    db.save_custom_material(&material_row("My Quartz", 1.54))
        .expect("the material saves");
    let db = Arc::new(Mutex::new(db));
    let catalogue = Catalogue::new(&db);
    (db, catalogue)
}

#[test]
fn the_lookup_is_case_insensitive_and_names_only_stored_defaults() {
    let upright = CrystalOrientation::from_angles(0.0, 0.0, None);
    let defaults: Defaults = vec![Known {
        name: "My Quartz".to_owned(),
        orientation: Some(upright),
        optics: String::new(),
    }];
    assert_eq!(
        find(&defaults, "my quartz").and_then(|known| known.orientation),
        Some(upright)
    );
    assert!(find(&defaults, "Other").is_none());
}

#[test]
fn without_a_vault_nothing_is_found() {
    let catalogue = Catalogue::default();
    assert_eq!(catalogue.orientation_of(&named("My Quartz")), None);
    assert_eq!(catalogue.orientation_of(&MaterialSelection::none()), None);
    assert_eq!(catalogue.reads(), 0);
}

#[test]
fn a_key_never_reads_the_library() {
    let (db, catalogue) = library();
    let effects = StoneRenderEffects::default();
    let selection = named("My Quartz");
    let first = catalogue.key_of(&selection, &effects, 1.54);
    let fifty = || {
        for _ in 0..50 {
            assert_eq!(catalogue.key_of(&selection, &effects, 1.54), first);
        }
        assert_eq!(catalogue.reads(), 1);
    };
    fifty();
    save_material(&db, "My Quartz", 1.60);
    fifty();
    let held = db.lock().expect("the vault is free");
    fifty();
    drop(held);

    reread(&db, &catalogue);
    assert_ne!(catalogue.key_of(&selection, &effects, 1.54), first);
    assert_eq!(catalogue.reads(), 2);

    let held = catalogue.held_revision();
    let news = read_if_moved(&db.lock().expect("the vault is free"), held);
    assert!(news.is_none());
    catalogue.take(news);
    assert_eq!(catalogue.reads(), 2);
}

#[test]
fn news_are_asked_once_at_a_time_and_at_once_after_an_edit() {
    let catalogue = Catalogue::default();
    let list = Arc::new(Vec::<GemMaterial>::new());
    let now = Instant::now();
    let due = |list: &Arc<Vec<GemMaterial>>, at: Instant| catalogue.state.borrow().is_due(list, at);
    let millis = Duration::from_millis;

    assert!(due(&list, now), "never looked");
    catalogue.start_question(&list);
    assert!(!due(&list, now + millis(1)));
    assert!(!due(&list, now + Duration::from_secs(3600)));
    catalogue.landed(Ok(None));
    assert!(due(&Arc::new(Vec::new()), now), "another list, equal content");

    catalogue.library_may_have_moved();
    assert!(due(&list, now));
    catalogue.start_question(&list);
    catalogue.landed(Ok(None));
    assert!(!due(&list, now));

    catalogue.state.borrow_mut().lost_at = Some(now);
    assert!(!due(&list, now + millis(999)));
    assert!(due(&list, now + millis(1000)));

    catalogue.state.borrow_mut().asked = true;
    assert!(!due(&Arc::new(Vec::new()), now));
    catalogue.library_may_have_moved();
    assert!(!due(&list, now));
    assert!(!due(&list, now + millis(5000)));
}

#[test]
fn an_answer_or_a_loss_ends_the_question() {
    let (db, catalogue) = library();
    let effects = StoneRenderEffects::default();
    let selection = named("My Quartz");
    let first = catalogue.key_of(&selection, &effects, 1.54);
    let list = Arc::new(Vec::<GemMaterial>::new());
    let asked = || catalogue.state.borrow().asked;

    catalogue.start_question(&list);
    catalogue.landed(Err(Lost::Panicked));
    assert!(!asked());
    assert_eq!(catalogue.key_of(&selection, &effects, 1.54), first);
    assert_eq!(catalogue.reads(), 1);
    let later = Instant::now() + Duration::from_secs(1);
    assert!(catalogue.state.borrow().is_due(&list, later));

    catalogue.start_question(&list);
    catalogue.landed(Ok(None));
    assert!(!asked());
    assert_eq!(catalogue.key_of(&selection, &effects, 1.54), first);
    assert_eq!(catalogue.reads(), 1);

    let held = catalogue.start_question(&list);
    save_material(&db, "My Quartz", 1.60);
    let news = read_if_moved(&db.lock().expect("the vault is free"), held);
    catalogue.landed(Ok(news));
    assert!(!asked());
    assert_ne!(catalogue.key_of(&selection, &effects, 1.54), first);
    assert_eq!(catalogue.reads(), 2);
}

/// Saves the material `name`, with an empty pattern or zoning row when asked for.
fn save_with_rows(db: &Database, name: &str, index: f32, pattern: bool, zones: bool) {
    db.save_custom_material(&material_row(name, index))
        .expect("the material saves");
    if pattern {
        db.save_material_pattern(&MaterialPatternRow {
            material_name: name.to_owned(),
            pattern_json: "{}".to_owned(),
            version: 1,
        })
        .expect("the pattern saves");
    }
    if zones {
        db.save_material_zoning(&MaterialZoningRow {
            material_name: name.to_owned(),
            zoned_json: "{}".to_owned(),
            relative_to_stone: false,
            version: 1,
        })
        .expect("the zones save");
    }
}

#[test]
fn one_read_gives_every_material_its_own_facts() {
    let mut materials: Vec<(String, f32, bool, bool)> = (0..30_u8)
        .map(|n| {
            let index = f32::from(n).mul_add(0.01, 1.50);
            (format!("M{n}"), index, n % 3 == 0, n % 5 == 0)
        })
        .collect();
    materials.push(("\u{c9} Quartz".to_owned(), 1.80, false, false));
    materials.push(("\u{e9} quartz".to_owned(), 1.81, false, false));

    let all = Database::new(Some(":memory:")).expect("an in-memory library");
    for (name, index, pattern, zones) in &materials {
        save_with_rows(&all, name, *index, *pattern, *zones);
    }
    let catalogue = Catalogue::new(&Arc::new(Mutex::new(all)));
    let effects = StoneRenderEffects::default();
    for (name, index, pattern, zones) in &materials {
        let alone = Database::new(Some(":memory:")).expect("an in-memory library");
        save_with_rows(&alone, name, *index, *pattern, *zones);
        let alone = Catalogue::new(&Arc::new(Mutex::new(alone)));
        assert_eq!(
            catalogue.key_of(&named(name), &effects, 1.54),
            alone.key_of(&named(name), &effects, 1.54),
            "{name}"
        );
    }
    assert_eq!(
        catalogue.facts(&named("m7")),
        catalogue.facts(&named("M7"))
    );
    assert!(catalogue.facts(&named("m7")).1.is_some());
    assert_ne!(
        catalogue.facts(&named("\u{c9} Quartz")),
        catalogue.facts(&named("\u{e9} quartz"))
    );
}

/// A Color Pattern or zones changed in place under one name are another key, so the figures
/// scored before do not count as current. Fails when the key is built from the material row
/// alone, or the vault's revision stands still for those writes.
#[test]
fn a_changed_pattern_or_zones_key_differently() {
    let (db, catalogue) = library();
    let effects = StoneRenderEffects::default();
    let selection = named("My Quartz");
    let plain = catalogue.key_of(&selection, &effects, 1.54);

    db.lock()
        .expect("the vault is free")
        .save_material_pattern(&MaterialPatternRow {
            material_name: "My Quartz".to_owned(),
            pattern_json: "{}".to_owned(),
            version: 1,
        })
        .expect("the pattern saves");
    reread(&db, &catalogue);
    let patterned = catalogue.key_of(&selection, &effects, 1.54);
    assert_ne!(patterned, plain);

    db.lock()
        .expect("the vault is free")
        .save_material_zoning(&MaterialZoningRow {
            material_name: "My Quartz".to_owned(),
            zoned_json: "{}".to_owned(),
            relative_to_stone: false,
            version: 1,
        })
        .expect("the zones save");
    reread(&db, &catalogue);
    let zoned = catalogue.key_of(&selection, &effects, 1.54);
    assert_ne!(zoned, patterned);
    assert_eq!(catalogue.key_of(&selection, &effects, 1.54), zoned);
}

/// A design that names no material is scored at the schedule's
/// refractive index, so that index is part of its key; a design with a name or an index of its
/// own does not depend on it.
#[test]
fn an_unnamed_design_is_keyed_by_the_index_it_is_scored_at() {
    let catalogue = Catalogue::default();
    let effects = StoneRenderEffects::default();
    let none = MaterialSelection::none();
    let low = catalogue.key_of(&none, &effects, 1.54);
    let high = catalogue.key_of(&none, &effects, 1.55);
    assert_ne!(low, high);
    assert_eq!(low, catalogue.key_of(&none, &effects, 1.54));
    assert_ne!(
        pleochroma_editor::trials::mismatch(&low, &high),
        None,
        "another index is not comparable"
    );

    let typed = MaterialSelection {
        refractive_index_override: Some(1.7),
        ..MaterialSelection::none()
    };
    assert_eq!(
        catalogue.key_of(&typed, &effects, 1.54),
        catalogue.key_of(&typed, &effects, 1.55),
        "a typed index decides, not the schedule's"
    );
    let built_in = named("Quartz");
    assert_eq!(
        catalogue.key_of(&built_in, &effects, 1.54),
        catalogue.key_of(&built_in, &effects, 1.55)
    );
}
