//! Which lines of a long list have widgets, and where the others would be.
//!
//! Raven's own virtual lists hold plain text. The transcript's rows are trees
//! of widgets, so it keeps those of the lines near the viewport and stands
//! spacers in for the rest. This is the arithmetic: heights, positions and
//! ranges, with no widget in it.

use std::collections::HashMap;
use std::hash::Hash;
use std::ops::Range;

/// A line's height as it was drawn, and the width it was drawn at.
#[derive(Clone, Copy)]
struct Measured {
    width: f32,
    height: f32,
}

pub struct VirtualList<K> {
    gap: f32,
    width: f32,
    keys: Vec<K>,
    /// Every key's place in `keys`.
    places: HashMap<K, usize>,
    estimates: Vec<f32>,
    measured: HashMap<K, Measured>,
    /// `tops[n]` is where line `n` starts; one more than there are lines.
    tops: Vec<f32>,
}

impl<K: Clone + Eq + Hash> VirtualList<K> {
    pub fn new(gap: f32) -> Self {
        Self {
            gap,
            width: 0.0,
            keys: Vec::new(),
            places: HashMap::new(),
            estimates: Vec::new(),
            measured: HashMap::new(),
            tops: vec![0.0],
        }
    }

    /// Another list: nothing measured before says anything about it.
    pub fn clear(&mut self) {
        self.keys.clear();
        self.places.clear();
        self.estimates.clear();
        self.measured.clear();
        self.tops = vec![0.0];
    }

    /// The lines there are now, in order, each with a guess at its height.
    /// Heights measured before are kept.
    pub fn set_lines(&mut self, lines: impl IntoIterator<Item = (K, f32)>) {
        (self.keys, self.estimates) = lines.into_iter().unzip();
        self.places = self
            .keys
            .iter()
            .enumerate()
            .map(|(at, key)| (key.clone(), at))
            .collect();
        let places = &self.places;
        self.measured.retain(|key, _| places.contains_key(key));
        self.place();
    }

    pub fn set_width(&mut self, width: f32) {
        if self.width != width {
            self.width = width;
            self.place();
        }
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn key(&self, at: usize) -> Option<&K> {
        self.keys.get(at)
    }

    pub fn find(&self, key: &K) -> Option<usize> {
        self.places.get(key).copied()
    }

    pub fn top(&self, at: usize) -> f32 {
        self.tops.get(at).copied().unwrap_or(0.0)
    }

    fn height(&self, at: usize) -> f32 {
        match self.measured.get(&self.keys[at]) {
            // A height at another width is still a better guess than the
            // estimate: text that wraps keeps about the same area.
            Some(measured) if measured.width > 0.0 && self.width > 0.0 => {
                if (measured.width - self.width).abs() < 0.5 {
                    measured.height
                } else {
                    (measured.height * measured.width / self.width).max(1.0)
                }
            }
            Some(measured) => measured.height,
            None => self.estimates[at],
        }
    }

    fn place(&mut self) {
        let mut tops = Vec::with_capacity(self.keys.len() + 1);
        let mut top = 0.0;
        tops.push(top);
        for at in 0..self.keys.len() {
            top += self.height(at) + self.gap;
            tops.push(top);
        }
        self.tops = tops;
    }

    /// Takes the heights lines were drawn with. True if any line moved.
    pub fn measure(&mut self, heights: impl IntoIterator<Item = (K, f32)>) -> bool {
        let mut moved = false;
        for (key, height) in heights {
            let Some(at) = self.find(&key) else {
                continue;
            };
            moved |= (self.height(at) - height).abs() > 0.5;
            self.measured.insert(
                key,
                Measured {
                    width: self.width,
                    height,
                },
            );
        }
        if moved {
            self.place();
        }
        moved
    }

    /// The line at `y`, or the nearest.
    pub fn at(&self, y: f32) -> Option<usize> {
        if self.keys.is_empty() {
            return None;
        }
        // The first line that ends below `y`.
        let at = self.tops[1..].partition_point(|end| *end - self.gap <= y);
        Some(at.min(self.keys.len() - 1))
    }

    /// The lines that show anything between `from` and `to`.
    pub fn range(&self, from: f32, to: f32) -> Range<usize> {
        if self.keys.is_empty() || to < from {
            return 0..0;
        }
        let start = self.at(from).unwrap_or(0);
        let end = self.tops[..self.keys.len()].partition_point(|top| *top < to);
        start..end.max(start + 1)
    }

    /// How tall one spacer is that stands in for these lines. The list's own
    /// gap still comes before and after it.
    pub fn span(&self, lines: Range<usize>) -> f32 {
        (self.top(lines.end) - self.top(lines.start) - self.gap).max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(count: usize) -> VirtualList<usize> {
        let mut list = VirtualList::new(10.0);
        list.set_width(100.0);
        list.set_lines((0..count).map(|n| (n, 40.0)));
        list
    }

    #[test]
    fn a_range_holds_the_lines_on_screen_and_no_more() {
        let list = list(1000);
        assert_eq!(list.top(3), 150.0);
        // 100..300 cuts lines 2 (100..140) to 5 (250..290).
        assert_eq!(list.range(100.0, 300.0), 2..6);
        assert_eq!(list.range(-50.0, 45.0), 0..1);
        // Past the end the last line stays, so the list is never empty.
        assert_eq!(list.range(1e9, 1e9 + 1.0), 999..1000);
    }

    #[test]
    fn spacers_and_lines_add_up_to_the_whole_list() {
        let list = list(50);
        let shown = list.range(400.0, 900.0);
        let before = list.span(0..shown.start) + 10.0;
        let lines = shown.len() as f32 * 50.0;
        let after = list.span(shown.end..50);
        assert_eq!(before + lines + after, list.span(0..50));
    }

    #[test]
    fn a_measured_height_moves_the_lines_after_it() {
        let mut list = list(10);
        assert!(list.measure([(2, 140.0)]));
        assert_eq!((list.top(2), list.top(3)), (100.0, 250.0));
        assert!(!list.measure([(2, 140.2)]), "the same but for rounding");
    }

    #[test]
    fn heights_survive_new_lines_and_a_new_width() {
        let mut list = list(3);
        list.measure([(1, 200.0)]);
        list.set_lines([(7, 40.0), (0, 40.0), (1, 40.0)]);
        assert_eq!(list.top(3) - list.top(2), 210.0);
        // Half as wide, about twice as tall until it is measured again.
        list.set_width(50.0);
        assert_eq!(list.top(3) - list.top(2), 410.0);
        list.clear();
        assert_eq!(list.len(), 0);
        assert_eq!(list.range(0.0, 100.0), 0..0);
    }
}
