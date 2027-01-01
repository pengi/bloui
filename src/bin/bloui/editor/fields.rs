// SPDX-License-Identifier: GPL-2.0-only
//! Fields for forms: drop-downs, checked entries, file paths, tables.

use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;
use std::rc::Rc;

/// Says why a text is not valid.
pub type Check = Rc<dyn Fn(&str) -> Result<(), String>>;

/// Mark a field as invalid for a reason, or as valid with its help text.
pub fn mark(entry: &impl IsA<gtk::Widget>, result: &Result<(), String>, help: &str) {
    match result {
        Ok(()) => {
            entry.remove_css_class("error");
            entry.set_tooltip_text((!help.is_empty()).then_some(help));
        }
        Err(why) => {
            entry.add_css_class("error");
            entry.set_tooltip_text(Some(why));
        }
    }
}

/// A drop-down whose button ellipsizes long labels, so the form doesn't
/// grow wider than the dialog; the list shows them in full.
pub fn drop_down(items: &[&str], selected: usize) -> gtk::DropDown {
    let drop = gtk::DropDown::from_strings(items);
    let longest = items.iter().map(|i| i.chars().count()).max().unwrap_or(0);
    let label_factory = |ellipsize: bool| {
        let f = gtk::SignalListItemFactory::new();
        f.connect_setup(move |_, item| {
            let li = item.downcast_ref::<gtk::ListItem>().unwrap();
            let label = gtk::Label::builder().xalign(0.0).build();
            if ellipsize {
                label.set_ellipsize(gtk::pango::EllipsizeMode::End);
                label.set_width_chars(longest.min(12) as i32);
            }
            li.set_child(Some(&label));
        });
        f.connect_bind(|_, item| {
            let li = item.downcast_ref::<gtk::ListItem>().unwrap();
            if let (Some(label), Some(s)) = (
                li.child().and_downcast::<gtk::Label>(),
                li.item().and_downcast::<gtk::StringObject>(),
            ) {
                label.set_text(&s.string());
            }
        });
        f
    };
    drop.set_factory(Some(&label_factory(true)));
    drop.set_list_factory(Some(&label_factory(false)));
    drop.set_selected(selected as u32);
    drop
}

/// An entry that marks invalid text. `changed` gets the text, or `None`
/// while it is invalid.
pub fn checked_entry(
    text: &str,
    help: &str,
    check: Check,
    changed: impl Fn(Option<String>) + 'static,
) -> gtk::Entry {
    let entry = gtk::Entry::builder().text(text).build();
    mark(&entry, &check(text), help);
    let help = help.to_owned();
    entry.connect_changed(move |e| {
        let text = e.text();
        let result = check(&text);
        mark(e, &result, &help);
        changed(result.is_ok().then(|| text.into()));
    });
    entry
}

/// `entry` with a button that picks a file for it.
pub fn path_field(entry: &gtk::Entry) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    entry.set_hexpand(true);
    let button = gtk::Button::from_icon_name("document-open-symbolic");
    button.set_tooltip_text(Some("Choose a file"));
    let e = entry.clone();
    button.connect_clicked(move |button| {
        let dialog = gtk::FileDialog::builder().title("Choose a file").build();
        let window = button.root().and_downcast::<gtk::Window>();
        let e = e.clone();
        dialog.open(window.as_ref(), None::<&gio::Cancellable>, move |res| {
            if let Ok(Some(path)) = res.map(|f| f.path()) {
                e.set_text(&path.to_string_lossy());
            }
        });
    });
    b.append(entry);
    b.append(&button);
    b
}

pub struct Column {
    pub title: &'static str,
    pub help: &'static str,
    pub check: Check,
}

/// Gets the rows of a [`Table`], or `None` while one is invalid.
type RowsChanged = Box<dyn Fn(Option<Vec<Vec<String>>>)>;

