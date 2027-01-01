// SPDX-License-Identifier: GPL-2.0-only
//! The list of stages, and which block colors.

use super::{OpenFile, Stage};

/// The stages of an analysis, and the one block whose labels give the
/// treemap its colors. Every edit keeps the coloring stage a block.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pipeline {
    stages: Vec<Stage>,
    /// Index of the coloring block.
    color: Option<usize>,
}

/// Adds the stages in order, as [`Pipeline::push`] does.
impl<S: Into<Stage>> FromIterator<S> for Pipeline {
    fn from_iter<I: IntoIterator<Item = S>>(stages: I) -> Self {
        let mut p = Pipeline::default();
        for s in stages {
            p.push(s);
        }
        p
    }
}

impl Pipeline {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn stages(&self) -> &[Stage] {
        &self.stages
    }

    /// The index of the coloring block.
    pub fn color(&self) -> Option<usize> {
        self.color
    }

    pub fn open_files(&self) -> impl Iterator<Item = &OpenFile> {
        self.stages.iter().filter_map(|s| match s {
            Stage::Open(o) => Some(o),
            Stage::Block(_) => None,
        })
    }

    pub fn open_files_mut(&mut self) -> impl DoubleEndedIterator<Item = &mut OpenFile> {
        self.stages.iter_mut().filter_map(|s| match s {
            Stage::Open(o) => Some(o),
            Stage::Block(_) => None,
        })
    }

    pub fn push(&mut self, stage: impl Into<Stage>) {
        self.insert(self.stages.len(), stage);
    }

    /// Insert before the stage at `index`.
    pub fn insert(&mut self, index: usize, stage: impl Into<Stage>) {
        self.stages.insert(index, stage.into());
        self.color = self.color.map(|c| if c >= index { c + 1 } else { c });
    }

    /// Put `stage` in place of the one at `index`, which is returned. A
    /// block in place of the coloring block colors.
    pub fn replace(&mut self, index: usize, stage: impl Into<Stage>) -> Stage {
        let old = std::mem::replace(&mut self.stages[index], stage.into());
        if self.color == Some(index) && self.stages[index].block().is_none() {
            self.color = None;
        }
        old
    }

    pub fn remove(&mut self, index: usize) -> Stage {
        self.color = match self.color {
            Some(c) if c == index => None,
            Some(c) if c > index => Some(c - 1),
            c => c,
        };
        self.stages.remove(index)
    }

    /// Move the stage at `from`, so that it is at `to` afterwards.
    pub fn move_stage(&mut self, from: usize, to: usize) {
        let stage = self.stages.remove(from);
        self.stages.insert(to, stage);
        self.color = self.color.map(|c| match c {
            c if c == from => to,
            c if from < c && c <= to => c - 1,
            c if to <= c && c < from => c + 1,
            c => c,
        });
    }

    pub fn set_enabled(&mut self, index: usize, enabled: bool) {
        self.stages[index].set_enabled(enabled);
    }

    /// Let the block at `index` color, or none. Returns whether it was
    /// done: a stage that opens a file can't color.
    pub fn set_color(&mut self, index: Option<usize>) -> bool {
        let valid = index.is_none_or(|i| self.stages.get(i).is_some_and(|s| s.block().is_some()));
        if valid {
            self.color = index;
        }
        valid
    }

    /// Add the stages of `other` at the end. Its coloring block, if it has
    /// one, takes over the color.
    pub fn append(&mut self, other: Pipeline) {
        let offset = self.stages.len();
        for s in other.stages {
            self.push(s);
        }
        if let Some(c) = other.color {
            self.set_color(Some(offset + c));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::param::DimRef;
    use crate::pipeline::{Block, Selection};

    fn level(dim: &str) -> Block {
        Block::split_by(DimRef::new(dim))
    }

    fn filter() -> Block {
        Block::filter_by(DimRef::new("section"), Selection::Only(vec![]))
    }

    /// Splits by a to e, where `color` colors.
    fn five(color: usize) -> Pipeline {
        let mut p: Pipeline = ["a", "b", "c", "d", "e"].map(level).into_iter().collect();
        assert!(p.set_color(Some(color)));
        p
    }

    fn coloring(p: &Pipeline) -> Option<&str> {
        p.color()
            .map(|c| p.stages()[c].block().unwrap().by.id.as_str())
    }

    #[test]
    fn color_follows_insert_and_remove() {
        for i in 0..=5 {
            let mut p = five(2);
            p.insert(i, filter());
            assert_eq!(coloring(&p), Some("c"), "insert at {i}");
        }
        for i in 0..5 {
            let mut p = five(2);
            p.remove(i);
            let want = (i != 2).then_some("c");
            assert_eq!(coloring(&p), want, "remove {i}");
        }
    }

    #[test]
    fn color_follows_moves() {
        for color in 0..5 {
            for from in 0..5 {
                for to in 0..5 {
                    let mut p = five(color);
                    let (moved, want) = (p.stages()[from].clone(), p.stages()[color].clone());
                    p.move_stage(from, to);
                    assert_eq!(p.stages()[to], moved);
                    assert_eq!(p.stages()[p.color().unwrap()], want, "{from} to {to}");
                }
            }
        }
    }

    #[test]
    fn any_block_can_color() {
        let mut p = five(1);
        p.push(filter());
        p.push(Block::new(DimRef::new("x")));
        p.push(OpenFile::new("x.elf"));
        for i in [7, 8] {
            assert!(!p.set_color(Some(i)));
            assert_eq!(coloring(&p), Some("b"));
        }
        for i in 0..7 {
            assert!(p.set_color(Some(i)));
            assert_eq!(p.color(), Some(i));
        }
        p.set_enabled(6, false);
        assert_eq!(p.color(), Some(6));
        assert!(p.set_color(None));
        assert_eq!(p.color(), None);
    }

    #[test]
    fn only_a_block_takes_over_the_color_in_its_place() {
        let mut p = five(1);
        p.replace(1, filter());
        assert_eq!(coloring(&p), Some("section"));
        p.replace(0, OpenFile::new("x.elf"));
        assert_eq!(p.color(), Some(1));
        p.replace(1, OpenFile::new("y.elf"));
        assert_eq!(p.color(), None);
    }

    #[test]
    fn append_takes_over_the_color() {
        let mut p = five(1);
        p.append(["x", "y"].map(level).into_iter().collect());
        assert_eq!(coloring(&p), Some("b"));
        p.append(five(3));
        assert_eq!(p.color(), Some(7 + 3));
    }
}
