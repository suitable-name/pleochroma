//! Which deliveries a harness has parked and what landed after release.

#[derive(Debug)]
enum Holding {
    Open,
    Next,
    Through(u64),
}

#[derive(Debug)]
pub(super) struct Desk {
    holding: Holding,
    held: Option<u64>,
    parked: Vec<u64>,
    landed: Vec<(u64, bool)>,
    generation: u64,
}

impl Desk {
    pub(super) const fn new() -> Self {
        Self {
            holding: Holding::Open,
            held: None,
            parked: Vec::new(),
            landed: Vec::new(),
            generation: 0,
        }
    }

    pub(super) fn hold_next(&mut self) {
        self.generation += 1;
        self.holding = Holding::Next;
        self.held = None;
        self.parked.clear();
        self.landed.clear();
    }

    pub(super) const fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) const fn request(&self) -> Option<u64> {
        self.held
    }

    pub(super) const fn open(&mut self, id: u64) {
        if matches!(self.holding, Holding::Next) {
            self.holding = Holding::Through(id);
            self.held = Some(id);
        }
    }

    pub(super) fn arrive(&mut self, id: u64) -> bool {
        let held = self.waits(id);
        if held {
            self.parked.push(id);
        }
        held
    }

    pub(super) const fn waits(&self, id: u64) -> bool {
        match self.holding {
            Holding::Open => false,
            Holding::Next => true,
            Holding::Through(through) => id <= through,
        }
    }

    pub(super) const fn waits_in(&self, generation: u64, id: u64) -> bool {
        self.generation == generation && self.waits(id)
    }

    pub(super) fn finish(&mut self, generation: u64, id: u64, kept: Option<bool>) {
        if self.generation != generation {
            return;
        }
        match kept {
            Some(kept) => self.land(id, kept),
            None => self.leave(id),
        }
    }

    pub(super) fn land(&mut self, id: u64, kept: bool) {
        self.leave(id);
        self.landed.push((id, kept));
    }

    pub(super) fn leave(&mut self, id: u64) {
        if let Some(index) = self.parked.iter().position(|&parked| parked == id) {
            self.parked.remove(index);
        }
    }

    pub(super) const fn release(&mut self) {
        self.holding = Holding::Open;
    }

    pub(super) const fn release_for(&mut self, generation: u64) {
        if self.generation == generation {
            self.release();
        }
    }

    pub(super) fn parked(&self) -> usize {
        self.parked.iter().filter(|&&id| Some(id) == self.held).count()
    }

    pub(super) fn kept(&self) -> Vec<bool> {
        self.landed
            .iter()
            .filter_map(|&(id, kept)| (Some(id) == self.held).then_some(kept))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::Desk;

    #[test]
    fn an_older_answer_is_held_and_not_counted() {
        let mut desk = Desk::new();
        desk.hold_next();
        assert!(desk.arrive(4));
        assert_eq!(desk.parked(), 0);
        desk.open(7);
        assert!(desk.arrive(7));
        assert_eq!(desk.parked(), 1);
        assert!(!desk.arrive(8));
        desk.release();
        assert!(!desk.waits(4));
        assert!(!desk.waits(7));
        desk.land(4, true);
        desk.land(7, false);
        assert_eq!(desk.kept(), [false]);
        assert_eq!(desk.parked(), 0);
    }

    #[test]
    fn a_landed_or_lost_answer_no_longer_waits() {
        let mut desk = Desk::new();
        desk.hold_next();
        desk.open(7);
        assert!(desk.arrive(7));
        assert!(desk.arrive(7));
        assert_eq!(desk.parked(), 2);
        desk.leave(7);
        assert_eq!(desk.parked(), 1);
        desk.land(7, true);
        assert_eq!(desk.parked(), 0);
        assert_eq!(desk.kept(), [true]);

        let mut fresh = Desk::new();
        fresh.open(3);
        assert!(!fresh.arrive(3));
        fresh.hold_next();
        fresh.open(5);
        fresh.open(6);
        assert!(!fresh.arrive(6));
        assert_eq!(fresh.request(), Some(5));

        desk.hold_next();
        assert_eq!(desk.parked(), 0);
        assert_eq!(desk.kept(), [] as [bool; 0]);
        desk.hold_next();
        desk.release();
        assert!(!desk.arrive(1));
    }

    fn counts(desk: &Desk) -> (usize, Vec<bool>) {
        (desk.parked(), desk.kept())
    }

    #[test]
    fn the_numbers_of_a_hold_are_those_of_its_request_now() {
        let mut desk = Desk::new();
        desk.hold_next();
        assert_eq!(counts(&desk), (0, Vec::new()));
        assert!(desk.arrive(4));
        assert_eq!(counts(&desk), (0, Vec::new()));
        desk.open(5);
        assert_eq!(counts(&desk), (0, Vec::new()));
        assert!(desk.arrive(5));
        assert_eq!(counts(&desk), (1, Vec::new()));
        assert!(desk.arrive(5));
        assert_eq!(counts(&desk), (2, Vec::new()));
        desk.release();
        assert_eq!(counts(&desk), (2, Vec::new()));
        desk.land(5, true);
        assert_eq!(counts(&desk), (1, vec![true]));
        desk.leave(5);
        assert_eq!(counts(&desk), (0, vec![true]));
        desk.land(4, false);
        assert_eq!(counts(&desk), (0, vec![true]));
        desk.hold_next();
        assert_eq!(counts(&desk), (0, Vec::new()));
    }

    #[test]
    fn an_old_hold_cannot_release_a_new_one() {
        let mut desk = Desk::new();
        desk.hold_next();
        let first = desk.generation();
        desk.release_for(first);

        desk.hold_next();
        let second = desk.generation();
        desk.open(3);
        desk.release_for(first);
        assert!(desk.arrive(3));
        assert_eq!(desk.parked(), 1);

        desk.release_for(second);
        assert!(!desk.waits(3));
    }

    #[test]
    fn an_old_delivery_cannot_wait_or_count_under_a_new_hold() {
        let mut desk = Desk::new();
        desk.hold_next();
        desk.open(4);
        let first = desk.generation();
        assert!(desk.arrive(4));

        desk.hold_next();
        let second = desk.generation();
        desk.open(4);
        assert!(desk.arrive(4));
        assert!(!desk.waits_in(first, 4));
        assert!(desk.waits_in(second, 4));

        desk.finish(first, 4, None);
        desk.finish(first, 4, Some(false));
        assert_eq!(desk.parked(), 1);
        assert_eq!(desk.kept(), [] as [bool; 0]);

        desk.release_for(second);
        desk.finish(second, 4, Some(true));
        assert_eq!(desk.parked(), 0);
        assert_eq!(desk.kept(), [true]);
    }
}
