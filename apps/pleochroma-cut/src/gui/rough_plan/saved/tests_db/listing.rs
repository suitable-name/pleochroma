//! The list of the stored plans and their summaries: no payload is read for a stored summary, a
//! missing or outdated one is read once.

use super::*;

#[test]
fn a_list_of_forty_plans_reads_no_payload() {
    let db = library();
    let text = write(&plain_block(), &[]);
    for n in 0..40 {
        store_plan_text(&db, &format!("Plan {n}"), &text);
    }
    let mut reads = 0;
    let rows = store::list_saved_with(&db, &mut |_| {
        reads += 1;
        Ok(None)
    })
    .expect("listed");
    assert_eq!(rows.len(), 40);
    assert_eq!(reads, 0, "the summaries are stored with the plans");
    assert_eq!(rows[0].name, "Plan 39", "newest first");
    assert_eq!(rows[0].summary, "Block \u{b7} Aquamarine \u{b7} 0 layouts");
}

#[test]
fn a_plan_stored_without_a_summary_is_read_once_and_then_listed_from_its_summary() {
    let db = library();
    let text = write(&plain_block(), &[sample_layout()]);
    for n in 0..3 {
        // An empty summary is what a row from before summaries were stored looks like.
        db.lock()
            .expect("lock")
            .save_rough_plan(&format!("Old {n}"), 1, &text, "", 100 + n)
            .expect("stored");
    }
    let read = |reads: &mut u32, id: i64| {
        *reads += 1;
        db.lock()
            .expect("lock")
            .get_saved_rough_plan(id)
            .map_err(|e| e.to_string())
    };

    let mut first_reads = 0;
    let first = store::list_saved_with(&db, &mut |id| read(&mut first_reads, id)).expect("listed");
    assert_eq!(first_reads, 3, "each plan is read once");
    assert!(first.iter().all(|row| row.summary == plan_summary(&text)));

    let mut second_reads = 0;
    let second =
        store::list_saved_with(&db, &mut |id| read(&mut second_reads, id)).expect("listed");
    assert_eq!(second_reads, 0, "the summaries were written back");
    assert_eq!(second, first);
}

#[test]
fn a_summary_in_other_words_is_read_from_the_plan_once() {
    const OLD: &str = "Block \u{b7} Aquamarine \u{b7} 1 result";
    let db = library();
    let text = write(&plain_block(), &[sample_layout()]);
    let ids: Vec<i64> = (0..3)
        .map(|n| {
            db.lock()
                .expect("lock")
                .save_rough_plan(&format!("Old {n}"), 1, &text, OLD, 100 + n)
                .expect("stored")
        })
        .collect();
    let read = |reads: &mut u32, id: i64| {
        *reads += 1;
        db.lock()
            .expect("lock")
            .get_saved_rough_plan(id)
            .map_err(|e| e.to_string())
    };

    let mut first_reads = 0;
    let first = store::list_saved_with(&db, &mut |id| read(&mut first_reads, id)).expect("listed");
    assert_eq!(first_reads, 3, "each plan is read once");
    assert_eq!(first.len(), 3);
    assert!(
        first
            .iter()
            .all(|row| row.summary == "Block \u{b7} Aquamarine \u{b7} 1 layout")
    );
    let mut second_reads = 0;
    let second =
        store::list_saved_with(&db, &mut |id| read(&mut second_reads, id)).expect("listed");
    assert_eq!(second_reads, 0, "the new words were stored");
    assert_eq!(second, first);

    db.lock()
        .expect("lock")
        .set_saved_rough_plan_summary(ids[0], OLD)
        .expect("summary written");
    let gone = store::list_saved_with(&db, &mut |_| Ok(None)).expect("listed");
    assert_eq!(gone.len(), 2, "a plan that is gone is left out");
    let failed = store::list_saved_with(&db, &mut |_| Err("x".into())).expect("listed");
    assert_eq!(failed.len(), 3);
    assert!(failed.iter().any(|row| row.summary == "Saved plan"));
    let mut later_reads = 0;
    store::list_saved_with(&db, &mut |id| read(&mut later_reads, id)).expect("listed");
    assert_eq!(later_reads, 1, "a failed read is not stored");

    for (summary, usable) in [
        ("Block \u{b7} Quartz \u{b7} 1 layout", true),
        ("Block \u{b7} Quartz \u{b7} 3 layouts", true),
        ("Saved plan", true),
        ("Block \u{b7} Quartz \u{b7} 3 results", false),
        ("", false),
        ("  ", false),
        ("layouts", false),
    ] {
        assert_eq!(store::is_usable_summary(summary), usable, "{summary:?}");
    }
}
