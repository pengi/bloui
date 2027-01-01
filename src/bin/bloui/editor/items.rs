// SPDX-License-Identifier: GPL-2.0-only
//! The items of a block as its dialog lists them, without widgets.

use super::selection::{self, Storage, matches_search};
use bloui::engine::{Preview, PreviewItem};
use bloui::model::{Metric, Sizes};
use bloui::param::DimRef;
use bloui::pipeline::Selection;
use std::collections::{HashMap, HashSet};

/// A row of the list. Its texts are looked up in [`Items`], so a row stays
/// the same when sizes change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Item(String),
    /// A symbol inside an expanded item.
    Member {
        item: String,
        label: String,
    },
    /// The members that the preview leaves out.
    More {
        item: String,
    },
}

impl Row {
    /// The item that the row is, or belongs to.
    pub fn item(&self) -> &str {
        match self {
            Row::Item(item) | Row::Member { item, .. } | Row::More { item } => item,
        }
    }
}

pub enum Item {
    Present(PreviewItem),
    /// Selected at some time, but not in this build.
    Missing(String),
}

impl Item {
    pub fn label(&self) -> &str {
        match self {
            Item::Present(i) => &i.label,
            Item::Missing(label) => label,
        }
    }

    pub fn size(&self) -> Option<u64> {
        match self {
            Item::Present(i) => Some(size(i.sizes)),
            Item::Missing(_) => None,
        }
    }

    fn members(&self) -> &[(String, Sizes)] {
        match self {
            Item::Present(i) => &i.members,
            Item::Missing(_) => &[],
        }
    }

    pub fn can_expand(&self) -> bool {
        !self.members().is_empty()
    }

    fn hidden_members(&self) -> usize {
        match self {
            Item::Present(i) => i.member_count - i.members.len(),
            Item::Missing(_) => 0,
        }
    }

    /// Whether any of its bytes take space in `storage`. `None` if that is
    /// unknown.
    fn is_stored_in(&self, storage: Storage) -> Option<bool> {
        match self {
            Item::Present(i) => {
                let mut places = i.placement.iter();
                Some(places.any(|(p, sizes)| !sizes.is_zero() && storage.holds(p)))
            }
            Item::Missing(_) => None,
        }
    }
}

pub fn size(sizes: Sizes) -> u64 {
    sizes.get(Metric::Size)
}

/// The items that reach a block, biggest first, then the missing ones.
pub struct Items {
    items: Vec<Item>,
    index: HashMap<String, usize>,
    /// Of all bytes that reach the block.
    pub total: u64,
    pub biggest: u64,
}

impl Items {
    fn new(preview: Preview, missing: impl Iterator<Item = String>) -> Self {
        let present = preview.items.into_iter().map(Item::Present);
        let items: Vec<Item> = present.chain(missing.map(Item::Missing)).collect();
        let index = items.iter().enumerate();
        Items {
            index: index.map(|(i, x)| (x.label().to_owned(), i)).collect(),
            total: size(preview.input),
            biggest: items.iter().filter_map(Item::size).max().unwrap_or(0),
            items,
        }
    }

    pub fn labels(&self) -> Vec<&str> {
        self.items.iter().map(Item::label).collect()
    }

    pub fn get(&self, label: &str) -> Option<&Item> {
        self.index.get(label).map(|&i| &self.items[i])
    }

    /// The label and size of a row.
    pub fn text(&self, row: &Row) -> Option<(String, Option<u64>)> {
        let item = self.get(row.item())?;
        Some(match row {
            Row::Item(label) => (label.clone(), item.size()),
            Row::Member { label, .. } => {
                let (_, sizes) = item.members().iter().find(|(l, _)| l == label)?;
                (label.clone(), Some(size(*sizes)))
            }
            Row::More { .. } => (format!("+{} more", item.hidden_members()), None),
        })
    }

    /// Whether the program is run by an operating system.
    pub fn is_hosted(&self) -> bool {
        self.items.iter().any(|item| match item {
            Item::Present(i) => i.placement.iter().any(|(p, _)| selection::is_hosted(p)),
            Item::Missing(_) => false,
        })
    }

    /// The selection of exactly what takes space in `storage`. Missing
    /// items stay as they are in `select`.
    pub fn stored_in(&self, storage: Storage, select: &Selection) -> Selection {
        let keeps = selection::keeps(select);
        selection::NewItems::Hide.select(&self.labels(), |label| {
            let stored = self.get(label).and_then(|i| i.is_stored_in(storage));
            stored.unwrap_or_else(|| keeps(label))
        })
    }
}

/// What can be listed.
pub enum Content {
    /// The first preview is not there yet.
    Waiting,
    /// The block can't run, for this reason.
    Blocked(String),
    Ready(Items),
}

/// What the dialog shows: a filter, and the items it was made for.
pub struct Listing {
    /// The dimension that the items are labels of. The draft can be ahead.
    pub by: DimRef,
    pub filter: Selection,
    pub content: Content,
}

impl Listing {
    pub fn new(by: DimRef, filter: Selection) -> Self {
        Listing {
            by,
            filter,
            content: Content::Waiting,
        }
    }

    pub fn items(&self) -> Option<&Items> {
        match &self.content {
            Content::Ready(items) => Some(items),
            Content::Waiting | Content::Blocked(_) => None,
        }
    }

