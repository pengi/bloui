// SPDX-License-Identifier: GPL-2.0-only
//! The pipeline pane: the list of stages.

use crate::choices::{ChoiceList, Usable};
use bloui::engine::{StageReport, StageStatus};
use bloui::model::{Metric, human};
use bloui::pipeline::{Pipeline, Stage};
use bloui::registry::Registry;
use gtk::prelude::*;
use gtk::{gdk, glib};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

/// What the user does in the pane.
pub enum Event {
    /// Changes the stages, and where each one is afterwards.
    Edit(Pipeline, Moved),
    /// Opens the dialog of a stage.
    Open(usize),
    /// Adds a block for a dimension, at an index.
    Add(usize, &'static str),
    /// Shows what can be added at an index: [`PipelinePane::set_usable`]
    /// is the answer.
    AddMenu(usize),
}

/// How an edit moves the stages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moved {
    Nothing,
    Removed(usize),
    To { from: usize, to: usize },
}

impl Moved {
    /// Where the stage that was at `index` is now.
    fn index(self, index: usize) -> Option<usize> {
        match self {
            Moved::Removed(r) if index == r => None,
            Moved::Removed(r) if index > r => Some(index - 1),
            Moved::To { from, to } if index == from => Some(to),
            Moved::To { from, to } if from < index && index <= to => Some(index - 1),
            Moved::To { from, to } if to <= index && index < from => Some(index + 1),
            _ => Some(index),
        }
    }

    /// The row to select when `index` was selected, in a list that has `len`
    /// stages now. After a removal, that is the row in the same place:
    /// without one the list selects the first row, and the next Delete
    /// would remove the file.
    pub fn selection(self, index: usize, len: usize) -> Option<usize> {
        self.index(index).or(Some(index.min(len.checked_sub(1)?)))
    }
}

/// Where the stage at `from` goes when dropped on the upper or lower half
/// of the row `over`.
fn drop_index(from: usize, over: usize, lower_half: bool) -> usize {
    let gap = over + usize::from(lower_half);
    if gap > from { gap - 1 } else { gap }
}

type OnEvent = Box<dyn Fn(Event)>;

pub struct PipelinePane {
    pub widget: gtk::Box,
    /// For closures made in `&self` methods.
    me: Weak<PipelinePane>,
    list: gtk::ListBox,
    remove: gtk::Button,
    /// The dimensions in the menu.
    choices: ChoiceList,
    registry: Arc<Registry>,
    pipeline: RefCell<Pipeline>,
    reports: RefCell<Vec<StageReport>>,
    selected: Cell<Option<usize>>,
    /// Set while the list is rebuilt, to ignore its selection signals.
    rebuilding: Cell<bool>,
    on_event: RefCell<Option<OnEvent>>,
}

