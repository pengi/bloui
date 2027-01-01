// SPDX-License-Identifier: GPL-2.0-only
//! Another dimension's labels, grouped by a regex.

use crate::dimension::{Dimension, DimensionFactory, Labeling};
use crate::model::{Availability, Binary, Interner, Label};
use crate::param::{ParamSpec, ParamValues};
use crate::registry::{DimHandle, Registry};
use crate::{Error, Result};
use regex::Regex;
use std::collections::HashMap;

pub struct RegexDim;

impl DimensionFactory for RegexDim {
    fn id(&self) -> &'static str {
        "regex"
    }
    fn name(&self) -> &'static str {
        "regex"
    }
    fn description(&self) -> &'static str {
        "Another dimension's labels, grouped by what a regex finds in them"
    }
    fn params(&self) -> Vec<ParamSpec> {
        vec![
            ParamSpec::dimension("dimension", "Labels from", "symbol")
                .help("The dimension whose labels the pattern matches"),
            ParamSpec::regex("pattern", "Pattern", "").help(
                "The group is the text of the capture groups, or of the whole match \
                 without any. Empty keeps all labels",
            ),
            ParamSpec::choice(
                "unmatched",
                "Labels not matched",
                &[("other", "Group them as [other]"), ("keep", "Keep them")],
            )
            .help("Placeholder labels in brackets, like [.text], are always kept"),
        ]
    }
    fn create(&self, params: &ParamValues, registry: &Registry) -> Result<Box<dyn Dimension>> {
        let pattern = params.text("pattern");
        let grouping = if pattern.is_empty() {
            None
        } else {
            Some(Grouping {
                pattern: Regex::new(pattern).map_err(|e| Error::param("pattern", e.to_string()))?,
                unmatched: match params.text("unmatched") {
                    "keep" => Unmatched::Keep,
                    _ => Unmatched::Other,
                },
            })
        };
        Ok(Box::new(RegexLabels {
            source: registry.create_dimension(&params.dimension("dimension"))?,
            grouping,
        }))
    }
}

struct RegexLabels {
    source: DimHandle,
    /// `None` passes the source's labels on.
    grouping: Option<Grouping>,
}

struct Grouping {
    pattern: Regex,
    unmatched: Unmatched,
}

enum Unmatched {
    Other,
    Keep,
}

impl Grouping {
    /// The group named by `text`; `None` if the pattern finds nothing in it.
    fn group(&self, text: &str) -> Option<String> {
        let caps = self.pattern.captures(text)?;
        let found = if self.pattern.captures_len() == 1 {
            caps[0].to_owned()
        } else {
            let groups: Vec<&str> = caps
                .iter()
                .skip(1)
                .flatten()
                .map(|m| m.as_str())
                .filter(|g| !g.is_empty())
                .collect();
            groups.join("/")
        };
        (!found.is_empty()).then_some(found)
    }

    fn relabel(&self, label: &Label, interner: &mut Interner) -> Label {
        let text = label.text(interner);
        match self.group(&text) {
            Some(group) => Label::single(interner.intern(&group)),
            None if text.starts_with('[') && text.ends_with(']') => label.clone(),
            None => match self.unmatched {
                Unmatched::Other => Label::single(interner.intern("[other]")),
                Unmatched::Keep => label.clone(),
            },
        }
    }
}

impl Dimension for RegexLabels {
    fn label(&self, bin: &Binary, interner: &mut Interner) -> Result<Labeling> {
        let mut l = self.source.dim.label(bin, interner)?;
        if let Some(grouping) = &self.grouping {
            let mut cache: HashMap<Label, Label> = HashMap::new();
            let entries = l.entries.iter_mut().map(|e| &mut e.label);
            for label in entries.chain([&mut l.fallback]) {
                *label = cache
                    .entry(label.clone())
                    .or_insert_with_key(|k| grouping.relabel(k, interner))
                    .clone();
            }
        }
        Ok(l)
    }

    fn availability(&self, bin: &Binary) -> Availability {
        self.source.dim.availability(bin)
    }

    fn labels_free_space(&self) -> bool {
        self.source.dim.labels_free_space()
    }
}
