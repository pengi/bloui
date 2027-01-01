// SPDX-License-Identifier: GPL-2.0-only
//! The form of a block: its dimension, the items to keep, checked in a list
//! or found by a pattern, and whether it splits on them.

use super::dimension::DimensionField;
use super::draft::Draft;
use super::fields::{Check, checked_entry, drop_down};
use super::items::{Content, Item, Items, Listing, Row, size};
use super::rows::{Cell, RowList, bar_cell, fill_bar, name_cell, text_cell};
use super::selection::{self, NewItems, Storage};
use crate::choices::Usable;
use bloui::engine::{Preview, PreviewItem};
use bloui::model::human;
use bloui::pipeline::{Block, Selection};
use bloui::registry::Registry;
use gtk::prelude::*;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::{Rc, Weak};
use std::sync::Arc;

/// A change of the form that its owner has to react to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Changed {
    /// A field got valid or invalid, maybe.
    Validity,
    /// The list needs a new preview.
    Preview,
}

/// What the list area shows instead of rows.
const MESSAGE: &str = "message";
const LIST: &str = "list";

pub struct BlockForm {
    pub widget: gtk::Box,
    /// Shown beside the buttons of the dialog.
    pub split: gtk::CheckButton,
    dimension: Rc<DimensionField>,
    modes: gtk::Box,
    by_items: gtk::ToggleButton,
    by_pattern: gtk::ToggleButton,
    /// The controls of each way to select.
    item_tools: gtk::Box,
    pattern_tools: gtk::Box,
    action: gtk::DropDown,
    pattern: gtk::Entry,
    search: gtk::SearchEntry,
    flash: gtk::Button,
    ram: gtk::Button,
    stack: gtk::Stack,
    message: gtk::Label,
    list: RowList<Row>,
    kept: gtk::Label,
    new_items: gtk::Box,
    new_items_drop: gtk::DropDown,
    draft: RefCell<Draft>,
    listing: RefCell<Listing>,
    /// Labels of the expanded items.
    open: RefCell<HashSet<String>>,
    /// Set while the controls are brought in line with the selection.
    syncing: std::cell::Cell<bool>,
    changed: Box<dyn Fn(Changed)>,
}

impl BlockForm {
    pub fn new(
        registry: &Arc<Registry>,
        block: Block,
        changed: impl Fn(Changed) + 'static,
    ) -> Rc<Self> {
        let this = Rc::new_cyclic(|me: &Weak<BlockForm>| {
            let on_dimension = {
                let me = me.clone();
                Rc::new(move || {
                    if let Some(this) = me.upgrade() {
                        this.dimension_changed();
                    }
                })
            };
            let dimension = DimensionField::new(registry, &block.by, on_dimension);
            Self::build(me, block, dimension, Box::new(changed))
        });
        this.show_selection();
        this
    }

