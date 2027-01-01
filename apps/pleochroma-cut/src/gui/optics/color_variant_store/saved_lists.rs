//! The saved color variants of each material as the window holds them.
//!
//! The window owns the lists; writers only count. A list belongs to a material and remembers for
//! which write count it was read. A look answers at once with what is held and says whether the
//! library has answered at all; when something changed, a read runs on the vault desk, and its
//! landing tells the places that show the list.

use super::{user_color_variants, write_count};
use crate::{
    MainWindow,
    gui::{
        background::{Asked, settled},
        vault_desk,
        window_local::window_local,
    },
};
use pleochroma::optics::materials::variants::ColorVariant;
use pleochroma_vault::model::material::material_name_key;
use std::{
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};
use tracing::warn;

/// A list older than this is read again at the next look: another running instance writes
/// without raising this window's count.
const LOOK_AGAIN: Duration = Duration::from_secs(5);

/// The saved variants of one material as this window knows them.
#[derive(Clone, Debug, Default)]
pub struct SavedVariants {
    /// The variants, empty until the library answered.
    pub list: Rc<[ColorVariant]>,
    /// The library has answered for this material. While `false`, an empty list means "not read
    /// yet".
    pub read: bool,
}

/// What is held of one material; `read_for` and `read_at` belong to the last answer, a failed
/// one included.
#[derive(Default)]
struct Held {
    saved: SavedVariants,
    read_for: Option<u64>,
    read_at: Option<Instant>,
    asked: bool,
}

/// A read to start: the material and the write count it is asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Ask {
    material: String,
    writes: u64,
}

/// What an answer changed, and the read that follows it.
#[derive(Debug, PartialEq, Eq)]
struct Landing {
    changed: bool,
    again: Option<Ask>,
}

/// Who is told that a list changed, with the material's name.
type Listener = Rc<dyn Fn(&MainWindow, &str)>;

#[derive(Default)]
struct SavedLists {
    held: HashMap<String, Held>,
    listeners: Vec<Listener>,
}

fn key_of(material: &str) -> String {
    material_name_key(material.trim())
}

impl SavedLists {
    /// What is held of `material`, and the read that is due.
    fn look(&mut self, material: &str, writes: u64, now: Instant) -> (SavedVariants, Option<Ask>) {
        let held = self.held.entry(key_of(material)).or_default();
        let due = held.read_for != Some(writes)
            || held
                .read_at
                .is_some_and(|at| now.saturating_duration_since(at) > LOOK_AGAIN);
        let ask = (!held.asked && due).then(|| {
            held.asked = true;
            Ask {
                material: material.trim().to_owned(),
                writes,
            }
        });
        (held.saved.clone(), ask)
    }

    /// Takes the answer of `ask`; `writes` is the write count now.
    fn land(
        &mut self,
        ask: &Ask,
        writes: u64,
        now: Instant,
        answer: Result<Vec<ColorVariant>, String>,
    ) -> Landing {
        let held = self.held.entry(key_of(&ask.material)).or_default();
        held.read_for = Some(ask.writes);
        held.read_at = Some(now);
        held.asked = false;
        let changed = match answer {
            Ok(list) => {
                let changed = !held.saved.read || held.saved.list[..] != list[..];
                held.saved = SavedVariants {
                    list: list.into(),
                    read: true,
                };
                changed
            }
            Err(error) => {
                warn!("Saved colors of '{}' could not be read: {error}", ask.material);
                false
            }
        };
        let again = (writes != ask.writes).then(|| {
            held.asked = true;
            Ask {
                material: ask.material.clone(),
                writes,
            }
        });
        Landing { changed, again }
    }

    /// The read of a held material whose list this window has just written, whatever its age.
    fn ask_again(&mut self, material: &str, writes: u64) -> Option<Ask> {
        let held = self.held.get_mut(&key_of(material))?;
        if held.asked {
            return None;
        }
        held.asked = true;
        Some(Ask {
            material: material.trim().to_owned(),
            writes,
        })
    }
}

window_local! {
    static SAVED: SavedLists, holds: |lists| !lists.listeners.is_empty();
}

/// How often a list was read from the library since the process began.
#[cfg(feature = "ui-harness")]
static READS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// How often a list was read from the library; a scenario compares two readings.
#[cfg(feature = "ui-harness")]
#[must_use]
pub fn saved_variant_reads() -> usize {
    READS.load(std::sync::atomic::Ordering::SeqCst)
}

/// Whether no material has a list, held or asked for.
#[cfg(test)]
pub(in crate::gui) fn no_list_is_held() -> bool {
    SAVED.peek(|lists| lists.held.is_empty())
}

