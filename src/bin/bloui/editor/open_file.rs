// SPDX-License-Identifier: GPL-2.0-only
//! The form of an open-file stage.

use super::fields::{Check, Column, Table, checked_entry, drop_down, path_field};
use bloui::model::{MemoryRegion, Role};
use bloui::param::parse_size;
use bloui::pipeline::{Attach, OpenFile};
use bloui::registry::Registry;
use gtk::prelude::*;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The widgets hold the values; [`Self::read`] collects them.
pub struct FileForm {
    pub widget: gtk::ScrolledWindow,
    enabled: bool,
    path: gtk::Entry,
    name: gtk::Entry,
    format: gtk::DropDown,
    readers: Vec<&'static str>,
    role: gtk::DropDown,
    map: AttachField,
    debug: AttachField,
    free_space: gtk::CheckButton,
    regions: Rc<Table>,
}

impl FileForm {
    /// `changed` is called after every change of a field.
    pub fn new(open: &OpenFile, registry: &Registry, changed: Rc<dyn Fn()>) -> Self {
        let path = path_entry(&open.path, &changed);
        let placeholder = |path: &str| {
            let name = Path::new(path).file_name();
            name.map_or(String::new(), |n| n.to_string_lossy().into_owned())
        };
        let name = gtk::Entry::builder()
            .text(open.name.as_deref().unwrap_or(""))
            .placeholder_text(placeholder(&path.text()))
            .build();
        name.set_tooltip_text(Some("Shown in the tree; the file name if empty"));
        let n = name.clone();
        path.connect_changed(move |p| n.set_placeholder_text(Some(&placeholder(&p.text()))));
        let c = changed.clone();
        name.connect_changed(move |_| c());

        let readers: Vec<&'static str> = registry.readers.iter().map(|r| r.id()).collect();
        let mut formats = vec!["Detect"];
        formats.extend(registry.readers.iter().map(|r| r.name()));
        let reader = open.reader.as_deref();
        let format = drop_down(
            &formats,
            readers
                .iter()
                .position(|r| Some(*r) == reader)
                .map_or(0, |i| i + 1),
        );
        let role = drop_down(
            &["Current build", "Base build, to compare with"],
            usize::from(open.role == Role::Base),
        );
        for drop in [&format, &role] {
            let c = changed.clone();
            drop.connect_selected_notify(move |_| c());
        }
        let map = AttachField::new(&open.map, &changed);
        let debug = AttachField::new(&open.debug, &changed);
        let free_space = gtk::CheckButton::with_label("Add free space of memory regions");
        free_space.set_active(open.free_space);
        let c = changed.clone();
        free_space.connect_toggled(move |_| c());
        let c = changed.clone();
        let regions = Table::new(region_columns(), region_rows(&open.regions), move |_| c());

        let grid = gtk::Grid::builder()
            .row_spacing(6)
            .column_spacing(12)
            .margin_start(12)
            .margin_end(12)
            .margin_top(8)
            .margin_bottom(12)
            .build();
        let regions_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let hint = gtk::Label::builder()
            .label("Regions entered here replace those of the linker map")
            .xalign(0.0)
            .wrap(true)
            .build();
        hint.add_css_class("dim-label");
        hint.add_css_class("caption");
        regions_box.append(&regions.widget);
        regions_box.append(&hint);
        regions_box.append(&free_space);
        let rows: [(&str, gtk::Widget); 7] = [
            ("File", path_field(&path).upcast()),
            ("Name", name.clone().upcast()),
            ("Format", format.clone().upcast()),
            ("Role", role.clone().upcast()),
            ("Linker map", map.widget.clone().upcast()),
            ("Debug info", debug.widget.clone().upcast()),
            ("Memory regions", regions_box.upcast()),
        ];
        for (i, (text, field)) in rows.iter().enumerate() {
            let label = gtk::Label::builder()
                .label(*text)
                .xalign(0.0)
                .valign(gtk::Align::Start)
                .margin_top(7)
                .build();
            label.add_css_class("dim-label");
            field.set_hexpand(true);
            grid.attach(&label, 0, i as i32, 1, 1);
            grid.attach(field, 1, i as i32, 1, 1);
        }
        for drop in [&format, &role] {
            drop.set_halign(gtk::Align::Start);
        }
        let widget = gtk::ScrolledWindow::builder()
            .child(&grid)
            .vexpand(true)
            .hexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();
        FileForm {
            widget,
            enabled: open.enabled,
            path,
            name,
            format,
            readers,
            role,
            map,
            debug,
            free_space,
            regions,
        }
    }

