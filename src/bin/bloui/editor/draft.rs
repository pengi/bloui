// SPDX-License-Identifier: GPL-2.0-only
//! A block while it is edited.

use bloui::param::DimRef;
use bloui::pipeline::{Block, Selection};

/// The block as last made by hand, and the dimension it has now. They
/// differ after a change of a parameter that renames the labels, like
/// `drop`: the items of the block are then translated by
/// [`bloui::engine::Runner::regroup`]. Every translation starts from the
/// block made by hand, so stepping a parameter back gives its items again.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    made: Block,
    by: DimRef,
}

impl Draft {
    pub fn new(block: Block) -> Self {
        Draft {
            by: block.by.clone(),
            made: block,
        }
    }

    pub fn made(&self) -> &Block {
        &self.made
    }

    pub fn by(&self) -> &DimRef {
        &self.by
    }

    /// Whether the items of the block have to be translated.
    pub fn is_translated(&self) -> bool {
        self.made.by != self.by
    }

    /// Change the dimension or its parameters. Items of another dimension
    /// name other labels, so that keeps everything.
    pub fn set_by(&mut self, by: DimRef) {
        if by.id != self.by.id {
            self.made.by = by.clone();
            self.made.filter = Selection::everything();
        }
        self.by = by;
    }

    /// Take a selection made by hand from labels of `by`.
    pub fn select(&mut self, by: DimRef, filter: Selection) {
        self.made.by = by;
        self.made.filter = filter;
    }

    pub fn set_split(&mut self, split: bool) {
        self.made.split = split;
    }

    /// The filter for the labels of [`Self::by`], given the translation of
    /// this or an earlier draft with the same dimensions.
    pub fn filter(&self, translated: Selection) -> Selection {
        if self.is_translated() {
            translated
        } else {
            self.made.filter.clone()
        }
    }

    /// The block to put in the pipeline.
    pub fn finish(self, translated: Selection) -> Block {
        Block {
            filter: self.filter(translated),
            by: self.by,
            ..self.made
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bloui::engine::Runner;
    use bloui::param::ParamValue;
    use bloui::pipeline::{OpenFile, Pipeline};
    use bloui::registry::Registry;
    use std::sync::Arc;

    fn by(drop: i64) -> DimRef {
        let by = DimRef::new("compile-unit");
        match drop {
            0 => by,
            n => by.with("drop", ParamValue::Int(n)),
        }
    }

    #[test]
    fn stepping_a_parameter_back_restores_the_items() {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cortexm/fw.elf");
        let pipeline: Pipeline = [OpenFile::new(file)].into_iter().collect();
        let mut runner = Runner::new(Arc::new(Registry::builtin()));
        let mut block = |draft: &Draft| {
            let filter = runner.regroup(&pipeline, 1, draft.made(), draft.by());
            draft.clone().finish(filter.unwrap())
        };
        let only = |items: &[&str]| Selection::Only(items.iter().map(|&i| i.into()).collect());

        let original = Block::filter_by(by(0), only(&["hal/gpio.c", "not/here.c"]));
        let mut draft = Draft::new(original.clone());
        draft.set_by(by(1));
        assert_eq!(block(&draft), Block::filter_by(by(1), only(&["hal"])));
        draft.set_by(by(2));
        draft.set_by(by(0));
        assert_eq!(block(&draft), original);

        // A selection made while grouped is the new start.
        draft.set_by(by(1));
        draft.select(by(1), only(&["hal"]));
        draft.set_by(by(0));
        let grown = only(&["hal/clock.c", "hal/gpio.c"]);
        assert_eq!(block(&draft), Block::filter_by(by(0), grown));
    }

    #[test]
    fn another_dimension_keeps_everything() {
        let mut block = Block::filter_by(by(1), Selection::Only(vec!["hal".into()]));
        block.split = true;
        let mut draft = Draft::new(block);
        draft.set_by(DimRef::new("section"));
        assert!(!draft.is_translated());
        assert_eq!(
            draft.finish(Selection::everything()),
            Block::split_by(DimRef::new("section"))
        );
    }
}