/// The saved variants of `material` as the window holds them; a read is started when the list
/// is not read yet, was written since, or is older than five seconds.
#[must_use]
pub fn saved_variants(ui: &MainWindow, material: &str) -> SavedVariants {
    let writes = write_count(material);
    let (saved, ask) = SAVED.with_mut(|lists| lists.look(material, writes, Instant::now()));
    if let Some(ask) = ask {
        read(ui, ask);
    }
    saved
}

/// A write of this window's own landed: reads the material's list again now, if it is held.
pub(in crate::gui) fn saved_variants_changed(ui: &MainWindow, material: &str) {
    let writes = write_count(material);
    if let Some(ask) = SAVED.with_mut(|lists| lists.ask_again(material, writes)) {
        read(ui, ask);
    }
}

/// `listener` runs after a list of this window changed, with the name of its material.
pub(in crate::gui) fn on_saved_variants_change(listener: impl Fn(&MainWindow, &str) + 'static) {
    SAVED.with_mut(|lists| lists.listeners.push(Rc::new(listener)));
}

/// Puts `list` into the window as if the library had answered it.
#[cfg(test)]
pub(in crate::gui) fn hold_saved_variants(
    ui: &MainWindow,
    material: &str,
    list: Vec<ColorVariant>,
) {
    let ask = Ask {
        material: material.to_owned(),
        writes: write_count(material),
    };
    land_list(ui, &ask, Ok(list));
}

fn read(ui: &MainWindow, ask: Ask) {
    let name = ask.material.clone();
    vault_desk::read(
        ui,
        Asked::always(),
        move |vault| {
            #[cfg(feature = "ui-harness")]
            READS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            vault
                .read(|db| user_color_variants(db, &name))
                .map_err(|error| format!("{error:#}"))
        },
        move |ui: &MainWindow, answer| {
            land_list(
                ui,
                &ask,
                settled(answer, "The saved variants could not be read"),
            );
        },
    );
}