    /// The stage as entered, or `None` if a field is invalid.
    pub fn read(&self) -> Option<OpenFile> {
        let name = self.name.text();
        let regions = self.regions.rows()?;
        Some(OpenFile {
            enabled: self.enabled,
            path: entered_path(&self.path)?,
            name: (!name.is_empty()).then(|| name.into()),
            reader: (self.format.selected() as usize)
                .checked_sub(1)
                .and_then(|i| self.readers.get(i))
                .map(|r| (*r).to_owned()),
            role: match self.role.selected() {
                1 => Role::Base,
                _ => Role::Current,
            },
            map: self.map.read()?,
            debug: self.debug.read()?,
            regions: regions
                .iter()
                .map(|r| parse_region(r))
                .collect::<Option<_>>()?,
            free_space: self.free_space.is_active(),
        })
    }
}

fn path_check() -> Check {
    Rc::new(|t| {
        if t.is_empty() {
            Err("Missing file path".into())
        } else {
            Ok(())
        }
    })
}

fn path_entry(path: &Path, changed: &Rc<dyn Fn()>) -> gtk::Entry {
    let c = changed.clone();
    checked_entry(&path.to_string_lossy(), "", path_check(), move |_| c())
}

fn entered_path(entry: &gtk::Entry) -> Option<PathBuf> {
    let text = entry.text();
    (!text.is_empty()).then(|| text.as_str().into())
}

/// Automatic, off, or a file.
struct AttachField {
    widget: gtk::Box,
    mode: gtk::DropDown,
    path: gtk::Entry,
}

impl AttachField {
    const FILE: u32 = 2;

    fn new(value: &Attach, changed: &Rc<dyn Fn()>) -> Self {
        let (mode, path) = match value {
            Attach::Auto => (0, Path::new("")),
            Attach::Off => (1, Path::new("")),
            Attach::File(p) => (Self::FILE as usize, p.as_path()),
        };
        let mode = drop_down(&["Automatic", "Off", "File"], mode);
        let path = path_entry(path, changed);
        let field = path_field(&path);
        field.set_hexpand(true);
        field.set_visible(mode.selected() == Self::FILE);
        let widget = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        widget.append(&mode);
        widget.append(&field);
        let c = changed.clone();
        mode.connect_selected_notify(move |m| {
            field.set_visible(m.selected() == Self::FILE);
            c();
        });
        AttachField { widget, mode, path }
    }

    fn read(&self) -> Option<Attach> {
        match self.mode.selected() {
            0 => Some(Attach::Auto),
            1 => Some(Attach::Off),
            _ => entered_path(&self.path).map(Attach::File),
        }
    }
}

fn region_columns() -> Vec<Column> {
    let number: Check = Rc::new(|t| {
        parse_size(t)
            .map(|_| ())
            .ok_or_else(|| "Expected number like 0x8000000, 64K or 1.5M".into())
    });
    let name: Check = Rc::new(|t| {
        if t.is_empty() {
            Err("Missing region name".into())
        } else {
            Ok(())
        }
    });
    let column = |title, help, check: &Check| Column {
        title,
        help,
        check: check.clone(),
    };
    vec![
        column("Name", "", &name),
        column("Start", "Like 0x8000000", &number),
        column("Size", "Like 64K or 0x10000", &number),
        column(
            "Attributes",
            "Like rx; may be empty",
            &(Rc::new(|_: &str| Ok(())) as Check),
        ),
    ]
}

fn region_rows(regions: &[MemoryRegion]) -> Vec<Vec<String>> {
    regions
        .iter()
        .map(|r| {
            vec![
                r.name.clone(),
                format!("{:#x}", r.origin),
                size_text(r.length),
                r.attrs.clone(),
            ]
        })
        .collect()
}

/// A size as [`parse_size`] reads it back exactly.
fn size_text(size: u64) -> String {
    match size {
        s if s > 0 && s % (1 << 20) == 0 => format!("{}M", s >> 20),
        s if s > 0 && s % (1 << 10) == 0 => format!("{}K", s >> 10),
        s => format!("{s:#x}"),
    }
}

fn parse_region(row: &[String]) -> Option<MemoryRegion> {
    let [name, origin, length, attrs] = row else {
        return None;
    };
    Some(MemoryRegion {
        name: name.clone(),
        origin: parse_size(origin)?,
        length: parse_size(length)?,
        attrs: attrs.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regions_survive_the_table() {
        let regions: Vec<MemoryRegion> = [
            (0x0800_0000, 1 << 20),
            (0x2000_0000, 320 << 10),
            (0, 0),
            (1, 1023),
        ]
        .into_iter()
        .map(|(origin, length)| MemoryRegion {
            name: "R".into(),
            origin,
            length,
            attrs: "rx".into(),
        })
        .collect();
        let back: Option<Vec<MemoryRegion>> = region_rows(&regions)
            .iter()
            .map(|r| parse_region(r))
            .collect();
        assert_eq!(back, Some(regions));
    }
}
