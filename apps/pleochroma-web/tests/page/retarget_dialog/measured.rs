//! The design a Retarget search delivers through the page, measured here apart from the
//! search: its meets, its pinned tiers, the pavilion against the critical angle and the
//! crown's look, and the verdict as it reads on screen.

use glam::DVec3;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    Design,
    meet_preservation::{MeetPreservationBaseline, PreservationPolicy},
};
use pleochroma_web::harness::Browser;
use slint::Model;

use super::{asked_with, design, finish, model, pavilion_main};

/// The refractive index of quartz.
const QUARTZ_INDEX: f64 = 1.544;

/// The area, seen from above (y is vertical), of the face that plane `at` leaves on the stone
/// of `planes`: a large square on the plane, cut back by every other plane.
fn face_area(planes: &[(DVec3, f64)], at: usize) -> f64 {
    let (normal, offset) = planes[at];
    let center = normal * (offset / normal.length_squared());
    let (across, along) = normal.normalize().any_orthonormal_pair();
    let (across, along) = (across * 100.0, along * 100.0);
    let mut ring = vec![
        center + across + along,
        center - across + along,
        center - across - along,
        center + across - along,
    ];
    for (index, &(cut, depth)) in planes.iter().enumerate() {
        if index == at {
            continue;
        }
        let mut kept = Vec::with_capacity(ring.len() + 1);
        for (from, to) in ring.iter().zip(ring.iter().cycle().skip(1)) {
            let from_side = cut.dot(*from) - depth;
            let to_side = cut.dot(*to) - depth;
            if from_side <= 1e-9 {
                kept.push(*from);
            }
            if (from_side <= 1e-9) != (to_side <= 1e-9) {
                kept.push(from.lerp(*to, from_side / (from_side - to_side)));
            }
        }
        ring = kept;
    }
    let twice: f64 = ring
        .iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(from, to)| f64::mul_add(from.x, to.z, -to.x * from.z))
        .sum();
    0.5 * twice.abs()
}

/// The table's share of the crown seen from above; the rest of the crown is the mains'.
fn table_share(stone: &Design) -> f64 {
    let planes = stone.planes().expect("the design solves");
    let (mut table, mut crown) = (0.0, 0.0);
    for (at, (normal, _)) in planes.iter().enumerate() {
        let up = normal.normalize().y;
        if up > 1e-6 {
            let area = face_area(&planes, at);
            crown += area;
            if up > 1.0 - 1e-9 {
                table += area;
            }
        }
    }
    assert!(table > 0.0 && crown > table, "{table} of {crown}");
    table / crown
}

/// Whether a row's share moved by no more than a fifth of itself (or 0.2 % of the crown).
fn share_kept(before: f64, after: f64) -> bool {
    (after - before).abs() <= (0.2 * before).max(0.002)
}

/// With and without Keep the Design's Look the delivered design keeps its meets and pinned
/// tiers and takes the pavilion past quartz's critical angle, and the verdict is on screen;
/// with it, the crown's rows keep their shares without a run that drops the limit. Fails on
/// a broken constraint, a forced run without the look limit, or a verdict worded otherwise.
#[test]
fn the_delivered_design_holds_its_meets_floor_and_look() {
    let critical = (1.0 / QUARTZ_INDEX).asin().to_degrees();
    for keep_look in [true, false] {
        Browser::new().page(|page| {
            let stone = asked_with(page, keep_look);
            assert!(-pavilion_main(&stone) < critical, "quartz needs a change");
            finish(page);
            assert!(
                model(page).get_can_apply(),
                "{keep_look}: {}",
                model(page).get_solve_error()
            );
            let notes: Vec<String> = model(page)
                .get_notes()
                .iter()
                .map(|note| note.to_string())
                .collect();
            let verdict = &notes[0];
            assert!(verdict.starts_with("Valid"), "{keep_look}: {verdict}");
            assert!(page.has(verdict), "{keep_look}: {verdict} is on screen");
            let limited = notes.iter().any(|note| note.contains("(keep the look)"));
            assert_eq!(limited, keep_look, "{notes:?}");
            assert!(
                notes
                    .iter()
                    .all(|note| !note.contains("ran again without that limit")),
                "{notes:?}"
            );

            model(page).invoke_apply();
            finish(page);
            let after = design(page);
            assert_eq!(after.material.name.as_deref(), Some("Quartz"));
            let main = -pavilion_main(&after);
            assert!(main > critical, "{keep_look}: {main} against {critical}");
            for (was, is) in stone.tiers.iter().zip(&after.tiers) {
                assert_eq!(
                    matches!(was.constraint, MeetConstraint::ScaleReference(_)),
                    matches!(is.constraint, MeetConstraint::ScaleReference(_)),
                    "{}",
                    was.name
                );
            }
            MeetPreservationBaseline::capture(&stone)
                .expect("the stone is closed")
                .validate(&after, PreservationPolicy::RETARGET)
                .expect("every original meet holds");
            if keep_look {
                let (before, now) = (table_share(&stone), table_share(&after));
                assert!(share_kept(before, now), "table: {before} to {now}");
                assert!(
                    share_kept(1.0 - before, 1.0 - now),
                    "mains: {before} to {now}"
                );
            }
        });
    }
}