    /// Take over a new preview. Missing items stay listed after they are
    /// unchecked, so that they can be checked again.
    pub fn update(&mut self, by: DimRef, filter: Selection, preview: Result<Preview, String>) {
        let content = match preview {
            Err(why) => Content::Blocked(why),
            Ok(preview) => {
                let labels = preview.items.iter().map(|i| i.label.as_str()).collect();
                let mut missing = selection::missing(&filter, &labels);
                let before = self.items().filter(|_| self.by == by);
                for item in before.iter().flat_map(|b| &b.items) {
                    if let Item::Missing(label) = item
                        && !labels.contains(label.as_str())
                        && !missing.contains(label)
                    {
                        missing.push(label.clone());
                    }
                }
                Content::Ready(Items::new(preview, missing.into_iter()))
            }
        };
        *self = Listing {
            by,
            filter,
            content,
        };
    }

    /// The bytes that the filter keeps.
    pub fn kept(&self) -> u64 {
        let keeps = selection::keeps(&self.filter);
        let items = self.items().map_or(&[][..], |i| &i.items);
        let kept = items.iter().filter(|i| keeps(i.label()));
        kept.filter_map(Item::size).sum()
    }

    /// The items that match the search, with the members of open ones. What
    /// a pattern finds comes first.
    pub fn rows(&self, search: &str, open: &HashSet<String>) -> Vec<Row> {
        let Some(items) = self.items() else {
            return Vec::new();
        };
        let mut shown: Vec<&Item> = items
            .items
            .iter()
            .filter(|i| matches_search(i.label(), search))
            .collect();
        let found_are_kept = match &self.filter {
            Selection::Matching(_) => Some(true),
            Selection::NotMatching(_) => Some(false),
            Selection::Only(_) | Selection::AllExcept(_) => None,
        };
        if let Some(found) = found_are_kept {
            let keeps = selection::keeps(&self.filter);
            shown.sort_by_key(|i| keeps(i.label()) != found);
        }
        let mut rows = Vec::new();
        for item in shown {
            let name = || item.label().to_owned();
            rows.push(Row::Item(name()));
            if !open.contains(item.label()) {
                continue;
            }
            rows.extend(item.members().iter().map(|(label, _)| Row::Member {
                item: name(),
                label: label.clone(),
            }));
            if item.hidden_members() > 0 {
                rows.push(Row::More { item: name() });
            }
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sizes(bytes: u64) -> Sizes {
        Sizes {
            file: bytes,
            ..Sizes::default()
        }
    }

    fn item(label: &str, place: &str, members: &[&str], member_count: usize) -> PreviewItem {
        PreviewItem {
            label: label.into(),
            sizes: sizes(10),
            kept: true,
            placement: vec![(place.into(), sizes(10))],
            addresses: None,
            members: members
                .iter()
                .map(|m| ((*m).to_owned(), sizes(5)))
                .collect(),
            member_count,
        }
    }

    fn preview() -> Result<Preview, String> {
        Ok(Preview {
            input: sizes(30),
            kept: sizes(30),
            items: vec![
                item("src", "flash", &["a", "b"], 7),
                item("lib", "RAM", &["c"], 1),
                item("x", "flash > RAM", &[], 0),
            ],
        })
    }

    fn only(items: &[&str]) -> Selection {
        Selection::Only(items.iter().map(|&i| i.into()).collect())
    }

    fn listing(filter: Selection) -> Listing {
        let by = DimRef::new("compile-unit");
        let mut l = Listing::new(by.clone(), filter.clone());
        l.update(by, filter, preview());
        l
    }

    fn names(l: &Listing, search: &str, open: &[&str]) -> Vec<String> {
        let open = open.iter().map(|s| (*s).to_owned()).collect();
        let rows = l.rows(search, &open);
        let items = l.items().unwrap();
        rows.iter().map(|r| items.text(r).unwrap().0).collect()
    }

    #[test]
    fn rows_of_open_items() {
        let l = listing(Selection::everything());
        assert_eq!(names(&l, "", &[]), ["src", "lib", "x"]);
        let open = names(&l, "", &["src", "x"]);
        assert_eq!(open, ["src", "a", "b", "+5 more", "lib", "x"]);
        assert_eq!(names(&l, "LI", &["src", "lib"]), ["lib", "c"]);
        let items = l.items().unwrap();
        assert!(items.get("src").unwrap().can_expand());
        assert!(!items.get("x").unwrap().can_expand());
    }

    #[test]
    fn a_pattern_puts_what_it_finds_first() {
        let l = listing(Selection::Matching("i".into()));
        assert_eq!(names(&l, "", &[]), ["lib", "src", "x"]);
        assert_eq!(l.kept(), 10);
        let l = listing(Selection::NotMatching("i".into()));
        assert_eq!(names(&l, "", &[]), ["lib", "src", "x"]);
        assert_eq!(l.kept(), 20);
    }

    #[test]
    fn missing_items_stay_listed_when_unchecked() {
        let mut l = listing(only(&["gone", "lib"]));
        assert_eq!(names(&l, "", &[]), ["src", "lib", "x", "gone"]);
        assert_eq!(l.kept(), 10);
        l.update(l.by.clone(), only(&["lib"]), preview());
        assert_eq!(names(&l, "", &[]), ["src", "lib", "x", "gone"]);
        l.update(DimRef::new("section"), only(&["lib"]), preview());
        assert_eq!(names(&l, "", &[]), ["src", "lib", "x"]);
    }

    #[test]
    fn selecting_by_storage() {
        let l = listing(only(&["gone"]));
        let items = l.items().unwrap();
        let select = |storage| items.stored_in(storage, &l.filter);
        assert_eq!(select(Storage::Flash), only(&["src", "x", "gone"]));
        assert_eq!(select(Storage::Ram), only(&["lib", "x", "gone"]));
    }
}