fn land_list(ui: &MainWindow, ask: &Ask, answer: Result<Vec<ColorVariant>, String>) {
    let writes = write_count(&ask.material);
    let (landing, listeners) = SAVED.with_mut(|lists| {
        let landing = lists.land(ask, writes, Instant::now(), answer);
        (landing, lists.listeners.clone())
    });
    if let Some(again) = landing.again {
        read(ui, again);
    }
    if landing.changed {
        // A listener looks at the list again, so no borrow is held here.
        for listener in listeners {
            listener(ui, &ask.material);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::window_local;
    use pleochroma::optics::{
        absorption::AbsorptionTensor,
        materials::{AbsorptionUnit, variants::VariantProvenance},
    };
    use std::cell::RefCell;

    fn variant(key: &str, label: &str) -> ColorVariant {
        ColorVariant {
            key: key.to_owned(),
            label: label.to_owned(),
            material: "Sapphire".to_owned(),
            absorption: AbsorptionTensor::isotropic(Vec::new()),
            unit: AbsorptionUnit::PerMm,
            reference_path_mm: 7.0,
            provenance: VariantProvenance::User,
        }
    }

    fn a() -> ColorVariant {
        variant("user.a", "A")
    }

    #[test]
    fn an_unread_list_is_not_an_empty_one() {
        let mut lists = SavedLists::default();
        let t = Instant::now();
        let (saved, ask) = lists.look("Sapphire", 1, t);
        assert!(!saved.read && saved.list.is_empty());
        let ask = ask.expect("an unread list is asked for");
        assert_eq!(
            ask,
            Ask {
                material: "Sapphire".to_owned(),
                writes: 1
            }
        );
        let (saved, again) = lists.look("Sapphire", 1, t);
        assert!(!saved.read && again.is_none());
        assert_eq!(
            lists.land(&ask, 1, t, Ok(Vec::new())),
            Landing {
                changed: true,
                again: None
            }
        );
        let (saved, again) = lists.look(" SAPPHIRE ", 1, t);
        assert!(saved.read && saved.list.is_empty() && again.is_none());
    }

    #[test]
    fn refreshing_the_panel_reads_the_library_once() {
        let mut lists = SavedLists::default();
        let t = Instant::now();
        let step = |n: u32| Duration::from_millis(40) * n;
        let asks: Vec<Ask> = (0..100)
            .filter_map(|n| lists.look("Sapphire", 3, t + step(n)).1)
            .collect();
        assert_eq!(asks.len(), 1);
        let landed = t + Duration::from_secs(4);
        lists.land(&asks[0], 3, landed, Ok(vec![a()]));
        let again = (0..100)
            .filter_map(|n| lists.look("Sapphire", 3, landed + step(n)).1)
            .count();
        assert_eq!(again, 0);
    }

    #[test]
    fn a_read_that_a_write_overtook_is_used_and_asked_again() {
        let mut lists = SavedLists::default();
        let t = Instant::now();
        let ask = lists.look("Sapphire", 1, t).1.expect("asked");
        let landing = lists.land(&ask, 2, t, Ok(vec![a()]));
        assert!(landing.changed);
        let again = landing.again.expect("the write asks for the next read");
        assert_eq!(again.writes, 2);
        let (held, second) = lists.look("Sapphire", 2, t);
        assert_eq!(&held.list[..], [a()]);
        assert!(held.read && second.is_none());
        let both = vec![a(), variant("user.b", "B")];
        let landing = lists.land(&again, 2, t, Ok(both.clone()));
        assert!(landing.changed && landing.again.is_none());
        assert_eq!(&lists.look("Sapphire", 2, t).0.list[..], &both[..]);
    }

    #[test]
    fn the_same_list_again_is_no_change() {
        let mut lists = SavedLists::default();
        let t = Instant::now();
        let mut at = t;
        let mut ask = lists.look("Sapphire", 1, at).1.expect("asked");
        let mut changes = Vec::new();
        for (round, list) in [vec![a()], vec![a()], vec![variant("user.a", "Other")]]
            .into_iter()
            .enumerate()
        {
            changes.push(lists.land(&ask, 1, at, Ok(list)).changed);
            if round < 2 {
                at += Duration::from_secs(6);
                ask = lists.look("Sapphire", 1, at).1.expect("asked after six seconds");
            }
        }
        assert_eq!(changes, [true, false, true]);
    }

    #[test]
    fn a_list_is_read_again_after_a_write_or_five_seconds() {
        let t = Instant::now();
        let read_once = || {
            let mut lists = SavedLists::default();
            let ask = lists.look("Sapphire", 1, t).1.expect("asked");
            lists.land(&ask, 1, t, Ok(Vec::new()));
            lists
        };
        let mut lists = read_once();
        let after = |ms| t + Duration::from_millis(ms);
        assert!(lists.look("Sapphire", 1, after(4999)).1.is_none());
        assert!(lists.look("Sapphire", 1, after(5000)).1.is_none());
        assert!(lists.look("Sapphire", 1, after(5001)).1.is_some());
        assert!(read_once().look("Sapphire", 2, t).1.is_some());
    }

    #[test]
    fn a_failed_read_keeps_the_list_and_tries_again_later() {
        let t = Instant::now();
        let later = t + Duration::from_secs(6);
        let failed = || Err("disk".to_owned());

        let mut lists = SavedLists::default();
        let ask = lists.look("Sapphire", 1, t).1.expect("asked");
        lists.land(&ask, 1, t, Ok(vec![a()]));
        let ask = lists.look("Sapphire", 2, t).1.expect("the write asks");
        let landing = lists.land(&ask, 2, t, failed());
        assert_eq!(
            landing,
            Landing {
                changed: false,
                again: None
            }
        );
        let (held, again) = lists.look("Sapphire", 2, t);
        assert_eq!(&held.list[..], [a()]);
        assert!(held.read && again.is_none());
        assert!(lists.look("Sapphire", 2, later).1.is_some());

        let mut fresh = SavedLists::default();
        let ask = fresh.look("Sapphire", 2, t).1.expect("asked");
        fresh.land(&ask, 2, t, failed());
        let (held, again) = fresh.look("Sapphire", 2, t);
        assert!(!held.read && held.list.is_empty() && again.is_none());
        assert!(fresh.look("Sapphire", 2, later).1.is_some());

        let mut overtaken = SavedLists::default();
        let ask = overtaken.look("Sapphire", 2, t).1.expect("asked");
        let again = overtaken.land(&ask, 3, t, failed()).again;
        assert_eq!(again.map(|ask| ask.writes), Some(3));
    }

    #[test]
    fn a_landing_refreshes_who_shows_the_list() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let calls = Rc::new(RefCell::new(Vec::new()));
            for _ in 0..2 {
                let calls = Rc::clone(&calls);
                on_saved_variants_change(move |_, name| calls.borrow_mut().push(name.to_owned()));
            }
            let seen = Rc::new(RefCell::new(0));
            let inner = Rc::clone(&seen);
            on_saved_variants_change(move |ui, name| {
                *inner.borrow_mut() = saved_variants(ui, name).list.len();
            });

            let name = "Landing Test Stone";
            let ask = Ask {
                material: name.to_owned(),
                writes: write_count(name),
            };
            land_list(&ui, &ask, Ok(vec![a()]));
            land_list(&ui, &ask, Ok(vec![a()]));
            land_list(&ui, &ask, Err("disk".to_owned()));
            assert_eq!(*calls.borrow(), [name, name]);
            assert_eq!(*seen.borrow(), 1);

            SAVED.with_mut(|lists| {
                assert!(lists.ask_again(name, 1).is_some());
                assert!(lists.ask_again(name, 1).is_none());
                assert!(lists.ask_again("Never Looked At", 1).is_none());
            });
            window_local::release_all();
        });
    }
}