    fn build(
        me: &Weak<Self>,
        block: Block,
        dimension: Rc<DimensionField>,
        changed: Box<dyn Fn(Changed)>,
    ) -> Self {
        // Calls a method when a widget changes.
        macro_rules! handler {
            (|$this:ident $(, $arg:ident)*| $body:expr) => {{
                let me = me.clone();
                move |$($arg),*| {
                    if let Some($this) = me.upgrade() {
                        $body;
                    }
                }
            }};
        }
        let split = gtk::CheckButton::with_label("Split");
        split.set_active(block.split);
        split.set_tooltip_text(Some(
            "On: each checked item is a node in the tree. Off: only filter",
        ));
        split.connect_toggled(handler!(|this, c| {
            this.draft.borrow_mut().set_split(c.is_active())
        }));

        let by_items = gtk::ToggleButton::with_label("Items");
        by_items.set_tooltip_text(Some("Check what to keep"));
        let by_pattern = gtk::ToggleButton::with_label("Pattern");
        by_pattern.set_tooltip_text(Some("Keep or remove what a regular expression finds"));
        by_pattern.set_group(Some(&by_items));
        by_pattern.connect_toggled(handler!(|this, t| this.mode_changed(t.is_active())));
        let modes = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        modes.add_css_class("linked");
        modes.append(&by_items);
        modes.append(&by_pattern);

        let item_tools = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        item_tools.add_css_class("linked");
        let button = |label: &str, tip: &str| {
            let b = gtk::Button::with_label(label);
            b.add_css_class("bloui-small");
            b.set_tooltip_text(Some(tip));
            item_tools.append(&b);
            b
        };
        let all = button("All", "Check all items that match the search");
        let none = button("None", "Uncheck all items that match the search");
        let flash = button("Flash", "");
        let ram = button("RAM", "");
        all.connect_clicked(handler!(|this, _b| this.check_all(true)));
        none.connect_clicked(handler!(|this, _b| this.check_all(false)));
        flash.connect_clicked(handler!(|this, _b| this.check_stored(Storage::Flash)));
        ram.connect_clicked(handler!(|this, _b| this.check_stored(Storage::Ram)));

        let pattern_tools = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let action = drop_down(&["Keep", "Remove"], 0);
        action.connect_selected_notify(handler!(|this, _d| this.pattern_changed()));
        let pattern = checked_entry(
            "",
            "",
            regex_check(),
            handler!(|this, _t| this.pattern_changed()),
        );
        pattern.set_hexpand(true);
        pattern.set_width_chars(8);
        pattern.set_placeholder_text(Some("Regular expression"));
        pattern.add_css_class("monospace");
        pattern_tools.append(&action);
        pattern_tools.append(&pattern);

        let search = search_field();
        search.connect_search_changed(handler!(|this, _s| this.show_rows()));
        let tools = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        tools.append(&modes);
        tools.append(&pattern_tools);
        tools.append(&search);
        tools.append(&item_tools);

        let list = Self::build_list(me);
        let message = gtk::Label::builder()
            .wrap(true)
            .vexpand(true)
            .margin_start(12)
            .margin_end(12)
            .build();
        message.add_css_class("dim-label");
        let stack = gtk::Stack::new();
        stack.add_named(&message, Some(MESSAGE));
        stack.add_named(&list.widget, Some(LIST));
        let frame = gtk::Frame::new(None);
        frame.set_child(Some(&stack));

        let kept = gtk::Label::builder().xalign(0.0).hexpand(true).build();
        let new_items_drop = drop_down(&["Hide", "Show"], 0);
        new_items_drop
            .connect_selected_notify(handler!(|this, d| this.new_items_changed(d.selected())));
        let new_items = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        new_items.set_tooltip_text(Some("What happens to items that a later build adds"));
        let label = gtk::Label::new(Some("New items"));
        label.add_css_class("dim-label");
        new_items.append(&label);
        new_items.append(&new_items_drop);
        let foot = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        foot.append(&kept);
        foot.append(&new_items);

        let widget = gtk::Box::new(gtk::Orientation::Vertical, 8);
        widget.append(&dimension.widget);
        widget.append(&tools);
        widget.append(&frame);
        widget.append(&foot);
        BlockForm {
            widget,
            split,
            dimension,
            modes,
            by_items,
            by_pattern,
            item_tools,
            pattern_tools,
            action,
            pattern,
            search,
            flash,
            ram,
            stack,
            message,
            list,
            kept,
            new_items,
            new_items_drop,
            listing: RefCell::new(Listing::new(block.by.clone(), block.filter.clone())),
            draft: RefCell::new(Draft::new(block)),
            open: RefCell::default(),
            syncing: std::cell::Cell::new(false),
            changed,
        }
    }

