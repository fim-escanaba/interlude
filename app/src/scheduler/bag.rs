//! Picks ads at random, fairly: every enabled ad plays once before any plays
//! again, and the same ad never plays twice in a row, even across a refill.

use std::collections::BTreeSet;

use rand::seq::SliceRandom;
use rand::{Rng, RngExt as _};

#[derive(Debug, Default)]
pub struct ShuffleBag {
    enabled: BTreeSet<i64>,
    /// Still to play this round; drawn from the end.
    remaining: Vec<i64>,
    last: Option<i64>,
}

impl ShuffleBag {
    pub fn new(enabled: impl IntoIterator<Item = i64>) -> Self {
        Self { enabled: enabled.into_iter().collect(), ..Self::default() }
    }

    pub fn len(&self) -> usize {
        self.enabled.len()
    }

    pub fn is_empty(&self) -> bool {
        self.enabled.is_empty()
    }

    /// Replaces the set of enabled ads, keeping the round going: disabled ads
    /// leave it, newly enabled ones join it at a random place.
    pub fn set_enabled<R: Rng + ?Sized>(&mut self, enabled: impl IntoIterator<Item = i64>, rng: &mut R) {
        let enabled: BTreeSet<i64> = enabled.into_iter().collect();
        self.remaining.retain(|id| enabled.contains(id));
        for &id in enabled.difference(&self.enabled) {
            let at = rng.random_range(0..=self.remaining.len());
            self.remaining.insert(at, id);
        }
        self.enabled = enabled;
    }

    /// The next ad, or `None` when none are enabled.
    pub fn draw<R: Rng + ?Sized>(&mut self, rng: &mut R) -> Option<i64> {
        if self.remaining.is_empty() {
            self.refill(rng);
        }
        let id = self.remaining.pop()?;
        self.last = Some(id);
        Some(id)
    }

    fn refill<R: Rng + ?Sized>(&mut self, rng: &mut R) {
        self.remaining = self.enabled.iter().copied().collect();
        self.remaining.shuffle(rng);
        // The first drawn (the last element) mustn't repeat the previous ad.
        let n = self.remaining.len();
        if n > 1 && self.remaining.last() == self.last.as_ref() {
            let other = rng.random_range(0..n - 1);
            self.remaining.swap(other, n - 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use rand::SeedableRng;
    use rand::rngs::SmallRng;

    use super::*;

    #[test]
    fn plays_every_ad_once_per_round() {
        let mut rng = SmallRng::seed_from_u64(1);
        let mut bag = ShuffleBag::new([1, 2, 3, 4, 5]);
        for _ in 0..20 {
            let mut round: Vec<i64> = (0..5).map(|_| bag.draw(&mut rng).unwrap()).collect();
            round.sort();
            assert_eq!(round, [1, 2, 3, 4, 5]);
        }
    }

    #[test]
    fn never_repeats_across_a_refill() {
        for seed in 0..200 {
            let mut rng = SmallRng::seed_from_u64(seed);
            let mut bag = ShuffleBag::new([1, 2]);
            let mut previous = None;
            for _ in 0..50 {
                let id = bag.draw(&mut rng);
                assert_ne!(id, previous, "seed {seed}");
                previous = id;
            }
        }
    }

    #[test]
    fn enabling_and_disabling_updates_the_round() {
        let mut rng = SmallRng::seed_from_u64(7);
        let mut bag = ShuffleBag::new([1, 2, 3]);
        let first = bag.draw(&mut rng).unwrap();
        // Disable one not yet played and enable a new one, mid-round.
        let unplayed = [1, 2, 3].into_iter().find(|&id| id != first).unwrap();
        let enabled: Vec<i64> = [1, 2, 3, 9].into_iter().filter(|&id| id != unplayed).collect();
        bag.set_enabled(enabled, &mut rng);
        let rest: BTreeSet<i64> = (0..2).map(|_| bag.draw(&mut rng).unwrap()).collect();
        let expected: BTreeSet<i64> = [1, 2, 3, 9].into_iter().filter(|&id| id != unplayed && id != first).collect();
        assert_eq!(rest, expected);
        assert_eq!(bag.len(), 3);

        bag.set_enabled([], &mut rng);
        assert!(bag.is_empty());
        assert_eq!(bag.draw(&mut rng), None);
    }

    #[test]
    fn a_single_ad_still_plays() {
        let mut rng = SmallRng::seed_from_u64(3);
        let mut bag = ShuffleBag::new([4]);
        assert_eq!(bag.draw(&mut rng), Some(4));
        assert_eq!(bag.draw(&mut rng), Some(4));
    }
}
