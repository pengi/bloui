// SPDX-License-Identifier: GPL-2.0-only
//! A virtualized list of rows that are named by keys. The texts of a row
//! are looked up by its key when it is drawn, so an update of the data
//! leaves the scroll position and the focus alone.

use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;
use std::marker::PhantomData;

/// The row that a cell shows now; cells are reused while scrolling.
pub struct Cell<K>(glib::WeakRef<gtk::ListItem>, PhantomData<K>);

impl<K: Clone + 'static> Cell<K> {
    pub fn key(&self) -> Option<K> {
        key_of(&self.0.upgrade()?)
    }
}

fn key_of<K: Clone + 'static>(item: &gtk::ListItem) -> Option<K> {
    let boxed = item.item().and_downcast::<glib::BoxedAnyObject>()?;
    boxed.try_borrow::<K>().ok().map(|k| k.clone())
}

/// Fills a cell for the row of a key.
type Bind<K> = Box<dyn Fn(&K, &gtk::Widget)>;

struct Column<K> {
    bind: Bind<K>,
    /// The cells on screen, and some around them.
    cells: RefCell<Vec<gtk::ListItem>>,
}

impl<K: Clone + 'static> Column<K> {
    fn fill(&self, item: &gtk::ListItem) {
        if let (Some(key), Some(child)) = (key_of(item), item.child()) {
            (self.bind)(&key, &child);
        }
    }
}

pub struct RowList<K> {
    pub widget: gtk::ScrolledWindow,
    view: gtk::ColumnView,
    store: gio::ListStore,
    rows: RefCell<Vec<K>>,
    columns: RefCell<Vec<std::rc::Rc<Column<K>>>>,
}

impl<K: Clone + PartialEq + 'static> RowList<K> {
    pub fn new() -> Self {
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let view = gtk::ColumnView::new(Some(gtk::NoSelection::new(Some(store.clone()))));
        view.set_single_click_activate(true);
        view.add_css_class("data-table");
        view.add_css_class("bloui-rows");
        // The columns explain themselves; the header only takes a row.
        if let Some(header) = view.first_child() {
            header.set_visible(false);
        }
        let widget = gtk::ScrolledWindow::builder()
            .child(&view)
            .vexpand(true)
            .hexpand(true)
            .min_content_height(60)
            .build();
        RowList {
            widget,
            view,
            store,
            rows: RefCell::new(Vec::new()),
            columns: RefCell::new(Vec::new()),
        }
    }

    /// `setup` makes a cell, `bind` fills it for a row.
    pub fn add_column<W: IsA<gtk::Widget>>(
        &self,
        expand: bool,
        setup: impl Fn(Cell<K>) -> W + 'static,
        bind: impl Fn(&K, &W) + 'static,
    ) {
        let column = std::rc::Rc::new(Column {
            bind: Box::new(move |key, child| {
                if let Some(child) = child.downcast_ref::<W>() {
                    bind(key, child);
                }
            }),
            cells: RefCell::new(Vec::new()),
        });
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(move |_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().unwrap();
            let cell = Cell(item.downgrade(), PhantomData);
            item.set_child(Some(&setup(cell)));
        });
        let c = column.clone();
        factory.connect_bind(move |_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().unwrap();
            c.cells.borrow_mut().push(item.clone());
            c.fill(item);
        });
        let c = column.clone();
        factory.connect_unbind(move |_, item| {
            c.cells
                .borrow_mut()
                .retain(|i| i.upcast_ref::<glib::Object>() != item);
        });
        let view_column = gtk::ColumnViewColumn::new(None, Some(factory));
        view_column.set_expand(expand);
        self.view.append_column(&view_column);
        self.columns.borrow_mut().push(column);
    }

    /// Called on a click on a row, or Enter.
    pub fn connect_activate(&self, f: impl Fn(K) + 'static) {
        let store = self.store.clone();
        self.view.connect_activate(move |_, pos| {
            let item = store.item(pos).and_downcast::<glib::BoxedAnyObject>();
            let key = item.and_then(|b| b.try_borrow::<K>().ok().map(|k| k.clone()));
            if let Some(key) = key {
                f(key);
            }
        });
    }

    /// Show these rows, and fill the ones on screen again.
    pub fn set_rows(&self, rows: Vec<K>) {
        let (start, removed, added) = difference(&self.rows.borrow(), &rows);
        if removed > 0 || added > 0 {
            let new: Vec<glib::BoxedAnyObject> = rows[start..start + added]
                .iter()
                .map(|k| glib::BoxedAnyObject::new(k.clone()))
                .collect();
            self.store.splice(start as u32, removed as u32, &new);
        }
        self.rows.replace(rows);
        self.refresh();
    }

    /// Fill the rows on screen again.
    pub fn refresh(&self) {
        for column in self.columns.borrow().iter() {
            let cells = column.cells.borrow().clone();
            for cell in &cells {
                column.fill(cell);
            }
        }
    }
}

/// The start of the part where the lists differ, and its length in each.
fn difference<K: PartialEq>(old: &[K], new: &[K]) -> (usize, usize, usize) {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let (old, new) = (&old[start..], &new[start..]);
    let end = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    (start, old.len() - end, new.len() - end)
}

pub fn text_cell(xalign: f32) -> gtk::Label {
    let label = gtk::Label::builder().xalign(xalign).build();
    if xalign > 0.0 {
        label.add_css_class("numeric");
    }
    label
}

/// A label that shortens in the middle, with the whole text on hover.
pub fn name_cell() -> gtk::Label {
    let label = text_cell(0.0);
    label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    label.set_width_chars(10);
    label.set_hexpand(true);
    label.set_has_tooltip(true);
    label.connect_query_tooltip(|label, _, _, _, tip| {
        tip.set_text(Some(&label.text()));
        label.layout().is_ellipsized()
    });
    label
}

/// A bar for a share of a whole.
pub fn bar_cell() -> gtk::ProgressBar {
    gtk::ProgressBar::builder()
        .valign(gtk::Align::Center)
        .width_request(70)
        .build()
}

/// Fill a bar with `size` in relation to the biggest row; the tooltip
/// gives the share of the total.
pub fn fill_bar(bar: &gtk::ProgressBar, size: u64, biggest: u64, total: u64) {
    let share = |of: u64| {
        if of == 0 {
            0.0
        } else {
            size as f64 / of as f64
        }
    };
    bar.set_fraction(share(biggest).min(1.0));
    bar.set_tooltip_text(Some(&format!("{:.1}% of the input", share(total) * 100.0)));
}

#[cfg(test)]
mod tests {
    use super::difference;

    #[test]
    fn differences() {
        assert_eq!(difference(&[1, 2, 3], &[1, 2, 3]), (3, 0, 0));
        assert_eq!(difference(&[1, 2, 3], &[1, 9, 8, 3]), (1, 1, 2));
        assert_eq!(difference(&[1, 1], &[1, 1, 1]), (2, 0, 1));
        assert_eq!(difference(&[1, 2], &[]), (0, 2, 0));
        assert_eq!(difference(&[], &[4]), (0, 0, 1));
    }
}