/// Rows of entries with add and remove buttons. `changed` gets
/// [`Table::rows`].
pub struct Table {
    pub widget: gtk::Box,
    columns: Vec<Column>,
    rows: RefCell<Vec<Vec<String>>>,
    grid: gtk::Grid,
    changed: RowsChanged,
}

impl Table {
    pub fn new(
        columns: Vec<Column>,
        rows: Vec<Vec<String>>,
        changed: impl Fn(Option<Vec<Vec<String>>>) + 'static,
    ) -> Rc<Self> {
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let grid = gtk::Grid::builder()
            .row_spacing(4)
            .column_spacing(4)
            .build();
        let add = gtk::Button::with_label("Add row");
        add.set_halign(gtk::Align::Start);
        widget.append(&grid);
        widget.append(&add);
        let this = Rc::new(Table {
            widget,
            columns,
            rows: RefCell::new(rows),
            grid,
            changed: Box::new(changed),
        });
        this.rebuild();
        let weak = Rc::downgrade(&this);
        add.connect_clicked(move |_| {
            let Some(this) = weak.upgrade() else { return };
            let row = vec![String::new(); this.columns.len()];
            this.rows.borrow_mut().push(row);
            this.rebuild();
            (this.changed)(this.rows());
        });
        this
    }

    /// The texts of the cells, or `None` if one is invalid.
    pub fn rows(&self) -> Option<Vec<Vec<String>>> {
        let rows = self.rows.borrow();
        let valid = rows.iter().all(|row| {
            let mut cells = self.columns.iter().zip(row);
            cells.all(|(c, text)| (c.check)(text).is_ok())
        });
        valid.then(|| rows.clone())
    }

    fn rebuild(self: &Rc<Self>) {
        while let Some(c) = self.grid.first_child() {
            self.grid.remove(&c);
        }
        let rows = self.rows.borrow().clone();
        if rows.is_empty() {
            return;
        }
        for (c, col) in self.columns.iter().enumerate() {
            let l = gtk::Label::builder().label(col.title).xalign(0.0).build();
            l.add_css_class("dim-label");
            self.grid.attach(&l, c as i32, 0, 1, 1);
        }
        for (r, row) in rows.iter().enumerate() {
            for (c, (col, text)) in self.columns.iter().zip(row).enumerate() {
                let weak = Rc::downgrade(self);
                let entry = checked_entry(text, col.help, col.check.clone(), |_| {});
                entry.set_width_chars(6);
                entry.set_hexpand(true);
                entry.connect_changed(move |e| {
                    let Some(this) = weak.upgrade() else { return };
                    this.rows.borrow_mut()[r][c] = e.text().into();
                    (this.changed)(this.rows());
                });
                self.grid.attach(&entry, c as i32, r as i32 + 1, 1, 1);
            }
            let remove = gtk::Button::from_icon_name("list-remove-symbolic");
            remove.set_tooltip_text(Some("Remove this row"));
            let weak = Rc::downgrade(self);
            remove.connect_clicked(move |_| {
                let Some(this) = weak.upgrade() else { return };
                this.rows.borrow_mut().remove(r);
                // The rebuild removes this button: not in its own handler.
                glib::idle_add_local_once(move || {
                    this.rebuild();
                    (this.changed)(this.rows());
                });
            });
            self.grid
                .attach(&remove, self.columns.len() as i32, r as i32 + 1, 1, 1);
        }
    }
}

/// Why the first invalid field in `widget` is invalid. Fields of hidden
/// parts don't count, those of closed menus do.
pub fn first_error(widget: &gtk::Widget) -> Option<String> {
    if !widget.is_visible() && !widget.is::<gtk::Popover>() {
        return None;
    }
    if widget.has_css_class("error") {
        return Some(widget.tooltip_text().unwrap_or_default().into());
    }
    let mut child = widget.first_child();
    while let Some(c) = child {
        let error = first_error(&c);
        if error.is_some() {
            return error;
        }
        child = c.next_sibling();
    }
    None
}
