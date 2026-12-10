//! A set of byte ranges on a drive, kept sorted and merged.

use std::collections::BTreeMap;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Ranges(BTreeMap<u64, u64>);

impl Ranges {
    /// Adds `[start, end)`, merging it with ranges it overlaps or touches.
    pub fn add(&mut self, mut start: u64, mut end: u64) {
        if start >= end {
            return;
        }
        if let Some((&s, &e)) = self.0.range(..=start).next_back()
            && e >= start
        {
            start = s;
            end = end.max(e);
            self.0.remove(&s);
        }
        let inside: Vec<(u64, u64)> = self.0.range(start..=end).map(|(&s, &e)| (s, e)).collect();
        for (s, e) in inside {
            end = end.max(e);
            self.0.remove(&s);
        }
        self.0.insert(start, end);
    }

    /// Takes `[start, end)` out of the set.
    pub fn remove(&mut self, start: u64, end: u64) {
        if start >= end {
            return;
        }
        for (s, e) in self.overlapping(start, end) {
            self.0.remove(&s);
            if s < start {
                self.0.insert(s, start);
            }
            if e > end {
                self.0.insert(end, e);
            }
        }
    }

    fn overlapping(&self, start: u64, end: u64) -> Vec<(u64, u64)> {
        let mut v = Vec::new();
        if let Some((&s, &e)) = self.0.range(..start).next_back()
            && e > start
        {
            v.push((s, e));
        }
        v.extend(self.0.range(start..end).map(|(&s, &e)| (s, e)));
        v
    }

    /// The parts of `[start, end)` that are in the set, in order.
    pub fn clip(&self, start: u64, end: u64) -> Vec<(u64, u64)> {
        if start >= end {
            return Vec::new();
        }
        self.overlapping(start, end)
            .into_iter()
            .map(|(s, e)| (s.max(start), e.min(end)))
            .collect()
    }

    /// How many bytes of `[start, end)` are in the set.
    pub fn amount_in(&self, start: u64, end: u64) -> u64 {
        self.clip(start, end).iter().map(|(s, e)| e - s).sum()
    }

    /// If `pos` is inside a range, where that range ends.
    pub fn covering(&self, pos: u64) -> Option<u64> {
        self.0
            .range(..=pos)
            .next_back()
            .and_then(|(_, &e)| (e > pos).then_some(e))
    }

    /// Where the first range starting at or after `pos` begins.
    pub fn next_start(&self, pos: u64) -> Option<u64> {
        self.0.range(pos..).next().map(|(&s, _)| s)
    }

    pub fn first(&self) -> Option<(u64, u64)> {
        self.0.iter().next().map(|(&s, &e)| (s, e))
    }

    pub fn total(&self) -> u64 {
        self.0.iter().map(|(s, e)| e - s).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (u64, u64)> + '_ {
        self.0.iter().map(|(&s, &e)| (s, e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(r: &Ranges) -> Vec<(u64, u64)> {
        r.iter().collect()
    }

    #[test]
    fn adds_and_merges() {
        let mut r = Ranges::default();
        r.add(10, 20);
        r.add(30, 40);
        r.add(20, 25); // touches the first
        assert_eq!(list(&r), vec![(10, 25), (30, 40)]);
        r.add(5, 35); // swallows both
        assert_eq!(list(&r), vec![(5, 40)]);
        r.add(50, 50); // empty: ignored
        assert_eq!(r.total(), 35);
    }

    #[test]
    fn removes_parts() {
        let mut r = Ranges::default();
        r.add(0, 100);
        r.remove(10, 20);
        r.remove(90, 200);
        assert_eq!(list(&r), vec![(0, 10), (20, 90)]);
        r.remove(0, 10);
        assert_eq!(list(&r), vec![(20, 90)]);
    }

    #[test]
    fn lookups() {
        let mut r = Ranges::default();
        r.add(10, 20);
        r.add(40, 50);
        assert_eq!(r.covering(15), Some(20));
        assert_eq!(r.covering(20), None);
        assert_eq!(r.next_start(21), Some(40));
        assert_eq!(r.clip(15, 45), vec![(15, 20), (40, 45)]);
        assert_eq!(r.amount_in(0, 100), 20);
        assert_eq!(r.amount_in(18, 42), 4);
    }
}
