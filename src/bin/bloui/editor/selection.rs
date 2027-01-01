// SPDX-License-Identifier: GPL-2.0-only
//! Edits of a selection by check boxes: checked rows are kept.

use bloui::pipeline::Selection;
use std::collections::HashSet;

/// Most items that [`to_pattern`] writes out.
const MAX_PATTERN_ITEMS: usize = 8;

/// What happens to labels that a later build adds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewItems {
    Hide,
    Show,
}

impl NewItems {
    /// `None` for a pattern, which decides by the label.
    pub fn of(select: &Selection) -> Option<Self> {
        match select {
            Selection::Only(_) => Some(NewItems::Hide),
            Selection::AllExcept(_) => Some(NewItems::Show),
            Selection::Matching(_) | Selection::NotMatching(_) => None,
        }
    }

    /// The selection that keeps the labels for which `keeps` is true.
    pub fn select(self, labels: &[&str], keeps: impl Fn(&str) -> bool) -> Selection {
        let listed_are_kept = self == NewItems::Hide;
        let listed = labels.iter().filter(|l| keeps(l) == listed_are_kept);
        let items = listed.map(|l| (*l).to_owned()).collect();
        match self {
            NewItems::Hide => Selection::Only(items),
            NewItems::Show => Selection::AllExcept(items),
        }
    }
}

fn items(select: &Selection) -> &[String] {
    match select {
        Selection::Only(items) | Selection::AllExcept(items) => items,
        Selection::Matching(_) | Selection::NotMatching(_) => &[],
    }
}

/// Whether `select` keeps a label. An invalid pattern keeps none.
pub fn keeps(select: &Selection) -> impl Fn(&str) -> bool {
    let selector = select.compile().ok();
    move |label| selector.as_ref().is_some_and(|s| s.keeps(label))
}

/// The items that are none of `labels`, like those of another build.
pub fn missing(select: &Selection, labels: &HashSet<&str>) -> Vec<String> {
    let mut seen = HashSet::new();
    items(select)
        .iter()
        .filter(|i| !labels.contains(i.as_str()) && seen.insert(i.as_str()))
        .cloned()
        .collect()
}

/// Check or uncheck the rows `changed`. A pattern stays as it is.
pub fn set(select: &Selection, changed: &[&str], keep: bool) -> Selection {
    let mut new = select.clone();
    let (items, listed) = match &mut new {
        Selection::Only(items) => (items, keep),
        Selection::AllExcept(items) => (items, !keep),
        Selection::Matching(_) | Selection::NotMatching(_) => return new,
    };
    if listed {
        let before: HashSet<String> = items.iter().cloned().collect();
        let added = changed.iter().filter(|c| !before.contains(**c));
        items.extend(added.map(|c| (*c).to_owned()));
    } else {
        let changed: HashSet<&str> = changed.iter().copied().collect();
        items.retain(|i| !changed.contains(i.as_str()));
    }
    new
}

/// A pattern for the same rows, or one that keeps everything if that would
/// be long.
pub fn to_pattern(select: &Selection) -> Selection {
    let items = items(select);
    if items.is_empty() || items.len() > MAX_PATTERN_ITEMS {
        return Selection::Matching(String::new());
    }
    let names: Vec<String> = items.iter().map(|i| regex::escape(i)).collect();
    let pattern = format!("^({})$", names.join("|"));
    match select {
        Selection::AllExcept(_) => Selection::NotMatching(pattern),
        _ => Selection::Matching(pattern),
    }
}

/// The rows that a pattern keeps, as items.
pub fn to_items(select: &Selection, labels: &[&str]) -> Selection {
    let keeps = keeps(select);
    let new_items = match select {
        _ if labels.iter().all(|l| keeps(l)) => return Selection::everything(),
        Selection::NotMatching(_) => NewItems::Show,
        _ => NewItems::Hide,
    };
    new_items.select(labels, keeps)
}

/// Where a program is stored, or where it is at runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Storage {
    Flash,
    Ram,
}

impl Storage {
    /// Whether bytes with this `placement` label take space there. Copied
    /// bytes take both.
    pub fn holds(self, placement: &str) -> bool {
        match self {
            Storage::Flash => {
                matches!(
                    placement,
                    "flash" | "flash > RAM" | "image" | "image > memory"
                )
            }
            Storage::Ram => {
                matches!(
                    placement,
                    "RAM" | "flash > RAM" | "memory" | "image > memory"
                )
            }
        }
    }

