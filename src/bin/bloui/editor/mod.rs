// SPDX-License-Identifier: GPL-2.0-only
//! The dialog that adds or edits one stage. It works on a draft: the
//! pipeline changes only when the draft is applied.

mod block;
mod dimension;
mod draft;
mod fields;
mod items;
mod open_file;
mod rows;
mod selection;

pub use draft::Draft;

use crate::choices::Usable;
use block::{BlockForm, Changed};
use bloui::engine::Preview;
use bloui::pipeline::{Block, OpenFile, Pipeline, Selection, Stage};
use bloui::registry::Registry;
use fields::first_error;
use gtk::prelude::*;
use gtk::{gdk, glib};
use open_file::FileForm;
use std::rc::{Rc, Weak};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Apply,
    /// The draft of a block needs a new preview.
    Preview,
    Closed,
}

/// The stage that a dialog is for, with its index.
pub enum Subject {
    EditFile(usize, OpenFile),
    EditBlock(usize, Block),
    /// A new block, to be inserted at the index.
    AddBlock(usize, Block),
}

/// The stage that a block's draft is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// Replaces the block at this index.
    Edit(usize),
    /// Is inserted at this index.
    Add(usize),
}

impl Target {
    pub fn index(self) -> usize {
        match self {
            Target::Edit(i) | Target::Add(i) => i,
        }
    }

    /// Put `block` in its place. A new block that splits takes the color if
    /// no other block has it.
    pub fn put(self, pipeline: &mut Pipeline, block: Block) {
        match self {
            Target::Edit(i) => {
                pipeline.replace(i, block);
            }
            Target::Add(i) => {
                let colors = block.split && pipeline.color().is_none();
                pipeline.insert(i, block);
                if colors {
                    pipeline.set_color(Some(i));
                }
            }
        }
    }
}

enum Form {
    File { index: usize, form: FileForm },
    Block { target: Target, form: Rc<BlockForm> },
}

/// What the user entered.
pub enum Entered {
    File(usize, Stage),
    /// Its items may have to be translated to its dimension first.
    Block(Target, Draft),
}

type OnEvent = Box<dyn Fn(Event)>;

pub struct Dialog {
    window: gtk::Window,
    apply: gtk::Button,
    form: Form,
    on_event: OnEvent,
}

/// The size of a dialog, if the main window is not smaller.
const BLOCK_SIZE: (i32, i32) = (760, 620);
const FILE_SIZE: (i32, i32) = (620, 480);

impl Dialog {
    /// Open a dialog over `parent`. For a block, the owner is asked for a
    /// preview by [`Event::Preview`] on changes; the first one is up to the
    /// owner.
    pub fn open(
        parent: &gtk::ApplicationWindow,
        registry: &Arc<Registry>,
        subject: Subject,
        on_event: impl Fn(Event) + 'static,
    ) -> Rc<Self> {
        let (title, size) = match &subject {
            Subject::EditFile(..) => ("Edit open file", FILE_SIZE),
            Subject::EditBlock(..) => ("Edit block", BLOCK_SIZE),
            Subject::AddBlock(..) => ("Add block", BLOCK_SIZE),
        };
        let window = gtk::Window::builder()
            .title(title)
            .modal(true)
            .transient_for(parent)
            .destroy_with_parent(true)
            .default_width(size.0.min(parent.width()))
            .default_height(size.1.min(parent.height()))
            .build();
        let this = Rc::new_cyclic(|me: &Weak<Dialog>| Dialog {
            apply: gtk::Button::with_label("Apply"),
            form: build_form(registry, subject, me),
            on_event: Box::new(on_event),
            window,
        });
        this.build();
        this.connect_signals();
        this.update_apply();
        this.window.present();
        this
    }

