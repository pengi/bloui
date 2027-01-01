// SPDX-License-Identifier: GPL-2.0-only
//! A field that chooses a dimension and its parameters. The parameters get
//! fields made from their `ParamSpec`s: short ones beside the choice, long
//! ones below it, and choices and tables in an options menu.

use super::fields::{Check, Column, Table, checked_entry, drop_down, mark};
use crate::choices::{self, ChoiceList, Usable};
use bloui::param::{
    DimRef, ParamKind, ParamSpec, ParamValue, ParamValues, check_value, value_text,
};
use bloui::registry::Registry;
use gtk::prelude::*;
use std::any::Any;
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;

pub struct DimensionField {
    pub widget: gtk::Box,
    me: Weak<DimensionField>,
    button: gtk::MenuButton,
    choices: ChoiceList,
    /// The parameters beside the button, and those below it.
    short: gtk::Box,
    long: gtk::Box,
    options: gtk::MenuButton,
    value: RefCell<DimRef>,
    /// The fields of each parameter, for showing and hiding.
    fields: RefCell<Vec<(ParamSpec, Vec<gtk::Widget>)>>,
    /// What handlers in `fields` refer to weakly.
    owned: RefCell<Vec<Rc<dyn Any>>>,
    registry: Arc<Registry>,
    changed: Rc<dyn Fn()>,
}