impl PipelinePane {
    pub fn new(registry: Arc<Registry>) -> Rc<Self> {
        let title = gtk::Label::builder()
            .label("Pipeline")
            .xalign(0.0)
            .hexpand(true)
            .build();
        title.add_css_class("heading");
        let add = gtk::MenuButton::builder()
            .icon_name("list-add-symbolic")
            .tooltip_text("Add a block after the selected row")
            .build();
        add.add_css_class("flat");
        let icon_button = |icon: &str, tip: &str| {
            let b = gtk::Button::from_icon_name(icon);
            b.set_tooltip_text(Some(tip));
            b.add_css_class("flat");
            b
        };
        let remove = icon_button("user-trash-symbolic", "Remove the selected row (Delete)");
        let undo = icon_button("edit-undo-symbolic", "Undo (Ctrl+Z)");
        undo.set_action_name(Some("win.undo"));
        let redo = icon_button("edit-redo-symbolic", "Redo (Ctrl+Shift+Z)");
        redo.set_action_name(Some("win.redo"));
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        bar.set_margin_start(8);
        bar.set_margin_end(4);
        bar.set_margin_top(4);
        bar.set_margin_bottom(4);
        for w in [
            title.upcast_ref::<gtk::Widget>(),
            undo.upcast_ref(),
            redo.upcast_ref(),
            remove.upcast_ref(),
            add.upcast_ref(),
        ] {
            bar.append(w);
        }

        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::Single);
        list.set_activate_on_single_click(false);
        list.add_css_class("navigation-sidebar");
        let hint = gtk::Label::builder()
            .label(
                "Double-click a row to edit it. Drag it, or press Alt+Up or Alt+Down, to move it.",
            )
            .wrap(true)
            .xalign(0.0)
            .margin_start(12)
            .margin_end(12)
            .margin_top(6)
            .build();
        hint.add_css_class("dim-label");
        hint.add_css_class("caption");
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&list);
        content.append(&hint);
        let scroll = gtk::ScrolledWindow::builder()
            .child(&content)
            .vexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();

        let widget = gtk::Box::new(gtk::Orientation::Vertical, 0);
        widget.append(&bar);
        widget.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        widget.append(&scroll);
        widget.set_width_request(260);

        let menu = gtk::Popover::new();
        let this = Rc::new_cyclic(|me: &Weak<PipelinePane>| PipelinePane {
            widget,
            me: me.clone(),
            list,
            remove,
            choices: add_choices(&registry, me, &menu),
            registry,
            pipeline: RefCell::new(Pipeline::default()),
            reports: RefCell::new(Vec::new()),
            selected: Cell::new(None),
            rebuilding: Cell::new(false),
            on_event: RefCell::new(None),
        });
        this.fill_menu(&menu);
        add.set_popover(Some(&menu));
        this.connect_signals();
        this.update_buttons();
        this
    }

    pub fn connect_event(&self, f: impl Fn(Event) + 'static) {
        self.on_event.replace(Some(Box::new(f)));
    }

    pub fn set_usable(&self, usable: &[Usable]) {
        self.choices.set_usable(&self.registry, usable);
    }

    fn emit(&self, event: Event) {
        if let Some(f) = self.on_event.borrow().as_ref() {
            f(event);
        }
    }

    /// Show a pipeline. `select` is the row to select.
    pub fn set_pipeline(&self, pipeline: &Pipeline, select: Option<usize>) {
        self.pipeline.replace(pipeline.clone());
        self.selected
            .set(select.filter(|&i| i < pipeline.stages().len()));
        self.rebuild_list();
    }

    /// Select a row, and give it the keyboard focus.
    pub fn select(&self, index: usize) {
        if let Some(row) = self.list.row_at_index(index as i32) {
            self.list.select_row(Some(&row));
            row.grab_focus();
        }
    }

    /// Give the selected row the keyboard focus.
    pub fn focus_selected(&self) {
        if let Some(row) = self.list.selected_row() {
            row.grab_focus();
        }
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected.get()
    }

    /// Stage results, for the stats and status in the list.
    pub fn set_reports(&self, reports: &[StageReport]) {
        self.reports.replace(reports.to_vec());
        self.rebuild_list();
    }

    /// Where a new block goes.
    fn add_index(&self) -> usize {
        self.selected
            .get()
            .map_or(self.pipeline.borrow().stages().len(), |i| i + 1)
    }

    /// Pass on an edit of the shown pipeline. The owner answers with
    /// [`Self::set_pipeline`].
    fn edit(&self, moved: Moved, f: impl FnOnce(&mut Pipeline)) {
        let mut p = self.pipeline.borrow().clone();
        f(&mut p);
        self.emit(Event::Edit(p, moved));
    }

    fn move_stage(&self, from: usize, to: usize) {
        if from != to && to < self.pipeline.borrow().stages().len() {
            self.edit(Moved::To { from, to }, |p| p.move_stage(from, to));
        }
    }

    fn remove_selected(&self) {
        if let Some(i) = self.selected.get() {
            self.edit(Moved::Removed(i), |p| {
                p.remove(i);
            });
        }
    }

    fn connect_signals(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.list.connect_row_selected(move |_, row| {
            let Some(this) = weak.upgrade() else { return };
            if !this.rebuilding.get() {
                this.selected.set(row.map(|r| r.index() as usize));
                this.update_buttons();
            }
        });
        let weak = Rc::downgrade(self);
        self.list.connect_row_activated(move |_, row| {
            if let Some(this) = weak.upgrade() {
                this.emit(Event::Open(row.index() as usize));
            }
        });
        let weak = Rc::downgrade(self);
        self.remove.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                this.remove_selected();
            }
        });
        let keys = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(self);
        // Before the list, which moves the selection with Alt+Up too.
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(move |_, key, _, state| {
            let Some(this) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let alt = state.contains(gdk::ModifierType::ALT_MASK);
            match (key, this.selected.get()) {
                (gdk::Key::Delete | gdk::Key::KP_Delete, Some(_)) => this.remove_selected(),
                (gdk::Key::Up | gdk::Key::KP_Up, Some(i)) if alt => {
                    this.move_stage(i, i.saturating_sub(1));
                }
                (gdk::Key::Down | gdk::Key::KP_Down, Some(i)) if alt => this.move_stage(i, i + 1),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        self.list.add_controller(keys);
    }

    fn update_buttons(&self) {
        self.remove.set_sensitive(self.selected.get().is_some());
    }

    fn rebuild_list(&self) {
        let focused = self.list.focus_child().is_some();
        self.rebuilding.set(true);
        self.list.remove_all();
        let pipeline = self.pipeline.borrow();
        let reports = self.reports.borrow();
        // The radio buttons form one group.
        let color_group = gtk::CheckButton::new();
        for (i, stage) in pipeline.stages().iter().enumerate() {
            let colors = pipeline.color() == Some(i);
            let row = self.stage_row(i, stage, colors, &color_group, reports.get(i));
            self.list.append(&row);
        }
        let selected = self
            .selected
            .get()
            .and_then(|i| self.list.row_at_index(i as i32));
        if let Some(row) = selected {
            self.list.select_row(Some(&row));
            if focused {
                row.grab_focus();
            }
        }
        self.update_buttons();
        self.rebuilding.set(false);
    }

    fn stage_row(
        &self,
        index: usize,
        stage: &Stage,
        colors: bool,
        color_group: &gtk::CheckButton,
        report: Option<&StageReport>,
    ) -> gtk::ListBoxRow {
        let b = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let check = gtk::CheckButton::new();
        check.set_active(stage.enabled());
        check.set_tooltip_text(Some("Enabled"));
        let summary = gtk::Label::builder()
            .label(stage.summary(&self.registry))
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        summary.set_tooltip_text(Some(&summary.label()));
        let delta = gtk::Label::new(None);
        delta.add_css_class("dim-label");
        delta.add_css_class("numeric");
        b.append(&check);
        b.append(&gtk::Image::from_icon_name(stage_icon(stage)));
        b.append(&summary);
        if let Some(r) = report {
            if matches!(
                r.status,
                StageStatus::Disabled | StageStatus::Unavailable(_)
            ) {
                summary.add_css_class("dim-label");
            }
            if let Some((icon, text)) = problem(r) {
                let img = gtk::Image::from_icon_name(icon);
                img.set_tooltip_text(Some(&text));
                b.append(&img);
            }
            let input = r.stats.input.get(Metric::Size);
            let output = r.stats.output.get(Metric::Size);
            delta.set_text(&match output.cmp(&input) {
                std::cmp::Ordering::Greater => format!("+{}", human(output - input)),
                std::cmp::Ordering::Less => format!("−{}", human(input - output)),
                std::cmp::Ordering::Equal => String::new(),
            });
        }
        b.append(&delta);
        let edit = gtk::Button::from_icon_name("document-edit-symbolic");
        edit.set_tooltip_text(Some("Edit"));
        edit.add_css_class("flat");
        edit.add_css_class("bloui-edit");
        edit.set_valign(gtk::Align::Center);
        let weak = self.me.clone();
        edit.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                this.emit(Event::Open(index));
            }
        });
        b.append(&edit);

        let radio = gtk::CheckButton::builder().group(color_group).build();
        if stage.block().is_some() {
            radio.set_active(colors);
            radio.set_tooltip_text(Some("Color the treemap by this block"));
            let weak = self.me.clone();
            radio.connect_toggled(move |r| {
                if let (true, Some(this)) = (r.is_active(), weak.upgrade()) {
                    this.edit(Moved::Nothing, |p| {
                        p.set_color(Some(index));
                    });
                }
            });
            // The active button leaves clicks to the row, where the second of
            // two opens the dialog.
            let click = gtk::GestureClick::new();
            click.connect_pressed(|g, _, _, _| {
                let radio = g.widget().and_downcast::<gtk::CheckButton>();
                if radio.is_some_and(|r| r.is_active()) {
                    g.set_state(gtk::EventSequenceState::Claimed);
                }
            });
            radio.add_controller(click);
        } else {
            // Keeps the column's width.
            radio.set_opacity(0.0);
            radio.set_sensitive(false);
        }
        b.append(&radio);

        let weak = self.me.clone();
        check.connect_toggled(move |c| {
            if let Some(this) = weak.upgrade() {
                this.edit(Moved::Nothing, |p| p.set_enabled(index, c.is_active()));
            }
        });
        let row = gtk::ListBoxRow::builder().child(&b).build();
        self.setup_drag(&row, index);
        row
    }

    fn setup_drag(&self, row: &gtk::ListBoxRow, index: usize) {
        let source = gtk::DragSource::new();
        source.set_actions(gdk::DragAction::MOVE);
        source.connect_prepare(move |_, _, _| {
            Some(gdk::ContentProvider::for_value(&(index as u32).to_value()))
        });
        let weak = row.downgrade();
        source.connect_drag_begin(move |s, _| {
            if let Some(row) = weak.upgrade() {
                s.set_icon(Some(&gtk::WidgetPaintable::new(Some(&row))), 0, 0);
            }
        });
        row.add_controller(source);

        fn mark(row: Option<gtk::Widget>, class: Option<&str>) {
            if let Some(row) = row {
                row.remove_css_class("bloui-drop-above");
                row.remove_css_class("bloui-drop-below");
                if let Some(c) = class {
                    row.add_css_class(c);
                }
            }
        }
        fn in_lower_half(target: &gtk::DropTarget, y: f64) -> bool {
            target.widget().is_some_and(|w| y > w.height() as f64 / 2.0)
        }
        let target = gtk::DropTarget::new(u32::static_type(), gdk::DragAction::MOVE);
        target.connect_motion(|t, _, y| {
            let class = if in_lower_half(t, y) {
                "bloui-drop-below"
            } else {
                "bloui-drop-above"
            };
            mark(t.widget(), Some(class));
            gdk::DragAction::MOVE
        });
        target.connect_leave(|t| mark(t.widget(), None));
        let weak = self.me.clone();
        target.connect_drop(move |t, value, _, y| {
            mark(t.widget(), None);
            let Ok(from) = value.get::<u32>() else {
                return false;
            };
            let to = drop_index(from as usize, index, in_lower_half(t, y));
            let weak = weak.clone();
            // The edit rebuilds the list, with the widgets of this drag.
            glib::idle_add_local_once(move || {
                if let Some(this) = weak.upgrade() {
                    this.move_stage(from as usize, to);
                }
            });
            true
        });
        row.add_controller(target);
    }

    fn fill_menu(self: &Rc<Self>, menu: &gtk::Popover) {
        let weak = Rc::downgrade(self);
        menu.connect_show(move |_| {
            if let Some(this) = weak.upgrade() {
                this.emit(Event::AddMenu(this.add_index()));
            }
        });
        let file = gtk::Button::with_label("Open another file…");
        file.set_action_name(Some("win.add-file"));
        file.add_css_class("flat");
        let pop = menu.downgrade();
        file.connect_clicked(move |_| {
            if let Some(pop) = pop.upgrade() {
                pop.popdown();
            }
        });
        let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
        content.append(&self.choices.widget);
        content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        content.append(&file);
        menu.set_child(Some(&content));
    }
}