    fn build_list(me: &Weak<Self>) -> RowList<Row> {
        let list = RowList::new();
        // Calls a function with the items, the item of a row, and whether it
        // is kept.
        let bind = {
            let me = me.clone();
            move |row: &Row, f: &dyn Fn(&Items, &Item, bool)| {
                let Some(this) = me.upgrade() else { return };
                let listing = this.listing.borrow();
                if let Some(items) = listing.items()
                    && let Some(item) = items.get(row.item())
                {
                    f(items, item, selection::keeps(&listing.filter)(row.item()));
                }
            }
        };

        let weak = me.clone();
        let (b, me2) = (bind.clone(), me.clone());
        list.add_column(
            false,
            move |cell: Cell<Row>| {
                let expander = gtk::Button::from_icon_name("pan-end-symbolic");
                expander.add_css_class("flat");
                expander.add_css_class("bloui-expander");
                expander.set_valign(gtk::Align::Center);
                let weak = weak.clone();
                expander.connect_clicked(move |_| {
                    if let (Some(this), Some(Row::Item(label))) = (weak.upgrade(), cell.key()) {
                        this.toggle_open(label);
                    }
                });
                expander
            },
            move |row, expander: &gtk::Button| {
                b(row, &|_, item, _| {
                    let shown = matches!(row, Row::Item(_)) && item.can_expand();
                    show_control(expander, shown);
                    let open = me2
                        .upgrade()
                        .is_some_and(|t| t.open.borrow().contains(row.item()));
                    let (icon, tip) = if open {
                        ("pan-down-symbolic", "Hide the symbols")
                    } else {
                        ("pan-end-symbolic", "Show the biggest symbols")
                    };
                    expander.set_icon_name(icon);
                    expander.set_tooltip_text(Some(tip));
                });
            },
        );

        let weak = me.clone();
        let (b, me2) = (bind.clone(), me.clone());
        list.add_column(
            false,
            move |cell: Cell<Row>| {
                let check = gtk::CheckButton::new();
                let weak = weak.clone();
                check.connect_toggled(move |c| {
                    if let (Some(this), Some(Row::Item(label))) = (weak.upgrade(), cell.key()) {
                        this.check(&label, c.is_active());
                    }
                });
                check
            },
            move |row, check: &gtk::CheckButton| {
                b(row, &|_, _, kept| check.set_active(kept));
                show_control(check, matches!(row, Row::Item(_)));
                let by_items = me2.upgrade().is_some_and(|t| t.by_items.is_active());
                check.set_sensitive(by_items);
            },
        );

        let b = bind.clone();
        list.add_column(
            true,
            |_| name_cell(),
            move |row, cell: &gtk::Label| {
                b(row, &|items, _, kept| {
                    cell.set_text(&items.text(row).map_or(String::new(), |t| t.0));
                    let is_item = matches!(row, Row::Item(_));
                    cell.set_margin_start(if is_item { 0 } else { 16 });
                    dim(cell, !(is_item && kept));
                });
            },
        );
        let b = bind.clone();
        list.add_column(
            false,
            |_| text_cell(1.0),
            move |row, cell: &gtk::Label| {
                b(row, &|items, _, kept| {
                    let size = items.text(row).and_then(|t| t.1);
                    cell.set_text(&size.map_or(String::new(), human));
                    let tip = size.map(|s| format!("{s} bytes"));
                    cell.set_tooltip_text(tip.as_deref());
                    dim(cell, !(matches!(row, Row::Item(_)) && kept));
                });
            },
        );
        let b = bind.clone();
        list.add_column(
            false,
            |_| bar_cell(),
            move |row, bar: &gtk::ProgressBar| {
                b(row, &|items, item, kept| {
                    let size = item.size().filter(|_| matches!(row, Row::Item(_)));
                    bar.set_opacity(match size {
                        None => 0.0,
                        Some(_) if kept => 1.0,
                        Some(_) => 0.4,
                    });
                    fill_bar(bar, size.unwrap_or(0), items.biggest, items.total);
                });
            },
        );
        list.add_column(
            false,
            |_| {
                let label = text_cell(0.0);
                label.set_halign(gtk::Align::Start);
                label.set_valign(gtk::Align::Center);
                label
            },
            move |row, badge: &gtk::Label| {
                bind(row, &|_, item, kept| match (row, item) {
                    (Row::Item(_), Item::Present(item)) => fill_badge(badge, item, kept),
                    (Row::Item(_), Item::Missing(_)) => {
                        badge.set_text("not in this build");
                        badge.set_tooltip_text(Some("Selected, but not in this build"));
                        badge.set_css_classes(&["bloui-badge", "dim-label"]);
                    }
                    (Row::Member { .. } | Row::More { .. }, _) => {
                        badge.set_text("");
                        badge.set_tooltip_text(None);
                        badge.set_css_classes(&[]);
                    }
                });
            },
        );

        let weak = me.clone();
        list.connect_activate(move |row| {
            if let (Some(this), Row::Item(label)) = (weak.upgrade(), row) {
                if this.by_items.is_active() {
                    let kept = selection::keeps(&this.listing.borrow().filter)(&label);
                    this.check(&label, !kept);
                } else {
                    this.toggle_open(label);
                }
            }
        });
        list
    }