impl DimensionField {
    /// `changed` is called after every valid change, and when a field
    /// becomes invalid (see [`super::fields::first_error`]).
    pub fn new(registry: &Arc<Registry>, value: &DimRef, changed: Rc<dyn Fn()>) -> Rc<Self> {
        let button = gtk::MenuButton::new();
        let short = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let long = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let options = gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .tooltip_text("More options")
            .build();
        options.add_css_class("flat");
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.append(&button);
        line.append(&short);
        line.append(&options);
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 4);
        widget.append(&line);
        widget.append(&long);
        let popover = gtk::Popover::new();
        let this = Rc::new_cyclic(|me: &Weak<DimensionField>| {
            let (weak, pop) = (me.clone(), popover.downgrade());
            let choices = ChoiceList::new(registry, move |id| {
                if let Some(pop) = pop.upgrade() {
                    pop.popdown();
                }
                if let Some(this) = weak.upgrade() {
                    this.choose(id);
                }
            });
            DimensionField {
                widget,
                me: me.clone(),
                button,
                choices,
                short,
                long,
                options,
                value: RefCell::new(value.clone()),
                fields: RefCell::new(Vec::new()),
                owned: RefCell::new(Vec::new()),
                registry: registry.clone(),
                changed,
            }
        });
        popover.set_child(Some(&this.choices.widget));
        this.button.set_popover(Some(&popover));
        this.rebuild();
        this
    }

    pub fn value(&self) -> DimRef {
        self.value.borrow().clone()
    }

    pub fn set_usable(&self, usable: &[Usable]) {
        self.choices.set_usable(&self.registry, usable);
    }

    fn choose(&self, id: &str) {
        if self.value.borrow().id == id {
            return;
        }
        self.value.replace(DimRef::new(id));
        self.rebuild();
        (self.changed)();
    }

    fn rebuild(&self) {
        for b in [&self.short, &self.long] {
            while let Some(c) = b.first_child() {
                b.remove(&c);
            }
        }
        self.owned.borrow_mut().clear();
        let value = self.value();
        let name = choices::name(&value.id).unwrap_or(&value.id);
        self.button.set_label(name);
        let factory = self.registry.dimension(&value.id);
        self.button
            .set_tooltip_text(factory.map(|d| d.description()));
        let grid = gtk::Grid::builder()
            .row_spacing(6)
            .column_spacing(12)
            .build();
        let mut fields = Vec::new();
        let mut options = 0;
        for spec in factory.map(|d| d.params()).unwrap_or_default() {
            let field = self.field(&spec, value.params.get(spec.key));
            // On the buttons of a number, the tooltip would cover the list
            // that they change.
            let on_field = !matches!(spec.kind, ParamKind::Int { .. });
            let help = (!spec.help.is_empty()).then_some(spec.help);
            if on_field && field.tooltip_text().is_none() {
                field.set_tooltip_text(help);
            }
            let mut widgets = vec![field.clone()];
            if spec.kind != ParamKind::Bool {
                let label = gtk::Label::builder().label(spec.label).xalign(0.0).build();
                label.set_tooltip_text(help);
                label.add_css_class("dim-label");
                widgets.insert(0, label.upcast());
            }
            match spec.kind {
                ParamKind::Choice(_) | ParamKind::Table { .. } => {
                    widgets[0].set_valign(gtk::Align::Start);
                    widgets[0].set_margin_top(7);
                    for (column, w) in widgets.iter().enumerate() {
                        grid.attach(w, column as i32, options, 1, 1);
                    }
                    options += 1;
                }
                ParamKind::Dimension | ParamKind::Regex => {
                    widgets.iter().for_each(|w| self.long.append(w));
                }
                ParamKind::Bool | ParamKind::Int { .. } | ParamKind::Text => {
                    widgets.iter().for_each(|w| self.short.append(w));
                }
            }
            fields.push((spec, widgets));
        }
        self.fields.replace(fields);
        self.long.set_visible(self.long.first_child().is_some());
        self.options.set_visible(options > 0);
        let popover = gtk::Popover::new();
        popover.set_child(Some(&grid));
        self.options.set_popover(Some(&popover));
        self.update_visibility();
    }

    /// Store a parameter, or drop it when it is the default.
    fn set(&self, spec: &ParamSpec, value: ParamValue) {
        {
            let params = &mut self.value.borrow_mut().params;
            if check_value(spec, &value).is_ok_and(|v| v == spec.default) {
                params.remove(spec.key);
            } else {
                params.set(spec.key, value);
            }
        }
        self.update_visibility();
        (self.changed)();
    }

    fn update_visibility(&self) {
        let fields = self.fields.borrow();
        let specs: Vec<ParamSpec> = fields.iter().map(|f| f.0.clone()).collect();
        let value = self.value.borrow();
        for (spec, widgets) in fields.iter() {
            let visible = spec.is_visible(&value.params, &specs);
            widgets.iter().for_each(|w| w.set_visible(visible));
        }
    }

    fn field(&self, spec: &ParamSpec, value: Option<&ParamValue>) -> gtk::Widget {
        // Values can be stored as text, as typed on a command line.
        let value = value
            .and_then(|v| check_value(spec, v).ok())
            .unwrap_or_else(|| spec.default.clone());
        let weak = self.me.clone();
        let set = {
            let spec = spec.clone();
            move |v: ParamValue| {
                if let Some(this) = weak.upgrade() {
                    this.set(&spec, v);
                }
            }
        };
        match &spec.kind {
            ParamKind::Bool => {
                let check = gtk::CheckButton::with_label(spec.label);
                check.set_active(value == ParamValue::Bool(true));
                check.connect_toggled(move |c| set(ParamValue::Bool(c.is_active())));
                check.upcast()
            }
            ParamKind::Int { min, max } => {
                let spin = gtk::SpinButton::with_range(*min as f64, *max as f64, 1.0);
                spin.set_width_chars(2);
                if let ParamValue::Int(n) = value {
                    spin.set_value(n as f64);
                }
                spin.connect_value_changed(move |s| set(ParamValue::Int(s.value() as i64)));
                // The button itself takes typed text only when it loses the
                // focus.
                let (check, changed) = (check_of(spec), self.changed.clone());
                spin.connect_changed(move |s| {
                    let text = s.text();
                    let result = check(&text);
                    mark(s, &result, "");
                    match text.trim().parse::<i64>() {
                        Ok(n) if result.is_ok() => s.set_value(n as f64),
                        _ => changed(),
                    }
                });
                spin.upcast()
            }
            ParamKind::Choice(items) => {
                let labels: Vec<&str> = items.iter().map(|i| i.label).collect();
                let pos = items
                    .iter()
                    .position(|i| matches!(&value, ParamValue::Text(t) if t == i.value));
                let drop = drop_down(&labels, pos.unwrap_or(0));
                let values: Vec<&'static str> = items.iter().map(|i| i.value).collect();
                drop.connect_selected_notify(move |d| {
                    if let Some(v) = values.get(d.selected() as usize) {
                        set(ParamValue::Text((*v).into()));
                    }
                });
                drop.upcast()
            }
            ParamKind::Dimension => {
                let ParamValue::Map(map) = value else {
                    unreachable!("a checked dimension is a map");
                };
                let map = ParamValues::new().with(spec.key, ParamValue::Map(map));
                let source = map.dimension(spec.key);
                let slot: Rc<RefCell<Weak<DimensionField>>> = Rc::default();
                let nested = slot.clone();
                let changed = Rc::new(move || {
                    let field = nested.borrow().upgrade();
                    if let Some(f) = field {
                        set(f.value().to_value());
                    }
                });
                let field = DimensionField::new(&self.registry, &source, changed);
                slot.replace(Rc::downgrade(&field));
                let widget = field.widget.clone();
                self.owned.borrow_mut().push(field);
                widget.upcast()
            }
            ParamKind::Table { columns, .. } => {
                let ParamValue::Table(rows) = value else {
                    unreachable!("a checked table is a table");
                };
                self.table(columns.clone(), &rows, set)
            }
            ParamKind::Text | ParamKind::Regex => {
                let changed = self.changed.clone();
                let entry = checked_entry(
                    &value_text(&value),
                    spec.help,
                    check_of(spec),
                    move |text| match text {
                        Some(t) => set(ParamValue::Text(t)),
                        None => changed(),
                    },
                );
                if spec.kind == ParamKind::Regex {
                    entry.set_hexpand(true);
                    entry.set_width_chars(8);
                    entry.add_css_class("monospace");
                } else {
                    entry.set_width_chars(4);
                    entry.set_max_width_chars(6);
                }
                entry.upcast()
            }
        }
    }

    fn table(
        &self,
        columns: Vec<ParamSpec>,
        rows: &[ParamValues],
        set: impl Fn(ParamValue) + 'static,
    ) -> gtk::Widget {
        let texts = rows
            .iter()
            .map(|r| {
                columns
                    .iter()
                    .map(|c| r.get(c.key).map_or(String::new(), value_text))
                    .collect()
            })
            .collect();
        let shown = columns
            .iter()
            .map(|c| Column {
                title: c.label,
                help: c.help,
                check: check_of(c),
            })
            .collect();
        let changed = self.changed.clone();
        let table = Table::new(shown, texts, move |rows| match rows {
            Some(rows) => set(ParamValue::Table(
                rows.into_iter()
                    .map(|row| {
                        let cells = columns.iter().zip(row).filter(|(_, t)| !t.is_empty());
                        cells.fold(ParamValues::new(), |v, (c, t)| {
                            v.with(c.key, ParamValue::Text(t))
                        })
                    })
                    .collect(),
            )),
            None => changed(),
        });
        let widget = table.widget.clone();
        self.owned.borrow_mut().push(table);
        widget.upcast()
    }
}

fn check_of(spec: &ParamSpec) -> Check {
    let spec = spec.clone();
    Rc::new(move |text| {
        check_value(&spec, &ParamValue::Text(text.to_owned()))
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
}