    pub fn name(self, hosted: bool) -> &'static str {
        match (self, hosted) {
            (Storage::Flash, false) => "Flash",
            (Storage::Flash, true) => "Image",
            (Storage::Ram, false) => "RAM",
            (Storage::Ram, true) => "Memory",
        }
    }
}

/// Whether a `placement` label is one of a program run by an operating
/// system.
pub fn is_hosted(placement: &str) -> bool {
    matches!(placement, "image" | "image > memory" | "memory")
}

/// Whether `label` has every word of `search` in it, in any case.
pub fn matches_search(label: &str, search: &str) -> bool {
    let label = label.to_lowercase();
    search
        .to_lowercase()
        .split_whitespace()
        .all(|word| label.contains(word))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROWS: [&str; 4] = [".text", ".data", ".bss", ".text/a"];

    fn list(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    fn only(items: &[&str]) -> Selection {
        Selection::Only(list(items))
    }

    fn except(items: &[&str]) -> Selection {
        Selection::AllExcept(list(items))
    }

    fn kept(select: &Selection) -> Vec<&'static str> {
        let keeps = keeps(select);
        ROWS.into_iter().filter(|r| keeps(r)).collect()
    }

    #[test]
    fn checking_changes_only_that_row() {
        for start in [only(&[".data"]), except(&[".data"]), only(&[]), except(&[])] {
            for row in ROWS {
                for keep in [false, true] {
                    let s = set(&start, &[row], keep);
                    for r in ROWS {
                        let want = if r == row { keep } else { keeps(&start)(r) };
                        assert_eq!(keeps(&s)(r), want, "{start:?} {row} {keep}");
                    }
                    assert_eq!(NewItems::of(&s), NewItems::of(&start));
                }
            }
        }
        assert_eq!(set(&only(&["a"]), &["a", "b"], true), only(&["a", "b"]));
    }

    #[test]
    fn items_of_other_builds_stay() {
        let select = only(&["gone", ".data", "gone/too"]);
        let labels = ROWS.into_iter().collect();
        assert_eq!(missing(&select, &labels), ["gone", "gone/too"]);
        let s = set(&select, &[".bss"], true);
        assert_eq!(s, only(&["gone", ".data", "gone/too", ".bss"]));
    }

    #[test]
    fn new_items_keep_the_checked_rows() {
        for s in [only(&[".text", ".data"]), except(&[".text"]), except(&[])] {
            for new in [NewItems::Hide, NewItems::Show] {
                let other = new.select(&ROWS, keeps(&s));
                assert_eq!(kept(&other), kept(&s));
                assert_eq!(NewItems::of(&other), Some(new));
            }
        }
    }

    #[test]
    fn patterns_and_back() {
        for s in [only(&[".text"]), except(&[".text", ".bss"]), except(&[])] {
            let p = to_pattern(&s);
            assert_eq!(kept(&p), kept(&s), "{p:?}");
            assert_eq!(kept(&to_items(&p, &ROWS)), kept(&s));
        }
        let p = to_pattern(&only(&[".text"]));
        assert_eq!(p, Selection::Matching(r"^(\.text)$".into()));
        let p = Selection::NotMatching("bss".into());
        assert_eq!(to_items(&p, &ROWS), except(&[".bss"]));
    }

    #[test]
    fn storage() {
        for (label, flash, ram) in [
            ("flash", true, false),
            ("flash > RAM", true, true),
            ("RAM", false, true),
            ("image", true, false),
            ("image > memory", true, true),
            ("memory", false, true),
            ("not loaded", false, false),
        ] {
            assert_eq!(Storage::Flash.holds(label), flash, "{label}");
            assert_eq!(Storage::Ram.holds(label), ram, "{label}");
        }
    }

    #[test]
    fn search_words() {
        assert!(matches_search("drv_UART_init", "uart"));
        assert!(matches_search("drv_uart_init", "init DRV"));
        assert!(!matches_search("drv_uart_init", "init spi"));
        assert!(matches_search("x", "  "));
    }
}
