// SPDX-License-Identifier: GPL-2.0-only
//! The generic block: filters and splits by the labels of one dimension.

use super::{Outcome, PipelineCtx, PipelineState};
use crate::model::{Availability, Label, LevelInfo};
use crate::param::DimRef;
use crate::registry::{DimHandle, Registry};
use crate::{Error, Result};
use regex::Regex;
use std::collections::{HashMap, HashSet};

/// Keeps the bytes whose label in the dimension `by` is selected. With
/// `split`, their labels also become a tree level.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub enabled: bool,
    pub by: DimRef,
    pub filter: Selection,
    pub split: bool,
}

/// Labels to keep. Items are compared with the whole text of a label (see
/// [`Label::text`]); patterns match anywhere in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selection {
    /// Labels that are new after a rebuild are left out.
    Only(Vec<String>),
    /// Labels that are new after a rebuild are kept.
    AllExcept(Vec<String>),
    /// A regular expression.
    Matching(String),
    NotMatching(String),
}

impl Block {
    /// Neither filters nor splits. It can still color.
    pub fn new(by: DimRef) -> Self {
        Block {
            enabled: true,
            by,
            filter: Selection::everything(),
            split: false,
        }
    }

    pub fn filter_by(by: DimRef, filter: Selection) -> Self {
        Block {
            filter,
            ..Self::new(by)
        }
    }

    pub fn split_by(by: DimRef) -> Self {
        Block {
            split: true,
            ..Self::new(by)
        }
    }

    pub(super) fn summary(&self, registry: &Registry) -> String {
        let dim = registry.dimension_summary(&self.by);
        let everything = self.filter.is_everything();
        if self.split {
            let filter = match &self.filter {
                _ if everything => String::new(),
                Selection::Only(items) => format!(", only {}", item_list(items)),
                Selection::AllExcept(items) => format!(", except {}", item_list(items)),
                Selection::Matching(re) => format!(", matching {re}"),
                Selection::NotMatching(re) => format!(", not matching {re}"),
            };
            return format!("split by {dim}{filter}");
        }
        match &self.filter {
            _ if everything => format!("{dim}: no filter or split"),
            Selection::Only(items) => format!("keep {dim}: {}", item_list(items)),
            Selection::AllExcept(items) => format!("remove {dim}: {}", item_list(items)),
            Selection::Matching(re) => format!("keep {dim} ~ {re}"),
            Selection::NotMatching(re) => format!("remove {dim} ~ {re}"),
        }
    }

    pub(super) fn apply(&self, ctx: &mut PipelineCtx, mut state: PipelineState) -> Result<Outcome> {
        let registry = ctx.registry.clone();
        let dim = registry.create_dimension(&self.by)?;
        let selector = self.filter.compile()?;
        if let Availability::Unavailable(why) = dim.availability(&state) {
            return Ok(Outcome::Unavailable(why));
        }
        if !self.filter.is_everything() {
            self.keep_selected(ctx, &mut state, &dim, &selector)?;
        } else if self.split {
            let fragments = std::mem::take(&mut state.set.fragments);
            state.set.fragments = ctx.label_all(&state, &fragments, &dim)?;
        }
        if self.split {
            state.set.levels.push(LevelInfo {
                name: dim.name.to_owned(),
                dim: dim.dim_ref,
            });
        }
        Ok(Outcome::Done(state))
    }

    /// Cuts the fragments and drops the pieces that aren't selected. With
    /// `split`, the others get their label.
    fn keep_selected(
        &self,
        ctx: &mut PipelineCtx,
        state: &mut PipelineState,
        dim: &DimHandle,
        selector: &Selector,
    ) -> Result<()> {
        let fragments = std::mem::take(&mut state.set.fragments);
        let mut out = Vec::with_capacity(fragments.len());
        let mut known: HashMap<Label, bool> = HashMap::new();
        ctx.cut_all(
            state,
            &fragments,
            &dim.key,
            &*dim.dim,
            |mut piece, label, interner| {
                let keep = match known.get(label) {
                    Some(&k) => k,
                    None => {
                        let k = selector.keeps(&label.text(interner));
                        known.insert(label.clone(), k);
                        k
                    }
                };
                if keep {
                    if self.split {
                        piece.labels.push(label.clone());
                    }
                    out.push(piece);
                }
            },
        )?;
        state.set.fragments = out;
        Ok(())
    }
}

/// The items of a selection, shortened for one line.
fn item_list(items: &[String]) -> String {
    const SHOWN: usize = 4;
    match items {
        [] => "nothing".into(),
        _ if items.len() > SHOWN => format!(
            "{}, +{} more",
            items[..SHOWN - 1].join(", "),
            items.len() - (SHOWN - 1)
        ),
        _ => items.join(", "),
    }
}

impl Selection {
    /// Keeps every label: no filter.
    pub fn everything() -> Self {
        Selection::AllExcept(Vec::new())
    }

    /// Whether it is [`Selection::everything`].
    pub fn is_everything(&self) -> bool {
        matches!(self, Selection::AllExcept(items) if items.is_empty())
    }

    /// Fails if a regular expression is invalid.
    pub fn compile(&self) -> Result<Selector> {
        let items = |items: &[String]| Matcher::Items(items.iter().cloned().collect());
        let regex = |p: &str| {
            Regex::new(p)
                .map(Matcher::Regex)
                .map_err(|e| Error::param("filter", e.to_string()))
        };
        let (matcher, keep) = match self {
            Selection::Only(list) => (items(list), true),
            Selection::AllExcept(list) => (items(list), false),
            Selection::Matching(p) => (regex(p)?, true),
            Selection::NotMatching(p) => (regex(p)?, false),
        };
        Ok(Selector { matcher, keep })
    }
}

/// A [`Selection`] ready to test labels.
pub struct Selector {
    matcher: Matcher,
    /// Whether matching labels are kept or removed.
    keep: bool,
}

enum Matcher {
    Items(HashSet<String>),
    Regex(Regex),
}

impl Selector {
    /// Whether bytes with this label (see [`Label::text`]) stay.
    pub fn keeps(&self, label: &str) -> bool {
        let matches = match &self.matcher {
            Matcher::Items(items) => items.contains(label),
            Matcher::Regex(re) => re.is_match(label),
        };
        matches == self.keep
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_match_exactly() {
        let items = || vec!["vendor".into(), "src/a".into()];
        let only = Selection::Only(items()).compile().unwrap();
        let except = Selection::AllExcept(items()).compile().unwrap();
        for (label, selected) in [
            ("vendor", true),
            ("vendor/x/y.c", false),
            ("vendor2", false),
            ("src", false),
            ("src/a", true),
            ("src/a/b.c", false),
            ("x/vendor", false),
            ("", false),
        ] {
            assert_eq!(only.keeps(label), selected, "{label}");
            assert_eq!(except.keeps(label), !selected, "{label}");
        }
    }

    #[test]
    fn patterns_match_anywhere() {
        let keep = Selection::Matching("_isr$".into()).compile().unwrap();
        let drop = Selection::NotMatching("_isr$".into()).compile().unwrap();
        assert!(keep.keeps("uart_isr") && !keep.keeps("isr_uart"));
        assert!(!drop.keeps("uart_isr") && drop.keeps("isr_uart"));
        assert!(Selection::Matching("(".into()).compile().is_err());
    }
}