    fn build(&self) {
        let (form, start) = match &self.form {
            Form::File { form, .. } => (form.widget.upcast_ref::<gtk::Widget>(), None),
            Form::Block { form, .. } => (form.widget.upcast_ref(), Some(&form.split)),
        };
        let cancel = gtk::Button::with_label("Cancel");
        cancel.set_tooltip_text(Some("Discard the changes (Escape)"));
        let window = self.window.downgrade();
        cancel.connect_clicked(move |_| {
            if let Some(w) = window.upgrade() {
                w.close();
            }
        });
        self.apply.add_css_class("suggested-action");
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        if let Some(start) = start {
            buttons.append(start);
        }
        cancel.set_hexpand(true);
        cancel.set_halign(gtk::Align::End);
        buttons.append(&cancel);
        buttons.append(&self.apply);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 10);
        content.add_css_class("bloui-dialog");
        content.append(form);
        content.append(&buttons);
        self.window.set_child(Some(&content));
        if let Form::Block { form, .. } = &self.form {
            form.focus();
        }
    }

    fn connect_signals(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.apply.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                (this.on_event)(Event::Apply);
            }
        });
        let weak = Rc::downgrade(self);
        self.window.connect_close_request(move |_| {
            if let Some(this) = weak.upgrade() {
                (this.on_event)(Event::Closed);
            }
            glib::Propagation::Proceed
        });
        // Before the list, which uses Enter for the focused row.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, state| {
            let enter = matches!(key, gdk::Key::Return | gdk::Key::KP_Enter);
            let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
            let (true, Some(this)) = (enter && ctrl, weak.upgrade()) else {
                return glib::Propagation::Proceed;
            };
            if this.apply.is_sensitive() {
                (this.on_event)(Event::Apply);
            }
            glib::Propagation::Stop
        });
        self.window.add_controller(keys);
        // After the widgets, which use Escape to close a menu.
        let keys = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| match weak.upgrade() {
            Some(this) if key == gdk::Key::Escape => {
                this.close();
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        self.window.add_controller(keys);
    }

    pub fn close(&self) {
        self.window.close();
    }

    pub fn entered(&self) -> Option<Entered> {
        Some(match &self.form {
            Form::File { index, form } => Entered::File(*index, form.read()?.into()),
            Form::Block { target, form } => Entered::Block(*target, form.draft()),
        })
    }

    pub fn set_preview(&self, translated: Selection, preview: Result<Preview, String>) {
        if let Form::Block { form, .. } = &self.form {
            form.set_preview(translated, preview);
        }
    }

    pub fn set_blocked(&self, why: String) {
        if let Form::Block { form, .. } = &self.form {
            form.set_blocked(why);
        }
    }

    pub fn set_usable(&self, usable: &[Usable]) {
        if let Form::Block { form, .. } = &self.form {
            form.set_usable(usable);
        }
    }

    fn update_apply(&self) {
        let problem = match &self.form {
            Form::File { form, .. } => first_error(form.widget.upcast_ref()),
            Form::Block { form, .. } => {
                first_error(form.widget.upcast_ref()).or_else(|| form.blocked())
            }
        };
        self.apply.set_sensitive(problem.is_none());
        let tip = problem.as_deref();
        self.apply
            .set_tooltip_text(Some(tip.unwrap_or("Change the pipeline (Ctrl+Enter)")));
    }
}

fn build_form(registry: &Arc<Registry>, subject: Subject, me: &Weak<Dialog>) -> Form {
    let weak = me.clone();
    let block_changed = move |changed| {
        if let Some(this) = weak.upgrade() {
            this.update_apply();
            if changed == Changed::Preview {
                (this.on_event)(Event::Preview);
            }
        }
    };
    let (target, block) = match subject {
        Subject::EditBlock(i, block) => (Target::Edit(i), block),
        Subject::AddBlock(i, block) => (Target::Add(i), block),
        Subject::EditFile(index, open) => {
            let weak = me.clone();
            let changed = Rc::new(move || {
                if let Some(this) = weak.upgrade() {
                    this.update_apply();
                }
            });
            let form = FileForm::new(&open, registry, changed);
            return Form::File { index, form };
        }
    };
    let form = BlockForm::new(registry, block, block_changed);
    Form::Block { target, form }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bloui::param::DimRef;

    #[test]
    fn a_new_split_takes_a_free_color() {
        let by = |dim| DimRef::new(dim);
        let mut p = Pipeline::new();
        Target::Add(0).put(&mut p, Block::new(by("placement")));
        assert_eq!(p.color(), None);
        Target::Edit(0).put(&mut p, Block::split_by(by("section")));
        assert_eq!(p.color(), None);
        Target::Add(1).put(&mut p, Block::split_by(by("symbol")));
        assert_eq!(p.color(), Some(1));
        Target::Add(0).put(&mut p, Block::split_by(by("file")));
        assert_eq!(p.color(), Some(2));
    }
}
