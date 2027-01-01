// SPDX-License-Identifier: GPL-2.0-only
//! What a block can filter and split by: the dimensions, in groups, under
//! names for the user.

use bloui::param::DimRef;
use bloui::pipeline::Block;
use bloui::registry::Registry;
use gtk::prelude::*;
use std::rc::Rc;

/// Dimension ids and their names, by group.
const GROUPS: &[(&str, &[(&str, &str)])] = &[
    (
        "Target",
        &[
            ("section", "Section"),
            ("placement", "Placement"),
            ("memory-region", "Memory region"),
        ],
    ),
    (
        "Source",
        &[
            ("source-file", "Source file"),
            ("compile-unit", "Compile unit"),
            ("function", "Function"),
            ("object-file", "Object file"),
            ("input-section", "Input section"),
        ],
    ),
    (
        "Symbol",
        &[
            ("symbol", "Symbol"),
            ("symbol-prefix", "Name prefix"),
            ("symbol-path", "Namespace"),
            ("symbol-kind", "Symbol kind"),
            ("symbol-binding", "Symbol binding"),
        ],
    ),
    ("Custom", &[("regex", "Regex"), ("rules", "Regex rules")]),
    (
        "Other",
        &[
            ("category", "Category"),
            ("segment", "Segment"),
            ("file", "Input file"),
        ],
    ),
];

/// A dimension id, and why the dimension can't be used if so.
pub type Usable = (String, Result<(), String>);

/// The name of a dimension for the user.
pub fn name(id: &str) -> Option<&'static str> {
    let mut dims = GROUPS.iter().flat_map(|(_, dims)| dims.iter());
    dims.find(|d| d.0 == id).map(|d| d.1)
}

/// A new block for a dimension. It keeps everything, and splits by what the
/// tree is usually split by.
pub fn new_block(id: &str) -> Block {
    Block {
        split: !matches!(id, "placement" | "section"),
        ..Block::new(DimRef::new(id))
    }
}

/// The first group of the second column.
const SECOND_COLUMN: usize = 2;

/// A button per dimension below the names of the groups, in two columns.
pub struct ChoiceList {
    pub widget: gtk::Box,
    buttons: Vec<(&'static str, gtk::Button)>,
}

impl ChoiceList {
    pub fn new(registry: &Registry, on_pick: impl Fn(&'static str) + 'static) -> Self {
        let on_pick = Rc::new(on_pick);
        let widget = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let columns = [0, 1].map(|_| gtk::Box::new(gtk::Orientation::Vertical, 0));
        for column in &columns {
            column.set_width_request(112);
            widget.append(column);
        }
        let mut buttons = Vec::new();
        for (i, (group, dims)) in GROUPS.iter().enumerate() {
            let column = &columns[usize::from(i >= SECOND_COLUMN)];
            let title = gtk::Label::builder()
                .label(*group)
                .xalign(0.0)
                .margin_start(6)
                .margin_top(if i == 0 || i == SECOND_COLUMN { 0 } else { 6 })
                .build();
            title.add_css_class("dim-label");
            title.add_css_class("caption");
            column.append(&title);
            for &(id, name) in *dims {
                let label = gtk::Label::builder().label(name).xalign(0.0).build();
                let button = gtk::Button::builder().child(&label).build();
                button.add_css_class("flat");
                button.add_css_class("bloui-choice");
                button.set_tooltip_text(registry.dimension(id).map(|d| d.description()));
                let on_pick = on_pick.clone();
                button.connect_clicked(move |_| on_pick(id));
                column.append(&button);
                buttons.push((id, button));
            }
        }
        ChoiceList { widget, buttons }
    }

    /// Disable what can't be used, with the reason as tooltip.
    pub fn set_usable(&self, registry: &Registry, usable: &[Usable]) {
        for (id, button) in &self.buttons {
            let why = usable
                .iter()
                .find(|(u, _)| u == id)
                .and_then(|(_, r)| r.as_ref().err());
            button.set_sensitive(why.is_none());
            match why {
                Some(why) => button.set_tooltip_text(Some(&format!("Not available: {why}"))),
                None => button.set_tooltip_text(registry.dimension(id).map(|d| d.description())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_dimension_is_in_one_group() {
        let mut listed: Vec<&str> = GROUPS
            .iter()
            .flat_map(|(_, dims)| dims.iter().map(|d| d.0))
            .collect();
        let registry = Registry::builtin();
        let mut all: Vec<&str> = registry.dimensions.iter().map(|d| d.id()).collect();
        listed.sort_unstable();
        all.sort_unstable();
        assert_eq!(listed, all);
    }

    #[test]
    fn placement_and_section_start_as_filters() {
        for (id, split) in [("placement", false), ("section", false), ("symbol", true)] {
            let block = new_block(id);
            assert_eq!(block.split, split, "{id}");
            assert!(block.filter.is_everything());
        }
    }
}