/// The dimensions of the menu that adds a block.
fn add_choices(registry: &Registry, me: &Weak<PipelinePane>, menu: &gtk::Popover) -> ChoiceList {
    let (weak, menu) = (me.clone(), menu.downgrade());
    ChoiceList::new(registry, move |id| {
        if let Some(menu) = menu.upgrade() {
            menu.popdown();
        }
        if let Some(this) = weak.upgrade() {
            this.emit(Event::Add(this.add_index(), id));
        }
    })
}

/// Why a stage was skipped or failed, or its warnings, with an icon.
fn problem(report: &StageReport) -> Option<(&'static str, String)> {
    match &report.status {
        StageStatus::Unavailable(w) => Some(("dialog-warning-symbolic", format!("Skipped: {w}"))),
        StageStatus::Failed(e) => Some(("dialog-error-symbolic", format!("Failed: {e}"))),
        StageStatus::Ok | StageStatus::Disabled => {
            let warnings: Vec<&str> = report
                .notes
                .iter()
                .filter_map(|n| n.strip_prefix("warning: "))
                .collect();
            (!warnings.is_empty()).then(|| ("dialog-warning-symbolic", warnings.join("\n")))
        }
    }
}

fn stage_icon(stage: &Stage) -> &'static str {
    match stage {
        Stage::Open(_) => "document-open-symbolic",
        Stage::Block(b) if b.split => "view-list-symbolic",
        Stage::Block(_) => "edit-find-symbolic",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moved_matches_the_edit() {
        let stages = ["a", "b", "c", "d"];
        for i in 0..4 {
            let mut v = stages.to_vec();
            v.remove(i);
            for (j, s) in stages.iter().enumerate() {
                let want = v.iter().position(|x| x == s);
                assert_eq!(Moved::Removed(i).index(j), want);
            }
            for to in 0..4 {
                let mut v = stages.to_vec();
                let s = v.remove(i);
                v.insert(to, s);
                for (j, s) in stages.iter().enumerate() {
                    let want = v.iter().position(|x| x == s);
                    assert_eq!(Moved::To { from: i, to }.index(j), want);
                }
            }
        }
    }

    #[test]
    fn removing_selects_the_row_in_place() {
        assert_eq!(Moved::Removed(1).selection(1, 3), Some(1));
        assert_eq!(Moved::Removed(3).selection(3, 3), Some(2));
        assert_eq!(Moved::Removed(0).selection(2, 3), Some(1));
        assert_eq!(Moved::Removed(0).selection(0, 0), None);
    }

    #[test]
    fn dropping_between_rows() {
        assert_eq!(drop_index(0, 2, true), 2);
        assert_eq!(drop_index(0, 2, false), 1);
        assert_eq!(drop_index(3, 1, false), 1);
        assert_eq!(drop_index(3, 1, true), 2);
        // Next to its own place: no move.
        assert_eq!(drop_index(1, 1, false), 1);
        assert_eq!(drop_index(1, 1, true), 1);
        assert_eq!(drop_index(1, 0, true), 1);
        assert_eq!(drop_index(1, 2, false), 1);
    }
}