    pub fn draft(&self) -> Draft {
        self.draft.borrow().clone()
    }

    pub fn set_usable(&self, usable: &[Usable]) {
        self.dimension.set_usable(usable);
    }

    pub fn focus(&self) {
        if self.by_pattern.is_active() {
            self.pattern.grab_focus();
        } else {
            self.search.grab_focus();
        }
    }

    /// Why the block can't be applied, apart from invalid fields.
    pub fn blocked(&self) -> Option<String> {
        let listing = self.listing.borrow();
        match &listing.content {
            // Without labels, the items can't be translated.
            Content::Blocked(why) if listing.by != *self.draft.borrow().by() => Some(why.clone()),
            _ => None,
        }
    }

    /// Show what the block does to its input. `translated` is the filter of
    /// the draft for its dimension.
    pub fn set_preview(&self, translated: Selection, preview: Result<Preview, String>) {
        {
            let draft = self.draft.borrow();
            let filter = draft.filter(translated);
            let mut listing = self.listing.borrow_mut();
            listing.update(draft.by().clone(), filter, preview);
            if let Some(items) = listing.items() {
                let hosted = items.is_hosted();
                for (button, storage) in [(&self.flash, Storage::Flash), (&self.ram, Storage::Ram)]
                {
                    let name = storage.name(hosted);
                    button.set_label(name);
                    let tip = format!("Check exactly what takes space in {name}");
                    button.set_tooltip_text(Some(&tip));
                }
            }
        }
        self.show_selection();
        (self.changed)(Changed::Validity);
    }

    /// Show why the draft's items can't be translated to its dimension.
    pub fn set_blocked(&self, why: String) {
        self.listing.borrow_mut().content = Content::Blocked(why);
        self.show_selection();
        (self.changed)(Changed::Validity);
    }

    /// Bring the list and the controls in line with the selection.
    fn show_selection(&self) {
        let select = self.listing.borrow().filter.clone();
        self.syncing.set(true);
        let new_items = NewItems::of(&select);
        if let Some(new_items) = new_items {
            self.by_items.set_active(true);
            let show = new_items == NewItems::Show;
            self.new_items_drop.set_selected(u32::from(show));
        }
        if let Selection::Matching(p) | Selection::NotMatching(p) = &select {
            self.by_pattern.set_active(true);
            if self.pattern.text() != *p && self.pattern_is_valid() {
                self.pattern.set_text(p);
            }
            let remove = matches!(select, Selection::NotMatching(_));
            self.action.set_selected(u32::from(remove));
        }
        self.syncing.set(false);
        let pattern = new_items.is_none();
        self.pattern_tools.set_visible(pattern);
        self.item_tools.set_visible(!pattern);
        // Keeps its place, so that the list has the same height in both modes.
        self.new_items.set_opacity(if pattern { 0.0 } else { 1.0 });
        self.search.set_hexpand(!pattern);
        // Only a list of labels says what a change of these means.
        let listed = self.listing.borrow().items().is_some();
        self.modes.set_sensitive(listed);
        self.item_tools.set_sensitive(listed);
        self.new_items.set_sensitive(listed && !pattern);
        self.show_rows();
        self.update_foot();
    }

