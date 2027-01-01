// SPDX-License-Identifier: GPL-2.0-only
//! Symbols grouped by the leading parts of their names.

use super::symbol::{NameStyle, demangle_params, fallback_param, label_symbols, section_fallback};
use crate::Result;
use crate::dimension::{Dimension, DimensionFactory, Labeling};
use crate::model::{Binary, Interner, Label};
use crate::param::{ParamSpec, ParamValues};
use crate::registry::Registry;
use crate::symname;

pub struct SymbolPrefixDim;

impl DimensionFactory for SymbolPrefixDim {
    fn id(&self) -> &'static str {
        "symbol-prefix"
    }
    fn name(&self) -> &'static str {
        "name prefix"
    }
    fn description(&self) -> &'static str {
        "Symbols grouped by the first parts of their names, like uart in uart_init"
    }
    fn params(&self) -> Vec<ParamSpec> {
        let mut params = vec![
            ParamSpec::text("separators", "Separators", "_")
                .help("Each character separates two parts of a name; :: always does"),
            ParamSpec::int("depth", "Depth", 1, 64, 1).help(
                "Number of leading parts kept. A name with no more parts than this \
                 is its own group",
            ),
        ];
        params.extend(demangle_params());
        params.push(fallback_param());
        params
    }
    fn create(&self, params: &ParamValues, _registry: &Registry) -> Result<Box<dyn Dimension>> {
        Ok(Box::new(SymbolPrefix {
            separators: params.text("separators").chars().collect(),
            depth: params.int("depth") as usize,
            names: NameStyle::from_params(params),
            section_fallback: section_fallback(params),
        }))
    }
}

struct SymbolPrefix {
    separators: Vec<char>,
    depth: usize,
    names: NameStyle,
    section_fallback: bool,
}

impl SymbolPrefix {
    /// The first `depth` parts of `name` as written, or all of `name` if it
    /// has no more than that. Leading separators belong to the first part.
    fn prefix(&self, name: &str) -> String {
        let path = symname::split_path(name);
        let mut joined = String::new();
        // Where each part ends in `joined`.
        let mut ends = Vec::new();
        for component in path {
            if !joined.is_empty() {
                joined.push_str("::");
            }
            let start = joined.len();
            joined.push_str(component);
            let mut brackets = 0usize;
            let mut in_part = false;
            for (i, c) in component.char_indices() {
                if brackets == 0 && self.separators.contains(&c) {
                    if in_part {
                        ends.push(start + i);
                    }
                    in_part = false;
                    continue;
                }
                in_part = true;
                match c {
                    '<' | '[' | '{' | '(' => brackets += 1,
                    '>' | ']' | '}' | ')' => brackets = brackets.saturating_sub(1),
                    _ => {}
                }
            }
            if in_part {
                ends.push(joined.len());
            }
        }
        if ends.len() <= self.depth {
            name.to_owned()
        } else {
            joined.truncate(ends[self.depth - 1]);
            joined
        }
    }
}

impl Dimension for SymbolPrefix {
    fn label(&self, bin: &Binary, interner: &mut Interner) -> Result<Labeling> {
        Ok(label_symbols(
            bin,
            interner,
            self.section_fallback,
            |sym, interner| {
                let name = self.names.name(sym);
                Some(Label::single(interner.intern(&self.prefix(&name))))
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes() {
        let p = |separators: &str, depth, name| {
            SymbolPrefix {
                separators: separators.chars().collect(),
                depth,
                names: NameStyle::from_params(&ParamValues::new()),
                section_fallback: true,
            }
            .prefix(name)
        };
        assert_eq!(p("_", 1, "drv_spi_send"), "drv");
        assert_eq!(p("_", 2, "drv_spi_send"), "drv_spi");
        assert_eq!(p("_", 3, "drv_spi_send"), "drv_spi_send");
        assert_eq!(p("_", 1, "__udivmoddi4"), "__udivmoddi4");
        assert_eq!(p("_", 1, "__aeabi_uidiv"), "__aeabi");
        assert_eq!(p("_", 1, "_start"), "_start");
        assert_eq!(p("_", 1, "trailing_"), "trailing_");
        assert_eq!(p("_", 1, "___"), "___");
        assert_eq!(p("_", 2, "a__b__c"), "a__b");
        assert_eq!(p("_", 2, "hw::uart_port::write(char)"), "hw::uart");
        assert_eq!(p("_", 1, "Ring<my_t, a::b>::push"), "Ring<my_t, a::b>");
        assert_eq!(p("", 1, "a_b::c"), "a_b");
        assert_eq!(
            p("_", 2, "<fw::uart::Port as core::fmt::Write>::write_str"),
            "fw::uart"
        );
    }
}