    fn show_rows(&self) {
        let rows = self
            .listing
            .borrow()
            .rows(&self.search.text(), &self.open.borrow());
        let message = match &self.listing.borrow().content {
            Content::Waiting => Some(String::new()),
            Content::Blocked(why) => Some(why.clone()),
            Content::Ready(items) if items.labels().is_empty() => {
                Some("No bytes reach this block".into())
            }
            Content::Ready(_) if rows.is_empty() => Some("Nothing matches the search".into()),
            Content::Ready(_) => None,
        };
        self.list.set_rows(rows);
        self.message.set_text(message.as_deref().unwrap_or(""));
        self.stack.set_visible_child_name(match message {
            Some(_) => MESSAGE,
            None => LIST,
        });
    }

    fn update_foot(&self) {
        let listing = self.listing.borrow();
        let Some(items) = listing.items() else {
            self.kept.set_text("");
            self.kept.set_tooltip_text(None);
            return;
        };
        let kept = listing.kept();
        self.kept
            .set_text(&format!("Kept {} of {}", human(kept), human(items.total)));
        let labels = items.labels();
        let keeps = selection::keeps(&listing.filter);
        let count = labels.iter().filter(|l| keeps(l)).count();
        self.kept.set_tooltip_text(Some(&format!(
            "{kept} of {} bytes, {count} of {} items",
            items.total,
            labels.len()
        )));
    }

    fn toggle_open(&self, label: String) {
        {
            let mut open = self.open.borrow_mut();
            if !open.remove(&label) {
                open.insert(label);
            }
        }
        self.show_rows();
    }

    /// Replace the selection by one that the user made.
    fn select(&self, new: Selection) {
        if new == self.listing.borrow().filter {
            return;
        }
        let stale = {
            let mut listing = self.listing.borrow_mut();
            let mut draft = self.draft.borrow_mut();
            listing.filter = new.clone();
            draft.select(listing.by.clone(), new);
            draft.is_translated()
        };
        self.show_selection();
        (self.changed)(if stale {
            Changed::Preview
        } else {
            Changed::Validity
        });
    }

    fn select_from_items(&self, f: impl FnOnce(&Items, &Selection) -> Selection) {
        let new = {
            let listing = self.listing.borrow();
            listing.items().map(|items| f(items, &listing.filter))
        };
        if let Some(new) = new {
            self.select(new);
        }
    }

    fn check(&self, label: &str, keep: bool) {
        let kept = selection::keeps(&self.listing.borrow().filter)(label);
        if kept != keep {
            self.select_from_items(|_, s| selection::set(s, &[label], keep));
        }
    }

    /// Check or uncheck what matches the search.
    fn check_all(&self, keep: bool) {
        let search = self.search.text();
        self.select_from_items(|items, s| {
            if search.trim().is_empty() {
                return if keep {
                    Selection::everything()
                } else {
                    Selection::Only(Vec::new())
                };
            }
            let mut matching = items.labels();
            matching.retain(|l| selection::matches_search(l, &search));
            selection::set(s, &matching, keep)
        });
    }

    fn check_stored(&self, storage: Storage) {
        self.select_from_items(|items, s| items.stored_in(storage, s));
    }

    fn new_items_changed(&self, selected: u32) {
        if self.syncing.get() {
            return;
        }
        let new_items = match selected {
            0 => NewItems::Hide,
            _ => NewItems::Show,
        };
        self.select_from_items(|items, s| new_items.select(&items.labels(), selection::keeps(s)));
    }

    fn mode_changed(&self, pattern: bool) {
        if self.syncing.get() {
            return;
        }
        // An invalid text belongs to no selection.
        if !self.pattern_is_valid() {
            self.syncing.set(true);
            self.pattern.set_text("");
            self.syncing.set(false);
        }
        self.select_from_items(|items, s| {
            if pattern {
                selection::to_pattern(s)
            } else {
                selection::to_items(s, &items.labels())
            }
        });
        self.focus();
    }

    fn pattern_is_valid(&self) -> bool {
        regex_check()(&self.pattern.text()).is_ok()
    }

    fn pattern_changed(&self) {
        if self.syncing.get() || !self.by_pattern.is_active() {
            return;
        }
        let text = self.pattern.text().to_string();
        let new = match self.action.selected() {
            1 => Selection::NotMatching(text),
            _ => Selection::Matching(text),
        };
        if new.compile().is_ok() {
            self.select(new);
        }
        (self.changed)(Changed::Validity);
    }

    fn dimension_changed(&self) {
        let by = self.dimension.value();
        if by == *self.draft.borrow().by() {
            // A field got invalid, or valid without a change.
            (self.changed)(Changed::Validity);
            return;
        }
        let other = by.id != self.draft.borrow().by().id;
        self.draft.borrow_mut().set_by(by.clone());
        if other {
            self.open.borrow_mut().clear();
            self.listing
                .replace(Listing::new(by, Selection::everything()));
            self.search.set_text("");
            self.show_selection();
        }
        (self.changed)(Changed::Preview);
    }
}

fn regex_check() -> Check {
    Rc::new(
        |text| match Selection::Matching(text.to_owned()).compile() {
            Ok(_) => Ok(()),
            Err(e) => Err(e.to_string()),
        },
    )
}

fn search_field() -> gtk::SearchEntry {
    let search = gtk::SearchEntry::builder()
        .placeholder_text("Search")
        .search_delay(50)
        .hexpand(true)
        .build();
    search.set_width_chars(6);
    // The entry takes Escape for itself.
    search.connect_stop_search(|s| {
        if s.text().is_empty() {
            if let Some(window) = s.root().and_downcast::<gtk::Window>() {
                window.close();
            }
        } else {
            s.set_text("");
        }
    });
    search
}

/// Show a control of a row, or only keep its place.
fn show_control(widget: &impl IsA<gtk::Widget>, shown: bool) {
    widget.set_opacity(if shown { 1.0 } else { 0.0 });
    widget.set_can_target(shown);
    widget.set_focusable(shown);
}

fn dim(widget: &gtk::Label, dim: bool) {
    if dim {
        widget.add_css_class("dim-label");
    } else {
        widget.remove_css_class("dim-label");
    }
}

/// Where the bytes of an item are: the biggest place, and the others and
/// the addresses on hover.
fn fill_badge(badge: &gtk::Label, item: &PreviewItem, kept: bool) {
    let Some((first, _)) = item.placement.first() else {
        badge.set_text("");
        badge.set_tooltip_text(None);
        badge.set_css_classes(&[]);
        return;
    };
    badge.set_text(&match item.placement.len() {
        1 => first.to_string(),
        n => format!("{first} +{}", n - 1),
    });
    let class = match (Storage::Flash.holds(first), Storage::Ram.holds(first)) {
        (true, false) => "bloui-flash-badge",
        (true, true) => "bloui-both-badge",
        (false, true) => "bloui-ram-badge",
        (false, false) => "bloui-no-badge",
    };
    badge.set_css_classes(&["bloui-badge", class]);
    dim(badge, !kept);
    let addresses = item
        .addresses
        .map(|(start, end)| format!("{start:#010x} – {end:#010x}"));
    let places = item.placement.iter();
    let places = places.map(|(place, sizes)| format!("{place}: {}", human(size(*sizes))));
    let lines: Vec<String> = addresses.into_iter().chain(places).collect();
    badge.set_tooltip_text(Some(&lines.join("\n")));
}
